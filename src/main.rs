#![windows_subsystem = "windows"]
//! muse-status：Windows 系統匣常駐小程式，顯示 Muse（`muse` CLI）訂閱用量。
//!
//! - 右下角系統匣圖示：顏色反映 window 用量，tooltip 為用量摘要。
//! - 左鍵點擊：左下角快顯用量視窗（再點收起）。
//! - 右鍵點擊：重新整理 / 開機啟動 / 結束。
//! - `muse-status.exe --once`：headless 印出摘要（exit 0 正常 / 2 未登入 / 1 其他錯誤）。

mod usage;

use std::mem;
use std::sync::{mpsc, Mutex, OnceLock};
use std::thread;
use std::time::Duration;
use usage::{fetch_usage, format_remaining, format_summary, format_updated, FetchError, UsageSnapshot};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::UI::HiDpi::{
    GetDpiForSystem, GetDpiForWindow, SetProcessDpiAwarenessContext,
    DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::{GetModuleFileNameW, GetModuleHandleW};
use windows::Win32::System::Registry::*;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_FOCUS, ODS_SELECTED};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

const CLASS_MSG: PCWSTR = w!("MUSE_STATUS_MSG");
const CLASS_POPUP: PCWSTR = w!("MUSE_STATUS_POPUP");
const WM_TRAY: u32 = 0x8001; // WM_APP + 1
const WM_REFRESH_DONE: u32 = 0x8002; // WM_APP + 2
const TRAY_ID: u32 = 1;

const IDC_BTN_REFRESH: u32 = 101;
const IDC_BTN_LOGIN: u32 = 102;
const IDM_REFRESH: usize = 201;
const IDM_AUTOSTART: usize = 202;
const IDM_EXIT: usize = 203;
const IDM_THEME_SYSTEM: usize = 211;
const IDM_THEME_LIGHT: usize = 212;
const IDM_THEME_DARK: usize = 213;

const POLL_SECS: u64 = 300; // 每 5 分鐘自動重抓
const POP_W: i32 = 372;
/// 無邊框視窗總高（= client 高），96dpi 邏輯值，繪製時依 DPI 縮放。
const POP_H: i32 = 344;
const POP_PAD: i32 = 16;

const RUN_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
const RUN_VALUE: PCWSTR = w!("muse-status");
const THEME_KEY: PCWSTR = w!("Software\\muse-status");
const THEME_VALUE: PCWSTR = w!("Theme");
const PERSONALIZE_KEY: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize");
const APPS_LIGHT_VALUE: PCWSTR = w!("AppsUseLightTheme");

/// 背景抓取執行緒 → 主執行緒的結果通道。
static APP: OnceLock<Mutex<App>> = OnceLock::new();

/// HWND/HICON 只是裸指標：只在主執行緒的 Win32 呼叫中使用，
/// 跨執行緒傳遞（背景抓取緒喚醒主緒）時以整數攜帶，故手動標記 Send+Sync。
#[derive(Copy, Clone, PartialEq, Eq, Default)]
struct SyncHandle(isize);

unsafe impl Send for SyncHandle {}
unsafe impl Sync for SyncHandle {}

impl SyncHandle {
    fn hwnd(self) -> HWND {
        HWND(self.0 as *mut _)
    }
    fn icon(self) -> HICON {
        HICON(self.0 as *mut _)
    }
    fn from_hwnd(h: HWND) -> Self {
        Self(h.0 as isize)
    }
    fn from_icon(h: HICON) -> Self {
        Self(h.0 as isize)
    }
    fn is_null(self) -> bool {
        self.0 == 0
    }
}

struct App {
    hwnd_msg: SyncHandle,
    hwnd_pop: SyncHandle,
    /// 快顯主題模式（系統 / 淺色 / 深色），持久化於 HKCU\Software\muse-status\Theme。
    theme_mode: ThemeMode,
    tray_icon: SyncHandle,
    tray_added: bool,
    popup_visible: bool,
    snapshot: Option<UsageSnapshot>,
    last_error: Option<String>,
    rx: mpsc::Receiver<Result<UsageSnapshot, FetchError>>,
    tx: mpsc::Sender<Result<UsageSnapshot, FetchError>>,
}

/// 快顯主題模式：System 跟隨 Windows AppsUseLightTheme 設定。
#[derive(Copy, Clone, PartialEq, Eq, Default)]
enum ThemeMode {
    #[default]
    System,
    Light,
    Dark,
}

impl ThemeMode {
    fn as_str(self) -> &'static str {
        match self {
            ThemeMode::System => "system",
            ThemeMode::Light => "light",
            ThemeMode::Dark => "dark",
        }
    }
    fn from_str(s: &str) -> Self {
        match s.trim() {
            "light" => ThemeMode::Light,
            "dark" => ThemeMode::Dark,
            _ => ThemeMode::System,
        }
    }
}

/// 設計 token（依 Astryx Card/ProgressBar 的語意色：success/warning/error/neutral
/// 與 surface/text/border 層次，翻成原生 GDI 常數）。COLORREF 為 0x00BBGGRR。
#[derive(Copy, Clone)]
struct ThemeTokens {
    bg: COLORREF,
    text: COLORREF,
    subtext: COLORREF,
    border: COLORREF,
    track: COLORREF,
    accent: COLORREF,
    accent_pressed: COLORREF,
    on_accent: COLORREF,
    btn_bg: COLORREF,
    danger: COLORREF,
    ok: COLORREF,
    warn: COLORREF,
    err: COLORREF,
}

fn theme_tokens(dark: bool) -> ThemeTokens {
    if dark {
        ThemeTokens {
            bg: COLORREF(0x00221E1C),
            text: COLORREF(0x00F5F3F2),
            subtext: COLORREF(0x00ADA39A),
            border: COLORREF(0x003F3834),
            track: COLORREF(0x0036302C),
            accent: COLORREF(0x00FF8B3B),
            accent_pressed: COLORREF(0x00D8732E),
            on_accent: COLORREF(0x00FFFFFF),
            btn_bg: COLORREF(0x002C2724),
            danger: COLORREF(0x006B6BFF),
            ok: COLORREF(0x008AC34C),
            warn: COLORREF(0x003DC5FF),
            err: COLORREF(0x006B6BFF),
        }
    } else {
        ThemeTokens {
            bg: COLORREF(0x00FFFFFF),
            text: COLORREF(0x0028231F),
            subtext: COLORREF(0x0080726B),
            border: COLORREF(0x00E9E5E2),
            track: COLORREF(0x00F1EEEC),
            accent: COLORREF(0x00DE6F0F),
            accent_pressed: COLORREF(0x00B8570B),
            on_accent: COLORREF(0x00FFFFFF),
            btn_bg: COLORREF(0x00FFFFFF),
            danger: COLORREF(0x004545D6),
            ok: COLORREF(0x0043A02E),
            warn: COLORREF(0x002299D1),
            err: COLORREF(0x003336DA),
        }
    }
}

