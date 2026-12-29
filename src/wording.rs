//! 檢查介面文字：每種語言都翻齊、沒有多餘的字句、代入的名稱一致，程式裡也沒有漏掉的中文。
use crate::i18n;
use std::{
    collections::{BTreeMap, BTreeSet},
    path::Path,
};

fn read(path: &str) -> String {
    std::fs::read_to_string(Path::new(env!("CARGO_MANIFEST_DIR")).join(path))
        .unwrap()
        .replace("\r\n", "\n")
}
fn sources() -> Vec<(String, String)> {
    let src = std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("src")).unwrap();
    let mut names: Vec<String> = src
        .map(|f| format!("src/{}", f.unwrap().file_name().to_string_lossy()))
        .filter(|f| f != "src/wording.rs" && f != "src/i18n.rs")
        .collect();
    names.extend(
        [
            "app/src-tauri/src/main.rs",
            "app/ui/index.html",
            "app/ui/app.js",
            "app/ui/boot.js",
            "app/ui/volume.js",
        ]
        .map(Into::into),
    );
    names.into_iter().map(|n| (n.clone(), read(&n))).collect()
}

/// `t!("…")`、`key!("…")` 與 `tr("…")` 裡的字串。
fn called(text: &str, out: &mut BTreeSet<String>) {
    for start in ["t!(", "key!(", "tr("] {
        for (i, _) in text.match_indices(start) {
            let inside = text[..i]
                .chars()
                .next_back()
                .is_some_and(|c| c.is_alphanumeric() || c == '_');
            let rest = text[i + start.len()..].trim_start();
            if inside || !rest.starts_with('"') {
                continue;
            }
            let mut s = serde_json::Deserializer::from_str(rest).into_iter::<String>();
            out.insert(
                s.next()
                    .unwrap()
                    .unwrap_or_else(|e| panic!("{e}：{rest:.60}")),
            );
        }
    }
}
/// HTML 裡看得到的文字與給螢幕報讀的標籤。
fn shown(html: &str, out: &mut BTreeSet<String>) {
    let mut html = html.to_string();
    for tag in ["style", "script"] {
        while let Some(i) = html.find(&format!("<{tag}")) {
            let end = format!("</{tag}>");
            let j = i + html[i..].find(&end).unwrap() + end.len();
            html.replace_range(i..j, "");
        }
    }
    let texts = html.split('>').filter_map(|x| x.split('<').next());
    let labels = ["aria-label=\"", "placeholder=\""]
        .into_iter()
        .flat_map(|a| html.split(a).skip(1).filter_map(|x| x.split('"').next()));
    for s in texts.chain(labels).map(str::trim) {
        // 名稱與按鍵不用翻。
        if s.chars().any(char::is_alphabetic) && s != "EncoreCast" && !s.starts_with("Ctrl") {
            out.insert(s.to_string());
        }
    }
}
fn help(c: &clap::Command, out: &mut BTreeSet<String>) {
    out.extend(c.get_about().map(ToString::to_string));
    for a in c.get_arguments() {
        out.extend(a.get_help().map(ToString::to_string));
    }
    c.get_subcommands().for_each(|c| help(c, out));
}
fn blanks(s: &str) -> BTreeSet<&str> {
    s.split('{')
        .skip(1)
        .filter_map(|x| x.split_once('}').map(|x| x.0))
        .collect()
}

#[test]
fn every_language_is_complete() {
    let mut used = BTreeSet::new();
    for (name, text) in sources() {
        called(&text, &mut used);
        if name.ends_with(".html") {
            shown(&text, &mut used);
        }
    }
    help(&<crate::Cli as clap::CommandFactory>::command(), &mut used);
    let files = std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("locales")).unwrap();
    assert_eq!(files.count(), i18n::LANGS.len() - 1, "檔案要登記在 LANGS");
    for l in i18n::LANGS.iter().filter(|l| l.code != "en") {
        let t: BTreeMap<String, String> =
            serde_json::from_str(&read(&format!("locales/{}.json", l.code))).unwrap();
        let have: BTreeSet<String> = t.keys().cloned().collect();
        let missing: Vec<_> = used.difference(&have).collect();
        let extra: Vec<_> = have.difference(&used).collect();
        assert!(missing.is_empty(), "{} 還沒翻：{missing:#?}", l.code);
        assert!(extra.is_empty(), "{} 用不到了：{extra:#?}", l.code);
        for (en, text) in &t {
            assert_eq!(blanks(en), blanks(text), "{}：{en}", l.code);
        }
    }
}

#[test]
fn source_text_is_english() {
    let han = |s: &str| s.chars().any(|c| ('\u{3000}'..'\u{a000}').contains(&c));
    for (name, text) in sources() {
        let text = if name.ends_with(".rs") {
            text.split("#[cfg(test)]\nmod tests")
                .next()
                .unwrap()
                .to_string()
        } else {
            text
        };
        for l in text.lines() {
            let code = l.split("// ").next().unwrap().trim();
            // 聽懂中文指令的詞、已簽章捷徑的名稱，以及舊版選單上的字，本來就要是中文。
            let meant = name == "src/remote.rs"
                || code.contains("停止播放並結束")
                || code.starts_with("//")
                || code.contains(".expect(\"") // 給開發者看的
                || code.contains("assert!(");
            assert!(meant || !han(code), "{name}：{code}");
        }
    }
}
