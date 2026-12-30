use super::playbooks::{PlaybookParameter, PlaybookParameterKind};
use super::{PlaybookDraft, PlaybookTaskBindingDraft, ScheduleSpec, ScheduledTaskDraft, Scheduler};
use chrono::{TimeZone, Timelike};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::BTreeMap;
use std::fs;
use std::io::Write;
use std::path::Path;

#[test]
fn scheduled_commands_leave_permissions_to_each_agent() {
    let suffix = if cfg!(windows) { ".exe" } else { "" };
    let claude_name = format!("claude{suffix}");
    let codex_name = format!("codex{suffix}");
    let agy_name = format!("agy{suffix}");
    let claude = super::command_for_tool(Path::new(&claude_name), "claude", None)
        .unwrap()
        .1;
    assert!(claude.iter().any(|arg| arg == "--print"));
    assert!(!claude.iter().any(|arg| {
        arg.contains("permission") || arg.contains("sandbox") || arg.contains("dangerously")
    }));

    let codex = super::command_for_tool(Path::new(&codex_name), "codex", None)
        .unwrap()
        .1;
    assert!(codex.iter().any(|arg| arg == "exec"));
    assert!(!codex.iter().any(|arg| {
        arg.contains("sandbox") || arg.contains("skip-git") || arg.contains("dangerously")
    }));

    let agy = super::command_for_tool(Path::new(&agy_name), "agy", None)
        .unwrap()
        .1;
    assert!(agy.iter().any(|arg| arg == "--print"));
    assert!(
        !agy.iter()
            .any(|arg| { arg == "--mode" || arg == "--sandbox" || arg.contains("dangerously") })
    );
}

#[test]
fn daily_schedule_targets_the_next_local_clock_time() {
    let next = super::next_daily(super::now_ms(), 9, 30).unwrap();
    let local = chrono::Local
        .timestamp_millis_opt(next as i64)
        .single()
        .unwrap();
    assert_eq!(local.hour(), 9);
    assert_eq!(local.minute(), 30);
    assert!(next > super::now_ms());
}

#[test]
fn daily_schedule_skips_a_nonexistent_dst_clock_time() {
    use chrono::TimeZone;
    let timezone = chrono_tz::America::New_York;
    let now = timezone
        .with_ymd_and_hms(2025, 3, 8, 12, 0, 0)
        .single()
        .unwrap()
        .timestamp_millis() as u64;
    let next = super::next_daily_in(timezone, now, 2, 30).unwrap();
    let next = timezone.timestamp_millis_opt(next as i64).single().unwrap();
    assert_eq!(next.date_naive().to_string(), "2025-03-10");
    assert_eq!(next.format("%H:%M").to_string(), "02:30");
}

#[test]
fn daily_schedule_runs_only_once_when_the_local_clock_repeats() {
    let timezone = chrono_tz::America::New_York;
    let repeated = timezone.with_ymd_and_hms(2025, 11, 2, 1, 30, 0);
    let first = repeated.earliest().unwrap().timestamp_millis() as u64;
    let second = repeated.latest().unwrap().timestamp_millis() as u64;

    assert_eq!(super::next_daily_in(timezone, first - 1, 1, 30), Ok(first));
    let next_day = timezone
        .with_ymd_and_hms(2025, 11, 3, 1, 30, 0)
        .single()
        .unwrap()
        .timestamp_millis() as u64;
    assert_eq!(super::next_daily_in(timezone, first, 1, 30), Ok(next_day));
    assert_eq!(super::next_daily_in(timezone, second, 1, 30), Ok(next_day));
}

#[test]
fn cron_validation_rejects_out_of_range_and_malformed_fields() {
    for expression in [
        "99 99 99 99 99",
        "*/0 * * * *",
        "1-2-3 * * * *",
        "10-5 * * * *",
        "1,,2 * * * *",
        "1 2 3 4",
    ] {
        assert!(
            super::validate_cron(expression).is_err(),
            "应拒绝非法 Cron：{expression}"
        );
    }
    for expression in ["*/15 0-6/2 1,15 1-12 0-7", "0 9 1 * *", "5/15 1 * * 1-5"] {
        super::validate_cron(expression).unwrap();
    }
}

#[test]
fn monthly_cron_returns_the_next_whole_minute_in_a_later_month() {
    let now = chrono::Local
        .with_ymd_and_hms(2026, 2, 28, 23, 59, 45)
        .single()
        .unwrap()
        .timestamp_millis() as u64;
    let next = super::next_cron(now, "0 9 1 * *").unwrap();
    let local = chrono::Local
        .timestamp_millis_opt(next as i64)
        .single()
        .unwrap();
    assert_eq!(
        local.format("%Y-%m-%d %H:%M:%S").to_string(),
        "2026-03-01 09:00:00"
    );
    assert_eq!(local.second(), 0);
    assert_eq!(local.timestamp_subsec_millis(), 0);
}

#[test]
fn every_minute_cron_aligns_the_next_run_to_seconds_zero() {
    let now = chrono::Local
        .with_ymd_and_hms(2026, 1, 15, 10, 23, 45)
        .single()
        .unwrap()
        .timestamp_millis() as u64
        + 678;
    let next = super::next_cron(now, "* * * * *").unwrap();
    let local = chrono::Local
        .timestamp_millis_opt(next as i64)
        .single()
        .unwrap();
    assert_eq!(
        local.format("%Y-%m-%d %H:%M:%S").to_string(),
        "2026-01-15 10:24:00"
    );
    assert_eq!(local.timestamp_subsec_millis(), 0);
}

fn draft(prompt: &str) -> ScheduledTaskDraft {
    ScheduledTaskDraft {
        name: "每日检查".into(),
        project_path: std::env::current_dir().unwrap().display().to_string(),
        tool_id: "codex".into(),
        model: Some("gpt-5".into()),
        prompt: prompt.into(),
        playbook: None,
        schedule: ScheduleSpec::Interval { minutes: 60 },
        timeout_minutes: 20,
        enabled: true,
        approval_pending: false,
        source_session_id: None,
    }
}

fn playbook_parameter(name: &str, max_length: u32) -> PlaybookParameter {
    PlaybookParameter {
        name: name.into(),
        label: name.into(),
        description: String::new(),
        kind: PlaybookParameterKind::Text,
        max_length,
    }
}

fn playbook_draft(name: &str, template: &str) -> PlaybookDraft {
    PlaybookDraft {
        name: name.into(),
        description: "可复用测试模板".into(),
        template: template.into(),
        parameters: vec![playbook_parameter("project", 64)],
    }
}

fn playbook_scheduler(tag: &str) -> (Scheduler, std::path::PathBuf, std::path::PathBuf) {
    let task_path = std::env::temp_dir().join(format!(
        "agentterm-playbook-task-{tag}-{}-{}.json",
        std::process::id(),
        super::now_ms()
    ));
    let playbook_path = std::env::temp_dir().join(format!(
        "agentterm-playbook-store-{tag}-{}-{}.json",
        std::process::id(),
        super::now_ms()
    ));
    let scheduler = Scheduler::default();
    scheduler.configure(task_path.clone()).unwrap();
    scheduler
        .configure_playbooks(playbook_path.clone())
        .unwrap();
    (scheduler, task_path, playbook_path)
}

fn binding_for(expansion: &super::PlaybookExpansion) -> PlaybookTaskBindingDraft {
    PlaybookTaskBindingDraft {
        playbook_id: expansion.playbook_id.clone(),
        version: expansion.version,
        revision: expansion.revision,
        parameters: expansion.parameters.clone(),
    }
}

