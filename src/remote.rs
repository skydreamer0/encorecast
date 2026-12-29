//! 區網控制：給 iPhone 捷徑與手機網頁用。預設關閉。
//! 網址含 128 位元隨機密鑰，知道網址的人才能控制；重設密鑰後舊網址立刻失效。
use crate::{
    engine,
    error::{Result, err},
    invoke, renderer,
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
/// 已簽章的通用捷徑，由 `assets/make_shortcut.py` 產生；不含網址或密鑰。
const SHORTCUT: &[u8] = include_bytes!("../assets/siri.shortcut");
static STARTING: AtomicBool = AtomicBool::new(false);
static OPEN: AtomicUsize = AtomicUsize::new(0);

#[derive(clap::Subcommand)]
pub enum Action {
    /// 開啟，並回傳手機要用的網址
    On {
        #[arg(long)]
        port: Option<u16>,
    },
    /// 關閉
    Off,
    /// 是否開啟，以及目前的網址
    Status,
    /// 網址的 QR code（SVG 路徑）
    Qr,
    /// 換一組密鑰；已做好的捷徑要更新網址
    Reset,
}

fn token() -> Result<String> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    let mut b = [0u8; 16];
    unsafe { BCryptGenRandom(None, &mut b, BCRYPT_USE_SYSTEM_PREFERRED_RNG) }
        .ok()
        .map_err(|e| err("internal", format!("無法產生密鑰：{e}"), "再試一次"))?;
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
                "還沒有音響",
                "先執行 `tingbo add <音響的 IP>`",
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
            format!("連接埠 {} 正被 {name}（PID {pid}）使用", c.port),
            "用 --port 換一個連接埠（防火牆也要允許）",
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
        "手機控制沒有成功開啟",
        "用 --port 換一個連接埠再試",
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
                "手機控制沒有在時限內關閉",
                "再執行一次 `tingbo remote off`",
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
                    "手機控制還沒開啟",
                    "先執行 `tingbo remote on`",
                ));
            };
            let q =
                qrcode::QrCode::new(url).map_err(|e| err("internal", e.to_string(), "再試一次"))?;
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
    let (code, kind, body) = match path.trim_start_matches('/').split_once('/') {
        Some((t, rest)) if same(t, &secret) && matches!(method, "GET" | "POST") => {
            if rest == "shortcut" {
                (200, "application/octet-stream", SHORTCUT.to_vec())
            } else if rest.is_empty() {
                (200, "text/html", page().into_bytes())
            } else {
                let (code, text) = act(rest.trim_end_matches('/'));
                (code, "text/plain", text.into_bytes())
            }
        }
        _ => (404, "text/plain", "找不到".into()),
    };
    // 檔名就是匯入後的捷徑名稱，也是對 Siri 說的話。
    let file = if kind == "application/octet-stream" {
        "Content-Disposition: attachment; filename*=UTF-8''%E6%8E%A7%E5%88%B6%E9%9F%B3%E9%9F%BF.shortcut\r\n"
    } else {
        ""
    };
    write!(
        s,
        "HTTP/1.1 {code} X\r\nContent-Type: {kind}; charset=utf-8\r\nContent-Length: {}\r\nConnection: close\r\n{file}\
         Cache-Control: no-store\r\nReferrer-Policy: no-referrer\r\nX-Content-Type-Options: nosniff\r\n\
         Content-Security-Policy: default-src 'none'; style-src 'unsafe-inline'; script-src 'unsafe-inline'; connect-src 'self'; frame-ancestors 'none'\r\n\r\n",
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
        ["stop"] => cmd(&["stop"]).map(|_| "已停止".into()),
        ["status"] => say_status(),
        ["state"] => state().map(|v| v.to_string()),
        ["volume", v] => volume(v),
        ["say", words] => say(&unescape(words)),
        ["scene", s] => scene(&unescape(s), false),
        ["auto", s] => scene(&unescape(s), true),
        _ => return (404, "找不到".into()),
    };
    match r {
        Ok(t) => (200, t),
        Err(e) => (if e.code == "usage" { 400 } else { 502 }, e.message),
    }
}

fn play() -> Result<String> {
    let s = cmd(&["status"])?;
    if s["phase"] == "playing" {
        return Ok("已經在播放".into());
    }
    begin(&s, vec!["start".into()], |_| "開始播放".into())
}

