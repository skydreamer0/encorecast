//! 設定資料夾的位置。命令列與工作列程式共用這個檔案。
use std::path::PathBuf;

pub const VAR: &str = "ENCORECAST_HOME";

/// 使用者資料夾裡的 `name`。
pub fn user(name: &str) -> PathBuf {
    PathBuf::from(std::env::var_os("USERPROFILE").unwrap_or_else(|| ".".into())).join(name)
}
/// 預設是使用者資料夾的 `.encorecast`，可用 `ENCORECAST_HOME` 改位置。
pub fn dir() -> PathBuf {
    std::env::var_os(VAR)
        .map(PathBuf::from)
        .unwrap_or_else(|| user(".encorecast"))
}
