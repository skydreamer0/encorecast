//! 區網控制：給 iPhone 捷徑與手機網頁用。預設關閉。
//! 網址含 128 位元隨機密鑰，知道網址的人才能控制；重設密鑰後舊網址立刻失效。
use crate::{
    engine,
    error::{Result, err},
    i18n, invoke, renderer,
    store::{self, Config, Remote},
};
use serde_json::{Value, json};
use std::{
    io::{Read, Write},
    net::{IpAddr, SocketAddr, TcpListener, TcpStream},
    os::windows::process::CommandExt,
    process::{Command, Stdio},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        mpsc,
    },
    thread,
    time::{Duration, Instant},
};

const LOCK: &str = "remote.lock";
const STEP: u64 = 5;
/// 已簽章的通用捷徑（名稱, 內容），由 `assets/make_shortcut.py` 產生；不含網址或密鑰。
/// 名稱就是匯入後的捷徑名稱，也是對 Siri 說的話。還沒有這種語言的捷徑時，手機頁不顯示 Siri 那一段。
fn shortcut() -> Option<(&'static str, &'static [u8])> {
    match i18n::now().code {
        "zh-TW" => Some(("控制音響", include_bytes!("../assets/siri.shortcut"))),
        _ => None,
    }
}
static STARTING: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicUsize = AtomicUsize::new(0);

#[derive(clap::Subcommand)]
pub enum Action {
    /// Turn on and return the address for the phone
    On {
        #[arg(long)]
        port: Option<u16>,
    },
    /// Turn off
    Off,
    /// Show whether it is on, and the current address
    Status,
    /// QR code of the address, as an SVG path
    Qr,
    /// Replace the secret key; existing shortcuts need the new address
    Reset,
}

fn token() -> Result<String> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    let mut b = [0u8; 16];
    unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .map_err(|e| {
            err(
                "internal",
                t!("Could not create a secret key: {why}", why = e),
                t!("Try once more"),
            )
        })?;
    Ok(b.iter().map(|x| format!("{x:02x}")).collect())
}

/// 只聽連到音響的那張網卡，不對 VPN 或其他網路開放。
fn ip() -> Result<IpAddr> {
    let cfg = Config::load()?;
    let d = cfg
        .devices
        .iter()
        .find(|d| Some(&d.id) == cfg.default_device.as_ref())
        .or(cfg.devices.first())
        .ok_or_else(|| {
            err(
                "device_not_found",
                t!("There is no speaker yet"),
                t!("Run `encorecast add <speaker IP>` first"),
            )
        })?;
    renderer::local_ip(renderer::host(&d.location))
}

fn status() -> Result<Value> {
    let c = Remote::load()?;
    let on = store::held(LOCK)?;
    let url = if on {
        Some(format!("http://{}:{}/{}/", ip()?, c.port, c.token))
    } else {
        None
    };
    Ok(json!({"on": on, "enabled": c.enabled, "port": c.port, "url": url}))
}

fn on(port: Option<u16>) -> Result<Value> {
    let ip = ip()?;
    let mut c = Remote::load()?;
    if store::held(LOCK)? {
        if port.is_none_or(|p| p == c.port) {
            return status();
        }
        off()?;
    }
    c.port = port.unwrap_or(c.port);
    if c.token.is_empty() {
        c.token = token()?;
    }
    if let Some((pid, name)) = engine::port_owner(c.port) {
        return Err(err(
            "port_busy",
            t!(
                "Port {port} is in use by {name} (PID {pid})",
                port = c.port,
                name = name,
                pid = pid
            ),
            t!("Pick another port with --port and allow it in the firewall"),
        ));
    }
    c.enabled = true;
    c.save()?;
    crate::keep_pipes_private();
    let mut cmd = Command::new(std::env::current_exe()?);
    cmd.arg("__remote")
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null());
    cmd.creation_flags(crate::DETACH | crate::BREAKAWAY)
        .spawn()
        .or_else(|_| cmd.creation_flags(crate::DETACH).spawn())?;
    let end = Instant::now() + Duration::from_secs(8);
    while Instant::now() < end {
        if TcpStream::connect_timeout(&SocketAddr::new(ip, c.port), Duration::from_millis(300))
            .is_ok()
        {
            return status();
        }
        thread::sleep(Duration::from_millis(100));
    }
    off()?;
    Err(err(
        "internal",
        t!("Phone control did not start"),
        t!("Try another port with --port"),
    ))
}

