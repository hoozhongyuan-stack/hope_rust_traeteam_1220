//! 合同资源（`ct_*`）与客户门户（customer）响应的字段级裁剪：
//! 1) 执行规则 `field_modes`（任意顶层字段与 `parties.<子字段>`：full 明文 / masked 掩码 / hidden 移除）；
//! 2) 通用敏感键（地址、银行、开票、证件、联系方式等）默认掩码，显式 full 才明文；
//! 3) 合同个人字段（签署人 `signer`/`signers`、`parties.signers`、事件 `facts.signer`）默认掩码，
//!    显式配置 `full` 才返回明文（02 正式需求 §1.2：内部成本、底价、提成和审批意见不得出现在客户版本中）。

use hope_core::{FieldModes, field_mode};
use serde_json::Value;

fn mask_name(s: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    match chars.len() {
        0 => "***".to_string(),
        1 => "**".to_string(),
        _ => format!("{}**", chars[0]),
    }
}

/// 金额/数量/税额/比例等数值类字段（PRODUCT 6.8.4 C-M01：屏蔽值不显示位数，统一输出 `***`）。
fn is_amount_key(k: &str) -> bool {
    const KEYS: &[&str] = &[
        "amount", "price", "tax", "delta", "discount", "qty", "quantity", "rate", "ratio",
        "balance", "fee", "total", "subtotal", "money", "cent",
    ];
    KEYS.iter().any(|x| k.contains(x))
}

fn looks_numeric(s: &str) -> bool {
    let t = s.trim();
    if t.is_empty() {
        return false;
    }
    let t = t.strip_prefix('-').unwrap_or(t);
    let mut dot = false;
    let mut digit = false;
    for c in t.chars() {
        if c.is_ascii_digit() {
            digit = true;
        } else if c == '.' && !dot {
            dot = true;
        } else {
            return false;
        }
    }
    digit
}

fn mask_text(key: &str, s: &str) -> String {
    let k = key.to_ascii_lowercase();
    if k.contains("email") {
        return hope_core::redact::mask_email(s);
    }
    if k.contains("phone") || k.contains("mobile") || k.contains("landline") {
        return hope_core::redact::mask_phone(s);
    }
    if k.contains("bank_account") {
        return hope_core::redact::mask_bank_account(s);
    }
    if k.contains("legal_no")
        || k.contains("card_no")
        || k.contains("id_card")
        || k.contains("id_number")
        || k.contains("tax_no")
    {
        return hope_core::redact::mask_id_card(s);
    }
    // C-M01：金额/数量/税额等数值类字段与数值串掩码为固定 `***`，不暴露位数
    if is_amount_key(&k) || looks_numeric(s) {
        return "***".to_string();
    }
    if k.contains("signer")
        || k.contains("name")
        || k.contains("seller")
        || k.contains("buyer")
        || k.contains("title")
    {
        return mask_name(s);
    }
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= 2 {
        return "***".to_string();
    }
    format!("{}***{}", chars[0], chars[chars.len() - 1])
}

/// 字段值掩码：字符串按字段语义掩码；数字/布尔以 `***` 代替（不以数值形式泄露）；
/// 数组逐项掩码；对象逐键掩码（对象整体 masked 时不保留明文子项）。
fn mask_value(key: &str, value: &Value) -> Value {
    match value {
        Value::Null => Value::Null,
        Value::String(s) => Value::String(mask_text(key, s)),
        Value::Bool(_) | Value::Number(_) => Value::String("***".to_string()),
        Value::Array(items) => Value::Array(items.iter().map(|i| mask_value(key, i)).collect()),
        Value::Object(map) => {
            let mut out = serde_json::Map::new();
            for (k, v) in map {
                out.insert(k.clone(), mask_value(k, v));
            }
            Value::Object(out)
        }
    }
}

fn default_mask_recursive(value: &mut Value, fields: &FieldModes, parent: Option<&str>) {
    match value {
        Value::Object(map) => {
            for (k, v) in map.iter_mut() {
                let lower = k.to_ascii_lowercase();
                if parent == Some("parties") {
                    // 父对象已有显式策略时，显式步骤已处理（full 保留 / masked 已掩码 / hidden 已移除）
                    if field_mode(fields, "parties").is_some() {
                        continue;
                    }
                    let full_key = format!("parties.{k}");
                    if field_mode(fields, &full_key).is_some() || field_mode(fields, k).is_some() {
                        continue;
                    }
                    if lower == "signer" || lower == "signers" {
                        *v = mask_value(k, v);
                    }
                    continue;
                }
                if lower == "signer" || lower == "signers" {
                    if field_mode(fields, k).is_none() {
                        *v = mask_value(k, v);
                    }
                    continue;
                }
                if lower == "parties" {
                    default_mask_recursive(v, fields, Some("parties"));
                    continue;
                }
                default_mask_recursive(v, fields, None);
            }
        }
        Value::Array(items) => {
            for item in items {
                default_mask_recursive(item, fields, parent);
            }
        }
        _ => {}
    }
}

