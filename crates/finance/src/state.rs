//! B4 S1 状态机（PRODUCT §11.4、专项操作权限与状态机矩阵 SM0601-1/0602-1/0605-1/0609-1/0610-1/0611-1/0612-1/0613-1）。
//! 非法边一律拒绝；状态历史沿用 B3 口径写入 sys_audit（TBD-78 A）。

use hope_core::{ApiError, AppResult, Transition};

const fn t(code: &'static str, from: &'static str, to: &'static str) -> Transition {
    Transition { code, from, to }
}

pub const SM0601_1: &[Transition] = &[t("SM0601-1-A01", "open", "closed")];

pub const SM0602_1: &[Transition] = &[
    t("SM0602-1-A01", "waiting", "booked"),
    t("SM0602-1-A02", "waiting", "cancelled"),
];

pub const SM0605_1: &[Transition] = &[
    t("SM0605-1-A01", "unpaid", "partial"),
    t("SM0605-1-A02", "settled", "partial"),
    t("SM0605-1-A03", "unpaid", "settled"),
    t("SM0605-1-A04", "partial", "settled"),
    t("SM0605-1-A05", "partial", "unpaid"),
    t("SM0605-1-A06", "settled", "unpaid"),
    t("SM0605-1-A07", "unpaid", "reversed"),
];

pub const SM0609_1: &[Transition] = &[
    t("SM0609-1-A01", "true", "false"),
    t("SM0609-1-A02", "false", "true"),
];

pub const SM0610_1: &[Transition] = &[
    t("SM0610-1-A01", "pending", "running"),
    t("SM0610-1-A02", "failed", "running"),
    t("SM0610-1-A03", "running", "failed"),
    t("SM0610-1-A04", "running", "done"),
];

pub const SM0611_1: &[Transition] = &[
    t("SM0611-1-A01", "unclaimed", "partial"),
    t("SM0611-1-A02", "claimed", "partial"),
    t("SM0611-1-A03", "unclaimed", "claimed"),
    t("SM0611-1-A04", "partial", "claimed"),
    t("SM0611-1-A05", "partial", "unclaimed"),
    t("SM0611-1-A06", "claimed", "unclaimed"),
];

pub const SM0612_1: &[Transition] = &[
    t("SM0612-1-A01", "pending", "approved"),
    t("SM0612-1-A02", "pending", "rejected"),
    t("SM0612-1-A03", "approved", "revoked"),
];

pub const SM0613_1: &[Transition] = &[
    t("SM0613-1-A01", "valid", "partial"),
    t("SM0613-1-A02", "partial", "partial"),
    t("SM0613-1-A03", "valid", "reversed"),
    t("SM0613-1-A04", "partial", "reversed"),
];

pub const SM0615_1: &[Transition] = &[
    t("SM0615-1-A01", "pending", "ready"),
    t("SM0615-1-A02", "ready", "checking"),
    t("SM0615-1-A03", "checking", "failed"),
    t("SM0615-1-A04", "failed", "ready"),
    t("SM0615-1-A05", "checking", "success"),
    t("SM0615-1-A06", "pending", "cancelled"),
    t("SM0615-1-A07", "ready", "cancelled"),
    t("SM0615-1-A08", "failed", "cancelled"),
];

pub const SM0616_1: &[Transition] = &[
    t("SM0616-1-A01", "pending", "unknown"),
    t("SM0616-1-A02", "pending", "success"),
    t("SM0616-1-A03", "unknown", "success"),
    t("SM0616-1-A04", "pending", "failed"),
    t("SM0616-1-A05", "unknown", "failed"),
];

pub const SM0617_1: &[Transition] = &[
    t("SM0617-1-A01", "pending", "ready"),
    t("SM0617-1-A02", "ready", "issued"),
    t("SM0617-1-A03", "issued", "delivered"),
    t("SM0617-1-A04", "pending", "rejected"),
    t("SM0617-1-A05", "pending", "cancelled"),
    t("SM0617-1-A06", "ready", "cancelled"),
];

pub const SM0619_1: &[Transition] = &[
    t("SM0619-1-A01", "valid", "partial"),
    t("SM0619-1-A02", "partial", "partial"),
    t("SM0619-1-A03", "valid", "reversed"),
    t("SM0619-1-A04", "partial", "reversed"),
    t("SM0619-1-A05", "partial", "valid"),
    t("SM0619-1-A06", "reversed", "valid"),
    t("SM0619-1-A07", "reversed", "partial"),
    t("SM0619-1-A08", "valid", "void"),
];

