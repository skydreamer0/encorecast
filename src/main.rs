//! 聽播 Tingbo：把 Windows 的聲音送到舊款 DLNA 音響。
mod align;
mod audio;
mod doctor;
mod engine;
mod error;
mod mcp;
mod media;
mod mirror;
mod remote;
mod renderer;
mod scene;
mod store;
mod worker;

use clap::{CommandFactory, Parser, Subcommand};
use error::{Error, Result, err};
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
    name = "tingbo",
    version,
    about = "把 Windows 的聲音送到舊款 DLNA 音響"
)]
struct Cli {
    /// 只在 stdout 輸出一個 JSON 物件（給 AI 與腳本用）
    #[arg(long, global = true)]
    json: bool,
    #[command(subcommand)]
    cmd: Cmd,
}

#[derive(Subcommand)]
enum Cmd {
    /// 搜尋音響，並列出已儲存的音響
    Devices,
    /// 用 IP 或描述檔網址加入音響（搜尋不到時使用）
    Add { address: String },
    /// 列出可以擷取的 Windows 音訊輸出
    Sources,
    /// 開始轉送；已經在轉送同一台就直接回報成功
    Start {
        /// 音響的名稱、id 或 IP；省略時用上次那台
        #[arg(long)]
        device: Option<String>,
        /// 要擷取的 Windows 音訊輸出；省略時用上次的或 Windows 預設
        #[arg(long)]
        source: Option<String>,
        /// 音響音量 0–100；省略時不變
        #[arg(long, value_parser = clap::value_parser!(u32).range(0..=100))]
        volume: Option<u32>,
        #[arg(long, default_value = "auto", value_parser = ["auto", "lpcm", "lpcm-sized", "wav", "flac"])]
        format: String,
        #[arg(long, default_value_t = 5901)]
        port: u16,
        /// 不要在轉送期間把 Windows 音量固定為 100%
        #[arg(long)]
        keep_windows_volume: bool,
    },
    /// 停止轉送；本來就沒在轉送也算成功
    Stop,
    /// 目前狀態
    Status,
    /// 讀取或設定音響音量
    Volume {
        #[arg(value_parser = clap::value_parser!(u32).range(0..=100))]
        level: Option<u32>,
        #[arg(long)]
        device: Option<String>,
    },
    /// 逐項檢查，指出沒聲音卡在哪裡（只檢查，不修改任何設定）
    Doctor {
        #[arg(long)]
        device: Option<String>,
        #[arg(long, default_value_t = 5901)]
        port: u16,
    },
    /// 場景：回家、早晨、睡前、出門
    Scene {
        #[command(subcommand)]
        action: scene::Action,
    },
    /// 同時播放：讓螢幕或耳機和音響一起出聲
    Output {
        #[command(subcommand)]
        action: mirror::Action,
    },
    /// 看正在播的歌，或控制 Spotify 播放、暫停、換歌
    Music {
        #[command(subcommand)]
        action: media::Action,
    },
    /// 緩衝：越長越不會斷音，但播放和暫停會慢這麼久。省略時顯示目前設定
    Buffer {
        /// 秒數；正在播放時會重新連接一次
        #[arg(value_parser = engine::BUFFERS)]
        seconds: Option<String>,
    },
    /// 睡眠定時：幾分鐘後，或播完這首就停。省略時顯示目前設定
    Sleep {
        /// 分鐘數 1–600、track（播完這首）或 off
        after: Option<String>,
    },
    /// 手機控制：給 iPhone 捷徑與手機網頁使用，預設關閉
    Remote {
        #[command(subcommand)]
        action: remote::Action,
    },
    /// MCP 伺服器（stdio）：讓 AI 代理直接操作
    Mcp,
    /// 用 JSON 列出所有指令、參數、錯誤代碼與結束碼
    Schema,
    #[command(name = "__worker", hide = true)]
    Worker(worker::Job),
    #[command(name = "__remote", hide = true)]
    RemoteServer,
}

/// 供 MCP 與手機控制使用；和命令列走同一條路。
pub fn invoke(args: &[String]) -> Result<Value> {
    let all = std::iter::once("tingbo").chain(args.iter().map(String::as_str));
    let cli =
        Cli::try_parse_from(all).map_err(|e| err("usage", e.to_string().trim(), "檢查參數"))?;
    run(cli.cmd)
}