fn off() -> Result<Value> {
    let mut c = Remote::load()?;
    c.enabled = false;
    c.save()?;
    let end = Instant::now() + Duration::from_secs(8);
    while store::held(LOCK)? {
        if Instant::now() > end {
            return Err(err(
                "internal",
                t!("Phone control did not turn off in time"),
                t!("Run `encorecast remote off` again"),
            ));
        }
        thread::sleep(Duration::from_millis(100));
    }
    status()
}

pub fn run(a: Action) -> Result<Value> {
    match a {
        Action::On { port } => on(port),
        Action::Off => off(),
        Action::Status => status(),
        Action::Reset => {
            let mut c = Remote::load()?;
            c.token = token()?;
            c.save()?;
            status()
        }
        Action::Qr => {
            let s = status()?;
            let Some(url) = s["url"].as_str() else {
                return Err(err(
                    "usage",
                    t!("Phone control is off"),
                    t!("Run `encorecast remote on` first"),
                ));
            };
            let q = qrcode::QrCode::new(url)
                .map_err(|e| err("internal", e.to_string(), t!("Try once more")))?;
            let n = q.width();
            let path: String = q
                .to_colors()
                .iter()
                .enumerate()
                .filter(|(_, c)| **c == qrcode::Color::Dark)
                .map(|(i, _)| format!("M{} {}h1v1h-1z", i % n, i / n))
                .collect();
            Ok(json!({"url": url, "size": n, "path": path}))
        }
    }
}

/// 背景伺服器。設定檔改成關閉就結束；換網路後自動改聽新的 IP。
pub fn serve() -> Result<()> {
    let mut lock = store::lock(LOCK)?;
    for _ in 0..20 {
        if lock.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
        lock = store::lock(LOCK)?;
    }
    if lock.is_none() {
        return Ok(());
    }
    let mut bound: Option<(SocketAddr, TcpListener)> = None;
    let mut next = Instant::now();
    loop {
        if Instant::now() >= next {
            next = Instant::now() + Duration::from_millis(500);
            let c = Remote::load()?;
            if !c.enabled {
                return Ok(());
            }
            if let Ok(ip) = ip() {
                let want = SocketAddr::new(ip, c.port);
                if bound.as_ref().is_none_or(|b| b.0 != want) {
                    bound = TcpListener::bind(want)
                        .and_then(|l| l.set_nonblocking(true).map(|()| (want, l)))
                        .ok();
                }
            }
        }
        match bound.as_ref().map(|b| b.1.accept()) {
            Some(Ok((s, _))) if OPEN.load(Ordering::Relaxed) < 16 => {
                OPEN.fetch_add(1, Ordering::Relaxed);
                thread::spawn(move || {
                    let _ = handle(s);
                    OPEN.fetch_sub(1, Ordering::Relaxed);
                });
            }
            Some(Ok(_)) => {}
            _ => thread::sleep(Duration::from_millis(40)),
        }
    }
}

