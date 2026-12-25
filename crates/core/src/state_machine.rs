#[derive(Debug, Clone, Copy)]
pub struct Transition {
    pub code: &'static str,
    pub from: &'static str,
    pub to: &'static str,
}

#[derive(Debug, Clone, Copy)]
pub struct StateMachine {
    pub id: &'static str,
    pub field: &'static str,
    pub transitions: &'static [Transition],
}

/// 按状态机与当前状态查找指定动作编码；未定义动作或来源状态不匹配一律拒绝。
pub fn find_transition<'a>(
    machine: &'a StateMachine,
    current: &str,
    action_code: &str,
) -> Option<&'a Transition> {
    machine
        .transitions
        .iter()
        .find(|t| t.code.eq_ignore_ascii_case(action_code) && t.from == current)
}

#[cfg(test)]
mod tests {
    use super::*;

    const T: &[Transition] = &[
        Transition {
            code: "SM1501-1-A01",
            from: "true",
            to: "false",
        },
        Transition {
            code: "SM1501-1-A02",
            from: "false",
            to: "true",
        },
    ];
    const M: StateMachine = StateMachine {
        id: "SM1501-1",
        field: "active",
        transitions: T,
    };

    #[test]
    fn finds_only_valid_source_state() {
        assert_eq!(
            find_transition(&M, "true", "SM1501-1-A01").map(|t| t.to),
            Some("false")
        );
        assert!(find_transition(&M, "false", "SM1501-1-A01").is_none());
        assert!(find_transition(&M, "true", "SM1501-1-A99").is_none());
    }
}
