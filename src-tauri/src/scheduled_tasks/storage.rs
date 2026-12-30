use std::path::Path;

use sha2::{Digest, Sha256};

use crate::journal;

use super::*;

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub(crate) struct StoreRecord {
    schema: u32,
    revision: u64,
    tasks: Vec<ScheduledTask>,
    sha256: String,
}

pub(crate) fn read_store(path: &Path) -> Result<Vec<ScheduledTask>, String> {
    Ok(read_locked(path)?.1)
}

pub(crate) fn write_store(path: &Path, tasks: &[ScheduledTask]) -> Result<(), String> {
    validate_tasks(tasks)?;
    let _lock = lock_store(path)?;
    let existing_len = if journal::regular_or_missing(path).map_err(storage_error)? {
        path.metadata().map_err(storage_error)?.len()
    } else {
        0
    };
    let (revision, _) = read_existing(path)?;
    let next_revision = revision
        .checked_add(1)
        .ok_or_else(|| "定时任务版本号已耗尽".to_string())?;
    let mut stored_tasks = tasks.to_vec();
    let line = loop {
        let record = StoreRecord {
            schema: 1,
            revision: next_revision,
            sha256: hash(next_revision, &stored_tasks)?,
            tasks: stored_tasks.clone(),
        };
        let mut line = serde_json::to_vec(&record).map_err(|_| "定时任务无法保存".to_string())?;
        line.push(b'\n');
        if line.len() as u64 <= STORE_BYTES {
            break line;
        }
        let mut to_remove = (line.len() as u64 - STORE_BYTES)
            .div_ceil((OUTPUT_LIMIT + 256) as u64)
            .max(1) as usize;
        while to_remove > 0 {
            let index = stored_tasks
                .iter()
                .enumerate()
                .filter(|(_, task)| !task.runs.is_empty())
                .max_by_key(|(_, task)| task.runs.len())
                .map(|(index, _)| index)
                .ok_or_else(|| "定时任务有效内容超过 1 MiB，请减少任务数量".to_string())?;
            stored_tasks[index].runs.pop();
            to_remove -= 1;
        }
    };
    if existing_len.saturating_add(line.len() as u64) > STORE_BYTES {
        journal::replace_and_archive(path, &line).map_err(storage_error)?;
        Ok(())
    } else {
        journal::append(path, &line, existing_len == 0).map_err(storage_error)
    }
}

pub(crate) fn read_locked(path: &Path) -> Result<(u64, Vec<ScheduledTask>), String> {
    let _lock = lock_store(path)?;
    read_existing(path)
}

pub(crate) fn read_existing(path: &Path) -> Result<(u64, Vec<ScheduledTask>), String> {
    if !path.exists() {
        return Ok((0, Vec::new()));
    }
    if !journal::regular_or_missing(path).map_err(storage_error)? {
        return Ok((0, Vec::new()));
    }
    let bytes = journal::read_bytes(path, journal::HARD_READ_LIMIT).map_err(storage_error)?;
    if bytes.is_empty() {
        return Ok((0, Vec::new()));
    }
    let text = std::str::from_utf8(&bytes).map_err(|_| "定时任务存储不是有效文本".to_string())?;
    // A crash mid-append can leave a torn final line (or no trailing newline).
    // Only the tail may be dropped; anything damaged in the middle still fails
    // closed, and the original file is archived before any repair is written.
    let complete = bytes.ends_with(b"\n");
    let lines: Vec<&str> = text.split('\n').collect();
    let line_count = if complete {
        lines.len().saturating_sub(1)
    } else {
        lines.len()
    };
    let mut revision = None;
    let mut tasks = Vec::new();
    let mut torn_tail = !complete;
    for (index, line) in lines.iter().take(line_count).enumerate() {
        let is_last = index + 1 == line_count;
        // Only an unparseable final line counts as a torn write. A line that
        // parses but fails schema/revision/digest is tampering or corruption,
        // and must fail closed instead of silently rolling back to the previous
        // revision (which could resurrect a deleted task).
        let record: StoreRecord = match serde_json::from_str(line) {
            Ok(record) => record,
            Err(_) => {
                if is_last {
                    torn_tail = true;
                    break;
                }
                return Err("定时任务存储校验失败".into());
            }
        };
        if record.schema != 1
            || !journal::revision_follows(revision, record.revision)
            || !digest_matches(&record)?
        {
            return Err("定时任务存储校验失败".into());
        }
        validate_tasks(&record.tasks)?;
        revision = Some(record.revision);
        tasks = record.tasks;
    }
    if torn_tail && let Err(error) = repair_store(path, revision, &tasks) {
        eprintln!("AgentTerm could not repair the scheduled task journal: {error}");
    }
    Ok((revision.unwrap_or_default(), tasks))
}

