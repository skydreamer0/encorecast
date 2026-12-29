//! 逐項檢查。只讀取，不修改設定；每個問題都附上做法。
use crate::{
    audio::{self, Endpoint},
    engine,
    error::{Error, Result},
    store::{self, Config},
};
use serde_json::{Value, json};
use std::{
    net::Ipv4Addr, os::windows::process::CommandExt, process::Command, thread, time::Duration,
};

fn check(id: &str, level: &str, detail: impl Into<String>, fix: Option<String>) -> Value {
    json!({"id": id, "status": level, "detail": detail.into(), "fix": fix})
}
fn bad(id: &str, e: &Error) -> Value {
    let mut c = check(id, "fail", &e.message, Some(e.fix.clone()));
    c["code"] = json!(e.code);
    c
}

/// 列出與引擎或連接埠有關的輸入規則，一行一條：動作|程式符合|遠端位址
const FIREWALL: &str = r#"$p=(New-Object -ComObject HNetCfg.FwPolicy2); foreach($r in $p.Rules){ if($r.Enabled -and $r.Direction -eq 1){ $a=[string]$r.ApplicationName; $isApp=$a -and ([Environment]::ExpandEnvironmentVariables($a) -ieq $env:ENCORECAST_FW_EXE); $isPort=(-not $a) -and $r.Protocol -eq 6 -and ((([string]$r.LocalPorts) -split ',') -contains $env:ENCORECAST_FW_PORT); if($isApp -or $isPort){ $act=if($r.Action -eq 1){'allow'}else{'block'}; "$act|$($r.RemoteAddresses)" } } }"#;

fn firewall(exe: &str, port: u16, speaker: &str) -> Value {
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", FIREWALL])
        .env("ENCORECAST_FW_EXE", exe)
        .env("ENCORECAST_FW_PORT", port.to_string())
        .creation_flags(engine::NO_WINDOW)
        .output();
    let Ok(o) = out
        .as_ref()
        .map(|o| String::from_utf8_lossy(&o.stdout).into_owned())
    else {
        return check(
            "firewall",
            "unknown",
            t!("Could not read the firewall rules"),
            None,
        );
    };
    judge(&o, port, speaker, out.is_ok_and(|o| o.status.success()))
}

/// 防火牆的遠端位址有多種寫法：`*`、`LocalSubnet`、單一 IP、`起-迄`、`IP/遮罩`、`IP/長度`。
fn covers(range: &str, ip: &str) -> bool {
    let n = |s: &str| s.parse::<Ipv4Addr>().ok().map(u32::from);
    let Some(ip) = n(ip) else { return false };
    if range == "*" || range.eq_ignore_ascii_case("LocalSubnet") {
        return true;
    }
    if let Some((a, b)) = range.split_once('-') {
        return n(a).zip(n(b)).is_some_and(|(a, b)| (a..=b).contains(&ip));
    }
    if let Some((a, m)) = range.split_once('/') {
        let mask = n(m).or_else(|| {
            m.parse::<u32>()
                .ok()
                .filter(|l| *l <= 32)
                .map(|l| u32::MAX.checked_shl(32 - l).unwrap_or(0))
        });
        return n(a).zip(mask).is_some_and(|(a, m)| a & m == ip & m);
    }
    n(range) == Some(ip)
}

fn judge(rules: &str, port: u16, speaker: &str, read_ok: bool) -> Value {
    if !read_ok {
        return check(
            "firewall",
            "unknown",
            t!("Could not read the firewall rules"),
            None,
        );
    }
    let applies = |l: &str, act: &str| {
        l.split_once('|')
            .is_some_and(|(a, r)| a == act && r.split(',').any(|x| covers(x.trim(), speaker)))
    };
    let fix = t!(
        "In Windows Firewall, allow inbound TCP {port} for swyh-rs-cli.exe, with {speaker} as the only remote address",
        port = port,
        speaker = speaker
    );
    if rules.lines().any(|l| applies(l, "block")) {
        check(
            "firewall",
            "fail",
            t!(
                "A firewall rule blocks the speaker from connecting; block rules win over allow rules"
            ),
            Some(t!(
                "Delete the rule that blocks swyh-rs-cli.exe. Then allow inbound TCP {port} for it, with {speaker} as the only remote address",
                port = port,
                speaker = speaker
            )),
        )
    } else if rules.lines().any(|l| applies(l, "allow")) {
        check(
            "firewall",
            "ok",
            t!("The speaker can connect to this computer"),
            None,
        )
    } else {
        check(
            "firewall",
            "warn",
            t!("No firewall rule allows the speaker to connect"),
            Some(fix),
        )
    }
}

