//! 設定與執行狀態。預設放在使用者資料夾的 `.tingbo`，可用 `TINGBO_HOME` 改位置。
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
    pub position: Option<String>,
    pub reconnects: u32,
    /// 同時播放的電腦輸出：id → playing / failed
    pub outputs: std::collections::HashMap<String, String>,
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

pub fn home() -> PathBuf {
    std::env::var_os("TINGBO_HOME")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_else(|| ".".into()))
                .join(".tingbo")
        })
}
pub fn path(name: &str) -> PathBuf {
    home().join(name)
}

pub fn read<T: DeserializeOwned + Default>(name: &str) -> Result<T> {
    match fs::read(path(name)) {
        Ok(b) => serde_json::from_slice(&b).map_err(|e| {
            err(
                "internal",
                format!("{} 格式錯誤：{e}", path(name).display()),
                "修正或移走這個檔案",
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
pub fn lock(name: &str) -> Result<Option<fs::File>> {
    fs::create_dir_all(home())?;
    let f = fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(path(name))?;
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
