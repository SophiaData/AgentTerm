use super::knowledge_candidate::KnowledgeCandidate;
use super::{
    AuthorizationInput, DataWorkflowPackInput, ExternalOperationContext, ExternalOperationInput,
    ExternalReceiptInput, ExternalReceiptReconciliationInput, GitHubIssuePreview, PlanInput,
    TaskHistoryCursor, TaskHistoryDetailView, TaskHistoryPageView, TaskLedgerState,
    TaskLedgerView, WorkbenchView,
};
use crate::data_mcp::{EVIDENCE_PREFIX, QueryEvidence, ReadonlyQueryInput};
use crate::projects::ProjectStore;
use crate::sessions::SessionManager;
use crate::task_document::{
    ArtifactPreview, DiagnosticReportInput, DiagnosticReportView, DocumentStore,
    MANUAL_VERIFIED_SUCCEEDED, SessionLink, validate_manual_reconciliation_input,
};
use crate::task_ledger::Phase;
use std::path::PathBuf;
use std::time::{SystemTime, UNIX_EPOCH};
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons};

fn now_millis() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as u64
}

pub(super) fn query_evidence_registration_failure(job_code: &str, error: &str) -> String {
    let job_label = if crate::data_mcp::valid_job_code(job_code) {
        job_code
    } else {
        "未知作业号"
    };
    format!(
        "查询作业 `{job_label}` 已返回，但结果登记失败：{error}。已保留作业号供人工核实；禁止重放或重新提交原查询。"
    )
}

enum PreparedExternalOperation {
    Teambition(crate::teambition::AuthorizedOperation),
    Knowledge(KnowledgeCandidate),
}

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
    expected_document_revision: u64,
) -> Result<WorkbenchView, String> {
    state.release_completed(
        &task_id,
        generation,
        expected_revision,
        expected_document_revision,
    )
}

#[tauri::command(async)]
pub fn manual_end_task(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    expected_document_revision: u64,
) -> Result<WorkbenchView, String> {
    state.manual_end(
        &task_id,
        generation,
        expected_revision,
        expected_document_revision,
    )
}

#[tauri::command(async)]
pub fn workbench_snapshot(
    state: tauri::State<'_, TaskLedgerState>,
    selected_task_id: Option<String>,
) -> Result<WorkbenchView, String> {
    state.workbench_selected(selected_task_id.as_deref())
}

#[tauri::command(async)]
pub fn task_history_list(
    state: tauri::State<'_, TaskLedgerState>,
    cursor: Option<TaskHistoryCursor>,
    limit: Option<u32>,
) -> Result<TaskHistoryPageView, String> {
    state.history_page(cursor, limit)
}

#[tauri::command(async)]
pub fn task_history_detail(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
) -> Result<TaskHistoryDetailView, String> {
    state.history_detail(&task_id, generation)
}