pub const SM0621_1: &[Transition] = &[
    t("SM0621-1-A01", "draft", "published"),
    t("SM0621-1-A03", "disputed", "published"),
    t("SM0621-1-A05", "published", "replaced"),
    t("SM0621-1-A06", "disputed", "replaced"),
    t("SM0621-1-A07", "confirmed", "replaced"),
];

pub const SM0623_1: &[Transition] = &[
    t("SM0623-1-A01", "open", "processing"),
    t("SM0623-1-A02", "processing", "resolved"),
];

/// 精确匹配动作边（忽略大小写）；不存在或来源状态不符 → 当前状态无适用边。
pub fn require_transition(
    sm: &'static [Transition],
    action_code: &str,
    current: &str,
    code: &str,
) -> AppResult<Transition> {
    let action = action_code.trim();
    let Some(t) = sm
        .iter()
        .find(|t| t.code.eq_ignore_ascii_case(action) && t.from == current)
    else {
        return Err(ApiError::new(422, code, "当前状态无适用边"));
    };
    Ok(*t)
}

/// 匹配指定动作编码（不校验来源状态），用于自动补导/自动流转识别第二合法边。
pub fn transition_by_code(sm: &'static [Transition], action_code: &str) -> Option<Transition> {
    let action = action_code.trim();
    sm.iter()
        .find(|t| t.code.eq_ignore_ascii_case(action))
        .copied()
}

/// 应收状态按余额重算（SM0605-1）：outstanding = T - allocated，T = original + adjustment。
/// reversed 为终态；坏账标记不改状态。
pub fn derive_ar_status(
    current: &str,
    total: &bigdecimal::BigDecimal,
    allocated: &bigdecimal::BigDecimal,
    error_code: &str,
) -> AppResult<String> {
    use bigdecimal::BigDecimal;
    let zero = BigDecimal::from(0);
    let next = if *allocated == zero {
        if *total == zero { "settled" } else { "unpaid" }
    } else if allocated >= total {
        "settled"
    } else {
        "partial"
    };
    if current == next {
        return Ok(next.to_string());
    }
    if current == "reversed" {
        return Err(ApiError::new(422, error_code, "应收已冲销"));
    }
    let allowed = matches!(
        (current, next),
        ("unpaid", "partial")
            | ("settled", "partial")
            | ("unpaid", "settled")
            | ("partial", "settled")
            | ("partial", "unpaid")
            | ("settled", "unpaid")
    );
    if !allowed {
        return Err(ApiError::new(422, error_code, "状态迁移非法"));
    }
    Ok(next.to_string())
}

/// 到账认领状态按已生效认领占用（pending 冻结 + approved 已认领）重算（SM0611-1）。
pub fn derive_receipt_status(
    current: &str,
    receipt_amount: &bigdecimal::BigDecimal,
    committed: &bigdecimal::BigDecimal,
    error_code: &str,
) -> AppResult<String> {
    use bigdecimal::BigDecimal;
    let zero = BigDecimal::from(0);
    let next = if *committed == zero {
        "unclaimed"
    } else if committed >= receipt_amount {
        "claimed"
    } else {
        "partial"
    };
    if current == next {
        return Ok(next.to_string());
    }
    let allowed = matches!(
        (current, next),
        ("unclaimed", "partial")
            | ("claimed", "partial")
            | ("unclaimed", "claimed")
            | ("partial", "claimed")
            | ("partial", "unclaimed")
            | ("claimed", "unclaimed")
    );
    if !allowed {
        return Err(ApiError::new(422, error_code, "到账状态迁移非法"));
    }
    Ok(next.to_string())
}

/// 核销反核销派生状态（SM0613-1）：正向分配累计冲回金额。
pub fn derive_allocation_reversal(
    original_amount: &bigdecimal::BigDecimal,
    reversed: &bigdecimal::BigDecimal,
) -> &'static str {
    if *reversed == 0 {
        "valid"
    } else if reversed >= original_amount {
        "reversed"
    } else {
        "partial"
    }
}
