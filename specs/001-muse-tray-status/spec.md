# Feature Specification: muse-status（Windows 常駐列 Muse 用量小程式）

**Feature Branch**: `001-muse-tray-status`

**Created**: 2026-12-09

**Status**: Draft

**Input**: User description: "我要一個 rust 寫的 windows 的小程式，是 muse login 看 muse 的最新的 usage 的東西，可以做到佇列，就是右下角的 muse status 的 icon 出來，點擊它會跑出來它的 usage 的 status 的，預設是放在左下角的地方呈現。給我 muse login 再來用的是 usage 的方式，給我 setup 的方式進行，要有 git 名稱叫做 muse-status"

## User Scenarios & Testing *(mandatory)*

### User Story 1 - 常駐圖示與用量快顯視窗 (Priority: P1)

使用者開機後在 Windows 右下角系統匣（通知區域）看到 muse-status 圖示，
把滑鼠停在上面可看到最新用量摘要；左鍵點擊圖示會在螢幕左下角（工作列上方）
彈出一個小視窗顯示完整 usage 狀態，再點一次收起。

**Why this priority**: 這是程式的核心價值：不用開終端機就能隨時看到 Muse 用量。

**Independent Test**: 啟動 `muse-status.exe` 後，系統匣出現圖示，
tooltip 顯示用量摘要；點擊圖示，左下角出現用量視窗並可再點擊收起。

**Acceptance Scenarios**:

1. **Given** 已登入 Muse 且程式執行中，**When** 滑鼠停留在匣圖示上，**Then** tooltip 顯示 tier 名稱與 window/weekly 已用百分比。
2. **Given** 程式執行中且快顯視窗隱藏，**When** 左鍵點擊匣圖示，**Then** 左下角（工作列上方）出現用量視窗，內容與 `muse usage --json` 一致。
3. **Given** 快顯視窗顯示中，**When** 再次左鍵點擊匣圖示，**Then** 視窗隱藏。
4. **Given** 快顯視窗顯示中，**When** 使用者拖曳視窗到別處後關閉再重開，**Then** 視窗回到預設左下角位置（拖曳位置不記憶）。

---

### User Story 2 - 未登入時從小程式登入 (Priority: P1)

尚未 `muse login` 的使用者從快顯視窗按「登入」按鈕，
會開啟 `muse login` 的瀏覽器驗證流程；完成登入後按「重新整理」即看到用量。

**Why this priority**: 沒有登入就沒有用量可看；登入是使用 `usage` 的前置條件，
必須在程式內閉環。

**Independent Test**: 在未登入狀態啟動程式，快顯視窗顯示「尚未登入」與「登入」按鈕；
按登入完成瀏覽器驗證後按重新整理，用量正常顯示。

**Acceptance Scenarios**:

1. **Given** 未登入（`muse usage --json` 失敗並提示先 login），**When** 開啟快顯視窗，**Then** 視窗顯示「尚未登入，請先登入」與「登入」按鈕，不顯示舊用量。
2. **Given** 未登入且快顯視窗開啟，**When** 按下「登入」按鈕，**Then** 開啟新的主控台視窗執行 `muse login` 走瀏覽器驗證流程。
3. **Given** 剛完成登入，**When** 按下「重新整理」，**Then** 視窗顯示最新用量（不再是未登入提示）。

---

### User Story 3 - 用量自動與手動重新整理 (Priority: P2)

程式每 5 分鐘自動重新抓取 `muse usage --json`；
快顯視窗上的「重新整理」按鈕可立即手動更新；抓取失敗時顯示上次成功資料的時間戳與錯誤提示。

**Why this priority**: 用量會隨使用而變，自動更新讓 tooltip 與快顯保持最新；
失敗時不洗掉舊資料，使用者仍有參考值。

**Independent Test**: 修改系統時間或等待 5 分鐘後 tooltip 時間戳更新；
中斷網路時顯示舊資料加錯誤提示，不會空白。