#[tauri::command(async)]
pub fn preview_task_history_artifact(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    artifact_id: String,
) -> Result<ArtifactPreview, String> {
    state.history_preview(&task_id, generation, &artifact_id)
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
pub fn reserve_teambition_plan(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    board_task_id: String,
    expected_board_revision: u64,
    expected_ledger_revision: u64,
    input: PlanInput,
) -> Result<WorkbenchView, String> {
    state.reserve_teambition_plan(
        &projects,
        &board_task_id,
        expected_board_revision,
        expected_ledger_revision,
        input,
    )
}

#[tauri::command(async)]
pub fn preview_github_issue(
    state: tauri::State<'_, TaskLedgerState>,
    reference: String,
) -> Result<GitHubIssuePreview, String> {
    state.preview_github_issue(&reference)
}

#[tauri::command(async)]
pub fn reserve_github_issue_plan(
    state: tauri::State<'_, TaskLedgerState>,
    projects: tauri::State<'_, ProjectStore>,
    reference: String,
    expected_content_sha256: String,
    expected_ledger_revision: u64,
    input: PlanInput,
) -> Result<WorkbenchView, String> {
    state.reserve_github_issue_plan(
        &projects,
        &reference,
        &expected_content_sha256,
        expected_ledger_revision,
        input,
    )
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
    let source_session = source_session_id
        .map(|session_id| {
            sessions
                .session_info(&session_id)
                .map_err(|_| "来源会话不存在或已经结束，不能排队".to_string())
        })
        .transpose()?;
    enqueue_workbench_task_with_source(
        &state,
        &projects,
        source_session.as_ref(),
        &task_id,
        &project_id,
        &request_id,
        &summary,
    )
}

pub(super) fn enqueue_workbench_task_with_source(
    state: &TaskLedgerState,
    projects: &ProjectStore,
    source_session: Option<&crate::sessions::SessionInfo>,
    task_id: &str,
    project_id: &str,
    request_id: &str,
    summary: &str,
) -> Result<WorkbenchView, String> {
    let source_session_id = source_session
        .map(|info| {
            if info.project_path != project_id {
                return Err("来源会话不属于当前项目，不能排队".to_string());
            }
            Ok(info.id.as_str())
        })
        .transpose()?;
    state.enqueue_with_source(
        projects,
        source_session_id,
        task_id,
        project_id,
        request_id,
        summary,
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
    state.attach_plan(&projects, &task_id, generation, expected_revision, input)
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
    state.workbench_selected(Some(&task_id))
}

#[tauri::command(async)]
pub fn record_task_authorization(
    app: tauri::AppHandle,
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    input: AuthorizationInput,
) -> Result<WorkbenchView, String> {
    let (_, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    let document = store.snapshot()?;
    let binding = document.artifact_binding(&input.artifact_ids)?;
    let expires = input
        .expires_at_ms
        .map_or_else(|| "无".into(), |value| value.to_string());
    let confirmed = app
        .dialog()
        .message(format!(
            "任务 {task_id}\n授权人 {}\n对象 {}\n动作 {}\n范围 {}\n产物 SHA-256 {binding}\n过期时间戳 {expires}",
            input.user, input.object, input.action, input.scope
        ))
        .title("确认任务授权")
        .buttons(MessageDialogButtons::OkCancelCustom(
            "保存授权".into(),
            "取消".into(),
        ))
        .blocking_show();
    if !confirmed {
        return Err("已取消授权".into());
    }
    let (_, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    if store.snapshot()?.artifact_binding(&input.artifact_ids)? != binding {
        return Err("产物版本已变化，请重新核对授权".into());
    }
    store.record_authorization(crate::task_document::AuthorizationRecord {
        authorization_id: input.authorization_id,
        idempotency_key: input.idempotency_key,
        user: input.user,
        object: input.object,
        action: input.action,
        scope: input.scope,
        artifact_binding_sha256: binding,
        granted_at_ms: now_millis(),
        expires_at_ms: input.expires_at_ms,
    })?;
    state.workbench_selected(Some(&task_id))
}

#[tauri::command(async)]
pub fn record_external_receipt(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    input: ExternalReceiptInput,
) -> Result<WorkbenchView, String> {
    let (_, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    let document = store.snapshot()?;
    let binding = document.artifact_binding(&input.artifact_ids)?;
    let document_revision = document.revision;
    state.record_external_receipt(
        ExternalOperationContext {
            task_id: &task_id,
            generation,
            expected_revision,
            document_revision,
            binding: &binding,
        },
        input,
    )
}

#[tauri::command(async)]
pub fn reconcile_external_receipt(
    app: tauri::AppHandle,
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    expected_document_revision: u64,
    input: ExternalReceiptReconciliationInput,
) -> Result<WorkbenchView, String> {
    validate_manual_reconciliation_input(&input.result, &input.basis)?;
    let receipt = state.preview_external_reconciliation(
        &task_id,
        generation,
        expected_revision,
        expected_document_revision,
        &input.receipt_id,
    )?;
    let result_label = if input.result == MANUAL_VERIFIED_SUCCEEDED {
        "人工核实已成功"
    } else {
        "人工核实已失败"
    };
    let confirmed = app
        .dialog()
        .message(format!(
            "任务 {task_id}\n系统 {}\n对象 {}\n动作 {}\n回执 {}\n原状态 {}\n人工核实结论 {result_label}\n核实依据 {}\n\n此操作只登记人工核实结论，不重试原操作，不修改原回执，也不代表系统已验证执行、任务验收或任务完成。",
            receipt.external_system,
            receipt.external_object,
            receipt.action,
            receipt.receipt_id,
            receipt.status,
            input.basis
        ))
        .title("确认登记人工核实")
        .buttons(MessageDialogButtons::OkCancelCustom(
            "记录人工核实".into(),
            "取消".into(),
        ))
        .blocking_show();
    if !confirmed {
        return Err("已取消人工核实".into());
    }
    state.reconcile_external_receipt(
        &task_id,
        generation,
        expected_revision,
        expected_document_revision,
        input,
    )
}

#[tauri::command(async)]
pub fn execute_authorized_external_operation(
    app: tauri::AppHandle,
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    input: ExternalOperationInput,
) -> Result<WorkbenchView, String> {
    let (snapshot, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    let document = store.snapshot()?;
    let active = snapshot
        .active
        .as_ref()
        .ok_or_else(|| "没有当前主任务".to_string())?;
    if document.plan.task_id != task_id
        || document.plan.generation != generation
        || document.plan.project_id != active.project_id
    {
        return Err("任务计划与当前账本不匹配，不能执行外部操作".into());
    }
    let document_revision = document.revision;
    let binding = document.artifact_binding(&input.artifact_ids)?;
    if let Some(receipt) = document
        .external_receipts
        .iter()
        .find(|receipt| receipt.idempotency_key == input.idempotency_key)
    {
        if receipt.operation_kind != input.operation_kind
            || receipt.external_system != input.external_system
            || receipt.external_object != input.external_object
            || receipt.action != input.action
            || receipt.authorization_id != input.authorization_id
            || receipt.artifact_binding_sha256 != binding
        {
            return Err("幂等键已用于不同请求，请核实原回执".into());
        }
        return state.workbench_selected(Some(&task_id));
    }
    let authorization = document
        .authorizations
        .iter()
        .find(|item| item.authorization_id == input.authorization_id)
        .ok_or("外部操作引用的授权不存在")?;
    if authorization.object != input.external_object
        || authorization.action != input.action
        || authorization.artifact_binding_sha256 != binding
        || authorization
            .expires_at_ms
            .is_some_and(|expires| now_millis() > expires)
    {
        return Err("外部操作与对象、动作、产物版本或授权有效期不一致".into());
    }
    let operation = match input.operation_kind.as_str() {
        "knowledge_candidate" => PreparedExternalOperation::Knowledge(KnowledgeCandidate::prepare(
            &store, &document, &input,
        )?),
        "teambition_create" | "teambition_status_update"
            if input.external_system == "teambition" && input.action == input.operation_kind =>
        {
            PreparedExternalOperation::Teambition(crate::teambition::prepare_authorized_operation(
                &input.operation_kind,
                &input.external_object,
                input.content.as_deref(),
                input.note.as_deref(),
                input.status_name.as_deref(),
            )?)
        }
        _ => return Err("外部系统、操作类型与授权动作不匹配".into()),
    };
    let description = match &operation {
        PreparedExternalOperation::Knowledge(candidate) => format!(
            "候选标题 {}\n审核收件箱 {}",
            candidate.title,
            candidate.inbox().display()
        ),
        PreparedExternalOperation::Teambition(_) if input.operation_kind == "teambition_create" => {
            format!(
                "需求标题 {}\n备注 {}",
                input.content.as_deref().unwrap_or_default(),
                input.note.as_deref().unwrap_or_default()
            )
        }
        PreparedExternalOperation::Teambition(_) => format!(
            "目标状态 {}",
            input.status_name.as_deref().unwrap_or_default()
        ),
    };
    let confirmed = app
        .dialog()
        .message(format!(
            "系统 {}\n对象 {}\n动作 {}\n授权 {}\n范围 {}\n产物 SHA-256 {binding}\n\n{description}",
            input.external_system,
            input.external_object,
            input.action,
            input.authorization_id,
            authorization.scope
        ))
        .title("确认执行外部操作")
        .buttons(MessageDialogButtons::OkCancelCustom(
            "执行".into(),
            "取消".into(),
        ))
        .blocking_show();
    if !confirmed {
        return Err("已取消外部操作".into());
    }
    state.run_external_operation(
        ExternalOperationContext {
            task_id: &task_id,
            generation,
            expected_revision,
            document_revision,
            binding: &binding,
        },
        input,
        || match operation {
            PreparedExternalOperation::Teambition(operation) => {
                crate::teambition::run_authorized_operation(operation)
            }
            PreparedExternalOperation::Knowledge(candidate) => candidate.submit(),
        },
    )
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
            pack.modeling
                .ok_or("请填写真实的建模字段映射")?
                .write(&store)?;
        }
        _ => return Err("未知数据工作流草稿类型".into()),
    }
    state.workbench_selected(Some(&task_id))
}

#[tauri::command(async)]
pub fn run_readonly_data_query(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    query: ReadonlyQueryInput,
) -> Result<WorkbenchView, String> {
    state.current_store(&task_id, generation, expected_revision, true)?;
    let evidence = crate::data_mcp::run(&query);
    if let Some(job_code) = evidence.job_code.as_deref() {
        if let Err(error) =
            state.store_readonly_query_evidence(&task_id, generation, &evidence, None, true)
        {
            return Err(query_evidence_registration_failure(job_code, &error));
        }
    } else {
        let (_, store) = state.current_store(&task_id, generation, expected_revision, true)?;
        store_query_evidence(&store, &evidence)?;
    }
    state.workbench_selected(Some(&task_id))
}

#[tauri::command(async)]
pub fn refresh_readonly_query_evidence(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    artifact_id: String,
) -> Result<WorkbenchView, String> {
    let (_, store) = state.current_store(&task_id, generation, expected_revision, true)?;
    let document = store.snapshot()?;
    let source = document
        .artifacts
        .iter()
        .find(|artifact| artifact.id == artifact_id)
        .ok_or("查询证据不属于当前任务")?;
    let registered_parent = document
        .readonly_query_evidence
        .iter()
        .any(|registration| registration.artifact_id == artifact_id);
    let preview = store.preview(&artifact_id)?;
    if !preview.can_refresh_query {
        return Err("只有仍为运行中或异常的规范查询证据可以刷新".into());
    }
    let evidence = crate::data_mcp::refresh_evidence(&source.relative_path, &preview.content)?;
    if let Err(error) = state.store_readonly_query_evidence(
        &task_id,
        generation,
        &evidence,
        Some(&artifact_id),
        registered_parent,
    ) {
        let job_code = evidence.job_code.as_deref().unwrap_or("未知作业号");
        return Err(query_evidence_registration_failure(job_code, &error));
    }
    state.workbench_selected(Some(&task_id))
}

#[tauri::command(async)]
pub fn generate_diagnostic_report(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_revision: u64,
    expected_document_revision: u64,
    input: DiagnosticReportInput,
) -> Result<WorkbenchView, String> {
    state.generate_diagnostic_report(
        &task_id,
        generation,
        expected_revision,
        expected_document_revision,
        &input,
    )
}

#[tauri::command(async)]
pub fn read_diagnostic_report(
    state: tauri::State<'_, TaskLedgerState>,
    task_id: String,
    generation: u64,
    expected_document_revision: u64,
    artifact_id: String,
) -> Result<DiagnosticReportView, String> {
    state.read_diagnostic_report(
        &task_id,
        generation,
        expected_document_revision,
        &artifact_id,
    )
}

fn store_query_evidence(store: &DocumentStore, evidence: &QueryEvidence) -> Result<(), String> {
    let evidence_digest = crate::data_mcp::evidence_artifact_suffix(evidence)?;
    let evidence_json = crate::data_mcp::evidence_json(evidence)?;
    store.write_text_artifact(
        &format!("{EVIDENCE_PREFIX}{evidence_digest}.md"),
        "只读数据查询证据",
        &crate::data_mcp::evidence_markdown(evidence),
    )?;
    store.write_text_artifact(
        &format!("{EVIDENCE_PREFIX}{evidence_digest}.json"),
        "只读数据查询证据 JSON",
        &evidence_json,
    )?;
    Ok(())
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
    state.workbench_selected(Some(&task_id))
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
    state.with_recovered_document_change(&task_id, generation, expected_revision, |store| {
        if previous_session_id != session_id && sessions.session_info(&previous_session_id).is_ok()
        {
            return Err("原关联会话仍在运行，请继续使用原会话或先结束它".into());
        }
        sessions.with_live_session(&session_id, |live| {
            if live.id != info.id || live.tool_id != info.tool_id {
                return Err("当前 CLI 会话已变化，请重新关联".into());
            }
            let (_, changed) = store.reassociate_session_without_notification(
                &previous_session_id,
                SessionLink {
                    id: info.id,
                    tool_id: info.tool_id,
                    tool_name: info.tool_name,
                    project_path: info.project_path,
                },
            )?;
            Ok(changed)
        })
    })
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
    let runtime = state.runtime.lock_active();
    let (ticket, plan, store) = state.prepare_controlled_dispatch_holding_runtime(
        &runtime,
        &sessions,
        &task_id,
        generation,
        expected_revision,
        &session_id,
    )?;
    state.start_controlled_dispatch_holding_runtime(runtime, ticket, plan, store)
}

#[tauri::command(async)]
#[allow(clippy::too_many_arguments)] // Tauri injects state beside the IPC args.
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
    if runtime.contains_key(&task_id) {
        return Err("已有受控派发正在运行，请先核对当前状态".into());
    }
    let (snapshot, store) = state.current_dispatch_store(&task_id, generation)?;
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
    let project_id = active.project_id.clone();
    if document.plan.task_id != task_id
        || document.plan.generation != generation
        || document.plan.project_id != active.project_id
    {
        return Err("任务计划与当前账本不匹配，不能派发".into());
    }
    let info = sessions
        .session_info(&session_id)
        .map_err(|_| "关联的 CLI 会话不存在或已经结束".to_string())?;
    let cli = crate::task_dispatch::validate_controlled_dispatch(
        &snapshot,
        &document,
        &info,
        &session_id,
        &task_id,
        generation,
    )?;
    let step = crate::task_relay::team_next_step_for_command(&document, reply.as_deref())?;
    let _ = crate::task_team::prompt(
        &crate::task_relay::Ticket {
            task_id: task_id.clone(),
            project_id: project_id.clone(),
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
    .map_err(|error| match error {
        crate::task_relay::RelayError::Document(message) => {
            format!("团队计划校验失败：{message}")
        }
        _ => format!("团队计划校验失败：{error:?}"),
    })?;
    let project_dir = PathBuf::from(&info.project_path)
        .canonicalize()
        .map_err(|_| "项目目录不可用，不能派发".to_string())?;
    let ticket = crate::task_relay::Ticket {
        task_id,
        project_id,
        owner_id: state.owner_id.clone(),
        generation,
        revision: expected_revision,
    };
    let plan = crate::task_relay::Plan {
        project_dir,
        goal: document.plan.goal,
        worker: cli,
        reviewer: cli,
        timeout: std::time::Duration::from_secs(300),
    };
    state.start_team_dispatch_holding_runtime(runtime, ticket, plan, store, reply)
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
    state.initialize_ledger_view()
}

#[tauri::command(async)]
pub fn task_ledger_snapshot(
    state: tauri::State<'_, TaskLedgerState>,
) -> Result<TaskLedgerView, String> {
    state.ledger_snapshot_view()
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
    state.cancel_reservation(&task_id, generation, expected_revision)
}
