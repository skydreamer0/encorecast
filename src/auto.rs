//! 自動連接：音樂響起就送到音響，安靜一段時間後由背景程式斷開。預設關閉。
use crate::{
    audio::{self, Endpoint},
    error::Result,
    invoke, media, scene, store,
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    fs, thread,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Auto {
    pub enabled: bool,
    /// 安靜幾分鐘後斷開。
    pub idle: u32,
    /// 自動連接時音響音量的上限。
    pub limit: u32,
    /// spotify：Spotify 正在播才算；any：任何聲音都算。
    pub trigger: String,
}
impl Default for Auto {
    fn default() -> Self {
        Self {
            enabled: false,
            idle: 10,
            limit: 20,
            trigger: "spotify".into(),
        }
    }
}

#[derive(clap::Args)]
pub struct Change {
    #[arg(long, value_parser = ["on", "off"])]
    state: Option<String>,
    /// Disconnect after this many quiet minutes
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=240))]
    idle: Option<u32>,
    /// Highest speaker volume when auto-connecting
    #[arg(long, value_parser = clap::value_parser!(u32).range(1..=100))]
    limit: Option<u32>,
    /// What counts as music: only Spotify, or any sound
    #[arg(long, value_parser = ["spotify", "any"])]
    trigger: Option<String>,
    /// Wait a while and connect if music starts (called repeatedly by the tray app)
    #[arg(long, hide = true)]
    tick: bool,
    #[arg(long, hide = true, default_value_t = 5901)]
    port: u16,
}

const FILE: &str = "auto.json";
const HOLD: &str = "auto.hold";
const LOUD: f32 = 0.001;
/// 聲音要持續這麼久，通知音才不會觸發。
const SUSTAIN: Duration = Duration::from_secs(3);
/// 手動停止後，要先安靜這麼久才會再自動連接。
const REST: Duration = Duration::from_secs(if cfg!(debug_assertions) { 1 } else { 8 });
const WINDOW: Duration = Duration::from_secs(if cfg!(debug_assertions) { 5 } else { 20 });
const MINUTE: Duration = Duration::from_secs(if cfg!(debug_assertions) { 1 } else { 60 });
const RETRY_SECS: u64 = 120;

fn load() -> Result<Auto> {
    store::read(FILE)
}

/// 開著自動連接時，安靜多久要斷開。
pub fn idle_limit() -> Option<Duration> {
    load().ok().filter(|a| a.enabled).map(|a| MINUTE * a.idle)
}

/// 使用者停止或被別人接手：等音樂停過一次才再連。
pub fn hold_until_quiet() {
    let _ = fs::write(store::path(HOLD), "quiet");
}
/// 連線失敗：隔兩分鐘再試。
pub fn retry_later() {
    let _ = fs::write(store::path(HOLD), (scene::now() + RETRY_SECS).to_string());
}
pub fn release() {
    let _ = fs::remove_file(store::path(HOLD));
}

#[derive(PartialEq, Debug)]
enum Hold {
    None,
    Quiet,
    Wait,
}
fn hold(now: u64) -> Hold {
    match fs::read_to_string(store::path(HOLD)) {
        Err(_) => Hold::None,
        Ok(s) => match s.trim().parse::<u64>() {
            // 時鐘被往回調時，也不會一直等下去。
            Ok(t) if now < t && t - now <= RETRY_SECS => Hold::Wait,
            Ok(_) => Hold::None,
            Err(_) => Hold::Quiet,
        },
    }
}

/// 持續有聲音多久；中間停頓不到一秒仍算同一段。
#[derive(Default)]
struct Ear {
    since: Option<Instant>,
    last: Option<Instant>,
}
impl Ear {
    fn hear(&mut self, loud: bool, now: Instant) -> bool {
        if loud {
            self.last = Some(now);
            self.since.get_or_insert(now);
        } else if self.last.is_none_or(|l| now - l > Duration::from_secs(1)) {
            self.since = None;
        }
        self.since.is_some_and(|s| now - s >= SUSTAIN)
    }
}

pub fn run(c: Change) -> Result<Value> {
    if c.tick {
        return tick(c.port);
    }
    let mut a = load()?;
    let was = a.clone();
    if let Some(s) = &c.state {
        a.enabled = s == "on";
        if a.enabled && !was.enabled {
            release();
        }
    }
    a.idle = c.idle.unwrap_or(a.idle);
    a.limit = c.limit.unwrap_or(a.limit);
    a.trigger = c.trigger.unwrap_or(a.trigger);
    if c.state.is_some() || json!(a) != json!(was) {
        store::write(FILE, &a)?;
    }
    Ok(json!(a))
}

fn tick(port: u16) -> Result<Value> {
    let nothing = |active: bool| Ok(json!({"active": active, "started": false}));
    let a = load()?;
    // 同時只要一個在聽；深夜不自動出聲。
    let Some(_lock) = store::lock("auto.lock")? else {
        return nothing(false);
    };
    if !a.enabled || store::running()? || scene::quiet_now() {
        return nothing(false);
    }
    let cfg = store::Config::load()?;
    if cfg.devices.is_empty() {
        return nothing(false);
    }
    let ep = Endpoint::open(&audio::pick(cfg.default_source.as_deref())?.id)?;
    let (mut ear, end) = (Ear::default(), Instant::now() + WINDOW);
    let mut active = Instant::now();
    while Instant::now() < end {
        let now = Instant::now();
        let loud = ep.peak()? > LOUD;
        let steady = ear.hear(loud, now);
        if loud {
            active = now;
        }
        match hold(scene::now()) {
            Hold::Quiet if active.elapsed() >= REST => release(),
            Hold::None if steady && (a.trigger == "any" || media::is_playing()) => {
                // 等待期間設定可能改了，也可能有人先按了播放。
                if !load()?.enabled || store::running()? {
                    return nothing(false);
                }
                return connect(a.limit, port);
            }
            _ => {}
        }
        thread::sleep(Duration::from_millis(250));
    }
    nothing(true)
}

fn connect(limit: u32, port: u16) -> Result<Value> {
    let cmd = |a: &[&str]| invoke(&a.iter().map(ToString::to_string).collect::<Vec<_>>());
    let go = || {
        let now = cmd(&["volume"])?["volume"].as_u64().unwrap_or(0);
        // 已經比上限小聲就不動它。
        let v = u64::from(limit).min(now).to_string();
        cmd(&["start", "--volume", &v, "--port", &port.to_string()])
    };
    match go() {
        Ok(_) => Ok(json!({"active": true, "started": true})),
        Err(e) => {
            // 使用者中途按停止時，背景程式已經記下要等安靜。
            if hold(scene::now()) == Hold::None {
                retry_later();
            }
            Err(e)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_lasting_sound_counts() {
        let t = Instant::now();
        let at = |ms| t + Duration::from_millis(ms);
        // 一秒的通知音，隔五秒又一次。
        let mut e = Ear::default();
        for ms in (0..12_000).step_by(250) {
            assert!(!e.hear(ms % 6000 < 1000, at(ms)), "{ms}");
        }
        // 音樂中間有短暫停頓。
        let mut e = Ear::default();
        let hit = (0..8000)
            .step_by(250)
            .find(|ms| e.hear(ms % 2000 != 1000, at(*ms)));
        assert_eq!(hit, Some(3000));
    }
}