#[test]
fn playbook_ui_creation_requires_a_binding_and_forces_safe_defaults() {
    let (scheduler, task_path, playbook_path) = playbook_scheduler("ui-create");
    let free_text = scheduler
        .create_scheduled_task_ui(draft("自由文本任务"))
        .unwrap_err();
    assert!(free_text.contains("绑定精确 Playbook 版本"));
    assert!(scheduler.list().unwrap().is_empty());

    let playbook = scheduler
        .create_playbook(playbook_draft("界面直建", "汇总 {{project}}"))
        .unwrap();
    let parameters = BTreeMap::from([("project".to_string(), "AgentTerm".to_string())]);
    let expansion = scheduler
        .preview_playbook(&playbook.id, 1, 1, &parameters)
        .unwrap();
    let mut request = draft(&expansion.prompt);
    request.playbook = Some(binding_for(&expansion));
    request.enabled = true;
    request.approval_pending = true;
    request.source_session_id = Some("renderer-supplied-session".into());

    let saved = scheduler.create_scheduled_task_ui(request).unwrap();
    assert!(!saved.enabled);
    assert!(!saved.approval_pending);
    assert_eq!(saved.source_session_id, None);
    assert_eq!(
        saved
            .playbook
            .as_ref()
            .map(|binding| binding.playbook_id.as_str()),
        Some(playbook.id.as_str())
    );
    let _ = fs::remove_file(task_path);
    let _ = fs::remove_file(playbook_path);
}

#[test]
fn saves_updates_and_reloads_without_losing_runs() {
    let path = std::env::temp_dir().join(format!(
        "agentterm-schedule-{}-{}.json",
        std::process::id(),
        super::now_ms()
    ));
    let scheduler = Scheduler::default();
    scheduler.configure(path.clone()).unwrap();
    let saved = scheduler.save(draft("检查今天的任务")).unwrap();
    let updated = scheduler
        .update(
            &saved.id,
            ScheduledTaskDraft {
                name: "晚间检查".into(),
                ..draft("检查失败任务")
            },
        )
        .unwrap();
    assert_eq!(updated.name, "晚间检查");
    let reloaded = Scheduler::default();
    reloaded.configure(path.clone()).unwrap();
    assert_eq!(reloaded.list().unwrap()[0].prompt, "检查失败任务");
    let _ = fs::remove_file(path);
}

#[test]
fn playbook_versions_are_immutable_and_editing_creates_new_version() {
    let (scheduler, task_path, playbook_path) = playbook_scheduler("immutable");
    let first = scheduler
        .create_playbook(playbook_draft("每日汇总", "汇总 {{project}}"))
        .unwrap();
    let original = first.versions[0].clone();
    let updated = scheduler
        .update_playbook(
            &first.id,
            1,
            PlaybookDraft {
                name: "每日详细汇总".into(),
                template: "详细汇总 {{project}}".into(),
                ..playbook_draft("每日汇总", "汇总 {{project}}")
            },
        )
        .unwrap();

    assert_eq!(updated.revision, 2);
    assert_eq!(updated.versions.len(), 2);
    assert_eq!(updated.versions[0], original);
    assert_eq!(updated.versions[1].version, 2);
    assert_eq!(updated.versions[1].revision, 2);
    assert_eq!(updated.versions[1].template, "详细汇总 {{project}}");

    let reloaded = Scheduler::default();
    reloaded.configure(task_path.clone()).unwrap();
    reloaded.configure_playbooks(playbook_path.clone()).unwrap();
    let stored = reloaded.list_playbooks().unwrap().remove(0);
    assert_eq!(stored, updated);
    let _ = fs::remove_file(task_path);
    let _ = fs::remove_file(playbook_path);
}

#[test]
fn playbook_update_rejects_stale_revision_without_writing() {
    let (scheduler, task_path, playbook_path) = playbook_scheduler("revision");
    let first = scheduler
        .create_playbook(playbook_draft("每日汇总", "汇总 {{project}}"))
        .unwrap();
    scheduler
        .update_playbook(
            &first.id,
            1,
            playbook_draft("每日汇总 v2", "汇总 v2 {{project}}"),
        )
        .unwrap();
    let error = scheduler
        .update_playbook(
            &first.id,
            1,
            playbook_draft("过期版本", "不应写入 {{project}}"),
        )
        .unwrap_err();
    assert!(error.contains("revision 已过期"));
    assert_eq!(scheduler.list_playbooks().unwrap()[0].versions.len(), 2);
    let _ = fs::remove_file(task_path);
    let _ = fs::remove_file(playbook_path);
}

#[test]
fn playbook_preview_validates_exact_revision_parameters_and_lengths() {
    let (scheduler, task_path, playbook_path) = playbook_scheduler("preview");
    let draft = PlaybookDraft {
        name: "项目汇总".into(),
        description: "测试精确版本".into(),
        template: "为 {{project}} 汇总 {{focus}}".into(),
        parameters: vec![
            playbook_parameter("project", 64),
            playbook_parameter("focus", 32),
        ],
    };
    let playbook = scheduler.create_playbook(draft).unwrap();
    let parameters = BTreeMap::from([
        ("project".to_string(), "数据仓库".to_string()),
        ("focus".to_string(), "发布状态".to_string()),
    ]);
    let expansion = scheduler
        .preview_playbook(&playbook.id, 1, 1, &parameters)
        .unwrap();
    assert_eq!(expansion.prompt, "为 数据仓库 汇总 发布状态");
    assert_eq!(expansion.parameters_sha256.len(), 64);
    assert_eq!(expansion.prompt_sha256.len(), 64);

    assert!(
        scheduler
            .preview_playbook(&playbook.id, 1, 2, &parameters)
            .unwrap_err()
            .contains("revision")
    );
    assert!(
        scheduler
            .preview_playbook(&playbook.id, 99, 1, &parameters)
            .unwrap_err()
            .contains("精确版本不存在")
    );
    assert!(
        scheduler
            .preview_playbook("bad id", 1, 1, &parameters)
            .is_err()
    );

    let mut extra = parameters.clone();
    extra.insert("extra".into(), "多余".into());
    assert!(
        scheduler
            .preview_playbook(&playbook.id, 1, 1, &extra)
            .unwrap_err()
            .contains("需要且仅需要")
    );
    let mut missing = parameters.clone();
    missing.remove("focus");
    assert!(
        scheduler
            .preview_playbook(&playbook.id, 1, 1, &missing)
            .is_err()
    );
    let mut too_long = parameters.clone();
    too_long.insert("project".into(), "x".repeat(65));
    assert!(
        scheduler
            .preview_playbook(&playbook.id, 1, 1, &too_long)
            .unwrap_err()
            .contains("超过 64")
    );
    let mut hidden = parameters.clone();
    hidden.insert("focus".into(), "发布\u{200b}状态".into());
    assert!(
        scheduler
            .preview_playbook(&playbook.id, 1, 1, &hidden)
            .unwrap_err()
            .contains("隐藏")
    );

    let invalid_type = serde_json::json!({
        "name": "非法类型",
        "description": "",
        "template": "执行 {{project}}",
        "parameters": [{
            "name": "project",
            "label": "项目",
            "description": "",
            "kind": "number",
            "maxLength": 20
        }]
    });
    assert!(serde_json::from_value::<PlaybookDraft>(invalid_type).is_err());

    let long_template = format!("{} {{{{project}}}}", "字".repeat(1_900));
    let mut long_draft = playbook_draft("长模板", &long_template);
    long_draft.parameters[0].max_length = 200;
    let long_playbook = scheduler.create_playbook(long_draft).unwrap();
    let long_parameters = BTreeMap::from([("project".to_string(), "字".repeat(200))]);
    assert!(
        scheduler
            .preview_playbook(&long_playbook.id, 1, 1, &long_parameters)
            .unwrap_err()
            .contains("展开后的指令超过")
    );
    let _ = fs::remove_file(task_path);
    let _ = fs::remove_file(playbook_path);
}

