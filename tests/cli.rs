//! 用模擬音響跑完整流程。不碰真實音響與音訊裝置。
use serde_json::Value;
use std::{
    io::{Read, Write},
    net::TcpListener,
    path::PathBuf,
    process::Command,
    sync::{Arc, Mutex},
    thread,
    time::{Duration, Instant},
};

#[derive(Default)]
struct Speaker {
    uri: String,
    playing: Option<Instant>,
    volume: u32,
    /// 只有偶數刻度，收到奇數就取小一格。
    coarse: bool,
    /// 依序收到的音量。
    volumes: Vec<u32>,
    /// 只有網址含這段文字時，播放時間才會前進。
    accepts: String,
    reject_set_uri: bool,
    log: Vec<String>,
}
struct Rig {
    home: PathBuf,
    addr: String,
    port: u16,
    lang: &'static str,
    sp: Arc<Mutex<Speaker>>,
}

fn free_port() -> u16 {
    TcpListener::bind("127.0.0.1:0")
        .unwrap()
        .local_addr()
        .unwrap()
        .port()
}

fn between<'a>(s: &'a str, a: &str, b: &str) -> &'a str {
    s.split_once(a)
        .and_then(|x| x.1.split_once(b))
        .map_or("", |x| x.0)
}

fn answer(sp: &Mutex<Speaker>, req: &str) -> (u16, String) {
    if req.starts_with("GET /description.xml") {
        return (200, include_str!("fixtures/onyx.xml").into());
    }
    if req.starts_with("GET") {
        return (404, String::new());
    }
    let head = req.to_lowercase();
    let action = between(&head, "soapaction: \"", "\"")
        .split('#')
        .nth(1)
        .unwrap_or("")
        .to_string();
    let mut s = sp.lock().unwrap();
    s.log.push(action.clone());
    let body = match action.as_str() {
        "getprotocolinfo" => {
            "<Sink>http-get:*:audio/L16;rate=44100;channels=2:DLNA.ORG_PN=LPCM</Sink>".into()
        }
        "setavtransporturi" if s.reject_set_uri => return (
            500,
            "<e><errorCode>714</errorCode><errorDescription>Illegal MIME</errorDescription></e>"
                .into(),
        ),
        "setavtransporturi" => {
            s.uri = between(req, "<CurrentURI>", "</CurrentURI>").into();
            String::new()
        }
        "play" => {
            s.playing = Some(Instant::now());
            String::new()
        }
        "stop" => {
            s.playing = None;
            String::new()
        }
        "setvolume" => {
            s.volume = between(req, "<DesiredVolume>", "<").parse().unwrap();
            let v = s.volume;
            s.volumes.push(v);
            if s.coarse {
                s.volume = v / 2 * 2;
            }
            String::new()
        }
        "getvolume" => format!("<CurrentVolume>{}</CurrentVolume>", s.volume),
        "gettransportinfo" => format!(
            "<CurrentTransportState>{}</CurrentTransportState>",
            if s.playing.is_some() {
                "PLAYING"
            } else {
                "STOPPED"
            }
        ),
        "getpositioninfo" => {
            let t = match s.playing {
                Some(p) if s.uri.ends_with(&s.accepts) => p.elapsed().as_secs(),
                Some(_) => 1,
                None => 0,
            };
            format!(
                "<TrackURI>{}</TrackURI><RelTime>0:00:{t:02}</RelTime>",
                s.uri
            )
        }
        _ => return (500, "<e/>".into()),
    };
    (200, format!("<Envelope><Body>{body}</Body></Envelope>"))
}

