//! EncoreCast：把 Windows 的聲音送到舊款 DLNA 音響。
#[macro_use]
mod i18n;
mod align;
mod audio;
mod auto;
mod awake;
mod doctor;
mod engine;
mod error;
mod fade;
mod home;
mod mcp;
mod media;
mod mirror;
mod net;
mod remote;
mod renderer;
mod scene;
mod store;
#[cfg(test)]
mod wording;
mod worker;

use clap::{CommandFactory, FromArgMatches, Parser, Subcommand};
use error::{Error, Result, err};
use fade::Fade;
use renderer::Renderer;
use serde_json::{Value, json};
use std::{
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    thread,
    time::{Duration, Instant},
};
use store::{Config, Saved, State};

pub const BREAKAWAY: u32 = 0x0100_0000;
/// 不開視窗，並自成一組。
pub const DETACH: u32 = engine::NO_WINDOW | 0x0000_0200;

#[derive(Parser)]
#[command(
    name = "encorecast",
    version,
    about = "Send Windows sound to old DLNA speakers"
)]
struct Cli {
    /// Print exactly one JSON object to stdout, for AI agents and scripts
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// Search for speakers and list the saved ones
    Devices,
    /// Add a speaker by IP or description URL, for when the search misses it
    Add { address: String },
    /// List the Windows audio outputs that can be captured
    Sources,
    /// Start streaming; succeeds right away if already streaming to that speaker
    Start {
        /// Speaker name, id or IP; defaults to the last one used
        #[arg(long)]
        device: Option<String>,
        /// Windows audio output to capture; defaults to the last one used or the Windows default
        #[arg(long)]
        source: Option<String>,
        /// Speaker volume 0–100; unchanged if omitted
        #[arg(long, value_parser = clap::value_parser!(u32).range(0..=100))]
        volume: Option<u32>,
        #[arg(long, default_value = "auto", value_parser = ["auto", "lpcm", "lpcm-sized", "wav", "flac"])]
        format: String,
        #[arg(long, default_value_t = 5901)]
        port: u16,
        /// Do not hold the Windows volume at 100% while streaming
        #[arg(long)]
        keep_windows_volume: bool,
    },
    /// Stop streaming; also succeeds if nothing is streaming
    Stop,
    /// Show the current status
    Status,
    /// Read or set the speaker volume
    Volume {
        #[arg(value_parser = clap::value_parser!(u32).range(0..=100))]
        level: Option<u32>,
        #[arg(long)]
        device: Option<String>,
    },
    /// Check each step to find out why there is no sound; never changes any setting
    Doctor {
        #[arg(long)]
        device: Option<String>,
        #[arg(long, default_value_t = 5901)]
        port: u16,
    },
    /// Scenes: Home, Morning, Bedtime and Leaving
    Scene {
        #[command(subcommand)]
        action: scene::Action,
    },
    /// Play on a monitor or headphones together with the speaker
    Output {
        #[command(subcommand)]
        action: mirror::Action,
    },
    /// Show the current song, or play, pause and skip in Spotify
    Music {
        #[command(subcommand)]
        action: media::Action,
    },
    /// Buffer: longer means fewer dropouts, but play and pause lag by as much. Shows the current setting if omitted
    Buffer {
        /// Seconds; reconnects once if playing
        #[arg(value_parser = engine::BUFFERS)]
        seconds: Option<String>,
    },
    /// Sleep timer: stop after some minutes or after this song. Shows the current setting if omitted
    Sleep {
        /// Minutes 1–600, track (after this song) or off
        after: Option<String>,
    },
    /// Auto-connect: stream when music starts and disconnect after some silence. Shows the current setting if no option is given
    Auto(auto::Change),
    /// Keep the computer from sleeping while playing; the screen can still turn off. Shows the current setting if omitted
    Awake {
        #[arg(value_parser = ["on", "off"])]
        state: Option<String>,
    },
    /// Phone control for the web page and the iPhone shortcut; off by default
    Remote {
        #[command(subcommand)]
        action: remote::Action,
    },
    /// MCP server over stdio, for AI agents
    Mcp,
    /// Language of the panel, phone page and messages. Shows the current setting if omitted
    Language {
        /// Language code such as en, or auto to follow Windows
        code: Option<String>,
    },
    /// List every command, argument, error code and exit code as JSON
    Schema,
    #[command(name = "__worker", hide = true)]
    Worker(worker::Job),
    #[command(name = "__remote", hide = true)]
    RemoteServer,
}

