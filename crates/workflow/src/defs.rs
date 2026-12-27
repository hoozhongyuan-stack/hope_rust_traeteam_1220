//! 模块 10 审批中心状态机定义（SM1001/SM1002/SM1006/SM1007/SM1008/SM1009/SM1012/SM1014）。
//! 状态英文码与迁移 CHECK 保持一致；动作边依据 PRODUCT.md §12.5.1。

pub const SM1001: &str = "SM1001-1";
pub const SM1002: &str = "SM1002-1";
pub const SM1006: &str = "SM1006-1";
pub const SM1007: &str = "SM1007-1";
pub const SM1008: &str = "SM1008-1";
pub const SM1009: &str = "SM1009-1";
pub const SM1012: &str = "SM1012-1";
pub const SM1014: &str = "SM1014-1";

#[derive(Debug, Clone, Copy)]
pub struct Edge {
    pub from: &'static str,
    pub to: &'static str,
    pub code: &'static str,
}

pub const SM1001_EDGES: &[Edge] = &[
    Edge {
        from: "true",
        to: "false",
        code: "sm1001-1-a01",
    },
    Edge {
        from: "false",
        to: "true",
        code: "sm1001-1-a02",
    },
];

pub const SM1002_EDGES: &[Edge] = &[
    Edge {
        from: "draft",
        to: "published",
        code: "sm1002-1-a01",
    },
    Edge {
        from: "published",
        to: "paused",
        code: "sm1002-1-a02",
    },
    Edge {
        from: "published",
        to: "disabled",
        code: "sm1002-1-a03",
    },
    Edge {
        from: "paused",
        to: "disabled",
        code: "sm1002-1-a04",
    },
    Edge {
        from: "paused",
        to: "published",
        code: "sm1002-1-a05",
    },
];

pub const SM1006_EDGES: &[Edge] = &[
    Edge {
        from: "draft",
        to: "processing",
        code: "sm1006-1-a01",
    },
    Edge {
        from: "processing",
        to: "return",
        code: "sm1006-1-a02",
    },
    Edge {
        from: "return",
        to: "processing",
        code: "sm1006-1-a03",
    },
    Edge {
        from: "processing",
        to: "paused",
        code: "sm1006-1-a04",
    },
    Edge {
        from: "paused",
        to: "processing",
        code: "sm1006-1-a05",
    },
    Edge {
        from: "processing",
        to: "approved",
        code: "sm1006-1-a06",
    },
    Edge {
        from: "processing",
        to: "rejected",
        code: "sm1006-1-a07",
    },
    Edge {
        from: "processing",
        to: "withdrawn",
        code: "sm1006-1-a08",
    },
    Edge {
        from: "return",
        to: "withdrawn",
        code: "sm1006-1-a09",
    },
    Edge {
        from: "paused",
        to: "withdrawn",
        code: "sm1006-1-a10",
    },
    Edge {
        from: "processing",
        to: "terminated",
        code: "sm1006-1-a11",
    },
    Edge {
        from: "return",
        to: "terminated",
        code: "sm1006-1-a12",
    },
    Edge {
        from: "paused",
        to: "terminated",
        code: "sm1006-1-a13",
    },
];

pub const SM1008_EDGES: &[Edge] = &[
    Edge {
        from: "planned",
        to: "active",
        code: "sm1008-1-a01",
    },
    Edge {
        from: "active",
        to: "expired",
        code: "sm1008-1-a02",
    },
    Edge {
        from: "planned",
        to: "revoked",
        code: "sm1008-1-a03",
    },
    Edge {
        from: "active",
        to: "revoked",
        code: "sm1008-1-a04",
    },
];

pub const SM1009_EDGES: &[Edge] = &[
    Edge {
        from: "pending",
        to: "done",
        code: "sm1009-1-a01",
    },
    Edge {
        from: "pending",
        to: "transferred",
        code: "sm1009-1-a02",
    },
    Edge {
        from: "pending",
        to: "invalid",
        code: "sm1009-1-a03",
    },
];

pub const SM1014_EDGES: &[Edge] = &[
    Edge {
        from: "pending",
        to: "running",
        code: "sm1014-1-a01",
    },
    Edge {
        from: "failed",
        to: "running",
        code: "sm1014-1-a02",
    },
    Edge {
        from: "running",
        to: "success",
        code: "sm1014-1-a03",
    },
    Edge {
        from: "unknown",
        to: "success",
        code: "sm1014-1-a04",
    },
    Edge {
        from: "running",
        to: "failed",
        code: "sm1014-1-a05",
    },
    Edge {
        from: "unknown",
        to: "failed",
        code: "sm1014-1-a06",
    },
    Edge {
        from: "running",
        to: "unknown",
        code: "sm1014-1-a07",
    },
];

pub fn edge(edges: &[Edge], from: &str, code: &str) -> Option<Edge> {
    edges
        .iter()
        .copied()
        .find(|e| e.from == from && e.code.eq_ignore_ascii_case(code))
}

pub fn target_of(edges: &[Edge], from: &str, code: &str) -> Option<&'static str> {
    edge(edges, from, code).map(|e| e.to)
}

/// `wf_delegation.validity` 确定性派生（§12.5.1）。
pub fn delegation_validity(
    revoked_at: Option<chrono::DateTime<chrono::Utc>>,
    starts_at: chrono::DateTime<chrono::Utc>,
    ends_at: chrono::DateTime<chrono::Utc>,
    now: chrono::DateTime<chrono::Utc>,
) -> &'static str {
    if revoked_at.is_some() {
        "revoked"
    } else if now < starts_at {
        "planned"
    } else if now >= ends_at {
        "expired"
    } else {
        "active"
    }
}

/// `wf_cc.read_state` 派生。
pub fn cc_read_state(read_at: Option<chrono::DateTime<chrono::Utc>>) -> &'static str {
    if read_at.is_none() { "unread" } else { "read" }
}

pub fn charge_decision_code(decision: &str) -> Option<&'static str> {
    match decision {
        "approve" => Some("approve"),
        "reject" => Some("reject"),
        "return" => Some("return"),
        _ => None,
    }
}
