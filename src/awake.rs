//! 播放時不讓電腦睡眠；螢幕仍可關閉。預設開啟。
use crate::{error::Result, store};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::time::Duration;
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_SYSTEM_REQUIRED, EXECUTION_STATE, SetThreadExecutionState,
};

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Setting {
    enabled: bool,
}
impl Default for Setting {
    fn default() -> Self {
        Self { enabled: true }
    }
}
/// 單獨一個檔案：背景程式連接時會整份寫回 config.json，放在一起可能蓋掉剛改的設定。
const FILE: &str = "awake.json";
/// 換歌或短暫暫停仍算播放中；安靜超過這麼久就讓電腦照常睡眠。
pub const GRACE: Duration = Duration::from_secs(if cfg!(debug_assertions) { 2 } else { 120 });

pub fn enabled() -> bool {
    store::read::<Setting>(FILE).is_ok_and(|s| s.enabled)
}

pub fn run(state: Option<&str>) -> Result<Value> {
    if let Some(s) = state {
        store::write(FILE, &Setting { enabled: s == "on" })?;
    }
    Ok(json!({"enabled": store::read::<Setting>(FILE)?.enabled}))
}

/// Windows 以執行緒記錄這個要求，所以設定與解除要在同一條執行緒。程式結束時 Windows 也會自動解除。
#[derive(Default)]
pub struct Awake {
    held: bool,
}
impl Awake {
    pub fn set(&mut self, want: bool) {
        if want != self.held {
            self.held = want && request(ES_CONTINUOUS | ES_SYSTEM_REQUIRED);
            if !want {
                request(ES_CONTINUOUS);
                // 重新計時，免得一解除就馬上睡著。
                request(ES_SYSTEM_REQUIRED);
            }
        }
    }
    pub fn held(&self) -> bool {
        self.held
    }
}
impl Drop for Awake {
    fn drop(&mut self) {
        self.set(false);
    }
}
fn request(flags: EXECUTION_STATE) -> bool {
    unsafe { SetThreadExecutionState(flags) }.0 != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    /// 這條執行緒目前的要求；設定時會回傳先前的值。
    fn now() -> EXECUTION_STATE {
        unsafe {
            let was = SetThreadExecutionState(ES_CONTINUOUS);
            SetThreadExecutionState(was | ES_CONTINUOUS);
            was
        }
    }
    #[test]
    fn sleep_is_blocked_only_while_held() {
        let blocked = || now().0 & ES_SYSTEM_REQUIRED.0 != 0;
        let mut a = Awake::default();
        assert!(!blocked());
        a.set(true);
        assert!(blocked() && a.held());
        a.set(false);
        assert!(!blocked() && !a.held());
        a.set(true);
        drop(a);
        assert!(!blocked(), "離開時一定要解除");
    }
}