/// 說明文字換成目前語言的指令定義。
fn command() -> clap::Command {
    fn localize(mut c: clap::Command) -> clap::Command {
        if let Some(a) = c.get_about().map(ToString::to_string) {
            c = c.about(i18n::text(&a));
        }
        c.mut_args(|a| match a.get_help().map(ToString::to_string) {
            Some(h) => a.help(i18n::text(&h)),
            None => a,
        })
        .mut_subcommands(localize)
    }
    localize(Cli::command())
}
fn parse<T: Into<std::ffi::OsString> + Clone>(
    args: impl IntoIterator<Item = T>,
) -> std::result::Result<Cli, clap::Error> {
    Cli::from_arg_matches(&command().try_get_matches_from(args)?)
}

/// 供 MCP 與手機控制使用；和命令列走同一條路。
pub fn invoke(args: &[String]) -> Result<Value> {
    let all = std::iter::once("encorecast").chain(args.iter().map(String::as_str));
    i18n::refresh();
    let cli =
        parse(all).map_err(|e| err("usage", e.to_string().trim(), t!("Check the arguments")))?;
    run(cli.cmd)
}

fn main() {
    let json_wanted = std::env::args().any(|a| a == "--json");
    i18n::refresh();
    let cli = match parse(std::env::args_os()) {
        Ok(c) => c,
        Err(e) if !e.use_stderr() || !json_wanted => e.exit(),
        Err(e) => finish(
            true,
            Err(err(
                "usage",
                e.to_string().trim(),
                t!("Run `encorecast schema` to see the arguments"),
            )),
        ),
    };
    if let Cmd::Worker(job) = &cli.cmd {
        std::process::exit(worker::run(job).map_or_else(|e| e.exit_code(), |()| 0));
    }
    match cli.cmd {
        Cmd::Mcp => return mcp::serve(),
        Cmd::RemoteServer => {
            std::process::exit(remote::serve().map_or_else(|e| e.exit_code(), |()| 0))
        }
        _ => {}
    }
    let json = cli.json || matches!(cli.cmd, Cmd::Schema);
    finish(json, run(cli.cmd));
}

fn finish(json: bool, r: Result<Value>) -> ! {
    let code = r.as_ref().map_or_else(Error::exit_code, |_| 0);
    match (json, r) {
        (true, Ok(v)) => println!("{}", json!({"ok": true, "data": v})),
        (true, Err(e)) => println!("{}", json!({"ok": false, "error": e})),
        (false, Ok(v)) => show(&v, 0),
        (false, Err(e)) => eprintln!(
            "{}",
            t!(
                "Failed: {what}\nWhat to do: {fix}\n(code {code})",
                what = e.message,
                fix = e.fix,
                code = e.code
            )
        ),
    }
    std::process::exit(code)
}

/// 給人看的輸出直接由同一份資料排版，兩種輸出不會不一致。
fn show(v: &Value, pad: usize) {
    let sp = " ".repeat(pad);
    match v {
        Value::Object(m) => {
            for (k, v) in m.iter().filter(|(_, v)| !v.is_null()) {
                match v {
                    Value::Array(a) if a.is_empty() => println!("{sp}{k}: {}", t!("(none)")),
                    Value::Object(_) | Value::Array(_) => {
                        println!("{sp}{k}:");
                        show(v, pad + 2);
                    }
                    Value::String(s) => println!("{sp}{k}: {s}"),
                    _ => println!("{sp}{k}: {v}"),
                }
            }
        }
        Value::Array(a) => {
            for (i, x) in a.iter().enumerate() {
                if i > 0 && x.is_object() {
                    println!();
                }
                show(x, pad);
            }
        }
        Value::String(s) => println!("{sp}{s}"),
        _ => println!("{sp}{v}"),
    }
}

fn saved(r: &Renderer) -> Saved {
    Saved {
        id: r.id.clone(),
        name: r.name.clone(),
        location: r.location.clone(),
        format: None,
    }
}

