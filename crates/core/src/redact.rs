use std::io::{self, Write};

use serde_json::Value;

/// 敏感字段名（小写匹配）：命中后值一律掩码或替换，禁止进入日志/审计/错误响应。
pub fn is_sensitive_key(key: &str) -> bool {
    let k = key.to_ascii_lowercase();
    const SENSITIVE: &[&str] = &[
        "password",
        "passwd",
        "pwd",
        "secret",
        "token",
        "cookie",
        "authorization",
        "api_key",
        "apikey",
        "private_key",
        "credential",
        "pwd_hash",
        "token_hash",
        "digest",
        "id_card",
        "id_number",
        "legal_no",
        "tax_no",
        "billing",
        "bank_account",
        "card_no",
        "phone",
        "mobile",
        "email",
        "contact",
        // B3-QA-06：签署人姓名属个人敏感字段，审计/日志统一掩码，禁止明文落库
        "signer",
    ];
    SENSITIVE.iter().any(|s| k.contains(s))
}

fn mask_keep_ends(s: &str, keep_head: usize, keep_tail: usize, star: &str) -> String {
    let chars: Vec<char> = s.chars().collect();
    if chars.len() <= keep_head + keep_tail {
        return "***".to_string();
    }
    let head: String = chars[..keep_head].iter().collect();
    let tail: String = chars[chars.len() - keep_tail..].iter().collect();
    format!("{head}{star}{tail}")
}

pub fn mask_email(s: &str) -> String {
    match s.split_once('@') {
        Some((local, domain)) if !local.is_empty() => {
            let first: String = local.chars().take(1).collect();
            format!("{first}***@{domain}")
        }
        _ => "***".to_string(),
    }
}

pub fn mask_phone(s: &str) -> String {
    mask_keep_ends(s, 3, 4, "****")
}

pub fn mask_id_card(s: &str) -> String {
    mask_keep_ends(s, 4, 4, "**********")
}

pub fn mask_bank_account(s: &str) -> String {
    mask_keep_ends(s, 4, 4, "********")
}

pub fn redact_value_for_key(key: &str, value: &Value) -> Value {
    let k = key.to_ascii_lowercase();
    match value {
        Value::String(s) => {
            let masked = if k.contains("email") {
                mask_email(s)
            } else if k.contains("phone") || k.contains("mobile") {
                mask_phone(s)
            } else if k.contains("id_card")
                || k.contains("id_number")
                || k.contains("legal_no")
                || k.contains("tax_no")
            {
                mask_id_card(s)
            } else if k.contains("bank_account") || k.contains("card_no") {
                mask_bank_account(s)
            } else if k.contains("signer") {
                mask_keep_ends(s, 1, 0, "**")
            } else {
                "[REDACTED]".to_string()
            };
            Value::String(masked)
        }
        Value::Null => Value::Null,
        _ => Value::String("[REDACTED]".to_string()),
    }
}

/// 递归脱敏 JSON 值；命中敏感键时掩码，其余字段中的文本模式也做兜底脱敏。
pub fn redact_json(value: &mut Value) {
    match value {
        Value::Object(map) => {
            for (key, val) in map.iter_mut() {
                if is_sensitive_key(key) {
                    *val = redact_value_for_key(key, val);
                } else {
                    redact_json(val);
                }
            }
        }
        Value::Array(items) => {
            for item in items {
                redact_json(item);
            }
        }
        Value::String(s) => {
            *s = redact_text(s);
        }
        _ => {}
    }
}

/// 文本兜底：邮箱、11 位手机号、18 位证件号、16-19 位银行卡号。
pub fn redact_text(input: &str) -> String {
    let mut out = String::new();
    for raw in input.split_whitespace() {
        let token = raw.trim_matches(|c: char| ",;，；。()（）[]{}'\"".contains(c));
        let prefix = &raw[..raw.find(token).unwrap_or(0)];
        let suffix = &raw[raw
            .find(token)
            .map(|i| i + token.len())
            .unwrap_or(raw.len())..];
        let replaced = if token.contains('@') && token.contains('.') && !token.starts_with('[') {
            mask_email(token)
        } else if token.chars().all(|c| c.is_ascii_digit()) {
            match token.len() {
                11 if token.starts_with('1') => mask_phone(token),
                16..=19 => mask_bank_account(token),
                _ => token.to_string(),
            }
        } else if token.len() == 18
            && token
                .chars()
                .enumerate()
                .all(|(i, c)| c.is_ascii_digit() || (i == 17 && (c == 'X' || c == 'x')))
        {
            mask_id_card(token)
        } else {
            token.to_string()
        };
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(prefix);
        out.push_str(&replaced);
        out.push_str(suffix);
    }
    out
}