pub fn run(want: Option<&str>, port: u16) -> Result<Value> {
    let mut cfg = Config::load()?;
    let mut out = vec![];
    let running = store::running()?;
    let engine_exe = engine::find(&cfg);
    let dev = crate::device(&mut cfg, want);
    let host = dev
        .as_ref()
        .map(|r| r.host().to_string())
        .unwrap_or_default();

    let fw = engine_exe
        .as_ref()
        .ok()
        .filter(|_| !host.is_empty())
        .map(|exe| {
            let (exe, host) = (exe.display().to_string(), host.clone());
            thread::spawn(move || firewall(&exe, port, &host))
        });
    match &engine_exe {
        Ok(p) => out.push(check("engine", "ok", p.display().to_string(), None)),
        Err(e) => out.push(bad("engine", e)),
    }
    match engine::port_owner(port) {
        None => out.push(check(
            "port",
            "ok",
            t!("Port {port} is free", port = port),
            None,
        )),
        Some(_) if running => out.push(check(
            "port",
            "ok",
            t!("EncoreCast is using port {port}", port = port),
            None,
        )),
        Some((pid, n)) => out.push(check(
            "port",
            "fail",
            t!(
                "Port {port} is in use by {name} (PID {pid})",
                port = port,
                name = n,
                pid = pid
            ),
            Some(t!("Close that program")),
        )),
    }
    match audio::pick(cfg.default_source.as_deref()) {
        Err(e) => out.push(bad("source", &e)),
        Ok(s) => {
            out.push(check("source", "ok", &s.name, None));
            let ep = Endpoint::open(&s.id)?;
            let (v, mute) = ep.volume()?;
            let (level, fix) = match (mute, v) {
                (true, _) => ("fail", Some(t!("Unmute this output"))),
                (_, 0..=99) if s.default => (
                    "warn",
                    Some(t!(
                        "This is the Windows default output, so it is not turned up automatically, to avoid a sudden loud sound. Better: use --source to pick an output with nothing plugged in"
                    )),
                ),
                (_, 0..=99) if !running => (
                    "info",
                    Some(t!(
                        "Nothing to do; `encorecast start` holds it at 100% while streaming"
                    )),
                ),
                (_, 0..=99) => (
                    "warn",
                    Some(t!(
                        "Set this Windows output to 100% and adjust the loudness on the speaker instead"
                    )),
                ),
                _ => ("ok", None),
            };
            out.push(check(
                "windows_volume",
                level,
                if mute {
                    t!("{n}%, muted", n = v)
                } else {
                    format!("{v}%")
                },
                fix,
            ));
            let peak = (0..10)
                .map(|_| {
                    thread::sleep(Duration::from_millis(100));
                    ep.peak().unwrap_or(0.0)
                })
                .fold(0.0, f32::max);
            out.push(if peak > 0.0001 {
                check(
                    "signal",
                    "ok",
                    t!("There is sound, peak {n}%", n = (peak * 100.0).round()),
                    None,
                )
            } else {
                check(
                    "signal",
                    "warn",
                    t!("This output is silent right now"),
                    Some(t!(
                        "Play some music, and make sure the player's output is set to “{name}”",
                        name = s.name
                    )),
                )
            });
        }
    }
    match &dev {
        Err(e) => out.push(bad("device", e)),
        Ok(r) => {
            out.push(check(
                "device",
                "ok",
                t!(
                    "{name} ({model}, {ip})",
                    name = r.name,
                    model = r.model,
                    ip = r.host()
                ),
                None,
            ));
            match r.sink() {
                Ok(s) => {
                    let l: Vec<_> = engine::FORMATS
                        .iter()
                        .filter(|f| {
                            s.iter()
                                .any(|x| f.mime.iter().any(|m| x.to_lowercase().contains(m)))
                        })
                        .map(|f| f.name)
                        .collect();
                    out.push(if l.is_empty() {
                        check(
                            "formats",
                            "warn",
                            t!("The speaker does not list any format we support"),
                            Some(t!("`encorecast start` will still try each one")),
                        )
                    } else {
                        check("formats", "ok", l.join(&t!(", ")), None)
                    });
                }
                Err(e) => out.push(check("formats", "unknown", e.message, None)),
            }
            match r.volume() {
                Ok(0) => out.push(check(
                    "speaker_volume",
                    "fail",
                    t!("The speaker volume is 0"),
                    Some(t!("Run `encorecast volume 20`")),
                )),
                Ok(v) => out.push(check("speaker_volume", "ok", v.to_string(), None)),
                Err(e) => out.push(check("speaker_volume", "unknown", e.message, None)),
            }
            let a = r.position();
            let state = r.transport().unwrap_or_default();
            out.push(if state != "PLAYING" {
                check(
                    "playback",
                    "info",
                    t!("The speaker is not playing ({state})", state = state),
                    None,
                )
            } else {
                thread::sleep(Duration::from_millis(2500));
                match (
                    a.ok().and_then(|p| p.time),
                    r.position().ok().and_then(|p| p.time),
                ) {
                    (Some(a), Some(b)) if a != b => {
                        check("playback", "ok", t!("The playback time is moving"), None)
                    }
                    (Some(_), Some(_)) => check(
                        "playback",
                        "fail",
                        t!("The speaker says it is playing, but the time is stuck"),
                        Some(
                            t!("Run `encorecast stop`, then `encorecast start` to try each format again"),
                        ),
                    ),
                    _ => check("playback", "unknown", t!("The speaker does not report the playback time"), None),
                }
            });
        }
    }
    if let Some(f) = fw.and_then(|f| f.join().ok()) {
        out.push(f);
    }
    let first = out
        .iter()
        .find(|c| c["status"] == "fail")
        .or_else(|| out.iter().find(|c| c["status"] == "warn"))
        .cloned();
    Ok(
        json!({"healthy": !out.iter().any(|c| c["status"] == "fail"), "running": running, "first_problem": first, "checks": out}),
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn firewall_rules() {
        let j = |s: &str| {
            judge(s, 5901, "192.0.2.10", true)["status"]
                .as_str()
                .unwrap()
                .to_string()
        };
        assert_eq!(j("allow|192.0.2.10/255.255.255.255\r\n"), "ok");
        assert_eq!(j("allow|*\nblock|*\n"), "fail");
        assert_eq!(j("allow|192.0.2.11/255.255.255.255\n"), "warn");
        assert_eq!(j("allow|192.0.2.10-192.0.2.10\r\n"), "ok");
        assert_eq!(j("allow|192.0.2.0/24"), "ok");
        assert_eq!(j("allow|192.0.2.11-192.0.2.20"), "warn");
        assert_eq!(j("allow|*\nblock|198.51.100.0/24"), "ok");
        assert_eq!(j(""), "warn");
        assert_eq!(judge("", 1, "x", false)["status"], "unknown");
    }
}
