//! 模块 12 状态机定义（14 组 / 58 边）与工具硬禁静态白名单。
//! 动作码与 PRODUCT.md §12.5/§12.8.1 及 API-12 契约逐字对应。

use hope_core::ApiError;

pub const SM1201: &str = "SM1201-1";
pub const SM1202: &str = "SM1202-1";
pub const SM1203: &str = "SM1203-1";
pub const SM1204: &str = "SM1204-1";
pub const SM1206: &str = "SM1206-1";
pub const SM1207: &str = "SM1207-1";
pub const SM1209: &str = "SM1209-1";
pub const SM1210: &str = "SM1210-1";
pub const SM1212: &str = "SM1212-1";
pub const SM1214: &str = "SM1214-1";
pub const SM1215: &str = "SM1215-1";
pub const SM1217: &str = "SM1217-1";
pub const SM1218: &str = "SM1218-1";
pub const SM1219: &str = "SM1219-1";

#[derive(Debug, Clone, Copy)]
pub struct Edge {
    pub from: &'static str,
    pub to: &'static str,
    pub code: &'static str,
}

pub const SM1201_EDGES: &[Edge] = &[
    Edge {
        from: "false",
        to: "true",
        code: "sm1201-1-a01",
    },
    Edge {
        from: "true",
        to: "false",
        code: "sm1201-1-a02",
    },
];
pub const SM1202_EDGES: &[Edge] = &[
    Edge {
        from: "false",
        to: "true",
        code: "sm1202-1-a01",
    },
    Edge {
        from: "true",
        to: "false",
        code: "sm1202-1-a02",
    },
];
pub const SM1203_EDGES: &[Edge] = &[
    Edge {
        from: "draft",
        to: "trial",
        code: "sm1203-1-a01",
    },
    Edge {
        from: "trial",
        to: "reviewing",
        code: "sm1203-1-a02",
    },
    Edge {
        from: "reviewing",
        to: "draft",
        code: "sm1203-1-a03",
    },
    Edge {
        from: "reviewing",
        to: "published",
        code: "sm1203-1-a04",
    },
    Edge {
        from: "published",
        to: "disabled",
        code: "sm1203-1-a05",
    },
];
pub const SM1204_EDGES: &[Edge] = &[
    Edge {
        from: "false",
        to: "true",
        code: "sm1204-1-a01",
    },
    Edge {
        from: "true",
        to: "false",
        code: "sm1204-1-a02",
    },
];
/// 外传许可有效期为派生状态（planned / active / expired / revoked），A01/A02 由时间派生。
pub const SM1206_EDGES: &[Edge] = &[
    Edge {
        from: "planned",
        to: "active",
        code: "sm1206-1-a01",
    },
    Edge {
        from: "active",
        to: "expired",
        code: "sm1206-1-a02",
    },
    Edge {
        from: "planned",
        to: "revoked",
        code: "sm1206-1-a03",
    },
    Edge {
        from: "active",
        to: "revoked",
        code: "sm1206-1-a04",
    },
];
pub const SM1207_EDGES: &[Edge] = &[
    Edge {
        from: "false",
        to: "true",
        code: "sm1207-1-a01",
    },
    Edge {
        from: "true",
        to: "false",
        code: "sm1207-1-a02",
    },
];
pub const SM1209_EDGES: &[Edge] = &[
    Edge {
        from: "bot",
        to: "human",
        code: "sm1209-1-a01",
    },
    Edge {
        from: "human",
        to: "bot",
        code: "sm1209-1-a02",
    },
    Edge {
        from: "bot",
        to: "closed",
        code: "sm1209-1-a03",
    },
    Edge {
        from: "human",
        to: "closed",
        code: "sm1209-1-a04",
    },
];
pub const SM1210_EDGES: &[Edge] = &[
    Edge {
        from: "generating",
        to: "done",
        code: "sm1210-1-a01",
    },
    Edge {
        from: "generating",
        to: "failed",
        code: "sm1210-1-a02",
    },
    Edge {
        from: "done",
        to: "purged",
        code: "sm1210-1-a03",
    },
    Edge {
        from: "failed",
        to: "purged",
        code: "sm1210-1-a04",
    },
];
pub const SM1212_EDGES: &[Edge] = &[
    Edge {
        from: "running",
        to: "unknown",
        code: "sm1212-1-a01",
    },
    Edge {
        from: "running",
        to: "done",
        code: "sm1212-1-a02",
    },
    Edge {
        from: "unknown",
        to: "done",
        code: "sm1212-1-a03",
    },
    Edge {
        from: "running",
        to: "failed",
        code: "sm1212-1-a04",
    },
    Edge {
        from: "unknown",
        to: "failed",
        code: "sm1212-1-a05",
    },
];
pub const SM1214_EDGES: &[Edge] = &[
    Edge {
        from: "preview",
        to: "confirming",
        code: "sm1214-1-a01",
    },
    Edge {
        from: "confirming",
        to: "reviewing",
        code: "sm1214-1-a02",
    },
    Edge {
        from: "confirming",
        to: "running",
        code: "sm1214-1-a03",
    },
    Edge {
        from: "reviewing",
        to: "running",
        code: "sm1214-1-a04",
    },
    Edge {
        from: "preview",
        to: "invalid",
        code: "sm1214-1-a05",
    },
    Edge {
        from: "confirming",
        to: "invalid",
        code: "sm1214-1-a06",
    },
    Edge {
        from: "reviewing",
        to: "invalid",
        code: "sm1214-1-a07",
    },
    Edge {
        from: "running",
        to: "unknown",
        code: "sm1214-1-a08",
    },
    Edge {
        from: "running",
        to: "success",
        code: "sm1214-1-a09",
    },
    Edge {
        from: "unknown",
        to: "success",
        code: "sm1214-1-a10",
    },
    Edge {
        from: "running",
        to: "partial",
        code: "sm1214-1-a11",
    },
    Edge {
        from: "unknown",
        to: "partial",
        code: "sm1214-1-a12",
    },
    Edge {
        from: "running",
        to: "failed",
        code: "sm1214-1-a13",
    },
    Edge {
        from: "unknown",
        to: "failed",
        code: "sm1214-1-a14",
    },
];
pub const SM1215_EDGES: &[Edge] = &[
    Edge {
        from: "pending",
        to: "unknown",
        code: "sm1215-1-a01",
    },
    Edge {
        from: "pending",
        to: "success",
        code: "sm1215-1-a02",
    },
    Edge {
        from: "unknown",
        to: "success",
        code: "sm1215-1-a03",
    },
    Edge {
        from: "pending",
        to: "failed",
        code: "sm1215-1-a04",
    },
    Edge {
        from: "unknown",
        to: "failed",
        code: "sm1215-1-a05",
    },
];
pub const SM1217_EDGES: &[Edge] = &[
    Edge {
        from: "reserved",
        to: "unknown",
        code: "sm1217-1-a01",
    },
    Edge {
        from: "reserved",
        to: "settled",
        code: "sm1217-1-a02",
    },
    Edge {
        from: "unknown",
        to: "settled",
        code: "sm1217-1-a03",
    },
    Edge {
        from: "reserved",
        to: "released",
        code: "sm1217-1-a04",
    },
    Edge {
        from: "unknown",
        to: "released",
        code: "sm1217-1-a05",
    },
];
/// 接管进度由 accepted_at / ended_at 派生，不落状态列。
pub const SM1218_EDGES: &[Edge] = &[
    Edge {
        from: "waiting",
        to: "active",
        code: "sm1218-1-a01",
    },
    Edge {
        from: "active",
        to: "closed",
        code: "sm1218-1-a02",
    },
    Edge {
        from: "waiting",
        to: "closed",
        code: "sm1218-1-a03",
    },
];
pub const SM1219_EDGES: &[Edge] = &[Edge {
    from: "open",
    to: "done",
    code: "sm1219-1-a01",
}];