/// 日志写入器：按行缓冲，输出前统一脱敏，保证结构化日志不泄露凭据与敏感字段。
pub struct RedactingWriter<W: Write> {
    inner: W,
    pending: Vec<u8>,
}

impl<W: Write> RedactingWriter<W> {
    pub fn new(inner: W) -> Self {
        Self {
            inner,
            pending: Vec::new(),
        }
    }

    fn emit_line(&mut self, line: &[u8]) -> io::Result<()> {
        let text = String::from_utf8_lossy(line);
        let trimmed = text.trim_end_matches(['\r', '\n']);
        let redacted = match serde_json::from_str::<Value>(trimmed) {
            Ok(mut v) => {
                redact_json(&mut v);
                serde_json::to_string(&v).unwrap_or_else(|_| redact_text(trimmed))
            }
            Err(_) => redact_text(trimmed),
        };
        self.inner.write_all(redacted.as_bytes())?;
        self.inner.write_all(b"\n")
    }
}

impl<W: Write> Write for RedactingWriter<W> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.pending.extend_from_slice(buf);
        while let Some(pos) = self.pending.iter().position(|b| *b == b'\n') {
            let line: Vec<u8> = self.pending.drain(..=pos).collect();
            self.emit_line(&line)?;
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        if !self.pending.is_empty() {
            let line = std::mem::take(&mut self.pending);
            self.emit_line(&line)?;
        }
        self.inner.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn redacts_secret_keys_and_sensitive_text() {
        let mut v = json!({
            "request_id": "0190",
            "password": "P@ssw0rd!",
            "session_token": "abc123",
            "pwd_hash": "$argon2id$v=19$...",
            "phone": "13800138000",
            "email": "alice@example.com",
            "note": "联系 13800138000 或 bob@example.com"
        });
        redact_json(&mut v);
        let text = v.to_string();
        assert!(!text.contains("P@ssw0rd!"));
        assert!(!text.contains("abc123"));
        assert!(!text.contains("$argon2id$"));
        assert!(!text.contains("13800138000"));
        assert!(!text.contains("alice@example.com"));
        assert!(text.contains("138****8000"));
        assert!(text.contains("a***@example.com"));
    }

    #[test]
    fn writer_redacts_each_json_line() {
        let mut sink = Vec::new();
        {
            let mut w = RedactingWriter::new(&mut sink);
            w.write_all(br#"{"token":"secret-token","msg":"ok","phone":"13800138000"}"#)
                .unwrap();
            w.write_all(b"\n").unwrap();
            w.flush().unwrap();
        }
        let out = String::from_utf8(sink).unwrap();
        assert!(!out.contains("secret-token"));
        assert!(!out.contains("13800138000"));
        assert!(out.contains("138****8000"));
        assert!(out.contains("\"msg\":\"ok\""));
    }

    #[test]
    fn redacts_standalone_bank_and_id() {
        assert_eq!(redact_text("6222021234567890"), "6222********7890");
        assert_eq!(redact_text("11010519491231002X"), "1101**********002X");
    }

    #[test]
    fn redacts_legal_no_billing_tax_no_keys() {
        let mut v = json!({
            "legal_no": "91110000123456789X",
            "tax_no": "91110000123456789X",
            "billing": {"bank_account": "6222021234567890", "address": "秘密地址"}
        });
        redact_json(&mut v);
        let text = v.to_string();
        assert!(!text.contains("91110000123456789X"));
        assert!(!text.contains("6222021234567890"));
        assert!(!text.contains("秘密地址"));
        assert_eq!(v["legal_no"], "9111**********789X");
        assert_eq!(v["tax_no"], "9111**********789X");
        assert_eq!(v["billing"], "[REDACTED]");
    }
}
