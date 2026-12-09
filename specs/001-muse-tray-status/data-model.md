# Data Model: muse-status

**Feature**: 001-muse-tray-status | **Date**: 2026-12-09 | 來源：`muse usage --json` 實測輸出

## UsageSnapshot（`src/usage.rs`）

```text
實測樣本（2026-12-09）：
{"schemaVersion":1,
 "allowance":{"tier":"Muse Code Power Usage",
   "window":{"usedPercent":24,"resetsAtMs":1796811607000},
   "weekly":{"usedPercent":52,"resetsAtMs":1797206400000},
   "asOfMs":1796807743948,"source":"mint"},
 "reason":null,"hint":null}
```

| 欄位 | 型別 | 說明 |
|---|---|---|
| tier | String | 訂閱方案名稱，顯示於視窗標題列與 tooltip 首行 |
| window_used_percent | u8 | 0–100；決定匣圖示顏色（<50 綠 / 50–79 黃 / ≥80 紅） |
| window_resets_at_ms | i64 | epoch ms；顯示「剩餘 Xh Ym ＋ 本地 M/d H:mm」 |
| weekly_used_percent | u8 | 同上（僅顯示，不影響圖示顏色） |
| weekly_resets_at_ms | i64 | 同上 |
| fetched_at_ms | i64 | 本次成功抓取的本地時間；失敗時顯示上次成功時間 |
| status | FetchStatus | ok \| NotLoggedIn \| Error(String) |

- 未登入樣本（exit 1, stderr）：`muse usage: not logged in: run 'muse login' first`
- 解析採寬鬆策略：未知欄位忽略；`usedPercent` 缺失/越界視為 Error，不猜預設值。

## TrayState（`src/main.rs` 記憶體狀態，不落地）

| 欄位 | 說明 |
|---|---|
| snapshot: Option<UsageSnapshot> | 最新（成功或帶錯）快照；None = 尚未抓取過 |
| popup_visible: bool | 快顯視窗顯示中 |
| last_error: Option<String> | 非未登入的失敗訊息（顯示「更新失敗＋時間」） |
| autostart: bool | HKCU Run 是否有本程式（右鍵選單勾選狀態） |

狀態轉換：啟動→背景抓取→ok 更新圖示+tooltip；NotLoggedIn→灰圖示+登入提示視窗；
Error→保留舊快照並標失敗時間；左鍵→toggle popup；右鍵→選單。