fn handle(mut s: TcpStream) -> std::io::Result<()> {
    s.set_nonblocking(false)?;
    s.set_write_timeout(Some(Duration::from_secs(5)))?;
    let end = Instant::now() + Duration::from_secs(5);
    let (mut buf, mut tmp) = (vec![], [0u8; 1024]);
    while !buf.windows(4).any(|w| w == b"\r\n\r\n") {
        let left = end.saturating_duration_since(Instant::now());
        if left.is_zero() || buf.len() > 8192 {
            return Ok(());
        }
        s.set_read_timeout(Some(left))?;
        match s.read(&mut tmp)? {
            0 => return Ok(()),
            n => buf.extend_from_slice(&tmp[..n]),
        }
    }
    let head = String::from_utf8_lossy(&buf);
    let mut first = head.lines().next().unwrap_or("").split(' ');
    let (method, path) = (first.next().unwrap_or(""), first.next().unwrap_or(""));
    let path = path.split('?').next().unwrap_or("");
    let secret = Remote::load().map(|c| c.token).unwrap_or_default();
    let mut download = String::new();
    let (code, kind, body) = match path.trim_start_matches('/').split_once('/') {
        Some((t, rest)) if same(t, &secret) && matches!(method, "GET" | "POST") => {
            i18n::refresh();
            if rest == "shortcut"
                && let Some((name, file)) = shortcut()
            {
                let name: String = name.bytes().map(|b| format!("%{b:02X}")).collect();
                download = format!(
                    "Content-Disposition: attachment; filename*=UTF-8''{name}.shortcut\r\n"
                );
                (200, "application/octet-stream", file.to_vec())
            } else if rest == "icon" {
                let png = include_bytes!("../app/src-tauri/icons/phone.png");
                (200, "image/png", png.to_vec())
            } else if rest.is_empty() {
                (200, "text/html", page().into_bytes())
            } else {
                let (code, text) = act(rest.trim_end_matches('/'));
                (code, "text/plain", text.into_bytes())
            }
        }
        _ => (404, "text/plain", t!("Not found").into()),
    };
    write!(
        s,
        "HTTP/1.1 {code} X\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n{download}\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; img-src 'self' data:; frame-ancestors 'none'\r\n\r\n",
        body.len()
    )?;
    s.write_all(&body)
}

/// 不因相同字元的多寡而有時間差。
fn same(a: &str, b: &str) -> bool {
    !b.is_empty()
        && a.len() == b.len()
        && a.bytes().zip(b.bytes()).fold(0, |x, (a, b)| x | (a ^ b)) == 0
}

fn cmd(a: &[&str]) -> Result<Value> {
    invoke(&a.iter().map(ToString::to_string).collect::<Vec<_>>())
}

/// 回覆一句話，Siri 可以直接念出來。
fn act(what: &str) -> (u16, String) {
    let r = match what.split('/').collect::<Vec<_>>()[..] {
        ["play"] => play(),
        ["stop"] => cmd(&["stop"]).map(|_| t!("Stopped")),
        ["listen"] => listen(),
        ["music", what @ ("play" | "pause" | "next" | "previous")] => {
            cmd(&["music", what]).map(|_| t!("Done"))
        }
        ["cover"] => cmd(&["music", "status", "--cover"])
            .map(|v| v["cover"].as_str().unwrap_or("").to_string()),
        ["status"] => say_status(),
        ["state"] => state().map(|v| v.to_string()),
        ["volume", v] => volume(v),
        ["say", words] => say(&unescape(words)),
        ["scene", s] => scene(&unescape(s), false),
        ["auto", s] => scene(&unescape(s), true),
        _ => return (404, t!("Not found")),
    };
    match r {
        Ok(t) => (200, t),
        Err(e) => (if e.code == "usage" { 400 } else { 502 }, e.message),
    }
}

fn play() -> Result<String> {
    let s = cmd(&["status"])?;
    if s["phase"] == "playing" {
        return Ok(t!("Already playing"));
    }
    begin(&s, || cmd(&["start"]), |_| t!("Playback started"))
}

/// 手機頁的播放鍵：連上音響，音樂沒在播就接著播。
fn listen() -> Result<String> {
    let go = || {
        cmd(&["start"])?;
        if cmd(&["music", "status"])?["playing"] == true {
            return Ok(Value::Null);
        }
        cmd(&["music", "play"])
    };
    begin(&cmd(&["status"])?, go, |_| t!("Playback started"))
}

fn scene(name: &str, auto: bool) -> Result<String> {
    let mut a = vec!["scene".to_string(), "run".into()];
    if auto {
        a.push("--auto".into());
    }
    a.extend(["--".into(), name.into()]);
    // 停止類的場景在連接途中也要有效。
    if crate::scene::load()?.iter().any(|s| s.stop && s.is(name)) {
        return Ok(invoke(&a)?["message"]
            .as_str()
            .map_or_else(|| t!("Stopped"), Into::into));
    }
    begin(
        &cmd(&["status"])?,
        move || invoke(&a),
        |v| v["message"].as_str().map_or_else(|| t!("Done"), Into::into),
    )
}

