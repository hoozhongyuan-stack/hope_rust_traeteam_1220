pub mod defs;
pub mod models;
pub mod ops;
pub mod portal;
pub mod query;
pub mod service;
pub mod sla;
pub mod state;
pub mod worker;

use chrono::{DateTime, Utc};

pub use hope_contract as contract_link;

/// 工单号：GD-<北京时间日期>-<6 位随机>（唯一索引兜底冲突）。
pub fn ticket_no(now: DateTime<Utc>) -> String {
    let beijing = now + chrono::Duration::hours(8);
    let rand = uuid::Uuid::new_v4().simple().to_string();
    format!(
        "GD-{}-{}",
        beijing.format("%Y%m%d"),
        rand[..6].to_ascii_uppercase()
    )
}

pub fn redacted_value(value: &serde_json::Value) -> serde_json::Value {
    hope_contract::redacted_value(value)
}

pub fn money(v: &bigdecimal::BigDecimal) -> String {
    hope_contract::money(v)
}

pub fn parse_money(field: &str, raw: &str) -> hope_core::AppResult<bigdecimal::BigDecimal> {
    let v = hope_contract::parse_decimal(field, raw, 18)?;
    if let Some(frac) = raw.trim().split('.').nth(1)
        && frac.trim_end_matches('0').len() > 2
    {
        return Err(hope_core::ApiError::invalid_field(
            field,
            "金额最多两位小数",
        ));
    }
    Ok(v)
}

pub fn require_text(field: &str, value: &str, min: usize, max: usize) -> hope_core::AppResult<()> {
    hope_contract::require_text(field, value, min, max)
}

pub fn is_blocking(severity: &str) -> bool {
    let s = severity.trim().to_ascii_lowercase();
    s.contains("block")
        || s.contains("critical")
        || s.contains("fatal")
        || s.contains("stop")
        || s.contains("阻断")
        || s.contains("致命")
        || s.contains("严重")
        || s.contains("p0")
}

/// CT-13：描述禁止夹带凭据（账号密码/密钥/令牌等）。命中即拒绝入库。
pub fn contains_credential(text: &str) -> bool {
    let lower = text.to_ascii_lowercase();
    const PATTERNS: &[&str] = &[
        "password=",
        "password:",
        "passwd=",
        "pwd=",
        "secret=",
        "secret:",
        "token=",
        "api_key=",
        "apikey=",
        "private_key",
        "begin private key",
        "begin rsa private key",
        "账号密码",
        "登录密码",
        "密码是",
        "密码：",
        "密码:",
        "密钥是",
        "密钥：",
        "密钥:",
        "accesskeyid",
        "access key secret",
    ];
    PATTERNS.iter().any(|p| lower.contains(p))
}

/// 审计/日志文本脱敏兜底（不改变业务存储原文）。
pub fn redact_text(text: &str) -> String {
    let mut out = text.to_string();
    for key in ["password", "passwd", "secret", "token", "api_key", "apikey"] {
        if let Some(pos) = out.to_ascii_lowercase().find(&format!("{key}=")) {
            let start = pos + key.len() + 1;
            let end = out[start..]
                .find(|c: char| c.is_whitespace() || c == '&' || c == ',' || c == ';')
                .map(|i| start + i)
                .unwrap_or(out.len());
            if end > start {
                out.replace_range(start..end, "[REDACTED]");
            }
        }
    }
    out
}

/// 提取简要脱敏描述（用于转商机/审计）。
pub fn sanitize_summary(text: &str, max_chars: usize) -> String {
    let mut s: String = redact_text(text).chars().take(max_chars).collect();
    if s.is_empty() {
        s = "（空）".to_string();
    }
    s
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::TimeZone;

    #[test]
    fn ticket_no_uses_beijing_date() {
        let now = Utc.with_ymd_and_hms(2026, 12, 31, 20, 0, 0).unwrap();
        let no = ticket_no(now);
        assert!(no.starts_with("GD-20270101-"), "{no}");
        assert!(no.len() <= 48);
    }

    #[test]
    fn credential_detection() {
        assert!(contains_credential("我的 password=abc 登录不上"));
        assert!(contains_credential("管理员密码是 123456"));
        assert!(!contains_credential("页面打不开，提示 502"));
    }

    #[test]
    fn money_parse_limits_scale() {
        assert!(parse_money("amount", "12.30").is_ok());
        assert!(parse_money("amount", "12.345").is_err());
        assert!(parse_money("amount", "-1").is_err());
    }
}
