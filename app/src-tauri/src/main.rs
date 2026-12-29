//! 工作列面板。只負責顯示與收集選擇，所有動作都交給同資料夾的 `encorecast.exe`。
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[macro_use]
#[path = "../../../src/i18n.rs"]
mod i18n;
#[path = "../../../src/home.rs"]
mod home;

use serde_json::{Value, json};
use std::{
    os::windows::process::CommandExt,
    path::PathBuf,
    process::Command,
    sync::{Mutex, mpsc},
    thread,
    time::{Duration, Instant},
};
use tauri::{
    AppHandle, Emitter, Manager, PhysicalPosition, WebviewWindow, WindowEvent,
    menu::{Menu, MenuItem},
    tray::{MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent},
};

use tauri_plugin_global_shortcut::{GlobalShortcutExt, ShortcutState};

const NO_WINDOW: u32 = 0x0800_0000;
const ALLOWED: &[&str] = &[
    "devices", "add", "sources", "start", "stop", "status", "volume", "doctor", "remote", "scene",
    "output", "music", "sleep", "buffer", "auto", "awake", "language",
];

#[derive(Default)]
struct Hidden(Mutex<Option<Instant>>);

fn exe() -> PathBuf {
    std::env::var_os("ENCORECAST_CLI")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            std::env::current_exe()
                .ok()
                .and_then(|p| Some(p.parent()?.join("encorecast.exe")))
                .unwrap_or_default()
        })
}

fn call(args: &[String]) -> Value {
    let fail = |m: String| json!({"ok": false, "error": {"code": "app", "message": m, "fix": t!("Keep encorecast.exe in the same folder as this program")}});
    if !args.first().is_some_and(|a| ALLOWED.contains(&a.as_str())) {
        return fail(t!("This command is not allowed"));
    }
    match Command::new(exe())
        .args(args)
        .arg("--json")
        .creation_flags(NO_WINDOW)
        .output()
    {
        Ok(o) => serde_json::from_slice(&o.stdout)
            .unwrap_or_else(|_| fail(t!("encorecast.exe did not respond properly"))),
        Err(e) => fail(t!("Could not run encorecast.exe: {why}", why = e)),
    }
}

#[tauri::command]
async fn cli(args: Vec<String>) -> Value {
    tauri::async_runtime::spawn_blocking(move || call(&args))
        .await
        .unwrap_or_else(|e| json!({"ok": false, "error": {"code": "app", "message": e.to_string(), "fix": t!("Try again")}}))
}

