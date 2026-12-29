//! 漸強：開始播放後，在設定的時間內從小聲升到場景音量。
//! 只要有人調音量、停止或執行別的場景就放棄，之後不再動音量。
use crate::{error::Result, renderer::Renderer, scene, store};
use serde::{Deserialize, Serialize};
use std::fs;

const FILE: &str = "fade.json";
/// 背景程式「看音量再調整」與指令「放棄漸強」不能交錯，否則會蓋掉使用者剛調的音量。
const LOCK: &str = "fade.lock";
/// 從這個音量開始。
const LOW: u32 = 1;
const MINUTE: u64 = if cfg!(debug_assertions) { 1 } else { 60 };
/// 背景程式大約多久調一次。
pub const POLL: u64 = 2;

#[derive(Debug, Default, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Fade {
    /// 場景音量，絕不超過。
    to: u32,
    minutes: u32,
    /// 上次設定的音量。
    last: u32,
    /// 設定後音響回報的音量；有些音響刻度較粗或晚一點才更新，會和 `last` 不同。
    seen: Option<u32>,
    /// 送出後沒收到回覆的音量，不知道有沒有生效。
    unsure: Option<u32>,
    /// 開始漸強的時刻（Unix 秒）；0 是還在連接。
    since: u64,
    /// 原本的音量，連接失敗時還原。
    before: Option<u32>,
    /// 連接途中取消了，只等著還原音量。
    dropped: bool,
}

impl Fade {
    pub fn new(to: u32, minutes: u32) -> Self {
        Self {
            to,
            minutes,
            last: LOW.min(to),
            ..Default::default()
        }
    }
    pub fn target(&self) -> u32 {
        self.to
    }
    /// 一起播放的電腦輸出照這個比例變大聲。
    pub fn percent(&self) -> u32 {
        (self.last * 100).checked_div(self.to).unwrap_or(100)
    }
    /// 音響現在的音量是我們設的；不是的話就是有人調過。
    fn ours(&self, now: u32) -> bool {
        now == self.last || self.seen == Some(now) || self.unsure == Some(now)
    }
    fn next(&self, now: u64) -> u32 {
        let total = u64::from(self.minutes) * MINUTE;
        let gone = now.saturating_sub(self.since).min(total);
        let low = LOW.min(self.to);
        let rise = u64::from(self.to - low);
        let goal = low + (rise * gone).checked_div(total).unwrap_or(rise) as u32;
        // 斷線重連或電腦睡醒後落後很多時，也要慢慢追，不能突然變大聲。
        let most = 1 + (2 * rise * POLL).checked_div(total).unwrap_or(rise) as u32;
        goal.min(self.last + most).max(self.last).min(self.to)
    }
    pub fn save(&self) -> Result<()> {
        store::write(FILE, self)
    }
}

fn read() -> Option<Fade> {
    if !store::path(FILE).exists() {
        return None;
    }
    store::read(FILE).ok()
}
/// 進行中的漸強。
pub fn load() -> Option<Fade> {
    read().filter(|f| !f.dropped)
}
fn guard() -> Result<fs::File> {
    let f = store::open_lock(LOCK)?;
    f.lock()?;
    Ok(f)
}
fn clear() {
    let _ = fs::remove_file(store::path(FILE));
}
/// 停止或改播別的：放棄漸強，之後不會再變大聲。還在連接就先記著，讓 `Undo` 還原原本的音量。
pub fn cancel() -> Result<()> {
    let _g = guard()?;
    match read() {
        Some(f) if f.since == 0 && f.before.is_some() => Fade { dropped: true, ..f }.save(),
        _ => {
            clear();
            Ok(())
        }
    }
}
/// 有人指定了音量：整個放棄，也不還原。
pub fn forget() -> Result<()> {
    let _g = guard()?;
    clear();
    Ok(())
}