#[test]
fn playbook_template_validation_rejects_invalid_references_and_definitions() {
    let base = || playbook_draft("模板检查", "执行 {{project}}");

    let mut unknown = base();
    unknown.template = "执行 {{missing}}".into();
    assert!(
        super::normalize_playbook_draft(&unknown)
            .unwrap_err()
            .contains("未声明参数")
    );

    let mut unused = base();
    unused.template = "没有占位符".into();
    assert!(
        super::normalize_playbook_draft(&unused)
            .unwrap_err()
            .contains("未在模板中引用")
    );

    for template in ["执行 {{project", "执行 project}}", "执行 {{project}}{{"] {
        let mut incomplete = base();
        incomplete.template = template.into();
        assert!(super::normalize_playbook_draft(&incomplete).is_err());
    }

    let mut hidden = base();
    hidden.template = "执行\u{202e}{{project}}".into();
    assert!(super::normalize_playbook_draft(&hidden).is_err());

    let mut bad_name = base();
    bad_name.parameters[0].name = "bad-name".into();
    bad_name.template = "执行 {{bad-name}}".into();
    assert!(super::normalize_playbook_draft(&bad_name).is_err());

    let mut credential = base();
    credential.parameters[0].name = "apiKey".into();
    credential.template = "执行 {{apiKey}}".into();
    assert!(
        super::normalize_playbook_draft(&credential)
            .unwrap_err()
            .contains("凭据")
    );

    let mut credential_name = base();
    credential_name.name = "Bearer test-value".into();
    assert!(
        super::normalize_playbook_draft(&credential_name)
            .unwrap_err()
            .contains("凭据")
    );

    let mut credential_description = base();
    credential_description.description = "password=test-value".into();
    assert!(
        super::normalize_playbook_draft(&credential_description)
            .unwrap_err()
            .contains("凭据")
    );

    let mut credential_label = base();
    credential_label.parameters[0].label = "apikey=test-value".into();
    assert!(
        super::normalize_playbook_draft(&credential_label)
            .unwrap_err()
            .contains("凭据")
    );

    let mut credential_parameter_description = base();
    credential_parameter_description.parameters[0].description = "github_pat_test-value".into();
    assert!(
        super::normalize_playbook_draft(&credential_parameter_description)
            .unwrap_err()
            .contains("凭据")
    );

    let mut zero_length = base();
    zero_length.parameters[0].max_length = 0;
    assert!(super::normalize_playbook_draft(&zero_length).is_err());

    let mut too_long = base();
    too_long.parameters[0].max_length = 201;
    assert!(super::normalize_playbook_draft(&too_long).is_err());

    let mut too_many = base();
    too_many.parameters = (0..9)
        .map(|index| playbook_parameter(&format!("value{index}"), 20))
        .collect();
    assert!(
        super::normalize_playbook_draft(&too_many)
            .unwrap_err()
            .contains("最多声明")
    );

    let mut oversized = base();
    oversized.template = format!("{} {{{{project}}}}", "字".repeat(2_000));
    assert!(super::normalize_playbook_draft(&oversized).is_err());
}

#[test]
fn playbook_rendering_treats_parameter_text_as_literal() {
    let (scheduler, task_path, playbook_path) = playbook_scheduler("literal");
    let draft = PlaybookDraft {
        name: "字面量检查".into(),
        description: String::new(),
        template: "执行 {{action}}；不要再次展开 {{literal}}".into(),
        parameters: vec![
            playbook_parameter("action", 120),
            playbook_parameter("literal", 40),
        ],
    };
    let playbook = scheduler.create_playbook(draft).unwrap();
    let parameters = BTreeMap::from([
        (
            "action".to_string(),
            "$(touch pwned); `whoami`; {{literal}}; ${HOME}".to_string(),
        ),
        ("literal".to_string(), "value".to_string()),
    ]);
    let expansion = scheduler
        .preview_playbook(&playbook.id, 1, 1, &parameters)
        .unwrap();
    assert_eq!(
        expansion.prompt,
        "执行 $(touch pwned); `whoami`; {{literal}}; ${HOME}；不要再次展开 value"
    );
    let _ = fs::remove_file(task_path);
    let _ = fs::remove_file(playbook_path);
}

#[test]
fn playbook_bound_schedule_saves_exact_source_and_run_provenance() {
    let (scheduler, task_path, playbook_path) = playbook_scheduler("schedule-source");
    let playbook = scheduler
        .create_playbook(playbook_draft("发布汇总", "汇总 {{project}} 的发布状态"))
        .unwrap();
    let parameters = BTreeMap::from([("project".to_string(), "AgentTerm".to_string())]);
    let expansion = scheduler
        .preview_playbook(&playbook.id, 1, 1, &parameters)
        .unwrap();
    let mut task_draft = draft(&expansion.prompt);
    task_draft.model = None;
    task_draft.enabled = false;
    task_draft.approval_pending = true;
    task_draft.playbook = Some(binding_for(&expansion));
    let saved = scheduler.save(task_draft).unwrap();

    assert_eq!(saved.prompt, expansion.prompt);
    assert!(saved.approval_pending);
    assert!(!saved.enabled);
    let stored_binding = saved.playbook.as_ref().unwrap();
    assert_eq!(stored_binding.playbook_id, playbook.id);
    assert_eq!(stored_binding.version, 1);
    assert_eq!(stored_binding.revision, 1);
    assert_eq!(stored_binding.parameters, parameters);
    assert_eq!(
        stored_binding.parameters_sha256,
        expansion.parameters_sha256
    );
    assert_eq!(stored_binding.template_sha256, expansion.template_sha256);
    assert_eq!(stored_binding.prompt_sha256, expansion.prompt_sha256);

    let mut executable = saved.clone();
    executable.tool_id = "unsupported-for-provenance-test".into();
    let run = super::execute_task_with_cancel(
        &executable,
        &std::sync::atomic::AtomicBool::new(false),
        super::now_ms(),
        None,
    );
    assert_eq!(run.status, "失败");
    let expected_source = run.playbook.clone().unwrap();
    assert_eq!(expected_source.playbook_id, playbook.id);
    assert_eq!(expected_source.version, 1);
    assert_eq!(expected_source.revision, 1);
    assert_eq!(expected_source.parameters, parameters);
    assert_eq!(expected_source.prompt, expansion.prompt);
    assert_eq!(expected_source.prompt_sha256, expansion.prompt_sha256);
    scheduler.complete_run(&saved.id, run, false, None);

    let reloaded = Scheduler::default();
    reloaded.configure(task_path.clone()).unwrap();
    reloaded.configure_playbooks(playbook_path.clone()).unwrap();
    let stored = reloaded
        .list()
        .unwrap()
        .into_iter()
        .find(|task| task.id == saved.id)
        .unwrap();
    assert_eq!(stored.runs[0].playbook.as_ref(), Some(&expected_source));
    let _ = fs::remove_file(task_path);
    let _ = fs::remove_file(playbook_path);
}

