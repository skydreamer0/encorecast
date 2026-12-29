//! 場景：把「連接音響、設定音量、按下播放、多久後停」合成一個動作。
use crate::{
    error::{Result, err},
    invoke, media, store, worker,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::{SystemTime, UNIX_EPOCH};

/// 自動觸發的同一場景，要隔這麼久沒觸發才會再播（Wi-Fi 斷線重連會重複觸發）。
const REPEAT_SECS: u64 = 3 * 60 * 60;
/// 這段時間不自動開播，免得半夜斷線重連突然出聲。使用者自己定的時間不受限。
const QUIET: (u32, u32) = (23 * 60, 7 * 60);
/// 定時錯過多久內仍會補做；電腦晚一點醒來也有效。
const LATE_MINUTES: u32 = 5;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct Scene {
    pub id: String,
    pub name: String,
    /// true 是停止播放的場景，其他欄位不使用。
    pub stop: bool,
    pub volume: u32,
    /// 播多久後停止；0 是不停。
    pub minutes: u32,
    /// 每天自動執行的時間，例如 07:30。
    pub at: Option<String>,
    /// 上次自動觸發（Unix 秒）與上次定時執行的日期。
    pub last_auto: u64,
    pub last_day: String,
}

#[derive(clap::Subcommand)]
pub enum Action {
    /// 列出場景
    List,
    /// 執行場景（名稱或 id）
    Run {
        scene: String,
        /// 由自動化觸發：深夜與三小時內重複觸發不播，也不影響正在播放的音樂
        #[arg(long)]
        auto: bool,
    },
    /// 修改場景；沒給的欄位不變
    Set {
        scene: String,
        #[arg(long, value_parser = clap::value_parser!(u32).range(0..=100))]
        volume: Option<u32>,
        /// 播多久後停止（分鐘）；0 是不停
        #[arg(long, value_parser = clap::value_parser!(u32).range(0..=600))]
        minutes: Option<u32>,
        /// 每天自動執行的時間，例如 07:30；off 是關閉
        #[arg(long)]
        at: Option<String>,
    },
    /// 執行已到時間的場景（工作列程式定時呼叫）
    #[command(hide = true)]
    Tick,
}

fn defaults() -> Vec<Scene> {
    let s = |id: &str, name: &str, stop, volume, minutes| Scene {
        id: id.into(),
        name: name.into(),
        stop,
        volume,
        minutes,
        ..Default::default()
    };
    vec![
        s("home", "回家", false, 15, 0),
        s("morning", "早晨", false, 10, 60),
        s("sleep", "睡前", false, 8, 30),
        s("away", "出門", true, 0, 0),
    ]
}

pub fn load() -> Result<Vec<Scene>> {
    let v: Vec<Scene> = store::read("scenes.json")?;
    Ok(if v.is_empty() { defaults() } else { v })
}

fn find<'a>(all: &'a mut [Scene], want: &str) -> Result<&'a mut Scene> {
    let names = all
        .iter()
        .map(|s| s.name.as_str())
        .collect::<Vec<_>>()
        .join("、");
    all.iter_mut()
        .find(|s| s.id == want || s.name == want)
        .ok_or_else(|| {
            err(
                "usage",
                format!("沒有「{want}」這個場景"),
                format!("可用的場景：{names}"),
            )
        })
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// (今天的日期, 今天已過的分鐘)，當地時間。
fn clock() -> (String, u32) {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (
        format!("{:04}-{:02}-{:02}", t.wYear, t.wMonth, t.wDay),
        u32::from(t.wHour) * 60 + u32::from(t.wMinute),
    )
}

fn minute(at: &str) -> Option<u32> {
    let (h, m) = at.split_once(':')?;
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

fn due(s: &Scene, day: &str, now: u32) -> bool {
    s.last_day != day
        && s.at
            .as_deref()
            .and_then(minute)
            .is_some_and(|t| now >= t && now <= t + LATE_MINUTES)
}

/// 自動觸發時不該播的原因；停止類場景一律執行。
fn hold(s: &Scene, secs: u64, minute: u32) -> Option<&'static str> {
    if s.stop {
        None
    } else if minute >= QUIET.0 || minute < QUIET.1 {
        Some("深夜不自動播放，這次略過")
    } else if secs.saturating_sub(s.last_auto) < REPEAT_SECS {
        Some("不久前觸發過，這次略過")
    } else {
        None
    }
}

fn cmd(a: &[&str]) -> Result<Value> {
    invoke(&a.iter().map(ToString::to_string).collect::<Vec<_>>())
}

fn perform(s: &Scene, auto: bool) -> Result<Value> {
    if s.stop {
        let was = cmd(&["stop"])?["was_running"].clone();
        if was == true {
            media::pause();
        }
        return Ok(json!({"scene": s.name, "done": true, "message": "已停止"}));
    }
    // 自動觸發不搶正在聽的音樂，也不突然改音量。
    let st = cmd(&["status"])?;
    if auto && st["phase"] == "playing" && st["source_silent"] != true {
        return Ok(json!({"scene": s.name, "done": false, "message": "已經在播放，沒有變動"}));
    }
    cmd(&["start", "--volume", &s.volume.to_string()])?;
    if s.minutes > 0 {
        worker::stop_at(Some(now() + u64::from(s.minutes) * 60))?;
    }
    let music = media::play();
    Ok(json!({
        "scene": s.name, "done": true, "music": music, "volume": s.volume, "minutes": s.minutes,
        "message": if music { format!("{}：開始播放", s.name) } else { "音響已連接，請在 Spotify 按一次播放".into() },
    }))
}

