use std::io::{Read, Write};

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    if args.first().map(String::as_str) == Some("--version") {
        println!("fixture-cli 0.0.0");
        return;
    }
    // The GUI session is launched with --session-id and must stay alive long
    // enough to be linked. The relay launches with -p and a prompt on stdin.
    if args.first().map(String::as_str) != Some("-p") {
        println!("fixture-cli: session holder, not Claude Code");
        std::thread::sleep(std::time::Duration::from_secs(25));
        return;
    }
    if std::env::var("AGENTTERM_FIXTURE_MODE").ok().as_deref() == Some("exit") {
        println!("fixture-cli: exiting without a report");
        std::process::exit(1);
    }
    let mut input = String::new();
    let _ = std::io::stdin().read_to_string(&mut input);
    let Some(report) = input
        .rsplit_once("response_contract=")
        .map(|(_, rest)| rest.trim())
        .filter(|report| report.starts_with('{') && report.ends_with('}'))
    else {
        println!("fixture-cli: prompt had no report contract");
        std::process::exit(1);
    };
    let report = reviewer_outcome(report);
    let session = dispatch_session(&report);
    let _ = write!(
        std::io::stdout(),
        "{{\"type\":\"result\",\"subtype\":\"success\",\"is_error\":false,\"session_id\":\"{session}\",\"result\":{report:?}}}"
    );
}

fn reviewer_outcome(report: &str) -> String {
    if std::env::var("AGENTTERM_FIXTURE_MODE").ok().as_deref() == Some("reject")
        && report.contains("\"role\":\"reviewer\"")
    {
        return report
            .replace("\"status\":\"pass\"", "\"status\":\"fail\"")
            .replace(
                "说明依据与限制；无法完成用 blocked，验收不通过用 fail",
                "验收不通过：依据不足，退回执行",
            );
    }
    report.to_string()
}

fn dispatch_session(report: &str) -> String {
    const KEY: &str = "\"dispatch_id\":\"";
    if let Some(start) = report.find(KEY) {
        let rest = &report[start + KEY.len()..];
        if let Some(end) = rest.find('"') {
            let id = &rest[..end];
            if !id.is_empty() && id.len() < 200 && !id.contains('\\') {
                return format!("fixture-{id}");
            }
        }
    }
    format!("fixture-pid-{}", std::process::id())
}
