pub mod models;
pub mod portal;
pub mod query;
pub mod service;
pub mod state;

use chrono::{DateTime, Utc};

pub use hope_contract as contract_link;

/// 项目号：PM-<主体短码>-<北京时间日期>-<6 位随机>（唯一索引兜底冲突）。
pub fn project_no(entity_code: &str, now: DateTime<Utc>) -> String {
    let beijing = now + chrono::Duration::hours(8);
    let short: String = entity_code
        .chars()
        .filter(|c| c.is_ascii_alphanumeric())
        .take(12)
        .collect();
    let short = if short.is_empty() {
        "E".to_string()
    } else {
        short
    };
    let rand = uuid::Uuid::new_v4().simple().to_string();
    format!(
        "PM-{short}-{}-{}",
        beijing.format("%Y%m%d"),
        rand[..6].to_ascii_uppercase()
    )
}

pub fn today_beijing(now: DateTime<Utc>) -> chrono::NaiveDate {
    (now + chrono::Duration::hours(8)).date_naive()
}

pub fn new_pm_code(prefix: &str, now: DateTime<Utc>) -> String {
    hope_contract::new_code(prefix, now)
}

pub fn money(v: &bigdecimal::BigDecimal) -> String {
    hope_contract::money(v)
}

pub fn parse_decimal(
    field: &str,
    raw: &str,
    max_int_digits: usize,
) -> hope_core::AppResult<bigdecimal::BigDecimal> {
    hope_contract::parse_decimal(field, raw, max_int_digits)
}

pub fn parse_signed_decimal(
    field: &str,
    raw: &str,
    max_int_digits: usize,
    allow_negative: bool,
) -> hope_core::AppResult<bigdecimal::BigDecimal> {
    hope_contract::parse_signed_decimal(field, raw, max_int_digits, allow_negative)
}

pub fn require_text(field: &str, value: &str, min: usize, max: usize) -> hope_core::AppResult<()> {
    hope_contract::require_text(field, value, min, max)
}

pub fn redacted_value(value: &serde_json::Value) -> serde_json::Value {
    hope_contract::redacted_value(value)
}

/// 阻断类严重度受控枚举（P0-3 A）：显式映射哪些值阻断，不再按任意子串猜测。
pub const BLOCKING_SEVERITIES: &[&str] = &[
    "blocker", "block", "critical", "fatal", "stop", "p0", "阻断", "致命", "严重",
];

/// 非阻断类严重度受控枚举；保留既有测试与前端中文标签映射，禁止自由输入未知值。
pub const NON_BLOCKING_SEVERITIES: &[&str] = &[
    "high", "major", "medium", "normal", "low", "minor", "info", "高", "中", "低", "一般", "提示",
];

/// 严重度是否属于受控枚举（创建风险/缺陷时校验，未知值拒绝）。
pub fn severity_allowed(severity: &str) -> bool {
    let s = severity.trim().to_ascii_lowercase();
    BLOCKING_SEVERITIES
        .iter()
        .chain(NON_BLOCKING_SEVERITIES.iter())
        .any(|v| s == *v)
}

/// 阻断类严重度判定（缺陷等级/风险等级）：未关闭阻断项禁止上线或通过对应验收（02 正式需求 §2.2–2.4）。
pub fn is_blocking(severity: &str) -> bool {
    let s = severity.trim().to_ascii_lowercase();
    BLOCKING_SEVERITIES.iter().any(|v| s == *v)
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn project_no_is_entity_scoped_beijing_dated() {
        let now = Utc.with_ymd_and_hms(2026, 12, 31, 20, 0, 0).unwrap();
        let no = project_no("E-01", now);
        assert!(no.starts_with("PM-E01-20270101-"), "{no}");
        assert!(no.len() <= 64);
    }

    #[test]
    fn blocking_severity_detection() {
        assert!(is_blocking("blocker"));
        assert!(is_blocking("阻断"));
        assert!(is_blocking("P0"));
        assert!(!is_blocking("minor"));
        assert!(!is_blocking("一般"));
        // `high`/`高` 沿用既有非阻断口径，受控枚举显式列出以免任意子串误伤
        assert!(!is_blocking("high"));
        assert!(!is_blocking("高"));
        assert!(severity_allowed("high"));
        assert!(severity_allowed("中"));
        assert!(severity_allowed("阻断"));
        assert!(severity_allowed("critical"));
        assert!(!severity_allowed("random-level"));
        assert!(!severity_allowed("test-critical-ish"));
    }
}