/// 用量語意色（ProgressBar variant）：<50 success、50–79 warning、≥80 error、無資料 neutral。
fn severity_color(percent: Option<u8>, t: &ThemeTokens) -> COLORREF {
    match percent {
        None => t.subtext,
        Some(p) if p < 50 => t.ok,
        Some(p) if p < 80 => t.warn,
        _ => t.err,
    }
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn pcw(buf: &[u16]) -> PCWSTR {
    PCWSTR(buf.as_ptr())
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--once") {
        std::process::exit(once_mode());
    }
    // setup.exe（或 muse-status-setup-*.exe）與主程式放在一起時，預設即安裝模式。
    let argv0_setup = args
        .first()
        .map(|a| {
            let stem = std::path::Path::new(a)
                .file_stem()
                .map(|s| s.to_string_lossy().to_lowercase())
                .unwrap_or_default();
            stem == "setup" || stem.starts_with("muse-status-setup")
        })
        .unwrap_or(false);
    if argv0_setup || args.iter().any(|a| a == "--setup") {
        std::process::exit(setup_mode(&args));
    }
    unsafe { run_gui() };
}

/// `--setup`：一鍵安裝（複製 exe 到安裝目錄、寫開機啟動、啟動常駐程式）。
/// `--dry-run` 只印計畫不動任何東西；`--install-dir <path>` 可覆寫預設安裝目錄
/// （`%LOCALAPPDATA%\Programs\muse-status`）。exit 0 成功、1 前置檢查或安裝失敗。
fn setup_mode(args: &[String]) -> i32 {
    let dry_run = args.iter().any(|a| a == "--dry-run");
    let code = setup_run(args);
    // 雙擊執行（無主控台）時 println 看不到，改以對話框回報結果，避免「沒反應」誤會。
    if !dry_run && unsafe { stdout_not_terminal() } {
        let text = if code == 0 {
            "安裝完成。\n\nmuse-status 已安裝到 %LOCALAPPDATA%\\Programs\\muse-status，右下角系統匣可看到圖示；點擊圖示在左下角顯示用量。"
        } else {
            "安裝失敗。\n\n常見原因是 Bitdefender 封鎖了 muse-status.exe 的覆寫或寫入。\n請到 Bitdefender 隔離區將 muse-status.exe 還原並加入例外，再重新執行本安裝程式。"
        };
        let t = wide(text);
        let c = wide("muse-status setup");
        let style = if code == 0 { MB_ICONINFORMATION } else { MB_ICONERROR };
        unsafe {
            let _ = MessageBoxW(None, pcw(&t), pcw(&c), MB_OK | style);
        }
    }
    code
}

/// 雙擊執行（GUI 子系統、無主控台）時沒有 stdout 句柄；從終端機或被重新導向時則有。
/// 只有前者需要對話框回報，後者印出或寫檔即可（避免測試/指令碼卡在對話框）。
unsafe fn stdout_not_terminal() -> bool {
    use windows::Win32::System::Console::{GetStdHandle, STD_OUTPUT_HANDLE};
    GetStdHandle(STD_OUTPUT_HANDLE).is_err()
}

fn setup_run(args: &[String]) -> i32 {
    let dry_run = args.iter().any(|a| a == "--dry-run");
    let no_launch = args.iter().any(|a| a == "--no-launch");
    let no_autostart = args.iter().any(|a| a == "--no-autostart");
    let install_dir = args
        .windows(2)
        .find(|w| w[0] == "--install-dir")
        .map(|w| std::path::PathBuf::from(&w[1]))
        .unwrap_or_else(default_install_dir);
    let source = std::env::current_exe().unwrap_or_default();
    let target = install_dir.join("muse-status.exe");

    println!("muse-status setup{}", if dry_run { "（dry-run）" } else { "" });
    println!("來源 exe: {}", source.display());
    println!("安裝目錄: {}", install_dir.display());
    println!("目標 exe: {}", target.display());
    println!(
        "開機啟動: HKCU\\{}\\{} = \"{}\"",
        "Software\\Microsoft\\Windows\\CurrentVersion\\Run",
        "muse-status",
        target.display()
    );
    let found = muse_found();
    if found {
        println!("檢查 muse: 已找到");
    } else {
        println!("檢查 muse: 未找到（預設路徑 %LOCALAPPDATA%\\Programs\\muse 不存在且 PATH 無 muse，請先安裝 Muse）");
    }
    if dry_run {
        println!("dry-run：不會實際安裝（僅顯示計畫）");
        return 0;
    }
    if !found {
        eprintln!("muse-status setup: 找不到 muse，請先安裝 Muse（預設路徑 %LOCALAPPDATA%\\Programs\\muse）");
        return 1;
    }

    if let Err(e) = std::fs::create_dir_all(&install_dir) {
        eprintln!("muse-status setup: 建立安裝目錄失敗: {e}");
        return 1;
    }
    if source != target {
        if let Err(e) = std::fs::copy(&source, &target) {
            eprintln!("muse-status setup: 複製 exe 失敗: {e}");
            return 1;
        }
    }
    println!("已安裝: {}", target.display());

    if no_autostart {
        println!("開機啟動: 略過（--no-autostart）");
    } else if write_autostart_value(&target) {
        println!("開機啟動: 已設定");
    } else {
        eprintln!("muse-status setup: 寫入開機啟動失敗");
        return 1;
    }

    if no_launch {
        println!("啟動常駐程式: 略過（--no-launch）");
    } else {
        match std::process::Command::new(&target).spawn() {
            Ok(_) => println!("啟動常駐程式: 已啟動"),
            Err(e) => eprintln!("muse-status setup: 警告，啟動常駐程式失敗: {e}"),
        }
    }
    0
}

