//! B4 财务批次（模块 06）：S1 应收与收款核销。
//!
//! 依据 docs/PRODUCT.md §11（B4M6-01～60，S1 覆盖 UI-06-01～06 / B4M6-01～26）与
//! docs/requirements/数据库详细设计-V1.0.md 06.01～06.25、API接口详细设计-V1.0.md API-06-001～009/021～030/040～053/064/065～078/089。
//! 金额一律 BigDecimal/NUMERIC(20,2)，接口以十进制字符串传输，四舍五入到分（HalfUp）。

pub mod files;
pub mod invoice;
pub mod models;
pub mod ops;
pub mod portal;
pub mod query;
pub mod refund;
pub mod service;
pub mod state;
pub mod statement;
pub mod worker;

use std::str::FromStr;

use bigdecimal::{BigDecimal, RoundingMode};
use chrono::{DateTime, FixedOffset, NaiveDate, TimeZone, Utc};
use hope_core::{ApiError, AppResult};
use serde_json::Value;

pub use hope_contract::{money, round2};

/// 北京时间日期（UTC+8）。
pub fn today_beijing(now: DateTime<Utc>) -> NaiveDate {
    let offset = FixedOffset::east_opt(8 * 3600).expect("beijing offset");
    now.with_timezone(&offset).date_naive()
}

pub fn beijing_date(now: DateTime<Utc>) -> String {
    today_beijing(now).format("%Y-%m-%d").to_string()
}

pub fn beijing_end_of_day(date: NaiveDate) -> DateTime<Utc> {
    let offset = FixedOffset::east_opt(8 * 3600).expect("beijing offset");
    offset
        .from_local_datetime(&date.and_hms_opt(23, 59, 59).expect("valid time"))
        .single()
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(Utc::now)
}

pub fn beijing_start_of_day(date: NaiveDate) -> DateTime<Utc> {
    let offset = FixedOffset::east_opt(8 * 3600).expect("beijing offset");
    offset
        .from_local_datetime(&date.and_hms_opt(0, 0, 0).expect("valid time"))
        .single()
        .map(|d| d.with_timezone(&Utc))
        .unwrap_or_else(Utc::now)
}

/// 业务编号：前缀-北京日期-8 位随机（与 B2/B3 规则一致）。
pub fn new_no(prefix: &str, now: DateTime<Utc>) -> String {
    hope_contract::new_code(prefix, now)
}

/// 解析金额文本：最多 2 位小数，范围与正负由参数控制；返回四舍五入到分的 BigDecimal。
pub fn parse_money(
    field: &str,
    raw: &Value,
    allow_negative: bool,
    allow_zero: bool,
) -> AppResult<BigDecimal> {
    let text = value_text(field, raw)?;
    parse_money_text(field, &text, allow_negative, allow_zero)
}

pub fn value_text(field: &str, raw: &Value) -> AppResult<String> {
    match raw {
        Value::String(s) => Ok(s.trim().to_string()),
        Value::Number(n) => Ok(n.to_string()),
        Value::Null => Err(ApiError::invalid_field(field, "必填")),
        _ => Err(ApiError::invalid_field(field, "应为文本或数值")),
    }
}

pub fn parse_money_text(
    field: &str,
    raw: &str,
    allow_negative: bool,
    allow_zero: bool,
) -> AppResult<BigDecimal> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(ApiError::invalid_field(field, "金额不能为空"));
    }
    let body = trimmed.strip_prefix('-').unwrap_or(trimmed);
    let body = body.strip_prefix('+').unwrap_or(body);
    if body.is_empty() || !body.chars().next().is_some_and(|c| c.is_ascii_digit()) {
        return Err(ApiError::invalid_field(field, "金额格式非法"));
    }
    let mut parts = body.split('.');
    let int_part = parts.next().unwrap_or("");
    let frac_part = parts.next();
    if parts.next().is_some() {
        return Err(ApiError::invalid_field(field, "金额格式非法"));
    }
    if !int_part.chars().all(|c| c.is_ascii_digit()) {
        return Err(ApiError::invalid_field(field, "金额格式非法"));
    }
    if let Some(frac) = frac_part {
        if frac.is_empty() || !frac.chars().all(|c| c.is_ascii_digit()) {
            return Err(ApiError::invalid_field(field, "金额格式非法"));
        }
        if frac.len() > 2 {
            return Err(ApiError::invalid_field(field, "金额最多 2 位小数"));
        }
    }
    let int_trim = int_part.trim_start_matches('0');
    if int_trim.len() > 18 {
        return Err(ApiError::invalid_field(field, "金额整数位超限"));
    }
    let d = BigDecimal::from_str(trimmed)
        .map_err(|_| ApiError::invalid_field(field, "金额格式非法"))?;
    if d < 0 && !allow_negative {
        return Err(ApiError::invalid_field(field, "不得为负数"));
    }
    if d == 0 && !allow_zero {
        return Err(ApiError::invalid_field(field, "须大于 0"));
    }
    Ok(d.with_scale_round(2, RoundingMode::HalfUp))
}

