use super::*;

#[tauri::command(async)]
pub fn acp_snapshot(
    state: tauri::State<'_, SessionManager>,
    app: AppHandle,
    session_id: String,
) -> Result<AcpSnapshot, String> {
    start_mobile_approval_poller(state.inner().clone(), app.clone(), session_id.clone());
    let snapshot = state.acp_snapshot(&session_id)?;
    if let Some(permission) = snapshot.pending_permission.as_ref() {
        let options = permission
            .options
            .iter()
            .map(|option| (option.option_id.as_str(), option.name.as_str()))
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
        && let Err(error) = crate::daemon_client::clear_permissions(&session_id)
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
    state.acp_respond_permission(&app, &session_id, &request_id, option_id.as_deref())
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