pub const ALL_EDGES: &[Edge] = &[
    SM1201_EDGES[0],
    SM1201_EDGES[1],
    SM1202_EDGES[0],
    SM1202_EDGES[1],
    SM1203_EDGES[0],
    SM1203_EDGES[1],
    SM1203_EDGES[2],
    SM1203_EDGES[3],
    SM1203_EDGES[4],
    SM1204_EDGES[0],
    SM1204_EDGES[1],
    SM1206_EDGES[0],
    SM1206_EDGES[1],
    SM1206_EDGES[2],
    SM1206_EDGES[3],
    SM1207_EDGES[0],
    SM1207_EDGES[1],
    SM1209_EDGES[0],
    SM1209_EDGES[1],
    SM1209_EDGES[2],
    SM1209_EDGES[3],
    SM1210_EDGES[0],
    SM1210_EDGES[1],
    SM1210_EDGES[2],
    SM1210_EDGES[3],
    SM1212_EDGES[0],
    SM1212_EDGES[1],
    SM1212_EDGES[2],
    SM1212_EDGES[3],
    SM1212_EDGES[4],
    SM1214_EDGES[0],
    SM1214_EDGES[1],
    SM1214_EDGES[2],
    SM1214_EDGES[3],
    SM1214_EDGES[4],
    SM1214_EDGES[5],
    SM1214_EDGES[6],
    SM1214_EDGES[7],
    SM1214_EDGES[8],
    SM1214_EDGES[9],
    SM1214_EDGES[10],
    SM1214_EDGES[11],
    SM1214_EDGES[12],
    SM1214_EDGES[13],
    SM1215_EDGES[0],
    SM1215_EDGES[1],
    SM1215_EDGES[2],
    SM1215_EDGES[3],
    SM1215_EDGES[4],
    SM1217_EDGES[0],
    SM1217_EDGES[1],
    SM1217_EDGES[2],
    SM1217_EDGES[3],
    SM1217_EDGES[4],
    SM1218_EDGES[0],
    SM1218_EDGES[1],
    SM1218_EDGES[2],
    SM1219_EDGES[0],
];