#[test]
fn playbook_backend_recomputes_expansion_and_rejects_tampered_preview() {
    let (scheduler, task_path, playbook_path) = playbook_scheduler("authority");
    let playbook = scheduler
        .create_playbook(playbook_draft("权威展开", "汇总 {{project}}"))
        .unwrap();
    let parameters = BTreeMap::from([("project".to_string(), "数仓".to_string())]);
    let expansion = scheduler
        .preview_playbook(&playbook.id, 1, 1, &parameters)
        .unwrap();

    let mut tampered = draft("前端伪造的提示词");
    tampered.playbook = Some(binding_for(&expansion));
    let error = scheduler.save(tampered).unwrap_err();
    assert!(error.contains("展开预览已过期"));

    let mut omitted = draft("");
    omitted.playbook = Some(binding_for(&expansion));
    let saved = scheduler.save(omitted).unwrap();
    assert_eq!(saved.prompt, expansion.prompt);
    let _ = fs::remove_file(task_path);
    let _ = fs::remove_file(playbook_path);
}

#[test]
fn new_playbook_version_does_not_change_existing_schedule_or_run() {
    let (scheduler, task_path, playbook_path) = playbook_scheduler("future-version");
    let playbook = scheduler
        .create_playbook(playbook_draft("版本隔离", "旧版 {{project}}"))
        .unwrap();
    let parameters = BTreeMap::from([("project".to_string(), "数仓".to_string())]);
    let old_expansion = scheduler
        .preview_playbook(&playbook.id, 1, 1, &parameters)
        .unwrap();
    let mut task_draft = draft(&old_expansion.prompt);
    task_draft.playbook = Some(binding_for(&old_expansion));
    let saved = scheduler.save(task_draft).unwrap();

    let updated = scheduler
        .update_playbook(
            &playbook.id,
            1,
            playbook_draft("版本隔离 v2", "新版 {{project}}"),
        )
        .unwrap();
    let new_expansion = scheduler
        .preview_playbook(&updated.id, 2, 2, &parameters)
        .unwrap();
    assert_eq!(new_expansion.prompt, "新版 数仓");

    let reloaded = Scheduler::default();
    reloaded.configure(task_path.clone()).unwrap();
    reloaded.configure_playbooks(playbook_path.clone()).unwrap();
    let stored = reloaded
        .list()
        .unwrap()
        .into_iter()
        .find(|task| task.id == saved.id)
        .unwrap();
    assert_eq!(stored.prompt, old_expansion.prompt);
    assert_eq!(stored.playbook.as_ref().unwrap().version, 1);
    assert_eq!(stored.playbook.as_ref().unwrap().revision, 1);

    let mut executable = stored.clone();
    executable.tool_id = "unsupported-after-upgrade".into();
    let run = super::execute_task_with_cancel(
        &executable,
        &std::sync::atomic::AtomicBool::new(false),
        super::now_ms(),
        None,
    );
    let source = run.playbook.as_ref().unwrap();
    assert_eq!(source.version, 1);
    assert_eq!(source.revision, 1);
    assert_eq!(source.prompt, old_expansion.prompt);
    let _ = fs::remove_file(task_path);
    let _ = fs::remove_file(playbook_path);
}

#[test]
fn playbook_binding_never_escalates_tool_permissions_or_approval() {
    let (scheduler, task_path, playbook_path) = playbook_scheduler("permissions");
    let playbook = scheduler
        .create_playbook(playbook_draft("权限隔离", "检查 {{project}}"))
        .unwrap();
    let parameters = BTreeMap::from([("project".to_string(), "AgentTerm".to_string())]);
    let expansion = scheduler
        .preview_playbook(&playbook.id, 1, 1, &parameters)
        .unwrap();
    let mut task_draft = draft(&expansion.prompt);
    task_draft.tool_id = "claude".into();
    task_draft.enabled = false;
    task_draft.approval_pending = true;
    task_draft.playbook = Some(binding_for(&expansion));
    let saved = scheduler.save(task_draft).unwrap();
    assert_eq!(saved.tool_id, "claude");
    assert!(!saved.enabled);
    assert!(saved.approval_pending);
    assert!(saved.playbook.is_some());

    let suffix = if cfg!(windows) { ".exe" } else { "" };
    let args = super::command_for_tool(Path::new(&format!("claude{suffix}")), "claude", None)
        .unwrap()
        .1;
    assert!(args.iter().any(|arg| arg == "--print"));
    assert!(!args.iter().any(|arg| {
        arg.contains("permission") || arg.contains("sandbox") || arg.contains("dangerously")
    }));

    let mut autopilot = draft("{}");
    autopilot.tool_id = "autopilot".into();
    autopilot.enabled = false;
    autopilot.playbook = Some(binding_for(&expansion));
    assert!(
        scheduler
            .save(autopilot)
            .unwrap_err()
            .contains("Autopilot 规则不支持绑定 Playbook")
    );
    let _ = fs::remove_file(task_path);
    let _ = fs::remove_file(playbook_path);
}

#[test]
fn legacy_run_json_without_playbook_fields_remains_readable() {
    let task: super::ScheduledTask = serde_json::from_value(serde_json::json!({
        "id": "legacy-task",
        "name": "旧任务",
        "projectPath": "E:\\AgentTerm",
        "toolId": "codex",
        "model": null,
        "prompt": "旧提示词",
        "intervalMinutes": 60,
        "timeoutMinutes": 20,
        "enabled": true,
        "nextRunAtMs": 1,
        "runs": [{
            "startedAtMs": 1,
            "finishedAtMs": 2,
            "status": "成功",
            "exitCode": 0,
            "output": "old run"
        }]
    }))
    .unwrap();
    assert!(task.playbook.is_none());
    assert!(task.runs[0].playbook.is_none());
}

#[test]
fn tampered_playbook_store_fails_closed() {
    let (scheduler, task_path, playbook_path) = playbook_scheduler("tamper");
    scheduler
        .create_playbook(playbook_draft("完整性", "检查 {{project}}"))
        .unwrap();
    let text = fs::read_to_string(&playbook_path).unwrap();
    let mut record: serde_json::Value = serde_json::from_str(text.trim()).unwrap();
    record["sha256"] = serde_json::json!("0".repeat(64));
    fs::write(&playbook_path, format!("{record}\n")).unwrap();

    let reloaded = Scheduler::default();
    reloaded.configure(task_path.clone()).unwrap();
    reloaded.configure_playbooks(playbook_path.clone()).unwrap();
    assert!(
        reloaded
            .list_playbooks()
            .unwrap_err()
            .contains("Playbook 存储校验失败")
    );
    let _ = fs::remove_file(task_path);
    let _ = fs::remove_file(playbook_path);
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct LegacyTask {
    id: String,
    name: String,
    project_path: String,
    tool_id: String,
    model: Option<String>,
    prompt: String,
    interval_minutes: u64,
    timeout_minutes: u64,
    enabled: bool,
    next_run_at_ms: u64,
    runs: Vec<serde_json::Value>,
}

#[test]
fn legacy_record_without_approval_pending_remains_readable() {
    let path = std::env::temp_dir().join(format!(
        "agentterm-legacy-schedule-{}-{}.json",
        std::process::id(),
        super::now_ms()
    ));
    let legacy_task = LegacyTask {
        id: "legacy-task".into(),
        name: "旧任务".into(),
        project_path: "E:\\AgentTerm".into(),
        tool_id: "claude".into(),
        model: None,
        prompt: "检查项目状态".into(),
        interval_minutes: 60,
        timeout_minutes: 20,
        enabled: true,
        next_run_at_ms: 1,
        runs: Vec::new(),
    };
    let digest = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(1_u64, vec![legacy_task.clone()])).unwrap())
    );
    let task_json = serde_json::to_string(&legacy_task).unwrap();
    let record =
        format!(r#"{{"schema":1,"revision":1,"tasks":[{task_json}],"sha256":"{digest}"}}"#);
    fs::write(&path, format!("{record}\n")).unwrap();

    let scheduler = Scheduler::default();
    scheduler.configure(path.clone()).unwrap();
    let tasks = scheduler.list().unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].id, "legacy-task");
    assert!(!tasks[0].approval_pending);
    let _ = fs::remove_file(path);
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct ApprovalFieldTask {
    id: String,
    name: String,
    project_path: String,
    tool_id: String,
    model: Option<String>,
    prompt: String,
    interval_minutes: u64,
    timeout_minutes: u64,
    enabled: bool,
    approval_pending: bool,
    next_run_at_ms: u64,
    runs: Vec<serde_json::Value>,
}

