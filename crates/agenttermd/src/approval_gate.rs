use std::fs::{self, OpenOptions};
use std::io::Read;
use std::path::PathBuf;
use std::process::{Command, Stdio};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use agentterm_core::automation::high_risk_action_type;

pub(crate) fn run(args: &[String]) -> Result<(), String> {
    if args.first().is_some_and(|arg| arg == "--approval-git-push") {
        let command = push_hook_command(args)?;
        let _ = gate_loop("git_push", &command, true)?;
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

fn push_hook_command(args: &[String]) -> Result<String, String> {
    let remote = args
        .get(1)
        .filter(|value| !value.trim().is_empty())
        .ok_or_else(|| "pre-push hook 缺少 remote 参数".to_string())?;
    if args.get(2).is_none() {
        return Err("pre-push hook 缺少 remote URL 参数".into());
    }
    let mut input = String::new();
    std::io::stdin()
        .read_to_string(&mut input)
        .map_err(|error| format!("无法读取 pre-push ref 输入：{error}"))?;
    let refs = input
        .lines()
        .filter_map(|line| line.split_whitespace().nth(2))
        .filter(|target| !target.is_empty())
        .collect::<Vec<_>>();
    if refs.is_empty() {
        return Err("pre-push hook 缺少目标 ref".into());
    }
    Ok(format!("git push {remote} {}", refs.join(" ")))
}

fn gate_loop(action_type: &str, command: &str, allow_push_prefix: bool) -> Result<bool, String> {
    if consume_approval(action_type, command, allow_push_prefix) {
        return Ok(true);
    }
    queue_request(action_type, command)?;
    let deadline = Instant::now() + approval_timeout();
    loop {
        if !parent_process_alive() {
            return Err("审批门禁父进程已退出".into());
        }
        if Instant::now() >= deadline {
            return Err("审批门禁等待超时".into());
        }
        std::thread::sleep(Duration::from_secs(1));
    }
}

fn consume_approval(action_type: &str, command: &str, allow_push_prefix: bool) -> bool {
    if std::env::var("AGENTTERM_APPROVED_ACTION_TYPE")
        .ok()
        .as_deref()
        != Some(action_type)
    {
        return false;
    }
    let Ok(approved_epoch) = std::env::var("AGENTTERM_APPROVED_LEASE_EPOCH") else {
        return false;
    };
    let Ok(lease_epoch) = std::env::var("AGENTTERM_LEASE_EPOCH") else {
        return false;
    };
    if approved_epoch.trim().is_empty()
        || lease_epoch.trim().is_empty()
        || approved_epoch != lease_epoch
    {
        return false;
    }
    let Ok(approved) = std::env::var("AGENTTERM_APPROVED_COMMAND") else {
        return false;
    };
    let approved = normalize(&approved);
    let expected = normalize(command);
    let allowed = approved == expected && (!allow_push_prefix || expected.starts_with("git push "));
    if !allowed {
        return false;
    }
    let Some(use_file) = std::env::var_os("AGENTTERM_APPROVAL_USE_FILE") else {
        return false;
    };
    OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(use_file)
        .is_ok()
}

fn approval_timeout() -> Duration {
    std::env::var("AGENTTERM_APPROVAL_TIMEOUT_SECS")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .filter(|value| *value > 0)
        .map(Duration::from_secs)
        .unwrap_or_else(|| Duration::from_secs(1_800))
}

fn parent_process_alive() -> bool {
    #[cfg(unix)]
    {
        unsafe { libc::getppid() > 1 }
    }
    #[cfg(not(unix))]
    {
        true
    }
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
    use std::time::Duration;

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
        let previous_action = std::env::var_os("AGENTTERM_APPROVED_ACTION_TYPE");
        let previous_epoch = std::env::var_os("AGENTTERM_LEASE_EPOCH");
        let previous_approved_epoch = std::env::var_os("AGENTTERM_APPROVED_LEASE_EPOCH");
        unsafe {
            std::env::set_var("AGENTTERM_APPROVED_COMMAND", "git push origin feat/pr3");
            std::env::set_var("AGENTTERM_APPROVAL_USE_FILE", &marker);
        }
        unsafe {
            std::env::set_var("AGENTTERM_APPROVED_ACTION_TYPE", "git_push");
            std::env::remove_var("AGENTTERM_LEASE_EPOCH");
            std::env::remove_var("AGENTTERM_APPROVED_LEASE_EPOCH");
        }
        assert!(!consume_approval(
            "git_push",
            "git push origin feat/pr3",
            false
        ));
        unsafe {
            std::env::set_var("AGENTTERM_LEASE_EPOCH", "7");
        }
        assert!(!consume_approval(
            "git_push",
            "git push origin feat/pr3",
            false
        ));
        unsafe {
            std::env::remove_var("AGENTTERM_LEASE_EPOCH");
            std::env::set_var("AGENTTERM_APPROVED_LEASE_EPOCH", "7");
        }
        assert!(!consume_approval(
            "git_push",
            "git push origin feat/pr3",
            false
        ));
        unsafe {
            std::env::set_var("AGENTTERM_LEASE_EPOCH", "");
            std::env::set_var("AGENTTERM_APPROVED_LEASE_EPOCH", "");
        }
        assert!(!consume_approval(
            "git_push",
            "git push origin feat/pr3",
            false
        ));
        unsafe {
            std::env::set_var("AGENTTERM_LEASE_EPOCH", "7");
            std::env::set_var("AGENTTERM_APPROVED_LEASE_EPOCH", "7");
        }
        assert!(!consume_approval(
            "gh_pr_create",
            "git push origin feat/pr3",
            false
        ));
        unsafe {
            std::env::set_var("AGENTTERM_LEASE_EPOCH", "8");
        }
        assert!(!consume_approval(
            "git_push",
            "git push origin feat/pr3",
            false
        ));
        unsafe {
            std::env::set_var("AGENTTERM_LEASE_EPOCH", "7");
        }
        assert!(!consume_approval("git_push", "git push origin main", false));
        assert!(consume_approval(
            "git_push",
            "git push origin feat/pr3",
            false
        ));
        assert!(!consume_approval(
            "git_push",
            "git push origin feat/pr3",
            false
        ));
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
            for (name, value) in [
                ("AGENTTERM_APPROVED_ACTION_TYPE", previous_action),
                ("AGENTTERM_LEASE_EPOCH", previous_epoch),
                ("AGENTTERM_APPROVED_LEASE_EPOCH", previous_approved_epoch),
            ] {
                match value {
                    Some(value) => std::env::set_var(name, value),
                    None => std::env::remove_var(name),
                }
            }
        }
    }

    #[test]
    fn push_hook_accepts_only_a_real_git_push_command() {
        let _lock = ENV_LOCK.lock().unwrap();
        let marker = std::env::temp_dir().join(format!(
            "agentterm-approval-marker-push-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let previous = [
            std::env::var_os("AGENTTERM_APPROVED_COMMAND"),
            std::env::var_os("AGENTTERM_APPROVED_ACTION_TYPE"),
            std::env::var_os("AGENTTERM_APPROVED_LEASE_EPOCH"),
            std::env::var_os("AGENTTERM_LEASE_EPOCH"),
            std::env::var_os("AGENTTERM_APPROVAL_USE_FILE"),
        ];
        unsafe {
            std::env::set_var("AGENTTERM_APPROVED_ACTION_TYPE", "git_push");
            std::env::set_var("AGENTTERM_APPROVED_LEASE_EPOCH", "9");
            std::env::set_var("AGENTTERM_LEASE_EPOCH", "9");
            std::env::set_var("AGENTTERM_APPROVAL_USE_FILE", &marker);
        }
        for command in [
            "git rebase origin main echo push",
            "git branch push",
            "git push upstream refs/heads/main",
            "git push origin refs/heads/other",
        ] {
            unsafe {
                std::env::set_var("AGENTTERM_APPROVED_COMMAND", command);
            }
            assert!(!consume_approval(
                "git_push",
                "git push origin refs/heads/main",
                true
            ));
        }
        unsafe {
            std::env::set_var(
                "AGENTTERM_APPROVED_COMMAND",
                "git push origin refs/heads/main",
            );
        }
        assert!(consume_approval(
            "git_push",
            "git push origin refs/heads/main",
            true
        ));
        let _ = fs::remove_file(&marker);
        unsafe {
            for (name, value) in [
                ("AGENTTERM_APPROVED_COMMAND", previous[0].clone()),
                ("AGENTTERM_APPROVED_ACTION_TYPE", previous[1].clone()),
                ("AGENTTERM_APPROVED_LEASE_EPOCH", previous[2].clone()),
                ("AGENTTERM_LEASE_EPOCH", previous[3].clone()),
                ("AGENTTERM_APPROVAL_USE_FILE", previous[4].clone()),
            ] {
                match value {
                    Some(value) => std::env::set_var(name, value),
                    None => std::env::remove_var(name),
                }
            }
        }
    }

    #[test]
    fn approval_timeout_never_accepts_a_non_positive_override() {
        let _lock = ENV_LOCK.lock().unwrap();
        let previous = std::env::var_os("AGENTTERM_APPROVAL_TIMEOUT_SECS");
        unsafe {
            std::env::set_var("AGENTTERM_APPROVAL_TIMEOUT_SECS", "0");
        }
        assert_eq!(super::approval_timeout(), Duration::from_secs(1_800));
        unsafe {
            match previous {
                Some(value) => std::env::set_var("AGENTTERM_APPROVAL_TIMEOUT_SECS", value),
                None => std::env::remove_var("AGENTTERM_APPROVAL_TIMEOUT_SECS"),
            }
        }
    }

    #[test]
    fn gate_loop_returns_after_a_short_timeout() {
        let _lock = ENV_LOCK.lock().unwrap();
        let request_dir = std::env::temp_dir().join(format!(
            "agentterm-approval-timeout-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        let previous = [
            std::env::var_os("AGENTTERM_APPROVAL_REQUEST_DIR"),
            std::env::var_os("AGENTTERM_APPROVAL_TIMEOUT_SECS"),
            std::env::var_os("AGENTTERM_APPROVED_COMMAND"),
            std::env::var_os("AGENTTERM_APPROVED_ACTION_TYPE"),
            std::env::var_os("AGENTTERM_LEASE_EPOCH"),
            std::env::var_os("AGENTTERM_APPROVED_LEASE_EPOCH"),
        ];
        unsafe {
            std::env::set_var("AGENTTERM_APPROVAL_REQUEST_DIR", &request_dir);
            std::env::set_var("AGENTTERM_APPROVAL_TIMEOUT_SECS", "1");
            std::env::remove_var("AGENTTERM_APPROVED_COMMAND");
            std::env::remove_var("AGENTTERM_APPROVED_ACTION_TYPE");
            std::env::remove_var("AGENTTERM_LEASE_EPOCH");
            std::env::remove_var("AGENTTERM_APPROVED_LEASE_EPOCH");
        }
        let error =
            super::gate_loop("git_push", "git push origin refs/heads/main", false).unwrap_err();
        assert!(error.contains("超时"));
        let _ = fs::remove_dir_all(&request_dir);
        unsafe {
            for (name, value) in [
                ("AGENTTERM_APPROVAL_REQUEST_DIR", previous[0].clone()),
                ("AGENTTERM_APPROVAL_TIMEOUT_SECS", previous[1].clone()),
                ("AGENTTERM_APPROVED_COMMAND", previous[2].clone()),
                ("AGENTTERM_APPROVED_ACTION_TYPE", previous[3].clone()),
                ("AGENTTERM_LEASE_EPOCH", previous[4].clone()),
                ("AGENTTERM_APPROVED_LEASE_EPOCH", previous[5].clone()),
            ] {
                match value {
                    Some(value) => std::env::set_var(name, value),
                    None => std::env::remove_var(name),
                }
            }
        }
    }
}
