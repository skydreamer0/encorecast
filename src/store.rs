//! 設定與執行狀態。位置見 `home.rs`。
use crate::error::{Error, Result, err};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use std::{fs, path::PathBuf};

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub default_device: Option<String>,
    pub default_source: Option<String>,
    pub engine: Option<PathBuf>,
    pub devices: Vec<Saved>,
    /// 緩衝秒數；沒設定時用 `engine::BUFFER`。
    pub buffer: Option<u32>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Saved {
    pub id: String,
    pub name: String,
    pub location: String,
    /// 上次確認能播的格式，下次先試這個。
    pub format: Option<String>,
}

#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct State {
    /// starting / playing / reconnecting / stopped / failed
    pub phase: String,
    pub device: String,
    pub device_id: String,
    pub source: String,
    pub format: Option<String>,
    /// 播放時間確實有前進才是 true；音響不回報時間時為 false。
    pub verified: bool,
    pub source_silent: bool,
    /// 音響少播了幾秒。持續送資料時，只有網路跟不上才會增加。
    #[serde(default)]
    pub lost_seconds: u64,
    /// 這次連線以來，音響落後的秒數；同時播放的對齊會跟著跑掉。
    #[serde(default)]
    pub drift: u64,
    /// 這次播放用的緩衝秒數。
    pub buffer: u32,
    pub port: u16,
    /// good / speaker（音響的 Wi-Fi 不穩）/ computer（電腦到路由器不穩）/ unknown
    pub network: String,
    pub position: Option<String>,
    pub reconnects: u32,
    /// 同時播放的電腦輸出：id → playing / failed
    pub outputs: std::collections::HashMap<String, String>,
    /// 漸強的目標音量；沒有在漸強時是 None。
    pub fading_to: Option<u32>,
    /// 正在阻止電腦睡眠。
    pub awake: bool,
    pub error: Option<Error>,
}

/// 手機控制。`token` 等同密碼，不寫進日誌。
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Remote {
    pub enabled: bool,
    pub port: u16,
    pub token: String,
}
impl Default for Remote {
    fn default() -> Self {
        Self {
            enabled: false,
            port: 5902,
            token: String::new(),
        }
    }
}

pub use crate::home::dir as home;
pub fn path(name: &str) -> PathBuf {
    home().join(name)
}

pub fn read<T: DeserializeOwned + Default>(name: &str) -> Result<T> {
    match fs::read(path(name)) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| {
            err(
                "internal",
                t!(
                    "{file} is damaged: {why}",
                    file = path(name).display(),
                    why = e
                ),
                t!("Repair the file or move it away"),
            )
        }),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(T::default()),
        Err(e) => Err(e.into()),
    }
}
/// 先寫暫存檔再改名，讀的人不會看到寫到一半的內容。
pub fn write<T: Serialize>(name: &str, v: &T) -> Result<()> {
    fs::create_dir_all(home())?;
    let tmp = path(&format!("{name}.{}.tmp", std::process::id()));
    fs::write(&tmp, serde_json::to_vec_pretty(v).expect("可序列化"))?;
    let mut last = None;
    for _ in 0..20 {
        match fs::rename(&tmp, path(name)) {
            Ok(()) => return Ok(()),
            Err(e) => last = Some(e),
        }
        std::thread::sleep(std::time::Duration::from_millis(10));
    }
    Err(last.expect("至少試過一次").into())
}

/// 改名前的設定資料夾，以及要帶過來的檔案。執行狀態、鎖與日誌不帶。
const OLD: &str = ".tingbo";
const KEEP: [&str; 7] = [
    "config.json",
    "scenes.json",
    "outputs.json",
    "remote.json",
    "auto.json",
    "mic.json",
    "hotkeys.off",
];

/// 第一次執行時，把改名前（Tingbo）的設定複製過來。只複製，舊資料夾留著，要退回舊版時還能用。
/// 先放進暫存資料夾再一次改名，所以新資料夾只要存在，內容就是完整的。
pub fn adopt_old() -> Result<()> {
    static ONE: std::sync::Mutex<()> = std::sync::Mutex::new(());
    let _one = ONE.lock();
    let (old, new) = (crate::home::user(OLD), home());
    if std::env::var_os(crate::home::VAR).is_some()
        || new.exists()
        || !old.join("config.json").exists()
    {
        return Ok(());
    }
    // 舊版還在執行時，兩邊會搶同一台音響，設定也還可能再改。
    for name in ["worker.lock", "remote.lock"] {
        let busy = fs::File::open(old.join(name))
            .is_ok_and(|f| matches!(f.try_lock(), Err(fs::TryLockError::WouldBlock)));
        if busy {
            return Err(err(
                "old_version_running",
                t!("The old version, Tingbo, is still running"),
                t!(
                    "Right-click the Tingbo icon in the taskbar, choose “停止播放並結束” (stop and quit), end any tingbo.exe left in Task Manager, then try again"
                ),
            ));
        }
    }
    let tmp = crate::home::user(&format!(".encorecast.{}.tmp", std::process::id()));
    let _ = fs::remove_dir_all(&tmp);
    let made = fs::create_dir_all(&tmp).and_then(|()| {
        for name in KEEP.iter().filter(|n| old.join(n).exists()) {
            fs::copy(old.join(name), tmp.join(name))?;
        }
        fs::rename(&tmp, &new)
    });
    if made.is_err() {
        let _ = fs::remove_dir_all(&tmp);
        // 同時啟動的另一個指令已經做完。
        if new.exists() {
            return Ok(());
        }
    }
    Ok(made?)
}

impl Config {
    pub fn load() -> Result<Self> {
        read("config.json")
    }
    pub fn save(&self) -> Result<()> {
        write("config.json", self)
    }
    pub fn upsert(&mut self, s: Saved) {
        match self.devices.iter_mut().find(|d| d.id == s.id) {
            Some(d) => {
                let format = s.format.clone().or(d.format.clone());
                *d = Saved { format, ..s };
            }
            None => self.devices.push(s),
        }
    }
}
impl Remote {
    pub fn load() -> Result<Self> {
        read("remote.json")
    }
    pub fn save(&self) -> Result<()> {
        write("remote.json", self)
    }
}
impl State {
    pub fn load() -> Result<Self> {
        read("state.json")
    }
    pub fn save(&self) -> Result<()> {
        write("state.json", self)
    }
}

/// 背景程式持有這個鎖；程式結束時由系統釋放，所以不會誤認已消失的程式。
pub fn try_lock() -> Result<Option<fs::File>> {
    lock("worker.lock")
}
pub fn open_lock(name: &str) -> Result<fs::File> {
    fs::create_dir_all(home())?;
    Ok(fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path(name))?)
}
pub fn lock(name: &str) -> Result<Option<fs::File>> {
    let f = open_lock(name)?;
    match f.try_lock() {
        Ok(()) => Ok(Some(f)),
        Err(fs::TryLockError::WouldBlock) => Ok(None),
        Err(fs::TryLockError::Error(e)) => Err(e.into()),
    }
}
pub fn held(name: &str) -> Result<bool> {
    Ok(lock(name)?.is_none())
}
pub fn running() -> Result<bool> {
    held("worker.lock")
}