/// Rewrite the journal as a single canonical record after dropping a torn tail.
/// The caller already holds the store lock; the damaged file is archived by
/// `replace_and_archive` instead of being deleted.
pub(crate) fn repair_store(
    path: &Path,
    revision: Option<u64>,
    tasks: &[ScheduledTask],
) -> Result<(), String> {
    let revision = revision.unwrap_or_default().max(1);
    let record = StoreRecord {
        schema: 1,
        revision,
        sha256: hash(revision, tasks)?,
        tasks: tasks.to_vec(),
    };
    let mut line = serde_json::to_vec(&record).map_err(|_| "定时任务无法保存".to_string())?;
    line.push(b'\n');
    journal::replace_and_archive(path, &line).map_err(storage_error)?;
    Ok(())
}

pub(crate) fn lock_store(path: &Path) -> Result<journal::JournalLock, String> {
    journal::lock(&journal::companion(path, ".lock"), true)
        .map_err(|_| "定时任务正被另一操作使用，请重试".to_string())
}

pub(crate) fn hash(revision: u64, tasks: &[ScheduledTask]) -> Result<String, String> {
    let bytes =
        serde_json::to_vec(&(revision, tasks)).map_err(|_| "定时任务无法校验".to_string())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

// 0.2.0-rc.8 always serialized approval_pending, so records it wrote hash
// differently from the current canonical form. Accept both without rewriting
// history: new writes stay canonical, old lines keep validating.
pub(crate) fn digest_matches(record: &StoreRecord) -> Result<bool, String> {
    if record.sha256 == hash(record.revision, &record.tasks)? {
        return Ok(true);
    }
    if record.tasks.iter().any(|task| {
        task.git_head.is_some() || task.last_event_at_ms.is_some() || task.git_event_error.is_some()
    }) {
        return Ok(false);
    }
    Ok(record.sha256 == hash_with_approval_field(record.revision, &record.tasks)?)
}

pub(crate) fn hash_with_approval_field(
    revision: u64,
    tasks: &[ScheduledTask],
) -> Result<String, String> {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct ApprovalFieldTask<'a> {
        id: &'a str,
        name: &'a str,
        project_path: &'a str,
        tool_id: &'a str,
        model: Option<&'a str>,
        prompt: &'a str,
        #[serde(skip_serializing_if = "Option::is_none")]
        playbook: Option<&'a ScheduledTaskPlaybook>,
        interval_minutes: u64,
        #[serde(skip_serializing_if = "Option::is_none")]
        schedule: Option<&'a ScheduleSpec>,
        timeout_minutes: u64,
        enabled: bool,
        approval_pending: bool,
        next_run_at_ms: u64,
        runs: &'a [ScheduledRun],
        #[serde(skip_serializing_if = "Option::is_none")]
        source_session_id: Option<&'a str>,
    }

    let stored: Vec<ApprovalFieldTask> = tasks
        .iter()
        .map(|task| ApprovalFieldTask {
            id: &task.id,
            name: &task.name,
            project_path: &task.project_path,
            tool_id: &task.tool_id,
            model: task.model.as_deref(),
            prompt: &task.prompt,
            playbook: task.playbook.as_ref(),
            interval_minutes: task.interval_minutes,
            schedule: task.schedule.as_ref(),
            timeout_minutes: task.timeout_minutes,
            enabled: task.enabled,
            approval_pending: task.approval_pending,
            next_run_at_ms: task.next_run_at_ms,
            runs: &task.runs,
            source_session_id: task.source_session_id.as_deref(),
        })
        .collect();
    let bytes =
        serde_json::to_vec(&(revision, &stored)).map_err(|_| "定时任务无法校验".to_string())?;
    Ok(format!("{:x}", Sha256::digest(bytes)))
}

pub(crate) fn validate_tasks(tasks: &[ScheduledTask]) -> Result<(), String> {
    if tasks.len() > TASK_LIMIT {
        return Err("定时任务数量超过上限".into());
    }
    let mut seen = std::collections::HashSet::new();
    for task in tasks {
        if let Some(schedule) = task.schedule.as_ref() {
            validate_schedule(schedule)?;
        }
        if !seen.insert(&task.id)
            || task
                .git_head
                .as_deref()
                .is_some_and(|head| !valid_head(head))
            || (is_autopilot_task(task) && task.playbook.is_some())
            || (is_head_rule(task)
                && task.next_run_at_ms != u64::MAX
                && (task.git_head.is_none() || task.last_event_at_ms.is_none()))
            || task.runs.len() > RUN_LIMIT
            || (task.schedule.is_none()
                && !(MIN_INTERVAL_MINUTES..=MAX_INTERVAL_MINUTES).contains(&task.interval_minutes))
        {
            return Err("定时任务记录无效".into());
        }
        if let Some(binding) = task.playbook.as_ref() {
            validate_task_playbook(binding, &task.prompt)?;
        }
        for run in &task.runs {
            if let Some(binding) = run.playbook.as_ref() {
                validate_run_playbook(binding)?;
            }
        }
    }
    Ok(())
}

pub(crate) fn storage_error(error: std::io::Error) -> String {
    format!("定时任务存储读写失败：{error}")
}