/// 把已安裝 exe 的路徑寫入 HKCU Run（開機啟動）。成功回傳 true。
fn write_autostart_value(target: &std::path::Path) -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegCreateKeyW(HKEY_CURRENT_USER, RUN_KEY, &mut hkey).is_err() {
            return false;
        }
        let data = wide(&format!("\"{}\"", target.display()));
        let bytes: &[u8] = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
        let ok = RegSetValueExW(hkey, RUN_VALUE, Some(0), REG_SZ, Some(bytes)).is_ok();
        let _ = RegCloseKey(hkey);
        ok
    }
}

/// muse 是否存在：預設安裝路徑的 muse.cmd，或 PATH 上的 muse（where）。
fn muse_found() -> bool {
    if let Some(base) = std::env::var_os("LOCALAPPDATA") {
        if !base.is_empty()
            && std::path::PathBuf::from(&base)
                .join("Programs")
                .join("muse")
                .join("muse.cmd")
                .exists()
        {
            return true;
        }
    }
    std::process::Command::new("where")
        .arg("muse")
        .stdout(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .status()
        .map(|s| s.success())
        .unwrap_or(false)
}

fn default_install_dir() -> std::path::PathBuf {
    match std::env::var_os("LOCALAPPDATA") {
        Some(base) if !base.is_empty() => {
            std::path::PathBuf::from(base).join("Programs").join("muse-status")
        }
        _ => std::env::current_exe()
            .ok()
            .and_then(|p| p.parent().map(|d| d.to_path_buf()))
            .unwrap_or_else(|| std::path::PathBuf::from("muse-status")),
    }
}

/// `--once`：印出用量摘要即結束，供指令碼與無視窗驗證。
fn once_mode() -> i32 {
    match fetch_usage() {
        Ok(snap) => {
            print!("{}", usage::format_once_text(&snap));
            0
        }
        Err(FetchError::NotLoggedIn) => {
            eprintln!("muse-status: {}（請先執行 muse login）", FetchError::NotLoggedIn);
            2
        }
        Err(e) => {
            eprintln!("muse-status: {e}");
            1
        }
    }
}

unsafe fn run_gui() {
    // Per-Monitor DPI 感知：座標皆為實體像素，版面再依 DPI 縮放（避免虛擬化溢位）。
    let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    let hinstance: HINSTANCE = GetModuleHandleW(None).expect("GetModuleHandleW").into();

    register_class(hinstance, CLASS_MSG);
    register_class(hinstance, CLASS_POPUP);

    // 隱藏訊息窗：擁有匣圖示，永不顯示。
    let hwnd_msg = CreateWindowExW(
        WINDOW_EX_STYLE(0),
        CLASS_MSG,
        w!("muse-status"),
        WS_OVERLAPPED,
        0, 0, 0, 0,
        None, None, Some(hinstance), None,
    )
    .expect("建立訊息視窗");

    let (tx, rx) = mpsc::channel();
    APP.set(Mutex::new(App {
        hwnd_msg: SyncHandle::from_hwnd(hwnd_msg),
        hwnd_pop: SyncHandle::default(),
        theme_mode: load_theme_mode(),
        tray_icon: SyncHandle::default(),
        tray_added: false,
        popup_visible: false,
        snapshot: None,
        last_error: None,
        rx,
        tx,
    }))
    .ok();

    let hwnd_pop = create_popup(hinstance);
    APP.get().unwrap().lock().unwrap().hwnd_pop = SyncHandle::from_hwnd(hwnd_pop);

    add_tray_icon(true);
    do_refresh(); // 啟動即抓一次

    // 背景輪詢：每 5 分鐘重抓（抓取本身在一次性執行緒跑，不卡迴圈）。
    let poll_hwnd = hwnd_msg;
    thread::spawn(move || {
        let _ = poll_hwnd;
        loop {
            thread::sleep(Duration::from_secs(POLL_SECS));
            do_refresh();
        }
    });

    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }

    remove_tray_icon();
}

unsafe fn register_class(hinstance: HINSTANCE, name: PCWSTR) {
    let wcex = WNDCLASSEXW {
        cbSize: mem::size_of::<WNDCLASSEXW>() as u32,
        style: CS_HREDRAW | CS_VREDRAW,
        lpfnWndProc: Some(wnd_proc),
        hInstance: hinstance,
        hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
        hbrBackground: HBRUSH((COLOR_WINDOW.0 as isize + 1) as *mut _),
        lpszClassName: name,
        ..Default::default()
    };
    // 注意：註冊必須無條件執行，不可包在 debug_assert! 內（release 會整個消失）。
    let atom = RegisterClassExW(&wcex);
    debug_assert!(atom != 0, "RegisterClassExW 失敗");
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    match msg {
        WM_DESTROY => {
            PostQuitMessage(0);
            return LRESULT(0);
        }
        m if m == WM_TRAY && hwnd == APP.get().unwrap().lock().unwrap().hwnd_msg.hwnd() => {
            let event = (lp.0 & 0xffff) as u32;
            if event == WM_LBUTTONUP {
                toggle_popup();
            } else if event == WM_RBUTTONUP {
                show_context_menu(hwnd);
            }
            return LRESULT(0);
        }
        m if m == WM_REFRESH_DONE => {
            drain_refresh_results();
            return LRESULT(0);
        }
        WM_NCHITTEST if hwnd == popup_hwnd() => {
            // 自繪標題列：列上可拖曳（HTCAPTION），右上 ✕ 區為 HTCLIENT 交給 LBUTTONDOWN。
            let mut pt = POINT {
                x: (lp.0 & 0xffff) as i16 as i32,
                y: ((lp.0 >> 16) & 0xffff) as i16 as i32,
            };
            let _ = ScreenToClient(hwnd, &mut pt);
            let scale = dpi_scale_for(hwnd);
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            let bar_h = sx(scale, 36);
            let on_close = pt.x >= client.right - bar_h && pt.y >= 0 && pt.y < bar_h;
            if pt.y >= 0 && pt.y < bar_h && !on_close {
                return LRESULT(HTCAPTION as isize);
            }
            return LRESULT(HTCLIENT as isize);
        }
        WM_LBUTTONDOWN if hwnd == popup_hwnd() => {
            let pt = POINT {
                x: (lp.0 & 0xffff) as i16 as i32,
                y: ((lp.0 >> 16) & 0xffff) as i16 as i32,
            };
            let scale = dpi_scale_for(hwnd);
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);
            let bar_h = sx(scale, 36);
            if pt.x >= client.right - bar_h && pt.y >= 0 && pt.y < bar_h {
                hide_popup();
            }
            return LRESULT(0);
        }
        WM_PAINT if hwnd == popup_hwnd() => {
            paint_popup(hwnd);
            return LRESULT(0);
        }
        WM_ERASEBKGND if hwnd == popup_hwnd() => return LRESULT(1),
        WM_DRAWITEM => {
            let dis = unsafe { &*(lp.0 as *const DRAWITEMSTRUCT) };
            draw_button(dis);
            return LRESULT(0);
        }
        WM_SETTINGCHANGE => {
            // 系統主題可能已變更（淺/深）：重繪時依目前設定重新解析（含 System 模式）。
            update_popup_text();
            return LRESULT(0);
        }
        WM_COMMAND => {
            let id = (wp.0 & 0xffff) as u32;
            let code = ((wp.0 >> 16) & 0xffff) as u32;
            if code == BN_CLICKED as u32 {
                match id {
                    IDC_BTN_REFRESH => do_refresh(),
                    IDC_BTN_LOGIN => do_login(),
                    _ => {}
                }
                return LRESULT(0);
            }
        }
        _ => {}
    }
    DefWindowProcW(hwnd, msg, wp, lp)
}

