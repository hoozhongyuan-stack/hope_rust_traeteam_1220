//! TBD-101 / TBD-103 冻结的枚举闭集与 10 组状态机 48 条边（模块 11）。

pub const KINDS: &[&str] = &["internal", "customer", "public"];
pub const VISIBILITIES: &[&str] = &[
    "private",
    "internal",
    "restricted",
    "public",
    "scope",
    "creator",
];
pub const SUBJECT_KINDS: &[&str] = &["department", "account", "role", "customer", "project"];
pub const EFFECTS: &[&str] = &["allow", "deny"];
pub const ACCESS_ACTIONS: &[&str] = &[
    "search", "read", "download", "write", "review", "publish", "admin",
];
pub const ENTRY_KINDS: &[&str] = &["doc", "faq", "tutorial"];
pub const ENTRY_STATES: &[&str] = &["draft", "active", "archived", "deleted"];
pub const REVISION_STATES: &[&str] = &["draft", "reviewing", "returned", "approved"];
pub const REVIEW_STATES: &[&str] = &["pending", "passed", "revise", "removed"];
pub const ATTACHMENT_STATES: &[&str] = &["pending", "parsed", "verified", "failed"];
pub const IMPORT_STATES: &[&str] = &["pending", "duplicate", "verify", "failed", "done"];
pub const PUBLICATION_STATES: &[&str] = &["pending", "active", "failed", "revoked", "expired"];
pub const FEEDBACK_STATES: &[&str] = &["open", "processing", "closed"];
pub const CHUNK_STATES: &[&str] = &["pending", "ready", "failed", "invalid"];

#[derive(Debug, Clone, Copy)]
pub struct Edge {
    pub sm: &'static str,
    pub code: &'static str,
    pub from: &'static str,
    pub to: &'static str,
    pub name: &'static str,
}

macro_rules! edge {
    ($sm:literal, $code:literal, $from:literal, $to:literal, $name:literal) => {
        Edge {
            sm: $sm,
            code: $code,
            from: $from,
            to: $to,
            name: $name,
        }
    };
}

