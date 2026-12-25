use super::{DataWorkflowPackInput, PlanInput, TaskLedgerState, TaskLedgerView, WorkbenchView};
use crate::data_mcp::ReadonlyQueryInput;
use crate::projects::ProjectStore;
use crate::sessions::SessionManager;
use crate::task_document::{ArtifactPreview, SessionLink};
use crate::task_ledger::Phase;
use std::path::PathBuf;

#[tauri::command(async)]
pub fn recover_main_task_reservation(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    release: bool,
) -> Result<WorkbenchView, String> {
    state.recover(&projects, &task_id, generation, expected_revision, release)
}

#[tauri::command(async)]
pub fn resume_main_task_after_recovery(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
) -> Result<WorkbenchView, String> {
    state.resume_after_recovery(&task_id, generation, expected_revision)
}

#[tauri::command(async)]
pub fn release_completed_task(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
) -> Result<WorkbenchView, String> {
    state.release_completed(&task_id, generation, expected_revision)
}

#[tauri::command(async)]
pub fn workbench_snapshot(
    state: tauri::State<'_, TaskLedgerState>,
) -> Result<WorkbenchView, String> {
    state.workbench()
}

#[tauri::command(async)]
pub fn create_workbench_task(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    input: PlanInput,
) -> Result<WorkbenchView, String> {
    state.create_task(&projects, input)
}

#[tauri::command(async)]
#[allow(clippy::too_many_arguments)] // Tauri injects state beside the IPC args.
pub fn enqueue_workbench_task(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    sessions: tauri::State<'_, SessionManager>,
    task_id: String,
    project_id: String,
    request_id: String,
    summary: String,
    source_session_id: Option<String>,
) -> Result<WorkbenchView, String> {
    let source_session_id = source_session_id
        .map(|session_id| {
            let info = sessions
                .session_info(&session_id)
                .map_err(|_| "来源会话不存在或已经结束，不能排队".to_string())?;
            if info.project_path != project_id {
                return Err("来源会话不属于当前项目，不能排队".to_string());
            }
            Ok(info.id)
        })
        .transpose()?;
    state.enqueue_with_source(
        &projects,
        source_session_id.as_deref(),
        &task_id,
        &project_id,
        &request_id,
        &summary,
    )
}

#[tauri::command(async)]
pub fn prepare_and_promote_next_queued_workbench_task(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    expected_revision: u64,
    input: PlanInput,
) -> Result<WorkbenchView, String> {
    state.prepare_and_promote(&projects, expected_revision, input)
}

#[tauri::command(async)]
pub fn attach_queued_task_plan(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    task_id: String,
    request_id: String,
    expected_revision: u64,
    input: PlanInput,
) -> Result<WorkbenchView, String> {
    state.attach_queued_plan(&projects, &task_id, &request_id, expected_revision, input)
}

#[tauri::command(async)]
pub fn cancel_queued_workbench_task(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    request_id: String,
    expected_revision: u64,
) -> Result<WorkbenchView, String> {
    state.cancel_queued(&task_id, &request_id, expected_revision)
}

#[tauri::command(async)]
pub fn promote_next_queued_workbench_task(
    state: tauri::State<'_, TaskLedgerState>,
    expected_revision: u64,
) -> Result<WorkbenchView, String> {
    state.promote_next(expected_revision)
}

