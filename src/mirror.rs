//! 同時播放：把同一個聲音來源延遲後，再送到電腦自己的輸出（螢幕、耳機）。
//! 音響走網路會慢幾秒，所以由這裡等它。
use crate::{
    align, audio,
    error::{Result, err},
    store::{self, Config, State},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::HashMap,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, AtomicU32, Ordering::Relaxed},
    },
    thread::{self, JoinHandle},
    time::{Duration, Instant},
};

const RATE: f64 = 44100.0;
/// 改設定後等背景程式套用。
const SETTLE: Duration = Duration::from_millis(if cfg!(debug_assertions) { 300 } else { 1500 });
/// 比這更短時，聲音還沒擷取到。
pub const MIN_DELAY: u32 = 100;
pub const MAX_DELAY: u32 = 10_000;
/// 可容納最長延遲再加餘裕。
const RING: usize = 44100 * 11;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Output {
    pub id: String,
    pub name: String,
    pub on: bool,
    /// 只調這一路的大小聲，不動 Windows 音量。
    pub volume: u32,
    pub delay_ms: u32,
    /// 設定延遲時，音響已經落後幾秒。
    pub drift: u64,
}
impl Default for Output {
    fn default() -> Self {
        Self {
            id: String::new(),
            name: String::new(),
            on: false,
            volume: 30,
            delay_ms: 3000,
            drift: 0,
        }
    }
}

#[derive(clap::Subcommand)]
pub enum Action {
    /// List the computer outputs that can play together with the speaker
    List,
    /// Switch or adjust one; takes effect at once, and omitted options stay unchanged
    Set {
        output: String,
        #[arg(long, value_parser = ["on", "off"])]
        state: Option<String>,
        #[arg(long, value_parser = clap::value_parser!(u32).range(0..=100))]
        volume: Option<u32>,
        /// Delay in milliseconds; raise it if this output is ahead of the speaker
        #[arg(long, value_parser = clap::value_parser!(u32).range(MIN_DELAY as i64..=MAX_DELAY as i64))]
        delay: Option<u32>,
    },
    /// Align with the speaker by microphone: records for about 35 seconds, and this output plays for about 10 of them. Nothing is saved
    Align {
        output: String,
        /// Microphone name; defaults to the last one used
        #[arg(long)]
        mic: Option<String>,
    },
}

fn load() -> Result<Vec<Output>> {
    store::read("outputs.json")
}

/// 緩衝改變時音響會跟著變慢或變快，已對齊的輸出要一起移。
pub fn shift(ms: i64) -> Result<()> {
    let mut all = load()?;
    for o in &mut all {
        let to = i64::from(o.delay_ms) + ms;
        o.delay_ms = to.clamp(MIN_DELAY.into(), MAX_DELAY.into()) as u32;
    }
    store::write("outputs.json", &all)
}

/// 不能同時播放的原因。虛擬輸出常會轉回來源，造成聲音一直繞圈。
fn blocked(id: &str, name: &str, source: &str) -> Option<String> {
    if id == source {
        Some(t!("This is the sound source and cannot be delayed"))
    } else if name.to_lowercase().contains("virtual") {
        Some(t!("A virtual output may cause an echo"))
    } else {
        None
    }
}

fn source_id() -> Result<String> {
    let name = if store::running()? {
        Some(State::load()?.source).filter(|s| !s.is_empty())
    } else {
        Config::load()?.default_source
    };
    Ok(audio::pick(name.as_deref()).map_or_else(|_| String::new(), |s| s.id))
}