/// 先轉到小聲，再交給背景程式慢慢升。
pub fn apply(r: &Renderer, f: &Fade) -> Result<()> {
    let _g = guard()?;
    lower(r, f)
}
fn lower(r: &Renderer, f: &Fade) -> Result<()> {
    let before = r.volume().ok();
    r.set_volume(f.last)?;
    Fade {
        before,
        seen: r.volume().ok(),
        ..f.clone()
    }
    .save()
}
/// 背景程式連接前呼叫。換緩衝而重連時接著原本的進度，不重新轉小聲。
pub fn begin(r: &Renderer) -> Result<Undo<'_>> {
    let _g = guard()?;
    if let Some(f) = load().filter(|f| f.since == 0) {
        lower(r, &f)?;
    }
    Ok(Undo(r))
}
/// 背景程式結束時，如果還沒開始漸強（沒接上，或連接途中取消），就還原原本的音量，
/// 下次才不會幾乎沒聲音。中途有人調過就不動。
pub struct Undo<'a>(&'a Renderer);
impl Drop for Undo<'_> {
    fn drop(&mut self) {
        let Ok(_g) = guard() else { return };
        if let Some(f) = read()
            && let Some(v) = f.before.filter(|_| f.since == 0)
            && self.0.volume().is_ok_and(|now| f.ours(now))
        {
            let _ = self.0.set_volume(v);
        }
        clear();
    }
}

/// 調一次。結束或放棄後回傳 `None`。
pub fn step(r: &Renderer) -> Option<Fade> {
    let _g = guard().ok()?;
    let Some(mut f) = load() else {
        clear();
        return None;
    };
    if f.since == 0 {
        f.since = scene::now();
    }
    // 讀不到就下次再說。
    if let Ok(v) = r.volume() {
        if !f.ours(v) {
            clear();
            return None;
        }
        if f.unsure == Some(v) {
            f.last = v;
        }
        f.unsure = None;
        let v = f.next(scene::now());
        if v > f.last {
            match r.set_volume(v) {
                Ok(()) => (f.last, f.seen) = (v, r.volume().ok()),
                Err(_) => f.unsure = Some(v),
            }
        }
        if f.last >= f.to {
            clear();
            return None;
        }
    }
    if f.save().is_err() {
        clear();
        return None;
    }
    Some(f)
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 照時間一路調到底，回傳經過的音量。
    fn climb(to: u32, minutes: u32, seconds: impl Iterator<Item = u64>) -> Vec<u32> {
        let mut f = Fade::new(to, minutes);
        f.since = 1000;
        let mut all = vec![f.last];
        for s in seconds {
            f.last = f.next(1000 + s);
            all.push(f.last);
        }
        all
    }
    #[test]
    fn rises_to_the_target_and_never_past_it() {
        for (to, minutes) in [(10, 10), (100, 1), (8, 60), (2, 30), (1, 5), (0, 5)] {
            let total = u64::from(minutes) * MINUTE;
            let v = climb(to, minutes, (0..=total * 2).step_by(POLL as usize));
            assert_eq!(v[0], to.min(1));
            assert!(v.is_sorted() && v.iter().all(|x| *x <= to), "{to} {v:?}");
            assert_eq!(v.last(), Some(&to));
        }
        // 一半的時間大約到一半的音量。
        let half = climb(21, 20, (0..=10 * MINUTE).step_by(POLL as usize));
        assert_eq!(half.last(), Some(&11));
    }
    #[test]
    fn catches_up_slowly_after_a_gap() {
        let mut f = Fade::new(41, 60);
        f.since = 1000;
        // 中斷了大半段時間才回來。
        let late = 1000 + 50 * MINUTE;
        assert!(f.next(late) <= 1 + 1 + (2 * 40 * POLL / (60 * MINUTE)) as u32);
        // 時鐘被往回調，也不會變小聲。
        f.last = 20;
        assert_eq!(f.next(10), 20);
    }
}
