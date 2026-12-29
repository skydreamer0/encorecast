//! 聲音引擎：目前以子程式執行 swyh-rs-cli，負責擷取與串流。之後要換成內建引擎，只需改這個檔案。
use crate::{
    error::{Result, err},
    store::{self, Config},
};
use std::{
    fs,
    net::{IpAddr, SocketAddr, TcpStream},
    os::windows::{io::AsRawHandle, process::CommandExt},
    path::PathBuf,
    process::{Child, Command, Stdio},
    time::{Duration, Instant},
};
use windows::Win32::{
    Foundation::{CloseHandle, HANDLE},
    System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation,
        SetInformationJobObject,
    },
};

pub const NO_WINDOW: u32 = 0x0800_0000;

pub struct Format {
    pub name: &'static str,
    /// 比對音響回報的支援清單。
    pub mime: &'static [&'static str],
    path: &'static str,
    pub protocol: &'static str,
}
/// 依相容性排序。網址不放 `&`，避免舊音響處理錯誤；沒帶 ss 的用引擎預設長度。
/// 同一種格式用不同的串流長度宣告，有些舊音響只吃其中一種。
pub const FORMATS: &[Format] = &[
    Format {
        name: "lpcm",
        mime: &["audio/l16"],
        path: "swyh.raw",
        protocol: "http-get:*:audio/L16;rate=44100;channels=2:DLNA.ORG_PN=LPCM",
    },
    Format {
        name: "lpcm-sized",
        mime: &["audio/l16"],
        path: "swyh.raw?ss=U32maxNotChunked",
        protocol: "http-get:*:audio/L16;rate=44100;channels=2:DLNA.ORG_PN=LPCM",
    },
    Format {
        name: "wav",
        mime: &["audio/wav", "audio/x-wav", "audio/wave"],
        path: "swyh.wav",
        protocol: "http-get:*:audio/wav:*",
    },
    Format {
        name: "flac",
        mime: &["audio/flac", "audio/x-flac"],
        path: "swyh.flac",
        protocol: "http-get:*:audio/flac:*",
    },
];

/// 決定嘗試順序：上次成功的 → 音響有列出的 → 其餘（有些音響清單不完整）。
pub fn order(sink: &[String], last: Option<&str>, only: Option<&str>) -> Vec<&'static Format> {
    if let Some(o) = only.filter(|o| *o != "auto") {
        return FORMATS.iter().filter(|f| f.name == o).collect();
    }
    let listed = |f: &Format| {
        sink.iter()
            .any(|s| f.mime.iter().any(|m| s.to_lowercase().contains(m)))
    };
    let mut v: Vec<&Format> = FORMATS.iter().collect();
    v.sort_by_key(|f| (Some(f.name) != last, !listed(f)));
    v
}
pub fn url(ip: IpAddr, port: u16, f: &Format) -> String {
    format!("http://{ip}:{port}/stream/{}", f.path)
}

pub fn find(cfg: &Config) -> Result<PathBuf> {
    let env = std::env::var_os("ENCORECAST_ENGINE").map(PathBuf::from);
    let installed = std::env::var_os("ProgramFiles")
        .map(|p| PathBuf::from(p).join("swyh-rs").join("swyh-rs-cli.exe"));
    let tried = env.or(cfg.engine.clone()).or(installed);
    tried.clone().filter(|p| p.is_file()).ok_or_else(|| {
        err(
            "engine_missing",
            t!(
                "Audio engine not found: {file}",
                file = tried.unwrap_or_default().display()
            ),
            t!("Install swyh-rs: winget install dheijl.swyh-rs"),
        )
    })
}

