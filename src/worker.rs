//! 背景轉送：啟動引擎、試出能播的格式、監看並自動重連。
use crate::{
    audio::{self, Endpoint},
    engine::{self, Engine, Format},
    error::{Error, Result, err},
    mirror::Mirror,
    renderer::{self, Renderer},
    store::{self, Config, State},
};
use std::{
    fs,
    sync::atomic::Ordering::Relaxed,
    thread,
    time::{Duration, Instant},
};

#[derive(Debug, Clone, clap::Args)]
pub struct Job {
    #[arg(long)]
    pub location: String,
    #[arg(long)]
    pub source: String,
    #[arg(long)]
    pub port: u16,
    #[arg(long)]
    pub format: String,
    #[arg(long)]
    pub volume: Option<u32>,
    #[arg(long)]
    pub keep_windows_volume: bool,
}

const TICK: Duration = Duration::from_millis(500);
/// 十段，共 20 秒。
const FADE_STEP: Duration = Duration::from_millis(if cfg!(debug_assertions) { 100 } else { 2000 });
const MAX_RECONNECTS: u32 = 5;

fn stop_requested() -> bool {
    store::path("stop.request").exists()
}

/// Windows 音量會影響擷取到的大小聲，轉送期間固定 100%，結束後還原。
/// Windows 預設輸出通常接著喇叭或耳機，調高會突然很大聲，所以不動它。
struct VolumeLock {
    ep: Endpoint,
    before: Option<u32>,
}
impl VolumeLock {
    fn hold(&self) {
        if self.before.is_some() && self.ep.volume().is_ok_and(|(v, _)| v < 100) {
            let _ = self.ep.set_volume(100);
        }
    }
}
impl Drop for VolumeLock {
    fn drop(&mut self) {
        if let Some(v) = self.before {
            let _ = self.ep.set_volume(v);
        }
    }
}

pub fn run(job: &Job) -> Result<()> {
    // `status` 會短暫拿一下鎖來判斷，所以多試幾次。
    let mut lock = store::try_lock()?;
    for _ in 0..20 {
        if lock.is_some() {
            break;
        }
        thread::sleep(Duration::from_millis(50));
        lock = store::try_lock()?;
    }
    let Some(_lock) = lock else { return Ok(()) };
    let mut st = State {
        phase: "starting".into(),
        ..Default::default()
    };
    let r = forward(job, &mut st);
    match &r {
        Ok(()) => st.phase = "stopped".into(),
        Err(e) => {
            st.phase = "failed".into();
            st.error = Some(e.clone());
        }
    }
    st.save()?;
    r
}

fn forward(job: &Job, st: &mut State) -> Result<()> {
    let r = renderer::open(&job.location)?;
    let src = audio::pick(Some(&job.source))?;
    (st.device, st.device_id, st.source) = (r.name.clone(), r.id.clone(), src.name.clone());
    st.save()?;
    let mut cfg = Config::load()?;
    let last = cfg
        .devices
        .iter()
        .find(|d| d.id == r.id)
        .and_then(|d| d.format.clone());
    let ip = r.local_ip()?;
    let ep = Endpoint::open(&src.id)?;
    let before = if job.keep_windows_volume || src.default {
        None
    } else {
        Some(ep.volume()?.0)
    };
    st.port = job.port;
    st.buffer = cfg.buffer.unwrap_or(engine::BUFFER);
    let mut eng = Engine::start(&engine::find(&cfg)?, ip, job.port, &src.name, st.buffer)?;
    if let Some(v) = job.volume {
        r.set_volume(v)?;
    }
    let lock = VolumeLock { ep, before };
    lock.hold();

    let sink = r.sink().unwrap_or_default();
    let mut chosen = None;
    let mut last_err = None;
    for f in engine::order(&sink, last.as_deref(), Some(&job.format)) {
        if stop_requested() {
            return Ok(());
        }
        match try_play(&r, &engine::url(ip, job.port, f), f, st.buffer) {
            Ok(v) => {
                chosen = Some((f, v));
                break;
            }
            Err(e) if e.code == "device_unreachable" => return Err(e),
            Err(e) => last_err = Some(e),
        }
    }
    let Some((f, verified)) = chosen else {
        let _ = r.stop();
        return Err(last_err.unwrap_or_else(|| {
            err(
                "usage",
                format!("沒有 {} 這種格式", job.format),
                "用 --format auto",
            )
        }));
    };
    (st.phase, st.format, st.verified) = ("playing".into(), Some(f.name.into()), verified);
    if let Some(d) = cfg.devices.iter_mut().find(|d| d.id == r.id) {
        d.format = Some(f.name.into());
        cfg.save()?;
    }
    st.save()?;
    let url = engine::url(ip, job.port, f);
    let mirror = Mirror::start(&src.id);
    let out = watch(&r, &url, f, &mut eng, &lock, &mirror, st);
    drop(mirror);
    // 音響已被別人接手時不要去停它。
    if !matches!(&out, Err(e) if e.code == "taken_over") {
        let _ = r.stop();
    }
    out
}