fn list() -> Result<Value> {
    let source = source_id()?;
    let saved = load()?;
    let (live, drift) = if store::running()? {
        let s = State::load()?;
        (s.outputs, Some(s.drift))
    } else {
        (HashMap::new(), None)
    };
    let here = audio::sources()?;
    let row = |o: &Output, connected: bool| {
        json!({
            "id": o.id, "name": o.name, "on": o.on, "volume": o.volume, "delay_ms": o.delay_ms,
            "connected": connected, "blocked": blocked(&o.id, &o.name, &source), "status": live.get(&o.id),
            // 秒數會跳動 1 秒，差 2 秒以上才算。
            "realign": o.on && drift.is_some_and(|d| d.abs_diff(o.drift) > 1),
        })
    };
    let mut out: Vec<Value> = here
        .iter()
        .map(|s| {
            let o = saved.iter().find(|o| o.id == s.id).cloned();
            row(
                &Output {
                    id: s.id.clone(),
                    name: s.name.clone(),
                    ..o.unwrap_or_default()
                },
                true,
            )
        })
        .collect();
    out.extend(
        saved
            .iter()
            .filter(|o| o.on && !here.iter().any(|s| s.id == o.id))
            .map(|o| row(o, false)),
    );
    let mics: Vec<String> = audio::mics()?.into_iter().map(|m| m.name).collect();
    let mic: String = store::read("mic.json")?;
    Ok(json!({"outputs": out, "mics": mics, "mic": mic}))
}

fn align(output: &str, mic: Option<String>) -> Result<Value> {
    let Some(_lock) = store::lock("align.lock")? else {
        return Err(err(
            "usage",
            t!("Alignment is already running"),
            t!("Wait for it to finish"),
        ));
    };
    let before = State::load()?;
    if !store::running()? || before.phase != "playing" || before.source_silent {
        return Err(err(
            "usage",
            t!("Music has to be playing on the speaker first"),
            t!("Start playing, then align"),
        ));
    }
    if before.drift > 4 {
        return Err(err(
            "playback_stalled",
            t!(
                "The speaker dropped out and is about {n} seconds behind",
                n = before.drift
            ),
            t!("Stop, play again, then align once more"),
        ));
    }
    let mic = match mic {
        Some(m) => m,
        None => store::read::<String>("mic.json")?,
    };
    if mic.is_empty() {
        return Err(err(
            "usage",
            t!("No microphone is selected"),
            t!("Choose one with --mic"),
        ));
    }
    let mic = audio::pick_mic(&mic)?;
    let source = source_id()?;
    let saved = load()?;
    let mine = saved
        .iter()
        .find(|o| o.id == output || o.name == output)
        .cloned();
    let mut mine = match mine {
        Some(o) => o,
        None => {
            let s = audio::pick(Some(output))?;
            Output {
                id: s.id,
                name: s.name,
                ..Default::default()
            }
        }
    };
    if let Some(why) = blocked(&mine.id, &mine.name, &source) {
        return Err(err(
            "usage",
            t!("{name}: {why}", name = mine.name, why = why),
            t!("Choose another output"),
        ));
    }
    let with = |o: &Output, quiet: bool| {
        let mut all = saved.clone();
        if quiet {
            all.iter_mut().for_each(|x| x.on = false);
        }
        match all.iter_mut().find(|x| x.id == o.id) {
            Some(x) => *x = o.clone(),
            None => all.push(o.clone()),
        }
        all
    };
    let measure = || -> Result<u32> {
        // 先關掉其他輸出，只聽音響。
        store::write(
            "outputs.json",
            &with(
                &Output {
                    on: false,
                    ..mine.clone()
                },
                true,
            ),
        )?;
        thread::sleep(SETTLE);
        let speaker = align::speaker(&source, &mic.id)?;
        // 再錯開播這個輸出，兩邊才分得出來。麥克風自己的延遲會互相抵消。
        let try_at = if speaker > 2000.0 {
            1000
        } else {
            speaker as u32 + 1000
        };
        let trial = Output {
            on: true,
            delay_ms: try_at,
            ..mine.clone()
        };
        store::write("outputs.json", &with(&trial, true))?;
        thread::sleep(SETTLE);
        let heard = align::output(&source, &mic.id, f64::from(try_at))?;
        let now = State::load()?;
        if !store::running()?
            || (now.phase.as_str(), now.reconnects) != ("playing", before.reconnects)
            || now.lost_seconds > before.lost_seconds + 1
        {
            return Err(err(
                "playback_stalled",
                t!("The speaker just dropped out, so this result is not reliable"),
                t!("Try again once playback is steady"),
            ));
        }
        let ms = (f64::from(try_at) + speaker - heard).round();
        if !(f64::from(MIN_DELAY)..=f64::from(MAX_DELAY)).contains(&ms) {
            return Err(err(
                "not_heard",
                t!("The measured delay does not make sense"),
                t!("Try once more"),
            ));
        }
        Ok(ms as u32)
    };
    match measure() {
        Ok(ms) => {
            (mine.on, mine.delay_ms) = (true, ms);
            mine.drift = before.drift;
            store::write("outputs.json", &with(&mine, false))?;
            store::write("mic.json", &mic.name)?;
            Ok(json!({"output": mine}))
        }
        Err(e) => {
            store::write("outputs.json", &saved)?;
            Err(e)
        }
    }
}

