# Research: muse-status 關鍵技術決策

**Feature**: 001-muse-tray-status | **Date**: 2026-12-09

## R1. GUI 框架選擇：純 `windows` crate，不用 tao/tray-icon/winit

- **Decision**: 只用 `windows` crate 直接呼叫 Win32 API（視窗類別、`Shell_NotifyIconW`、
  GDI 繪圖、右鍵選單），不引入跨平台 GUI 框架。
- **Rationale**: 需求是單一 Windows 小程式；框架會帶入版本漂移與額外轉譯層，
  而匣圖示點擊、視窗精確定位（左下角工作列上方）、topmost 不搶焦點等行為用原生 API
  最直接可控；產物為單一 exe 無 dll。
- **Alternatives considered**:
  - `tray-icon` + `winit`：生態成熟但為跨平台抽象，快顯仍需自繪或 webview，重量過重。
  - Tauri/Electron：安裝包巨大，違背「小程式」。
  - C# WinForms：使用者明確要求 Rust。

## R2. `muse` 呼叫必須經 `cmd.exe /C`

- **Decision**: 所有對 muse 的呼叫皆為 `cmd.exe /C muse <args>`。
- **Rationale**: `muse` 落在 `%LOCALAPPDATA%\Programs\muse\muse.cmd`，是批次包裝；
  Windows `CreateProcess` 不能直接執行 `.cmd`（Rust `Command::new("muse")` 會失敗）。
  已在本機驗證 `muse usage --json` 可用，輸出 shape 見 data-model。
- **Alternatives considered**: 讀取 `%PATH%` 自行找 `muse.cmd` 再 spawn `cmd`——等價，
  故統一走 `cmd /C` 讓系統解析即可；找不到時向使用者明示預設路徑。

## R3. 未登入偵測

- **Decision**: 以「exit code != 0 且 stderr 含 `not logged in`」判定未登入。
- **Rationale**: 已用隔離 HOME 實測：`muse usage --json` 未登入時 exit 1，
  訊息 `muse usage: not logged in: run 'muse login' first`（不影響真實登入狀態）。
- **Alternatives considered**: 解析 stdout JSON 失敗即視為錯誤——仍保留為通用 error 分支，
  但未登入要有專屬 UI（登入按鈕），故需獨立判定。

## R4. 匣圖示免資源檔：執行期 GDI 繪製

- **Decision**: 不內嵌 `.ico`；啟動與每次用量更新時以 GDI 畫 16x16 圖示
  （用量色圓點 + 白色 "M"），`CreateIconIndirect` 產生 HICON。
- **Rationale**: 免去二進位資源檔進版控；顏色可直接反映用量區間（綠<50 / 黃50–79 / 紅≥80 / 灰異常）。
- **Alternatives considered**: 內嵌靜態 ico（需 `windres`/資源檔，多一個建置步驟）——延後，
  若之後要品牌圖再加。

## R5. 重置時間顯示

- **Decision**: `resetsAtMs`（epoch ms）轉為本地時間「M/d H:mm」+ 剩餘「Xh Ym」，
  以 `GetLocalTime`/`FileTime` 換算（不用 chrono，省一個相依）。
- **Rationale**: 視窗空間小，「剩 1h 4m」比絕對時間更易讀；沿用 `muse usage` 文字版語彙。
