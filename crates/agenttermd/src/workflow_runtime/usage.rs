//! Bounded parsing of authoritative CLI completion envelopes. Never persist
//! provider responses, model text, API keys or the original event stream.

use super::*;
use agentterm_core::automation::{CliTokenUsage, LeaseOwnerRole, RunUsageAttempt};
use serde_json::Value;
use std::io::{BufRead, BufReader};

const MAX_EVENT_BYTES: usize = 256 * 1024;
const MAX_COUNTER: u64 = 1_000_000_000_000;

#[derive(Default)]
pub(crate) struct CliOutput {
    pub(crate) category: Option<&'static str>,
    pub(crate) usage: Option<CliTokenUsage>,
    pub(crate) review: Option<(ReviewDecision, String)>,
}

fn counter(value: &Value, name: &str) -> Option<u64> {
    value
        .get(name)?
        .as_u64()
        .filter(|count| *count <= MAX_COUNTER)
}

fn optional_counter(value: &Value, name: &str) -> Option<Option<u64>> {
    match value.get(name) {
        Some(_) => Some(Some(counter(value, name)?)),
        None => Some(None),
    }
}

fn parse_usage(cli: ManagedCli, event: &Value) -> Option<CliTokenUsage> {
    let usage = &event["usage"];
    let input = counter(usage, "input_tokens")?;
    let output = counter(usage, "output_tokens")?;
    let (input, cached) = match cli {
        ManagedCli::Codex => (input, optional_counter(usage, "cached_input_tokens")?),
        ManagedCli::Claude => {
            // Claude reports uncached input and cache components separately.
            let read = optional_counter(usage, "cache_read_input_tokens")?;
            let write = optional_counter(usage, "cache_creation_input_tokens")?;
            (
                input
                    .checked_add(read.unwrap_or(0))?
                    .checked_add(write.unwrap_or(0))?,
                read,
            )
        }
    };
    if input > MAX_COUNTER || cached.is_some_and(|count| count > input) {
        return None;
    }
    Some(CliTokenUsage {
        input_tokens: input,
        output_tokens: output,
        cached_input_tokens: cached,
    })
}

pub(super) fn collect_output(
    stream: impl Read,
    cli: Option<ManagedCli>,
    reviewer: bool,
) -> CliOutput {
    let Some(cli) = cli else {
        return CliOutput {
            category: Some(classify_cli_stream(stream)),
            ..Default::default()
        };
    };
    let mut reader = BufReader::new(stream);
    let mut output = CliOutput {
        category: Some("CLI_NONZERO_EXIT"),
        ..Default::default()
    };
    let mut line = Vec::new();
    let mut overflow = false;
    let mut completed = false;
    let mut invalid = false;
    let mut last_review = None;
    loop {
        let buffer = match reader.fill_buf() {
            Ok(buffer) => buffer,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(_) => {
                invalid = true;
                break;
            }
        };
        if buffer.is_empty() {
            break;
        }
        let end = buffer.iter().position(|byte| *byte == b'\n');
        let take = end.map_or(buffer.len(), |index| index + 1);
        if !overflow && line.len() + take <= MAX_EVENT_BYTES {
            line.extend_from_slice(&buffer[..take]);
        } else {
            overflow = true;
            line.clear();
        }
        reader.consume(take);
        if end.is_none() {
            continue;
        }
        if !overflow {
            consume_event(
                &line,
                cli,
                reviewer,
                &mut output,
                &mut last_review,
                &mut completed,
                &mut invalid,
            );
        } else {
            invalid = true;
        }
        line.clear();
        overflow = false;
    }
    if overflow {
        invalid = true;
    }
    if !line.is_empty() && !overflow {
        consume_event(
            &line,
            cli,
            reviewer,
            &mut output,
            &mut last_review,
            &mut completed,
            &mut invalid,
        );
    }
    if invalid || !completed {
        output.usage = None;
    }
    output.review = if completed && !invalid {
        last_review
    } else {
        None
    };
    output
}

