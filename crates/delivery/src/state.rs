use hope_core::{StateMachine, Transition};

const fn t(code: &'static str, from: &'static str, to: &'static str) -> Transition {
    Transition { code, from, to }
}

/// SM0401-1 pm_project.status（数据库详细设计 04.01）
pub const SM0401_1: StateMachine = StateMachine {
    id: "SM0401-1",
    field: "status",
    transitions: &[
        t("SM0401-1-A01", "draft", "planned"),
        t("SM0401-1-A02", "planned", "running"),
        t("SM0401-1-A03", "running", "review"),
        t("SM0401-1-A04", "review", "running"),
        t("SM0401-1-A05", "review", "accepted"),
        t("SM0401-1-A06", "accepted", "archived"),
        t("SM0401-1-A07", "running", "paused"),
        t("SM0401-1-A08", "paused", "running"),
        t("SM0401-1-A09", "draft", "ended"),
        t("SM0401-1-A10", "planned", "ended"),
        t("SM0401-1-A11", "running", "ended"),
        t("SM0401-1-A12", "paused", "ended"),
        t("SM0401-1-A13", "review", "ended"),
    ],
};

/// SM0404-1 pm_template.active（04.04）
pub const SM0404_1: StateMachine = StateMachine {
    id: "SM0404-1",
    field: "active",
    transitions: &[
        t("SM0404-1-A01", "false", "true"),
        t("SM0404-1-A02", "true", "false"),
    ],
};

/// SM0405-1 pm_milestone.result（04.05）
pub const SM0405_1: StateMachine = StateMachine {
    id: "SM0405-1",
    field: "result",
    transitions: &[
        t("SM0405-1-A01", "pending", "reached"),
        t("SM0405-1-A02", "reached", "revoked"),
        t("SM0405-1-A03", "pending", "cancelled"),
    ],
};

/// SM0406-1 pm_requirement.state（04.06）
pub const SM0406_1: StateMachine = StateMachine {
    id: "SM0406-1",
    field: "state",
    transitions: &[
        t("SM0406-1-A01", "pending", "included"),
        t("SM0406-1-A02", "pending", "change"),
        t("SM0406-1-A03", "pending", "rejected"),
    ],
};

/// SM0407-1 pm_task.state（04.07）
pub const SM0407_1: StateMachine = StateMachine {
    id: "SM0407-1",
    field: "state",
    transitions: &[
        t("SM0407-1-A01", "todo", "running"),
        t("SM0407-1-A02", "running", "blocked"),
        t("SM0407-1-A03", "blocked", "running"),
        t("SM0407-1-A04", "running", "verifying"),
        t("SM0407-1-A05", "verifying", "done"),
        t("SM0407-1-A06", "verifying", "running"),
        t("SM0407-1-A07", "todo", "cancelled"),
        t("SM0407-1-A08", "running", "cancelled"),
        t("SM0407-1-A09", "blocked", "cancelled"),
    ],
};

/// SM0411-1 pm_change.status（04.11）
pub const SM0411_1: StateMachine = StateMachine {
    id: "SM0411-1",
    field: "status",
    transitions: &[
        t("SM0411-1-A01", "draft", "review"),
        t("SM0411-1-A02", "review", "draft"),
        t("SM0411-1-A03", "review", "customer"),
        t("SM0411-1-A04", "review", "running"),
        t("SM0411-1-A05", "customer", "running"),
        t("SM0411-1-A06", "customer", "draft"),
        t("SM0411-1-A07", "running", "closed"),
    ],
};

/// SM0412-1 pm_defect.status（04.12）
pub const SM0412_1: StateMachine = StateMachine {
    id: "SM0412-1",
    field: "status",
    transitions: &[
        t("SM0412-1-A01", "open", "retest"),
        t("SM0412-1-A02", "reopened", "retest"),
        t("SM0412-1-A03", "retest", "closed"),
        t("SM0412-1-A04", "retest", "reopened"),
        t("SM0412-1-A05", "closed", "reopened"),
    ],
};

/// SM0413-1 pm_deployment.result（04.13）
pub const SM0413_1: StateMachine = StateMachine {
    id: "SM0413-1",
    field: "result",
    transitions: &[
        t("SM0413-1-A01", "planned", "running"),
        t("SM0413-1-A02", "running", "success"),
        t("SM0413-1-A03", "running", "failed"),
        t("SM0413-1-A04", "failed", "rolled_back"),
        t("SM0413-1-A05", "success", "rolled_back"),
    ],
};

/// SM0415-1 pm_acceptance.conclusion（04.15）
pub const SM0415_1: StateMachine = StateMachine {
    id: "SM0415-1",
    field: "conclusion",
    transitions: &[
        t("SM0415-1-A01", "pending", "passed"),
        t("SM0415-1-A02", "pending", "returned"),
        t("SM0415-1-A03", "passed", "revoked"),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;
    use hope_core::find_transition;

    #[test]
    fn project_states_follow_matrix() {
        assert_eq!(
            find_transition(&SM0401_1, "draft", "SM0401-1-A01").map(|t| t.to),
            Some("planned")
        );
        assert_eq!(
            find_transition(&SM0401_1, "review", "SM0401-1-A04").map(|t| t.to),
            Some("running")
        );
        assert_eq!(
            find_transition(&SM0401_1, "review", "SM0401-1-A13").map(|t| t.to),
            Some("ended")
        );
        assert!(find_transition(&SM0401_1, "archived", "SM0401-1-A06").is_none());
        assert!(find_transition(&SM0401_1, "accepted", "SM0401-1-A09").is_none());
        assert_eq!(
            find_transition(&SM0407_1, "blocked", "SM0407-1-A09").map(|t| t.to),
            Some("cancelled")
        );
        assert_eq!(
            find_transition(&SM0411_1, "customer", "SM0411-1-A06").map(|t| t.to),
            Some("draft")
        );
        assert_eq!(
            find_transition(&SM0413_1, "success", "SM0413-1-A05").map(|t| t.to),
            Some("rolled_back")
        );
        assert!(find_transition(&SM0415_1, "revoked", "SM0415-1-A03").is_none());
        assert_eq!(
            find_transition(&SM0405_1, "reached", "SM0405-1-A02").map(|t| t.to),
            Some("revoked")
        );
    }
}