/// 背景抓一次用量，完成後 PostMessage 喚醒主執行緒收成。
fn do_refresh() {
    let (tx, hwnd) = {
        let app = APP.get().unwrap().lock().unwrap();
        (app.tx.clone(), app.hwnd_msg)
    };
    thread::spawn(move || {
        let outcome = fetch_usage();
        let _ = tx.send(outcome);
        unsafe {
            let _ = PostMessageW(Some(hwnd.hwnd()), WM_REFRESH_DONE, WPARAM(0), LPARAM(0));
        }
    });
}

/// 收成所有待處理的抓取結果（只取最新一次），更新狀態與 UI。
fn drain_refresh_results() {
    let latest = {
        let app = APP.get().unwrap().lock().unwrap();
        app.rx.try_iter().last()
    };
    if let Some(outcome) = latest {
        unsafe { apply_outcome(outcome) };
    }
}

/// 開新主控台跑 `muse login`（瀏覽器驗證流程），完成後使用者按重新整理。
fn do_login() {
    // 直接開新主控台執行 muse login（不用 cmd start，避免標題引號被誤當程式名跳錯誤對話框）。
    use std::os::windows::process::CommandExt;
    let _ = std::process::Command::new("cmd")
        .args(["/C", "muse", "login"])
        .creation_flags(0x0000_0010) // CREATE_NEW_CONSOLE
        .spawn();
    let mut app = APP.get().unwrap().lock().unwrap();
    if app.snapshot.is_none() {
        app.last_error = Some("已開啟登入視窗，完成瀏覽器驗證後請按「重新整理」".to_string());
    }
    drop(app);
    unsafe { update_popup_text() };
}

unsafe fn tray_nid(icon: HICON, tip: &str) -> NOTIFYICONDATAW {
    let app_hwnd = APP.get().unwrap().lock().unwrap().hwnd_msg.hwnd();
    let mut nid = NOTIFYICONDATAW {
        cbSize: mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: app_hwnd,
        uID: TRAY_ID,
        uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP,
        uCallbackMessage: WM_TRAY,
        hIcon: icon,
        ..Default::default()
    };
    let tip_w = wide(tip);
    let n = tip_w.len().min(nid.szTip.len() - 1);
    nid.szTip[..n].copy_from_slice(&tip_w[..n]);
    nid
}

unsafe fn add_tray_icon(first: bool) {
    let icon = build_tray_icon(usage_color(None));
    {
        let mut app = APP.get().unwrap().lock().unwrap();
        if !app.tray_icon.is_null() {
            let _ = DestroyIcon(app.tray_icon.icon());
        }
        app.tray_icon = SyncHandle::from_icon(icon);
    }
    let tip = current_tooltip();
    let nid = tray_nid(icon, &tip);
    let ok = if first {
        Shell_NotifyIconW(NIM_ADD, &nid)
    } else {
        Shell_NotifyIconW(NIM_MODIFY, &nid)
    };
    APP.get().unwrap().lock().unwrap().tray_added = ok.as_bool();
}

unsafe fn refresh_tray() {
    let mut app = APP.get().unwrap().lock().unwrap();
    let color = usage_color(app.snapshot.as_ref().map(|s| s.window_used_percent));
    let icon = build_tray_icon(color);
    if !app.tray_icon.is_null() {
        let _ = DestroyIcon(app.tray_icon.icon());
    }
    app.tray_icon = SyncHandle::from_icon(icon);
    let tip = tooltip_for(app.snapshot.as_ref(), app.last_error.as_deref());
    let hwnd = app.hwnd_msg.hwnd();
    drop(app);
    let mut nid = NOTIFYICONDATAW {
        cbSize: mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: TRAY_ID,
        uFlags: NIF_ICON | NIF_TIP,
        hIcon: icon,
        ..Default::default()
    };
    let tip_w = wide(&tip);
    let n = tip_w.len().min(nid.szTip.len() - 1);
    nid.szTip[..n].copy_from_slice(&tip_w[..n]);
    let _ = Shell_NotifyIconW(NIM_MODIFY, &nid);
}

unsafe fn remove_tray_icon() {
    let app = APP.get().unwrap().lock().unwrap();
    if !app.tray_added {
        return;
    }
    let nid = NOTIFYICONDATAW {
        cbSize: mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: app.hwnd_msg.hwnd(),
        uID: TRAY_ID,
        ..Default::default()
    };
    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
}

/// 依 window 用量選圖示色：綠 <50 / 黃 50–79 / 紅 ≥80；無資料灰。
fn usage_color(percent: Option<u8>) -> COLORREF {
    match percent {
        None => COLORREF(0x00949E8B), // 灰
        Some(p) if p < 50 => COLORREF(0x0043A02E), // 綠
        Some(p) if p < 80 => COLORREF(0x002299D1), // 黃
        _ => COLORREF(0x003336DA),   // 紅
    }
}