fn consume_event(
    line: &[u8],
    cli: ManagedCli,
    reviewer: bool,
    output: &mut CliOutput,
    last_review: &mut Option<(ReviewDecision, String)>,
    completed: &mut bool,
    invalid: &mut bool,
) {
    let Ok(event) = serde_json::from_slice::<Value>(line) else {
        if !line.iter().all(u8::is_ascii_whitespace) {
            if reviewer {
                // A corrupted event may contain a later review decision.
                *invalid = true;
            }
            if output.category == Some("CLI_NONZERO_EXIT") {
                output.category = Some(classify_cli_error(&String::from_utf8_lossy(line)));
            }
        }
        return;
    };
    let event_type = event["type"].as_str();
    if reviewer
        && (event_type.is_none_or(|kind| kind.trim().is_empty())
            || *completed
            || matches!(event_type, Some("error" | "turn.failed")))
    {
        *invalid = true;
    }
    if matches!(event_type, Some("error" | "turn.failed"))
        && output.category == Some("CLI_NONZERO_EXIT")
    {
        output.category = Some(classify_cli_error(&String::from_utf8_lossy(line)));
    }
    if reviewer && cli == ManagedCli::Codex && event_type == Some("item.completed") {
        match event["item"]["type"].as_str() {
            Some("agent_message") => {
                let Some(text) = event["item"]["text"].as_str() else {
                    *invalid = true;
                    return;
                };
                *last_review = parse_review_envelope(text).ok();
            }
            Some(kind) if !kind.trim().is_empty() => {}
            _ => *invalid = true,
        }
    }
    let terminal = match cli {
        ManagedCli::Codex => event_type == Some("turn.completed"),
        ManagedCli::Claude => event_type == Some("result"),
    };
    if !terminal {
        return;
    }
    if *completed {
        *invalid = true;
        return;
    }
    *completed = true;
    output.usage = parse_usage(cli, &event);
    if reviewer && cli == ManagedCli::Claude {
        *last_review = if event["is_error"].as_bool() != Some(false) {
            None
        } else {
            event["result"]
                .as_str()
                .and_then(|text| parse_review_envelope(text).ok())
        };
    }
}

// One random launch identity is used even when a CLI retries in the same lease
// epoch. Register only after the process identity is attached to that lease.
pub(super) fn register_usage(
    context: &RunContext,
    child: &mut ManagedChild,
    loop_index: u32,
    lease_epoch: u64,
    reviewer: bool,
) {
    let mut random = [0_u8; 16];
    if getrandom::fill(&mut random).is_err() {
        eprintln!("AgentTerm usage identity unavailable");
        return;
    }
    let attempt_id = random
        .iter()
        .map(|byte| format!("{byte:02x}"))
        .collect::<String>();
    match context.service.begin_run_usage(RunUsageAttempt {
        attempt_id: attempt_id.clone(),
        run_id: context.run_id.clone(),
        loop_index,
        lease_epoch,
        role: if reviewer {
            LeaseOwnerRole::ReviewerSnapshot
        } else {
            LeaseOwnerRole::Coder
        },
        cli: if reviewer {
            context.reviewer_cli
        } else {
            context.coder_cli
        },
        pid: child.pid(),
        process_started_at: child.start_ts(),
        recorded_at: now_millis(),
        usage: None,
        finished: false,
    }) {
        Ok(()) => child.usage_attempt_id = Some(attempt_id),
        Err(error) => eprintln!(
            "AgentTerm usage attempt registration failed: {}",
            error.code
        ),
    }
}