pub const EDGES: &[Edge] = &[
    edge!("SM1101-1", "sm1101-1-a01", "true", "false", "停用"),
    edge!("SM1101-1", "sm1101-1-a02", "false", "true", "启用"),
    edge!("SM1103-1", "sm1103-1-a01", "draft", "active", "启用"),
    edge!("SM1103-1", "sm1103-1-a02", "active", "archived", "归档"),
    edge!("SM1103-1", "sm1103-1-a03", "draft", "deleted", "回收"),
    edge!("SM1103-1", "sm1103-1-a04", "active", "deleted", "回收"),
    edge!("SM1103-1", "sm1103-1-a05", "archived", "deleted", "回收"),
    edge!("SM1103-1", "sm1103-1-a06", "deleted", "draft", "恢复"),
    edge!("SM1103-1", "sm1103-1-a07", "archived", "draft", "恢复"),
    edge!("SM1104-1", "sm1104-1-a01", "draft", "reviewing", "送审"),
    edge!("SM1104-1", "sm1104-1-a02", "returned", "reviewing", "送审"),
    edge!("SM1104-1", "sm1104-1-a03", "reviewing", "returned", "退回"),
    edge!("SM1104-1", "sm1104-1-a04", "reviewing", "approved", "核准"),
    edge!("SM1104-1", "sm1104-1-a05", "draft", "approved", "免审入库"),
    edge!("SM1105-1", "sm1105-1-a01", "pending", "parsed", "提取"),
    edge!("SM1105-1", "sm1105-1-a02", "pending", "failed", "异常"),
    edge!("SM1105-1", "sm1105-1-a03", "parsed", "verified", "核实"),
    edge!("SM1105-1", "sm1105-1-a04", "failed", "verified", "核实"),
    edge!("SM1105-1", "sm1105-1-a05", "failed", "pending", "重试"),
    edge!("SM1108-1", "sm1108-1-a01", "pending", "active", "生效"),
    edge!("SM1108-1", "sm1108-1-a02", "pending", "failed", "发布失败"),
    edge!("SM1108-1", "sm1108-1-a03", "failed", "pending", "重试"),
    edge!("SM1108-1", "sm1108-1-a04", "pending", "revoked", "撤销"),
    edge!("SM1108-1", "sm1108-1-a05", "active", "revoked", "撤销"),
    edge!("SM1108-1", "sm1108-1-a06", "failed", "revoked", "撤销"),
    edge!("SM1108-1", "sm1108-1-a07", "pending", "expired", "到期"),
    edge!("SM1108-1", "sm1108-1-a08", "active", "expired", "到期"),
    edge!("SM1108-1", "sm1108-1-a09", "failed", "expired", "到期"),
    edge!("SM1109-1", "sm1109-1-a01", "pending", "passed", "通过"),
    edge!("SM1109-1", "sm1109-1-a02", "pending", "revise", "修订"),
    edge!("SM1109-1", "sm1109-1-a03", "pending", "removed", "下架"),
    edge!("SM1110-1", "sm1110-1-a01", "pending", "duplicate", "查重"),
    edge!("SM1110-1", "sm1110-1-a02", "pending", "verify", "待核"),
    edge!("SM1110-1", "sm1110-1-a03", "pending", "failed", "异常"),
    edge!("SM1110-1", "sm1110-1-a04", "failed", "pending", "重试"),
    edge!("SM1110-1", "sm1110-1-a05", "pending", "done", "导入"),
    edge!("SM1110-1", "sm1110-1-a06", "duplicate", "done", "确认"),
    edge!("SM1110-1", "sm1110-1-a07", "verify", "done", "确认"),
    edge!("SM1112-1", "sm1112-1-a01", "pending", "ready", "建索引"),
    edge!(
        "SM1112-1",
        "sm1112-1-a02",
        "pending",
        "failed",
        "建索引失败"
    ),
    edge!("SM1112-1", "sm1112-1-a03", "failed", "pending", "重建"),
    edge!("SM1112-1", "sm1112-1-a04", "pending", "invalid", "撤权"),
    edge!("SM1112-1", "sm1112-1-a05", "ready", "invalid", "撤权"),
    edge!("SM1112-1", "sm1112-1-a06", "failed", "invalid", "撤权"),
    edge!("SM1113-1", "sm1113-1-a01", "false", "true", "切换"),
    edge!("SM1113-1", "sm1113-1-a02", "true", "false", "撤下"),
    edge!("SM1116-1", "sm1116-1-a01", "open", "processing", "认领"),
    edge!("SM1116-1", "sm1116-1-a02", "processing", "closed", "办结"),
];

/// 10 组状态机：SM1101/1103/1104/1105/1108/1109/1110/1112/1113/1116。
pub const STATE_MACHINE_IDS: &[&str] = &[
    "SM1101-1", "SM1103-1", "SM1104-1", "SM1105-1", "SM1108-1", "SM1109-1", "SM1110-1", "SM1112-1",
    "SM1113-1", "SM1116-1",
];

pub fn edge_for(sm: &str, from: &str, to: &str) -> Option<&'static Edge> {
    EDGES
        .iter()
        .find(|e| e.sm == sm && e.from == from && e.to == to)
}

pub fn edge_code(sm: &str, from: &str, to: &str) -> Option<&'static str> {
    edge_for(sm, from, to).map(|e| e.code)
}

pub fn is_visibility(kind: &str, visibility: &str) -> bool {
    if !KINDS.contains(&kind) || !VISIBILITIES.contains(&visibility) {
        return false;
    }
    match kind {
        "public" => matches!(visibility, "public" | "scope" | "restricted"),
        "internal" => !matches!(visibility, "public"),
        "customer" => matches!(visibility, "restricted" | "scope" | "public"),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeSet;

    #[test]
    fn ten_state_machines_and_48_edges() {
        let sms: BTreeSet<&str> = EDGES.iter().map(|e| e.sm).collect();
        assert_eq!(sms.len(), 10);
        assert_eq!(EDGES.len(), 48);
        let expected: BTreeSet<&str> = STATE_MACHINE_IDS.iter().copied().collect();
        assert_eq!(sms, expected);
        for e in EDGES {
            assert!(e.code.contains("-1-a"), "bad edge code {}", e.code);
        }
    }

    #[test]
    fn visibility_kind_matrix_frozen() {
        assert!(is_visibility("internal", "creator"));
        assert!(is_visibility("public", "scope"));
        assert!(!is_visibility("public", "internal"));
        assert!(!is_visibility("customer", "private"));
        assert!(!is_visibility("secret", "public"));
    }
}