#[tauri::command(async)]
pub fn attach_task_plan(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    input: PlanInput,
) -> Result<WorkbenchView, String> {
    let (snapshot, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    let active = snapshot
        .active
        .as_ref()
        .ok_or_else(|| "没有当前主任务".to_string())?;
    if !active.phase.is_reserved() || active.project_id != input.project_id {
        return Err("仅可为当前未派发任务补全计划".into());
    }
    let plan = state.plan_input(&projects, input, task_id, generation)?;
    store.create(plan)?;
    state.workbench()
}

#[tauri::command(async)]
pub fn reference_task_artifact(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    relative_path: String,
    label: String,
) -> Result<WorkbenchView, String> {
    let (_, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    store.reference(&relative_path, &label)?;
    state.workbench()
}

#[tauri::command(async)]
pub fn create_data_workflow_pack(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    pack: DataWorkflowPackInput,
) -> Result<WorkbenchView, String> {
    let (_, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    match pack.kind.as_str() {
        "readonly_diagnostic" => {
            store.write_text_artifact(
                "agentterm-readonly-diagnostic.md",
                "只读数据排障说明",
                "# 只读数据排障草稿\n\n先确认源表、字段口径和时间分区。仅执行 SELECT 或元数据读取，禁止 DDL、DML、DROP 和生产节点提交。记录查询时间、分区范围、结果摘要和未决问题。\n",
            )?;
            store.write_text_artifact(
                "agentterm-readonly-diagnostic.sql",
                "只读数据排障 SQL 草稿",
                "-- 本地草稿，执行前必须确认表结构、字段和分区。\n-- 禁止 INSERT、UPDATE、DELETE、ALTER、DROP 和节点提交。\nSELECT * FROM <confirmed_source_table> WHERE <partition_column> >= '<start_partition>' AND <partition_column> < '<end_partition>' LIMIT 100;\n",
            )?;
            store.write_text_artifact(
                "agentterm-readonly-evidence.md",
                "只读数据排障证据模板",
                "# 只读数据排障证据\n\n- 查询时间：待填写\n- 数据引擎：待填写\n- 源表与分区：待填写\n- SQL 文件：agentterm-readonly-diagnostic.sql\n- 结果摘要：待填写\n- 未决问题：待填写\n",
            )?;
        }
        "modeling" => {
            store.write_text_artifact(
                "agentterm-model-design.md",
                "建模设计草稿",
                "# 建模设计草稿\n\n- 目标表：agentterm_model_draft\n- 数据粒度：每个 source_system + record_id + event_time 一行\n- 主键候选：source_system, record_id, event_time\n- 分区：dt 日分区\n- 来源：agentterm_source_draft（本地候选名称，提交前必须替换为已核实源表）\n\n本目录文件只作为本地候选。执行前必须核对线上表结构、词根、字段映射和用户授权。\n",
            )?;
            store.write_text_artifact(
                "agentterm-model-fields.csv",
                "建模字段清单草稿",
                "column_name,data_type,is_nullable,description,source_column,root_check\nsource_system,string,false,来源系统,source_system,pending\nrecord_id,bigint,false,来源记录标识,record_id,pending\nevent_time,datetime,false,事件发生时间,event_time,pending\n",
            )?;
            store.write_text_artifact(
                "agentterm-model-schedule.md",
                "建模调度计划草稿",
                "# 建模调度计划草稿\n\n- 依赖：agentterm_source_draft 的 dt 分区。\n- 调度周期：日调度，具体 cron 待确认。\n- 水位窗口：dt = '<dt>'，执行前核对最新分区，避免重复灌数。\n- 失败处理：保留实例和错误证据，不自动重跑生产任务。\n- 发布动作：需要具体节点和用户授权。\n",
            )?;
            store.write_text_artifact(
                "agentterm-model-ddl.sql",
                "建模 DDL 草稿",
                "-- 本地 DDL 草稿，未经词根校验和用户授权，不执行。\nCREATE TABLE IF NOT EXISTS agentterm_model_draft (\n  source_system STRING COMMENT '来源系统',\n  record_id BIGINT COMMENT '来源记录标识',\n  event_time DATETIME COMMENT '事件发生时间'\n) PARTITIONED BY (dt STRING) LIFECYCLE 7;\n",
            )?;
            store.write_text_artifact(
                "agentterm-model-dml.sql",
                "建模 DML 草稿",
                "-- 本地 DML 草稿，未经字段映射、分区核对和用户授权，不执行。\nINSERT OVERWRITE TABLE agentterm_model_draft PARTITION (dt = '<dt>')\nSELECT source_system, record_id, event_time\nFROM agentterm_source_draft\nWHERE dt = '<dt>';\n",
            )?;
        }
        _ => return Err("未知数据工作流草稿类型".into()),
    }
    state.workbench()
}

#[tauri::command(async)]
pub fn run_readonly_data_query(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    query: ReadonlyQueryInput,
) -> Result<WorkbenchView, String> {
    let (_, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    let evidence = crate::data_mcp::run(&query);
    let digest = evidence.sql_sha256().to_string();
    let evidence_digest = crate::data_mcp::evidence_artifact_suffix(&evidence)?;
    let evidence_json = crate::data_mcp::evidence_json(&evidence)?;
    if crate::data_mcp::validate_readonly_sql(&query.sql).is_ok() {
        store.write_text_artifact(
            &format!("agentterm-readonly-query-{digest}.sql"),
            "只读数据查询 SQL",
            &query.sql,
        )?;
    }
    store.write_text_artifact(
        &format!("agentterm-readonly-query-{evidence_digest}.md"),
        "只读数据查询证据",
        &crate::data_mcp::evidence_markdown(&evidence),
    )?;
    store.write_text_artifact(
        &format!("agentterm-readonly-query-{evidence_digest}.json"),
        "只读数据查询证据 JSON",
        &evidence_json,
    )?;
    state.workbench()
}

#[tauri::command(async)]
pub fn associate_task_session(
    state: tauri::State<'_, TaskLedgerState>,
    sessions: tauri::State<'_, SessionManager>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    session_id: String,
) -> Result<WorkbenchView, String> {
    let info = sessions
        .session_info(&session_id)
        .map_err(|_| "CLI 会话不存在或已经结束，不能关联".to_string())?;
    let session = SessionLink {
        id: info.id,
        tool_id: info.tool_id,
        tool_name: info.tool_name,
        project_path: info.project_path,
    };
    let (snapshot, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    let active = snapshot
        .active
        .as_ref()
        .ok_or_else(|| "没有当前主任务".to_string())?;
    if active.project_id != session.project_path {
        return Err("只能关联同一项目下的 CLI 会话".into());
    }
    let document = store.snapshot()?;
    if document.plan.project_id != active.project_id
        || document.plan.task_id != task_id
        || document.plan.generation != generation
    {
        return Err("任务计划与当前账本不匹配，不能关联会话".into());
    }
    // The registry lock stays held across the write. A session exit removes
    // the entry under the same lock, so it cannot interleave between the
    // liveness check and the persisted binding (no stale link is written).
    sessions.with_live_session(&session_id, |live| {
        if live.id != session.id || live.tool_id != session.tool_id {
            return Err("CLI 会话已变化，请重新关联".into());
        }
        store.associate_session(session)?;
        Ok(())
    })?;
    state.workbench()
}

#[tauri::command(async)]
pub fn reassociate_task_session_after_recovery(
    state: tauri::State<'_, TaskLedgerState>,
    sessions: tauri::State<'_, SessionManager>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    previous_session_id: String,
    session_id: String,
) -> Result<WorkbenchView, String> {
    let info = sessions
        .session_info(&session_id)
        .map_err(|_| "当前 CLI 会话不存在或已结束".to_string())?;
    let (_, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    state
        .ledger()?
        .while_recovered(
            &state.owner_id,
            &task_id,
            generation,
            expected_revision,
            || -> Result<(), String> {
                if previous_session_id != session_id
                    && sessions.session_info(&previous_session_id).is_ok()
                {
                    return Err("原关联会话仍在运行，请继续使用原会话或先结束它".into());
                }
                sessions.with_live_session(&session_id, |live| {
                    if live.id != info.id || live.tool_id != info.tool_id {
                        return Err("当前 CLI 会话已变化，请重新关联".into());
                    }
                    store.reassociate_session(
                        &previous_session_id,
                        SessionLink {
                            id: info.id,
                            tool_id: info.tool_id,
                            tool_name: info.tool_name,
                            project_path: info.project_path,
                        },
                    )?;
                    Ok(())
                })?;
                Ok(())
            },
        )
        .map_err(|error| error.to_string())??;
    state.workbench()
}

#[tauri::command(async)]
pub fn dispatch_controlled_task(
    state: tauri::State<'_, TaskLedgerState>,
    sessions: tauri::State<'_, SessionManager>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    session_id: String,
) -> Result<WorkbenchView, String> {
    let (ticket, plan, store) = state.prepare_controlled_dispatch(
        &sessions,
        &task_id,
        generation,
        expected_revision,
        &session_id,
    )?;
    state.start_controlled_dispatch(ticket, plan, store)?;
    state.workbench()
}

#[tauri::command(async)]
pub fn dispatch_team_task(
    state: tauri::State<'_, TaskLedgerState>,
    sessions: tauri::State<'_, SessionManager>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    session_id: String,
    reply: Option<String>,
) -> Result<WorkbenchView, String> {
    let runtime = state.runtime.lock_active();
    if runtime.is_some() {
        return Err("已有受控派发正在运行，请先核对当前状态".into());
    }
    let (snapshot, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    let active = snapshot
        .active
        .as_ref()
        .ok_or_else(|| "没有当前主任务".to_string())?;
    if !matches!(
        active.phase,
        Phase::Reserved | Phase::RecoveredReserved | Phase::WaitingInput
    ) {
        return Err("当前任务阶段不能派发团队步骤".into());
    }
    let document = store.snapshot()?;
    if document.plan.task_id != task_id
        || document.plan.generation != generation
        || document.plan.project_id != active.project_id
    {
        return Err("任务计划与当前账本不匹配，不能派发".into());
    }
    let info = sessions
        .session_info(&session_id)
        .map_err(|_| "关联的 Claude Code 会话不存在或已经结束".to_string())?;
    crate::task_dispatch::validate_controlled_dispatch(
        &snapshot,
        &document,
        &info,
        &session_id,
        &task_id,
        generation,
        expected_revision,
    )?;
    if info.tool_id != "claude" {
        return Err("自动团队流程当前仅支持已关联的 Claude Code 会话".into());
    }
    let step = crate::task_relay::team_next_step_for_command(&document, reply.as_deref())?;
    let _ = crate::task_team::prompt(
        &crate::task_relay::Ticket {
            task_id: task_id.clone(),
            owner_id: state.owner_id.clone(),
            generation,
            revision: expected_revision,
        },
        &document,
        &step,
        &format!(
            "{generation}:{}:{}",
            expected_revision,
            crate::task_relay::team_role_number_for_command(&step)?
        ),
        reply.as_deref(),
    )
    .map_err(|error| format!("团队计划校验失败：{error:?}"))?;
    let project_dir = PathBuf::from(&info.project_path)
        .canonicalize()
        .map_err(|_| "项目目录不可用，不能派发".to_string())?;
    let ticket = crate::task_relay::Ticket {
        task_id,
        owner_id: state.owner_id.clone(),
        generation,
        revision: expected_revision,
    };
    let plan = crate::task_relay::Plan {
        project_dir,
        goal: document.plan.goal,
        worker: crate::task_relay::Cli::Claude,
        reviewer: crate::task_relay::Cli::Claude,
        timeout: std::time::Duration::from_secs(300),
    };
    drop(runtime);
    state.start_team_dispatch(ticket, plan, store, reply)?;
    state.workbench()
}

#[tauri::command(async)]
pub fn request_stop_controlled_task(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
) -> Result<WorkbenchView, String> {
    state.request_controlled_stop(&task_id, generation, expected_revision)
}

#[tauri::command(async)]
pub fn preview_task_artifact(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    artifact_id: String,
) -> Result<ArtifactPreview, String> {
    let (_, store) = state.current_store(&task_id, generation, expected_revision, false)?;
    store.preview(&artifact_id)
}

#[tauri::command(async)]
pub fn task_ledger_initialize(
    state: tauri::State<'_, TaskLedgerState>,
) -> Result<TaskLedgerView, String> {
    state
        .ledger()?
        .initialize()
        .map(|snapshot| state.view(snapshot))
        .map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn task_ledger_snapshot(
    state: tauri::State<'_, TaskLedgerState>,
) -> Result<TaskLedgerView, String> {
    state
        .ledger()?
        .snapshot()
        .map(|snapshot| state.view(snapshot))
        .map_err(|error| error.to_string())
}

#[tauri::command(async)]
pub fn claim_main_task(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    task_id: String,
    project_id: String,
) -> Result<TaskLedgerView, String> {
    state.claim(&projects, &task_id, &project_id)
}

#[tauri::command(async)]
pub fn cancel_main_task_reservation(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
) -> Result<TaskLedgerView, String> {
    state
        .ledger()?
        .cancel_reservation(&state.owner_id, &task_id, generation, expected_revision)
        .map(|snapshot| state.view(snapshot))
        .map_err(|error| error.to_string())
}