pub fn run(a: Action) -> Result<Value> {
    if let Action::Align { output, mic } = a {
        return align(&output, mic);
    }
    let Action::Set {
        output,
        state,
        volume,
        delay,
    } = a
    else {
        return list();
    };
    let mut all = load()?;
    // 已拔掉的裝置也要能關掉。
    let (id, name) = match all.iter().find(|o| o.id == output || o.name == output) {
        Some(o) => (o.id.clone(), o.name.clone()),
        None => {
            let s = audio::pick(Some(&output))?;
            (s.id, s.name)
        }
    };
    if state.as_deref() == Some("on")
        && let Some(why) = blocked(&id, &name, &source_id()?)
    {
        return Err(err(
            "usage",
            t!("{name}: {why}", name = name, why = why),
            t!("Choose another output"),
        ));
    }
    let i = all.iter().position(|o| o.id == id).unwrap_or_else(|| {
        all.push(Output {
            id,
            name,
            ..Default::default()
        });
        all.len() - 1
    });
    let o = &mut all[i];
    if let Some(s) = state {
        o.on = s == "on";
    }
    o.volume = volume.unwrap_or(o.volume);
    if let Some(ms) = delay {
        o.delay_ms = ms;
        o.drift = if store::running()? {
            State::load()?.drift
        } else {
            0
        };
    }
    let o = o.clone();
    store::write("outputs.json", &all)?;
    Ok(json!({"output": o}))
}

/// 依時間存放聲音。位置都是「從開始算起第幾格」，來源暫停時留下空白，延遲不會跑掉。
struct Line {
    buf: Vec<[f32; 2]>,
    /// 下一格要寫的位置
    end: i64,
    /// 系統時間與來源時鐘的差（格），慢慢平均
    skew: f64,
    started: bool,
}
impl Line {
    fn new() -> Self {
        Self {
            buf: vec![[0.0; 2]; RING],
            end: 0,
            skew: 0.0,
            started: false,
        }
    }
    fn push(&mut self, at: f64, frames: impl Iterator<Item = [f32; 2]>) {
        if !self.started {
            (self.started, self.end, self.skew) = (true, at.round() as i64, 0.0);
        }
        let ahead = at - self.end as f64 - self.skew;
        if ahead > RATE * 0.02 {
            // 來源停過一陣子，補上空白。
            let gap = ahead.round() as i64;
            for i in 0..gap.min(RING as i64) {
                self.put(self.end + gap - 1 - i, [0.0; 2]);
            }
            self.end += gap;
        } else {
            self.skew += ahead * 0.005;
        }
        for f in frames {
            self.put(self.end, f);
            self.end += 1;
        }
    }
    fn put(&mut self, i: i64, f: [f32; 2]) {
        self.buf[i.rem_euclid(RING as i64) as usize] = f;
    }
    fn at(&self, i: i64) -> [f32; 2] {
        if self.started && i < self.end && i >= self.end - RING as i64 {
            self.buf[i.rem_euclid(RING as i64) as usize]
        } else {
            [0.0; 2]
        }
    }
    /// 兩格之間用平滑曲線取值。
    fn sample(&self, p: f64) -> [f32; 2] {
        let i = p.floor() as i64;
        let t = (p - p.floor()) as f32;
        let (a, b, c, d) = (self.at(i - 1), self.at(i), self.at(i + 1), self.at(i + 2));
        std::array::from_fn(|k| {
            let (a, b, c, d) = (a[k], b[k], c[k], d[k]);
            b + 0.5
                * t
                * (c - a + t * (2.0 * a - 5.0 * b + 4.0 * c - d + t * (3.0 * (b - c) + d - a)))
        })
    }
}