/// 連接最久要一分多鐘，超過 8 秒就先回覆，讓它在背景繼續。
fn begin(
    s: &Value,
    job: impl FnOnce() -> Result<Value> + Send + 'static,
    say: fn(&Value) -> String,
) -> Result<String> {
    // 連接中再按一次不能重來，否則永遠連不上。
    if s["phase"] == "starting" || STARTING.swap(true, Ordering::SeqCst) {
        return Ok(t!("Connecting to the speaker"));
    }
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let r = job();
        STARTING.store(false, Ordering::SeqCst);
        let _ = tx.send(r);
    });
    match rx.recv_timeout(Duration::from_secs(8)) {
        Ok(r) => r.map(|v| say(&v)),
        Err(_) => Ok(t!("Connecting to the speaker, please wait")),
    }
}

fn volume(v: &str) -> Result<String> {
    let to = match v {
        "up" | "down" => {
            let now = cmd(&["volume"])?["volume"].as_u64().unwrap_or(0);
            if v == "up" {
                (now + STEP).min(100)
            } else {
                now.saturating_sub(STEP)
            }
        }
        _ => v.parse().ok().filter(|n| *n <= 100).ok_or_else(|| {
            err(
                "usage",
                t!("The volume must be a whole number from 0 to 100"),
                t!("Use another number"),
            )
        })?,
    };
    let r = cmd(&["volume", &to.to_string()])?;
    Ok(t!("Volume {n}", n = r["volume"]))
}

/// 聽得懂的說法，和介面語言無關。新增語言時加在各行後面：英文字母的整個字才算，其他文字包含就算。
const STOP: &[&str] = &[
    "停",
    "關",
    "暫停",
    "不要播",
    "別播",
    "stop",
    "pause",
    "off",
    "quit",
    "don't play",
    "dont play",
    "do not play",
];
const DOWN: &[&str] = &[
    "小聲",
    "小一點",
    "降低",
    "調低",
    "太大聲",
    "quieter",
    "softer",
    "down",
    "lower",
    "decrease",
    "too loud",
];
const UP: &[&str] = &[
    "大聲",
    "大一點",
    "提高",
    "調高",
    "太小聲",
    "louder",
    "up",
    "higher",
    "raise",
    "increase",
    "too quiet",
    "too soft",
];
const ASK: &[&str] = &[
    "狀態",
    "多少",
    "有沒有",
    "嗎",
    "status",
    "what",
    "what's",
    "is",
    "how",
];
const PLAY: &[&str] = &["播", "放", "開", "play", "start", "resume", "on", "begin"];

/// 只留小寫的字，前後加空白，才能比對整個字。
fn plain(words: &str) -> String {
    let w: String = words
        .to_lowercase()
        .replace('’', "'")
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || c == '\'' {
                c
            } else {
                ' '
            }
        })
        .collect();
    format!(" {} ", w.split_whitespace().collect::<Vec<_>>().join(" "))
}
fn has(words: &str, any: &[&str]) -> bool {
    any.iter().any(|w| {
        if w.is_ascii() {
            words.contains(&format!(" {} ", w.to_lowercase()))
        } else {
            words.contains(w)
        }
    })
}

/// 一個捷徑聽懂全部指令。聽不懂時不動作，只說明可以怎麼說。
fn say(words: &str) -> Result<String> {
    let words = &plain(words);
    // 「不要播放」不能當成「播放」，「stop the morning music」也不能當成早晨場景。
    let stop = has(words, STOP);
    if let Some(s) = crate::scene::load()?
        .iter()
        .find(|s| (s.stop || !stop) && has(words, &s.names()))
    {
        return scene(&s.id, false);
    }
    if stop {
        return cmd(&["stop"]).map(|_| t!("Stopped"));
    }
    if let Some(n) = number(words) {
        return volume(&n.to_string());
    }
    if has(words, DOWN) {
        return volume("down");
    }
    if has(words, UP) {
        return volume("up");
    }
    if has(words, ASK) {
        return say_status();
    }
    if has(words, PLAY) {
        return play();
    }
    Err(err(
        "usage",
        t!("You can say: play, stop, louder, quieter, or volume twenty"),
        t!("Say it another way"),
    ))
}

