use super::*;
use tauri_plugin_dialog::{DialogExt, MessageDialogButtons, MessageDialogKind};

#[tauri::command(async)]
pub fn acp_snapshot(
    state: tauri::State<'_, SessionManager>,
    app: AppHandle,
    session_id: String,
) -> Result<AcpSnapshot, String> {
    start_mobile_approval_poller(state.inner().clone(), app.clone(), session_id.clone());
    let snapshot = state.acp_snapshot(&session_id)?;
    if let Some(permission) = snapshot.pending_permission.as_ref() {
        let mobile_options = mobile_permission_options(permission);
        let options = mobile_options
            .iter()
            .map(|(option_id, label)| (option_id.as_str(), label.as_str()))
            .collect::<Vec<_>>();
        if let Err(error) = crate::daemon_client::sync_permission(
            &session_id,
            &permission.request_id,
            permission
                .description
                .as_deref()
                .unwrap_or(&permission.title),
            &options,
            snapshot.version,
        ) {
            eprintln!("AgentTerm could not sync ACP permission to agenttermd: {error}");
        }
    }
    if let Ok(responses) = crate::daemon_client::drain_permission_responses(&session_id) {
        for response in responses {
            if let Err(error) = state.acp_respond_permission(
                &app,
                &session_id,
                &response.request_id,
                response.option_id.as_deref(),
            ) {
                eprintln!(
                    "AgentTerm ignored one stale or conflicting ACP permission response for {session_id}: {error}"
                );
            }
        }
    }
    if snapshot.pending_permission.is_none()
        && let Err(error) = crate::daemon_client::clear_permissions(&session_id, snapshot.version)
    {
        eprintln!("AgentTerm could not clear ACP permission from agenttermd: {error}");
    }
    state.acp_snapshot(&session_id)
}

#[tauri::command(async)]
pub fn acp_send_prompt(
    state: tauri::State<'_, SessionManager>,
    app: AppHandle,
    session_id: String,
    text: String,
    images: Option<Vec<AcpImageInput>>,
) -> Result<(), String> {
    state.acp_send_prompt(&app, &session_id, &text, &images.unwrap_or_default())
}

#[tauri::command(async)]
pub fn acp_search_project_files(
    state: tauri::State<'_, SessionManager>,
    session_id: String,
    query: String,
) -> Result<Vec<String>, String> {
    state.acp_search_project_files(&session_id, &query)
}

#[tauri::command(async)]
pub fn acp_cancel_turn(
    state: tauri::State<'_, SessionManager>,
    app: AppHandle,
    session_id: String,
    turn_id: u64,
) -> Result<AcpSnapshot, String> {
    state.acp_cancel_turn(&app, &session_id, turn_id)
}

#[tauri::command(async)]
pub fn acp_respond_permission(
    state: tauri::State<'_, SessionManager>,
    app: AppHandle,
    session_id: String,
    request_id: String,
    option_id: Option<String>,
) -> Result<(), String> {
    let details = state.acp_permission_details(&session_id, &request_id, option_id.as_deref())?;
    match details.action {
        AcpPermissionAction::AllowAlways | AcpPermissionAction::RejectAlways => {
            let option_id = option_id
                .as_deref()
                .ok_or_else(|| "长期授权缺少明确选项".to_string())?;
            let Some((title, message, confirm_label)) =
                permanent_permission_dialog_text(&session_id, &details)
            else {
                return Err("长期授权确认信息无效".to_string());
            };
            let confirmed = app
                .dialog()
                .message(message)
                .title(title)
                .kind(MessageDialogKind::Warning)
                .buttons(MessageDialogButtons::OkCancelCustom(
                    confirm_label,
                    "取消".to_string(),
                ))
                .blocking_show();
            if !confirmed {
                return Ok(());
            }
            state.acp_confirm_permission(&app, &session_id, &request_id, option_id, &details)
        }
        AcpPermissionAction::AllowOnce
        | AcpPermissionAction::RejectOnce
        | AcpPermissionAction::Cancel => {
            state.acp_respond_permission(&app, &session_id, &request_id, option_id.as_deref())
        }
    }
}

#[tauri::command(async)]
pub fn acp_respond_permission_action(
    state: tauri::State<'_, SessionManager>,
    app: AppHandle,
    session_id: String,
    request_id: String,
    action: AcpPermissionAction,
) -> Result<(), String> {
    if matches!(
        action,
        AcpPermissionAction::AllowAlways | AcpPermissionAction::RejectAlways
    ) {
        return Err("长期授权必须通过人工选择并在原生确认框确认".to_string());
    }
    state.acp_respond_permission_action(&app, &session_id, &request_id, action)
}

pub(super) fn permanent_permission_dialog_text(
    session_id: &str,
    details: &AcpPermissionDetails,
) -> Option<(String, String, String)> {
    let (kind_label, confirm_label) = match details.action {
        AcpPermissionAction::AllowAlways => ("持续允许", "确认持续允许"),
        AcpPermissionAction::RejectAlways => ("持续拒绝", "确认持续拒绝"),
        _ => return None,
    };
    let operation = match details.description.as_deref() {
        Some(description) if !description.trim().is_empty() => {
            format!("{}\n{}", details.title, description)
        }
        _ => details.title.clone(),
    };
    let message = format!(
        "项目：{}\n会话：{}\nCLI 会话：{}\n待批请求：{}\n\n当前操作：{}\n选项文案：{}\n选项 ID：{}\n权限类型：{}\n\n说明：选项文案仅由 CLI 提供，长期授权的实际范围与有效期由 CLI 管理。确认后会把本次选择发送给 CLI；取消不会发送任何结果。",
        details.project_path,
        session_id,
        details.cli_session_id.as_deref().unwrap_or("尚未绑定"),
        details.request_id,
        operation,
        details.option_name.as_deref().unwrap_or("未命名选项"),
        details.option_id.as_deref().unwrap_or("未提供"),
        kind_label,
    );
    Some((
        "确认 ACP 长期授权".to_string(),
        message,
        confirm_label.to_string(),
    ))
}

#[tauri::command(async)]
pub fn acp_set_config_option(
    state: tauri::State<'_, SessionManager>,
    app: AppHandle,
    session_id: String,
    config_id: String,
    value: String,
) -> Result<(), String> {
    state.acp_set_config_option(&app, &session_id, &config_id, &value)
}

#[tauri::command(async)]
pub fn acp_policy_shadow_snapshot(
    state: tauri::State<'_, AcpPolicyStore>,
) -> Result<AcpPolicyShadowSnapshot, String> {
    state.snapshot()
}

#[tauri::command(async)]
pub fn acp_policy_shadow_set_enabled(
    state: tauri::State<'_, AcpPolicyStore>,
    expected_revision: u64,
    enabled: bool,
) -> Result<AcpPolicyShadowSnapshot, String> {
    state.set_shadow_enabled(expected_revision, enabled)
}

#[tauri::command(async)]
pub fn acp_policy_shadow_add_policy(
    state: tauri::State<'_, AcpPolicyStore>,
    expected_revision: u64,
    policy: AcpApprovalPolicyInput,
) -> Result<AcpPolicyShadowSnapshot, String> {
    state.add_policy(expected_revision, policy)
}

#[tauri::command(async)]
pub fn acp_policy_shadow_remove_policy(
    state: tauri::State<'_, AcpPolicyStore>,
    expected_revision: u64,
    policy_id: String,
) -> Result<AcpPolicyShadowSnapshot, String> {
    state.remove_policy(expected_revision, &policy_id)
}
