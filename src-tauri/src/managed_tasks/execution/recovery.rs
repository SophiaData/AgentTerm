//! Classification of interrupted owned worker attempts.
//!
//! Status evidence only: nothing here mutates files, signals a process, or
//! performs a takeover. `terminal_exit` is a separately verified durable host
//! receipt; the live process is still probed so a stale or forged receipt and
//! PID reuse cannot produce a false completion. A parent receipt never proves
//! descendants are gone; takeover relies on the bounded runner's containment.

use serde::Serialize;

use crate::task_document::ProcessIdentity;
use crate::task_process::ProcessObservation;

pub(super) struct AttemptEvidence {
    pub item_id: String,
    pub dispatch_id: String,
    pub process: Option<ProcessIdentity>,
    pub terminal_exit: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Observation {
    Exited,
    Alive,
    Reused,
    Unknown,
    MissingIdentity,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct RecoveryItem {
    pub item_id: String,
    pub dispatch_id: String,
    pub observation: Observation,
    pub terminal_exit: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Assessment {
    pub items: Vec<RecoveryItem>,
    pub all_terminal: bool,
}

pub(super) fn assess(evidence: &[AttemptEvidence]) -> Assessment {
    assess_with(evidence, &crate::task_process::observe_process)
}

fn assess_with(
    evidence: &[AttemptEvidence],
    observe: &impl Fn(&ProcessIdentity) -> ProcessObservation,
) -> Assessment {
    let items: Vec<RecoveryItem> = evidence
        .iter()
        .map(|attempt| RecoveryItem {
            item_id: attempt.item_id.clone(),
            dispatch_id: attempt.dispatch_id.clone(),
            observation: match &attempt.process {
                None => Observation::MissingIdentity,
                Some(identity) => classify(observe(identity)),
            },
            terminal_exit: attempt.terminal_exit,
        })
        .collect();

    // Nonempty is required: an empty batch is never evidence of completion.
    let all_terminal = !items.is_empty()
        && items
            .iter()
            .all(|item| item.terminal_exit && item.observation == Observation::Exited);

    Assessment {
        items,
        all_terminal,
    }
}

fn classify(observed: ProcessObservation) -> Observation {
    match observed {
        ProcessObservation::Exited => Observation::Exited,
        ProcessObservation::Alive => Observation::Alive,
        ProcessObservation::Reused => Observation::Reused,
        ProcessObservation::Unknown => Observation::Unknown,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn identity() -> ProcessIdentity {
        ProcessIdentity {
            pid: 42,
            executable: "fixture".into(),
            start_token: None,
        }
    }

    fn one(
        process: Option<ProcessIdentity>,
        terminal_exit: bool,
        seen: ProcessObservation,
    ) -> Assessment {
        let evidence = AttemptEvidence {
            item_id: "item".into(),
            dispatch_id: "dispatch".into(),
            process,
            terminal_exit,
        };
        assess_with(&[evidence], &|_| seen)
    }

    #[test]
    fn completes_only_when_receipt_and_probe_both_report_exit() {
        let done = one(Some(identity()), true, ProcessObservation::Exited);
        assert!(done.all_terminal);
        assert_eq!(done.items[0].item_id, "item");
        assert_eq!(done.items[0].observation, Observation::Exited);
        assert!(!one(Some(identity()), false, ProcessObservation::Exited).all_terminal);
    }

    #[test]
    fn missing_identity_is_never_complete() {
        let item = one(None, true, ProcessObservation::Exited);
        assert!(!item.all_terminal);
        assert_eq!(item.items[0].observation, Observation::MissingIdentity);
    }

    #[test]
    fn live_reused_or_unknown_blocks_completion_even_with_receipt() {
        for seen in [
            ProcessObservation::Alive,
            ProcessObservation::Reused,
            ProcessObservation::Unknown,
        ] {
            assert!(!one(Some(identity()), true, seen).all_terminal);
        }
    }

    #[test]
    fn empty_evidence_is_not_complete() {
        let empty = assess_with(&[], &|_| ProcessObservation::Exited);
        assert!(empty.items.is_empty());
        assert!(!empty.all_terminal);
    }
}
