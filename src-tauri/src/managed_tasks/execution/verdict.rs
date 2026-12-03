use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub(crate) enum CheckStatus {
    Passed,
    Failed,
    Blocked,
}

pub(crate) fn aggregate(exit_code: i32, statuses: &[CheckStatus]) -> CheckStatus {
    if statuses.is_empty() {
        return CheckStatus::Blocked;
    }
    if statuses.contains(&CheckStatus::Blocked) {
        return CheckStatus::Blocked;
    }
    if statuses.contains(&CheckStatus::Failed) {
        return CheckStatus::Failed;
    }
    if exit_code == 0 {
        CheckStatus::Passed
    } else {
        CheckStatus::Blocked
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_statuses_and_non_zero_exit_are_blocked() {
        assert_eq!(aggregate(0, &[]), CheckStatus::Blocked);
        assert_eq!(aggregate(1, &[]), CheckStatus::Blocked);
        assert_eq!(aggregate(1, &[CheckStatus::Passed]), CheckStatus::Blocked);
    }

    #[test]
    fn failed_assertion_cannot_pass_on_zero_exit() {
        assert_eq!(aggregate(0, &[CheckStatus::Failed]), CheckStatus::Failed);
        assert_eq!(
            aggregate(0, &[CheckStatus::Passed, CheckStatus::Failed]),
            CheckStatus::Failed
        );
    }

    #[test]
    fn all_passed_succeeds_and_blocked_takes_precedence() {
        assert_eq!(
            aggregate(0, &[CheckStatus::Passed, CheckStatus::Passed]),
            CheckStatus::Passed
        );
        assert_eq!(
            aggregate(0, &[CheckStatus::Failed, CheckStatus::Blocked]),
            CheckStatus::Blocked
        );
        assert_eq!(
            aggregate(1, &[CheckStatus::Blocked, CheckStatus::Passed]),
            CheckStatus::Blocked
        );
    }
}