/// 送出播放並確認真的在播。只看 PLAYING 不夠：有些音響會卡在第 1 秒卻仍回報 PLAYING。
fn try_play(r: &Renderer, url: &str, f: &Format, buffer: u32) -> Result<bool> {
    r.play(url, f.protocol)?;
    let start = Instant::now();
    let mut first = None;
    let mut playing = 0;
    // 緩衝存滿之前音響不會開始走。
    let limit = Duration::from_secs(10 + u64::from(buffer));
    while start.elapsed() < limit && !stop_requested() {
        thread::sleep(TICK);
        if r.transport()? == "PLAYING" {
            playing += 1;
        }
        if let Some(t) = r.position()?.time {
            let base = *first.get_or_insert(t);
            if t >= base + 2 {
                return Ok(true);
            }
        } else if playing >= 10 {
            return Ok(false); // 音響不回報時間，只能相信 PLAYING
        }
    }
    Err(err(
        "playback_stalled",
        format!("用 {} 格式播放時，時間沒有前進", f.name),
        "執行 `tingbo doctor` 檢查防火牆與格式",
    ))
}

fn watch(
    r: &Renderer,
    url: &str,
    f: &Format,
    eng: &mut Engine,
    lock: &VolumeLock,
    mirror: &Mirror,
    st: &mut State,
) -> Result<()> {
    let (mut moved, mut heard, mut polled) = (Instant::now(), Instant::now(), Instant::now());
    let mut last_time = None;
    // 起點（時刻、音響播放秒數）、已結算的損失。
    let (mut base, mut settled) = (None, 0);
    loop {
        thread::sleep(TICK);
        if stop_requested() {
            return Ok(());
        }
        if time_up() {
            fade_out(r, mirror);
            if stop_requested() || time_up() {
                stop_at(None)?;
                return Ok(());
            }
        }
        if track_over() {
            // 音響比 Spotify 慢幾秒，先讓最後一段播完。
            crate::media::pause();
            let end = Instant::now() + TAIL;
            while Instant::now() < end && !stop_requested() {
                thread::sleep(TICK);
            }
            stop_at(None)?;
            return Ok(());
        }
        if !eng.alive() {
            return Err(err(
                "engine_failed",
                "聲音引擎中途結束",
                format!("查看 {}", store::path("engine.log").display()),
            ));
        }
        lock.hold();
        if lock.ep.peak().is_ok_and(|p| p > 0.0001) {
            heard = Instant::now();
        }
        if polled.elapsed() < Duration::from_secs(2) {
            continue;
        }
        polled = Instant::now();
        st.outputs = mirror.status();
        st.source_silent = heard.elapsed() > Duration::from_secs(5);
        let problem: Option<Error> = match (r.position(), r.transport()) {
            (Ok(p), Ok(t)) => {
                if !p.uri.is_empty() && !p.uri.contains("/stream/swyh.") {
                    return Err(err(
                        "taken_over",
                        "音響改播其他來源，已停止轉送",
                        "要搶回來就再執行一次 `tingbo start`",
                    ));
                }
                if p.time != last_time {
                    moved = Instant::now();
                }
                last_time = p.time;
                if let Some(t) = p.time {
                    let (at, from) = *base.get_or_insert((Instant::now(), t));
                    let behind = at.elapsed().as_secs() as i64 - (t as i64 - from as i64);
                    // 音響回報的時間本來就會差 2–3 秒。
                    st.drift = if behind > 3 { behind as u64 } else { 0 };
                    st.lost_seconds = settled + st.drift;
                }
                st.position = p.text;
                let stalled = st.verified && moved.elapsed() > Duration::from_secs(10);
                let ended = matches!(t.as_str(), "STOPPED" | "NO_MEDIA_PRESENT");
                (stalled || ended)
                    .then(|| err("playback_stalled", "播放中斷", "執行 `tingbo doctor`"))
            }
            (Err(e), _) | (_, Err(e)) => Some(e),
        };
        if let Some(mut e) = problem {
            st.phase = "reconnecting".into();
            (settled, base) = (st.lost_seconds, None);
            st.drift = 0;
            let mut ok = false;
            for n in 0..MAX_RECONNECTS {
                st.save()?;
                match try_play(r, url, f, st.buffer) {
                    Ok(_) => {
                        ok = true;
                        break;
                    }
                    Err(x) => e = x,
                }
                let end = Instant::now() + Duration::from_secs(2 << n);
                while Instant::now() < end {
                    if stop_requested() {
                        return Ok(());
                    }
                    thread::sleep(TICK);
                }
            }
            if !ok {
                return Err(e);
            }
            st.phase = "playing".into();
            st.reconnects += 1;
            (moved, last_time) = (Instant::now(), None);
        }
        st.save()?;
    }
}

