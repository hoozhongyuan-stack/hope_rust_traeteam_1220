//! 模型 Provider 可配置接口 + 本地确定性桩。
//!
//! 约束说明（B5-S3 阻断标注）：
//! - 生产 `credential_ref` 密钥注入规范与获准模型供应方清单尚未提供，**本实现不发起任何真实商业模型外发与计费实测**；
//!   默认 `HOPE_AI_PROVIDER` 未配置或为 `stub` 时使用本地桩；若配置为 `real`/`external` 则 fail-closed 返回
//!   `RealProviderBlocked`（503），并在响应中如实说明「真实模型供应方配置与密钥注入规范未提供，外发路径阻断」。
//! - 本地模型故障时，若备用模型为外部模型且没有有效 `ai_egress` 许可匹配版本/连接/用途/类别/字段，
//!   外部桩收到请求数严格为 0（CT-14），服务降级为保留原文检索/人工办理。

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{LazyLock, Mutex};

use hope_core::ApiError;

static LOCAL_FAILURE: AtomicBool = AtomicBool::new(false);
static EXTERNAL_FAILURE: AtomicBool = AtomicBool::new(false);
static LOCAL_CALLS: AtomicUsize = AtomicUsize::new(0);
static EXTERNAL_CALLS: AtomicUsize = AtomicUsize::new(0);
static LAST_EXTERNAL_PROMPT: LazyLock<Mutex<String>> = LazyLock::new(|| Mutex::new(String::new()));

#[derive(Debug, Clone)]
pub struct ProviderReply {
    pub text: String,
    pub input_tokens: i64,
    pub output_tokens: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ProviderError {
    LocalUnavailable,
    ExternalUnavailable,
    EgressDenied,
    RealProviderBlocked,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Local,
    External,
    Degrade,
    Blocked,
}

pub fn reset_stub() {
    LOCAL_FAILURE.store(false, Ordering::SeqCst);
    EXTERNAL_FAILURE.store(false, Ordering::SeqCst);
    LOCAL_CALLS.store(0, Ordering::SeqCst);
    EXTERNAL_CALLS.store(0, Ordering::SeqCst);
    if let Ok(mut s) = LAST_EXTERNAL_PROMPT.lock() {
        s.clear();
    }
}

pub fn set_local_failure(v: bool) {
    LOCAL_FAILURE.store(v, Ordering::SeqCst);
}

pub fn set_external_failure(v: bool) {
    EXTERNAL_FAILURE.store(v, Ordering::SeqCst);
}

pub fn local_calls() -> usize {
    LOCAL_CALLS.load(Ordering::SeqCst)
}

pub fn external_calls() -> usize {
    EXTERNAL_CALLS.load(Ordering::SeqCst)
}

pub fn last_external_prompt() -> String {
    LAST_EXTERNAL_PROMPT
        .lock()
        .map(|g| g.clone())
        .unwrap_or_default()
}

/// 真实供应方模式：阻断并如实返回（未获准清单与密钥注入规范）。
pub fn real_provider_blocked() -> bool {
    matches!(
        std::env::var("HOPE_AI_PROVIDER")
            .unwrap_or_default()
            .as_str(),
        "real" | "external"
    )
}

/// 对外发送前的敏感字段脱敏（手机号、邮箱、证件号、银行卡号）。
/// 内外审核分离：本地模型可审计内部原文，外部请求仅携带脱敏字段与许可字段。
pub fn mask_sensitive(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        // 数字串：11 位手机号，或 12 位以上银行卡/证件号
        if c.is_ascii_digit() {
            let start = i;
            let mut j = i;
            while j < chars.len() && chars[j].is_ascii_digit() {
                j += 1;
            }
            let len = j - start;
            let seg: String = chars[start..j].iter().collect();
            if len >= 12 {
                out.push_str(&format!("{}********{}", &seg[..4], &seg[len - 4..]));
            } else if len == 11 && matches!(seg.as_bytes()[1], b'3'..=b'9') {
                out.push_str(&format!("{}****{}", &seg[..3], &seg[7..]));
            } else {
                out.push_str(&seg);
            }
            i = j;
            continue;
        }
        // 邮箱：local@domain
        if c.is_ascii_alphanumeric() {
            let start = i;
            let mut j = i;
            while j < chars.len()
                && (chars[j].is_ascii_alphanumeric() || matches!(chars[j], '.' | '_' | '-' | '+'))
            {
                j += 1;
            }
            if j < chars.len() && chars[j] == '@' {
                let mut k = j + 1;
                while k < chars.len()
                    && (chars[k].is_ascii_alphanumeric() || matches!(chars[k], '.' | '-'))
                {
                    k += 1;
                }
                let domain = chars[j + 1..k].iter().collect::<String>();
                if domain.contains('.') && k - start <= 120 {
                    let local = chars[start..j].iter().collect::<String>();
                    let masked = if local.len() <= 1 {
                        "*".to_string()
                    } else {
                        format!("{}***", &local[..1])
                    };
                    out.push_str(&format!("{masked}@{domain}"));
                    i = k;
                    continue;
                }
            }
            out.push_str(&chars[start..j].iter().collect::<String>());
            i = j;
            continue;
        }
        out.push(c);
        i += 1;
    }
    out
}

