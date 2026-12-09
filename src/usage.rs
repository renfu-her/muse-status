//! 與 `muse usage --json` 的對接：抓取、解析、格式化。
//!
//! `muse` 在 Windows 上是 `.cmd` 批次包裝，必須經由 `cmd.exe /C` 呼叫，
//! 不能直接 `Command::new("muse")`。

use chrono::{Local, TimeZone};
use serde::Deserialize;
use std::io::Read;
use std::process::{Command, Stdio};
use std::time::Duration;
use wait_timeout::ChildExt;

/// 抓取一次用量的逾時秒數（熔斷，不卡 UI）。
pub const FETCH_TIMEOUT_SECS: u64 = 15;

/// `muse usage --json` 實測 shape（schemaVersion 1）。
#[derive(Debug, Deserialize)]
struct UsageJson {
    allowance: AllowanceJson,
}

#[derive(Debug, Deserialize)]
struct AllowanceJson {
    tier: String,
    window: BucketJson,
    weekly: BucketJson,
    #[serde(default)]
    #[allow(dead_code)]
    as_of_ms: Option<i64>,
}

#[derive(Debug, Deserialize)]
struct BucketJson {
    #[serde(rename = "usedPercent")]
    used_percent: f64,
    #[serde(rename = "resetsAtMs")]
    resets_at_ms: i64,
}

/// 一次用量快照（UI 與 `--once` 共用）。
#[derive(Debug, Clone)]
pub struct UsageSnapshot {
    pub tier: String,
    pub window_used_percent: u8,
    pub window_resets_at_ms: i64,
    pub weekly_used_percent: u8,
    pub weekly_resets_at_ms: i64,
    /// 本次成功抓取的本地 epoch ms。
    pub fetched_at_ms: i64,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FetchError {
    /// PATH 找不到 muse（通常是沒裝或安裝路徑不在 PATH）。
    MuseNotFound,
    /// 尚未 `muse login`。
    NotLoggedIn,
    /// 其他失敗（網路、逾時、格式不符等），內含人類可讀訊息。
    Failed(String),
}

impl std::fmt::Display for FetchError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            FetchError::MuseNotFound => write!(
                f,
                "找不到 muse 指令（預設路徑 %LOCALAPPDATA%\\Programs\\muse）"
            ),
            FetchError::NotLoggedIn => write!(f, "尚未登入，請先執行 muse login"),
            FetchError::Failed(msg) => write!(f, "{msg}"),
        }
    }
}

pub fn now_ms() -> i64 {
    Local::now().timestamp_millis()
}

/// 執行 `muse usage --json` 並解析為快照。
pub fn fetch_usage() -> Result<UsageSnapshot, FetchError> {
    let mut child = Command::new("cmd")
        .args(["/C", "muse", "usage", "--json"])
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| FetchError::Failed(format!("無法啟動 cmd: {e}")))?;

    let status = child
        .wait_timeout(Duration::from_secs(FETCH_TIMEOUT_SECS))
        .map_err(|e| FetchError::Failed(format!("等待用量結果失敗: {e}")))?
        .ok_or_else(|| {
            let _ = child.kill();
            FetchError::Failed(format!("抓取逾時（>{FETCH_TIMEOUT_SECS}s），已放棄"))
        })?;

    let mut stdout = String::new();
    if let Some(mut out) = child.stdout.take() {
        let _ = out.read_to_string(&mut stdout);
    }
    let mut stderr = String::new();
    if let Some(mut err) = child.stderr.take() {
        let _ = err.read_to_string(&mut stderr);
    }

    if !status.success() {
        if stderr.contains("not logged in") {
            return Err(FetchError::NotLoggedIn);
        }
        if stderr.contains("is not recognized") || stderr.contains("找不到") {
            return Err(FetchError::MuseNotFound);
        }
        let msg = stderr.trim().lines().next().unwrap_or("未知錯誤");
        return Err(FetchError::Failed(format!("muse usage 失敗: {msg}")));
    }

    parse_snapshot(&stdout)
}

/// 解析 `muse usage --json` 的 stdout；獨立出來以便單元測試。
pub fn parse_snapshot(json: &str) -> Result<UsageSnapshot, FetchError> {
    let parsed: UsageJson =
        serde_json::from_str(json).map_err(|e| FetchError::Failed(format!("用量 JSON 無法解析: {e}")))?;

    let window = clamp_percent(parsed.allowance.window.used_percent).ok_or_else(|| {
        FetchError::Failed(format!(
            "window.usedPercent 越界: {}",
            parsed.allowance.window.used_percent
        ))
    })?;
    let weekly = clamp_percent(parsed.allowance.weekly.used_percent).ok_or_else(|| {
        FetchError::Failed(format!(
            "weekly.usedPercent 越界: {}",
            parsed.allowance.weekly.used_percent
        ))
    })?;

    Ok(UsageSnapshot {
        tier: parsed.allowance.tier,
        window_used_percent: window,
        window_resets_at_ms: parsed.allowance.window.resets_at_ms,
        weekly_used_percent: weekly,
        weekly_resets_at_ms: parsed.allowance.weekly.resets_at_ms,
        fetched_at_ms: now_ms(),
    })
}