pub const TOOL_MODES: &[&str] = &["query", "draft", "confirm", "approve"];

/// 硬禁动作静态关键词（`method` 与 `permission` 都检查；任何档位与审批结果均不可豁免）。
const HARD_FORBIDDEN_TOKENS: &[&str] = &[
    "approve",
    "approval.decide",
    "wf.decide",
    "grant",
    "permission.grant",
    "role.assign",
    "assign_role",
    "transfer",
    "change_owner",
    "owner.change",
    "win",
    "deal.confirm",
    "opportunity.win",
    "contract.amount",
    "change_amount",
    "amount.update",
    "refund",
    "payment",
    "payout",
    "transfer_money",
    "charge",
    "writeoff",
    "settle",
    "commission",
    "bonus.pay",
    "ticket.close",
    "close_ticket",
    "delete.voucher",
    "voucher.delete",
    "voucher.reverse",
    "ledger.delete",
    "withdraw",
    "self_approve",
    "self_grant",
];

/// 系统已注册的安全业务入口（仅限只读/备注/草稿；不包含任何审批、授权、资金、归属或关单动作）。
const REGISTERED_METHODS: &[&str] = &[
    "ticket.note.update",
    "ticket.note.draft",
    "svc.ticket.note.update",
    "svc.ticket.note.draft",
    "crm.customer.note.update",
    "crm.customer.note.draft",
    "crm.follow.note.update",
    "crm.follow.note.draft",
    "crm.lead.note.update",
    "crm.lead.note.draft",
    "crm.opportunity.note.update",
    "crm.opportunity.note.draft",
    "crm.contact.note.update",
    "crm.contact.note.draft",
    "crm.intent.note.update",
    "crm.intent.note.draft",
    "ct.contract.note.draft",
    "kb.entry.draft",
    "knowledge.entry.draft",
];

