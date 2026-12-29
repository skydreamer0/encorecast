//! 場景：把「連接音響、設定音量、按下播放、多久後停」合成一個動作。
use crate::{
    error::{Result, err},
    fade::Fade,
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

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Day {
    Mon,
    Tue,
    Wed,
    Thu,
    Fri,
    Sat,
    Sun,
}
use Day::{Fri, Mon, Sat, Sun, Thu, Tue, Wed};
const WEEK: [Day; 7] = [Mon, Tue, Wed, Thu, Fri, Sat, Sun];

/// 星期幾執行，照週一到週日排。舊的場景檔沒有這個欄位，等同每天。
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct Days(Vec<Day>);
impl Default for Days {
    fn default() -> Self {
        Self(WEEK.to_vec())
    }
}
impl Days {
    fn parse(s: &str) -> Option<Self> {
        let s = s.trim().to_lowercase();
        let mut v = match s.as_str() {
            "daily" => WEEK.to_vec(),
            "weekdays" => WEEK[..5].to_vec(),
            "weekends" => WEEK[5..].to_vec(),
            _ => s
                .split(',')
                .map(|d| serde_json::from_value(json!(d.trim())).ok())
                .collect::<Option<Vec<Day>>>()?,
        };
        v.sort_unstable();
        v.dedup();
        Some(Self(v))
    }
}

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
    /// 花幾分鐘從小聲升到 `volume`；0 是直接用場景音量。
    pub fade_in: u32,
    /// 自動執行的時間，例如 07:30。
    pub at: Option<String>,
    /// 哪幾天自動執行；只管 `at`。
    pub days: Days,
    /// 上次自動觸發（Unix 秒），以及上次定時是哪一天的（跨過午夜才補做，仍記前一天）。
    pub last_auto: u64,
    pub last_day: String,
}

#[derive(clap::Subcommand)]
pub enum Action {
    /// List the scenes
    List,
    /// Run a scene by name or id
    Run {
        scene: String,
        /// Triggered by automation: skipped late at night or within three hours of the last trigger, and never interrupts music
        #[arg(long)]
        auto: bool,
        #[arg(long, hide = true, default_value_t = 5901)]
        port: u16,
    },
    /// Change a scene; omitted options stay unchanged
    Set {
        scene: String,
        #[arg(long, value_parser = clap::value_parser!(u32).range(0..=100))]
        volume: Option<u32>,
        /// Stop after this many minutes; 0 means never
        #[arg(long, value_parser = clap::value_parser!(u32).range(0..=600))]
        minutes: Option<u32>,
        /// Rise from quiet to the scene volume over this many minutes; 0 starts at the scene volume
        #[arg(long, value_parser = clap::value_parser!(u32).range(0..=60))]
        fade_in: Option<u32>,
        /// Time to run automatically, such as 07:30, or off
        #[arg(long)]
        at: Option<String>,
        /// Days to run at that time: daily, weekdays, weekends, or a list such as mon,wed,fri
        #[arg(long)]
        days: Option<String>,
    },
    /// Run the scenes that are due (called regularly by the tray app)
    #[command(hide = true)]
    Tick,
}

/// 內建場景的 id 與名稱。名稱照目前語言顯示，檔案裡存的是哪種語言都沒關係。
const NAMES: [(&str, &str); 4] = [
    ("home", key!("Home")),
    ("morning", key!("Morning")),
    ("sleep", key!("Bedtime")),
    ("away", key!("Leaving")),
];

fn defaults() -> Vec<Scene> {
    let s = |id: &str, stop, volume, minutes| Scene {
        id: id.into(),
        stop,
        volume,
        minutes,
        ..Default::default()
    };
    vec![
        s("home", false, 15, 0),
        s("morning", false, 10, 60),
        s("sleep", false, 8, 30),
        s("away", true, 0, 0),
    ]
}

pub fn load() -> Result<Vec<Scene>> {
    let mut v: Vec<Scene> = store::read("scenes.json")?;
    if v.is_empty() {
        v = defaults();
    }
    for s in &mut v {
        if let Some((_, name)) = NAMES.iter().find(|n| n.0 == s.id) {
            s.name = crate::i18n::text(name);
        }
    }
    Ok(v)
}

