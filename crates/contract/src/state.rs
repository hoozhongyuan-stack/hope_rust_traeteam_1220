use hope_core::{StateMachine, Transition};

const fn t(code: &'static str, from: &'static str, to: &'static str) -> Transition {
    Transition { code, from, to }
}

/// SM0301-1 ct_template.active（数据库详细设计 03.01）
pub const SM0301_1: StateMachine = StateMachine {
    id: "SM0301-1",
    field: "active",
    transitions: &[
        t("SM0301-1-A01", "false", "true"),
        t("SM0301-1-A02", "true", "false"),
    ],
};

/// SM0302-1 ct_contract.sign_state（03.02）
pub const SM0302_1: StateMachine = StateMachine {
    id: "SM0302-1",
    field: "sign_state",
    transitions: &[
        t("SM0302-1-A01", "unsigned", "partial"),
        t("SM0302-1-A02", "partial", "signed"),
        t("SM0302-1-A03", "partial", "unsigned"),
        t("SM0302-1-A04", "signed", "unsigned"),
    ],
};

/// SM0302-2 ct_contract.legal_state（03.02）
pub const SM0302_2: StateMachine = StateMachine {
    id: "SM0302-2",
    field: "legal_state",
    transitions: &[
        t("SM0302-2-A01", "draft", "pending"),
        t("SM0302-2-A02", "pending", "draft"),
        t("SM0302-2-A03", "pending", "active"),
        t("SM0302-2-A04", "active", "terminated"),
        t("SM0302-2-A05", "draft", "void"),
        t("SM0302-2-A06", "pending", "void"),
    ],
};

/// SM0302-3 ct_contract.delivery_state（03.02）
pub const SM0302_3: StateMachine = StateMachine {
    id: "SM0302-3",
    field: "delivery_state",
    transitions: &[
        t("SM0302-3-A01", "pending", "running"),
        t("SM0302-3-A02", "running", "paused"),
        t("SM0302-3-A03", "paused", "running"),
        t("SM0302-3-A04", "running", "completed"),
        t("SM0302-3-A05", "pending", "ended"),
        t("SM0302-3-A06", "running", "ended"),
        t("SM0302-3-A07", "paused", "ended"),
    ],
};

/// SM0303-1 ct_version.state（03.03）
pub const SM0303_1: StateMachine = StateMachine {
    id: "SM0303-1",
    field: "state",
    transitions: &[
        t("SM0303-1-A01", "draft", "review"),
        t("SM0303-1-A02", "review", "draft"),
        t("SM0303-1-A03", "review", "locked"),
        t("SM0303-1-A04", "locked", "active"),
        t("SM0303-1-A05", "active", "replaced"),
        t("SM0303-1-A06", "draft", "void"),
        t("SM0303-1-A07", "locked", "void"),
    ],
};

/// SM0305-1 ct_quote_use.state（03.05）
pub const SM0305_1: StateMachine = StateMachine {
    id: "SM0305-1",
    field: "state",
    transitions: &[
        t("SM0305-1-A01", "reserved", "active"),
        t("SM0305-1-A02", "reserved", "released"),
        t("SM0305-1-A03", "active", "released"),
    ],
};

/// SM0306-1 ct_party_sign.status（03.06）
pub const SM0306_1: StateMachine = StateMachine {
    id: "SM0306-1",
    field: "status",
    transitions: &[
        t("SM0306-1-A01", "pending", "signed"),
        t("SM0306-1-A02", "pending", "returned"),
        t("SM0306-1-A03", "pending", "review"),
        t("SM0306-1-A04", "signed", "review"),
        t("SM0306-1-A05", "review", "signed"),
        t("SM0306-1-A06", "review", "returned"),
    ],
};

/// SM0308-1 ct_change.status（03.08）
pub const SM0308_1: StateMachine = StateMachine {
    id: "SM0308-1",
    field: "status",
    transitions: &[
        t("SM0308-1-A01", "draft", "review"),
        t("SM0308-1-A02", "review", "draft"),
        t("SM0308-1-A03", "review", "signing"),
        t("SM0308-1-A04", "signing", "active"),
        t("SM0308-1-A05", "draft", "withdrawn"),
        t("SM0308-1-A06", "review", "withdrawn"),
    ],
};

/// SM0311-1 ct_delivery_job.state（03.11）
pub const SM0311_1: StateMachine = StateMachine {
    id: "SM0311-1",
    field: "state",
    transitions: &[
        t("SM0311-1-A01", "pending", "running"),
        t("SM0311-1-A02", "running", "done"),
        t("SM0311-1-A03", "unknown", "done"),
        t("SM0311-1-A04", "running", "unknown"),
        t("SM0311-1-A05", "running", "failed"),
        t("SM0311-1-A06", "unknown", "failed"),
        t("SM0311-1-A07", "failed", "pending"),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;
    use hope_core::find_transition;

    #[test]
    fn contract_state_machines_follow_matrix() {
        assert_eq!(
            find_transition(&SM0302_2, "pending", "SM0302-2-A03").map(|t| t.to),
            Some("active")
        );
        assert!(find_transition(&SM0302_2, "draft", "SM0302-2-A03").is_none());
        assert_eq!(
            find_transition(&SM0302_1, "signed", "SM0302-1-A04").map(|t| t.to),
            Some("unsigned")
        );
        assert_eq!(
            find_transition(&SM0303_1, "locked", "SM0303-1-A07").map(|t| t.to),
            Some("void")
        );
        assert_eq!(
            find_transition(&SM0308_1, "review", "SM0308-1-A03").map(|t| t.to),
            Some("signing")
        );
        assert_eq!(
            find_transition(&SM0311_1, "failed", "SM0311-1-A07").map(|t| t.to),
            Some("pending")
        );
        assert!(find_transition(&SM0305_1, "released", "SM0305-1-A03").is_none());
        assert!(find_transition(&SM0306_1, "returned", "SM0306-1-A05").is_none());
        assert!(find_transition(&SM0302_3, "completed", "SM0302-3-A06").is_none());
    }
}