/// 找音響：已儲存的 id／名稱／IP → 直接當位址 → 重新搜尋。
fn device(cfg: &mut Config, want: Option<&str>) -> Result<Renderer> {
    let want = want.map(str::to_string).or(cfg.default_device.clone());
    let hit = |d: &Saved, w: &str| {
        d.id == w
            || d.name.eq_ignore_ascii_case(w)
            || d.location.contains(&format!("//{w}:"))
            || d.location == w
    };
    let known = match &want {
        Some(w) => cfg.devices.iter().find(|d| hit(d, w)).cloned(),
        None if cfg.devices.len() == 1 => cfg.devices.first().cloned(),
        None => None,
    };
    let mut fail = None;
    let direct = known.map(|d| d.location).or(want.clone().filter(|w| {
        w.starts_with("http://")
            || w.split(':')
                .next()
                .is_some_and(|h| h.parse::<std::net::Ipv4Addr>().is_ok())
    }));
    if let Some(a) = &direct {
        match renderer::open(a) {
            Ok(r) => {
                cfg.upsert(saved(&r));
                return Ok(r);
            }
            Err(e) => fail = Some(e),
        }
    }
    let found = renderer::discover(Duration::from_secs(3));
    let names = found
        .iter()
        .map(|r| r.name.as_str())
        .collect::<Vec<_>>()
        .join(&t!(", "));
    let pick = match &want {
        Some(w) => found.iter().find(|r| hit(&saved(r), w)),
        None if found.len() == 1 => found.first(),
        None => None,
    };
    match pick {
        Some(r) => {
            cfg.upsert(saved(r));
            Ok(r.clone())
        }
        None => Err(fail.unwrap_or_else(|| {
            if found.is_empty() {
                err(
                    "device_not_found",
                    t!("No speaker was found"),
                    t!("Add it with `encorecast add <speaker IP>`"),
                )
            } else {
                err(
                    "device_not_found",
                    t!("No speaker was chosen, or the name does not match"),
                    t!("Choose one with --device: {names}", names = names),
                )
            }
        })),
    }
}

fn describe(r: &Renderer) -> Value {
    json!({"id": r.id, "name": r.name, "model": r.model, "address": r.host()})
}

fn status() -> Result<Value> {
    let running = store::running()?;
    let mut s = State::load()?;
    if !running && matches!(s.phase.as_str(), "starting" | "playing" | "reconnecting") {
        s.phase = "failed".into();
        s.error = Some(err(
            "internal",
            t!("The background process ended unexpectedly"),
            t!("Run `encorecast start` again"),
        ));
    }
    if s.phase.is_empty() {
        s.phase = "stopped".into();
    }
    if !running {
        return Ok(json!({"running": false, "phase": s.phase, "error": s.error}));
    }
    Ok(json!({
        "running": true, "phase": s.phase, "device": s.device, "device_id": s.device_id, "source": s.source,
        "format": s.format, "verified": s.verified, "source_silent": s.source_silent, "lost_seconds": s.lost_seconds,
        "network": s.network, "position": s.position, "reconnects": s.reconnects, "outputs": s.outputs,
        "awake": s.awake, "fading_to": s.fading_to,
        "sleep": worker::sleep_status(),
    }))
}

fn buffer(seconds: Option<&str>) -> Result<Value> {
    let mut cfg = Config::load()?;
    let old = cfg.buffer.unwrap_or(engine::BUFFER);
    let new = seconds.and_then(|s| s.parse().ok()).unwrap_or(old);
    let mut out = json!({"seconds": new, "default": engine::BUFFER});
    if new == old {
        return Ok(out);
    }
    cfg.buffer = Some(new);
    cfg.save()?;
    mirror::shift((i64::from(new) - i64::from(old)) * 1000)?;
    if store::running()? {
        // 換緩衝不該取消已設好的睡眠定時與漸強。
        let at = std::fs::read(store::path("stop.at")).ok();
        let fade = fade::load();
        let port = match State::load()?.port {
            0 => 5901,
            p => p,
        };
        // 一定要重連才會套用，不靠 start 判斷。
        stop()?;
        let st = start(None, None, None, "auto".into(), port, false, fade)?;
        if let Some(at) = at {
            std::fs::write(store::path("stop.at"), at)?;
        }
        out["phase"] = st["phase"].clone();
    }
    Ok(out)
}

