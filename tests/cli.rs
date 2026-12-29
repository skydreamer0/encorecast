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
    /// 只有網址含這段文字時，播放時間才會前進。
    accepts: String,
    reject_set_uri: bool,
    log: Vec<String>,
}
struct Rig {
    home: PathBuf,
    addr: String,
    port: u16,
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
            sp,
        }
    }
    /// 用管線讀取輸出；背景程式若佔住管線，這裡會卡住。
    fn run(&self, args: &[&str]) -> (i32, Value) {
        let engine = PathBuf::from(env!("CARGO_BIN_EXE_tingbo"))
            .parent()
            .unwrap()
            .join("examples/fake_engine.exe");
        let o = Command::new(env!("CARGO_BIN_EXE_tingbo"))
            .args(args)
            .arg("--json")
            .env("TINGBO_HOME", &self.home)
            .env("TINGBO_ENGINE", engine)
            .env("TINGBO_FAKE_AUDIO", "1")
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
    assert!(get(&key).1.contains("<title>聽播"));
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
    assert!(get(&key).1.contains("function createDial"));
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
    let mut p = Command::new(env!("CARGO_BIN_EXE_tingbo"))
        .arg("mcp")
        .env("TINGBO_HOME", &r.home)
        .env("TINGBO_FAKE_AUDIO", "1")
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
        (Some(2), 18)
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
