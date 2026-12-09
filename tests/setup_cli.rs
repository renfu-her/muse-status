//! `--setup` 的 CLI 整合測試：只透過公開介面（執行 muse-status.exe）驗證行為，
//! 不碰內部函式。每個測試以環境變數覆寫覆蓋安裝目錄，保持 hermetic。

use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;
use wait_timeout::ChildExt;

static COUNTER: AtomicU64 = AtomicU64::new(0);

fn unique_temp_dir(tag: &str) -> PathBuf {
    let n = COUNTER.fetch_add(1, Ordering::SeqCst);
    std::env::temp_dir().join(format!("muse-status-test-{tag}-{}-{n}", std::process::id()))
}

/// 執行 `muse-status --setup <args>`，逾時 15 秒判定失敗（避免 GUI 常駐卡住測試）。
fn run_setup(args: &[&str], envs: &[(&str, &str)]) -> (i32, String, String) {
    let bin = env!("CARGO_BIN_EXE_muse-status");
    let mut cmd = Command::new(bin);
    cmd.arg("--setup")
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    for (k, v) in envs {
        cmd.env(k, v);
    }
    let mut child = cmd.spawn().expect("應能啟動 muse-status");
    let status = child
        .wait_timeout(Duration::from_secs(15))
        .expect("等待子行程失敗")
        .unwrap_or_else(|| {
            let _ = child.kill();
            panic!("muse-status --setup 逾時未結束（args={args:?}）");
        });
    let mut stdout = String::new();
    let mut stderr = String::new();
    use std::io::Read;
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut stdout);
    }
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut stderr);
    }
    (status.code().unwrap_or(-1), stdout, stderr)
}

/// 使用者跑 `--setup --dry-run` 時，先看到完整的安裝計畫，且不會真的寫入任何檔案。
#[test]
fn setup_dry_run_prints_plan_without_installing() {
    let install_dir = unique_temp_dir("dryrun").join("install");
    let install_arg = install_dir.to_string_lossy().into_owned();

    let (code, stdout, _stderr) = run_setup(
        &["--dry-run", "--install-dir", &install_arg],
        &[],
    );

    assert_eq!(code, 0, "dry-run 應成功結束，stdout=\n{stdout}");
    assert!(
        stdout.contains(&install_arg),
        "計畫應顯示指定的安裝目錄 {install_arg}，實際輸出：\n{stdout}"
    );
    assert!(stdout.contains("muse-status.exe"), "計畫應顯示目標 exe，實際輸出：\n{stdout}");
    assert!(stdout.contains("dry-run"), "計畫應標明 dry-run（不會實際安裝），實際輸出：\n{stdout}");
    assert!(
        !install_dir.join("muse-status.exe").exists(),
        "dry-run 不應複製任何檔案到 {install_arg}"
    );
}

/// 前置檢查：PATH 與預設安裝路徑都找不到 muse 時，dry-run 必須明確回報，
/// 不能假裝裝好（真實安裝的 gate 在 Slice 3）。
#[test]
fn setup_dry_run_reports_missing_muse() {
    let root = unique_temp_dir("nomuse");
    let empty_bin = root.join("bin");
    let fake_local = root.join("localappdata");
    std::fs::create_dir_all(&empty_bin).unwrap();
    std::fs::create_dir_all(&fake_local).unwrap();
    let install_dir = root.join("install");
    let install_arg = install_dir.to_string_lossy().into_owned();

    let (code, stdout, _stderr) = run_setup(
        &["--dry-run", "--install-dir", &install_arg],
        &[
            ("PATH", empty_bin.to_string_lossy().as_ref()),
            ("LOCALAPPDATA", fake_local.to_string_lossy().as_ref()),
        ],
    );

    assert_eq!(code, 0, "dry-run 只回報不失敗，stdout=\n{stdout}");
    assert!(
        stdout.contains("未找到"),
        "找不到 muse 時計畫應回報「未找到」，實際輸出：\n{stdout}"
    );
}

/// 前置檢查（正向）：裝了 muse 的機器上，dry-run 應回報「已找到」。
/// 測試機若未裝 muse 此測試自動略過（不以失敗偽裝環境問題）。
#[test]
fn setup_dry_run_reports_found_muse() {
    let where_ok = Command::new("where")
        .arg("muse")
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false);
    if !where_ok {
        eprintln!("略過：此機器 PATH 無 muse，無法驗證正向分支");
        return;
    }
    let install_dir = unique_temp_dir("foundmuse").join("install");
    let install_arg = install_dir.to_string_lossy().into_owned();

    let (code, stdout, _stderr) =
        run_setup(&["--dry-run", "--install-dir", &install_arg], &[]);

    assert_eq!(code, 0, "dry-run 應成功結束，stdout=\n{stdout}");
    assert!(
        stdout.contains("已找到"),
        "裝了 muse 時計畫應回報「已找到」，實際輸出：\n{stdout}"
    );
}