fn sleep(after: Option<&str>) -> Result<Value> {
    let bad = || {
        err(
            "usage",
            t!("The timer must be 1–600 minutes, track or off"),
            t!("For example `encorecast sleep 30`"),
        )
    };
    let when = match after {
        None => {
            return Ok(
                json!({"sleep": if store::running()? { worker::sleep_status() } else { Value::Null }}),
            );
        }
        Some("off") => {
            worker::stop_at(None)?;
            return Ok(json!({"sleep": null}));
        }
        Some("track") => None,
        Some(n) => Some(
            n.parse::<u64>()
                .ok()
                .filter(|n| (1..=600).contains(n))
                .ok_or_else(bad)?,
        ),
    };
    if !store::running()? {
        return Err(err(
            "usage",
            t!("Nothing is playing on the speaker"),
            t!("Run `encorecast start` first"),
        ));
    }
    match when {
        Some(n) => worker::stop_at(Some(scene::now() + n * 60))?,
        None => {
            let key = media::track_key().ok_or_else(|| {
                err(
                    "usage",
                    t!("Could not read the current song"),
                    t!("Play a song in Spotify, or use minutes instead"),
                )
            })?;
            worker::stop_after_track(&key)?;
        }
    }
    Ok(json!({"sleep": worker::sleep_status()}))
}

