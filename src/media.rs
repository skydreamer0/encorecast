//! 對播放程式按「播放／暫停」，用的是 Windows 內建的媒體控制，不需要任何帳號或 API。
use crate::error::{Result, err};
use serde_json::{Value, json};
use std::{
    os::windows::process::CommandExt,
    process::Command,
    thread,
    time::{Duration, Instant},
};
use windows::Media::Control::{
    GlobalSystemMediaTransportControlsSession as Session,
    GlobalSystemMediaTransportControlsSessionManager as Manager,
    GlobalSystemMediaTransportControlsSessionPlaybackStatus as Status,
};
use windows::Storage::Streams::DataReader;

/// 只控制 Spotify，不會誤播瀏覽器裡暫停的影片。
fn spotify() -> Option<Session> {
    let m = Manager::RequestAsync().ok()?.join().ok()?;
    m.GetSessions().ok()?.into_iter().find(|s| {
        s.SourceAppUserModelId()
            .is_ok_and(|n| n.to_string().to_lowercase().contains("spotify"))
    })
}

fn playing(s: &Session) -> bool {
    s.GetPlaybackInfo()
        .and_then(|i| i.PlaybackStatus())
        .is_ok_and(|p| p == Status::Playing)
}

/// 讓 Spotify 接著播上次的音樂；沒開就打開。
/// 不看其他程式：有些背景網頁元件會一直回報「正在播放」。回傳是否真的在播。
pub fn play() -> bool {
    if crate::audio::fake() {
        return true;
    }
    let mut s = spotify();
    if s.is_none() {
        let _ = Command::new("explorer.exe")
            .arg("spotify:")
            .creation_flags(crate::engine::NO_WINDOW)
            .spawn();
    }
    let end = Instant::now() + Duration::from_secs(20);
    // 途中按了停止就不要再播。
    while Instant::now() < end && crate::store::running().unwrap_or(false) {
        if let Some(s) = &s {
            if playing(s) {
                return true;
            }
            let _ = s.TryPlayAsync().and_then(|r| r.join());
        }
        thread::sleep(Duration::from_secs(1));
        s = spotify();
    }
    false
}

pub fn pause() {
    if crate::audio::fake() {
        return;
    }
    if let Some(s) = spotify().filter(playing) {
        let _ = s.TryPauseAsync().and_then(|r| r.join());
    }
}

#[derive(clap::Subcommand, Clone, Copy)]
pub enum Action {
    /// Show the current song
    Status {
        /// Include the cover image as a data: URL, about 200 KB
        #[arg(long)]
        cover: bool,
    },
    Play,
    Pause,
    /// Switch between play and pause
    Toggle,
    Next,
    Previous,
}

struct Track {
    title: String,
    artist: String,
    album: String,
}

fn track(s: &Session) -> windows::core::Result<Track> {
    let p = s.TryGetMediaPropertiesAsync()?.join()?;
    Ok(Track {
        title: p.Title()?.to_string(),
        artist: p.Artist()?.to_string(),
        album: p.AlbumTitle()?.to_string(),
    })
}

pub fn is_playing() -> bool {
    if crate::audio::fake() {
        return !crate::store::path("fake.paused").exists();
    }
    spotify().is_some_and(|s| playing(&s))
}

/// 用來分辨換歌了沒。讀不到時回傳 None，不當成換歌。
pub fn track_key() -> Option<String> {
    if crate::audio::fake() {
        let f = std::fs::read_to_string(crate::store::path("fake.track"));
        return Some(f.unwrap_or_else(|_| "Fake Song".into()));
    }
    let t = track(&spotify()?).ok()?;
    (!t.title.is_empty()).then(|| format!("{}\n{}\n{}", t.title, t.artist, t.album))
}

fn cover(s: &Session) -> windows::core::Result<Option<String>> {
    let Ok(image) = s.TryGetMediaPropertiesAsync()?.join()?.Thumbnail() else {
        return Ok(None);
    };
    let stream = image.OpenReadAsync()?.join()?;
    let size = stream.Size()?;
    if size == 0 || size > 4_000_000 {
        return Ok(None);
    }
    let r = DataReader::CreateDataReader(&stream)?;
    let n = r.LoadAsync(size as u32)?.join()?;
    let mut b = vec![0; n as usize];
    r.ReadBytes(&mut b)?;
    let kind = match b.get(..3) {
        Some([0x89, b'P', b'N']) => "png",
        Some([0xff, 0xd8, _]) => "jpeg",
        _ => return Ok(None),
    };
    Ok(Some(format!("data:image/{kind};base64,{}", base64(&b))))
}

