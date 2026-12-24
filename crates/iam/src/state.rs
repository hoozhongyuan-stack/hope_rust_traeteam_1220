use hope_core::{StateMachine, Transition};

const fn t(code: &'static str, from: &'static str, to: &'static str) -> Transition {
    Transition { code, from, to }
}

/// SM0901-1 组织部门 state
pub const SM0901_1: StateMachine = StateMachine {
    id: "SM0901-1",
    field: "state",
    transitions: &[
        t("SM0901-1-A01", "active", "disabled"),
        t("SM0901-1-A02", "disabled", "active"),
    ],
};

/// SM0903-1 岗位 active
pub const SM0903_1: StateMachine = StateMachine {
    id: "SM0903-1",
    field: "active",
    transitions: &[
        t("SM0903-1-A01", "true", "false"),
        t("SM0903-1-A02", "false", "true"),
    ],
};

/// SM0905-1 员工档案 state
pub const SM0905_1: StateMachine = StateMachine {
    id: "SM0905-1",
    field: "state",
    transitions: &[
        t("SM0905-1-A01", "pending", "active"),
        t("SM0905-1-A02", "active", "leave"),
        t("SM0905-1-A03", "leave", "active"),
        t("SM0905-1-A04", "active", "departed"),
        t("SM0905-1-A05", "leave", "departed"),
    ],
};

/// SM0907-1 交接单 state
pub const SM0907_1: StateMachine = StateMachine {
    id: "SM0907-1",
    field: "state",
    transitions: &[
        t("SM0907-1-A01", "draft", "processing"),
        t("SM0907-1-A02", "processing", "done"),
    ],
};

/// SM0908-1 交接明细 state
pub const SM0908_1: StateMachine = StateMachine {
    id: "SM0908-1",
    field: "state",
    transitions: &[
        t("SM0908-1-A01", "pending", "accepted"),
        t("SM0908-1-A02", "pending", "failed"),
        t("SM0908-1-A03", "failed", "pending"),
    ],
};

/// SM0909-1 登录账号 state
pub const SM0909_1: StateMachine = StateMachine {
    id: "SM0909-1",
    field: "state",
    transitions: &[
        t("SM0909-1-A01", "pending", "active"),
        t("SM0909-1-A02", "active", "locked"),
        t("SM0909-1-A03", "locked", "active"),
        t("SM0909-1-A04", "pending", "disabled"),
        t("SM0909-1-A05", "active", "disabled"),
        t("SM0909-1-A06", "locked", "disabled"),
        t("SM0909-1-A07", "disabled", "pending"),
    ],
};

/// SM0916-1 角色 active
pub const SM0916_1: StateMachine = StateMachine {
    id: "SM0916-1",
    field: "active",
    transitions: &[
        t("SM0916-1-A01", "true", "false"),
        t("SM0916-1-A02", "false", "true"),
    ],
};

/// SM0101-1 官网站点 status（B1 仅站点登记与启停/维护/回收）
pub const SM0101_1: StateMachine = StateMachine {
    id: "SM0101-1",
    field: "status",
    transitions: &[
        t("SM0101-1-A01", "draft", "active"),
        t("SM0101-1-A02", "disabled", "active"),
        t("SM0101-1-A03", "maintenance", "active"),
        t("SM0101-1-A04", "active", "maintenance"),
        t("SM0101-1-A05", "active", "disabled"),
        t("SM0101-1-A06", "maintenance", "disabled"),
        t("SM0101-1-A07", "disabled", "recycled"),
        t("SM0101-1-A08", "draft", "recycled"),
        t("SM0101-1-A09", "recycled", "disabled"),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;
    use hope_core::find_transition;

    #[test]
    fn employee_state_machine_edges() {
        assert_eq!(
            find_transition(&SM0905_1, "pending", "SM0905-1-A01").map(|t| t.to),
            Some("active")
        );
        assert!(find_transition(&SM0905_1, "pending", "SM0905-1-A02").is_none());
        assert_eq!(
            find_transition(&SM0905_1, "leave", "SM0905-1-A05").map(|t| t.to),
            Some("departed")
        );
    }

    #[test]
    fn account_state_machine_edges() {
        assert_eq!(
            find_transition(&SM0909_1, "locked", "SM0909-1-A03").map(|t| t.to),
            Some("active")
        );
        assert!(find_transition(&SM0909_1, "disabled", "SM0909-1-A05").is_none());
    }
}