/// 「volume twenty five」這種寫成英文字的數字，只在 volume、to、at 後面才算。
fn english_number(words: &str) -> Option<u32> {
    const SMALL: [&str; 20] = [
        "zero",
        "one",
        "two",
        "three",
        "four",
        "five",
        "six",
        "seven",
        "eight",
        "nine",
        "ten",
        "eleven",
        "twelve",
        "thirteen",
        "fourteen",
        "fifteen",
        "sixteen",
        "seventeen",
        "eighteen",
        "nineteen",
    ];
    const TENS: [&str; 8] = [
        "twenty", "thirty", "forty", "fifty", "sixty", "seventy", "eighty", "ninety",
    ];
    let find = |list: &[&str], w: &str| list.iter().position(|x| *x == w).map(|i| i as u32);
    let all: Vec<&str> = words.split_whitespace().collect();
    (0..all.len())
        .filter(|i| matches!(all[*i], "volume" | "to" | "at"))
        .find_map(|i| match all[i + 1..] {
            ["hundred", ..] | ["a" | "one", "hundred", ..] => Some(100),
            [a, ..] if find(&SMALL, a).is_some() => find(&SMALL, a),
            [a, ref rest @ ..] => {
                let one = rest
                    .first()
                    .and_then(|b| find(&SMALL, b))
                    .filter(|n| (1..10).contains(n));
                Some(find(&TENS, a)? * 10 + 20 + one.unwrap_or(0))
            }
            [] => None,
        })
}

/// 取出 0 到 100 的音量，聽寫可能給「20」或「二十」。超過 100 原樣交給 volume() 拒絕。
fn number(words: &str) -> Option<u32> {
    let digits: String = words
        .chars()
        .skip_while(|c| !c.is_ascii_digit())
        .take_while(char::is_ascii_digit)
        .collect();
    if !digits.is_empty() {
        return Some(digits.parse().unwrap_or(u32::MAX));
    }
    if let Some(n) = english_number(words) {
        return Some(n);
    }
    // 「大聲一點」的「一」不是音量，中文數字只在「音量」或「到」後面才算。
    let at = words
        .rfind('到')
        .map(|i| i + "到".len())
        .or(words.rfind("音量").map(|i| i + "音量".len()))?;
    let digit = |c| "零一二三四五六七八九".chars().position(|d| d == c);
    let run: Vec<char> = words[at..]
        .chars()
        .map(|c| if c == '兩' { '二' } else { c })
        .take_while(|c| digit(*c).is_some() || matches!(c, '十' | '百'))
        .collect();
    let one = |c: &char| digit(*c).map(|d| d as u32);
    match run[..] {
        ['百'] | ['一', '百'] => Some(100),
        ['十'] => Some(10),
        ['十', b] => Some(10 + one(&b)?),
        [a, '十'] => Some(one(&a)? * 10),
        [a, '十', b] => Some(one(&a)? * 10 + one(&b)?),
        [a] if !words[at..].contains('點') => one(&a),
        _ => None,
    }
}

fn unescape(s: &str) -> String {
    let (b, mut out, mut i) = (s.as_bytes(), vec![], 0);
    while i < b.len() {
        let hex = (b[i] == b'%')
            .then(|| s.get(i + 1..i + 3))
            .flatten()
            .and_then(|h| u8::from_str_radix(h, 16).ok());
        out.push(hex.unwrap_or(b[i]));
        i += if hex.is_some() { 3 } else { 1 };
    }
    String::from_utf8_lossy(&out).into_owned()
}

fn say_status() -> Result<String> {
    let s = state()?;
    let text = s["text"].as_str().unwrap_or("");
    Ok(match s["volume"].as_u64() {
        Some(v) => t!("{text}, volume {n}", text = text, n = v),
        None => t!("{text}, but the speaker is not responding", text = text),
    })
}