/// 按一次調整的音量。
const STEP: i64 = 2;
const KEYS: [(&str, &str, i64); 3] = [
    ("ctrl+alt+KeyP", "Ctrl + Alt + P", 0),
    ("ctrl+alt+ArrowUp", "Ctrl + Alt + ↑", STEP),
    ("ctrl+alt+ArrowDown", "Ctrl + Alt + ↓", -STEP),
];
#[derive(Default)]
struct Failed(Mutex<Vec<&'static str>>);

/// 有這個檔案就是關閉快捷鍵。
fn keys_off() -> PathBuf {
    home::dir().join("hotkeys.off")
}

fn register(app: &AppHandle, on: bool) {
    let g = app.global_shortcut();
    let _ = g.unregister_all();
    let mut failed = vec![];
    if on {
        failed.extend(
            KEYS.iter()
                .filter(|k| g.register(k.0).is_err())
                .map(|k| k.1),
        );
    }
    *app.state::<Failed>().0.lock().unwrap() = failed;
}

/// 查看或開關快捷鍵；被其他程式占用的列在 failed。
#[tauri::command]
fn hotkeys(app: AppHandle, on: Option<bool>) -> Value {
    if let Some(on) = on {
        let _ = if on {
            std::fs::remove_file(keys_off())
        } else {
            std::fs::write(keys_off(), b"")
        };
        register(&app, on);
    }
    json!({"on": !keys_off().exists(), "failed": *app.state::<Failed>().0.lock().unwrap()})
}

/// 連按時合併成一次調整，不會排隊慢慢變。
fn press(keys: mpsc::Receiver<(AppHandle, i64)>) {
    while let Ok((app, first)) = keys.recv() {
        let all: Vec<i64> = std::iter::once(first)
            .chain(keys.try_iter().map(|k| k.1))
            .collect();
        if all.iter().filter(|k| **k == 0).count() % 2 == 1 {
            call(&["music".into(), "toggle".into()]);
        }
        let by: i64 = all.iter().sum();
        if by != 0
            && let Some(v) = call(&["volume".into()])["data"]["volume"].as_i64()
        {
            call(&["volume".into(), (v + by).clamp(0, 100).to_string()]);
        }
        // 面板開著時立刻跟著變。
        let _ = app.emit("keys", ());
    }
}

#[tauri::command]
fn dismiss(window: WebviewWindow) {
    hide(&window);
}

fn hide(w: &WebviewWindow) {
    let _ = w.hide();
    let _ = w.emit("shown", false);
    *w.state::<Hidden>().0.lock().unwrap() = Some(Instant::now());
}

/// 靠著工作列圖示開啟，並留在螢幕可用範圍內。
fn open(app: &AppHandle, near: Option<(f64, f64)>) {
    let Some(w) = app.get_webview_window("main") else {
        return;
    };
    let mon = near
        .and_then(|(x, y)| w.monitor_from_point(x, y).ok().flatten())
        .or_else(|| w.primary_monitor().ok().flatten());
    if let (Some(m), Ok(size)) = (mon, w.outer_size()) {
        let a = m.work_area();
        let (left, top) = (a.position.x, a.position.y);
        let (right, bottom) = (left + a.size.width as i32, top + a.size.height as i32);
        let (sw, sh) = (size.width as i32, size.height as i32);
        let gap = (12.0 * m.scale_factor()) as i32;
        let (cx, cy) = near.map_or((right, bottom), |(x, y)| (x as i32, y as i32));
        let x = (cx - sw / 2).clamp(left + gap, (right - sw - gap).max(left + gap));
        let y = (cy - sh - gap).clamp(top + gap, (bottom - sh - gap).max(top + gap));
        let _ = w.set_position(PhysicalPosition::new(x, y));
    }
    let _ = w.show();
    let _ = w.set_focus();
    let _ = w.emit("shown", true);
}

/// 工作列選單的文字，換語言時要跟著改。
struct Labels {
    open: MenuItem<tauri::Wry>,
    quit: MenuItem<tauri::Wry>,
}
fn labels() -> [String; 2] {
    [t!("Open EncoreCast"), t!("Stop playing and quit")]
}

/// 依螢幕縮放挑剛好的大小；讓 Windows 自己縮，線條會糊在一起。
fn tray_icon(scale: f64) -> tauri::image::Image<'static> {
    match (16.0 * scale).round() as u32 {
        0..=16 => tauri::include_image!("icons/tray-16.png"),
        17..=20 => tauri::include_image!("icons/tray-20.png"),
        21..=24 => tauri::include_image!("icons/tray-24.png"),
        _ => tauri::include_image!("icons/tray-32.png"),
    }
}

/// 重新決定語言並更新選單，回傳語言有沒有變。
fn relabel(app: &AppHandle) -> bool {
    let before = i18n::now().code;
    i18n::refresh();
    let [open, quit] = labels();
    let l = app.state::<Labels>();
    let _ = l.open.set_text(open);
    let _ = l.quit.set_text(quit);
    i18n::now().code != before
}

/// 面板載入時取得目前語言的文字。
#[tauri::command]
fn texts(app: AppHandle) -> Value {
    relabel(&app);
    let texts: Value = serde_json::from_str(i18n::table_json()).unwrap_or_default();
    json!({"language": i18n::now().code, "texts": texts})
}

fn tooltip(v: &Value) -> String {
    let d = &v["data"];
    let name = d["device"].as_str().unwrap_or("–");
    let state = match (d["phase"].as_str(), d["network"].as_str()) {
        (Some("playing"), Some("speaker")) => {
            t!(
                "playing on {name}, but the speaker's Wi-Fi is unstable",
                name = name
            )
        }
        (Some("playing"), Some("computer")) => {
            t!(
                "playing on {name}, but the computer's network is unstable",
                name = name
            )
        }
        (Some("playing"), _) => t!("playing on {name}", name = name),
        (Some("starting"), _) => t!("connecting"),
        (Some("reconnecting"), _) => t!("reconnecting"),
        (Some("failed"), _) => match d["error"]["message"].as_str() {
            Some(why) => t!("interrupted. {why}", why = why),
            None => t!("interrupted. Open to see why"),
        },
        _ => t!("not playing"),
    };
    t!("EncoreCast: {state}", state = state)
}