/// 占用連接埠的程式（pid, 名稱）。
pub fn port_owner(port: u16) -> Option<(u32, String)> {
    let run = |exe: &str, args: &[&str]| {
        let o = Command::new(exe)
            .args(args)
            .creation_flags(NO_WINDOW)
            .output()
            .ok()?;
        Some(String::from_utf8_lossy(&o.stdout).into_owned())
    };
    let pid = run("netstat", &["-ano", "-p", "TCP"])?
        .lines()
        .find_map(|l| {
            let c: Vec<&str> = l.split_whitespace().collect();
            (c.len() == 5 && c[1].ends_with(&format!(":{port}")) && c[2].ends_with(":0"))
                .then(|| c[4].parse().ok())?
        })?;
    let csv = run(
        "tasklist",
        &["/FI", &format!("PID eq {pid}"), "/FO", "CSV", "/NH"],
    )?;
    Some((pid, csv.split('"').nth(1).unwrap_or("?").to_string()))
}

/// 先送一段聲音讓音響存著，Wi-Fi 短暫卡住時才不會斷音。代價是聲音晚這麼久。
/// 2 秒撐不過 4 秒的卡頓，5 秒可以；8 秒已接近同時播放能等的上限。
pub const BUFFER: u32 = 2;
pub const BUFFERS: [&str; 3] = ["2", "5", "8"];

pub struct Engine {
    child: Child,
    job: HANDLE,
}
impl Engine {
    pub fn start(exe: &PathBuf, ip: IpAddr, port: u16, source: &str, buffer: u32) -> Result<Self> {
        let log = fs::File::create(store::path("engine.log"))?;
        let mut child = Command::new(exe)
            .arg("-C")
            .arg(store::path("engine.toml"))
            .args([
                "-x",
                "true",
                "-b",
                "16",
                "-R",
                "44100",
                "-f",
                "LPCM+NoneChunked",
                "-P",
                "false",
                "-L",
                "en-US",
                // 來源暫停時照樣送無聲資料，音響的緩衝才不會被用完。
                "-S",
                "true",
                "-u",
                &(buffer * 1000).to_string(),
            ])
            .args(["-e", &ip.to_string(), "-p", &port.to_string(), "-s", source])
            .stdin(Stdio::null())
            .stderr(log.try_clone()?)
            .stdout(log)
            .creation_flags(NO_WINDOW)
            .spawn()
            .map_err(|e| {
                err(
                    "engine_failed",
                    t!("Could not run the audio engine: {why}", why = e),
                    t!("Reinstall swyh-rs"),
                )
            })?;
        // 我們結束時（包括當掉），系統會一併關掉引擎，不留下占用連接埠的程式。
        let job = unsafe {
            let made = CreateJobObjectW(None, None).and_then(|job| {
                let mut i = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                i.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&raw const i).cast(),
                    size_of_val(&i) as u32,
                )?;
                AssignProcessToJobObject(job, HANDLE(child.as_raw_handle()))?;
                Ok(job)
            });
            made.map_err(|e| {
                let _ = child.kill();
                err(
                    "engine_failed",
                    t!("Could not manage the audio engine: {why}", why = e),
                    t!("Try again"),
                )
            })?
        };
        let mut me = Self { child, job };
        let end = Instant::now() + Duration::from_secs(10);
        while Instant::now() < end {
            if !me.alive() {
                break;
            }
            if TcpStream::connect_timeout(&SocketAddr::new(ip, port), Duration::from_millis(300))
                .is_ok()
            {
                return Ok(me);
            }
            std::thread::sleep(Duration::from_millis(150));
        }
        Err(err(
            "engine_failed",
            t!("The audio engine did not start streaming"),
            t!("See {file}", file = store::path("engine.log").display()),
        ))
    }
    pub fn alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }
}
impl Drop for Engine {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
        unsafe {
            let _ = CloseHandle(self.job);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn tries_known_then_listed_then_rest() {
        let names = |v: Vec<&Format>| v.iter().map(|f| f.name).collect::<Vec<_>>();
        let sink = vec!["http-get:*:audio/x-flac:*".to_string()];
        assert_eq!(
            names(order(&sink, None, None)),
            ["flac", "lpcm", "lpcm-sized", "wav"]
        );
        assert_eq!(
            names(order(&sink, Some("wav"), None)),
            ["wav", "flac", "lpcm", "lpcm-sized"]
        );
        assert_eq!(names(order(&sink, None, Some("lpcm"))), ["lpcm"]);
    }
}
