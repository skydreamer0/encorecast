# 用 iPhone 與 Siri 控制

條件：電腦開著，iPhone 和電腦在同一個網路。免費，不需要 HomePod 或 Apple TV。

## 第一次設定

1. 讓 Windows 防火牆允許區網連入 5902。用系統管理員開 PowerShell，把路徑換成你的 `encorecast.exe`：

   ```powershell
   New-NetFirewallRule -DisplayName "EncoreCast phone control" -Direction Inbound -Action Allow -Profile Private -Protocol TCP -LocalPort 5902 -RemoteAddress LocalSubnet -Program "C:\路徑\encorecast.exe"
   ```

2. 在面板按「iPhone 控制」，用 iPhone 相機掃描 QR code。頁面能按「播放」就代表連線正常。

## 加入 Siri

在手機頁打開「用 Siri 控制」：

1. 按「下載捷徑」，點 Safari 網址列旁的下載圖示，打開「控制音響」，按加入。（iPhone 不接受從區網網址直接匯入。）
2. 回到頁面按「連接這台電腦」。第一次會詢問能否連區域網路與存檔，要允許。
3. 說「嘿 Siri，控制音響」，再說「播放」、「停止」、「大聲一點」、「小聲一點」或「音量二十」。

捷徑不要改名，否則「連接這台電腦」會找不到它。換密鑰或電腦 IP 改變後，再按一次「連接這台電腦」。

「播放」只負責把電腦的聲音送到音響；說場景名稱（例如「回家」）才會連 Spotify 一起播。

## 安全

- 網址裡有隨機密鑰，等同密碼。外流時執行 `encorecast remote reset`，再重新掃描 QR code 並按「連接這台電腦」。
- 使用 HTTP，沒有加密，只適合家裡信任的網路。不要在路由器開放這個連接埠到網際網路。
- 不用時按「關閉手機控制」。
- 電腦的 IP 改變後網址也會變。建議在路由器替電腦固定 IP。

## 捷徑檔（開發用）

`assets/siri.shortcut` 是通用檔案，所有人共用，不含網址或密鑰；網址由第 2 步存在使用者的「捷徑」資料夾。

改 `assets/make_shortcut.py` 後要重新產生並簽章。目前的檔案於 2026-12-27 由第三方服務 `sign.shortcuty.app` 簽章（模式 anyone）。上傳前確認檔案不含個人資料。

英文版捷徑還沒簽章。`python assets/make_shortcut.py 輸出檔 en` 會產生未簽章的檔案；簽好後在 `src/remote.rs` 的 `shortcut()` 加一行，英文手機頁就會出現 Siri 那一段。