pub fn run(a: Action) -> Result<Value> {
    // 自動化可能同時觸發兩次，讀寫場景檔時一次只讓一個做。
    let guard = || {
        for _ in 0..50 {
            if let Some(l) = store::lock("scenes.lock")? {
                return Ok(l);
            }
            std::thread::sleep(std::time::Duration::from_millis(40));
        }
        Err(err("internal", "場景正在被修改", "再試一次"))
    };
    match a {
        Action::List => Ok(json!({"scenes": load()?})),
        Action::Run { scene, auto } => {
            let s = {
                let _g = guard()?;
                let mut all = load()?;
                let s = find(&mut all, &scene)?;
                if auto {
                    let why = hold(s, now(), clock().1);
                    // 被略過也要記，斷線重連一整晚都不會播。
                    s.last_auto = now();
                    if let Some(why) = why {
                        let r = json!({"scene": s.name, "done": false, "message": why});
                        store::write("scenes.json", &all)?;
                        return Ok(r);
                    }
                }
                let s = s.clone();
                store::write("scenes.json", &all)?;
                s
            };
            let r = perform(&s, auto);
            // 沒成功就不算，下次可以再試；出門後，回家也要能馬上再觸發。
            if (auto && r.is_err()) || (s.stop && r.is_ok()) {
                let _g = guard()?;
                let mut all = load()?;
                all.iter_mut()
                    .filter(|x| s.stop || x.id == s.id)
                    .for_each(|x| x.last_auto = 0);
                store::write("scenes.json", &all)?;
            }
            r
        }
        Action::Set {
            scene,
            volume,
            minutes,
            at,
        } => {
            let _g = guard()?;
            let mut all = load()?;
            let s = find(&mut all, &scene)?;
            s.volume = volume.unwrap_or(s.volume);
            s.minutes = minutes.unwrap_or(s.minutes);
            if let Some(at) = at {
                s.at = if at == "off" {
                    None
                } else {
                    let m = minute(&at).ok_or_else(|| {
                        err("usage", "時間要像 07:30", "用 24 小時制，或用 off 關閉")
                    })?;
                    Some(format!("{:02}:{:02}", m / 60, m % 60))
                };
                // 改成剛過去的時間時，不要馬上響起來。
                let (day, now) = clock();
                s.last_day = if s.at.as_deref().and_then(minute).is_some_and(|t| t <= now) {
                    day
                } else {
                    String::new()
                };
            }
            let s = s.clone();
            store::write("scenes.json", &all)?;
            Ok(json!({"scene": s}))
        }
        Action::Tick => {
            let (day, now) = clock();
            let ready: Vec<Scene> = {
                let _g = guard()?;
                let mut all = load()?;
                let mut ready = vec![];
                for s in all.iter_mut().filter(|s| due(s, &day, now)) {
                    s.last_day = day.clone();
                    ready.push(s.clone());
                }
                if !ready.is_empty() {
                    store::write("scenes.json", &all)?;
                }
                ready
            };
            let mut ran = vec![];
            for s in &ready {
                match perform(s, true) {
                    Ok(v) => ran.push(v),
                    Err(e) => {
                        // 電腦剛醒來時網路可能還沒好，下次檢查再試。
                        ran.push(json!({"scene": s.name, "done": false, "error": e}));
                        let _g = guard()?;
                        let mut all = load()?;
                        find(&mut all, &s.id)?.last_day.clear();
                        store::write("scenes.json", &all)?;
                    }
                }
            }
            Ok(json!({"ran": ran}))
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn schedule_runs_once_a_day() {
        let mut s = Scene {
            at: Some("07:30".into()),
            ..Default::default()
        };
        assert!(!due(&s, "d1", 449));
        assert!(due(&s, "d1", 450) && due(&s, "d1", 455));
        assert!(!due(&s, "d1", 456), "太晚就不補");
        s.last_day = "d1".into();
        assert!(!due(&s, "d1", 451));
        assert!(due(&s, "d2", 450));
        assert_eq!(
            (minute("24:00"), minute("7"), minute("0:05")),
            (None, None, Some(5))
        );
    }
    #[test]
    fn reconnects_do_not_start_music() {
        let home = |last_auto| Scene {
            last_auto,
            ..Default::default()
        };
        let t = 1_000_000;
        assert_eq!(hold(&home(0), t, 18 * 60), None);
        assert!(hold(&home(t - 3600), t, 18 * 60).is_some(), "剛觸發過");
        assert_eq!(hold(&home(t - REPEAT_SECS), t, 18 * 60), None);
        for night in [23 * 60, 2 * 60, 7 * 60 - 1] {
            assert!(hold(&home(0), t, night).is_some());
        }
        assert_eq!(hold(&home(0), t, 7 * 60), None);
        let away = Scene {
            stop: true,
            ..home(t)
        };
        assert_eq!(hold(&away, t, 2 * 60), None, "停止永遠有效");
    }
}
