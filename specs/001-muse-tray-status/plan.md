# Implementation Plan: muse-status

**Branch**: `001-muse-tray-status` | **Date**: 2026-12-09 | **Spec**: [spec.md](./spec.md)

**Input**: Feature specification from `specs/001-muse-tray-status/spec.md`

## Summary

用 Rust + Win32 API（`windows` crate）打造無 GUI 框架依賴的系統匣小程式：
背景執行緒經 `cmd /C muse usage --json` 抓取用量並解析為 `UsageSnapshot`；
主執行緒跑 Win32 訊息迴圈，擁有匣圖示（`Shell_NotifyIconW`）與左下角快顯視窗；
登入經新主控台執行 `muse login`；另提供 `--once` 供 headless 驗證。

## Technical Context

**Language/Version**: Rust 1.85+（本機 1.99.1），edition 2021

**Primary Dependencies**: `windows`（Win32 GUI/shell，features: Win32_Foundation、Win32_UI_WindowsAndMessaging、Win32_UI_Shell、Win32_Graphics_Gdi、Win32_System_LibraryLoader 等）、`serde` + `serde_json`（解析 usage JSON）；零 GUI 框架

**Storage**: N/A（用量不落地；開機啟動用 HKCU Run 登錄值，屬系統設定非本程式資料）

**Testing**: `cargo test`（usage.rs 解析/格式化單元測試；以真實 `muse usage --json` 樣本與未登入樣本為 fixture）

**Target Platform**: Windows 10/11 x64（GUI 子系統，無主控台）

**Project Type**: desktop-app（tray）

**Performance Goals**: 記憶體 <30MB；點擊到快顯 <1s；抓取超時 15s 熔斷不卡 UI

**Constraints**: 不捆綁 icon 檔（HICON 執行期 GDI 繪製，顏色反映用量）；呼叫 `muse` 一律經 `cmd.exe /C`（因 muse 為 `.cmd` 包裝，CreateProcess 不能直接執行）

**Scale/Scope**: 單一 exe、本機單使用者、每 5 分鐘一次外部行程呼叫

## Constitution Check

*GATE: Must pass before Phase 0 research. Re-check after Phase 1 design.*

本專案尚無 constitution（spec-kit 預設範本未定義專案憲章），以下為本功能自設門檻：

- [x] 不更動使用者 Muse 登入狀態（只讀取 usage；登入僅由使用者按鈕觸發新視窗執行）
- [x] 所有外部命令呼叫皆具超時，不阻塞訊息迴圈（背景執行緒執行）
- [x] 未登入/失敗狀態永遠有明確 UI，不顯示空白或假資料
- [x] Phase 1 後重檢：設計維持「背景執行緒 + Win32 訊息迴圈」，無新增相依，通過

## Project Structure

### Documentation (this feature)

```text
specs/001-muse-tray-status/
├── spec.md               # 功能規格
├── plan.md               # 本檔案
├── research.md           # Phase 0：Win32 匣圖示/快顯關鍵 API 決策紀錄
├── data-model.md         # Phase 1：UsageSnapshot/TrayState 定義
├── quickstart.md         # Phase 1：從零建置到執行（含開機啟動）
└── tasks.md              # Phase 2：實作任務拆解
```

### Source Code (repository root)

```text
muse-status/
├── Cargo.toml            # windows + serde/serde_json 相依
├── build.rs              # 設定 subsystem(windows)？註：改用 #![windows_subsystem]，build.rs 僅保留版本資訊（可省略）
├── src/
│   ├── main.rs           # Win32 訊息迴圈、匣圖示、快顯視窗、右鍵選單、背景輪詢
│   └── usage.rs          # 取用量：spawn cmd、解析 JSON、格式化文字、單元測試
├── README.md             # 專案說明 + setup 方式
└── .gitignore            # + /target
```

## Phase 0: Research

見 [research.md](./research.md)：關鍵決策為純 `windows` crate（不引入 tao/tray-icon/winit），
理由：單一 exe、零框架版本漂移、圖示/視窗位置可完全自控；
`muse` 呼叫一律經 `cmd.exe /C`（已驗證：直接 spawn `muse` 會因 `.cmd` 包裝失敗）。

## Phase 1: Design

- 資料模型見 [data-model.md](./data-model.md)：`UsageSnapshot` 對應 `muse usage --json` 實測 shape
  （`allowance.tier/window/weekly/asOfMs/source`；未登入時 stderr `not logged in` + exit 1，已實測）。
- 快顯視窗：`WS_POPUP | WS_CAPTION | WS_SYSMENU` 工具視窗，`HWND_TOPMOST`，
  位置 = 主螢幕工作區左下角（`SystemParametersInfo(SPI_GETWORKAREA)`），大小約 320x260。
- 匣圖示：16x16 執行期 GDI 繪製圓點（綠/黃/紅/灰）+ 中央 "M" 字；tooltip 128 字內摘要。
- 右鍵選單：重新整理 / 開機啟動（HKCU `...\Run\muse-status` 勾選）/ 結束。
- `--once`：印出純文字摘要（供排程/驗證），exit code 0=ok、2=未登入、1=其他錯誤。

## Phase 2: Tasks

見 [tasks.md](./tasks.md)，依 US1 → US2 → US3 順序，每個 story 可獨立交付測試。
