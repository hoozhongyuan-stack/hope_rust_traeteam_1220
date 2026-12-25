pub mod mask;
pub mod models;
pub mod pm_link;
pub mod portal;
pub mod query;
pub mod service;
pub mod state;

use std::str::FromStr;

use bigdecimal::{BigDecimal, RoundingMode};
use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult};
use serde_json::Value;

/// 合同/变更/模板等业务编号：前缀-北京时间日期-8 位随机（与 B2 编号规则一致）。
pub fn new_code(prefix: &str, now: DateTime<Utc>) -> String {
    hope_crm::new_code(prefix, now)
}

/// 按签约主体取合同号：HT-<主体短码>-<北京时间日期>-<6 位随机>（唯一索引兜底冲突）。
pub fn contract_no(entity_code: &str, now: DateTime<Utc>) -> String {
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
        "HT-{short}-{}-{}",
        beijing.format("%Y%m%d"),
        rand[..6].to_ascii_uppercase()
    )
}

pub fn round2(v: &BigDecimal) -> BigDecimal {
    v.with_scale_round(2, RoundingMode::HalfUp)
}

pub fn money(v: &BigDecimal) -> String {
    format!("{:.2}", round2(v))
}

pub fn decimal_text(v: &BigDecimal) -> String {
    v.normalized().to_string()
}

/// 非负十进制数值（金额/数量/比例/税率），整数位上限防溢出。
pub fn parse_decimal(field: &str, raw: &str, max_int_digits: usize) -> AppResult<BigDecimal> {
    parse_signed_decimal(field, raw, max_int_digits, false)
}

/// 允许负数的十进制（变更差额：增补为正、减免为负）。
pub fn parse_signed_decimal(
    field: &str,
    raw: &str,
    max_int_digits: usize,
    allow_negative: bool,
) -> AppResult<BigDecimal> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::invalid_field(field, "金额/数值不能为空"));
    }
    let d = BigDecimal::from_str(trimmed)
        .map_err(|_| ApiError::invalid_field(field, "十进制数值格式非法"))?;
    if d < 0 && !allow_negative {
        return Err(ApiError::invalid_field(field, "不得为负数"));
    }
    let digits = trimmed.trim_start_matches('-');
    let int_part = digits
        .split('.')
        .next()
        .unwrap_or("0")
        .trim_start_matches('0');
    if int_part.len() > max_int_digits {
        return Err(ApiError::invalid_field(field, "整数位超限"));
    }
    Ok(d)
}

/// 按比例分摊（比例合计须为 100%），分位尾差计入末期（02 正式需求 §1.2、SRS §19.1）。
pub fn split_by_ratio(total: &BigDecimal, ratios: &[BigDecimal]) -> AppResult<Vec<BigDecimal>> {
    if ratios.is_empty() {
        return Err(ApiError::invalid_field("ratios", "比例不能为空"));
    }
    let hundred = BigDecimal::from(100);
    let sum: BigDecimal = ratios
        .iter()
        .cloned()
        .fold(BigDecimal::from(0), |a, b| a + b);
    if sum != hundred {
        return Err(ApiError::invalid_field("ratios", "比例合计须为 100%"));
    }
    let mut out = Vec::with_capacity(ratios.len());
    let mut allocated = BigDecimal::from(0);
    for (idx, r) in ratios.iter().enumerate() {
        let share = if idx + 1 == ratios.len() {
            round2(&(total.clone() - allocated.clone()))
        } else {
            let v = round2(&(total.clone() * r.clone() / hundred.clone()));
            allocated += v.clone();
            v
        };
        out.push(share);
    }
    Ok(out)
}

pub fn redacted_value(value: &Value) -> Value {
    let mut cloned = value.clone();
    hope_core::redact::redact_json(&mut cloned);
    cloned
}

pub fn require_text(field: &str, value: &str, min: usize, max: usize) -> AppResult<()> {
    let len = value.trim().chars().count();
    if len < min || len > max {
        return Err(ApiError::invalid_field(
            field,
            format!("长度需在 {min}..={max} 字符之间"),
        ));
    }
    Ok(())
}

/// 归一化签署方：甲方=seller，乙方=buyer（其余拒绝）。
pub fn normalize_side(raw: &str) -> AppResult<&'static str> {
    match raw.trim() {
        "seller" | "party_a" | "甲方" => Ok("seller"),
        "buyer" | "party_b" | "乙方" => Ok("buyer"),
        _ => Err(ApiError::invalid_field("side", "签署方须为甲方或乙方")),
    }
}

/// 平台开通的签署方式：首期仅线下签署件归档；电子签约独立启用（SRS §19.3）。
pub fn validate_channel(raw: &str) -> AppResult<&'static str> {
    match raw.trim() {
        "offline" | "paper" | "线下" => Ok("offline"),
        _ => Err(ApiError::state_conflict(
            "03_004_SIGNATURE",
            "电子签约未启用，仅支持线下签署件归档",
        )),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_by_ratio_matches_section_19_1_installments() {
        let total = BigDecimal::from_str("100000.00").unwrap();
        let ratios: Vec<BigDecimal> = ["50", "30", "15", "5"]
            .iter()
            .map(|s| BigDecimal::from_str(s).unwrap())
            .collect();
        let parts = split_by_ratio(&total, &ratios).unwrap();
        let texts: Vec<String> = parts.iter().map(money).collect();
        assert_eq!(texts, vec!["50000.00", "30000.00", "15000.00", "5000.00"]);
        let sum: BigDecimal = parts
            .iter()
            .cloned()
            .fold(BigDecimal::from(0), |a, b| a + b);
        assert_eq!(money(&sum), "100000.00");
    }

    #[test]
    fn split_by_ratio_puts_rounding_tail_on_last_installment() {
        let total = BigDecimal::from_str("100.00").unwrap();
        let ratios: Vec<BigDecimal> = ["33.33", "33.33", "33.34"]
            .iter()
            .map(|s| BigDecimal::from_str(s).unwrap())
            .collect();
        let parts = split_by_ratio(&total, &ratios).unwrap();
        let sum: BigDecimal = parts
            .iter()
            .cloned()
            .fold(BigDecimal::from(0), |a, b| a + b);
        assert_eq!(money(&sum), "100.00");
        assert_eq!(money(&parts[0]), "33.33");
        assert_eq!(money(&parts[2]), "33.34");
        let bad = split_by_ratio(&total, &[BigDecimal::from(50)]);
        assert!(bad.is_err());
    }

    #[test]
    fn contract_no_is_entity_scoped_and_dated_in_beijing() {
        let now = DateTime::parse_from_rfc3339("2026-12-31T20:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let no = contract_no("E-01", now);
        assert!(no.starts_with("HT-E01-20270101-"), "{no}");
        assert!(no.len() <= 64);
    }

    #[test]
    fn channel_and_side_are_restricted() {
        assert_eq!(normalize_side("甲方").unwrap(), "seller");
        assert_eq!(normalize_side("buyer").unwrap(), "buyer");
        assert!(normalize_side("丙方").is_err());
        assert_eq!(validate_channel("offline").unwrap(), "offline");
        assert!(validate_channel("electronic").is_err());
    }
}