#[test]
fn rc8_record_with_serialized_approval_field_remains_readable() {
    let path = std::env::temp_dir().join(format!(
        "agentterm-rc8-schedule-{}-{}.json",
        std::process::id(),
        super::now_ms()
    ));
    let task = ApprovalFieldTask {
        id: "rc8-task".into(),
        name: "rc8 任务".into(),
        project_path: "E:\\AgentTerm".into(),
        tool_id: "claude".into(),
        model: None,
        prompt: "检查项目状态".into(),
        interval_minutes: 60,
        timeout_minutes: 20,
        enabled: false,
        approval_pending: false,
        next_run_at_ms: 1,
        runs: Vec::new(),
    };
    let digest = format!(
        "{:x}",
        Sha256::digest(serde_json::to_vec(&(1_u64, vec![task.clone()])).unwrap())
    );
    let task_json = serde_json::to_string(&task).unwrap();
    let record =
        format!(r#"{{"schema":1,"revision":1,"tasks":[{task_json}],"sha256":"{digest}"}}"#);
    fs::write(&path, format!("{record}\n")).unwrap();

    let scheduler = Scheduler::default();
    scheduler.configure(path.clone()).unwrap();
    let tasks = scheduler.list().unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].id, "rc8-task");

    let updated = scheduler
        .update(
            "rc8-task",
            ScheduledTaskDraft {
                enabled: true,
                ..draft("检查项目状态")
            },
        )
        .unwrap();
    assert!(updated.enabled);
    let reloaded = Scheduler::default();
    reloaded.configure(path.clone()).unwrap();
    assert!(reloaded.list().unwrap()[0].enabled);
    let _ = fs::remove_file(path);
}

#[test]
fn rejects_blank_prompt_and_unknown_tool() {
    let scheduler = Scheduler::default();
    assert!(scheduler.save(draft("   ")).is_err());
    let mut bad = draft("有效指令");
    bad.tool_id = "shell".into();
    assert!(scheduler.save(bad).is_err());
}

#[test]
fn model_rejects_command_metacharacters() {
    for model in ["x&calc", "x|calc", "x>out", "x<in", "x^calc", "x\"calc"] {
        let mut bad = draft("有效指令");
        bad.model = Some(model.into());
        let error = Scheduler::default().save(bad).unwrap_err();
        assert!(error.contains("模型名称"), "{model}: {error}");
    }
}

#[cfg(windows)]
#[test]
fn scheduled_command_rejects_cmd_and_bat_wrappers() {
    for binary in ["codex.cmd", "codex.bat"] {
        let error = super::command_for_tool(Path::new(binary), "codex", None).unwrap_err();
        assert!(error.contains(".exe"), "{binary}: {error}");
    }
}

#[test]
fn concurrent_manual_runs_are_rejected() {
    let scheduler = Scheduler::default();
    scheduler.lock().unwrap().running = true;
    let error = scheduler.run_now_scoped("missing", true).unwrap_err();
    assert!(error.contains("已有定时任务正在运行"), "{error}");
}

#[test]
fn a_pending_task_cannot_be_run_through_ipc() {
    let mut task = super::normalize_draft(draft("有效指令"), None).unwrap();
    task.id = "task-pending-run".into();
    task.enabled = false;
    task.approval_pending = true;
    let scheduler = Scheduler::default();
    scheduler.lock().unwrap().tasks.push(task);

    let error = scheduler
        .run_now_scoped("task-pending-run", true)
        .unwrap_err();
    assert!(error.contains("尚未确认启用"), "{error}");
    // The refusal must not leave the scheduler stuck as running.
    assert!(!scheduler.lock().unwrap().running);
    assert!(scheduler.running_task().unwrap().is_none());
}

#[test]
fn tick_runs_one_due_task_and_advances_its_next_schedule() {
    let path = std::env::temp_dir().join(format!(
        "agentterm-schedule-tick-{}-{}.json",
        std::process::id(),
        super::now_ms()
    ));
    let mut task = super::normalize_draft(draft("有效指令"), None).unwrap();
    task.id = "task-due".into();
    task.next_run_at_ms = 1;
    super::write_store(&path, std::slice::from_ref(&task)).unwrap();
    let scheduler = Scheduler::default();
    scheduler.configure(path.clone()).unwrap();
    let mut calls = 0;
    scheduler
        .tick_with(|selected, _cancel, slot_at_ms| {
            let persisted = super::read_store(&path).unwrap();
            assert!(persisted[0].next_run_at_ms > super::now_ms());
            calls += 1;
            assert_eq!(selected.id, "task-due");
            assert_eq!(slot_at_ms, 1, "the fired slot, not the advanced one");
            super::ScheduledRun {
                started_at_ms: 10,
                finished_at_ms: 11,
                status: "成功".into(),
                exit_code: Some(0),
                output: "ok".into(),
                playbook: None,
            }
        })
        .unwrap();
    scheduler
        .tick_with(|_, _, _| panic!("advanced task must not run twice"))
        .unwrap();
    let saved = scheduler.list().unwrap().remove(0);
    assert_eq!(calls, 1);
    assert_eq!(saved.runs.len(), 1);
    assert!(saved.next_run_at_ms > super::now_ms());
}

#[test]
fn agent_created_task_waits_for_explicit_enable() {
    let mut task = super::normalize_draft(draft("有效指令"), None).unwrap();
    task.id = "task-pending".into();
    task.enabled = false;
    task.approval_pending = true;
    task.next_run_at_ms = 1;
    let scheduler = Scheduler::default();
    scheduler.lock().unwrap().tasks.push(task.clone());
    scheduler
        .tick_with(|_, _, _| panic!("pending approval must not execute"))
        .unwrap();
    let enabled = scheduler.set_enabled(&task.id, true).unwrap();
    assert!(enabled.enabled);
    assert!(!enabled.approval_pending);
}

#[test]
fn scheduler_change_notifier_fires_for_journal_mutations_and_ticks() {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};
    let path = std::env::temp_dir().join(format!(
        "agentterm-schedule-notify-{}-{}.json",
        std::process::id(),
        super::now_ms()
    ));
    let scheduler = Scheduler::default();
    scheduler.configure(path.clone()).unwrap();
    let fired = Arc::new(AtomicUsize::new(0));
    let counter = Arc::clone(&fired);
    scheduler
        .attach_change_notifier(Arc::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        }))
        .unwrap();
    assert!(scheduler.attach_change_notifier(Arc::new(|| {})).is_err());

    let saved = scheduler.save(draft("检查通知")).unwrap();
    assert!(fired.load(Ordering::SeqCst) >= 1, "save must notify");
    scheduler.update(&saved.id, draft("检查通知更新")).unwrap();
    scheduler.set_enabled(&saved.id, false).unwrap();
    {
        let mut inner = scheduler.lock().unwrap();
        let task = inner
            .tasks
            .iter_mut()
            .find(|task| task.id == saved.id)
            .unwrap();
        task.enabled = true;
        task.next_run_at_ms = 1;
        super::persist(&inner).unwrap();
    }
    let before_tick = fired.load(Ordering::SeqCst);
    scheduler
        .tick_with(|_, _, _| super::ScheduledRun {
            started_at_ms: 10,
            finished_at_ms: 11,
            status: "成功".into(),
            exit_code: Some(0),
            output: "ok".into(),
            playbook: None,
        })
        .unwrap();
    assert!(
        fired.load(Ordering::SeqCst) >= before_tick + 2,
        "tick start and completion must both notify the frontend"
    );
    let before_remove = fired.load(Ordering::SeqCst);
    scheduler.remove_scoped(&saved.id, true).unwrap();
    assert!(
        fired.load(Ordering::SeqCst) > before_remove,
        "remove must notify"
    );
    let _ = fs::remove_file(path);
}