/// 執行期以 GDI 繪 16x16 圖示：用量底色＋白色 "M"。
unsafe fn build_tray_icon(color: COLORREF) -> HICON {
    let screen = GetDC(None);
    let mem_dc = CreateCompatibleDC(Some(screen));
    let color_bmp = CreateCompatibleBitmap(screen, 16, 16);
    let mask_bits = [0u8; 32]; // 全 0＝不透明
    let mask_bmp = CreateBitmap(16, 16, 1, 1, Some(mask_bits.as_ptr() as *const _));

    let old = SelectObject(mem_dc, color_bmp.into());
    let brush = CreateSolidBrush(color);
    let mut rc = RECT { left: 0, top: 0, right: 16, bottom: 16 };
    FillRect(mem_dc, &rc, brush);
    let _ = DeleteObject(brush.into());

    let _ = SetBkMode(mem_dc, TRANSPARENT);
    SetTextColor(mem_dc, COLORREF(0x00FFFFFF));
    let mut m = wide("M");
    let _ = DrawTextW(mem_dc, &mut m[..1], &mut rc, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

    let _ = SelectObject(mem_dc, old);
    let icon = CreateIconIndirect(&ICONINFO {
        fIcon: TRUE,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bmp,
        hbmColor: color_bmp,
    })
    .unwrap_or_default();

    let _ = DeleteDC(mem_dc);
    ReleaseDC(None, screen);
    icon
}

fn current_tooltip() -> String {
    let app = APP.get().unwrap().lock().unwrap();
    tooltip_for(app.snapshot.as_ref(), app.last_error.as_deref())
}

fn tooltip_for(snap: Option<&UsageSnapshot>, err: Option<&str>) -> String {
    match snap {
        Some(s) => {
            // szTip 上限 128 字，取前三行摘要。
            let full = format_summary(s);
            full.lines().take(3).collect::<Vec<_>>().join("\n")
        }
        None => match err {
            Some(e) => format!("muse-status\n{e}"),
            None => "muse-status\n抓取用量中…".to_string(),
        },
    }
}

unsafe fn apply_outcome(outcome: Result<UsageSnapshot, FetchError>) {
    {
        let mut app = APP.get().unwrap().lock().unwrap();
        match outcome {
            Ok(snap) => {
                app.snapshot = Some(snap);
                app.last_error = None;
            }
            Err(FetchError::NotLoggedIn) => {
                app.last_error = Some("尚未登入，請按「登入」".to_string());
            }
            Err(e) => {
                app.last_error = Some(format!("更新失敗：{e}"));
            }
        }
    }
    refresh_tray();
    update_popup_text();
}

unsafe fn create_popup(hinstance: HINSTANCE) -> HWND {
    // 無邊框浮層（WS_POPUP）：標題列自繪，深淺主題一致；圓角由 region 剪裁。
    let scale0 = dpi_scale_for(HWND::default());
    let hwnd = CreateWindowExW(
        WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
        CLASS_POPUP,
        w!("muse-status 用量"),
        WS_POPUP,
        0, 0, sx(scale0, POP_W), sx(scale0, POP_H),
        None, None, Some(hinstance), None,
    )
    .expect("建立快顯視窗");

    // 自繪按鈕（BS_OWNERDRAW = 0x0B）：重新整理（主按鈕）／登入（次按鈕），
    // 依實際 client 區底部與 DPI 縮放定位。
    let mut client = RECT::default();
    let _ = GetClientRect(hwnd, &mut client);
    let scale = dpi_scale_for(hwnd);
    let pad = sx(scale, POP_PAD);
    let gap = sx(scale, 8);
    let btn_h = sx(scale, 34);
    let btn_w = (client.right - pad * 2 - gap) / 2;
    let btn_y = client.bottom - pad - btn_h;
    let btns = [
        ("重新整理", IDC_BTN_REFRESH, pad),
        ("登入", IDC_BTN_LOGIN, pad + btn_w + gap),
    ];
    for (text, id, x) in btns {
        let t = wide(text);
        let _ = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("BUTTON"),
            pcw(&t),
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(0x0000_000B),
            x, btn_y, btn_w, btn_h,
            Some(hwnd),
            Some(HMENU(id as *mut _)),
            Some(hinstance),
            None,
        );
    }
    apply_popup_region(hwnd);
    hwnd
}

fn popup_hwnd() -> HWND {
    APP.get().unwrap().lock().unwrap().hwnd_pop.hwnd()
}

/// 目前解析後的主題（深色與否）：System 跟隨 Windows 設定。
fn popup_is_dark() -> bool {
    match APP.get().unwrap().lock().unwrap().theme_mode {
        ThemeMode::Light => false,
        ThemeMode::Dark => true,
        ThemeMode::System => system_is_dark(),
    }
}

fn current_tokens() -> ThemeTokens {
    theme_tokens(popup_is_dark())
}

/// DPI 縮放係數（96dpi 為 1.0）；版面常數皆為 96dpi 邏輯值，繪製時以此換算。
fn dpi_scale_for(hwnd: HWND) -> f32 {
    let dpi = unsafe {
        if hwnd.is_invalid() {
            GetDpiForSystem()
        } else {
            GetDpiForWindow(hwnd)
        }
    };
    if dpi == 0 {
        1.0
    } else {
        dpi as f32 / 96.0
    }
}

fn sx(scale: f32, v: i32) -> i32 {
    (v as f32 * scale).round() as i32
}

/// 圓角窗口區域（與 DWM 外框一致的圓角剪裁）。
unsafe fn apply_popup_region(hwnd: HWND) {
    let mut wr = RECT::default();
    let _ = GetWindowRect(hwnd, &mut wr);
    let (ww, hh) = (wr.right - wr.left, wr.bottom - wr.top);
    if ww > 0 && hh > 0 {
        let r = sx(dpi_scale_for(hwnd), 24);
        let rgn = CreateRoundRectRgn(0, 0, ww + 1, hh + 1, r, r);
        if !rgn.is_invalid() {
            let _ = SetWindowRgn(hwnd, Some(rgn), true);
        }
    }
}

fn set_theme_mode(mode: ThemeMode) {
    APP.get().unwrap().lock().unwrap().theme_mode = mode;
    save_theme_mode(mode);
    unsafe {
        update_popup_text();
    }
}

