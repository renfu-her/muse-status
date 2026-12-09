# 快速開始：muse-status 從零到可用

**Feature**: 001-muse-tray-status | **Date**: 2026-12-09

## 前置需求

- Windows 10/11 64 位元
- Rust 1.85+（`rustc --version` 確認；安裝見 https://rustup.rs）
- 已安裝 Muse（`muse --version` 有反應；預設路徑 `%LOCALAPPDATA%\Programs\muse`）

## 建置（5 分鐘）

```powershell
cd D:\rust-projects\muse-status
cargo build --release
# 產物：target\release\muse-status.exe（單一檔案，無 dll）
```

## 首次使用：登入 → 看用量

```powershell
# 1. 先確認登入狀態（ headless 驗證也可用 exe  lui）：
muse login
#   → 瀏覽器開啟驗證碼頁面，按指示批准即完成登入

# 2. 確認用量抓得到：
muse usage
#   或 JSON 版：muse usage --json

# 3. 啟動小程式（headless 先驗證）：
.\target\release\muse-status.exe --once
#   → 印出用量摘要後結束（exit 0 正常 / 2 未登入 / 1 其他錯誤）

# 4. 常駐執行（雙擊 exe 或設開機啟動）：
Start-Process .\target\release\muse-status.exe
#   → 右下角系統匣出現圖示；左鍵點擊 → 左下角彈出用量視窗
```

## 開機自動啟動（2 分鐘，二選一）

- **A. 右鍵選單**：匣圖示按右鍵 → 勾選「開機啟動」（寫入 HKCU `...\Run\muse-status`）。
- **B. 手動**：按 `Win+R` 輸入 `shell:startup`，把 `muse-status.exe` 的捷徑放進去。

## 常見問題

| 症狀 | 處理 |
|---|---|
| 快顯顯示「找不到 muse 指令」 | 確認 `%LOCALAPPDATA%\Programs\muse` 在 PATH，或重裝 Muse |
| 快顯顯示「尚未登入」 | 按「登入」走完瀏覽器流程，再按「重新整理」 |
| tooltip 顯示「更新失敗」+ 舊數字 | 通常是網路問題；保留上次成功資料，稍後自動重試 |