impl Scene {
    /// 這個場景的所有叫法：目前名稱，以及內建場景在每種語言的名稱。
    pub fn names(&self) -> Vec<&str> {
        let own = NAMES.iter().filter(|n| n.0 == self.id);
        std::iter::once(self.name.as_str())
            .chain(own.flat_map(|n| crate::i18n::every(n.1)))
            .collect()
    }
    pub fn is(&self, want: &str) -> bool {
        self.id == want || self.names().iter().any(|n| n.eq_ignore_ascii_case(want))
    }
}

fn find<'a>(all: &'a mut [Scene], want: &str) -> Result<&'a mut Scene> {
    let names = all
        .iter()
        .map(|s| s.name.as_str())
        .collect::<Vec<_>>()
        .join(&t!(", "));
    all.iter_mut().find(|s| s.is(want)).ok_or_else(|| {
        err(
            "usage",
            t!("There is no scene “{name}”", name = want),
            t!("Available scenes: {names}", names = names),
        )
    })
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

/// (今天, 今天已過的分鐘)，當地時間。日期用 1970-01-01 起的天數表示。
fn clock() -> (i64, u32) {
    let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
    (
        day_number(t.wYear.into(), t.wMonth.into(), t.wDay.into()),
        u32::from(t.wHour) * 60 + u32::from(t.wMinute),
    )
}
/// 每年從三月算起，閏日就在年底，不必另外判斷。
fn day_number(y: i64, m: i64, d: i64) -> i64 {
    let (y, m) = if m > 2 { (y, m - 3) } else { (y - 1, m + 9) };
    365 * y + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + d - 1 - 719_468
}
fn date(day: i64) -> String {
    let n = day + 719_468;
    // 先估年份，估多了再往回退。
    let mut y = n / 365;
    while day_number(y, 3, 1) > day {
        y -= 1;
    }
    let left = day - day_number(y, 3, 1);
    let m = (5 * left + 2) / 153;
    let d = left - (153 * m + 2) / 5 + 1;
    let (y, m) = if m < 10 { (y, m + 3) } else { (y + 1, m - 9) };
    format!("{y:04}-{m:02}-{d:02}")
}
fn weekday(day: i64) -> Day {
    // 1970-01-01 是週四。
    WEEK[(day + 3).rem_euclid(7) as usize]
}

fn minute(at: &str) -> Option<u32> {
    let (h, m) = at.split_once(':')?;
    let (h, m) = (h.parse::<u32>().ok()?, m.parse::<u32>().ok()?);
    (h < 24 && m < 60).then_some(h * 60 + m)
}

/// 該執行時，回傳這是哪一天的定時。23:58 的到隔天 00:01 才補做，仍算前一天的。
fn due(s: &Scene, today: i64, now: u32) -> Option<String> {
    let at = s.at.as_deref().and_then(minute)?;
    [(today, now), (today - 1, now + 24 * 60)]
        .into_iter()
        .filter(|(day, now)| {
            (at..=at + LATE_MINUTES).contains(now) && s.days.0.contains(&weekday(*day))
        })
        .map(|(day, _)| date(day))
        .find(|d| *d != s.last_day)
}
/// 改了定時之後，已經過去的都當作執行過，不要馬上響起來。
fn skip_past(s: &mut Scene, today: i64, now: u32) {
    let passed = s.at.as_deref().and_then(minute).is_some_and(|t| t <= now);
    s.last_day = date(if passed { today } else { today - 1 });
}

/// 自動觸發時不該播的原因；停止類場景一律執行。
fn hold(s: &Scene, secs: u64, minute: u32) -> Option<String> {
    if s.stop {
        None
    } else if quiet(minute) {
        Some(t!("Skipped: no automatic playback late at night"))
    } else if secs.saturating_sub(s.last_auto) < REPEAT_SECS {
        Some(t!("Skipped: it was triggered a short while ago"))
    } else {
        None
    }
}

fn quiet(minute: u32) -> bool {
    minute >= QUIET.0 || minute < QUIET.1
}
/// 現在是不是不自動出聲的深夜。測試不受時間影響。
pub fn quiet_now() -> bool {
    !crate::audio::fake() && quiet(clock().1)
}

fn cmd(a: &[&str]) -> Result<Value> {
    invoke(&a.iter().map(ToString::to_string).collect::<Vec<_>>())
}