unsafe fn make_font(height_px: i32, bold: bool) -> HFONT {
    CreateFontW(
        height_px,
        0,
        0,
        0,
        if bold { FW_BOLD.0 as i32 } else { FW_NORMAL.0 as i32 },
        0,
        0,
        0,
        DEFAULT_CHARSET,
        OUT_DEFAULT_PRECIS,
        CLIP_DEFAULT_PRECIS,
        CLEARTYPE_QUALITY,
        DEFAULT_PITCH.0 as u32,
        w!("Microsoft JhengHei UI"),
    )
}

unsafe fn draw_text(
    dc: HDC,
    font: HFONT,
    color: COLORREF,
    text: &str,
    rect: &mut RECT,
    flags: DRAW_TEXT_FORMAT,
) {
    let old = SelectObject(dc, font.into());
    SetTextColor(dc, color);
    let _ = SetBkMode(dc, TRANSPARENT);
    let mut buf = wide(text);
    let _ = DrawTextW(dc, &mut buf, rect, flags);
    let _ = SelectObject(dc, old);
}

/// 圓角填充矩形（進度條與邊框共用）。
unsafe fn fill_round(
    dc: HDC,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    radius: i32,
    fill: COLORREF,
    border: COLORREF,
) {
    let pen = CreatePen(PS_SOLID, 1, border);
    let brush = CreateSolidBrush(fill);
    let old_pen = SelectObject(dc, pen.into());
    let old_brush = SelectObject(dc, brush.into());
    let _ = RoundRect(dc, x1, y1, x2, y2, radius, radius);
    let _ = SelectObject(dc, old_pen);
    let _ = SelectObject(dc, old_brush);
    let _ = DeleteObject(pen.into());
    let _ = DeleteObject(brush.into());
}

unsafe fn paint_popup(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let mut client = RECT::default();
    let _ = GetClientRect(hwnd, &mut client);
    let (w, h) = (client.right, client.bottom);
    if w > 0 && h > 0 {
        // 雙緩衝：先畫到記憶體 DC 再 BitBlt，避免閃爍。
        let mem = CreateCompatibleDC(Some(hdc));
        let bmp = CreateCompatibleBitmap(hdc, w, h);
        let old_bmp = SelectObject(mem, bmp.into());
        draw_popup_content(mem, w, h, dpi_scale_for(hwnd));
        let _ = BitBlt(hdc, 0, 0, w, h, Some(mem), 0, 0, SRCCOPY);
        let _ = SelectObject(mem, old_bmp);
        let _ = DeleteObject(bmp.into());
        let _ = DeleteDC(mem);
    }
    let _ = EndPaint(hwnd, &ps);
}

