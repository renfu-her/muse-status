---

description: "Task list for muse-status tray app implementation"

---

# Tasks: muse-status

**Input**: Design documents from `specs/001-muse-tray-status/`（spec.md / plan.md / research.md / data-model.md）

**Prerequisites**: plan.md（已定）、spec.md（US1–US3）、research.md（R1–R5）、data-model.md（UsageSnapshot）

**Tests**: usage 解析/格式化單元測試隨 US1、US3 附帶（spec 明確要求 `cargo test` 全過）。

**Organization**: 依 user story 分組；每個 story 可獨立交付測試。

## Format: `[ID] [P?] [Story] Description`

- **[P]**: 可平行（不同檔案、無相依）
- **[Story]**: 所屬 user story（US1/US2/US3）；Setup 無 story，屬共享基礎設施

## Phase 1: Setup（共享基礎設施）

- [ ] T001 建立 Rust 專案骨架：`Cargo.toml`（windows + serde/serde_json 相依）、`src/main.rs`、`src/usage.rs` 入口
- [ ] T002 [P] `.gitignore` 追加 `/target`；確認 `cargo build` 骨架可編譯

## Phase 2: Foundational（阻擋性前置）

- [ ] T003 [US1] `usage.rs`：`fetch()` 經 `cmd /C muse usage --json` 抓取（15s 超時）+ `UsageSnapshot` 解析（含 NotLoggedIn 判定）+ 單元測試（正常樣本/未登入樣本/缺欄樣本）
- [ ] T004 [US1] `usage.rs`：`format_summary()`（tooltip/--once 共用）與 `format_remaining()`（剩餘 Xh Ym + 本地時間）+ 單元測試

## Phase 3: US1 常駐圖示與快顯視窗

- [ ] T005 [US1] `main.rs`：Win32 訊息迴圈 + `Shell_NotifyIconW` 匣圖示 + GDI 執行期繪製用量色圖示 + tooltip 更新
- [ ] T006 [US1] `main.rs`：左鍵 toggle 快顯視窗（WS_POPUP/topmost/主螢幕左下角工作列上方，320x260，用量文字 + 時間戳）
- [ ] T007 [US1] `main.rs`：`--once` headless 模式（印摘要；exit 0/2/1）+ 右鍵選單骨架（重新整理/結束）

## Phase 4: US2 未登入→登入閉環

- [ ] T008 [US2] 快顯未登入態：「尚未登入」+「登入」按鈕（新主控台執行 `muse login`）+ 重新整理後自動轉正常態
- [ ] T009 [US2] 找不到 muse（PATH 無此指令）時的明確錯誤 UI（提示預設安裝路徑）

## Phase 5: US3 自動/手動重新整理

- [ ] T010 [US3] 背景 5 分鐘輪詢 + 快顯「重新整理」按鈕 + 失敗保留舊快照並標失敗時間
- [ ] T011 [US3] 右鍵選單「開機啟動」勾選（HKCU Run 登錄值讀寫）

## Phase 6: 收斂（Polish）

- [ ] T012 [P] README.md + SETUP 說明（建置/登入/usage/開機啟動/常見問題）
- [ ] T013 `cargo build --release` 零警告 + `cargo test` 全過 + `--once` 實機驗證（數字與 `muse usage --json` 一致）