#[test]
fn prompt_cannot_be_parsed_as_a_cli_option() {
    let error = Scheduler::default()
        .save(draft("--dangerously-skip-permissions"))
        .unwrap_err();
    assert!(error.contains("不能以命令选项符号"), "{error}");
}

#[test]
fn append_compaction_keeps_scheduled_storage_usable() {
    let path = std::env::temp_dir().join(format!(
        "agentterm-schedule-compact-{}-{}.json",
        std::process::id(),
        super::now_ms()
    ));
    let mut task = super::normalize_draft(draft("有效指令"), None).unwrap();
    task.id = "task-compact".into();
    task.runs = (0..super::RUN_LIMIT)
        .map(|index| super::ScheduledRun {
            started_at_ms: index as u64 + 1,
            finished_at_ms: index as u64 + 2,
            status: "成功".into(),
            exit_code: Some(0),
            output: "x".repeat(super::OUTPUT_LIMIT),
            playbook: None,
        })
        .collect();
    for _ in 0..20 {
        super::write_store(&path, std::slice::from_ref(&task)).unwrap();
    }
    assert!(std::fs::metadata(&path).unwrap().len() <= super::STORE_BYTES);
    let loaded = super::read_store(&path).unwrap();
    assert_eq!(loaded[0].id, "task-compact");
    assert!(
        std::fs::read_dir(std::env::temp_dir())
            .unwrap()
            .filter_map(Result::ok)
            .any(|entry| entry
                .file_name()
                .to_string_lossy()
                .contains("agentterm-schedule-compact-")
                && entry.file_name().to_string_lossy().contains(".archive-"))
    );
}

#[test]
fn compaction_reduces_oldest_run_outputs_to_the_effective_snapshot_limit() {
    let path = std::env::temp_dir().join(format!(
        "agentterm-schedule-effective-limit-{}-{}.json",
        std::process::id(),
        super::now_ms()
    ));
    let tasks = (0..super::TASK_LIMIT)
        .map(|task_index| {
            let mut task = super::normalize_draft(draft("有效指令"), None).unwrap();
            task.id = format!("task-{task_index}");
            task.runs = (0..super::RUN_LIMIT)
                .map(|run_index| super::ScheduledRun {
                    started_at_ms: run_index as u64 + 1,
                    finished_at_ms: run_index as u64 + 2,
                    status: "成功".into(),
                    exit_code: Some(0),
                    output: "x".repeat(super::OUTPUT_LIMIT),
                    playbook: None,
                })
                .collect();
            task
        })
        .collect::<Vec<_>>();
    super::write_store(&path, &tasks).unwrap();
    assert!(std::fs::metadata(&path).unwrap().len() <= super::STORE_BYTES);
    let loaded = super::read_store(&path).unwrap();
    assert_eq!(loaded.len(), super::TASK_LIMIT);
    assert!(
        loaded.iter().map(|task| task.runs.len()).sum::<usize>()
            < super::TASK_LIMIT * super::RUN_LIMIT
    );
}

#[test]
fn a_torn_tail_is_dropped_and_the_store_repairs_itself() {
    let path = std::env::temp_dir().join(format!(
        "agentterm-schedule-torn-{}-{}.json",
        std::process::id(),
        super::now_ms()
    ));
    let mut task = super::normalize_draft(draft("有效指令"), None).unwrap();
    task.id = "task-torn".into();
    super::write_store(&path, std::slice::from_ref(&task)).unwrap();
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(br#"{"schema":1,"revision":2,"tasks":[{"id":"#)
        .unwrap();
    file.sync_all().unwrap();
    drop(file);

    let scheduler = Scheduler::default();
    scheduler.configure(path.clone()).unwrap();
    let tasks = scheduler.list().unwrap();
    assert_eq!(tasks.len(), 1);
    assert_eq!(tasks[0].id, "task-torn");

    let repaired = fs::read(&path).unwrap();
    assert!(repaired.ends_with(b"\n"));
    assert_eq!(std::str::from_utf8(&repaired).unwrap().lines().count(), 1);
    assert_eq!(super::read_store(&path).unwrap()[0].id, "task-torn");
    let _ = fs::remove_file(path);
}

#[test]
fn a_valid_but_unverifiable_last_record_still_fails_closed() {
    let path = std::env::temp_dir().join(format!(
        "agentterm-schedule-tamper-{}-{}.json",
        std::process::id(),
        super::now_ms()
    ));
    let mut task = super::normalize_draft(draft("有效指令"), None).unwrap();
    task.id = "task-keep".into();
    super::write_store(&path, std::slice::from_ref(&task)).unwrap();
    // A complete, parseable record whose digest does not match is tampering,
    // not a torn write: rolling back would resurrect earlier state.
    let tampered = concat!(
        r#"{"schema":1,"revision":2,"tasks":[],"sha256":""#,
        "0000000000000000000000000000000000000000000000000000000000000000"
    );
    let mut file = fs::OpenOptions::new().append(true).open(&path).unwrap();
    file.write_all(tampered.as_bytes()).unwrap();
    file.write_all(b"\"}\n").unwrap();
    file.sync_all().unwrap();
    drop(file);
    let before = fs::read(&path).unwrap();

    let scheduler = Scheduler::default();
    scheduler.configure(path.clone()).unwrap();
    assert!(scheduler.list().is_err());
    // The original bytes are untouched, so nothing was silently dropped.
    assert_eq!(fs::read(&path).unwrap(), before);
    let _ = fs::remove_file(path);
}

#[test]
fn cancelling_reports_and_clears_the_running_task() {
    let scheduler = Scheduler::default();
    {
        let mut inner = scheduler.lock().unwrap();
        inner.running = true;
        inner.running_task = "task-running".into();
    }
    assert_eq!(
        scheduler.running_task().unwrap().as_deref(),
        Some("task-running")
    );
    assert!(!scheduler.cancel_run("task-obsolete").unwrap());
    assert!(
        !scheduler
            .cancel_flag()
            .load(std::sync::atomic::Ordering::SeqCst)
    );
    assert!(scheduler.cancel_run("task-running").unwrap());
    assert!(
        scheduler
            .cancel_flag()
            .load(std::sync::atomic::Ordering::SeqCst)
    );

    scheduler.complete_run(
        "task-running",
        super::ScheduledRun {
            started_at_ms: 1,
            finished_at_ms: 2,
            status: "任务已被停止".into(),
            exit_code: None,
            output: String::new(),
            playbook: None,
        },
        false,
        None,
    );
    assert!(scheduler.running_task().unwrap().is_none());
    assert!(!scheduler.cancel_run("task-running").unwrap());
}

#[test]
fn shutdown_returns_immediately_when_idle_and_times_out_while_busy() {
    let scheduler = Scheduler::default();
    assert!(
        scheduler
            .shutdown(std::time::Duration::from_millis(20))
            .is_ok()
    );
    scheduler.lock().unwrap().running = true;
    assert!(
        scheduler
            .shutdown(std::time::Duration::from_millis(30))
            .is_err()
    );
}

#[test]
fn a_paused_draft_reports_the_slot_it_would_run_at() {
    let scheduler = Scheduler::default();
    let mut draft = draft("有效指令");
    draft.enabled = false;
    let saved = scheduler
        .save(ScheduledTaskDraft {
            name: draft.name.clone(),
            project_path: draft.project_path.clone(),
            tool_id: draft.tool_id.clone(),
            model: draft.model.clone(),
            prompt: draft.prompt.clone(),
            playbook: None,
            schedule: draft.schedule.clone(),
            timeout_minutes: draft.timeout_minutes,
            enabled: false,
            approval_pending: false,
            source_session_id: None,
        })
        .unwrap();
    assert!(!saved.enabled);
    assert!(saved.next_run_at_ms > super::now_ms());

    let updated = scheduler
        .update(
            &saved.id,
            ScheduledTaskDraft {
                enabled: true,
                ..draft
            },
        )
        .unwrap();
    assert_eq!(updated.next_run_at_ms, saved.next_run_at_ms);
}

fn board_task_json(id: &str, project: &str, status: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "projectId": project,
        "title": "任务",
        "status": status,
        "maxReviewRounds": 3,
        "reviewRound": 0,
        "humanApproved": false,
        "activeAttemptId": null,
        "writerLeaseId": null,
        "createdAt": 1,
        "updatedAt": 1
    })
}