/// 对合同资源响应执行字段级裁剪与默认掩码（列表、详情、门户共用）。
pub fn apply_ct_field_modes(value: &mut Value, fields: &FieldModes) {
    // 1) 显式字段策略：顶层任意字段 + parties.<子字段>
    if let Some(map) = value.as_object_mut() {
        let keys: Vec<String> = map.keys().cloned().collect();
        for key in keys {
            let Some(mode) = field_mode(fields, &key) else {
                continue;
            };
            match mode {
                "full" => {}
                "hidden" => {
                    map.remove(&key);
                }
                _ => {
                    if let Some(v) = map.get(&key) {
                        let masked = mask_value(&key, v);
                        map.insert(key, masked);
                    }
                }
            }
        }
        if let Some(parties) = map.get_mut("parties").and_then(|v| v.as_object_mut()) {
            let subkeys: Vec<String> = parties.keys().cloned().collect();
            for k in subkeys {
                let full_key = format!("parties.{k}");
                let mode = field_mode(fields, &full_key).or_else(|| field_mode(fields, &k));
                match mode {
                    Some("full") => {}
                    Some("hidden") => {
                        parties.remove(&k);
                    }
                    Some(_) => {
                        if let Some(v) = parties.get(&k) {
                            let masked = mask_value(&k, v);
                            parties.insert(k, masked);
                        }
                    }
                    None => {}
                }
            }
        }
    }
    // 2) 通用敏感键（地址/银行/开票/证件/联系方式等）默认掩码，显式 full 才明文
    hope_core::apply_field_modes(value, fields);
    // 3) 合同个人字段默认掩码：签署人姓名（signer / signers / parties.signers / facts.signer）
    default_mask_recursive(value, fields, None);
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn fields(pairs: &[(&str, &str)]) -> FieldModes {
        FieldModes {
            fields: pairs.iter().map(|(f, _)| f.to_string()).collect(),
            modes: pairs.iter().map(|(_, m)| m.to_string()).collect(),
        }
    }

    #[test]
    fn default_masks_signer_and_parties_signers() {
        let mut v = json!({
            "id": "x",
            "title": "合同标题",
            "parties": {"seller": "本方", "buyer": "客户", "signers": ["张三", "李四"], "address": "北京市海淀区1号"},
            "facts": {"signer": "王五"}
        });
        apply_ct_field_modes(&mut v, &FieldModes::default());
        assert_eq!(v["parties"]["signers"][0], "张**");
        assert_eq!(v["parties"]["signers"][1], "李**");
        assert_eq!(v["parties"]["seller"], "本方");
        assert_eq!(v["facts"]["signer"], "王**");
        assert!(v["parties"]["address"].as_str().unwrap().contains('*'));
        assert_eq!(v["title"], "合同标题");
    }

    #[test]
    fn explicit_modes_full_masked_hidden() {
        let f = fields(&[
            ("signer", "full"),
            ("title", "hidden"),
            ("fixed_amount", "masked"),
            ("parties.buyer", "hidden"),
        ]);
        let mut v = json!({
            "title": "合同标题",
            "fixed_amount": "100000.00",
            "signer": "张三",
            "parties": {"seller": "本方", "buyer": "客户"}
        });
        apply_ct_field_modes(&mut v, &f);
        assert!(v.get("title").is_none());
        assert_eq!(v["signer"], "张三");
        assert_eq!(v["fixed_amount"], "***");
        assert!(v["parties"].get("buyer").is_none());
        assert_eq!(v["parties"]["seller"], "本方");
    }

    #[test]
    fn parties_full_reveals_signers() {
        let f = fields(&[("parties", "full")]);
        let mut v = json!({"parties": {"signers": ["张三"], "address": "北京市海淀区1号"}});
        apply_ct_field_modes(&mut v, &f);
        assert_eq!(v["parties"]["signers"][0], "张三");
        // 地址仍按通用敏感键默认掩码
        assert!(v["parties"]["address"].as_str().unwrap().contains('*'));
    }
}