fn stop() -> Result<Value> {
    worker::stop_at(None)?;
    fade::cancel()?;
    let was = store::running()?;
    if was {
        std::fs::write(store::path("stop.request"), b"")?;
        let end = Instant::now() + Duration::from_secs(25);
        while store::running()? {
            if Instant::now() > end {
                return Err(err(
                    "internal",
                    t!("The background process did not stop in time"),
                    t!("Run `encorecast stop` again in a moment"),
                ));
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    worker::clear_stop_request();
    fade::forget()?;
    Ok(json!({"running": false, "was_running": was}))
}

/// AI 常用管線讀輸出；背景程式若繼承了管線，呼叫端會一直等不到結束。
fn keep_pipes_private() {
    use windows::Win32::{
        Foundation::{HANDLE_FLAG_INHERIT, HANDLE_FLAGS, SetHandleInformation},
        System::Console::{GetStdHandle, STD_ERROR_HANDLE, STD_INPUT_HANDLE, STD_OUTPUT_HANDLE},
    };
    for h in [STD_INPUT_HANDLE, STD_OUTPUT_HANDLE, STD_ERROR_HANDLE] {
        unsafe {
            if let Ok(h) = GetStdHandle(h) {
                let _ = SetHandleInformation(h, HANDLE_FLAG_INHERIT.0, HANDLE_FLAGS(0));
            }
        }
    }
}

fn start(
    dev: Option<String>,
    source: Option<String>,
    volume: Option<u32>,
    format: String,
    port: u16,
    keep: bool,
    fade: Option<Fade>,
) -> Result<Value> {
    // 自己按播放就取消上一個場景的定時停止與漸強。
    worker::stop_at(None)?;
    fade::cancel()?;
    let mut cfg = Config::load()?;
    let r = device(&mut cfg, dev.as_deref())?;
    let src = audio::pick(source.as_deref().or(cfg.default_source.as_deref()))?;
    engine::find(&cfg)?;
    if store::running()? {
        let s = State::load()?;
        if s.device_id == r.id
            && s.source == src.name
            && s.phase == "playing"
            // 舊版沒有記錄緩衝，不為此重連。
            && (s.buffer == 0 || s.buffer == cfg.buffer.unwrap_or(engine::BUFFER))
            && (format == "auto" || s.format.as_deref() == Some(&format))
        {
            if let Some(v) = volume {
                r.set_volume(v)?;
            }
            if let Some(f) = &fade {
                fade::apply(&r, f)?;
            }
            let mut v = status()?;
            v["already_running"] = json!(true);
            return Ok(v);
        }
        stop()?;
    }
    if let Some((pid, name)) = engine::port_owner(port) {
        return Err(err(
            "port_busy",
            t!(
                "Port {port} is in use by {name} (PID {pid})",
                port = port,
                name = name,
                pid = pid
            ),
            t!("Close that program, or pick another port with --port and allow it in the firewall"),
        ));
    }
    cfg.default_device = Some(r.id.clone());
    if source.is_some() {
        cfg.default_source = Some(src.name.clone());
    }
    cfg.save()?;
    worker::clear_stop_request();
    auto::release();
    State {
        phase: "starting".into(),
        device: r.name.clone(),
        device_id: r.id.clone(),
        ..Default::default()
    }
    .save()?;
    // 背景程式會先轉小聲再開始播。
    match &fade {
        Some(f) => f.save()?,
        None => fade::forget()?,
    }

    let mut c = Command::new(std::env::current_exe()?);
    c.args([
        "__worker",
        "--location",
        &r.location,
        "--source",
        &src.id,
        "--port",
        &port.to_string(),
        "--format",
        &format,
    ]);
    if let Some(v) = volume {
        c.args(["--volume", &v.to_string()]);
    }
    if keep {
        c.arg("--keep-windows-volume");
    }
    c.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(std::fs::File::create(store::path("worker.log"))?);
    keep_pipes_private();
    // 有些 AI 工具會在指令結束時清掉它開的所有程式，先試著脫離；不允許時照一般方式啟動。
    let mut child = c
        .creation_flags(DETACH | BREAKAWAY)
        .spawn()
        .or_else(|_| c.creation_flags(DETACH).spawn())?;
    let end = Instant::now()
        + Duration::from_secs(75 + 4 * u64::from(cfg.buffer.unwrap_or(engine::BUFFER)));
    loop {
        thread::sleep(Duration::from_millis(200));
        let s = State::load()?;
        match s.phase.as_str() {
            "playing" => return status(),
            "failed" => {
                return Err(s.error.unwrap_or_else(|| {
                    err(
                        "internal",
                        t!("The background process failed"),
                        t!("Run `encorecast doctor`"),
                    )
                }));
            }
            "stopped" => {
                return Err(err(
                    "internal",
                    t!("It was stopped while starting"),
                    t!("Run `encorecast start` again"),
                ));
            }
            _ => {}
        }
        if child.try_wait()?.is_some() && State::load()?.phase == "starting" {
            return Err(err(
                "internal",
                t!("The background process ended unexpectedly"),
                t!("See {file}", file = store::path("worker.log").display()),
            ));
        }
        if Instant::now() > end {
            let _ = stop();
            return Err(err(
                "playback_stalled",
                t!("Playback did not start in time"),
                t!("Run `encorecast doctor`"),
            ));
        }
    }
}

fn language(code: Option<&str>) -> Result<Value> {
    match code {
        None => {}
        Some("auto") => match std::fs::remove_file(store::path(i18n::FILE)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => return Err(e.into()),
            _ => {}
        },
        Some(c) => match i18n::LANGS.iter().find(|l| l.code.eq_ignore_ascii_case(c)) {
            Some(l) => store::write(i18n::FILE, &l.code)?,
            None => {
                let codes: Vec<_> = i18n::LANGS.iter().map(|l| l.code).collect();
                return Err(err(
                    "usage",
                    t!("There is no language “{code}”", code = c),
                    t!("Use auto or one of: {codes}", codes = codes.join(&t!(", "))),
                ));
            }
        },
    }
    i18n::refresh();
    let all: Vec<Value> = i18n::LANGS
        .iter()
        .map(|l| json!({"code": l.code, "name": l.name}))
        .collect();
    Ok(
        json!({"language": i18n::now().code, "setting": i18n::chosen().unwrap_or("auto".into()), "available": all}),
    )
}

/// 一個指令的說明與參數；有下一層指令時一併列出。內部使用的不列。
fn describe_command(c: &clap::Command) -> Value {
    let args: Vec<Value> = c
        .get_arguments()
        .filter(|a| a.get_id() != "help" && a.get_id() != "json" && !a.is_hide_set())
        .map(|a| {
            json!({
                "name": a.get_long().map_or_else(|| a.get_id().to_string(), |l| format!("--{l}")),
                "required": a.is_required_set(),
                "takes_value": a.get_action().takes_values(),
                "choices": a.get_possible_values().iter().map(|v| v.get_name().to_string()).collect::<Vec<_>>(),
                "default": a.get_default_values().first().map(|d| d.to_string_lossy().into_owned()),
                "help": a.get_help().map(ToString::to_string),
            })
        })
        .collect();
    let mut v = json!({"name": c.get_name(), "about": c.get_about().map(ToString::to_string), "args": args});
    let sub = describe_commands(c);
    if !sub.is_empty() {
        v["subcommands"] = json!(sub);
    }
    v
}
fn describe_commands(c: &clap::Command) -> Vec<Value> {
    c.get_subcommands()
        .filter(|c| !c.is_hide_set())
        .map(describe_command)
        .collect()
}

fn schema() -> Value {
    let cmds = describe_commands(&command());
    json!({
        "tool": "encorecast", "version": env!("CARGO_PKG_VERSION"),
        "usage": "encorecast <command> --json",
        "output": {"success": {"ok": true, "data": {}}, "failure": {"ok": false, "error": {"code": "", "message": "", "fix": ""}}},
        "commands": cmds,
        "errors": error::CODES.iter().map(|c| json!({"code": c.0, "exit": c.1, "meaning": i18n::text(c.2)})).collect::<Vec<_>>(),
    })
}

fn run(cmd: Cmd) -> Result<Value> {
    if !matches!(cmd, Cmd::Schema) {
        store::adopt_old()?;
    }
    match cmd {
        Cmd::Devices => {
            let mut cfg = Config::load()?;
            let found = renderer::discover(Duration::from_secs(3));
            found.iter().for_each(|r| cfg.upsert(saved(r)));
            cfg.save()?;
            // 不回應搜尋的音響（例如 2013 年 Onyx）要直接連線確認。
            let jobs: Vec<_> = cfg.devices.clone().into_iter().map(|d| thread::spawn(move || {
                let r = renderer::open(&d.location).ok().filter(|r| r.id == d.id);
                json!({"id": d.id, "name": d.name, "location": d.location, "online": r.is_some(), "format": d.format})
            })).collect();
            let list: Vec<Value> = jobs.into_iter().filter_map(|j| j.join().ok()).collect();
            let hint = list.is_empty().then_some(t!(
                "If the search finds nothing, run `encorecast add <speaker IP>`"
            ));
            Ok(json!({"devices": list, "default": cfg.default_device, "hint": hint}))
        }
        Cmd::Add { address } => {
            let r = renderer::open(&address)?;
            let mut cfg = Config::load()?;
            cfg.upsert(saved(&r));
            cfg.default_device = Some(r.id.clone());
            cfg.save()?;
            Ok(json!({"added": describe(&r)}))
        }
        Cmd::Sources => {
            let cfg = Config::load()?;
            let list: Vec<Value> = audio::sources()?.into_iter().map(|s| {
                json!({"name": s.name, "id": s.id, "windows_default": s.default, "selected": cfg.default_source.as_ref() == Some(&s.name)})
            }).collect();
            Ok(json!({"sources": list}))
        }
        Cmd::Start {
            device,
            source,
            volume,
            format,
            port,
            keep_windows_volume,
        } => start(
            device,
            source,
            volume,
            format,
            port,
            keep_windows_volume,
            None,
        ),
        Cmd::Stop => stop(),
        Cmd::Status => status(),
        Cmd::Volume { level, device: d } => {
            let r = device(&mut Config::load()?, d.as_deref())?;
            if let Some(v) = level {
                // 要在設定之前放棄漸強，設成同樣的音量也算。
                if State::load()?.device_id == r.id {
                    fade::forget()?;
                }
                r.set_volume(v)?;
            }
            Ok(json!({"device": r.name, "volume": r.volume()?}))
        }
        Cmd::Doctor { device: d, port } => doctor::run(d.as_deref(), port),
        Cmd::Schema => Ok(schema()),
        Cmd::Language { code } => language(code.as_deref()),
        Cmd::Remote { action } => remote::run(action),
        Cmd::Scene { action } => scene::run(action),
        Cmd::Music { action } => media::run(action),
        Cmd::Buffer { seconds } => buffer(seconds.as_deref()),
        Cmd::Auto(change) => auto::run(change),
        Cmd::Awake { state } => awake::run(state.as_deref()),
        Cmd::Sleep { after } => sleep(after.as_deref()),
        Cmd::Output { action } => mirror::run(action),
        Cmd::Worker(_) | Cmd::Mcp | Cmd::RemoteServer => Err(err(
            "usage",
            t!("This command cannot be used here"),
            t!("Run it directly"),
        )),
    }
}
