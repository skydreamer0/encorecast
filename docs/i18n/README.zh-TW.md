# EncoreCast

[English](../../README.md) · **繁體中文** · [简体中文](README.zh-CN.md) · [日本語](README.ja.md) · [한국어](README.ko.md) · [Deutsch](README.de.md) · [Français](README.fr.md) · [Español](README.es.md) · [Português (Brasil)](README.pt-BR.md) · [Italiano](README.it.md)

**讓舊音響再來一次。** EncoreCast 透過 Wi‑Fi，把 Windows 電腦正在播的聲音送到 DLNA 音響。

> 開發中（0.3.0），目前只在一款音響上實測過。面板和指令訊息有英文和繁體中文，連結的說明文件目前只有繁體中文。

## 為什麼用它

- **找不到音響？** 直接輸入 IP 加入。
- **連上了卻沒聲音？** 自動逐一嘗試不同格式，確認音響的播放時間真的在前進，才算成功。
- **不知道哪裡有問題？** `encorecast doctor` 會逐項檢查並建議做法，不會更改你的設定。
- **斷線了？** 會自動重連；你在音響上改播別的來源時，它會讓開。

## 需要準備

- Windows 10 或 11，和音響在同一個網路
- 支援 DLNA（UPnP MediaRenderer）的音響
- [swyh-rs](https://github.com/dheijl/swyh-rs)，負責擷取和串流聲音
- 設為 44.1 kHz 的 Windows 音訊輸出；目前不支援其他取樣率

## 安裝

目前還沒有安裝檔。從原始碼建置需要 Git、[Rust](https://rustup.rs) 1.90 以上，以及 Microsoft C++ Build Tools。

```powershell
winget install dheijl.swyh-rs
git clone https://github.com/skydreamer0/encorecast.git
cd encorecast
cargo build --release
cargo build --release --manifest-path app/src-tauri/Cargo.toml
Copy-Item app\src-tauri\target\release\EncoreCast-Tray.exe target\release\
```

`EncoreCast-Tray.exe` 和 `encorecast.exe` 要放在同一個資料夾。開啟 `EncoreCast-Tray.exe` 使用工作列面板，或使用下面的指令。

## 使用

把範例中的位址和輸出名稱換成你自己的：

```powershell
cd target\release
.\encorecast devices
.\encorecast add 192.0.2.10
.\encorecast sources
.\encorecast start --source "Realtek Digital Output" --volume 15
.\encorecast doctor
.\encorecast stop
```

- `devices` 已經找到音響的話，可以略過 `add`。
- `sources` 會列出可以擷取的 Windows 輸出。選一個沒有接喇叭的，再把播放程式的輸出設成它，聲音就只會從音響出來。
- 聲音會晚幾秒，適合聽音樂，不適合看影片或玩遊戲。

## 更多功能

- **工作列面板：** 封面、Spotify 播放控制、音量、睡眠定時和快捷鍵。[面板說明](../../docs/panel.md)
- **iPhone 與 Siri：** 用網頁或捷徑控制，預設關閉。[Siri 說明](../../docs/siri.md)現成的 Siri 捷徑目前只有繁體中文版。手機頁最近剛改版，還沒有在真實 iPhone 上檢查過。
- **場景：** 回家、早晨、睡前、出門。可依星期幾定時執行，也可以讓音量慢慢變大，叫你起床。[場景說明](../../docs/scenes.md)
- **自動連接：** Spotify 開始播放就接上音響，安靜 10 分鐘後斷開。預設關閉。這是新功能，自動斷開還沒有在真實音響上確認過。
- **兩個輸出一起播：** 螢幕或耳機可以和音響同時出聲。自動對齊仍在實驗階段。

## 給 AI 代理

任何指令加上 `--json`，就只輸出一個 JSON 物件；執行 `encorecast schema` 可取得全部指令和錯誤代碼。EncoreCast 也是 stdio 的 MCP 伺服器：

```json
{
  "mcpServers": {
    "encorecast": {
      "command": "C:\\path\\to\\encorecast.exe",
      "args": ["mcp"]
    }
  }
}
```

完整約定請看 [AGENTS.md](../../AGENTS.md)。

## 相容性

| 音響 | 狀態 |
|---|---|
| Harman Kardon Onyx (2013) | 可以播放（16-bit／44.1 kHz LPCM）。有一次連播 60 分鐘沒有中斷；另一天 Wi‑Fi 不佳時多次斷音。斷電後能否恢復尚未測試。 |
| 其他 | 未測試 |

有其他音響嗎？歡迎開 issue 告訴我們型號和結果。請先移除 IP 位址和序號。

## 使用前要知道

- 電腦必須開著，而且不能睡眠。音響正在出聲時，EncoreCast 會阻止電腦因閒置而睡眠；用 `encorecast awake off` 可以關閉。
- 加大緩衝通常可以減少斷音：`encorecast buffer 5`。開始和暫停會因此變慢。
- 手機控制使用未加密的 HTTP，網址等同密碼。只在你信任的家用網路使用，不要把它的連接埠開放到網際網路。

## 授權

[MIT](../../LICENSE)。另見[第三方軟體聲明](../../THIRD_PARTY_NOTICES.md)。EncoreCast 是獨立專案，與 Harman Kardon、Spotify、Apple、Microsoft 沒有關係。