**Acceptance Scenarios**:

1. **Given** 程式持續執行，**When** 距上次成功抓取超過 5 分鐘，**Then** 自動重新執行抓取並更新 tooltip 與視窗。
2. **Given** 快顯視窗開啟，**When** 按下「重新整理」，**Then** 立即抓取並更新內容（成功或顯示錯誤）。
3. **Given** 抓取失敗（非未登入，如網路問題），**When** 更新完成，**Then** 保留上次成功資料並標示「更新失敗」與失敗時間。

---

### Edge Cases

- `muse` 不在 PATH 上：快顯視窗與 tooltip 明確顯示「找不到 muse 指令」，並提示預設安裝路徑 `%LOCALAPPDATA%\Programs\muse`。
- `META_API_KEY` 環境變數存在時優先於帳號登入（行為繼承自 muse CLI 本身）；程式不另行處理，只顯示抓到的用量。
- 系統匣圖示顏色反映 window 用量：<50% 綠、50–79% 黃、≥80% 紅；抓取失敗或未登入時顯示灰色。
- 快顯視窗永遠顯示在最上層（topmost）但不搶焦點，避免干擾全螢幕工作。
- 多螢幕環境：預設位置以主螢幕左下角工作列上方為準。
- 程式結束（右鍵選單「結束」）時移除匣圖示，不殘留。

## Requirements *(mandatory)*

### Functional Requirements

- **FR-001**: 程式必須以 Rust 撰寫，只支援 Windows 10/11 64 位元。
- **FR-002**: 程式必須常駐 Windows 系統匣，圖示 tooltip 顯示最新用量摘要（tier、window%、weekly%）。
- **FR-003**: 左鍵點擊匣圖示必須切換快顯視窗的顯示/隱藏；快顯預設位置為主螢幕左下角工作列上方。
- **FR-004**: 快顯視窗必須顯示 tier 名稱、window 已用百分比與重置時間、weekly 已用百分比與重置時間、資料時間戳。
- **FR-005**: 用量資料必須來自執行 `muse usage --json` 並解析其 JSON（經 `cmd.exe /C` 呼叫，因 muse 為 `.cmd` 包裝）。
- **FR-006**: 未登入時快顯必須顯示登入提示與「登入」按鈕；按鈕開啟新主控台執行 `muse login`。
- **FR-007**: 快顯必須有「重新整理」按鈕；程式每 5 分鐘自動重新抓取。
- **FR-008**: 右鍵點擊匣圖示必須顯示選單：重新整理、開機啟動（勾選）、結束。
- **FR-009**: `muse-status.exe --once` 必須在主控台印出用量摘要後結束（供指令碼與無視窗驗證用）。
- **FR-010**: 專案必須是名為 `muse-status` 的 git 倉庫，根目錄提供建置與 setup 說明。

### Key Entities

- **UsageSnapshot**: 從 `muse usage --json` 解析而來：tier、window.usedPercent、window.resetsAtMs、weekly.usedPercent、weekly.resetsAtMs、asOfMs、source；另含抓取狀態（ok / not-logged-in / error + 訊息）。
- **TrayState**: 匣圖示目前顏色、tooltip 文字、快顯視窗顯示/隱藏。

## Success Criteria *(mandatory)*

- **SC-001**: 已登入機器上啟動 exe，10 秒內匣圖示 tooltip 顯示與 `muse usage` 一致的百分比。
- **SC-002**: 點擊圖示 1 秒內左下角出現快顯視窗，數字與 `muse usage --json` 一致。
- **SC-003**: 未登入機器上快顯顯示登入提示；按登入可走完瀏覽器流程，重新整理後顯示用量。
- **SC-004**: `cargo build --release` 在 Windows 上零警告通過；`cargo test` 全部通過。
- **SC-005**: 照著 README/SETUP 從零到可用（含開機啟動）不超過 10 分鐘。