unsafe fn draw_usage_block(
    dc: HDC,
    width: i32,
    scale: f32,
    t: &ThemeTokens,
    f_label: HFONT,
    f_percent: HFONT,
    f_small: HFONT,
    y: i32,
    label: &str,
    percent: Option<u8>,
    resets_ms: i64,
    now_ms: i64,
) {
    let pad = sx(scale, POP_PAD);
    let sev = severity_color(percent, t);
    let mut label_rect = RECT { left: pad, top: y, right: width - sx(scale, 120), bottom: y + sx(scale, 22) };
    draw_text(dc, f_label, t.text, label, &mut label_rect, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

    let pct_text = percent.map(|p| format!("{p}%")).unwrap_or_else(|| "—".to_string());
    let mut pct_rect = RECT { left: width - sx(scale, 120), top: y - sx(scale, 2), right: width - pad, bottom: y + sx(scale, 24) };
    draw_text(dc, f_percent, sev, &pct_text, &mut pct_rect, DT_RIGHT | DT_VCENTER | DT_SINGLELINE);

    let bar_y = y + sx(scale, 26);
    let bar_h = sx(scale, 8).max(2);
    let bar_x2 = width - pad;
    fill_round(dc, pad, bar_y, bar_x2, bar_y + bar_h, bar_h, t.track, t.track);
    if let Some(p) = percent {
        if p > 0 {
            let track_w = bar_x2 - pad;
            let mut fill_x2 = pad + track_w * p as i32 / 100;
            if fill_x2 < pad + bar_h {
                fill_x2 = pad + bar_h;
            }
            fill_round(dc, pad, bar_y, fill_x2, bar_y + bar_h, bar_h, sev, sev);
        }
    }

    let reset_text = if percent.is_some() {
        format_remaining(resets_ms, now_ms)
    } else {
        String::new()
    };
    let mut reset_rect = RECT { left: pad, top: bar_y + sx(scale, 12), right: width - pad, bottom: bar_y + sx(scale, 28) };
    draw_text(dc, f_small, t.subtext, &reset_text, &mut reset_rect, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
}

unsafe fn draw_popup_content(dc: HDC, width: i32, height: i32, scale: f32) {
    let t = current_tokens();
    let (snap, err) = {
        let app = APP.get().unwrap().lock().unwrap();
        (app.snapshot.clone(), app.last_error.clone())
    };
    let pad = sx(scale, POP_PAD);

    // 背景與圓角邊框（無 OS 外框，邊框自繪）
    fill_round(dc, 0, 0, width, height, sx(scale, 24), t.bg, t.border);

    let f_bar = make_font(sx(scale, -13), true);
    let f_title = make_font(sx(scale, -17), true);
    let f_label = make_font(sx(scale, -14), true);
    let f_percent = make_font(sx(scale, -21), true);
    let f_small = make_font(sx(scale, -12), false);

    // 自繪標題列：左標題、右上 ✕ 關閉（命中區在 WM_NCHITTEST/LBUTTONDOWN）
    let bar_h = sx(scale, 36);
    let mut bar_rect = RECT { left: pad, top: 0, right: width - pad, bottom: bar_h };
    draw_text(dc, f_bar, t.text, "muse-status 用量", &mut bar_rect, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
    let mut close_rect = RECT { left: width - bar_h, top: 0, right: width, bottom: bar_h };
    draw_text(dc, f_small, t.subtext, "✕", &mut close_rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);

    // 標題與方案名
    let mut title_rect = RECT { left: pad, top: sx(scale, 46), right: width - pad, bottom: sx(scale, 68) };
    draw_text(dc, f_title, t.text, "Muse 用量", &mut title_rect, DT_LEFT | DT_VCENTER | DT_SINGLELINE);
    let tier_text = snap.as_ref().map(|s| s.tier.as_str()).unwrap_or("muse-status");
    let mut tier_rect = RECT { left: pad, top: sx(scale, 66), right: width - pad, bottom: sx(scale, 82) };
    draw_text(dc, f_small, t.subtext, tier_text, &mut tier_rect, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

    // 分隔線
    let divider = CreateSolidBrush(t.border);
    let _ = FillRect(dc, &RECT { left: pad, top: sx(scale, 90), right: width - pad, bottom: sx(scale, 90) + 1 }, divider);
    let _ = DeleteObject(divider.into());

    // 兩組用量（標籤＋大百分比＋進度條＋重置時間），版面固定不裁切
    let now = usage::now_ms();
    let blocks: [(&str, Option<u8>, i64); 2] = match &snap {
        Some(s) => [
            ("Window", Some(s.window_used_percent), s.window_resets_at_ms),
            ("Weekly", Some(s.weekly_used_percent), s.weekly_resets_at_ms),
        ],
        None => [("Window", None, 0), ("Weekly", None, 0)],
    };
    let mut y = sx(scale, 98);
    for (label, pct, resets) in blocks {
        draw_usage_block(dc, width, scale, &t, f_label, f_percent, f_small, y, label, pct, resets, now);
        y += sx(scale, 62);
    }

    // 分隔線＋頁尾
    let divider2 = CreateSolidBrush(t.border);
    let _ = FillRect(dc, &RECT { left: pad, top: sx(scale, 222), right: width - pad, bottom: sx(scale, 222) + 1 }, divider2);
    let _ = DeleteObject(divider2.into());

    let buttons_top = height - pad - sx(scale, 34);
    let updated_text = match &snap {
        Some(s) => format_updated(s.fetched_at_ms),
        None => "更新於 —".to_string(),
    };
    let mut updated_rect = RECT { left: pad, top: sx(scale, 230), right: width - pad, bottom: sx(scale, 246) };
    draw_text(dc, f_small, t.subtext, &updated_text, &mut updated_rect, DT_LEFT | DT_VCENTER | DT_SINGLELINE);

    let status_text = err.clone().unwrap_or_else(|| {
        if snap.is_some() {
            String::new()
        } else {
            "抓取用量中…".to_string()
        }
    });
    let status_color = if err
        .as_deref()
        .map(|e| e.contains("失敗") || e.contains("尚未登入") || e.contains("找不到"))
        .unwrap_or(false)
    {
        t.danger
    } else {
        t.subtext
    };
    let mut status_rect = RECT { left: pad, top: sx(scale, 248), right: width - pad, bottom: buttons_top - sx(scale, 8) };
    draw_text(dc, f_small, status_color, &status_text, &mut status_rect, DT_LEFT | DT_TOP | DT_WORDBREAK);

    for f in [f_bar, f_title, f_label, f_percent, f_small] {
        let _ = DeleteObject(f.into());
    }
}

/// 自繪按鈕：重新整理＝主按鈕（accent 填滿）、登入＝次按鈕（描邊）。
unsafe fn draw_button(dis: &DRAWITEMSTRUCT) {
    let t = current_tokens();
    let primary = dis.CtlID == IDC_BTN_REFRESH;
    let pressed = (dis.itemState.0 & ODS_SELECTED.0) != 0;
    let (fill, border, fg) = if primary {
        let f = if pressed { t.accent_pressed } else { t.accent };
        (f, f, t.on_accent)
    } else {
        let f = if pressed { t.track } else { t.btn_bg };
        (f, t.border, t.text)
    };
    let rc = dis.rcItem;
    fill_round(dis.hDC, rc.left, rc.top, rc.right, rc.bottom, 16, fill, border);

    let mut buf = [0u16; 64];
    let len = GetWindowTextW(dis.hwndItem, &mut buf);
    let text = String::from_utf16_lossy(&buf[..len.max(0) as usize]);
    let font = make_font(sx(dpi_scale_for(dis.hwndItem), -14), true);
    let mut text_rect = rc;
    draw_text(dis.hDC, font, fg, &text, &mut text_rect, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    let _ = DeleteObject(font.into());

    if (dis.itemState.0 & ODS_FOCUS.0) != 0 {
        let mut fr = rc;
        let _ = InflateRect(&mut fr, -4, -4);
        let _ = DrawFocusRect(dis.hDC, &fr);
    }
}

/// 快顯預設位置：主螢幕工作區左下角（工作列上方）。
unsafe fn place_popup_bottom_left() {
    let app = APP.get().unwrap().lock().unwrap();
    let hwnd = app.hwnd_pop.hwnd();
    drop(app);
    let mut area = RECT::default();
    let _ = SystemParametersInfoW(
        SPI_GETWORKAREA,
        0,
        Some(&mut area as *mut _ as *mut _),
        SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
    );
    let scale = dpi_scale_for(hwnd);
    let x = area.left + sx(scale, 16);
    let y = area.bottom - sx(scale, POP_H) - sx(scale, 16);
    let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), x, y, sx(scale, POP_W), sx(scale, POP_H), SWP_NOACTIVATE | SWP_NOZORDER);
}

unsafe fn toggle_popup() {
    let visible = APP.get().unwrap().lock().unwrap().popup_visible;
    if visible {
        hide_popup();
    } else {
        place_popup_bottom_left();
        let hwnd = APP.get().unwrap().lock().unwrap().hwnd_pop.hwnd();
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        APP.get().unwrap().lock().unwrap().popup_visible = true;
        update_popup_text();
    }
}

unsafe fn hide_popup() {
    let mut app = APP.get().unwrap().lock().unwrap();
    let _ = ShowWindow(app.hwnd_pop.hwnd(), SW_HIDE);
    app.popup_visible = false;
}

/// 快顯內容改為自繪：狀態變更時只需讓視窗（與按鈕子視窗）重繪。
unsafe fn update_popup_text() {
    let hwnd = popup_hwnd();
    if !hwnd.is_invalid() {
        let _ = RedrawWindow(Some(hwnd), None, None, RDW_INVALIDATE | RDW_ALLCHILDREN);
    }
}

unsafe fn show_context_menu(hwnd: HWND) {
    let menu = CreatePopupMenu().expect("建立選單");
    let t_refresh = wide("重新整理");
    let t_auto = wide("開機啟動");
    let t_theme = wide("主題風格");
    let t_sys = wide("系統（跟隨 Windows）");
    let t_light = wide("淺色");
    let t_dark = wide("深色");
    let t_exit = wide("結束");
    let auto_flags = if is_autostart() { MF_CHECKED } else { MF_UNCHECKED };
    let _ = AppendMenuW(menu, MF_STRING, IDM_REFRESH, pcw(&t_refresh));
    let _ = AppendMenuW(menu, MF_STRING | MF_BYCOMMAND | auto_flags, IDM_AUTOSTART, pcw(&t_auto));

    let theme_menu = CreatePopupMenu().expect("建立主題選單");
    let mode = APP.get().unwrap().lock().unwrap().theme_mode;
    let chk = |m: ThemeMode| if mode == m { MF_CHECKED } else { MF_UNCHECKED };
    let _ = AppendMenuW(theme_menu, MF_STRING | MF_BYCOMMAND | chk(ThemeMode::System), IDM_THEME_SYSTEM, pcw(&t_sys));
    let _ = AppendMenuW(theme_menu, MF_STRING | MF_BYCOMMAND | chk(ThemeMode::Light), IDM_THEME_LIGHT, pcw(&t_light));
    let _ = AppendMenuW(theme_menu, MF_STRING | MF_BYCOMMAND | chk(ThemeMode::Dark), IDM_THEME_DARK, pcw(&t_dark));
    let _ = AppendMenuW(menu, MF_POPUP, theme_menu.0 as usize, pcw(&t_theme));

    let _ = AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null());
    let _ = AppendMenuW(menu, MF_STRING, IDM_EXIT, pcw(&t_exit));

    let mut pt = POINT::default();
    let _ = GetCursorPos(&mut pt);
    let _ = SetForegroundWindow(hwnd);
    let picked = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, pt.x, pt.y, Some(0), hwnd, None);
    let _ = DestroyMenu(theme_menu);
    let _ = DestroyMenu(menu);

    match picked.0 as usize {
        IDM_REFRESH => do_refresh(),
        IDM_AUTOSTART => {
            let on = !is_autostart();
            set_autostart(on);
        }
        IDM_THEME_SYSTEM => set_theme_mode(ThemeMode::System),
        IDM_THEME_LIGHT => set_theme_mode(ThemeMode::Light),
        IDM_THEME_DARK => set_theme_mode(ThemeMode::Dark),
        IDM_EXIT => {
            hide_popup();
            let _ = PostMessageW(Some(hwnd), WM_CLOSE, WPARAM(0), LPARAM(0));
        }
        _ => {}
    }
}

// ---- 主題模式持久化與系統深色偵測 ----

/// 讀取已儲存的主題模式；無值或損壞時回 System。
fn load_theme_mode() -> ThemeMode {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, THEME_KEY, Some(0), KEY_READ, &mut hkey).is_err() {
            return ThemeMode::System;
        }
        let mut buf = [0u16; 32];
        let mut ty = REG_VALUE_TYPE::default();
        let mut size: u32 = (buf.len() * 2) as u32;
        let r = RegQueryValueExW(
            hkey,
            THEME_VALUE,
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr() as *mut u8),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);
        if r.is_err() {
            return ThemeMode::System;
        }
        let chars = (size as usize / 2).min(buf.len());
        let s = String::from_utf16_lossy(&buf[..chars]);
        ThemeMode::from_str(s.trim_end_matches('\0'))
    }
}