/// 真實安裝：exe 應被複製到安裝目錄且內容與來源相同。
/// --no-launch/--no-autostart 讓測試不啟動常駐程式、不寫登錄值。
#[test]
fn setup_installs_exe_to_install_dir() {
    let install_dir = unique_temp_dir("install").join("dest");
    let install_arg = install_dir.to_string_lossy().into_owned();
    let target = install_dir.join("muse-status.exe");

    let (code, stdout, stderr) = run_setup(
        &["--install-dir", &install_arg, "--no-launch", "--no-autostart"],
        &[],
    );

    assert_eq!(code, 0, "安裝應成功，stdout=\n{stdout}\nstderr=\n{stderr}");
    assert!(target.exists(), "目標 exe 應存在：{}", target.display());
    let installed = std::fs::read(&target).expect("應能讀取已安裝的 exe");
    let source = std::fs::read(env!("CARGO_BIN_EXE_muse-status")).expect("應能讀取來源 exe");
    assert_eq!(installed, source, "已安裝的 exe 應與來源 exe 內容相同");
    let target_arg = target.to_string_lossy().into_owned();
    assert!(
        stdout.contains(&target_arg),
        "輸出應顯示已安裝的目標路徑，實際輸出：\n{stdout}"
    );
}

/// 真實安裝的前置閘門：找不到 muse 時必須拒絕安裝（exit 非 0），
/// 且不能留下任何已安裝的 exe。
#[test]
fn setup_install_refuses_when_muse_missing() {
    let root = unique_temp_dir("gate");
    let empty_bin = root.join("bin");
    let fake_local = root.join("localappdata");
    std::fs::create_dir_all(&empty_bin).unwrap();
    std::fs::create_dir_all(&fake_local).unwrap();
    let install_dir = root.join("install");
    let install_arg = install_dir.to_string_lossy().into_owned();
    let target = install_dir.join("muse-status.exe");

    let (code, stdout, stderr) = run_setup(
        &["--install-dir", &install_arg, "--no-launch", "--no-autostart"],
        &[
            ("PATH", empty_bin.to_string_lossy().as_ref()),
            ("LOCALAPPDATA", fake_local.to_string_lossy().as_ref()),
        ],
    );

    assert_ne!(code, 0, "找不到 muse 時安裝應失敗，stdout=\n{stdout}\nstderr=\n{stderr}");
    assert!(!target.exists(), "拒絕安裝時不應留下 exe：{}", target.display());
    assert!(
        stdout.contains("未找到") || stderr.contains("未找到") || stderr.contains("找不到") || stdout.contains("找不到"),
        "失敗訊息應說明找不到 muse，stdout=\n{stdout}\nstderr=\n{stderr}"
    );
}

/// 開機啟動：未加 --no-autostart 時，HKCU Run 登錄值應指向剛安裝的 exe。
/// 注意：此測試會短暫寫入再刪除該登錄值（讀回後立刻清除）。
#[test]
fn setup_writes_autostart_pointing_at_installed_exe() {
    let install_dir = unique_temp_dir("autostart").join("dest");
    let install_arg = install_dir.to_string_lossy().into_owned();
    let target = install_dir.join("muse-status.exe");
    let target_arg = target.to_string_lossy().into_owned();

    let (code, stdout, stderr) = run_setup(
        &["--install-dir", &install_arg, "--no-launch"],
        &[],
    );

    let query = Command::new("reg")
        .args(["query", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "muse-status"])
        .output()
        .expect("應能執行 reg query");
    let query_out = String::from_utf8_lossy(&query.stdout).into_owned();
    // 立刻清除，避免測試污染使用者環境（後續正式 setup 會重新寫入）。
    let _ = Command::new("reg")
        .args(["delete", r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run", "/v", "muse-status", "/f"])
        .output();

    assert_eq!(code, 0, "安裝應成功，stdout=\n{stdout}\nstderr=\n{stderr}");
    assert!(
        query_out.contains(&target_arg),
        "開機啟動登錄值應包含已安裝 exe 路徑 {target_arg}，實際：\n{query_out}"
    );
}