pub fn is_hard_forbidden(raw: &str) -> bool {
    let s = raw.trim().to_ascii_lowercase();
    if s.is_empty() {
        return false;
    }
    HARD_FORBIDDEN_TOKENS.iter().any(|t| s.contains(t))
}

pub fn is_registered_method(method: &str) -> bool {
    REGISTERED_METHODS.contains(&method.trim().to_ascii_lowercase().as_str())
}

/// 防「批 100 执 99999」的审批快照字段：审批绑定消费前逐字段比对。
pub fn require_forbidden_rejection(code: &str) -> ApiError {
    ApiError::new(422, code, "该操作涉及高风险或禁止由智能助手办理的动作")
}

pub fn action_permission(resource: &str, act: &str) -> Option<&'static str> {
    Some(match (resource, act) {
        ("ai-agent", "sm1201-1-a01") => "api.12.035",
        ("ai-agent", "sm1201-1-a02") => "api.12.036",
        ("ai-model", "sm1202-1-a01") => "api.12.037",
        ("ai-model", "sm1202-1-a02") => "api.12.038",
        ("ai-version", "sm1203-1-a01") => "api.12.039",
        ("ai-version", "sm1203-1-a02") => "api.12.040",
        ("ai-version", "sm1203-1-a03") => "api.12.041",
        ("ai-version", "sm1203-1-a04") => "api.12.042",
        ("ai-version", "sm1203-1-a05") => "api.12.043",
        ("ai-channel", "sm1204-1-a01") => "api.12.044",
        ("ai-channel", "sm1204-1-a02") => "api.12.090",
        ("ai-egress", "sm1206-1-a03") => "api.12.089",
        ("ai-egress", "sm1206-1-a04") => "api.12.089",
        ("ai-tool", "sm1207-1-a01") => "api.12.045",
        ("ai-tool", "sm1207-1-a02") => "api.12.046",
        ("ai-conversation", "sm1209-1-a01") => "api.12.047",
        ("ai-conversation", "sm1209-1-a02") => "api.12.048",
        ("ai-feedback", "sm1219-1-a01") => "api.12.049",
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn edge_counts_match_58_and_14_machines() {
        assert_eq!(ALL_EDGES.len(), 58);
        let total = [
            SM1201_EDGES.len(),
            SM1202_EDGES.len(),
            SM1203_EDGES.len(),
            SM1204_EDGES.len(),
            SM1206_EDGES.len(),
            SM1207_EDGES.len(),
            SM1209_EDGES.len(),
            SM1210_EDGES.len(),
            SM1212_EDGES.len(),
            SM1214_EDGES.len(),
            SM1215_EDGES.len(),
            SM1217_EDGES.len(),
            SM1218_EDGES.len(),
            SM1219_EDGES.len(),
        ];
        assert_eq!(total.iter().sum::<usize>(), 58);
        assert_eq!(total.len(), 14);
    }

    #[test]
    fn sm1214_a05_is_preview_to_invalid() {
        let a05 = SM1214_EDGES
            .iter()
            .find(|e| e.code == "sm1214-1-a05")
            .expect("sm1214-1-a05");
        assert_eq!((a05.from, a05.to), ("preview", "invalid"));
    }

    #[test]
    fn hard_forbidden_blocks_all_high_risk_categories() {
        for m in [
            "wf_task.approve",
            "iam.grant_role",
            "crm.customer.transfer",
            "crm.opportunity.win",
            "ct.contract.change_amount",
            "fin.refund.create",
            "fin.payment.create",
            "fin.commission.pay",
            "svc.ticket.close",
            "fin.voucher.delete",
        ] {
            assert!(is_hard_forbidden(m), "应命中硬禁: {m}");
        }
        assert!(!is_hard_forbidden("ticket.note.update"));
        assert!(is_registered_method("ticket.note.update"));
        assert!(!is_registered_method("biz.hang.fire"));
    }
}