fn stub_reply(prompt: &str, prefix: &str) -> ProviderReply {
    let tokens_in = (prompt.chars().count() / 4).max(1) as i64;
    let out = format!("[{prefix}] 已基于授权知识检索生成回答（桩模型，未外发真实供应方）。");
    let tokens_out = (out.chars().count() / 4).max(1) as i64;
    ProviderReply {
        text: out,
        input_tokens: tokens_in,
        output_tokens: tokens_out,
    }
}

pub fn call_local(prompt: &str) -> Result<ProviderReply, ProviderError> {
    LOCAL_CALLS.fetch_add(1, Ordering::SeqCst);
    if LOCAL_FAILURE.load(Ordering::SeqCst) {
        return Err(ProviderError::LocalUnavailable);
    }
    Ok(stub_reply(prompt, "local"))
}

/// 外部调用仅在显式许可（egress_permitted=true）时到达桩；否则不计数、不外发。
pub fn call_external(prompt: &str, egress_permitted: bool) -> Result<ProviderReply, ProviderError> {
    if !egress_permitted {
        return Err(ProviderError::EgressDenied);
    }
    if real_provider_blocked() {
        return Err(ProviderError::RealProviderBlocked);
    }
    let masked = mask_sensitive(prompt);
    if let Ok(mut s) = LAST_EXTERNAL_PROMPT.lock() {
        *s = masked.clone();
    }
    EXTERNAL_CALLS.fetch_add(1, Ordering::SeqCst);
    if EXTERNAL_FAILURE.load(Ordering::SeqCst) {
        return Err(ProviderError::ExternalUnavailable);
    }
    Ok(stub_reply(&masked, "external-stub"))
}

/// 主备路由：主模型本地故障时，备用本地模型可接管；备用外部模型须满足外发许可，否则零请求降级。
pub fn generate(
    prompt: &str,
    primary_local_only: bool,
    fallback_local_only: Option<bool>,
    egress_permitted: bool,
) -> Result<(ProviderReply, Route), ProviderError> {
    // 全局 fail-closed：真实供应方配置与密钥注入规范未提供时，任何主/备模型均不发起调用
    if real_provider_blocked() {
        return Err(ProviderError::RealProviderBlocked);
    }
    if !primary_local_only {
        // 主模型为外部模型：必须实时持有外发许可，否则不发送任何请求
        if !egress_permitted {
            return Err(ProviderError::EgressDenied);
        }
        return match call_external(prompt, true) {
            Ok(r) => Ok((r, Route::External)),
            Err(ProviderError::EgressDenied) => Err(ProviderError::EgressDenied),
            Err(ProviderError::RealProviderBlocked) => Err(ProviderError::RealProviderBlocked),
            Err(_) => Ok((
                ProviderReply {
                    text: "模型暂不可用，已保留原文检索与人工办理入口。".into(),
                    input_tokens: 0,
                    output_tokens: 0,
                },
                Route::Degrade,
            )),
        };
    }
    match call_local(prompt) {
        Ok(reply) => Ok((reply, Route::Local)),
        Err(ProviderError::LocalUnavailable) => match fallback_local_only {
            Some(true) => match call_local(prompt) {
                Ok(r) => Ok((r, Route::Local)),
                Err(_) => Ok((
                    ProviderReply {
                        text: "模型暂不可用，已保留原文检索与人工办理入口。".into(),
                        input_tokens: 0,
                        output_tokens: 0,
                    },
                    Route::Degrade,
                )),
            },
            _ => {
                if egress_permitted {
                    match call_external(prompt, true) {
                        Ok(r) => Ok((r, Route::External)),
                        Err(_) => Ok((
                            ProviderReply {
                                text: "模型暂不可用，已保留原文检索与人工办理入口。".into(),
                                input_tokens: 0,
                                output_tokens: 0,
                            },
                            Route::Degrade,
                        )),
                    }
                } else {
                    // CT-14：本地模型故障且备用为外部模型但无有效外发许可时，外部桩 0 请求
                    Ok((
                        ProviderReply {
                            text: "模型暂不可用，已保留原文检索与人工办理入口，未向外部模型发送任何数据。".into(),
                            input_tokens: 0,
                            output_tokens: 0,
                        },
                        Route::Degrade,
                    ))
                }
            }
        },
        Err(e) => Err(e),
    }
}

pub fn provider_error_api(e: ProviderError) -> ApiError {
    match e {
        ProviderError::EgressDenied => ApiError::new(
            403,
            "12_024_EGRESS_DENIED",
            "未取得外发许可，禁止向外部模型传递非公开数据",
        ),
        ProviderError::LocalUnavailable => ApiError::new(
            503,
            "12_024_MODEL_UNAVAILABLE",
            "模型不可用，已保留原文检索与人工办理入口",
        ),
        ProviderError::ExternalUnavailable => {
            ApiError::new(503, "12_024_MODEL_UNAVAILABLE", "外部模型不可用")
        }
        ProviderError::RealProviderBlocked => ApiError::new(
            503,
            "12_024_PROVIDER_BLOCKED",
            "真实模型供应方配置与密钥注入规范未提供，真实外发路径已阻断",
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_phone_email_and_bank() {
        let s = mask_sensitive("联系 13800138000 alice@example.com 6222021234567890123");
        assert!(!s.contains("13800138000"));
        assert!(!s.contains("alice@example.com"));
        assert!(!s.contains("6222021234567890123"));
    }
}
