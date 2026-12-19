use std::fs::{self, OpenOptions};
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use agentterm_core::automation::high_risk_action_type;

pub(crate) fn run(args: &[String]) -> Result<(), String> {
    if args.first().is_some_and(|arg| arg == "--approval-git-push") {
        let _ = gate_loop("git_push", "git push", true)?;
        return Ok(());
    }
    let separator = args.iter().position(|arg| arg == "--");
    let options = &args[..separator.unwrap_or(args.len())];
    let tool_args = separator
        .map(|index| &args[index + 1..])
        .unwrap_or_default();
    let real = option_value(options, "--real")?;
    let name = option_value(options, "--name")?;
    let command = if tool_args.is_empty() {
        name.to_string()
    } else {
        format!("{name} {}", tool_args.join(" "))
    };
    if let Some(action_type) = high_risk_action_type(&command)
        && gate_loop(action_type, &command, false)?
    {
        return execute(real, tool_args, true);
    }
    execute(real, tool_args, false)
}

fn option_value<'a>(args: &'a [String], name: &str) -> Result<&'a str, String> {
    args.windows(2)
        .find_map(|pair| (pair[0] == name).then_some(pair[1].as_str()))
        .ok_or_else(|| format!("审批门禁缺少 {name} 参数"))
}

fn normalize(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn gate_loop(action_type: &str, command: &str, allow_push_prefix: bool) -> Result<bool, String> {
    if consume_approval(command, allow_push_prefix) {
        return Ok(true);
    }
    queue_request(action_type, command)?;
    loop {
        std::thread::sleep(Duration::from_secs(60));
    }
}

fn consume_approval(command: &str, allow_push_prefix: bool) -> bool {
    let Ok(approved) = std::env::var("AGENTTERM_APPROVED_COMMAND") else {
        return false;
    };
    let approved = normalize(&approved);
    let expected = normalize(command);
    let allowed = approved == expected
        || (allow_push_prefix
            && approved.strip_prefix("git ").is_some_and(|value| {
                value == expected
                    || value.strip_prefix("push ").is_some()
                    || value.ends_with(" push")
                    || value.contains(" push ")
            }));
    if !allowed {
        return false;
    }
    let Some(use_file) = std::env::var_os("AGENTTERM_APPROVAL_USE_FILE") else {
        return false;
    };
    matches!(
        OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(use_file),
        Ok(_)
    )
}

fn queue_request(action_type: &str, command: &str) -> Result<(), String> {
    let directory = std::env::var_os("AGENTTERM_APPROVAL_REQUEST_DIR")
        .map(PathBuf::from)
        .ok_or_else(|| "审批门禁缺少请求目录".to_string())?;
    fs::create_dir_all(&directory).map_err(|error| error.to_string())?;
    let timestamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis();
    let file_name = format!("request-{}-{timestamp}.json", std::process::id());
    let temporary = directory.join(format!(".{file_name}.tmp"));
    let payload = serde_json::to_vec(&serde_json::json!({
        "actionType": action_type,
        "command": command
    }))
    .map_err(|error| error.to_string())?;
    fs::write(&temporary, payload).map_err(|error| error.to_string())?;
    fs::rename(&temporary, directory.join(file_name)).map_err(|error| error.to_string())
}

fn execute(real: &str, args: &[String], approved: bool) -> Result<(), String> {
    let mut command = Command::new(real);
    command
        .args(args)
        .stdin(Stdio::inherit())
        .stdout(Stdio::inherit())
        .stderr(Stdio::inherit());
    if approved {
        command.env("AGENTTERM_APPROVAL_IN_PROGRESS", "1");
    }
    let status = command
        .status()
        .map_err(|error| format!("无法启动受控命令 {real}：{error}"))?;
    std::process::exit(status.code().unwrap_or(1));
}

#[cfg(test)]
mod tests {
    use super::{consume_approval, normalize};
    use agentterm_core::automation::high_risk_action_type;
    use std::fs;
    use std::sync::Mutex;

    static ENV_LOCK: Mutex<()> = Mutex::new(());

    #[test]
    fn helper() {
        let mut args = std::env::args().skip_while(|arg| arg != "--");
        if args.next().is_none() {
            return;
        }
        super::run(&args.collect::<Vec<_>>()).unwrap();
    }

    #[test]
    fn gate_classifies_only_real_high_risk_invocations() {
        assert_eq!(
            high_risk_action_type("git push origin main"),
            Some("git_push")
        );
        assert_eq!(
            high_risk_action_type("gh pr create --fill"),
            Some("gh_pr_create")
        );
        assert_eq!(high_risk_action_type("git status"), None);
        assert_eq!(normalize("git   push\torigin main"), "git push origin main");
    }

    #[test]
    fn an_approved_command_is_consumed_exactly_once() {
        let _lock = ENV_LOCK.lock().unwrap();
        let marker = std::env::temp_dir().join(format!(
            "agentterm-approval-marker-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let previous_command = std::env::var_os("AGENTTERM_APPROVED_COMMAND");
        let previous_marker = std::env::var_os("AGENTTERM_APPROVAL_USE_FILE");
        unsafe {
            std::env::set_var("AGENTTERM_APPROVED_COMMAND", "git push origin feat/pr3");
            std::env::set_var("AGENTTERM_APPROVAL_USE_FILE", &marker);
        }
        assert!(!consume_approval("git push origin main", false));
        assert!(consume_approval("git push origin feat/pr3", false));
        assert!(!consume_approval("git push origin feat/pr3", false));
        let _ = fs::remove_file(&marker);
        unsafe {
            match previous_command {
                Some(value) => std::env::set_var("AGENTTERM_APPROVED_COMMAND", value),
                None => std::env::remove_var("AGENTTERM_APPROVED_COMMAND"),
            }
            match previous_marker {
                Some(value) => std::env::set_var("AGENTTERM_APPROVAL_USE_FILE", value),
                None => std::env::remove_var("AGENTTERM_APPROVAL_USE_FILE"),
            }
        }
    }
}
