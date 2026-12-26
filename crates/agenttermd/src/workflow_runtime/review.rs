//! Reviewer output envelope parsing, terminal-sequence stripping and
//! provider labels for workflow runs.
//!
//! Moved verbatim from `workflow_runtime/mod.rs`.

use std::path::Path;

use agentterm_core::automation::ReviewDecision;
use serde::Deserialize;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct ReviewEnvelope {
    decision: ReviewDecision,
    summary: String,
}

pub(super) fn parse_review_envelope(output: &str) -> Result<(ReviewDecision, String), ()> {
    let output = strip_terminal_sequences(output);
    for (start, _) in output.match_indices('{').rev() {
        let mut deserializer = serde_json::Deserializer::from_str(&output[start..]);
        let Ok(envelope) = ReviewEnvelope::deserialize(&mut deserializer) else {
            continue;
        };
        let summary = envelope.summary.trim();
        if !summary.is_empty() {
            return Ok((envelope.decision, truncate_chars(summary, 2_000)));
        }
    }
    Err(())
}

pub(super) fn strip_terminal_sequences(value: &str) -> String {
    let mut output = String::with_capacity(value.len());
    let mut chars = value.chars().peekable();
    while let Some(ch) = chars.next() {
        if ch == '\u{1b}' {
            if chars.peek().is_some_and(|next| *next == '[') {
                chars.next();
                for next in chars.by_ref() {
                    if ('@'..='~').contains(&next) {
                        break;
                    }
                }
            } else if chars.peek().is_some_and(|next| *next == ']') {
                chars.next();
                while let Some(next) = chars.next() {
                    if next == '\u{7}' {
                        break;
                    }
                    if next == '\u{1b}' && chars.peek().is_some_and(|end| *end == '\\') {
                        chars.next();
                        break;
                    }
                }
            } else {
                chars.next();
            }
            continue;
        }
        if ch.is_control() {
            if matches!(ch, '\n' | '\r' | '\t') {
                output.push(' ');
            }
            continue;
        }
        output.push(ch);
    }
    output
}

fn truncate_chars(value: &str, limit: usize) -> String {
    value.chars().take(limit).collect()
}

pub(super) fn provider_label(context: &super::RunContext, role: &str) -> String {
    let selected = if role == "coder" {
        context.coder_cli
    } else {
        context.reviewer_cli
    };
    if let Some(cli) = selected {
        return cli.as_str().into();
    }
    let upper = role.to_ascii_uppercase();
    let binary = std::env::var_os(format!("AGENTTERM_{upper}_BIN"))
        .or_else(|| std::env::var_os("AGENTTERM_CODER_BIN"))
        .unwrap_or_else(|| "codex".into());
    let stem = Path::new(&binary)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .filter(|stem| !stem.trim().is_empty())
        .unwrap_or("provider");
    stem.to_ascii_lowercase().chars().take(40).collect()
}
