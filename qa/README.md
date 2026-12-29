# 實機驗收

會中斷音響目前的播放，先取得使用者同意。證據放 `Staging/<工單-版本>/`。

| # | 步驟 | 通過條件 |
|---|---|---|
| 1 | `encorecast add <IP>`、`encorecast doctor` | 找得到音響，沒有 `fail` |
| 2 | `encorecast start --source <輸出> --volume 15` | `playing` 且 `verified: true` |
| 3 | 播放音樂 | **人確認有聽到**，大小聲正常 |
| 4 | 再執行一次 `start` | `already_running: true`，聲音不中斷 |
| 5 | 音響斷電再開 | 自動恢復，或回報清楚的錯誤 |
| 6 | 連續播放 60 分鐘（2026-12-27 通過：每 30 秒讀一次，120 筆都在播放、有聲音） | 沒有中斷，`reconnects` 為 0 |
| 7 | `encorecast stop` | 音響停止、連接埠釋放、Windows 音量還原 |

## 紀錄

### 0.1.0，2026-12-27，Harman Kardon Onyx（2013）

- 步驟 1–4 通過；人確認有聽到，聲音正常。
- `lpcm` 第一次嘗試時播放時間沒有前進，約 12 秒後自動改用 `lpcm-sized` 成功。原因未確認。
- 步驟 5–7 尚未驗收。