fn main() {
    let json_wanted = std::env::args().any(|a| a == "--json");
    let cli = match Cli::try_parse() {
        Ok(c) => c,
        Err(e) if !e.use_stderr() || !json_wanted => e.exit(),
        Err(e) => finish(
            true,
            Err(err(
                "usage",
                e.to_string().trim(),
                "執行 `tingbo schema` 查看參數",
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
        (false, Err(e)) => eprintln!("失敗：{}\n做法：{}\n（代碼 {}）", e.message, e.fix, e.code),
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
                    Value::Array(a) if a.is_empty() => println!("{sp}{k}: （沒有）"),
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
        .join("、");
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
                    "找不到音響",
                    "執行 `tingbo add <音響的 IP>` 直接加入",
                )
            } else {
                err(
                    "device_not_found",
                    "沒有指定音響，或名稱不符合",
                    format!("用 --device 指定其中一台：{names}"),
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
            "背景程式意外結束",
            "再執行一次 `tingbo start`",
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
        "position": s.position, "reconnects": s.reconnects, "outputs": s.outputs,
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
        // 換緩衝不該取消已設好的睡眠定時。
        let at = std::fs::read(store::path("stop.at")).ok();
        let port = match State::load()?.port {
            0 => 5901,
            p => p,
        };
        // 一定要重連才會套用，不靠 start 判斷。
        stop()?;
        let st = start(None, None, None, "auto".into(), port, false)?;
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
            "定時要填 1–600 分鐘、track 或 off",
            "例如 `tingbo sleep 30`",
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
        return Err(err("usage", "目前沒有播放到音響", "先執行 `tingbo start`"));
    }
    match when {
        Some(n) => worker::stop_at(Some(scene::now() + n * 60))?,
        None => {
            let key = media::track_key().ok_or_else(|| {
                err(
                    "usage",
                    "讀不到正在播的歌",
                    "在 Spotify 播一首歌，或改用分鐘",
                )
            })?;
            worker::stop_after_track(&key)?;
        }
    }
    Ok(json!({"sleep": worker::sleep_status()}))
}

fn stop() -> Result<Value> {
    worker::stop_at(None)?;
    let was = store::running()?;
    if was {
        std::fs::write(store::path("stop.request"), b"")?;
        let end = Instant::now() + Duration::from_secs(25);
        while store::running()? {
            if Instant::now() > end {
                return Err(err(
                    "internal",
                    "背景程式沒有在時限內停止",
                    "稍後再執行一次 `tingbo stop`",
                ));
            }
            thread::sleep(Duration::from_millis(100));
        }
    }
    worker::clear_stop_request();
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
) -> Result<Value> {
    // 自己按播放就取消上一個場景的定時停止。
    worker::stop_at(None)?;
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
            let mut v = status()?;
            v["already_running"] = json!(true);
            return Ok(v);
        }
        stop()?;
    }
    if let Some((pid, name)) = engine::port_owner(port) {
        return Err(err(
            "port_busy",
            format!("連接埠 {port} 正被 {name}（PID {pid}）使用"),
            "先關閉那個程式，或用 --port 換一個連接埠（防火牆也要允許）",
        ));
    }
    cfg.default_device = Some(r.id.clone());
    if source.is_some() {
        cfg.default_source = Some(src.name.clone());
    }
    cfg.save()?;
    worker::clear_stop_request();
    State {
        phase: "starting".into(),
        device: r.name.clone(),
        device_id: r.id.clone(),
        ..Default::default()
    }
    .save()?;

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
                return Err(s
                    .error
                    .unwrap_or_else(|| err("internal", "背景程式失敗", "執行 `tingbo doctor`")));
            }
            "stopped" => {
                return Err(err(
                    "internal",
                    "啟動過程中被停止",
                    "再執行一次 `tingbo start`",
                ));
            }
            _ => {}
        }
        if child.try_wait()?.is_some() && State::load()?.phase == "starting" {
            return Err(err(
                "internal",
                "背景程式意外結束",
                format!("查看 {}", store::path("worker.log").display()),
            ));
        }
        if Instant::now() > end {
            let _ = stop();
            return Err(err(
                "playback_stalled",
                "在時限內沒有開始播放",
                "執行 `tingbo doctor`",
            ));
        }
    }
}

fn schema() -> Value {
    let root = Cli::command();
    let cmds: Vec<Value> = root
        .get_subcommands()
        .filter(|c| !c.is_hide_set())
        .map(|c| {
            let args: Vec<Value> = c
                .get_arguments()
                .filter(|a| a.get_id() != "help" && a.get_id() != "json")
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
            json!({"name": c.get_name(), "about": c.get_about().map(ToString::to_string), "args": args})
        })
        .collect();
    json!({
        "tool": "tingbo", "version": env!("CARGO_PKG_VERSION"),
        "usage": "tingbo <command> --json",
        "output": {"success": {"ok": true, "data": {}}, "failure": {"ok": false, "error": {"code": "", "message": "", "fix": ""}}},
        "commands": cmds,
        "errors": error::CODES.iter().map(|c| json!({"code": c.0, "exit": c.1, "meaning": c.2})).collect::<Vec<_>>(),
    })
}

fn run(cmd: Cmd) -> Result<Value> {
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
            let hint = list
                .is_empty()
                .then_some("搜尋不到時，執行 `tingbo add <音響的 IP>`");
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
        } => start(device, source, volume, format, port, keep_windows_volume),
        Cmd::Stop => stop(),
        Cmd::Status => status(),
        Cmd::Volume { level, device: d } => {
            let r = device(&mut Config::load()?, d.as_deref())?;
            if let Some(v) = level {
                r.set_volume(v)?;
            }
            Ok(json!({"device": r.name, "volume": r.volume()?}))
        }
        Cmd::Doctor { device: d, port } => doctor::run(d.as_deref(), port),
        Cmd::Schema => Ok(schema()),
        Cmd::Remote { action } => remote::run(action),
        Cmd::Scene { action } => scene::run(action),
        Cmd::Music { action } => media::run(action),
        Cmd::Buffer { seconds } => buffer(seconds.as_deref()),
        Cmd::Sleep { after } => sleep(after.as_deref()),
        Cmd::Output { action } => mirror::run(action),
        Cmd::Worker(_) | Cmd::Mcp | Cmd::RemoteServer => {
            Err(err("usage", "這個指令不能在這裡使用", "直接執行它"))
        }
    }
}