fn perform(s: &Scene, auto: bool, port: u16) -> Result<Value> {
    if s.stop {
        let was = cmd(&["stop"])?["was_running"].clone();
        if was == true {
            media::pause();
        }
        return Ok(json!({"scene": s.name, "done": true, "message": t!("Stopped")}));
    }
    // 自動觸發不搶正在聽的音樂，也不突然改音量。
    let st = cmd(&["status"])?;
    let listening = st["phase"] == "playing" && st["source_silent"] != true;
    if auto && listening {
        return Ok(
            json!({"scene": s.name, "done": false, "message": t!("Already playing, so nothing changed")}),
        );
    }
    // 正在聽的時候不漸強，否則音樂會突然變小聲。
    let fade = (s.fade_in > 0 && !listening).then(|| Fade::new(s.volume, s.fade_in));
    let fade_in = fade.as_ref().map_or(0, |_| s.fade_in);
    let volume = fade.is_none().then_some(s.volume);
    crate::start(None, None, volume, "auto".into(), port, false, fade)?;
    if s.minutes > 0 {
        worker::stop_at(Some(now() + u64::from(s.minutes) * 60))?;
    }
    let music = media::play();
    Ok(json!({
        "scene": s.name, "done": true, "music": music, "volume": s.volume, "minutes": s.minutes, "fade_in": fade_in,
        "message": if music { t!("{name}: playback started", name = s.name) } else { t!("The speaker is connected. Press play once in Spotify") },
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
        Err(err(
            "internal",
            t!("The scene is being changed"),
            t!("Try once more"),
        ))
    };
    match a {
        Action::List => Ok(json!({"scenes": load()?})),
        Action::Run { scene, auto, port } => {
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
            let r = perform(&s, auto, port);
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
            fade_in,
            at,
            days,
        } => {
            let _g = guard()?;
            let mut all = load()?;
            let s = find(&mut all, &scene)?;
            s.volume = volume.unwrap_or(s.volume);
            s.minutes = minutes.unwrap_or(s.minutes);
            s.fade_in = fade_in.unwrap_or(s.fade_in);
            let timed = at.is_some() || days.is_some();
            if let Some(days) = days {
                s.days = Days::parse(&days).ok_or_else(|| {
                    err(
                        "usage",
                        t!("There is no such day: {days}", days = days),
                        t!("Use daily, weekdays, weekends, or a list such as mon,wed,fri"),
                    )
                })?;
            }
            if let Some(at) = at {
                s.at = if at == "off" {
                    None
                } else {
                    let m = minute(&at).ok_or_else(|| {
                        err(
                            "usage",
                            t!("The time must look like 07:30"),
                            t!("Use 24-hour time, or off to turn it off"),
                        )
                    })?;
                    Some(format!("{:02}:{:02}", m / 60, m % 60))
                };
            }
            if timed {
                let (today, now) = clock();
                skip_past(s, today, now);
            }
            let s = s.clone();
            store::write("scenes.json", &all)?;
            Ok(json!({"scene": s}))
        }
        Action::Tick => {
            let (today, now) = clock();
            let ready: Vec<Scene> = {
                let _g = guard()?;
                let mut all = load()?;
                let mut ready = vec![];
                for s in &mut all {
                    if let Some(day) = due(s, today, now) {
                        s.last_day = day;
                        ready.push(s.clone());
                    }
                }
                if !ready.is_empty() {
                    store::write("scenes.json", &all)?;
                }
                ready
            };
            let mut ran = vec![];
            for s in &ready {
                match perform(s, true, 5901) {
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
    /// 2026-12-28，週一。
    const MONDAY: i64 = 20_815;
    fn at(time: &str, days: &str) -> Scene {
        Scene {
            at: Some(time.into()),
            days: Days::parse(days).unwrap(),
            ..Default::default()
        }
    }
    #[test]
    fn dates_and_weekdays_are_right() {
        assert_eq!(day_number(1970, 1, 1), 0);
        assert_eq!(weekday(0), Thu);
        assert_eq!(day_number(2026, 12, 28), MONDAY);
        assert_eq!(weekday(MONDAY), Mon);
        // 閏日、不閏的整百年與跨年都要對；每一天都能轉回來。
        for d in day_number(2024, 1, 1)..day_number(2101, 1, 1) {
            let s = date(d);
            let p: Vec<i64> = s.split('-').map(|x| x.parse().unwrap()).collect();
            assert_eq!(day_number(p[0], p[1], p[2]), d, "{s}");
        }
        assert_eq!(date(day_number(2028, 2, 28) + 1), "2028-02-29");
        assert_eq!(date(day_number(2100, 2, 28) + 1), "2100-03-01");
        assert_eq!(date(day_number(2026, 12, 31) + 1), "2027-01-01");
        // 和 Windows 說的星期一致。
        let t = unsafe { windows::Win32::System::SystemInformation::GetLocalTime() };
        let today = day_number(t.wYear.into(), t.wMonth.into(), t.wDay.into());
        assert_eq!(weekday(today), WEEK[(t.wDayOfWeek as usize + 6) % 7]);
    }
    #[test]
    fn days_can_be_chosen() {
        let d = |s: &str| Days::parse(s).map(|d| d.0);
        assert_eq!(d("daily"), Some(WEEK.to_vec()));
        assert_eq!(d("Weekdays"), Some(vec![Mon, Tue, Wed, Thu, Fri]));
        assert_eq!(d("weekends"), Some(vec![Sat, Sun]));
        assert_eq!(d("Fri, mon,fri"), Some(vec![Mon, Fri]));
        for bad in ["", ",", "mon,", "monday", "mon tue", "mon,x"] {
            assert_eq!(d(bad), None, "{bad}");
        }
    }
    #[test]
    fn schedule_follows_the_weekday() {
        let runs = |days: &str| {
            let s = at("07:30", days);
            (0..7)
                .filter(|i| due(&s, MONDAY + i, 450).is_some())
                .collect::<Vec<_>>()
        };
        assert_eq!(runs("daily").len(), 7);
        assert_eq!(runs("weekdays"), [0, 1, 2, 3, 4]);
        assert_eq!(runs("weekends"), [5, 6]);
        assert_eq!(runs("wed"), [2]);
    }
    #[test]
    fn late_run_past_midnight_belongs_to_the_day_before() {
        // 週五 23:58，到週六 00:01 才補做。
        let (fri, sat) = (MONDAY + 4, MONDAY + 5);
        let mut s = at("23:58", "fri");
        assert_eq!(due(&s, sat, 1), Some(date(fri)));
        assert_eq!(due(&s, sat, 4), None, "太晚");
        assert_eq!(due(&s, fri, 1), None, "週四沒有");
        assert_eq!(due(&at("23:58", "sat"), sat, 1), None);
        // 補做過就不再做；當晚的下一次照常。
        let mut daily = at("23:58", "daily");
        daily.last_day = due(&daily, sat, 1).unwrap();
        assert_eq!(due(&daily, sat, 2), None);
        assert_eq!(due(&daily, sat, 23 * 60 + 58), Some(date(sat)));
        s.last_day = date(fri);
        assert_eq!(due(&s, sat, 1), None);
        assert!(due(&s, fri + 7, 23 * 60 + 58).is_some());
    }
    #[test]
    fn changing_the_schedule_does_not_play_at_once() {
        for (time, now) in [("07:30", 452), ("23:58", 1), ("07:30", 450)] {
            let mut s = at(time, "daily");
            assert!(due(&s, MONDAY, now).is_some(), "沒處理就會響");
            skip_past(&mut s, MONDAY, now);
            assert_eq!(due(&s, MONDAY, now), None, "{time}");
            assert!(due(&s, MONDAY + 1, minute(time).unwrap()).is_some());
        }
        // 還沒到的時間，今天照樣執行，就算今天已經執行過一次。
        let mut s = at("09:00", "daily");
        s.last_day = date(MONDAY);
        skip_past(&mut s, MONDAY, 480);
        assert!(due(&s, MONDAY, 540).is_some());
    }
    #[test]
    fn old_scene_files_still_work() {
        let s: Scene =
            serde_json::from_str(r#"{"id":"home","at":"07:30","last_day":"2026-12-27"}"#).unwrap();
        assert_eq!((s.days.0.as_slice(), s.fade_in), (&WEEK[..], 0));
        assert!((0..7).all(|i| due(&s, MONDAY + i, 450).is_some()));
        assert_eq!(json!(s.days)[0], "mon");
    }
    #[test]
    fn schedule_runs_once_a_day() {
        let mut s = at("07:30", "daily");
        let d = MONDAY;
        assert_eq!(due(&s, d, 449), None);
        assert_eq!(due(&s, d, 450), Some("2026-12-28".into()));
        assert!(due(&s, d, 455).is_some());
        assert_eq!(due(&s, d, 456), None, "太晚就不補");
        s.last_day = date(d);
        assert_eq!(due(&s, d, 451), None);
        assert!(due(&s, d + 1, 450).is_some());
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