/// 播放位置。差一點就微調速度追上，差很多才直接跳。
struct Head {
    pos: f64,
    /// 平均後的偏差；單次讀數會抖動幾毫秒，直接用會讓音高飄。
    off: f64,
    gain: f32,
    jumps: u32,
}
impl Head {
    fn speed(&mut self, want: f64) -> f64 {
        let off = want - self.pos;
        if off.abs() > RATE * 0.04 {
            self.pos = want;
            self.off = 0.0;
            self.gain = 0.0; // 從小聲漸入，跳的時候才不會爆音
            self.jumps += 1;
            1.0
        } else {
            self.off += (off - self.off) * 0.03;
            1.0 + (self.off / (RATE * 4.0)).clamp(-0.003, 0.003)
        }
    }
}

struct Dial {
    volume: AtomicU32,
    delay: AtomicU32,
    stop: AtomicBool,
    error: Mutex<Option<String>>,
}

/// 背景控制：看設定檔開關各個輸出。輸出出錯只影響自己，會定期重試。
pub struct Mirror {
    stop: Arc<AtomicBool>,
    /// 漸弱停止用，0–100
    pub fade: Arc<AtomicU32>,
    status: Arc<Mutex<HashMap<String, String>>>,
    job: Option<JoinHandle<()>>,
}
impl Mirror {
    /// `fade` 是一開始的大小（百分比）。
    pub fn start(source: &str, fade: u32) -> Self {
        let mut m = Self {
            stop: Default::default(),
            fade: Arc::new(AtomicU32::new(fade)),
            status: Default::default(),
            job: None,
        };
        let (stop, fade, status) = (m.stop.clone(), m.fade.clone(), m.status.clone());
        let source = source.to_string();
        let job = thread::spawn(move || {
            let mut live: HashMap<String, (Arc<Dial>, JoinHandle<()>, Instant)> = HashMap::new();
            let mut want: Vec<Output> = vec![];
            while !stop.load(Relaxed) {
                // 讀不到設定時沿用上次的。
                if let Ok(w) = load() {
                    want = w
                        .into_iter()
                        .filter(|o| o.on && blocked(&o.id, &o.name, &source).is_none())
                        .collect();
                }
                live.retain(|id, (d, ..)| {
                    let keep = want.iter().any(|o| &o.id == id);
                    if !keep {
                        d.stop.store(true, Relaxed);
                    }
                    keep
                });
                for o in &want {
                    if let Some((d, job, since)) = live.get(&o.id) {
                        d.volume.store(o.volume, Relaxed);
                        d.delay.store(o.delay_ms, Relaxed);
                        if !job.is_finished() || since.elapsed() < Duration::from_secs(5) {
                            continue;
                        }
                    }
                    let d = Arc::new(Dial {
                        volume: o.volume.into(),
                        delay: o.delay_ms.into(),
                        stop: false.into(),
                        error: Mutex::new(None),
                    });
                    let (a, s, id, f) = (d.clone(), source.clone(), o.id.clone(), fade.clone());
                    let job = thread::spawn(move || {
                        if let Err(e) = play(&s, &id, &a, &f, |_| {}) {
                            *a.error.lock().unwrap() = Some(e.to_string());
                        }
                    });
                    live.insert(o.id.clone(), (d, job, Instant::now()));
                }
                *status.lock().unwrap() = live
                    .iter()
                    .map(|(id, (d, ..))| {
                        let bad = d.error.lock().unwrap().is_some();
                        (id.clone(), if bad { "failed" } else { "playing" }.into())
                    })
                    .collect();
                thread::sleep(Duration::from_millis(150));
            }
            for (d, job, _) in live.into_values() {
                d.stop.store(true, Relaxed);
                let _ = job.join();
            }
        });
        m.job = Some(job);
        m
    }
    pub fn status(&self) -> HashMap<String, String> {
        self.status.lock().unwrap().clone()
    }
}
impl Drop for Mirror {
    fn drop(&mut self) {
        self.stop.store(true, Relaxed);
        if let Some(j) = self.job.take() {
            let _ = j.join();
        }
    }
}