pub(super) fn finish_usage(service: &BoardService, child: &mut ManagedChild) -> CliOutput {
    let output = child.take_cli_output().unwrap_or_default();
    if let Some(attempt_id) = child.usage_attempt_id.take()
        && let Err(error) = service.finish_run_usage(attempt_id, output.usage)
    {
        eprintln!(
            "AgentTerm usage receipt could not be persisted: {}",
            error.code
        );
    }
    output
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn structured_usage_ignores_nested_model_claims_and_normalizes_cache() {
        let codex = br#"{"type":"item.completed","item":{"type":"agent_message","text":"{\"decision\":\"APPROVE\",\"summary\":\"verified\"}","usage":{"input_tokens":100000}}}
{"type":"turn.completed","usage":{"input_tokens":20,"cached_input_tokens":5,"output_tokens":7}}"#;
        let output = collect_output(&codex[..], Some(ManagedCli::Codex), true);
        assert_eq!(
            output.usage,
            Some(CliTokenUsage {
                input_tokens: 20,
                output_tokens: 7,
                cached_input_tokens: Some(5)
            })
        );
        assert_eq!(output.review.unwrap().0, ReviewDecision::Approve);
        let claude = br#"{"type":"result","is_error":false,"result":"ok","usage":{"input_tokens":3,"output_tokens":5,"cache_creation_input_tokens":7,"cache_read_input_tokens":11}}"#;
        let output = collect_output(&claude[..], Some(ManagedCli::Claude), false);
        assert_eq!(
            output.usage,
            Some(CliTokenUsage {
                input_tokens: 21,
                output_tokens: 5,
                cached_input_tokens: Some(11)
            })
        );
    }

    #[test]
    fn structured_review_requires_an_intact_event_stream() {
        let approved = serde_json::json!({
            "type": "item.completed",
            "item": {
                "type": "agent_message",
                "text": r#"{"decision":"APPROVE","summary":"verified"}"#
            }
        });
        let completed =
            r#"{"type":"turn.completed","usage":{"input_tokens":20,"output_tokens":7}}"#;
        for bad in [
            "{",
            "null",
            "{}",
            r#"{"type":" "}"#,
            r#"{"type":"item.completed"}"#,
            r#"{"type":"item.completed","item":{"type":""}}"#,
            r#"{"type":"item.completed","item":{"type":"agent_message"}}"#,
            r#"{"type":"turn.failed"}"#,
            r#"{"type":"error"}"#,
            completed,
        ] {
            for stream in [
                format!("{bad}\n{approved}\n{completed}"),
                format!("{approved}\n{bad}\n{completed}"),
                format!("{approved}\n{completed}\n{bad}"),
            ] {
                let output = collect_output(stream.as_bytes(), Some(ManagedCli::Codex), true);
                assert!(output.review.is_none());
                assert!(output.usage.is_none());
            }
        }
        let stream = format!("{approved}\n{completed}\n{approved}");
        assert!(
            collect_output(stream.as_bytes(), Some(ManagedCli::Codex), true)
                .review
                .is_none()
        );
        let tool = r#"{"type":"item.completed","item":{"type":"command_execution"}}"#;
        let stream = format!("{approved}\n\n{tool}\n{completed}\n");
        let output = collect_output(stream.as_bytes(), Some(ManagedCli::Codex), true);
        assert_eq!(output.review.unwrap().0, ReviewDecision::Approve);
    }

    #[test]
    fn claude_reviewer_requires_a_successful_intact_result() {
        let mut result = serde_json::json!({
            "type": "result",
            "is_error": false,
            "result": r#"{"decision":"APPROVE","summary":"verified"}"#,
            "usage": {"input_tokens": 3, "output_tokens": 5}
        });
        let successful = result.to_string();
        result["is_error"] = true.into();
        let failed = result.to_string();
        result["is_error"] = "false".into();
        let invalid_status = result.to_string();
        result.as_object_mut().unwrap().remove("is_error");
        let missing_status = result.to_string();
        for stream in [
            format!("{successful}\n{{"),
            format!("{{\n{successful}"),
            failed,
            invalid_status,
            missing_status,
        ] {
            assert!(
                collect_output(stream.as_bytes(), Some(ManagedCli::Claude), true)
                    .review
                    .is_none()
            );
        }
        let output = collect_output(successful.as_bytes(), Some(ManagedCli::Claude), true);
        assert_eq!(output.review.unwrap().0, ReviewDecision::Approve);
    }

    #[test]
    fn malformed_or_duplicate_receipts_remain_unknown() {
        for line in [
            r#"{"type":"turn.completed","usage":{"input_tokens":2,"cached_input_tokens":3,"output_tokens":1}}"#,
            r#"{"type":"turn.completed","usage":{"input_tokens":-1,"output_tokens":1}}"#,
            r#"{"type":"turn.completed","usage":{"input_tokens":1}}"#,
            "ordinary model text",
        ] {
            assert!(
                collect_output(line.as_bytes(), Some(ManagedCli::Codex), false)
                    .usage
                    .is_none()
            );
        }
        let event = r#"{"type":"turn.completed","usage":{"input_tokens":1,"output_tokens":1}}"#;
        assert!(
            collect_output(
                format!("{event}\n{event}").as_bytes(),
                Some(ManagedCli::Codex),
                false
            )
            .usage
            .is_none()
        );
        assert!(
            collect_output(event.as_bytes(), None, false)
                .usage
                .is_none()
        );
    }
}