impl Rig {
    fn new(name: &str, sp: Speaker) -> Self {
        let home = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
            .join(format!("{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&home);
        let l = TcpListener::bind("127.0.0.1:0").unwrap();
        let addr = format!("http://{}/description.xml", l.local_addr().unwrap());
        let sp = Arc::new(Mutex::new(sp));
        let s2 = sp.clone();
        thread::spawn(move || {
            for c in l.incoming().flatten() {
                let s = s2.clone();
                thread::spawn(move || {
                    let mut c = c;
                    c.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
                    let (mut buf, mut tmp) = (vec![], [0u8; 8192]);
                    loop {
                        let text = String::from_utf8_lossy(&buf).into_owned();
                        if let Some((h, b)) = text.split_once("\r\n\r\n") {
                            let want =
                                between(&(h.to_lowercase() + "\r\n"), "content-length: ", "\r\n")
                                    .parse()
                                    .unwrap_or(0);
                            if b.len() >= want {
                                let (code, body) = answer(&s, &text);
                                let _ = write!(
                                    c,
                                    "HTTP/1.1 {code} X\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                                    body.len()
                                );
                                return;
                            }
                        }
                        match c.read(&mut tmp) {
                            Ok(n) if n > 0 => buf.extend_from_slice(&tmp[..n]),
                            _ => return,
                        }
                    }
                });
            }
        });
        Self {
            home,
            addr,
            port: free_port(),
            lang: "zh-TW",
            sp,
        }
    }
    /// 用管線讀取輸出；背景程式若佔住管線，這裡會卡住。
    fn run(&self, args: &[&str]) -> (i32, Value) {
        let engine = PathBuf::from(env!("CARGO_BIN_EXE_encorecast"))
            .parent()
            .unwrap()
            .join("examples/fake_engine.exe");
        let o = Command::new(env!("CARGO_BIN_EXE_encorecast"))
            .args(args)
            .arg("--json")
            .env("ENCORECAST_HOME", &self.home)
            .env("USERPROFILE", &self.home)
            .env("ENCORECAST_LANG", self.lang)
            .env("ENCORECAST_ENGINE", engine)
            .env("ENCORECAST_FAKE_AUDIO", "1")
            .output()
            .unwrap();
        let out = String::from_utf8(o.stdout).unwrap();
        let v = serde_json::from_str(&out).unwrap_or_else(|e| {
            panic!(
                "不是單一 JSON：{e}\n{out}\n{}",
                String::from_utf8_lossy(&o.stderr)
            )
        });
        (o.status.code().unwrap(), v)
    }
    fn start(&self, extra: &[&str]) -> (i32, Value) {
        let p = self.port.to_string();
        self.run(&[&["start", "--device", &self.addr, "--port", &p], extra].concat())
    }
}
impl Drop for Rig {
    fn drop(&mut self) {
        self.run(&["remote", "off"]);
        self.run(&["stop"]);
    }
}

#[test]
fn start_status_stop_are_idempotent() {
    let r = Rig::new(
        "basic",
        Speaker {
            volume: 30,
            ..Default::default()
        },
    );
    let (c, v) = r.start(&["--volume", "15"]);
    assert_eq!(
        (
            c,
            &v["data"]["phase"],
            &v["data"]["format"],
            &v["data"]["verified"]
        ),
        (0, &"playing".into(), &"lpcm".into(), &true.into()),
        "{v}"
    );
    assert_eq!(r.sp.lock().unwrap().volume, 15);
    let (c, v) = r.start(&[]);
    assert_eq!((c, &v["data"]["already_running"]), (0, &true.into()), "{v}");
    assert_eq!(r.run(&["status"]).1["data"]["running"], true);
    assert_eq!(r.run(&["stop"]).1["data"]["was_running"], true);
    assert!(r.sp.lock().unwrap().playing.is_none());
    assert_eq!(r.run(&["stop"]).1["data"]["was_running"], false);
    // 引擎也要一起結束，連接埠才會釋放。
    assert!(TcpListener::bind(("127.0.0.1", r.port)).is_ok());
}

#[test]
fn falls_back_when_time_is_stuck_and_remembers() {
    let r = Rig::new(
        "fallback",
        Speaker {
            accepts: "U32maxNotChunked".into(),
            ..Default::default()
        },
    );
    r.run(&["add", &r.addr]);
    let (c, v) = r.start(&[]);
    assert_eq!((c, &v["data"]["format"]), (0, &"lpcm-sized".into()), "{v}");
    assert_eq!(
        r.run(&["devices"]).1["data"]["devices"][0]["format"],
        "lpcm-sized"
    );
}

#[test]
fn reports_stalled_and_rejected() {
    let r = Rig::new(
        "stalled",
        Speaker {
            accepts: "never".into(),
            ..Default::default()
        },
    );
    let (c, v) = r.start(&["--format", "lpcm"]);
    assert_eq!(
        (c, &v["error"]["code"]),
        (5, &"playback_stalled".into()),
        "{v}"
    );
    assert_eq!(r.run(&["status"]).1["data"]["phase"], "failed");
    r.sp.lock().unwrap().reject_set_uri = true;
    let (c, v) = r.start(&[]);
    assert_eq!(
        (c, &v["error"]["code"]),
        (3, &"device_rejected".into()),
        "{v}"
    );
}

#[test]
fn reconnects_then_yields_to_other_source() {
    let r = Rig::new("reconnect", Speaker::default());
    assert_eq!(r.start(&[]).0, 0);
    r.sp.lock().unwrap().playing = None;
    let end = Instant::now() + Duration::from_secs(15);
    while r.run(&["status"]).1["data"]["reconnects"] != 1 {
        assert!(Instant::now() < end, "沒有自動重連");
        thread::sleep(Duration::from_millis(300));
    }
    let stops = |r: &Rig| {
        r.sp.lock()
            .unwrap()
            .log
            .iter()
            .filter(|a| *a == "stop")
            .count()
    };
    let before = stops(&r);
    r.sp.lock().unwrap().uri = "http://192.0.2.99/other.mp3".into();
    let end = Instant::now() + Duration::from_secs(10);
    while r.run(&["status"]).1["data"]["running"] == true {
        assert!(Instant::now() < end, "沒有讓出音響");
        thread::sleep(Duration::from_millis(300));
    }
    assert_eq!(r.run(&["status"]).1["data"]["error"]["code"], "taken_over");
    assert_eq!(stops(&r), before, "不可以停掉別人的播放");
}

#[test]
fn errors_are_machine_readable() {
    let r = Rig::new("errors", Speaker::default());
    let (c, v) = r.run(&["volume", "999"]);
    assert_eq!((c, &v["error"]["code"]), (2, &"usage".into()));
    let (c, v) = r.run(&["add", "http://127.0.0.1:1/description.xml"]);
    assert_eq!((c, &v["error"]["code"]), (3, &"device_unreachable".into()));
    let (c, v) = r.start(&["--source", "nope"]);
    assert_eq!((c, &v["error"]["code"]), (6, &"source_not_found".into()));
    let hold = TcpListener::bind(("127.0.0.1", r.port)).unwrap();
    let (c, v) = r.start(&[]);
    assert_eq!((c, &v["error"]["code"]), (4, &"port_busy".into()), "{v}");
    drop(hold);
    let (_, v) = r.run(&["schema"]);
    assert!(
        v["data"]["commands"]
            .as_array()
            .unwrap()
            .iter()
            .any(|c| c["name"] == "start")
    );
    // 下一層的指令也要列出來；內部使用的不列。
    let named = |list: &Value, name: &str| {
        let list = list.as_array().unwrap();
        list.iter().find(|c| c["name"] == name).cloned()
    };
    let scene = named(&v["data"]["commands"], "scene").unwrap();
    assert!(named(&scene["subcommands"], "tick").is_none());
    let run = named(&scene["subcommands"], "run").unwrap();
    assert!(named(&run["args"], "--auto").is_some() && named(&run["args"], "--port").is_none());
    let set = named(&scene["subcommands"], "set").unwrap();
    for a in ["--volume", "--minutes", "--at", "--days", "--fade-in"] {
        assert!(named(&set["args"], a).is_some(), "{a}");
    }
    assert!(named(&v["data"]["commands"], "awake").is_some());
}

fn http(url: &str, path: &str) -> (u16, String) {
    let addr = between(url, "http://", "/");
    let mut c = std::net::TcpStream::connect(addr).unwrap();
    write!(c, "GET {path} HTTP/1.1\r\nHost: x\r\n\r\n").unwrap();
    let mut b = vec![];
    c.read_to_end(&mut b).unwrap();
    let t = String::from_utf8_lossy(&b);
    let (h, b) = t.split_once("\r\n\r\n").unwrap();
    (h[9..12].parse().unwrap(), b.into())
}

#[test]
fn phone_control_needs_the_secret() {
    let r = Rig::new(
        "remote",
        Speaker {
            volume: 20,
            ..Default::default()
        },
    );
    assert_eq!(
        r.run(&["remote", "on"]).1["error"]["code"],
        "device_not_found"
    );
    r.run(&["add", &r.addr]);
    assert_eq!(r.run(&["remote", "status"]).1["data"]["on"], false);
    let port = free_port().to_string();
    let (c, v) = r.run(&["remote", "on", "--port", &port]);
    let url = v["data"]["url"].as_str().unwrap_or_default().to_string();
    assert_eq!((c, url.len() > 50), (0, true), "{v}");
    let key = format!("/{}/", url.split('/').nth(3).unwrap());
    // 最後一碼要和真密鑰不同。
    let wrong = if &key[32..33] == "0" { "1" } else { "0" };
    let get = |p: &str| http(&url, p);
    for p in [
        "/",
        "/stop",
        "/x/stop",
        "//stop",
        &key[..20],
        &format!("{}{wrong}/stop", &key[..32]),
    ] {
        assert_eq!(get(p).0, 404, "{p}");
    }
    assert_eq!(get(&format!("{key}__worker")).0, 404);
    // Windows 上取出的檔案可能是 CRLF。
    let page = get(&key).1.replace("\r\n", "\n");
    assert!(page.contains("translatePage(\"zh-TW\",{\n"));
    assert_eq!(get(&format!("{key}volume/12")), (200, "音量 12".into()));
    assert_eq!(get(&format!("{key}volume/up")), (200, "音量 17".into()));
    assert_eq!(get(&format!("{key}volume/101")).0, 400);
    assert_eq!(get(&format!("{key}volume/--help")).0, 400);
    assert_eq!(r.sp.lock().unwrap().volume, 17);
    assert_eq!(
        get(&format!("{key}status")),
        (200, "沒有在播放，音量 17".into())
    );
    let v: Value = serde_json::from_str(&get(&format!("{key}state")).1).unwrap();
    assert_eq!((&v["running"], &v["volume"]), (&false.into(), &17.into()));
    assert_eq!(v["music"]["title"], "Fake Song");
    let page = get(&key).1;
    assert!(page.contains("function volume(") && page.contains("id=\"i-pause\""));
    assert!(!page.contains("/*SHARED_CSS*/") && !page.contains("<!--ICONS-->"));
    assert_eq!(get(&format!("{key}music/pause")).0, 200);
    std::fs::write(r.home.join("fake.paused"), "").unwrap();
    let v: Value = serde_json::from_str(&get(&format!("{key}state")).1).unwrap();
    assert_eq!(v["music"]["playing"], false, "電腦端暫停，手機要看得到");
    std::fs::remove_file(r.home.join("fake.paused")).unwrap();
    assert_eq!(get(&format!("{key}music/play")).0, 200);
    assert_eq!(get(&format!("{key}music/--help")).0, 404);
    assert_eq!(get(&format!("{key}cover")).0, 200);
    let say = |w: &str| get(&format!("{key}say/{w}"));
    assert_eq!(say("%E9%9F%B3%E9%87%8F20"), (200, "音量 20".into()));
    assert_eq!(say("%E5%B0%8F%E8%81%B2%E4%B8%80%E9%BB%9E").1, "音量 15");
    assert_eq!(say("%E5%A4%A9%E6%B0%A3").0, 400);
    assert_eq!(r.sp.lock().unwrap().volume, 15);
    assert_eq!(
        say("%E5%87%BA%E9%96%80"),
        (200, "已停止".into()),
        "場景名稱要優先"
    );
    assert_eq!(get(&format!("{key}scene/--help")).0, 400);
    assert_eq!(get(&format!("{key}auto/away")), (200, "已停止".into()));
    assert_eq!(
        get(&format!("{key}auto/away")).1,
        "已停止",
        "停止不受重複限制"
    );
    assert_eq!(get(&format!("{key}shortcut")).0, 200);
    assert_eq!(get("/shortcut").0, 404);
    assert_eq!(get(&format!("{key}stop")), (200, "已停止".into()));
    assert!(r.run(&["remote", "qr"]).1["data"]["size"].as_u64().unwrap() > 20);
    r.run(&["remote", "reset"]);
    assert_eq!(get(&format!("{key}status")).0, 404, "舊網址要失效");
    assert_eq!(r.run(&["remote", "off"]).1["data"]["on"], false);
    assert!(TcpListener::bind(("127.0.0.1", port.parse::<u16>().unwrap())).is_ok());
}

#[test]
fn mcp_drives_the_same_commands() {
    let r = Rig::new(
        "mcp",
        Speaker {
            volume: 20,
            ..Default::default()
        },
    );
    r.run(&["add", &r.addr]);
    let mut p = Command::new(env!("CARGO_BIN_EXE_encorecast"))
        .arg("mcp")
        .env("ENCORECAST_HOME", &r.home)
        .env("USERPROFILE", &r.home)
        .env("ENCORECAST_LANG", "en")
        .env("ENCORECAST_FAKE_AUDIO", "1")
        .stdin(std::process::Stdio::piped())
        .stdout(std::process::Stdio::piped())
        .spawn()
        .unwrap();
    let mut out = std::io::BufRead::lines(std::io::BufReader::new(p.stdout.take().unwrap()));
    let mut input = p.stdin.take().unwrap();
    let mut ask = |m: &str| -> Value {
        writeln!(input, "{m}").unwrap();
        serde_json::from_str(&out.next().unwrap().unwrap()).unwrap()
    };
    let v = ask(
        r#"{"jsonrpc":"2.0","id":1,"method":"initialize","params":{"protocolVersion":"2025-06-18"}}"#,
    );
    assert_eq!(v["result"]["protocolVersion"], "2025-06-18");
    // 通知沒有回覆，下一行就是 id 2。
    let v = ask(
        "{\"jsonrpc\":\"2.0\",\"method\":\"notifications/initialized\"}\n{\"jsonrpc\":\"2.0\",\"id\":2,\"method\":\"tools/list\"}",
    );
    assert_eq!(
        (
            v["id"].as_i64(),
            v["result"]["tools"].as_array().unwrap().len()
        ),
        (Some(2), 20)
    );
    let mut tool = |n: &str, a: &str| {
        ask(&format!(r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"{n}","arguments":{a}}}}}"#))["result"].clone()
    };
    assert_eq!(
        tool("set_volume", r#"{"level":11}"#)["structuredContent"]["volume"],
        11
    );
    assert_eq!(tool("status", "{}")["structuredContent"]["running"], false);
    let v = tool("start", r#"{"source":"nope"}"#);
    assert_eq!(
        (&v["isError"], &v["structuredContent"]["code"]),
        (&true.into(), &"source_not_found".into())
    );
    // 改場景只存設定，不會播放。
    let v = tool(
        "set_scene",
        r#"{"scene":"morning","volume":14,"minutes":45,"at":"07:30","days":"weekdays","fade_in":10}"#,
    );
    assert_eq!(v["isError"], false, "{v}");
    let v = tool("scenes", "{}")["structuredContent"]["scenes"][1].clone();
    assert_eq!(
        (&v["volume"], &v["minutes"], &v["at"], &v["fade_in"]),
        (&14.into(), &45.into(), &"07:30".into(), &10.into())
    );
    assert_eq!(v["days"].as_array().unwrap().len(), 5, "{v}");
    for bad in [
        r#"{"scene":"morning","volume":101}"#,
        r#"{"scene":"morning","fade_in":61}"#,
        r#"{"scene":"morning","days":"someday"}"#,
        r#"{"scene":"morning","at":"7am"}"#,
        r#"{"volume":5}"#,
    ] {
        assert_eq!(tool("set_scene", bad)["isError"], true, "{bad}");
    }
    assert_eq!(
        tool("scenes", "{}")["structuredContent"]["scenes"][1],
        v,
        "失敗的不能改到設定"
    );
    assert_eq!(
        tool("set_scene", r#"{"scene":"morning","at":"off"}"#)["isError"],
        false
    );
    assert_eq!(tool("status", "{}")["structuredContent"]["running"], false);
    assert_eq!(r.sp.lock().unwrap().volume, 11);
    assert_eq!(tool("__worker", "{}")["isError"], true);
    assert_eq!(ask("oops")["error"]["code"], -32700);
    drop(input);
    assert!(p.wait().unwrap().success());
}

#[test]
fn scenes_play_stop_and_do_not_interrupt() {
    let r = Rig::new(
        "scene",
        Speaker {
            volume: 30,
            ..Default::default()
        },
    );
    r.run(&["add", &r.addr]);
    let vol = || r.sp.lock().unwrap().volume;
    assert_eq!(r.run(&["scene", "set", "home", "--at", "25:00"]).0, 2);
    assert_eq!(r.run(&["scene", "set", "回家", "--volume", "12"]).0, 0);
    let (c, v) = r.start(&["--volume", "20"]);
    assert_eq!(c, 0, "{v}");
    // 正在聽的時候自動觸發：不改音量；再觸發一次算重複。
    let v = r.run(&["scene", "run", "home", "--auto"]).1;
    assert_eq!((&v["data"]["done"], vol()), (&false.into(), 20), "{v}");
    let v = r.run(&["scene", "run", "home", "--auto"]).1;
    assert!(v["data"]["message"].as_str().unwrap().contains("略過"));
    // 自己按就照做，而且到時間會自動停並還原音量。
    let (c, v) = r.run(&["scene", "run", "睡前"]);
    assert_eq!((c, vol(), &v["data"]["music"]), (0, 8, &true.into()), "{v}");
    std::fs::write(r.home.join("stop.at"), "1").unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(40);
    while r.run(&["status"]).1["data"]["running"] == true {
        assert!(std::time::Instant::now() < end, "沒有自動停止");
        std::thread::sleep(std::time::Duration::from_millis(300));
    }
    assert_eq!(
        (r.run(&["status"]).1["data"]["phase"].clone(), vol()),
        ("stopped".into(), 8)
    );
    assert_eq!(r.run(&["scene", "run", "x"]).1["error"]["code"], "usage");
}

#[test]
fn scene_days_are_kept_and_checked() {
    let r = Rig::new("days", Speaker::default());
    let days = |v: &Value| {
        let d = v.as_array().unwrap().iter().map(|d| d.as_str().unwrap());
        d.collect::<Vec<_>>().join(",")
    };
    // 舊的場景檔沒有星期，也沒有漸強。
    std::fs::create_dir_all(&r.home).unwrap();
    let file = r.home.join("scenes.json");
    std::fs::write(
        &file,
        r#"[{"id":"morning","name":"早晨","stop":false,"volume":11,"minutes":60,"at":"07:30","last_auto":0,"last_day":""}]"#,
    )
    .unwrap();
    let list = || r.run(&["scene", "list"]).1["data"]["scenes"][0].clone();
    assert_eq!(days(&list()["days"]), "mon,tue,wed,thu,fri,sat,sun");
    let set = |a: &[&str]| r.run(&[&["scene", "set", "morning"], a].concat());
    assert_eq!(set(&["--days", "weekdays"]).0, 0);
    assert_eq!(days(&list()["days"]), "mon,tue,wed,thu,fri");
    let (c, v) = set(&["--days", "someday"]);
    assert_eq!((c, &v["error"]["code"]), (2, &"usage".into()));
    // 改別的設定不影響星期。
    set(&["--volume", "12"]);
    let s = list();
    assert_eq!(
        (days(&s["days"]), &s["volume"], &s["at"]),
        ("mon,tue,wed,thu,fri".into(), &12.into(), &"07:30".into())
    );
}

#[test]
fn schedule_retries_after_a_failure() {
    let r = Rig::new("tick", Speaker::default());
    // 沒有可用的音響，開始播放一定失敗。
    let (h, m) = {
        let o = Command::new("cmd")
            .args(["/c", "echo %TIME%"])
            .output()
            .unwrap();
        let t = String::from_utf8_lossy(&o.stdout).trim().to_string();
        let p: Vec<String> = t.split(':').map(|x| x.trim().to_string()).collect();
        (p[0].parse::<u32>().unwrap(), p[1].parse::<u32>().unwrap())
    };
    r.run(&["add", "192.0.2.1"]);
    r.run(&["scene", "set", "home", "--at", "00:00"]);
    let file = r.home.join("scenes.json");
    let mut v: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    v[0]["at"] = format!("{h:02}:{m:02}").into();
    v[0]["last_day"] = "".into();
    v[3]["at"] = v[0]["at"].clone();
    std::fs::write(&file, v.to_string()).unwrap();
    let (c, t) = r.run(&["scene", "tick"]);
    let ran = t["data"]["ran"].as_array().unwrap();
    assert_eq!((c, ran.len()), (0, 2), "一個失敗，另一個照樣執行：{t}");
    assert!(ran[0]["error"].is_object() && ran[1]["done"] == true, "{t}");
    let v: Value = serde_json::from_slice(&std::fs::read(&file).unwrap()).unwrap();
    assert_eq!(v[0]["last_day"], "", "失敗的要能再試");
    assert_ne!(v[3]["last_day"], "");
}

#[test]
fn screen_plays_along_without_restarting_the_speaker() {
    let r = Rig::new("output", Speaker::default());
    let (c, v) = r.start(&["--source", "Fake Output"]);
    assert_eq!(c, 0, "{v}");
    let set = |a: &[&str]| r.run(&[&["output", "set"], a].concat());
    let all = r.run(&["output", "list"]).1["data"]["outputs"].clone();
    assert_eq!(all[1]["on"], false, "預設不出聲：{all}");
    assert_eq!(set(&["Fake Output", "--state", "on"]).0, 2, "來源會回授");
    assert_eq!(set(&["Fake Screen", "--delay", "20000"]).0, 2);
    assert_eq!(set(&["Fake Screen", "--state", "on"]).0, 0);
    let until = |want: Value| {
        let end = std::time::Instant::now() + std::time::Duration::from_secs(8);
        loop {
            let s = r.run(&["status"]).1["data"].clone();
            if s["outputs"] == want {
                return s;
            }
            assert!(std::time::Instant::now() < end, "{s}");
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    };
    let s = until(serde_json::json!({"screen": "playing"}));
    assert_eq!(
        (&s["phase"], &s["reconnects"]),
        (&"playing".into(), &0.into())
    );
    let v = set(&["Fake Screen", "--delay", "2500"]).1;
    assert_eq!(
        (&v["data"]["output"]["on"], &v["data"]["output"]["delay_ms"]),
        (&true.into(), &2500.into())
    );
    assert_eq!(set(&["Fake Screen", "--state", "off"]).0, 0);
    until(serde_json::json!({}));
}

#[test]
fn align_sets_the_delay_and_restores_on_failure() {
    let r = Rig::new("align", Speaker::default());
    let go = |mic: &[&str]| r.run(&[&["output", "align", "Fake Screen"], mic].concat());
    let file = || std::fs::read_to_string(r.home.join("outputs.json")).unwrap();
    assert_eq!(go(&["--mic", "Fake"]).0, 2, "沒在播放");
    let (c, v) = r.start(&["--source", "Fake Output"]);
    assert_eq!(c, 0, "{v}");
    r.run(&["output", "set", "Fake Screen", "--volume", "12"]);
    let before = file();
    assert_eq!(go(&[]).0, 2, "還沒選麥克風");
    assert_eq!(
        go(&["--mic", "none"]).1["error"]["code"],
        "source_not_found"
    );
    assert_eq!(file(), before);
    let (c, v) = go(&["--mic", "Fake"]);
    let o = &v["data"]["output"];
    assert_eq!(
        (c, &o["delay_ms"], &o["on"], &o["volume"]),
        (0, &3520.into(), &true.into(), &12.into()),
        "{v}"
    );
    // 音響落後變多時要提醒，也不能照舊對齊。背景程式會覆寫狀態，所以多試幾次。
    let sp = r.home.join("state.json");
    let late = |cmd: &[&str], hit: &dyn Fn(&Value) -> bool| {
        (0..20).any(|_| {
            let mut v: Value = serde_json::from_slice(&std::fs::read(&sp).unwrap()).unwrap();
            v["drift"] = 6.into();
            std::fs::write(&sp, v.to_string()).unwrap();
            hit(&r.run(cmd).1)
        })
    };
    assert_eq!(
        r.run(&["output", "list"]).1["data"]["outputs"][1]["realign"],
        false
    );
    assert!(late(
        &["output", "list"],
        &|v| v["data"]["outputs"][1]["realign"] == true
    ));
    assert!(late(
        &["output", "align", "Fake Screen"],
        &|v| v["error"]["code"] == "playback_stalled"
    ));
    // 下次記得麥克風；量到一半失敗要還原。
    assert_eq!(r.run(&["output", "list"]).1["data"]["mic"], "Fake Mic");
    let before = file();
    let p = r.home.join("state.json");
    std::thread::scope(|s| {
        let t = s.spawn(|| go(&[]));
        for _ in 0..40 {
            if let Ok(mut v) =
                serde_json::from_slice::<Value>(&std::fs::read(&p).unwrap_or_default())
            {
                v["reconnects"] = 9.into();
                let _ = std::fs::write(&p, v.to_string());
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        let (_, v) = t.join().unwrap();
        // 若一開始就讀到 9，兩次相同會成功；兩種結果都不能留下試驗用的延遲。
        assert!(
            v["ok"] == true || v["error"]["code"] == "playback_stalled",
            "{v}"
        );
    });
    assert_eq!(file(), before);
}

#[test]
fn sleep_stops_after_this_song() {
    let r = Rig::new("sleep", Speaker::default());
    assert_eq!(r.run(&["sleep", "30"]).0, 2, "沒在播放");
    let (c, v) = r.start(&["--source", "Fake Output"]);
    assert_eq!(c, 0, "{v}");
    for bad in ["0", "601", "x"] {
        assert_eq!(r.run(&["sleep", bad]).0, 2);
    }
    assert!(r.run(&["sleep", "30"]).1["data"]["sleep"]["until"].is_u64());
    assert!(r.run(&["status"]).1["data"]["sleep"]["until"].is_u64());
    assert_eq!(r.run(&["sleep", "off"]).1["data"]["sleep"], Value::Null);
    assert_eq!(r.run(&["music", "status"]).1["data"]["title"], "Fake Song");
    assert_eq!(
        r.run(&["sleep", "track"]).1["data"]["sleep"]["after_track"],
        true
    );
    std::thread::sleep(std::time::Duration::from_secs(1));
    assert_eq!(
        r.run(&["status"]).1["data"]["running"],
        true,
        "同一首不能停"
    );
    std::fs::write(r.home.join("fake.track"), "Next Song").unwrap();
    let end = std::time::Instant::now() + std::time::Duration::from_secs(8);
    loop {
        let s = r.run(&["status"]).1["data"].clone();
        if s["running"] == false {
            assert_eq!(s["phase"], "stopped", "{s}");
            break;
        }
        assert!(std::time::Instant::now() < end, "{s}");
        std::thread::sleep(std::time::Duration::from_millis(200));
    }
}

#[test]
fn buffer_moves_aligned_outputs_and_is_remembered() {
    let r = Rig::new("buffer", Speaker::default());
    assert_eq!(r.run(&["buffer"]).1["data"]["seconds"], 2);
    assert_eq!(r.run(&["buffer", "3"]).0, 2);
    r.run(&["output", "set", "Fake Screen", "--delay", "3500"]);
    let delay = || r.run(&["output", "list"]).1["data"]["outputs"][1]["delay_ms"].clone();
    assert_eq!(r.run(&["buffer", "5"]).1["data"]["seconds"], 5);
    assert_eq!(delay(), 6500);
    assert_eq!(r.run(&["buffer", "5"]).0, 0);
    assert_eq!(delay(), 6500, "同一個值不能再移一次");
    // 播放中更換：一定要重連，睡眠定時要留著。舊版的狀態沒有緩衝欄位，也要能換。
    let (c, v) = r.start(&["--source", "Fake Output"]);
    assert_eq!(c, 0, "{v}");
    r.run(&["sleep", "30"]);
    let p = r.home.join("state.json");
    let state = || serde_json::from_slice::<Value>(&std::fs::read(&p).unwrap()).unwrap();
    assert_eq!(state()["buffer"], 5);
    let mut old = state();
    old["buffer"] = 0.into();
    std::fs::write(&p, old.to_string()).unwrap();
    let v = r.run(&["buffer", "8"]).1;
    assert_eq!(v["data"]["phase"], "playing", "{v}");
    assert_eq!(state()["buffer"], 8);
    assert!(r.run(&["status"]).1["data"]["sleep"]["until"].is_u64());
    r.run(&["stop"]);
    r.run(&["buffer", "2"]);
    assert_eq!(
        (r.run(&["buffer"]).1["data"]["seconds"].clone(), delay()),
        (2.into(), 3500.into())
    );
}

impl Rig {
    /// 等 `status` 符合條件。
    fn until(&self, what: &str, hit: impl Fn(&Value) -> bool) -> Value {
        let end = Instant::now() + Duration::from_secs(15);
        loop {
            let s = self.run(&["status"]).1["data"].clone();
            if hit(&s) {
                return s;
            }
            assert!(Instant::now() < end, "{what}：{s}");
            thread::sleep(Duration::from_millis(200));
        }
    }
}

#[test]
fn computer_stays_awake_only_while_sound_plays() {
    let r = Rig::new("awake", Speaker::default());
    assert_eq!(r.run(&["awake"]).1["data"]["enabled"], true, "預設開啟");
    assert_eq!(r.run(&["awake", "maybe"]).0, 2);
    let (c, v) = r.start(&[]);
    assert_eq!(c, 0, "{v}");
    let held = |s: &Value| s["awake"] == true;
    r.until("播放時要阻止", held);
    // 播放中改設定，馬上生效。
    assert_eq!(r.run(&["awake", "off"]).1["data"]["enabled"], false);
    r.until("關掉就解除", |s| !held(s));
    r.run(&["awake", "on"]);
    r.until("再打開", held);
    // 接著音響但沒有聲音，不能整晚不睡。
    r.peak("0");
    let s = r.until("安靜就解除", |s| !held(s));
    assert_eq!(s["running"], true);
    r.peak("0.5");
    r.until("又有聲音", held);
    r.run(&["stop"]);
    let state = std::fs::read(r.home.join("state.json")).unwrap();
    let state: Value = serde_json::from_slice(&state).unwrap();
    assert_eq!(
        (&state["phase"], &state["awake"]),
        (&"stopped".into(), &false.into())
    );
}

/// 早晨：音量 20，漸強 `fade` 分鐘（測試時一分鐘縮成一秒）。
fn fade_rig(name: &str, fade: &str) -> Rig {
    let r = Rig::new(
        name,
        Speaker {
            volume: 30,
            ..Default::default()
        },
    );
    r.run(&["add", &r.addr]);
    let v = r.run(&[
        "scene",
        "set",
        "morning",
        "--volume",
        "20",
        "--fade-in",
        fade,
    ]);
    assert_eq!(v.1["data"]["scene"]["fade_in"].to_string(), fade);
    r
}
impl Rig {
    fn wake(&self) {
        let p = self.port.to_string();
        let (c, v) = self.run(&["scene", "run", "morning", "--port", &p]);
        assert_eq!(c, 0, "{v}");
    }
    fn volume(&self) -> u32 {
        self.sp.lock().unwrap().volume
    }
    fn volumes(&self) -> Vec<u32> {
        self.sp.lock().unwrap().volumes.clone()
    }
    /// 漸強到一半。
    fn halfway(&self) {
        self.until("要開始變大聲", |s| {
            s["fading_to"] == 20 && self.volume() >= 3
        });
    }
    /// 放棄之後，再過幾次調整的時間也沒有人動音量。
    fn stays(&self, want: u32) {
        let before = self.volumes();
        thread::sleep(Duration::from_secs(5));
        assert_eq!((self.volume(), self.volumes()), (want, before));
        assert_eq!(self.run(&["status"]).1["data"]["fading_to"], Value::Null);
        assert!(!self.home.join("fade.json").exists());
    }
}

#[test]
fn fade_in_rises_to_the_scene_volume() {
    let r = fade_rig("fade", "8");
    r.wake();
    r.until("要升到場景音量", |s| {
        s["fading_to"].is_null() && r.volume() == 20
    });
    let v = r.volumes();
    assert!(v[0] == 1 && v.is_sorted() && v.len() > 3, "{v:?}");
    assert_eq!(v.last(), Some(&20), "{v:?}");
    r.stays(20);
    // 正在聽的時候再按一次，不會先變小聲。
    r.run(&["volume", "15"]);
    r.wake();
    r.stays(20);
}

#[test]
fn fade_in_works_on_speakers_that_round() {
    let r = fade_rig("fade-coarse", "8");
    r.sp.lock().unwrap().coarse = true;
    r.wake();
    r.until("要升到場景音量", |s| {
        s["fading_to"].is_null() && r.volume() == 20
    });
    // 有人調過仍要放棄。
    r.run(&["stop"]);
    r.run(&["scene", "set", "morning", "--fade-in", "40"]);
    r.wake();
    r.halfway();
    r.sp.lock().unwrap().volume = 12;
    r.until("要放棄", |s| s["fading_to"].is_null());
    r.stays(12);
}

#[test]
fn cancelling_while_connecting_restores_the_volume() {
    let r = fade_rig("fade-cancel", "8");
    r.sp.lock().unwrap().accepts = "never".into();
    let connecting = |then: &[&str], want: u32| {
        thread::scope(|s| {
            let t = s.spawn(|| {
                let p = r.port.to_string();
                r.run(&["scene", "run", "morning", "--port", &p])
            });
            r.until("要先轉小聲", |_| r.volume() == 1);
            thread::sleep(Duration::from_millis(500));
            for a in [then, &["stop"]] {
                r.run(a);
            }
            assert_ne!(t.join().unwrap().0, 0);
        });
        r.stays(want);
    };
    connecting(&["status"], 30);
    // 連接途中自己調過，就以自己的為準，設成一樣的 1 也算。
    connecting(&["volume", "12"], 12);
    connecting(&["volume", "1"], 1);
}

#[test]
fn fade_in_yields_to_the_speaker_buttons() {
    let r = fade_rig("fade-knob", "40");
    r.wake();
    r.halfway();
    r.sp.lock().unwrap().volume = 9;
    r.until("要放棄", |s| s["fading_to"].is_null());
    r.stays(9);
}

/// 手機頁與面板開著時會一直讀音量：只讀不能打斷漸強，動了滑桿才放棄。
#[test]
fn fade_in_yields_to_the_phone_and_panel_sliders() {
    let r = fade_rig("fade-pages", "40");
    let port = free_port().to_string();
    let v = r.run(&["remote", "on", "--port", &port]).1;
    let url = v["data"]["url"].as_str().unwrap().to_string();
    let key = format!("/{}/", url.split('/').nth(3).unwrap());
    let phone = |p: &str| http(&url, &format!("{key}{p}"));
    r.wake();
    r.halfway();
    let id = r.run(&["status"]).1["data"]["device_id"].clone();
    let id = id.as_str().unwrap();
    let (before, end) = (r.volume(), Instant::now() + Duration::from_secs(5));
    while Instant::now() < end {
        assert_eq!(phone("state").0, 200);
        assert_eq!(r.run(&["volume", "--device", id]).0, 0);
        thread::sleep(Duration::from_millis(300));
    }
    assert!(r.volume() > before, "只是查看，漸強要繼續");
    assert!(r.volumes().is_sorted(), "{:?}", r.volumes());
    assert_eq!(phone("volume/6").0, 200);
    r.until("手機調了要放棄", |s| s["fading_to"].is_null());
    r.stays(6);
    // 面板滑桿送出的指令。
    r.run(&["stop"]);
    r.wake();
    r.halfway();
    r.run(&["volume", "7", "--device", id]);
    r.until("面板調了要放棄", |s| s["fading_to"].is_null());
    r.stays(7);
}

#[test]
fn fade_in_yields_to_a_volume_command() {
    let r = fade_rig("fade-same", "40");
    r.wake();
    r.halfway();
    // 只是查看不算；設成一模一樣的音量就算。
    r.run(&["volume"]);
    assert!(r.home.join("fade.json").exists());
    let now = r.volume().to_string();
    let v = r.run(&["volume", &now]).1["data"]["volume"].clone();
    r.until("要放棄", |s| s["fading_to"].is_null());
    r.stays(v.as_u64().unwrap() as u32);
}

#[test]
fn fade_in_yields_to_stop_and_other_scenes() {
    let r = fade_rig("fade-stop", "40");
    r.wake();
    r.halfway();
    r.run(&["stop"]);
    r.stays(r.volume());
    r.wake();
    r.halfway();
    r.run(&["scene", "run", "home"]);
    r.until("要放棄", |s| s["fading_to"].is_null());
    r.stays(15);
}

#[test]
fn fade_in_survives_a_buffer_change_and_restores_after_a_failure() {
    let r = fade_rig("fade-buffer", "40");
    r.wake();
    r.halfway();
    let before = r.volumes().len();
    assert_eq!(r.run(&["buffer", "5"]).0, 0);
    r.until("要接著升", |s| {
        s["fading_to"] == 20 && r.volumes().len() > before + 1
    });
    assert!(r.volumes().is_sorted(), "不能重新轉小聲：{:?}", r.volumes());
    r.run(&["stop"]);
    // 沒接上就還原，下次才不會幾乎沒聲音。
    {
        let mut s = r.sp.lock().unwrap();
        (s.volume, s.reject_set_uri) = (30, true);
    }
    let p = r.port.to_string();
    assert_ne!(r.run(&["scene", "run", "morning", "--port", &p]).0, 0);
    r.stays(30);
}

/// 已記住音響、開著自動連接、剛手動停止。
fn auto_rig(name: &str) -> Rig {
    let r = Rig::new(
        name,
        Speaker {
            volume: 35,
            ..Default::default()
        },
    );
    let (c, v) = r.start(&[]);
    assert_eq!(c, 0, "{v}");
    r.run(&["auto", "--state", "on", "--idle", "3"]);
    r.run(&["stop"]);
    r
}
impl Rig {
    fn tick(&self) -> Value {
        self.run(&["auto", "--tick", "--port", &self.port.to_string()])
            .1
    }
    fn peak(&self, p: &str) {
        std::fs::write(self.home.join("fake.peak"), p).unwrap();
    }
}

#[test]
fn auto_waits_after_manual_stop() {
    let r = auto_rig("auto-hold");
    assert_eq!(r.tick()["data"]["started"], false, "剛手動停止");
    assert_eq!(r.run(&["status"]).1["data"]["running"], false);
    // 安靜過一次之後可以；Spotify 沒在播的聲音不算。
    r.peak("0");
    assert_eq!(r.tick()["data"]["started"], false);
    assert!(!r.home.join("auto.hold").exists());
    r.peak("0.5");
    std::fs::write(r.home.join("fake.paused"), "").unwrap();
    assert_eq!(r.tick()["data"]["started"], false, "Spotify 沒在播");
}

#[test]
fn auto_connects_on_music_and_leaves_when_quiet() {
    let r = auto_rig("auto");
    let hold = r.home.join("auto.hold");
    std::fs::remove_file(&hold).unwrap();
    let v = r.tick();
    assert_eq!(v["data"]["started"], true, "{v}");
    assert_eq!(r.sp.lock().unwrap().volume, 20, "音量有上限");
    // 安靜太久就斷開，而且下次有音樂能馬上再接上。
    r.peak("0");
    let end = Instant::now() + Duration::from_secs(30);
    while r.run(&["status"]).1["data"]["running"] == true {
        assert!(Instant::now() < end, "應該要斷開");
        thread::sleep(Duration::from_millis(200));
    }
    assert!(!hold.exists());
    assert_eq!(r.run(&["status"]).1["data"]["phase"], "stopped");
}

#[test]
fn auto_retries_later_when_speaker_is_missing() {
    let r = auto_rig("auto-retry");
    let (hold, cfg) = (r.home.join("auto.hold"), r.home.join("config.json"));
    std::fs::remove_file(&hold).unwrap();
    let good = std::fs::read_to_string(&cfg).unwrap();
    std::fs::write(&cfg, good.replace(&r.addr, "http://127.0.0.1:9/x.xml")).unwrap();
    assert_eq!(r.tick()["ok"], false);
    assert!(hold.exists());
    std::fs::write(&cfg, good).unwrap();
    assert_eq!(r.tick()["data"]["started"], false, "還在等");
    r.run(&["auto", "--state", "off"]);
    std::fs::remove_file(&hold).unwrap();
    assert_eq!(r.tick()["data"]["active"], false, "已關閉");
}

/// 用假的使用者資料夾執行，不設定 ENCORECAST_HOME，才會走到搬移舊設定。
fn as_user(user: &std::path::Path, args: &[&str]) -> Value {
    let o = Command::new(env!("CARGO_BIN_EXE_encorecast"))
        .args(args)
        .arg("--json")
        .env_remove("ENCORECAST_HOME")
        .env_remove("ENCORECAST_LANG")
        .env("USERPROFILE", user)
        .env("ENCORECAST_FAKE_AUDIO", "1")
        .output()
        .unwrap();
    serde_json::from_slice(&o.stdout).unwrap()
}
fn old_user(name: &str) -> PathBuf {
    let user = PathBuf::from(env!("CARGO_TARGET_TMPDIR"))
        .join(format!("user-{name}-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&user);
    let old = user.join(".tingbo");
    std::fs::create_dir_all(&old).unwrap();
    for (f, text) in [
        (
            "config.json",
            r#"{"default_device":"d","devices":[{"id":"d","name":"Den","location":"http://127.0.0.1:9/x.xml"}],"buffer":5}"#,
        ),
        (
            "remote.json",
            r#"{"enabled":false,"port":5999,"token":"k"}"#,
        ),
        (
            "scenes.json",
            r#"[{"id":"home","name":"回家","volume":11}]"#,
        ),
        ("auto.json", r#"{"enabled":true,"idle":7}"#),
        ("hotkeys.off", ""),
        ("state.json", r#"{"phase":"playing"}"#),
        ("worker.lock", ""),
        ("remote.lock", ""),
    ] {
        std::fs::write(old.join(f), text).unwrap();
    }
    user
}

#[test]
fn old_settings_come_along_once() {
    let user = old_user("move");
    let (old, new) = (user.join(".tingbo"), user.join(".encorecast"));
    // 工作列程式一開啟就會同時執行好幾個指令。
    thread::scope(|s| {
        for _ in 0..8 {
            s.spawn(|| assert_eq!(as_user(&user, &["buffer"])["data"]["seconds"], 5));
        }
    });
    let mut names: Vec<_> = std::fs::read_dir(&user)
        .unwrap()
        .map(|e| e.unwrap().file_name().into_string().unwrap())
        .collect();
    names.sort();
    assert_eq!(names, [".encorecast", ".tingbo"], "不留暫存資料夾");
    for f in [
        "config.json",
        "remote.json",
        "scenes.json",
        "auto.json",
        "hotkeys.off",
    ] {
        assert_eq!(
            std::fs::read(old.join(f)).unwrap(),
            std::fs::read(new.join(f)).unwrap(),
            "{f}"
        );
    }
    assert!(!new.join("state.json").exists());
    let v = as_user(&user, &["scene", "list"]);
    assert_eq!(v["data"]["scenes"][0]["volume"], 11);
    // 之後各改各的。
    as_user(&user, &["buffer", "8"]);
    std::fs::write(old.join("config.json"), "{}").unwrap();
    assert_eq!(as_user(&user, &["buffer"])["data"]["seconds"], 8);
}

#[test]
fn old_version_must_quit_first() {
    let user = old_user("busy");
    let lock = std::fs::File::open(user.join(".tingbo/remote.lock")).unwrap();
    lock.lock().unwrap();
    let v = as_user(&user, &["status"]);
    assert_eq!(v["error"]["code"], "old_version_running", "{v}");
    assert!(!user.join(".encorecast").exists());
    drop(lock);
    assert_eq!(as_user(&user, &["buffer"])["data"]["seconds"], 5);
}

#[test]
fn a_new_user_starts_empty() {
    let user = old_user("new");
    std::fs::remove_dir_all(user.join(".tingbo")).unwrap();
    assert_eq!(as_user(&user, &["status"])["data"]["running"], false);
    assert_eq!(as_user(&user, &["buffer"])["data"]["seconds"], 2);
}

#[test]
fn english_works_end_to_end() {
    let mut r = Rig::new(
        "english",
        Speaker {
            volume: 20,
            ..Default::default()
        },
    );
    r.lang = "en";
    assert_eq!(
        r.run(&["scene", "run", "x"]).1["error"]["message"],
        "There is no scene “x”"
    );
    // 換了語言，內建場景用哪一種語言叫都可以，檔案也不會壞。
    assert_eq!(r.run(&["scene", "set", "回家", "--volume", "12"]).0, 0);
    r.lang = "zh-TW";
    let v = r.run(&["scene", "set", "bedtime", "--volume", "9"]).1;
    assert_eq!(v["data"]["scene"]["name"], "睡前", "{v}");
    r.lang = "en";
    let v = r.run(&["scene", "list"]).1["data"]["scenes"].clone();
    assert_eq!(
        (&v[0]["name"], &v[0]["volume"]),
        (&"Home".into(), &12.into())
    );
    assert_eq!(
        (&v[2]["name"], &v[2]["volume"]),
        (&"Bedtime".into(), &9.into())
    );

    r.run(&["add", &r.addr]);
    let port = free_port().to_string();
    let v = r.run(&["remote", "on", "--port", &port]).1;
    let url = v["data"]["url"].as_str().unwrap().to_string();
    let key = format!("/{}/", url.split('/').nth(3).unwrap());
    let get = |p: &str| http(&url, &format!("{key}{p}"));
    let page = get("").1;
    assert!(page.contains("translatePage(\"en\",{})"));
    assert!(page.contains("SIRI=\"\""), "還沒有英文捷徑");
    assert_eq!(get("shortcut").0, 404);
    assert_eq!(get("status"), (200, "Not playing, volume 20".into()));
    assert_eq!(get("say/Turn%20it%20down").1, "Volume 15");
    assert_eq!(get("say/volume%20twenty-five").1, "Volume 25");
    assert_eq!(get("say/don%E2%80%99t%20play").1, "Stopped");
    assert_eq!(get("say/I'm%20leaving").1, "Stopped");
    assert_eq!(get("say/Stop%20the%20morning%20music").1, "Stopped");
    assert_eq!(
        get("say/%E5%B0%8F%E8%81%B2%E4%B8%80%E9%BB%9E").1,
        "Volume 20"
    );
    assert_eq!(get("say/hello").0, 400);
}

#[test]
fn language_can_be_chosen() {
    let user = old_user("language");
    let run = |args: &[&str]| as_user(&user, args);
    let auto = run(&["language"])["data"].clone();
    assert_eq!(auto["setting"], "auto");
    assert_eq!(run(&["language", "EN"])["data"]["language"], "en");
    let v = run(&["scene", "run", "x"]);
    assert_eq!(v["error"]["message"], "There is no scene “x”");
    assert_eq!(run(&["language", "zh-TW"])["data"]["setting"], "zh-TW");
    let v = run(&["scene", "run", "x"]);
    assert_eq!(v["error"]["message"], "沒有「x」這個場景");
    assert_eq!(run(&["language", "xx"])["error"]["code"], "usage");
    assert_eq!(run(&["language", "auto"])["data"], auto);
    assert_eq!(run(&["language", "auto"])["ok"], true);
}