fn base64(b: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(b.len().div_ceil(3) * 4);
    for c in b.chunks(3) {
        let n = c.iter().fold(0u32, |n, x| n << 8 | u32::from(*x)) << (8 * (3 - c.len()));
        for i in 0..4 {
            out.push(if i > c.len() {
                '='
            } else {
                T[(n >> (18 - 6 * i) & 63) as usize] as char
            });
        }
    }
    out
}

fn status(with_cover: bool) -> Value {
    if crate::audio::fake() {
        return json!({"open": true, "playing": is_playing(), "title": track_key(), "artist": "Fake Artist",
            "album": "", "can_next": true, "can_previous": true});
    }
    let Some(s) = spotify() else {
        return json!({"open": false, "playing": false});
    };
    let t = track(&s).ok();
    let can = |f: fn(
        &windows::Media::Control::GlobalSystemMediaTransportControlsSessionPlaybackControls,
    ) -> windows::core::Result<bool>| {
        s.GetPlaybackInfo()
            .and_then(|i| i.Controls())
            .and_then(|c| f(&c))
            .unwrap_or(false)
    };
    let mut v = json!({
        "open": true, "playing": playing(&s),
        "title": t.as_ref().map(|t| &t.title), "artist": t.as_ref().map(|t| &t.artist),
        "album": t.as_ref().map(|t| &t.album),
        "can_next": can(|c| c.IsNextEnabled()), "can_previous": can(|c| c.IsPreviousEnabled()),
    });
    if with_cover {
        v["cover"] = json!(cover(&s).ok().flatten());
    }
    v
}

pub fn run(a: Action) -> Result<Value> {
    if let Action::Status { cover } = a {
        return Ok(status(cover));
    }
    if crate::audio::fake() {
        return Ok(status(false));
    }
    let Some(s) = spotify() else {
        // 已經連上音響時，順便打開 Spotify 接著播。
        if matches!(a, Action::Play | Action::Toggle) && play() {
            return Ok(status(false));
        }
        return Err(err(
            "usage",
            t!("Spotify is not open"),
            t!("Open Spotify and play a song"),
        ));
    };
    let was = playing(&s);
    let before = track_key();
    let done = match a {
        Action::Play => s.TryPlayAsync(),
        Action::Pause => s.TryPauseAsync(),
        Action::Toggle if was => s.TryPauseAsync(),
        Action::Toggle => s.TryPlayAsync(),
        Action::Next => s.TrySkipNextAsync(),
        Action::Previous => s.TrySkipPreviousAsync(),
        Action::Status { .. } => unreachable!(),
    }
    .and_then(|r| r.join())
    .unwrap_or(false);
    if !done {
        return Err(err(
            "usage",
            t!("Spotify did not accept this action"),
            t!("Do it once in Spotify itself"),
        ));
    }
    // Spotify 稍後才會更新狀態，等它變了再回報。
    let skip = matches!(a, Action::Next | Action::Previous);
    let want = match a {
        Action::Pause => false,
        Action::Toggle => !was,
        _ => true,
    };
    let end = Instant::now() + Duration::from_millis(1200);
    while Instant::now() < end {
        if if skip {
            track_key() != before
        } else {
            playing(&s) == want
        } {
            break;
        }
        thread::sleep(Duration::from_millis(80));
    }
    Ok(status(false))
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_pads() {
        for (a, b) in [
            ("", ""),
            ("f", "Zg=="),
            ("fo", "Zm8="),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg=="),
        ] {
            assert_eq!(super::base64(a.as_bytes()), b);
        }
    }

    /// 只讀取，不會出聲或改變播放。
    #[test]
    #[ignore]
    fn reads_cover() {
        let v = super::status(true);
        assert!(
            v["cover"]
                .as_str()
                .is_some_and(|c| c.starts_with("data:image/") && c.len() > 1000)
        );
        assert!(!v["title"].as_str().unwrap_or("").is_empty());
    }

    /// 只查詢，不會出聲。先打開 Spotify，再執行 `cargo test finds_spotify -- --ignored`。
    #[test]
    #[ignore]
    fn finds_spotify() {
        assert!(super::spotify().is_some());
    }
}