fn worktree_json(
    id: &str,
    task: &str,
    path: &Path,
    archived: bool,
    lease: Option<&str>,
) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "taskId": task,
        "path": path.display().to_string(),
        "branch": "branch",
        "writerLeaseId": lease,
        "archived": archived
    })
}

fn board_snapshot(
    tasks: Vec<serde_json::Value>,
    worktrees: Vec<serde_json::Value>,
) -> agentterm_core::repository::BoardSnapshot {
    serde_json::from_value(serde_json::json!({
        "schemaVersion": 1,
        "tasks": tasks,
        "worktrees": worktrees,
        "attempts": [],
        "taskEvents": [],
        "reviewComments": []
    }))
    .unwrap()
}

#[test]
fn generic_scheduled_task_surface_hides_and_refuses_autopilot_rules() {
    let scheduler = Scheduler::default();
    let mut autopilot = super::normalize_draft(
        ScheduledTaskDraft {
            tool_id: "autopilot".into(),
            prompt: "{}".into(),
            enabled: false,
            ..draft("规则")
        },
        None,
    )
    .unwrap();
    autopilot.id = "task-autopilot".into();
    let mut generic = super::normalize_draft(draft("通用任务"), None).unwrap();
    generic.id = "task-generic".into();
    scheduler.lock().unwrap().tasks.push(autopilot);
    scheduler.lock().unwrap().tasks.push(generic);

    assert_eq!(scheduler.list().unwrap().len(), 2);
    let visible: Vec<String> = scheduler
        .list_generic()
        .unwrap()
        .into_iter()
        .map(|task| task.id)
        .collect();
    assert_eq!(visible, vec!["task-generic".to_string()]);
    let (snapshot, _) = scheduler.snapshot_generic().unwrap();
    assert_eq!(snapshot.len(), 1);
    assert_eq!(snapshot[0].id, "task-generic");

    for error in [
        scheduler
            .set_enabled_generic("task-autopilot", true)
            .unwrap_err(),
        scheduler.remove_generic("task-autopilot").unwrap_err(),
        scheduler.run_now_generic("task-autopilot").unwrap_err(),
    ] {
        assert!(error.contains("Auto 规则台"), "{error}");
    }
    // Refusals must not mutate or remove the Autopilot rule.
    let all = scheduler.list().unwrap();
    assert_eq!(all.len(), 2);
    assert!(
        !all.iter()
            .find(|task| task.id == "task-autopilot")
            .unwrap()
            .enabled
    );

    // The dedicated paths still manage the same rule.
    assert!(
        scheduler
            .set_enabled("task-autopilot", true)
            .unwrap()
            .enabled
    );
    scheduler.remove_scoped("task-autopilot", true).unwrap();
    assert_eq!(scheduler.list().unwrap().len(), 1);
}

#[test]
fn generic_running_marker_hides_autopilot_but_cancel_can_still_stop_it() {
    let scheduler = Scheduler::default();
    let mut autopilot = super::normalize_draft(
        ScheduledTaskDraft {
            tool_id: "autopilot".into(),
            prompt: "{}".into(),
            enabled: false,
            ..draft("规则")
        },
        None,
    )
    .unwrap();
    autopilot.id = "task-autopilot".into();
    let mut generic = super::normalize_draft(draft("通用任务"), None).unwrap();
    generic.id = "task-generic".into();
    {
        let mut inner = scheduler.lock().unwrap();
        inner.tasks.push(autopilot);
        inner.tasks.push(generic);
        inner.running = true;
        inner.running_task = "task-autopilot".into();
        inner.cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    }
    assert_eq!(
        scheduler.running_task().unwrap().as_deref(),
        Some("task-autopilot")
    );
    assert_eq!(scheduler.running_task_generic().unwrap(), None);
    // Stopping is the one safe generic control and remains available.
    assert!(scheduler.cancel_run("task-autopilot").unwrap());
    {
        let mut inner = scheduler.lock().unwrap();
        inner.running = true;
        inner.running_task = "task-generic".into();
        inner.cancel = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
    }
    assert_eq!(
        scheduler.running_task_generic().unwrap().as_deref(),
        Some("task-generic")
    );
}

#[test]
fn autopilot_schedule_and_tool_listing_are_guarded() {
    let mut event_rule = draft("规则");
    event_rule.tool_id = "autopilot".into();
    event_rule.prompt = "{}".into();
    event_rule.schedule = ScheduleSpec::GitEvent {
        event: "push".into(),
    };
    let error = super::normalize_draft(event_rule, None).unwrap_err();
    assert!(error.contains("只支持 HEAD 变化 Git 事件"), "{error}");

    let mut unknown = draft("规则");
    unknown.tool_id = "shell".into();
    let error = super::normalize_draft(unknown, None).unwrap_err();
    assert!(error.contains("Autopilot"), "{error}");
}

