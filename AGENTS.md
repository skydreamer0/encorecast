# AGENTS.md

給 AI 代理的說明。規則只寫在這裡。

## 用這個工具

1. `encorecast schema`：取得指令、參數、錯誤代碼。
2. `encorecast devices --json`；找不到就 `encorecast add <IP> --json`。
3. `encorecast start --json`，成功時 `data.phase` 是 `playing`。
4. 失敗時照 `error.fix` 做；原因不明就執行 `encorecast doctor --json`，先處理 `first_problem`。

也可以用 MCP：把 `encorecast mcp` 設為 stdio 伺服器，工具與指令相同。
設定範例見 [README](docs/i18n/README.zh-TW.md#給-ai-代理)。

約定：

- 加上 `--json` 後，stdout 只有一個物件：`{"ok":true,"data":…}` 或 `{"ok":false,"error":{"code","message","fix"}}`。
- 不會要求互動輸入。結束碼與 `error.code` 固定，不要解析 `message`。
- `start`、`stop` 可以重複執行。`start` 會等到確認播放或失敗才結束，最長約 75 秒。
- `verified: true` 代表音響的播放時間有前進，不代表人已經聽到聲音。`source_silent: true` 代表 Windows 那個輸出目前沒聲音。
- `doctor` 只檢查。`remote` 的網址等同密碼，不要寫進日誌、提交或回覆；修改防火牆、關閉別人的程式、大幅調高音量前，先取得使用者同意。

## 架構

| 檔案 | 負責 |
|---|---|
| `src/main.rs` | 指令、輸出格式 |
| `src/worker.rs` | 背景轉送、試格式、重連 |
| `src/engine.rs` | 聲音引擎；目前執行 swyh-rs-cli，要更換只改這裡 |
| `src/renderer.rs` | 搜尋音響、SOAP 控制 |
| `src/auto.rs` | 音樂響起自動連接、安靜後斷開 |
| `src/fade.rs` | 場景漸強；有人調音量就放棄 |
| `src/awake.rs` | 播放時不讓電腦睡眠 |
| `src/net.rs` | 播放時量音響與路由器的網路 |
| `src/audio.rs` | Windows 音訊輸出 |
| `src/doctor.rs` | 診斷 |
| `app/src-tauri/` | 工作列程式（Tauri 2）；只轉呼叫同資料夾的 `encorecast.exe` |
| `app/ui/` | 面板畫面（HTML／CSS／JS，不需建置工具）；`shared.css`、`volume.js`、`i18n.js` 由面板與手機頁共用 |
| `src/mcp.rs` | MCP 伺服器；工具轉成同名指令 |
| `src/remote.rs`、`remote.html` | 手機與 Siri 捷徑的區網控制 |
| `src/store.rs`、`home.rs` | 設定與狀態（`%USERPROFILE%\.encorecast`，可用 `ENCORECAST_HOME` 改）；第一次執行時複製舊名 Tingbo 的設定 |
| `src/i18n.rs`、`locales/` | 介面語言；命令列、工作列程式、面板與手機頁共用 |

介面只呼叫 `encorecast` 指令，不另寫一份邏輯；人和 AI 看到的狀態必須一致。

## 介面語言

- 程式與畫面直接寫英文：Rust 用 `t!("…")`，JS 用 `tr("…")`，`index.html` 與 `remote.html` 直接寫。`locales/<代碼>.json` 是「英文 → 譯文」，沒有翻譯就顯示英文。
- 新增語言：加一個 `locales/<代碼>.json`，在 `src/i18n.rs` 的 `LANGS` 加一行。`cargo test wording` 會列出漏翻、多餘與代入名稱不符的字句。
- 代入用 `{name}`，整句一起翻，不要把幾段文字接起來。
- 語言依序看 `ENCORECAST_LANG`、使用者選的（`encorecast language`）、Windows 顯示語言，都沒有就用英文。
- MCP 工具說明只用英文。語音指令的詞在 `src/remote.rs`，和介面語言無關；Siri 捷徑每種語言要各簽一份。

## 檔案位置

- `tests/`：自動測試與去識別的測資。
- `qa/`：實機驗收步驟。
- `Staging/<工單-版本>/`：日誌、截圖、暫時的執行檔（不進 Git）。
- `Archive/<版本>/`：正式交付、必要證據、雜湊與回退說明（不進 Git）。
- `target/`：可重建的快取。

## 開發

```powershell
cargo fmt --check
cargo clippy --all-targets -- -D warnings
cargo test
```

- 工作列程式在 `app/src-tauri` 執行相同三個指令。改畫面時執行 `python app/qa/serve.py`，用假資料預覽 `http://localhost:5179/?s=playing`（另有 stopped、silent、failed、none；加 `&lang=en` 看英文）。
- 改 `app/ui/volume.js` 時，另外執行 `node --test app/qa/volume.test.js`。
- 測試用模擬音響與假引擎，不會碰真實裝置。實機驗收照 `qa/README.md`，要先問使用者，因為會中斷播放。
- 不要提交真實 IP、序號、UDN、裝置名稱或日誌；測資用 `192.0.2.x`。
- 公開儲存庫、推送、發行都要先取得維護者同意。
