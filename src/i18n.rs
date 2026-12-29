//! 介面文字。程式裡直接寫英文，`locales/<代碼>.json` 是英文對譯文的表；沒有翻譯的字句顯示英文。
//! 命令列、工作列程式、面板與手機頁共用。
//!
//! 新增語言：加一個 `locales/<代碼>.json`，再在 `LANGS` 加一行。`cargo test` 會檢查有沒有漏翻。
use std::{
    collections::HashMap,
    fmt::Display,
    sync::{
        OnceLock,
        atomic::{AtomicUsize, Ordering},
    },
};

pub struct Lang {
    pub code: &'static str,
    /// 用這種語言自己的寫法，看不懂目前語言的人也找得到。
    #[allow(dead_code)]
    pub name: &'static str,
    texts: &'static str,
}
pub const LANGS: &[Lang] = &[
    Lang {
        code: "en",
        name: "English",
        texts: "{}",
    },
    Lang {
        code: "zh-TW",
        name: "繁體中文",
        texts: include_str!("../locales/zh-TW.json"),
    },
];
/// 存在設定資料夾；沒有這個檔案就跟著 Windows。
pub const FILE: &str = "language.json";

static NOW: AtomicUsize = AtomicUsize::new(0);

/// 目前語言的文字：`t!("Stopped")`，或 `t!("Volume {n}", n = 20)`。
#[macro_export]
macro_rules! t {
    ($s:literal) => { $crate::i18n::text($s) };
    ($s:literal, $($k:ident = $v:expr),+ $(,)?) => {
        $crate::i18n::fill($s, &[$((stringify!($k), &$v as &dyn std::fmt::Display)),+])
    };
}
/// 標記之後才會用 `text` 翻譯的常數，讓漏翻檢查找得到。
#[macro_export]
macro_rules! key {
    ($s:literal) => {
        $s
    };
}

fn table(i: usize) -> &'static HashMap<String, String> {
    static ALL: OnceLock<Vec<HashMap<String, String>>> = OnceLock::new();
    &ALL.get_or_init(|| {
        LANGS
            .iter()
            .map(|l| serde_json::from_str(l.texts).expect("locales"))
            .collect()
    })[i]
}

fn text_in(lang: usize, s: &str) -> &str {
    table(lang).get(s).map_or(s, String::as_str)
}
pub fn text(s: &str) -> String {
    text_in(NOW.load(Ordering::Relaxed), s).to_string()
}
/// 只掃一次，填進去的內容就算有大括號也不會再被替換。
pub fn fill(s: &str, values: &[(&str, &dyn Display)]) -> String {
    let s = text(s);
    let (mut out, mut rest) = (String::new(), s.as_str());
    while let Some((before, after)) = rest.split_once('{') {
        out.push_str(before);
        let hit = after
            .split_once('}')
            .and_then(|(k, tail)| Some((values.iter().find(|v| v.0 == k)?, tail)));
        match hit {
            Some((v, tail)) => {
                out.push_str(&v.1.to_string());
                rest = tail;
            }
            None => {
                out.push('{');
                rest = after;
            }
        }
    }
    out + rest
}

pub fn now() -> &'static Lang {
    &LANGS[NOW.load(Ordering::Relaxed)]
}
/// 給面板與手機頁的整份對照表（JSON）。
#[allow(dead_code)]
pub fn table_json() -> &'static str {
    now().texts
}
/// 這句話在每種語言的寫法。
#[allow(dead_code)]
pub fn every(s: &str) -> impl Iterator<Item = &str> {
    (0..LANGS.len()).map(move |i| text_in(i, s))
}

/// 使用者選的語言代碼；`None` 是跟著 Windows。
pub fn chosen() -> Option<String> {
    let b = std::fs::read(crate::home::dir().join(FILE)).ok()?;
    serde_json::from_slice::<String>(&b)
        .ok()
        .filter(|c| LANGS.iter().any(|l| l.code == c))
}
/// 重新決定語言：`ENCORECAST_LANG`、使用者選的、Windows 顯示語言，都沒有就用英文。
/// 長時間執行的程式在每次動作前呼叫，改了語言不必重開。
pub fn refresh() {
    let want = std::env::var("ENCORECAST_LANG")
        .ok()
        .or_else(chosen)
        .unwrap_or_else(windows);
    NOW.store(pick(&want), Ordering::Relaxed);
}

/// 完全相同，或同一種語言的其他地區（en-GB 用 en，zh-HK 用 zh-TW）。
fn pick(want: &str) -> usize {
    let main = |c: &str| c.split('-').next().unwrap_or("").to_lowercase();
    LANGS
        .iter()
        .position(|l| l.code.eq_ignore_ascii_case(want))
        .or_else(|| LANGS.iter().position(|l| main(l.code) == main(want)))
        .unwrap_or(0)
}

/// Windows 顯示語言，例如 zh-TW。
fn windows() -> String {
    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetUserDefaultUILanguage() -> u16;
        fn LCIDToLocaleName(id: u32, name: *mut u16, len: i32, flags: u32) -> i32;
    }
    let mut b = [0u16; 85];
    let n = unsafe {
        LCIDToLocaleName(
            u32::from(GetUserDefaultUILanguage()),
            b.as_mut_ptr(),
            b.len() as i32,
            0,
        )
    };
    String::from_utf16_lossy(&b[..usize::try_from(n - 1).unwrap_or(0)])
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn picks_the_closest_language() {
        let code = |w| LANGS[pick(w)].code;
        assert_eq!(code("zh-tw"), "zh-TW");
        assert_eq!(code("zh-HK"), "zh-TW");
        assert_eq!(code("en-GB"), "en");
        assert_eq!(code("ja-JP"), "en");
        assert_eq!(code(""), "en");
        assert!(!windows().is_empty());
    }
    #[test]
    fn inserted_text_is_not_filled_again() {
        let s = fill("x {a} {b} {c", &[("a", &"{b}"), ("b", &1)]);
        assert_eq!(s, "x {b} 1 {c");
    }
}