#[derive(Debug, Default, Clone)]
struct Report {
    captured: u64,
    /// 播放緩衝見底的次數
    dry: u32,
    jumps: u32,
    /// 離目標位置差幾毫秒
    off_ms: f64,
    peak: f32,
}

fn play(
    source: &str,
    output: &str,
    dial: &Dial,
    fade: &AtomicU32,
    mut report: impl FnMut(&Report),
) -> windows::core::Result<()> {
    use windows::Win32::Media::Audio::*;
    if audio::fake() {
        while !dial.stop.load(Relaxed) {
            thread::sleep(Duration::from_millis(20));
        }
        return Ok(());
    }
    // 兩邊都要同一種格式，取樣率由 Windows 轉換。
    let format = WAVEFORMATEX {
        wFormatTag: 3, // 浮點數
        nChannels: 2,
        nSamplesPerSec: RATE as u32,
        nAvgBytesPerSec: RATE as u32 * 8,
        nBlockAlign: 8,
        wBitsPerSample: 32,
        cbSize: 0,
    };
    let convert = AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY;
    unsafe {
        // 和擷取時間戳同一個時鐘，單位是格。
        let now = || audio::now() * RATE;
        let cap: IAudioClient = audio::client(source)?;
        cap.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            convert | AUDCLNT_STREAMFLAGS_LOOPBACK,
            5_000_000,
            0,
            &format,
            None,
        )?;
        let out: IAudioClient = audio::client(output)?;
        out.Initialize(
            AUDCLNT_SHAREMODE_SHARED,
            convert,
            2_000_000,
            0,
            &format,
            None,
        )?;
        let reader: IAudioCaptureClient = cap.GetService()?;
        let writer: IAudioRenderClient = out.GetService()?;
        let size = out.GetBufferSize()?;
        let fill = size.min((RATE * 0.06) as u32);
        // 緩衝之後，聲音到達輸出還要的時間。
        let tail = out.GetStreamLatency().unwrap_or(0) as f64 / 1e7 * RATE;
        cap.Start()?;
        let mut line = Line::new();
        let mut head = Head {
            pos: now(),
            off: 0.0,
            gain: 0.0,
            jumps: 0,
        };
        let mut rep = Report::default();
        let mut running = false;
        while !dial.stop.load(Relaxed) {
            while reader.GetNextPacketSize()? > 0 {
                let (mut data, mut n, mut flags, mut at) = (std::ptr::null_mut(), 0, 0, 0u64);
                reader.GetBuffer(&mut data, &mut n, &mut flags, None, Some(&mut at))?;
                let at = if flags & AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0 as u32 != 0 {
                    now() - f64::from(n)
                } else {
                    at as f64 / 1e7 * RATE
                };
                if flags & AUDCLNT_BUFFERFLAGS_SILENT.0 as u32 != 0 {
                    line.push(at, (0..n).map(|_| [0.0; 2]));
                } else {
                    let s = std::slice::from_raw_parts(data as *const [f32; 2], n as usize);
                    rep.peak = s.iter().fold(rep.peak, |m, f| m.max(f[0].abs()));
                    line.push(at, s.iter().copied());
                }
                reader.ReleaseBuffer(n)?;
                rep.captured += u64::from(n);
            }
            let pad = out.GetCurrentPadding()?;
            if running && pad == 0 {
                rep.dry += 1;
            }
            let n = fill.saturating_sub(pad);
            if n > 0 {
                let delay = f64::from(dial.delay.load(Relaxed)) / 1000.0 * RATE;
                let want = now() + f64::from(pad) + tail - delay - line.skew;
                rep.off_ms = (want - head.pos) / RATE * 1000.0;
                let step = head.speed(want);
                rep.jumps = head.jumps;
                let v = dial.volume.load(Relaxed) as f32 / 100.0;
                let target = v * v * fade.load(Relaxed) as f32 / 100.0;
                let p = writer.GetBuffer(n)? as *mut [f32; 2];
                for i in 0..n as usize {
                    head.gain += (target - head.gain) * 0.002;
                    let f = line.sample(head.pos);
                    *p.add(i) = f.map(|x| x * head.gain);
                    head.pos += step;
                }
                writer.ReleaseBuffer(n, 0)?;
            }
            if !running {
                out.Start()?;
                running = true;
            }
            report(&rep);
            thread::sleep(Duration::from_millis(8));
        }
        let _ = out.Stop();
        let _ = cap.Stop();
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn pauses_keep_the_delay() {
        let mut l = Line::new();
        l.push(1000.0, (0..441).map(|_| [1.0; 2]));
        // 停 1 秒後再來，要落在正確的時間。
        l.push(1441.0 + RATE, (0..441).map(|_| [0.5; 2]));
        assert_eq!(l.at(1000)[0], 1.0);
        assert_eq!(l.at(1441 + 20000)[0], 0.0);
        assert_eq!(l.at(1441 + 44100)[0], 0.5);
        assert_eq!(l.at(l.end)[0], 0.0, "還沒到的聲音是靜音");
        // 停很久也不能播到很久以前的聲音。
        l.push(1e8, (0..10).map(|_| [0.2; 2]));
        assert!((1..RING as i64 - 10).all(|i| l.at(l.end - 10 - i) == [0.0; 2]));
    }
    #[test]
    fn follows_a_drifting_clock_without_jumping() {
        // 來源慢百萬分之 200，連續 30 分鐘。
        let (mut l, mut h) = (
            Line::new(),
            Head {
                pos: 0.0,
                off: 0.0,
                gain: 1.0,
                jumps: 0,
            },
        );
        let (mut real, delay) = (0.0, RATE);
        h.pos = -delay;
        let mut worst: f64 = 0.0;
        for i in 0..180_000 {
            l.push(real, (0..441).map(|_| [1.0; 2]));
            real += 441.0 * 1.0002;
            let want = real - delay - l.skew;
            let step = h.speed(want);
            if i > 10_000 {
                worst = worst.max((want - h.pos).abs());
            }
            h.pos += step * 441.0 * 1.0002;
        }
        assert_eq!(h.jumps, 0);
        assert!(worst < RATE * 0.005, "偏離 {worst} 格");
        assert!(h.pos < l.end as f64, "不能播到還沒擷取的地方");
    }
    #[test]
    fn source_cannot_be_an_output() {
        assert!(blocked("a", "LG", "a").is_some());
        assert!(blocked("b", "Sonic Studio Virtual Mixer", "a").is_some());
        assert!(blocked("b", "LG", "a").is_none());
    }
    /// 真實裝置、完全靜音：ENCORECAST_FROM 與 ENCORECAST_TO 填輸出名稱。
    #[test]
    #[ignore]
    fn silent_trial() {
        let id = |k| audio::pick(Some(&std::env::var(k).unwrap())).unwrap().id;
        let (from, to) = (id("ENCORECAST_FROM"), id("ENCORECAST_TO"));
        let d = Arc::new(Dial {
            volume: 0.into(),
            delay: 3000.into(),
            stop: false.into(),
            error: Mutex::new(None),
        });
        let start = Instant::now();
        let mut said = 0;
        let stop = d.clone();
        play(&from, &to, &d, &AtomicU32::new(100), |r| {
            let s = start.elapsed().as_secs();
            if s >= said {
                println!("{s:>3}s {r:?}");
                said = s + 5;
            }
            stop.stop.store(s >= 50, Relaxed);
        })
        .unwrap();
    }
}
