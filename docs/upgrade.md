# 從 Tingbo（聽播）換成 EncoreCast

第一次執行 EncoreCast 時，會把 `%USERPROFILE%\.tingbo` 的設定**複製**到 `%USERPROFILE%\.encorecast`：音響、場景、同時播放、自動連接、麥克風、快捷鍵開關，以及手機控制的密鑰。舊資料夾不會更動，之後兩邊各改各的。

舊版還在播放或開著手機控制時，EncoreCast 不會動作，會請你先結束舊版。兩個版本不要同時執行。

## 步驟

1. 在工作列的 Tingbo 圖示按右鍵，選「停止播放並結束」。開著手機控制時，`tingbo.exe` 還會留在背景，要到工作管理員結束它。使用 MCP 的 AI 工具也要關掉，它們會讓舊的 `tingbo.exe` 一直開著。
2. 把 `encorecast.exe` 與 `EncoreCast-Tray.exe` 放在同一個資料夾。
3. 開手機控制的人，用系統管理員開 PowerShell，讓新程式能連入（路徑換成你的）：

   ```powershell
   New-NetFirewallRule -DisplayName "EncoreCast phone control" -Direction Inbound -Action Allow -Profile Private -Protocol TCP -LocalPort 5902 -RemoteAddress LocalSubnet -Program "C:\路徑\encorecast.exe"
   ```

   `swyh-rs-cli.exe` 的規則不用改。
4. 開啟 `EncoreCast-Tray.exe`，確認音響與場景都在，播放一次，再用手機開原本的網址。
5. 登入時自動啟動：照[場景說明](scenes.md)加入 `EncoreCast`，再移除舊的：

   ```powershell
   Remove-ItemProperty -Path 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Run' -Name 'Tingbo'
   ```

6. MCP 設定改指向 `encorecast.exe`，參數一樣是 `mcp`。工具名稱不變。

電腦的 IP 沒變時，手機網址、iPhone 自動化與「控制音響」捷徑都照舊，不用重新加入。

## 退回舊版

結束 EncoreCast，刪掉自動啟動的 `EncoreCast` 項目並加回 `Tingbo`，MCP 指回 `tingbo.exe`，再開舊程式。`.tingbo` 裡是切換前的設定。

想重新帶一次舊設定：結束 EncoreCast，把 `.encorecast` 改名，再開一次。
