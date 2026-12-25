pub mod cms;
pub mod crm;
pub mod files;
pub mod models;
pub mod ops;
pub mod public;

use chrono::{DateTime, Utc};
use hope_core::{ApiError, AppResult};
use serde_json::Value;
use uuid::Uuid;

/// 业务编号：前缀-北京时间日期-8 位随机（B2 最小实现，后续可切换 sys_number_rule）。
pub fn new_code(prefix: &str, now: DateTime<Utc>) -> String {
    let beijing = now + chrono::Duration::hours(8);
    let rand = Uuid::new_v4().simple().to_string();
    format!(
        "{prefix}-{}-{}",
        beijing.format("%Y%m%d"),
        rand[..8].to_ascii_uppercase()
    )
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

/// 装修/富文本安全边界：禁止可执行脚本与事件处理器（AGENTS.md §8）。
pub fn scan_no_script(value: &Value) -> AppResult<()> {
    match value {
        Value::Object(map) => {
            for (k, v) in map {
                let lower_k = k.to_ascii_lowercase();
                if lower_k.starts_with("on") && lower_k.len() > 2 {
                    return Err(ApiError::state_conflict(
                        "SCRIPT_FORBIDDEN",
                        "禁止事件处理器属性",
                    ));
                }
                scan_no_script(v)?;
            }
            Ok(())
        }
        Value::Array(items) => {
            for item in items {
                scan_no_script(item)?;
            }
            Ok(())
        }
        Value::String(s) => {
            let lower = s.to_ascii_lowercase();
            if lower.contains("<script")
                || lower.contains("javascript:")
                || lower.contains("vbscript:")
                || lower.contains("<iframe")
                || lower.contains(" onerror=")
                || lower.contains(" onload=")
            {
                return Err(ApiError::state_conflict(
                    "SCRIPT_FORBIDDEN",
                    "禁止可执行脚本内容",
                ));
            }
            Ok(())
        }
        _ => Ok(()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn script_content_is_rejected() {
        let v = json!([{"component": "rich_text", "revision": 1, "props": {"html": "<script>alert(1)</script>"}}]);
        assert!(scan_no_script(&v).is_err());
        let v2 = json!({"blocks": [{"props": {"text": "安全正文", "onclick": "x"}}]});
        assert!(scan_no_script(&v2).is_err());
        let ok = json!({"blocks": [{"props": {"text": "普通正文"}}]});
        assert!(scan_no_script(&ok).is_ok());
    }

    #[test]
    fn business_code_is_prefixed_and_dated_in_beijing() {
        let now = chrono::DateTime::parse_from_rfc3339("2026-12-31T20:00:00Z")
            .unwrap()
            .with_timezone(&Utc);
        let code = new_code("L", now);
        assert!(code.starts_with("L-20270101-"));
        assert_eq!(code.len(), 19);
    }
}