/// 解析十进制数量/单价（最多 6 位小数，>0）。
pub fn parse_decimal6(field: &str, raw: &Value, max_frac: usize) -> AppResult<BigDecimal> {
    let text = value_text(field, raw)?;
    let trimmed = text.trim();
    if trimmed.is_empty() {
        return Err(ApiError::invalid_field(field, "数值不能为空"));
    }
    if let Some(frac) = trimmed.split('.').nth(1)
        && frac.len() > max_frac
    {
        return Err(ApiError::invalid_field(
            field,
            format!("最多 {max_frac} 位小数"),
        ));
    }
    let d = BigDecimal::from_str(trimmed)
        .map_err(|_| ApiError::invalid_field(field, "十进制数值格式非法"))?;
    if d <= 0 {
        return Err(ApiError::invalid_field(field, "须大于 0"));
    }
    let int_len = trimmed
        .split('.')
        .next()
        .unwrap_or("")
        .trim_start_matches('0')
        .len();
    if int_len > 12 {
        return Err(ApiError::invalid_field(field, "整数位超限"));
    }
    Ok(d)
}

pub fn parse_date(field: &str, raw: &str) -> AppResult<NaiveDate> {
    NaiveDate::parse_from_str(raw.trim(), "%Y-%m-%d")
        .map_err(|_| ApiError::invalid_field(field, "日期格式应为 YYYY-MM-DD"))
}

pub fn parse_dt(field: &str, raw: &str) -> AppResult<DateTime<Utc>> {
    DateTime::parse_from_rfc3339(raw.trim())
        .map(|d| d.with_timezone(&Utc))
        .map_err(|_| ApiError::invalid_field(field, "时间应为 RFC3339"))
}

/// 有符号金额字符串（负数保留符号，两位小数）。
pub fn signed_money(v: &BigDecimal) -> String {
    format!("{:.2}", round2(v))
}

pub fn money_opt(v: &Option<BigDecimal>) -> Option<String> {
    v.as_ref().map(money)
}

pub fn qty6(v: &BigDecimal) -> String {
    format!("{:.6}", v)
}

/// 校验 ready 且归属当前账号的受控文件（防引用他人私有文件）。
pub async fn ensure_owned_ready_file(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    file_id: uuid::Uuid,
    account_id: uuid::Uuid,
    field: &str,
    code: &str,
) -> AppResult<()> {
    let row: Option<(String, Option<uuid::Uuid>)> =
        sqlx::query_as("SELECT status, owner_id FROM sys_file WHERE id = $1")
            .bind(file_id)
            .fetch_optional(&mut **tx)
            .await
            .map_err(ApiError::internal)?;
    let Some((status, owner)) = row else {
        return Err(ApiError::new(422, code, "凭据文件不存在或不可用"));
    };
    if status != "ready" || owner != Some(account_id) {
        return Err(ApiError::new(422, code, "凭据文件不可用或未授权"));
    }
    let _ = field;
    Ok(())
}

/// 解析 `evidence_ids` 列表：逐个校验 ready 且本人文件，返回首个作为 evidence_id。
pub async fn validate_evidence_ids(
    tx: &mut sqlx::Transaction<'_, sqlx::Postgres>,
    ids: &[uuid::Uuid],
    account_id: uuid::Uuid,
    code: &str,
) -> AppResult<Option<uuid::Uuid>> {
    if ids.len() > 20 {
        return Err(ApiError::invalid_field("evidence_ids", "凭据数量过多"));
    }
    for id in ids {
        ensure_owned_ready_file(tx, *id, account_id, "evidence_ids", code).await?;
    }
    Ok(ids.first().copied())
}