fn main() {
    i18n::refresh();
    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, _, _| {
            open(app, None)
        }))
        .plugin({
            let (send, keys) = mpsc::channel();
            thread::spawn(move || press(keys));
            tauri_plugin_global_shortcut::Builder::new()
                .with_handler(move |app, key, e| {
                    if e.state() == ShortcutState::Pressed
                        && let Some(k) = KEYS.iter().find(|k| {
                            k.0.parse()
                                .is_ok_and(|s: tauri_plugin_global_shortcut::Shortcut| s == *key)
                        })
                    {
                        let _ = send.send((app.clone(), k.2));
                    }
                })
                .build()
        })
        .manage(Hidden::default())
        .manage(Failed::default())
        .invoke_handler(tauri::generate_handler![cli, texts, dismiss, hotkeys])
        .on_window_event(|w, e| match e {
            // 開發時用 ENCORECAST_PIN 固定面板，方便截圖。
            WindowEvent::Focused(false) if std::env::var_os("ENCORECAST_PIN").is_none() => {
                if let Some(w) = w.app_handle().get_webview_window("main") {
                    hide(&w);
                }
            }
            WindowEvent::CloseRequested { api, .. } => {
                api.prevent_close();
                if let Some(w) = w.app_handle().get_webview_window("main") {
                    hide(&w);
                }
            }
            _ => {}
        })
        .setup(|app| {
            let [open_text, quit_text] = labels();
            let show = MenuItem::with_id(app, "open", open_text, true, None::<&str>)?;
            let quit = MenuItem::with_id(app, "quit", quit_text, true, None::<&str>)?;
            app.manage(Labels {
                open: show.clone(),
                quit: quit.clone(),
            });
            let tray = TrayIconBuilder::with_id("tray")
                .tooltip("EncoreCast")
                .icon(tray_icon(
                    app.primary_monitor()?.map_or(1.0, |m| m.scale_factor()),
                ))
                .menu(&Menu::with_items(app, &[&show, &quit])?)
                .show_menu_on_left_click(false)
                .on_menu_event(|app, e| match e.id().as_ref() {
                    "open" => open(app, None),
                    "quit" => {
                        let app = app.clone();
                        thread::spawn(move || {
                            call(&["stop".into()]);
                            app.exit(0);
                        });
                    }
                    _ => {}
                })
                .on_tray_icon_event(|tray, e| {
                    if let TrayIconEvent::Click {
                        button: MouseButton::Left,
                        button_state: MouseButtonState::Up,
                        position,
                        ..
                    } = e
                    {
                        let app = tray.app_handle();
                        // 點圖示時面板會先因失去焦點而關閉，這時不要馬上又打開。
                        let just = app
                            .state::<Hidden>()
                            .0
                            .lock()
                            .unwrap()
                            .is_some_and(|t| t.elapsed() < Duration::from_millis(400));
                        if !just {
                            open(app, Some((position.x, position.y)));
                        }
                    }
                });
            tray.build(app)?;
            // 改名後第一次執行時，這個指令會把舊設定帶過來，要在讀設定之前。
            call(&["status".into()]);
            register(app.handle(), !keys_off().exists());
            let h = app.handle().clone();
            thread::spawn(move || {
                // 上次開著手機控制的話，重開機後接著開。剛開機時網路可能還沒好，試五分鐘。
                thread::spawn(|| {
                    for _ in 0..30 {
                        let r = &call(&["remote".into(), "status".into()])["data"];
                        if r["enabled"] == false || r["on"] == true {
                            break;
                        }
                        if r["enabled"] == true {
                            call(&["remote".into(), "on".into()]);
                        }
                        thread::sleep(Duration::from_secs(10));
                    }
                });
                // 自動連接：每次聽一小段時間，沒開或正在播就等一下再看。
                thread::spawn(|| {
                    loop {
                        if call(&["auto".into(), "--tick".into()])["data"]["active"] != true {
                            thread::sleep(Duration::from_secs(5));
                        }
                    }
                });
                // 定時場景另開一條，執行時不卡住狀態更新。
                thread::spawn(|| {
                    loop {
                        call(&["scene".into(), "tick".into()]);
                        thread::sleep(Duration::from_secs(20));
                    }
                });
                loop {
                    // 可能是用指令換了語言。
                    if relabel(&h) {
                        let _ = h.emit("language", ());
                    }
                    let t = tooltip(&call(&["status".into()]));
                    if let Some(tray) = h.tray_by_id("tray") {
                        let _ = tray.set_tooltip(Some(t));
                    }
                    thread::sleep(Duration::from_secs(5));
                }
            });
            // 登入時自動啟動只待在工作列，不跳出面板。
            if !std::env::args().any(|a| a == "--background") {
                open(app.handle(), None);
            }
            Ok(())
        })
        .run(tauri::generate_context!())
        .expect("could not start");
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn only_known_commands_run() {
        assert_eq!(
            call(&["__worker".into()])["error"]["message"],
            "This command is not allowed"
        );
        assert_eq!(call(&[])["ok"], false);
    }
    #[test]
    fn hotkeys_are_valid() {
        for k in KEYS {
            assert!(
                k.0.parse::<tauri_plugin_global_shortcut::Shortcut>()
                    .is_ok(),
                "{}",
                k.0
            );
        }
    }
    #[test]
    fn tooltip_explains_state() {
        assert_eq!(
            tooltip(&json!({"data": {"phase": "playing", "device": "Den"}})),
            "EncoreCast: playing on Den"
        );
        assert_eq!(tooltip(&json!({"ok": false})), "EncoreCast: not playing");
    }
}
