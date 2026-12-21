use crate::workflow_runtime::{
    REVIEW_OUTPUT_LIMIT, now_millis, parse_retry_after_ms, parse_review_envelope,
    read_bounded_tail, read_gate_request,
};
use agentterm_core::automation::ReviewDecision;
use std::fs;

#[test]
fn retry_after_header_seconds_are_parsed_into_milliseconds() {
    assert_eq!(
        parse_retry_after_ms("HTTP 429 retry-after: 12"),
        Some(12_000)
    );
    assert_eq!(
        parse_retry_after_ms("rate limit; try again in 45 seconds"),
        Some(45_000)
    );
    assert_eq!(parse_retry_after_ms("429 too many requests"), None);
}

#[test]
fn reviewer_output_requires_a_strong_decision_and_summary() {
    let parsed =
        parse_review_envelope("result:\n{\"decision\":\"REQUEST_CHANGES\",\"summary\":\"补测试\"}")
            .unwrap();
    assert_eq!(parsed.0, ReviewDecision::RequestChanges);
    assert_eq!(parsed.1, "补测试");
    assert!(parse_review_envelope("looks good").is_err());
    assert!(
        parse_review_envelope("{\"decision\":\"APPROVE\",\"summary\":\"ok\",\"extra\":true}")
            .is_err()
    );
    assert_eq!(
        parse_review_envelope("\u{1b}[32m{\"decision\":\"APPROVE\",\"summary\":\"ansi\"}\u{1b}[0m")
            .unwrap(),
        (ReviewDecision::Approve, "ansi".into())
    );
    assert_eq!(
        parse_review_envelope(
            "{\"decision\":\"REQUEST_CHANGES\",\"summary\":\"old\"}\n\
             {\"decision\":\"APPROVE\",\"summary\":\"latest\"}"
        )
        .unwrap(),
        (ReviewDecision::Approve, "latest".into())
    );
}

#[test]
fn bounded_output_keeps_the_tail_json() {
    let path = std::env::temp_dir().join(format!(
        "agentterm-review-tail-{}-{}.log",
        std::process::id(),
        now_millis()
    ));
    let suffix = "{\"decision\":\"APPROVE\",\"summary\":\"tail\"}";
    fs::write(&path, format!("{}{}", "x".repeat(80 * 1024), suffix)).unwrap();
    let output = read_bounded_tail(&path, REVIEW_OUTPUT_LIMIT).unwrap();
    assert!(output.ends_with(suffix));
    let _ = fs::remove_file(path);
}

#[test]
fn approval_gate_request_is_bounded_and_control_sequences_are_stripped() {
    let directory = std::env::temp_dir().join(format!(
        "agentterm-gate-request-{}-{}",
        std::process::id(),
        now_millis()
    ));
    fs::create_dir_all(&directory).unwrap();
    fs::write(
        directory.join("request-1.json"),
        serde_json::to_vec(&serde_json::json!({
            "actionType": "git_push",
            "command": "git push origin \u{1b}[31mmain\u{1b}[0m"
        }))
        .unwrap(),
    )
    .unwrap();
    let (request, file) = read_gate_request(&directory).unwrap();
    assert_eq!(request.action_type, "git_push");
    assert_eq!(request.command, "git push origin main");
    assert_eq!(file, "request-1.json");
    let _ = fs::remove_file(directory.join(file));
    let _ = fs::remove_dir(directory);
}