fn clamp_percent(v: f64) -> Option<u8> {
    if (0.0..=100.0).contains(&v) {
        Some(v.round() as u8)
    } else {
        None
    }
}

/// 「剩餘 Xh Ym」＋本地重置時間，例如 `剩 1h 4m（重置 12/14 03:00）`。
pub fn format_remaining(resets_at_ms: i64, now_ms: i64) -> String {
    let diff = resets_at_ms.saturating_sub(now_ms);
    if diff <= 0 {
        return "即將重置".to_string();
    }
    let total_min = diff / 60_000;
    let days = total_min / 1440;
    let hours = (total_min % 1440) / 60;
    let mins = total_min % 60;
    let rel = if days > 0 {
        format!("{days}d {hours}h")
    } else if hours > 0 {
        format!("{hours}h {mins}m")
    } else {
        format!("{mins}m")
    };
    let local = Local
        .timestamp_millis_opt(resets_at_ms)
        .single()
        .map(|t| t.format("%m/%d %H:%M").to_string())
        .unwrap_or_else(|| "未知時間".to_string());
    format!("剩 {rel}（重置 {local}）")
}

/// `更新於 12/09 10:32:15`。
pub fn format_updated(fetched_at_ms: i64) -> String {
    let local = Local
        .timestamp_millis_opt(fetched_at_ms)
        .single()
        .map(|t| t.format("%m/%d %H:%M:%S").to_string())
        .unwrap_or_else(|| "未知時間".to_string());
    format!("更新於 {local}")
}

/// 快顯視窗與 tooltip 共用的多行摘要。
pub fn format_summary(snap: &UsageSnapshot) -> String {
    let now = now_ms();
    format!(
        "{}\nWindow: {}% 已用・{}\nWeekly: {}% 已用・{}\n{}",
        snap.tier,
        snap.window_used_percent,
        format_remaining(snap.window_resets_at_ms, now),
        snap.weekly_used_percent,
        format_remaining(snap.weekly_resets_at_ms, now),
        format_updated(snap.fetched_at_ms),
    )
}

/// `--once` 用的純文字摘要（英文 key，方便指令碼解析）。
pub fn format_once_text(snap: &UsageSnapshot) -> String {
    format!(
        "Tier: {}\nWindow: {}% used, {}\nWeekly: {}% used, {}\n{}\n",
        snap.tier,
        snap.window_used_percent,
        format_remaining(snap.window_resets_at_ms, now_ms()),
        snap.weekly_used_percent,
        format_remaining(snap.weekly_resets_at_ms, now_ms()),
        format_updated(snap.fetched_at_ms),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const SAMPLE: &str = r#"{"schemaVersion":1,"allowance":{"tier":"Muse Code Power Usage","window":{"usedPercent":24,"resetsAtMs":1796811607000},"weekly":{"usedPercent":52,"resetsAtMs":1797206400000},"asOfMs":1796807743948,"source":"mint"},"reason":null,"hint":null}"#;

    #[test]
    fn parses_real_sample() {
        let s = parse_snapshot(SAMPLE).expect("應解析成功");
        assert_eq!(s.tier, "Muse Code Power Usage");
        assert_eq!(s.window_used_percent, 24);
        assert_eq!(s.window_resets_at_ms, 1796811607000);
        assert_eq!(s.weekly_used_percent, 52);
        assert_eq!(s.weekly_resets_at_ms, 1797206400000);
    }

    #[test]
    fn rejects_out_of_range_percent() {
        let bad = SAMPLE.replace("\"usedPercent\":24", "\"usedPercent\":140");
        assert!(matches!(
            parse_snapshot(&bad),
            Err(FetchError::Failed(_))
        ));
    }

    #[test]
    fn rejects_malformed_json() {
        assert!(matches!(
            parse_snapshot("not json"),
            Err(FetchError::Failed(_))
        ));
    }

    #[test]
    fn rejects_missing_allowance() {
        assert!(matches!(
            parse_snapshot(r#"{"schemaVersion":1}"#),
            Err(FetchError::Failed(_))
        ));
    }

    #[test]
    fn remaining_formats_days_hours_minutes() {
        let now = 1_000_000_000_000i64;
        assert!(format_remaining(now + 4 * 86_400_000 + 14 * 3_600_000, now).starts_with("剩 4d 14h"));
        assert!(format_remaining(now + 64 * 60_000, now).starts_with("剩 1h 4m"));
        assert!(format_remaining(now + 5 * 60_000, now).starts_with("剩 5m"));
        assert_eq!(format_remaining(now - 1, now), "即將重置");
    }

    #[test]
    fn summary_contains_key_fields() {
        let s = parse_snapshot(SAMPLE).unwrap();
        let text = format_summary(&s);
        assert!(text.contains("Muse Code Power Usage"));
        assert!(text.contains("24%"));
        assert!(text.contains("52%"));
    }
}