#[test]
fn git_head_events_bind_the_project_and_survive_scheduler_restart() {
    use crate::projects::ProjectStore;
    use std::process::Command;

    let root = std::env::temp_dir().join(format!(
        "agentterm-event-{}-{}",
        std::process::id(),
        super::now_ms()
    ));
    fs::create_dir(&root).unwrap();
    let repo = root.join("repo");
    fs::create_dir(&repo).unwrap();
    let git = |args: &[&str]| {
        let output = Command::new("git")
            .current_dir(&repo)
            .args(args)
            .output()
            .unwrap();
        assert!(
            output.status.success(),
            "Git fixture command failed: {args:?}"
        );
        String::from_utf8(output.stdout).unwrap().trim().to_owned()
    };
    git(&["init", "-q"]);
    git(&["config", "user.email", "fixture@example.invalid"]);
    git(&["config", "user.name", "AgentTerm fixture"]);
    git(&["commit", "--allow-empty", "-qm", "initial"]);
    let initial = git(&["rev-parse", "HEAD"]);
    let projects = ProjectStore::default();
    let project = projects.add(&repo.to_string_lossy()).unwrap();
    let path = root.join("scheduler.json");
    let scheduler = Scheduler::default();
    scheduler.configure(path.clone()).unwrap();
    scheduler.attach_projects(projects.handle()).unwrap();
    let rule = || ScheduledTaskDraft {
        project_path: project.path.clone(),
        tool_id: "autopilot".into(),
        schedule: ScheduleSpec::GitEvent {
            event: "head-changed".into(),
        },
        ..draft("fixture")
    };
    let saved = scheduler.save(rule()).unwrap();
    assert!(!saved.enabled);
    let enabled = scheduler.set_enabled(&saved.id, true).unwrap();
    assert_eq!(enabled.git_head.as_deref(), Some(initial.as_str()));
    let observe = |task: &super::ScheduledTask| super::registered_head(task, Some(&projects));
    scheduler.poll_git_events(observe).unwrap();
    scheduler
        .tick_with(|_, _, _| panic!("initial HEAD is not an event"))
        .unwrap();
    git(&["commit", "--allow-empty", "-qm", "next"]);
    let changed = git(&["rev-parse", "HEAD"]);
    scheduler.poll_git_events(observe).unwrap();
    let pending = scheduler.list().unwrap().remove(0);
    assert_eq!(pending.git_head.as_deref(), Some(changed.as_str()));
    let slot = pending.last_event_at_ms.unwrap();
    assert!(pending.next_run_at_ms <= super::now_ms());
    scheduler.poll_git_events(observe).unwrap();
    assert_eq!(scheduler.list().unwrap()[0], pending);

    // Reopening before execution preserves the event. A second reopen inside
    // execution sees the durable intent and cannot replay the consumed slot.
    let restarted = Scheduler::default();
    restarted.configure(path.clone()).unwrap();
    restarted.attach_projects(projects.handle()).unwrap();
    restarted
        .tick_with(|task, _, fired| {
            assert_eq!(fired, slot);
            assert_eq!(task.git_head.as_deref(), Some(changed.as_str()));
            let recovered = Scheduler::default();
            recovered.configure(path.clone()).unwrap();
            let persisted = recovered.list().unwrap().remove(0);
            assert_eq!(persisted.next_run_at_ms, u64::MAX);
            assert_eq!(persisted.runs[0].status, "待核实");
            assert!(
                persisted.runs[0]
                    .output
                    .contains(&super::autopilot_idempotency_key(&task.id, slot))
            );
            recovered.poll_git_events(observe).unwrap();
            recovered
                .tick_with(|_, _, _| panic!("event already consumed"))
                .unwrap();
            super::ScheduledRun {
                started_at_ms: slot,
                finished_at_ms: slot,
                status: "失败".into(),
                exit_code: None,
                output: "fixture failed".into(),
                playbook: None,
            }
        })
        .unwrap();
    restarted.poll_git_events(observe).unwrap();
    restarted
        .tick_with(|_, _, _| panic!("failed event cannot replay"))
        .unwrap();
    let completed = restarted.list().unwrap().remove(0);
    assert_eq!(completed.runs.len(), 1);
    assert!(completed.runs[0].output.contains(&changed));

    // A lost RPC response is reconciled by the original issue, never replayed.
    git(&["commit", "--allow-empty", "-qm", "unknown-result"]);
    restarted.poll_git_events(observe).unwrap();
    {
        let mut inner = restarted.lock().unwrap();
        let task = &mut inner.tasks[0];
        let intent = super::event_intent(task, task.last_event_at_ms.unwrap());
        task.next_run_at_ms = u64::MAX;
        task.runs.insert(0, intent);
        super::persist(&inner).unwrap();
    }
    assert!(restarted.update(&saved.id, rule()).is_err());
    restarted
        .reconcile_event_intents(|_| Err("offline".into()))
        .unwrap();
    assert_eq!(restarted.list().unwrap()[0].runs[0].status, "待核实");
    restarted
        .reconcile_event_intents(|key| {
            assert!(key.starts_with("autopilot:"));
            Ok(Some("recovered-run".into()))
        })
        .unwrap();
    assert_eq!(restarted.list().unwrap()[0].runs[0].status, "已核实派发");
    assert!(
        restarted.list().unwrap()[0].runs[0]
            .output
            .contains("run=recovered-run")
    );
    let edited = restarted.update(&saved.id, rule()).unwrap();
    assert!(!edited.enabled);
    assert!(edited.git_head.is_none());
    git(&["commit", "--allow-empty", "-qm", "disabled"]);
    restarted.poll_git_events(observe).unwrap();
    restarted
        .tick_with(|_, _, _| panic!("disabled rule"))
        .unwrap();
    restarted.set_enabled(&saved.id, true).unwrap();
    restarted.poll_git_events(observe).unwrap();
    restarted
        .tick_with(|_, _, _| panic!("re-enable establishes a fresh baseline"))
        .unwrap();
    projects.remove(&project.id).unwrap();
    restarted.poll_git_events(observe).unwrap();
    let missing = restarted.list().unwrap().remove(0);
    assert!(missing.git_event_error.is_some());
    assert_eq!(missing.next_run_at_ms, u64::MAX);
}

#[test]
fn autopilot_idempotency_key_anchors_the_fired_slot() {
    assert_eq!(
        super::autopilot_idempotency_key("task-1", 1_700_000_000_000),
        "autopilot:task-1:1700000000000"
    );
    assert_ne!(
        super::autopilot_idempotency_key("task-1", 10),
        super::autopilot_idempotency_key("task-1", 20)
    );
}

#[test]
fn autopilot_target_skips_done_leased_archived_and_missing_worktrees() {
    let root = std::env::temp_dir().join(format!("agentterm-autopilot-target-{}", super::now_ms()));
    fs::create_dir_all(&root).unwrap();
    let first_path = root.join("first");
    let second_path = root.join("second");
    fs::create_dir_all(&first_path).unwrap();
    fs::create_dir_all(&second_path).unwrap();
    let missing = root.join("missing");
    let project = "project-1";

    let done = board_snapshot(
        vec![board_task_json("task-done", project, "Done")],
        vec![worktree_json(
            "wt-done",
            "task-done",
            &first_path,
            false,
            None,
        )],
    );
    assert!(
        super::select_autopilot_target(&done, project)
            .unwrap_err()
            .contains("没有未完成")
    );

    let archived = board_snapshot(
        vec![board_task_json("task-1", project, "Todo")],
        vec![worktree_json("wt-1", "task-1", &first_path, true, None)],
    );
    assert!(super::select_autopilot_target(&archived, project).is_err());

    let leased = board_snapshot(
        vec![board_task_json("task-1", project, "Todo")],
        vec![worktree_json(
            "wt-1",
            "task-1",
            &first_path,
            false,
            Some("lease-1"),
        )],
    );
    assert!(super::select_autopilot_target(&leased, project).is_err());

    let missing_path = board_snapshot(
        vec![board_task_json("task-1", project, "Todo")],
        vec![worktree_json("wt-1", "task-1", &missing, false, None)],
    );
    assert!(super::select_autopilot_target(&missing_path, project).is_err());

    let ambiguous = board_snapshot(
        vec![
            board_task_json("task-1", project, "Todo"),
            board_task_json("task-2", project, "InProgress"),
        ],
        vec![
            worktree_json("wt-1", "task-1", &first_path, false, None),
            worktree_json("wt-2", "task-2", &second_path, false, None),
        ],
    );
    assert!(
        super::select_autopilot_target(&ambiguous, project)
            .unwrap_err()
            .contains("多个")
    );

    let ready = board_snapshot(
        vec![
            board_task_json("task-done", project, "Done"),
            board_task_json("task-1", project, "InReview"),
            board_task_json("task-1", "other-project", "Todo"),
        ],
        vec![
            worktree_json("wt-done", "task-done", &first_path, false, None),
            worktree_json("wt-1", "task-1", &first_path, false, None),
            worktree_json("wt-2", "task-2", &second_path, false, None),
        ],
    );
    let target = super::select_autopilot_target(&ready, project).unwrap();
    assert_eq!(target.task_id, "task-1");
    assert_eq!(target.worktree_id, "wt-1");
}
