use hope_core::{ApiError, AppResult};

/// SM0505-1：工单主档状态动作校验（A11–A15 取消按当前状态自动匹配）。
pub fn ticket_next(status: &str, action: &str) -> Option<&'static str> {
    let a = action.to_ascii_lowercase();
    let next = match (status, a.as_str()) {
        ("new", "sm0505-1-a01") => "queued",
        ("queued", "sm0505-1-a02") => "working",
        ("working", "sm0505-1-a03") => "input",
        ("input", "sm0505-1-a04") => "working",
        ("working", "sm0505-1-a05") => "verify",
        ("verify", "sm0505-1-a06") => "working",
        ("verify", "sm0505-1-a07") | ("verify", "sm0505-1-a08") => "closed",
        ("closed", "sm0505-1-a09") => "working",
        ("closed", "sm0505-1-a10") => "queued",
        ("new", "sm0505-1-a11") | ("new", "cancel") => "cancelled",
        ("queued", "sm0505-1-a12") | ("queued", "cancel") => "cancelled",
        ("working", "sm0505-1-a13") | ("working", "cancel") => "cancelled",
        ("input", "sm0505-1-a14") | ("input", "cancel") => "cancelled",
        ("verify", "sm0505-1-a15") | ("verify", "cancel") => "cancelled",
        _ => return None,
    };
    Some(next)
}

/// 工单取消动作码（按当前状态映射 A11～A15）。
pub fn cancel_action_for(status: &str) -> Option<&'static str> {
    match status {
        "new" => Some("sm0505-1-a11"),
        "queued" => Some("sm0505-1-a12"),
        "working" => Some("sm0505-1-a13"),
        "input" => Some("sm0505-1-a14"),
        "verify" => Some("sm0505-1-a15"),
        _ => None,
    }
}

/// SM0501-1 / SM0503-1：启停开关。
pub fn toggle_next(active: bool, action: &str) -> Option<bool> {
    match (active, action.to_ascii_lowercase().as_str()) {
        (true, "sm0501-1-a01") | (true, "sm0503-1-a01") => Some(false),
        (false, "sm0501-1-a02") | (false, "sm0503-1-a02") => Some(true),
        _ => None,
    }
}

/// SM0504-1：内部故障事件。
pub fn incident_next(status: &str, action: &str) -> Option<&'static str> {
    match (status, action.to_ascii_lowercase().as_str()) {
        ("open", "sm0504-1-a01") => Some("fixed"),
        ("fixed", "sm0504-1-a02") => Some("open"),
        ("fixed", "sm0504-1-a03") => Some("closed"),
        _ => None,
    }
}

/// SM0508-1：分派接收/退回/终止（pending 终止按 A04）。
pub fn assignment_next(status: &str, action: &str) -> Option<&'static str> {
    match (status, action.to_ascii_lowercase().as_str()) {
        ("pending", "sm0508-1-a01") => Some("accepted"),
        ("pending", "sm0508-1-a02") => Some("declined"),
        ("accepted", "sm0508-1-a03") => Some("ended"),
        ("pending", "sm0508-1-a03") | ("pending", "sm0508-1-a04") => Some("ended"),
        _ => None,
    }
}

/// SM0506-1：权益判定结果（正常由服务端计算，禁止非法跳转）。
pub fn scope_next(current: Option<&str>, target: &str) -> Option<&'static str> {
    match (current, target) {
        (None, "pending" | "disputed" | "covered" | "excluded") => Some(match target {
            "pending" => "pending",
            "disputed" => "disputed",
            "covered" => "covered",
            _ => "excluded",
        }),
        (Some("pending"), "disputed" | "covered" | "excluded") => Some(match target {
            "disputed" => "disputed",
            "covered" => "covered",
            _ => "excluded",
        }),
        (Some("disputed"), "covered" | "excluded") => Some(match target {
            "covered" => "covered",
            _ => "excluded",
        }),
        _ => None,
    }
}

/// SM0513-1：时钟状态机。
pub fn clock_next(status: &str, to: &str) -> bool {
    matches!(
        (status, to),
        ("running", "paused")
            | ("paused", "running")
            | ("running", "verifying")
            | ("verifying", "running")
            | ("running", "stopped")
            | ("paused", "stopped")
            | ("verifying", "stopped")
            | ("stopped", "running")
    )
}

/// SM0517-1：商务确认。
pub fn charge_next(
    status: &str,
    action: &str,
    has_approved_approval: bool,
) -> Option<&'static str> {
    match (status, action.to_ascii_lowercase().as_str()) {
        ("draft", "sm0517-1-a01") => {
            if has_approved_approval {
                Some("offered")
            } else {
                Some("pending")
            }
        }
        ("pending", "sm0517-1-a02") => Some("offered"),
        ("offered", "sm0517-1-a03") => Some("accepted"),
        ("accepted", "sm0517-1-a04") => Some("cleared"),
        ("pending", "sm0517-1-a05") | ("pending", "sm0517-1-a06") => Some("declined"),
        ("offered", "sm0517-1-a05") | ("offered", "sm0517-1-a06") => Some("declined"),
        _ => None,
    }
}

/// 工单优先级：仅 P1～P4。
pub fn validate_priority(p: &str) -> AppResult<()> {
    if !matches!(p, "P1" | "P2" | "P3" | "P4") {
        return Err(ApiError::invalid_field("priority", "优先级仅支持 P1～P4"));
    }
    Ok(())
}

/// 紧急度 → 初始优先级（A 口径：受理前按紧急度预置，受理时核定）。
pub fn priority_from_urgency(urgency: &str) -> &'static str {
    let u = urgency.trim().to_ascii_lowercase();
    if u == "p1"
        || u.contains("紧急")
        || u.contains("critical")
        || u.contains("urgent")
        || u == "高优"
    {
        "P1"
    } else if u == "p2" || u.contains("较高") || u.contains("high") {
        "P2"
    } else if u == "p4" || u.contains("低") || u.contains("low") {
        "P4"
    } else {
        "P3"
    }
}
