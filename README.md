# muse-status

Windows 系統匣小程式：不用開終端機，隨時看 Muse（`muse` CLI）的訂閱用量。
Rust + Win32 API，單一 exe，無其他 dll。

## 長什麼樣子

- 右下角系統匣多一個 **muse-status** 圖示，顏色代表本週期用量：綠（<50%）/ 黃（50–79%）/ 紅（≥80%）/ 灰（無資料）。
- 滑鼠停在圖示上：顯示方案名、window/weekly 已用百分比與剩餘時間。
- **左鍵點擊**：螢幕**左下角**彈出用量視窗（再點一次收起）。
- **右鍵點擊**：重新整理 / 開機啟動（勾選） / 主題風格（系統跟隨 Windows 淺/深色、淺色、深色，選擇會記住） / 結束。
- 視窗內有「重新整理」按鈕；尚未登入時顯示「登入」按鈕（開新視窗跑 `muse login`）。

## Setup（從零到可用，約 10 分鐘）

### 一鍵安裝（推薦）

```powershell
powershell -ExecutionPolicy Bypass -File .\setup.ps1
# 只看安裝計畫、不真的安裝：加 -DryRun
# 參數：-InstallDir <路徑>、-NoLaunch、-NoAutostart
```

`setup.ps1` 會檢查 Rust 與 Muse 前置、建置 release，然後由程式本身的 `--setup` 完成安裝：
複製到 `%LOCALAPPDATA%\Programs\muse-status`、寫入開機啟動（HKCU Run）、啟動常駐程式。
第一次仍需先完成登入（見下方步驟 3）。手動方式如下：

打包給沒有 Rust 的機器：執行 `.\package.ps1 -OutDir .\dist` 把主程式放到根目錄下的 `dist\`（不建子目錄），
再用 Inno Setup 編譯 `muse-status.iss`（`ISCC.exe muse-status.iss`）產生同版
`muse-status-setup-v<版號>.exe` 安裝程式（版號取自 Cargo.toml，0.1 起算）放在一起，
雙擊走安裝精靈即可（可勾選開機啟動、安裝後啟動；靜默安裝加 `/VERYSILENT`）。

### 1. 前置需求

- Windows 10/11 64 位元，Rust 1.85+（`rustc --version`；沒有請先裝 https://rustup.rs）
- 已安裝 Muse（`muse --version` 有反應；預設在 `%LOCALAPPDATA%\Programs\muse`）

### 2. 建置

```powershell
cd D:\rust-projects\muse-status
cargo build --release
# 產物：target\release\muse-status.exe（單一檔案）
```

### 3. 登入（第一次）

```powershell
muse login
```

瀏覽器會開啟驗證碼頁面，照指示批准即完成登入。
（已有登入可跳過；`META_API_KEY` 環境變數存在時會優先於帳號登入，此為 muse 本身行為。）

### 4. 確認用量抓得到

```powershell
muse usage
# 或 JSON 版：muse usage --json
```

### 5. 啟動小程式

```powershell
# 先 headless 驗證（印出摘要即結束；exit 0 正常 / 2 未登入 / 1 其他錯誤）：
.\target\release\muse-status.exe --once

# 常駐執行（雙擊 exe 也可）：
Start-Process .\target\release\muse-status.exe
```

### 6. 開機自動啟動（二選一）

- **A.** 匣圖示按右鍵 → 勾選「開機啟動」。
- **B.** 按 `Win+R` 輸入 `shell:startup`，把 `muse-status.exe` 的捷徑放進去。

## 常見問題

| 症狀 | 處理 |
|---|---|
| 快顯顯示「找不到 muse 指令」 | 確認 `%LOCALAPPDATA%\Programs\muse` 在 PATH，或重裝 Muse |
| 快顯顯示「尚未登入」 | 按「登入」走完瀏覽器流程，再按「重新整理」 |
| tooltip 顯示「更新失敗」+ 舊數字 | 通常是網路問題；保留上次成功資料，5 分鐘後自動重試 |

## 開發

```powershell
cargo test          # 單元測試（用量 JSON 解析/格式化）
cargo build         # debug 版
```

規格與計畫在 [`specs/001-muse-tray-status/`](specs/001-muse-tray-status/)（spec-kit 流程：spec → plan → tasks → 實作）。
