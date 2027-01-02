use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

use self::ExternalSessionHistoryUnavailableReason::{InvalidMetadata, LimitExceeded};
use super::cli_history::parse_rfc3339_ms;

const MIN_SESSION_ID_BYTES: usize = 8;
const MAX_SESSION_ID_BYTES: usize = 128;
const MAX_PROJECT_PATH_BYTES: usize = 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ExternalSessionHistoryUnavailableReason {
    RootMissing,
    RootUnreadable,
    RootInvalid,
    InvalidMetadata,
    LimitExceeded,
    LinkOrReparse,
    Conflict,
    UnsupportedPlatform,
}

/// Parses a Codex `session_meta` first line already read into memory.
/// `payload.timestamp` must be an RFC3339 string accepted by the existing parser.
pub(crate) fn parse_codex_session_meta_first_line(
    line: &str,
    max_bytes: usize,
) -> Result<(String, String, u64), ExternalSessionHistoryUnavailableReason> {
    if line.is_empty() {
        return Err(InvalidMetadata);
    }
    if line.len() > max_bytes {
        return Err(LimitExceeded);
    }
    if line.chars().any(char::is_control) {
        return Err(InvalidMetadata);
    }

    let value: Value = serde_json::from_str(line).map_err(|_| InvalidMetadata)?;
    let object = value.as_object().ok_or(InvalidMetadata)?;
    if object.get("type").and_then(Value::as_str) != Some("session_meta") {
        return Err(InvalidMetadata);
    }
    let payload = object
        .get("payload")
        .and_then(Value::as_object)
        .ok_or(InvalidMetadata)?;
    let session_id = payload
        .get("id")
        .and_then(Value::as_str)
        .ok_or(InvalidMetadata)?;
    let project_path = payload
        .get("cwd")
        .and_then(Value::as_str)
        .ok_or(InvalidMetadata)?;
    let timestamp = payload
        .get("timestamp")
        .and_then(Value::as_str)
        .ok_or(InvalidMetadata)?;

    validate_session_id(session_id)?;
    validate_project_path(project_path)?;
    let started_at_ms = parse_rfc3339_ms(timestamp).ok_or(InvalidMetadata)?;
    Ok((
        session_id.to_string(),
        project_path.to_string(),
        started_at_ms,
    ))
}

// Conservative temporary rule; re-check the CLI session ID contract before wiring.
fn validate_session_id(value: &str) -> Result<(), ExternalSessionHistoryUnavailableReason> {
    if !(MIN_SESSION_ID_BYTES..=MAX_SESSION_ID_BYTES).contains(&value.len()) {
        return Err(InvalidMetadata);
    }
    let valid = value
        .bytes()
        .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'.' | b'_' | b'-' | b':'));
    if !valid {
        return Err(InvalidMetadata);
    }
    Ok(())
}

fn validate_project_path(value: &str) -> Result<(), ExternalSessionHistoryUnavailableReason> {
    if value.is_empty() || value.chars().any(char::is_control) || !Path::new(value).is_absolute() {
        return Err(InvalidMetadata);
    }
    if value.len() > MAX_PROJECT_PATH_BYTES {
        return Err(LimitExceeded);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const VALID_ID: &str = "codex-1234";
    const VALID_TIMESTAMP: &str = "2026-11-27T03:00:04.000Z";
    const VALID_MS: u64 = 1795748404000;
    #[cfg(windows)]
    const VALID_CWD: &str = r"C:\work\agentterm";
    #[cfg(not(windows))]
    const VALID_CWD: &str = "/work/agentterm";

    fn meta_line(payload: Value) -> String {
        json!({"type": "session_meta", "payload": payload}).to_string()
    }

    fn valid_meta_line() -> String {
        meta_line(json!({"id": VALID_ID, "cwd": VALID_CWD, "timestamp": VALID_TIMESTAMP}))
    }

    #[test]
    fn parses_codex_session_meta_with_rfc3339_timestamp() {
        assert_eq!(parse_rfc3339_ms(VALID_TIMESTAMP), Some(VALID_MS));

        let line = valid_meta_line();
        let (session_id, project_path, started_at_ms) =
            parse_codex_session_meta_first_line(&line, line.len()).unwrap();
        assert_eq!(
            (session_id.as_str(), project_path.as_str(), started_at_ms),
            (VALID_ID, VALID_CWD, VALID_MS)
        );
    }

    #[test]
    fn rejects_second_message_line_without_leaking_body_sentinel() {
        let line = format!(
            "{}\n{{\"type\":\"message\",\"text\":\"BODY_SENTINEL\"}}",
            valid_meta_line()
        );
        let error = parse_codex_session_meta_first_line(&line, 4096).unwrap_err();
        assert_eq!(error, InvalidMetadata);
        let debug = format!("{error:?}");
        let serialized = serde_json::to_string(&error).unwrap();
        assert!(!debug.contains("BODY_SENTINEL"));
        assert!(!serialized.contains("BODY_SENTINEL"));
    }

    #[test]
    fn rejects_invalid_inputs_with_fixed_reasons() {
        let control_cwd = format!("{VALID_CWD}\0");
        let invalid_lines = [
            "".to_string(),
            "{".to_string(),
            "[1, 2, 3]".to_string(),
            json!({"type": "session_meta"}).to_string(),
            json!({"payload": {}}).to_string(),
            json!({"type": "event_msg", "payload": {}}).to_string(),
            json!({"type": "session_meta", "payload": []}).to_string(),
        ]
        .into_iter()
        .chain(
            [
                json!({"id": VALID_ID, "cwd": VALID_CWD}),
                json!({"id": VALID_ID, "timestamp": VALID_TIMESTAMP}),
                json!({"id": 42, "cwd": VALID_CWD, "timestamp": VALID_TIMESTAMP}),
                json!({"id": VALID_ID, "cwd": "relative/project", "timestamp": VALID_TIMESTAMP}),
                json!({"id": VALID_ID, "cwd": control_cwd, "timestamp": VALID_TIMESTAMP}),
                json!({"id": "short", "cwd": VALID_CWD, "timestamp": VALID_TIMESTAMP}),
                json!({"id": "codex-id!", "cwd": VALID_CWD, "timestamp": VALID_TIMESTAMP}),
                json!({"id": VALID_ID, "cwd": VALID_CWD, "timestamp": VALID_MS}),
                json!({"id": VALID_ID, "cwd": VALID_CWD, "timestamp": "not-a-time"}),
            ]
            .into_iter()
            .map(meta_line),
        );
        for line in invalid_lines {
            assert_eq!(
                parse_codex_session_meta_first_line(&line, 4096),
                Err(InvalidMetadata)
            );
        }

        let mut long_cwd = VALID_CWD.to_string();
        long_cwd.push_str(&"a".repeat(MAX_PROJECT_PATH_BYTES + 1 - long_cwd.len()));
        let long_line =
            meta_line(json!({"id": VALID_ID, "cwd": long_cwd, "timestamp": VALID_TIMESTAMP}));
        assert_eq!(
            parse_codex_session_meta_first_line(&long_line, 4096),
            Err(LimitExceeded)
        );
        let valid_line = valid_meta_line();
        assert_eq!(
            parse_codex_session_meta_first_line(&valid_line, valid_line.len() - 1),
            Err(LimitExceeded)
        );
    }
}
