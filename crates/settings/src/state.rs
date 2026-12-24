use hope_core::{StateMachine, Transition};

const fn t(code: &'static str, from: &'static str, to: &'static str) -> Transition {
    Transition { code, from, to }
}

/// SM1501-1 签约主体 active
pub const SM1501_1: StateMachine = StateMachine {
    id: "SM1501-1",
    field: "active",
    transitions: &[
        t("SM1501-1-A01", "true", "false"),
        t("SM1501-1-A02", "false", "true"),
    ],
};

/// SM1505-1 参数版本 state
pub const SM1505_1: StateMachine = StateMachine {
    id: "SM1505-1",
    field: "state",
    transitions: &[
        t("SM1505-1-A01", "draft", "scheduled"),
        t("SM1505-1-A02", "scheduled", "canceled"),
        t("SM1505-1-A03", "scheduled", "active"),
        t("SM1505-1-A04", "scheduled", "expired"),
        t("SM1505-1-A05", "active", "expired"),
    ],
};

/// SM1510-1 字典项 active
pub const SM1510_1: StateMachine = StateMachine {
    id: "SM1510-1",
    field: "active",
    transitions: &[
        t("SM1510-1-A01", "true", "false"),
        t("SM1510-1-A02", "false", "true"),
    ],
};

#[cfg(test)]
mod tests {
    use super::*;
    use hope_core::find_transition;

    #[test]
    fn setting_state_machine_edges() {
        assert_eq!(
            find_transition(&SM1505_1, "draft", "SM1505-1-A01").map(|t| t.to),
            Some("scheduled")
        );
        assert!(find_transition(&SM1505_1, "draft", "SM1505-1-A03").is_none());
        assert_eq!(
            find_transition(&SM1505_1, "active", "SM1505-1-A05").map(|t| t.to),
            Some("expired")
        );
    }
}