fn scene(name: &str, auto: bool) -> Result<String> {
    let mut a = vec!["scene".to_string(), "run".into()];
    if auto {
        a.push("--auto".into());
    }
    a.extend(["--".into(), name.into()]);
    // 停止類的場景在連接途中也要有效。
    if crate::scene::load()?
        .iter()
        .any(|s| s.stop && (s.id == name || s.name == name))
    {
        return Ok(invoke(&a)?["message"].as_str().unwrap_or("已停止").into());
    }
    begin(&cmd(&["status"])?, a, |v| {
        v["message"].as_str().unwrap_or("完成").into()
    })
}

/// 連接最久要一分多鐘，超過 8 秒就先回覆，讓它在背景繼續。
fn begin(s: &Value, args: Vec<String>, say: fn(&Value) -> String) -> Result<String> {
    // 連接中再按一次不能重來，否則永遠連不上。
    if s["phase"] == "starting" || STARTING.swap(true, Ordering::SeqCst) {
        return Ok("正在連接音響".into());
    }
    let (tx, rx) = mpsc::channel();
    thread::spawn(move || {
        let r = invoke(&args);
        STARTING.store(false, Ordering::SeqCst);
        let _ = tx.send(r);
    });
    match rx.recv_timeout(Duration::from_secs(8)) {
        Ok(r) => r.map(|v| say(&v)),
        Err(_) => Ok("正在連接音響，請等一下".into()),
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
        _ => v
            .parse()
            .ok()
            .filter(|n| *n <= 100)
            .ok_or_else(|| err("usage", "音量要是 0 到 100 的整數", "換一個數字"))?,
    };
    let r = cmd(&["volume", &to.to_string()])?;
    Ok(format!("音量 {}", r["volume"]))
}

/// 一個捷徑聽懂全部指令。聽不懂時不動作，只說明可以怎麼說。
fn say(words: &str) -> Result<String> {
    if let Some(s) = crate::scene::load()?
        .iter()
        .find(|s| words.contains(&s.name))
    {
        return scene(&s.id, false);
    }
    let has = |any: &[&str]| any.iter().any(|w| words.contains(w));
    // 「不要播放」不能當成「播放」。
    if has(&["停", "關", "暫停", "不要播", "別播"]) {
        return cmd(&["stop"]).map(|_| "已停止".into());
    }
    if let Some(n) = number(words) {
        return volume(&n.to_string());
    }
    if has(&["小聲", "小一點", "降低", "調低", "太大聲"]) {
        return volume("down");
    }
    if has(&["大聲", "大一點", "提高", "調高", "太小聲"]) {
        return volume("up");
    }
    if has(&["狀態", "多少", "有沒有", "嗎"]) {
        return say_status();
    }
    if has(&["播", "放", "開"]) {
        return play();
    }
    Err(err(
        "usage",
        "可以說：播放、停止、大聲一點、小聲一點，或音量二十",
        "換個說法",
    ))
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
        Some(v) => format!("{text}，音量 {v}"),
        None => format!("{text}，音響沒有回應"),
    })
}

/// 手機頁用的狀態。
fn state() -> Result<Value> {
    let s = cmd(&["status"])?;
    let text = match s["phase"].as_str().unwrap_or("") {
        "playing" if s["source_silent"] == true => "已連上音響，但電腦沒有播放聲音".into(),
        "playing" => "正在播放".into(),
        "starting" => "正在連接音響".into(),
        "reconnecting" => "正在重新連線".into(),
        "failed" => format!("已中斷。{}", s["error"]["message"].as_str().unwrap_or("")),
        _ => "沒有在播放".to_string(),
    };
    let scenes: Vec<Value> = crate::scene::load()?
        .iter()
        .map(|s| json!({"id": s.id, "name": s.name}))
        .collect();
    let volume = cmd(&["volume"]).ok().map(|v| v["volume"].clone());
    Ok(
        json!({"running": s["running"], "phase": s["phase"], "text": text, "volume": volume, "scenes": scenes}),
    )
}

/// 旋鈕與面板共用同一份檔案。
fn page() -> String {
    include_str!("remote.html")
        .replace("/*DIAL_CSS*/", include_str!("../app/ui/dial.css"))
        .replace("/*DIAL_JS*/", include_str!("../app/ui/dial.js"))
}

#[cfg(test)]
mod tests {
    use super::{number, unescape};

    #[test]
    fn shortcut_is_signed() {
        // iPhone 不收未簽章的捷徑。
        assert!(super::SHORTCUT.starts_with(b"AEA1"));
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
        ] {
            assert_eq!(number(words), want, "{words}");
        }
        assert_eq!(unescape("%E6%92%AD%E6%94%BE%2"), "播放%2");
    }
}