/// 設定幾點停止（Unix 秒）；None 是取消。
pub fn stop_at(when: Option<u64>) -> Result<()> {
    match when {
        Some(t) => fs::write(store::path("stop.at"), t.to_string())?,
        None => {
            let _ = fs::remove_file(store::path("stop.at"));
        }
    }
    Ok(())
}
const TRACK: &str = "track:";
const TAIL: Duration = Duration::from_millis(if cfg!(debug_assertions) { 300 } else { 4000 });

/// 播完這首就停。
pub fn stop_after_track(key: &str) -> Result<()> {
    Ok(fs::write(store::path("stop.at"), format!("{TRACK}{key}"))?)
}

/// 目前的睡眠定時：`{"until": 秒}`、`{"after_track": true}`，或 null。
pub fn sleep_status() -> serde_json::Value {
    let Ok(s) = fs::read_to_string(store::path("stop.at")) else {
        return serde_json::Value::Null;
    };
    if s.starts_with(TRACK) {
        return serde_json::json!({"after_track": true});
    }
    s.parse::<u64>()
        .map_or(serde_json::Value::Null, |t| serde_json::json!({"until": t}))
}

fn track_over() -> bool {
    let Ok(s) = fs::read_to_string(store::path("stop.at")) else {
        return false;
    };
    s.strip_prefix(TRACK)
        .is_some_and(|k| crate::media::track_key().is_some_and(|now| now != k))
}

fn time_up() -> bool {
    let at = fs::read_to_string(store::path("stop.at")).ok();
    let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    matches!((at.and_then(|t| t.parse::<u64>().ok()), now), (Some(t), Ok(n)) if n.as_secs() >= t)
}

/// 慢慢變小聲再停，最後還原音量，下次播放才不會沒聲音。
fn fade_out(r: &Renderer, mirror: &Mirror) {
    let Ok(v) = r.volume() else { return };
    let mut last = v;
    for i in (0..10).rev() {
        if stop_requested() || !time_up() {
            break;
        }
        mirror.fade.store(i * 10, Relaxed);
        last = v * i / 10;
        let _ = r.set_volume(last);
        thread::sleep(FADE_STEP);
    }
    if time_up() {
        crate::media::pause();
        let _ = r.stop();
        let _ = r.set_volume(v);
        return;
    }
    mirror.fade.store(100, Relaxed);
    if r.volume().is_ok_and(|now| now != last) {
        // 漸弱途中有人改了音量或換了場景，以對方的為準。
        return;
    }
    let _ = r.set_volume(v);
}

pub fn clear_stop_request() {
    let _ = fs::remove_file(store::path("stop.request"));
}