/// 手機頁用的狀態。
fn state() -> Result<Value> {
    let s = cmd(&["status"])?;
    let text = match s["phase"].as_str().unwrap_or("") {
        "playing" if s["source_silent"] == true => {
            t!("Connected, but the computer is not playing any sound")
        }
        "playing" => t!("Playing"),
        "starting" => t!("Connecting to the speaker"),
        "reconnecting" => t!("Reconnecting"),
        "failed" => t!(
            "Interrupted. {why}",
            why = s["error"]["message"].as_str().unwrap_or("")
        ),
        _ => t!("Not playing"),
    };
    let scenes: Vec<Value> = crate::scene::load()?
        .iter()
        .map(|s| json!({"id": s.id, "name": s.name}))
        .collect();
    // 音響沒回應時會等比較久，兩個一起問。
    let (volume, music) = thread::scope(|t| {
        let music = t.spawn(|| cmd(&["music", "status"]).ok());
        let volume = cmd(&["volume"]).ok().map(|v| v["volume"].clone());
        (volume, music.join().ok().flatten())
    });
    Ok(json!({
        "running": s["running"], "phase": s["phase"], "device": s["device"], "text": text,
        "volume": volume, "music": music, "scenes": scenes,
    }))
}

/// 樣式、圖示與音量滑桿和面板共用同一份檔案。
fn page() -> String {
    let panel = include_str!("../app/ui/index.html");
    let icons = panel
        .find("<svg hidden>")
        .and_then(|a| Some(&panel[a..a + panel[a..].find("</svg>")? + 6]))
        .unwrap_or("");
    include_str!("remote.html")
        .replace("/*SHARED_CSS*/", include_str!("../app/ui/shared.css"))
        .replace("<!--ICONS-->", icons)
        .replace("/*VOLUME_JS*/", include_str!("../app/ui/volume.js"))
        .replace("/*I18N_JS*/", include_str!("../app/ui/i18n.js"))
        .replace("/*LANG*/", i18n::now().code)
        .replace("/*SIRI*/", shortcut().map_or("", |s| s.0))
        // 放在 <script> 裡，不能出現結尾標記。
        .replace("/*TEXTS*/{}", &i18n::table_json().replace("</", "<\\/"))
}

#[cfg(test)]
mod tests {
    use super::{ASK, DOWN, PLAY, STOP, UP, has, number, plain, unescape};

    #[test]
    fn shortcut_is_signed() {
        // iPhone 不收未簽章的捷徑。
        assert!(include_bytes!("../assets/siri.shortcut").starts_with(b"AEA1"));
    }

    #[test]
    fn hears_english_and_chinese() {
        for (words, want) in [
            ("Don’t play", STOP),
            ("Turn it off, please.", STOP),
            ("不要播放", STOP),
            ("Turn it down", DOWN),
            ("That's too loud", DOWN),
            ("Louder!", UP),
            ("Is it playing?", ASK),
            ("What's the volume", ASK),
            ("Play some music", PLAY),
            ("播放", PLAY),
        ] {
            let first = [STOP, DOWN, UP, ASK, PLAY]
                .into_iter()
                .find(|l| has(&plain(words), l));
            assert_eq!(first, Some(want), "{words}");
        }
        // 字裡面剛好有 on、up 不算。
        assert!(
            ![STOP, UP, PLAY]
                .iter()
                .any(|l| has(&plain("a song for supper"), l))
        );
    }

    #[test]
    fn hears_volume() {
        for (words, want) in [
            ("音量20", Some(20)),
            ("音量二十", Some(20)),
            ("音量調到十五", Some(15)),
            ("調到二十五", Some(25)),
            ("音量五", Some(5)),
            ("音量一百", Some(100)),
            ("大聲一點", None),
            ("音量大一點", None),
            ("音量調大聲一點", None),
            ("播放", None),
            ("Volume 20%", Some(20)),
            ("volume twenty-five", Some(25)),
            ("Turn it down to five.", Some(5)),
            ("set the volume to twelve", Some(12)),
            ("volume one hundred", Some(100)),
            ("volume ninety", Some(90)),
            ("turn the volume up", None),
            ("one more song", None),
        ] {
            assert_eq!(number(&plain(words)), want, "{words}");
        }
        assert_eq!(unescape("%E6%92%AD%E6%94%BE%2"), "播放%2");
    }
}
