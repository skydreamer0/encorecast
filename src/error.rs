//! 錯誤一律帶固定代碼與建議做法，讓 AI 不必解析文字就能決定下一步。
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Error {
    pub code: String,
    pub message: String,
    pub fix: String,
}
pub type Result<T> = std::result::Result<T, Error>;

/// (代碼, 結束碼, 意思)。`schema` 指令直接輸出這張表。
pub const CODES: &[(&str, i32, &str)] = &[
    ("internal", 1, "未預期的錯誤"),
    ("usage", 2, "指令或參數不正確"),
    ("device_not_found", 3, "找不到指定的音響"),
    ("device_unreachable", 3, "音響沒有回應"),
    ("device_rejected", 3, "音響拒絕了控制指令"),
    ("engine_missing", 4, "找不到 swyh-rs-cli.exe"),
    ("engine_failed", 4, "聲音引擎沒有成功啟動"),
    ("port_busy", 4, "串流連接埠被其他程式占用"),
    ("playback_stalled", 5, "音響接受了串流，但播放時間沒有前進"),
    ("taken_over", 5, "音響改播其他來源，已停止轉送"),
    ("source_not_found", 6, "找不到指定的 Windows 音訊輸出"),
    ("audio_failed", 6, "無法讀取 Windows 音訊裝置"),
    ("not_heard", 6, "麥克風聽不清楚，無法對齊"),
];

pub fn err(code: &str, message: impl Into<String>, fix: impl Into<String>) -> Error {
    debug_assert!(CODES.iter().any(|c| c.0 == code), "未登記的代碼 {code}");
    Error {
        code: code.into(),
        message: message.into(),
        fix: fix.into(),
    }
}

impl Error {
    pub fn exit_code(&self) -> i32 {
        CODES.iter().find(|c| c.0 == self.code).map_or(1, |c| c.1)
    }
}
impl From<std::io::Error> for Error {
    fn from(e: std::io::Error) -> Self {
        err("internal", e.to_string(), "確認設定資料夾可以寫入")
    }
}