fn save_theme_mode(mode: ThemeMode) {
    unsafe {
        let mut hkey = HKEY::default();
        if RegCreateKeyW(HKEY_CURRENT_USER, THEME_KEY, &mut hkey).is_err() {
            return;
        }
        let data = wide(mode.as_str());
        let bytes: &[u8] = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
        let _ = RegSetValueExW(hkey, THEME_VALUE, Some(0), REG_SZ, Some(bytes));
        let _ = RegCloseKey(hkey);
    }
}

/// Windows 個人化設定為深色（AppsUseLightTheme == 0）時回傳 true；讀不到時以淺色計。
fn system_is_dark() -> bool {
    unsafe {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, PERSONALIZE_KEY, Some(0), KEY_READ, &mut hkey).is_err() {
            return false;
        }
        let mut buf = [0u8; 4];
        let mut ty = REG_VALUE_TYPE::default();
        let mut size: u32 = 4;
        let r = RegQueryValueExW(
            hkey,
            APPS_LIGHT_VALUE,
            None,
            Some(&mut ty),
            Some(buf.as_mut_ptr()),
            Some(&mut size),
        );
        let _ = RegCloseKey(hkey);
        r.is_ok() && u32::from_le_bytes(buf) == 0
    }
}

// ---- 開機啟動（HKCU\Software\Microsoft\Windows\CurrentVersion\Run\muse-status） ----

unsafe fn exe_path() -> Option<String> {
    let mut buf = [0u16; 512];
    let len = GetModuleFileNameW(None, &mut buf);
    if len == 0 {
        return None;
    }
    String::from_utf16(&buf[..len as usize]).ok()
}

unsafe fn is_autostart() -> bool {
    let mut hkey = HKEY::default();
    if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, Some(0), KEY_READ, &mut hkey).is_err() {
        return false;
    }
    let exists = RegQueryValueExW(hkey, RUN_VALUE, None, None, None, None).is_ok();
    let _ = RegCloseKey(hkey);
    exists
}

unsafe fn set_autostart(on: bool) {
    if on {
        let path = match exe_path() {
            Some(p) => format!("\"{p}\""),
            None => return,
        };
        let mut hkey = HKEY::default();
        if RegCreateKeyW(HKEY_CURRENT_USER, RUN_KEY, &mut hkey).is_err() {
            return;
        }
        let data = wide(&path);
        let bytes: &[u8] = std::slice::from_raw_parts(data.as_ptr() as *const u8, data.len() * 2);
        let _ = RegSetValueExW(hkey, RUN_VALUE, Some(0), REG_SZ, Some(bytes));
        let _ = RegCloseKey(hkey);
    } else {
        let mut hkey = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, RUN_KEY, Some(0), KEY_WRITE, &mut hkey).is_err() {
            return;
        }
        let _ = RegDeleteValueW(hkey, RUN_VALUE);
        let _ = RegCloseKey(hkey);
    }
}
