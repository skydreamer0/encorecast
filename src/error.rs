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
    ("internal", 1, key!("Unexpected error")),
    ("usage", 2, key!("Wrong command or argument")),
    ("device_not_found", 3, key!("The speaker was not found")),
    ("device_unreachable", 3, key!("The speaker did not respond")),
    (
        "device_rejected",
        3,
        key!("The speaker refused a control command"),
    ),
    ("engine_missing", 4, key!("swyh-rs-cli.exe was not found")),
    ("engine_failed", 4, key!("The audio engine did not start")),
    (
        "port_busy",
        4,
        key!("Another program is using the streaming port"),
    ),
    (
        "old_version_running",
        4,
        key!("The old version, from before the rename, is still running"),
    ),
    (
        "playback_stalled",
        5,
        key!("The speaker accepted the stream, but its playback time is not moving"),
    ),
    (
        "taken_over",
        5,
        key!("The speaker switched to another source, so streaming stopped"),
    ),
    (
        "source_not_found",
        6,
        key!("The Windows audio output was not found"),
    ),
    (
        "audio_failed",
        6,
        key!("Could not read the Windows audio devices"),
    ),
    (
        "not_heard",
        6,
        key!("The microphone could not hear clearly enough to align"),
    ),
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
        err(
            "internal",
            e.to_string(),
            t!("Make sure the settings folder is writable"),
        )
    }
}
