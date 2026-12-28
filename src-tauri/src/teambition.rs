//! Teambition CLI integration with fixed read and explicitly authorized write operations.
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::path::PathBuf;
use std::time::Duration;

use crate::task_process::{ProcessSpec, run};
use crate::tools::{ResolveResult, candidate_search_dirs, resolve_binary};

const DATA_WAREHOUSE_PROJECT: &str = "6ad4d4cc13e121404f088915";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteProject {
    id: String,
    name: String,
    organization_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemoteTask {
    id: String,
    project_id: String,
    content: String,
    note: Option<String>,
    is_archived: bool,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RemotePage<T> {
    result: Vec<T>,
    #[serde(default)]
    next_page_token: Option<String>,
    #[serde(default)]
    code: Option<u32>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeambitionTask {
    source_task_id: String,
    title: String,
    description: Option<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TeambitionPage {
    project_name: String,
    project_id: String,
    tasks: Vec<TeambitionTask>,
    next_page_token: Option<String>,
}

fn checked_id(value: &str) -> Result<&str, String> {
    if value.is_empty()
        || value.len() > 80
        || !value.bytes().all(|byte| byte.is_ascii_alphanumeric())
    {
        return Err("Teambition 标识无效".into());
    }
    Ok(value)
}

fn cli_binary() -> Result<PathBuf, String> {
    let dirs = candidate_search_dirs();
    #[cfg(windows)]
    {
        if let ResolveResult::Found(path) = resolve_binary(&["teambition-cli.exe"], &dirs) {
            return path
                .canonicalize()
                .map_err(|_| "Teambition CLI 路径无效".into());
        }
        // The official npm distribution includes a native executable. Never invoke cmd or PowerShell shims.
        for dir in &dirs {
            let path = dir.join("node_modules/@tng/teambition-mcp-cli/vendor/teambition-cli.exe");
            if path.is_file() {
                return path
                    .canonicalize()
                    .map_err(|_| "Teambition CLI 路径无效".into());
            }
        }
    }
    #[cfg(not(windows))]
    if let ResolveResult::Found(path) = resolve_binary(&["teambition-cli"], &dirs) {
        return path
            .canonicalize()
            .map_err(|_| "Teambition CLI 路径无效".into());
    }
    Err("未找到 Teambition CLI，请安装官方 CLI 并完成登录".into())
}

fn read_page<T: DeserializeOwned>(
    binary: &std::path::Path,
    args: Vec<String>,
) -> Result<RemotePage<T>, String> {
    let output = run(
        ProcessSpec {
            binary: binary.to_path_buf(),
            args,
            cwd: std::env::temp_dir(),
            input: Vec::new(),
        },
        Duration::from_secs(30),
    )
    .map_err(|error| format!("Teambition 查询失败：{error:?}，请检查 CLI 登录及项目权限"))?;
    let page: RemotePage<T> =
        serde_json::from_slice(&output).map_err(|_| "Teambition 查询响应无效".to_string())?;
    if page.code.is_some_and(|code| code != 200) {
        return Err("Teambition 查询失败，请检查项目访问权限".into());
    }
    Ok(page)
}

pub(crate) struct ExternalExecution {
    pub(crate) status: &'static str,
    pub(crate) detail: String,
}

pub(crate) struct AuthorizedOperation {
    binary: PathBuf,
    args: Vec<String>,
    external_object: String,
    target_status: Option<String>,
}

pub(crate) fn prepare_authorized_operation(
    operation_kind: &str,
    external_object: &str,
    content: Option<&str>,
    note: Option<&str>,
    status_name: Option<&str>,
) -> Result<AuthorizedOperation, String> {
    checked_id(external_object)?;
    let args = match operation_kind {
        "teambition_create" => {
            if external_object != DATA_WAREHOUSE_PROJECT {
                return Err("需求登记须使用 Teambition 数据仓库项目".into());
            }
            let content = content.ok_or("需求登记必须提供标题")?;
            if content.trim().is_empty()
                || content.len() > 240
                || content.chars().any(char::is_control)
            {
                return Err("需求标题无效".into());
            }
            let mut args = vec![
                "task".into(),
                "create".into(),
                format!("--project-id={external_object}"),
                format!("--content={content}"),
                "--json".into(),
            ];
            if let Some(note) = note.filter(|value| !value.is_empty()) {
                if note.len() > 4096
                    || note
                        .chars()
                        .any(|ch| ch.is_control() && ch != '\n' && ch != '\t')
                {
                    return Err("需求备注无效".into());
                }
                args.push(format!("--note={note}"));
            }
            args
        }
        "teambition_status_update" => {
            let status = status_name.ok_or("状态回写必须提供目标状态")?;
            if status.trim().is_empty()
                || status.len() > 120
                || status != status.trim()
                || status.chars().any(char::is_control)
            {
                return Err("目标状态无效".into());
            }
            vec![
                "task".into(),
                "update-status".into(),
                format!("--task-id={external_object}"),
                format!("--tfs-name={status}"),
                "--json".into(),
            ]
        }
        _ => return Err("不支持的 Teambition 外部操作".into()),
    };
    Ok(AuthorizedOperation {
        binary: cli_binary()?,
        args,
        external_object: external_object.into(),
        target_status: status_name
            .filter(|_| operation_kind == "teambition_status_update")
            .map(str::to_owned),
    })
}

pub(crate) fn run_authorized_operation(operation: AuthorizedOperation) -> ExternalExecution {
    let AuthorizedOperation {
        binary,
        args,
        external_object,
        target_status,
    } = operation;
    let output = match run(
        ProcessSpec {
            binary: binary.clone(),
            args,
            cwd: std::env::temp_dir(),
            input: Vec::new(),
        },
        Duration::from_secs(30),
    ) {
        Ok(output) => output,
        Err(error) => {
            return ExternalExecution {
                status: "UNKNOWN",
                detail: format!("Teambition CLI 结果待核实（{:?}），未自动重试", error),
            };
        }
    };
    if let Some(status_name) = target_status {
        if !acknowledged_status_update(&output, &external_object) {
            return unknown_receipt("状态更新回执与目标任务不符");
        }
        let verify = run(
            ProcessSpec {
                binary,
                args: vec![
                    "task".into(),
                    "query".into(),
                    format!("--task-id={external_object}"),
                    "--fields=taskId,tfsName".into(),
                    "--enrich-fields=tfs".into(),
                    "--json".into(),
                ],
                cwd: std::env::temp_dir(),
                input: Vec::new(),
            },
            Duration::from_secs(30),
        );
        if !verify
            .as_ref()
            .is_ok_and(|bytes| confirmed_status(bytes, &external_object, &status_name))
        {
            return unknown_receipt("回查未确认目标任务已进入指定状态");
        }
        return ExternalExecution {
            status: "SUCCEEDED",
            detail: format!(
                "Teambition 已回查目标任务状态，回执摘要 {}",
                hex_digest(&output)
            ),
        };
    }
    match created_task(&output, &external_object) {
        Some(task) => ExternalExecution {
            status: "SUCCEEDED",
            detail: format!(
                "Teambition 已登记任务 {task}，回执摘要 {}",
                hex_digest(&output)
            ),
        },
        None => unknown_receipt("创建回执未返回目标项目内的任务 ID"),
    }
}

fn unknown_receipt(reason: &str) -> ExternalExecution {
    ExternalExecution {
        status: "UNKNOWN",
        detail: format!("{reason}，结果待核实，未自动重试"),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CreatedTask {
    task_id: String,
    project_id: String,
}

fn created_task(bytes: &[u8], project: &str) -> Option<String> {
    let task: CreatedTask = serde_json::from_slice(bytes).ok()?;
    if task.project_id != project || checked_id(&task.task_id).is_err() {
        return None;
    }
    Some(task.task_id)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct StatusUpdate {
    task_id: String,
    updated_fields: Vec<String>,
    acknowledged: Option<bool>,
    http_status: Option<u16>,
    provider_result: Option<StatusUpdateResult>,
}

#[derive(Deserialize)]
struct StatusUpdateResult {
    #[serde(rename = "taskflowstatusId")]
    taskflowstatus_id: String,
    updated: String,
}

fn acknowledged_status_update(bytes: &[u8], task: &str) -> bool {
    let Ok(receipt) = serde_json::from_slice::<StatusUpdate>(bytes) else {
        return false;
    };
    receipt.task_id == task
        && ((receipt.acknowledged == Some(true)
            && receipt.http_status == Some(204)
            && receipt.updated_fields.is_empty())
            || (receipt.updated_fields == ["status"]
                && receipt.provider_result.is_some_and(|result| {
                    checked_id(&result.taskflowstatus_id).is_ok()
                        && !result.updated.trim().is_empty()
                })))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct TaskStatus {
    task_id: String,
    tfs_name: String,
}

fn confirmed_status(bytes: &[u8], task: &str, expected: &str) -> bool {
    let Ok(page) = serde_json::from_slice::<RemotePage<TaskStatus>>(bytes) else {
        return false;
    };
    page.code.is_none_or(|code| code == 200)
        && matches!(page.result.as_slice(), [result] if result.task_id == task && result.tfs_name == expected)
}

fn hex_digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}

fn map_page(
    project: RemoteProject,
    page: RemotePage<RemoteTask>,
) -> Result<TeambitionPage, String> {
    checked_id(&project.id)?;
    checked_id(&project.organization_id)?;
    let mut tasks = Vec::new();
    for task in page.result {
        if task.project_id != project.id || task.is_archived {
            return Err("Teambition 返回任务的项目归属或归档状态异常".into());
        }
        checked_id(&task.id)?;
        tasks.push(TeambitionTask {
            source_task_id: format!("{}/{}/{}", project.organization_id, project.id, task.id),
            title: task.content,
            description: task.note,
        });
    }
    Ok(TeambitionPage {
        project_name: project.name,
        project_id: project.id,
        tasks,
        next_page_token: page.next_page_token.filter(|token| !token.is_empty()),
    })
}

#[tauri::command(async)]
pub fn query_teambition_tasks(
    project_id: String,
    page_token: Option<String>,
) -> Result<TeambitionPage, String> {
    checked_id(&project_id)?;
    let binary = cli_binary()?;
    let mut projects = read_page::<RemoteProject>(
        &binary,
        vec![
            "project".into(),
            "query".into(),
            format!("--project-id={project_id}"),
            "--json".into(),
        ],
    )?
    .result;
    if projects.len() != 1 || projects[0].id != project_id {
        return Err("无法核实 Teambition 项目归属".into());
    }
    let mut args = vec![
        "project".into(),
        "task-query".into(),
        format!("--project-id={project_id}"),
        "--unfinished".into(),
        "--page-size=5".into(),
        "--json".into(),
    ];
    if let Some(token) = page_token {
        if token.len() > 4096 || token.chars().any(char::is_control) {
            return Err("Teambition 分页游标无效".into());
        }
        args.push(format!("--page-token={token}"));
    }
    map_page(
        projects.pop().ok_or("Teambition 项目不存在")?,
        read_page(&binary, args)?,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maps_task_note_and_scoped_identity_from_cli_response() {
        let project: RemoteProject =
            serde_json::from_str(r#"{"id":"p1","name":"数据","organizationId":"o1"}"#).unwrap();
        let page: RemotePage<RemoteTask> = serde_json::from_str(r#"{"code":200,"result":[{"id":"t1","projectId":"p1","content":"排查","note":"原文","isArchived":false}],"nextPageToken":"next"}"#).unwrap();
        let result = map_page(project, page).unwrap();
        assert_eq!(result.tasks[0].source_task_id, "o1/p1/t1");
        assert_eq!(result.tasks[0].description.as_deref(), Some("原文"));
        assert_eq!(result.next_page_token.as_deref(), Some("next"));
        assert!(checked_id("--help").is_err());
    }

    #[test]
    fn rejects_tasks_from_another_project() {
        let project: RemoteProject =
            serde_json::from_str(r#"{"id":"p1","name":"数据","organizationId":"o1"}"#).unwrap();
        let page: RemotePage<RemoteTask> = serde_json::from_str(r#"{"result":[{"id":"t1","projectId":"p2","content":"排查","note":null,"isArchived":false}]}"#).unwrap();
        assert!(map_page(project, page).is_err());
    }

    #[test]
    fn requires_created_task_and_matching_project() {
        let created = br#"{"taskId":"task1","projectId":"project1","content":"sample"}"#;
        assert_eq!(created_task(created, "project1").as_deref(), Some("task1"));
        assert!(created_task(created, "project2").is_none());
        assert!(created_task(br#"{"code":403,"errorCode":"FORBIDDEN"}"#, "project1").is_none());
    }

    #[test]
    fn acknowledges_only_the_requested_task_and_requires_readback_of_expected_state() {
        let ack = br#"{"taskId":"task1","updatedFields":[],"acknowledged":true,"httpStatus":204}"#;
        assert!(acknowledged_status_update(ack, "task1"));
        assert!(!acknowledged_status_update(ack, "task2"));
        assert!(!acknowledged_status_update(br#"{"code":200}"#, "task1"));
        let applied = br#"{"taskId":"task1","updatedFields":["status"],"providerResult":{"taskflowstatusId":"done1","updated":"2026-12-28T13:00:00Z"}}"#;
        assert!(acknowledged_status_update(applied, "task1"));
        let readback = br#"{"result":[{"taskId":"task1","tfsName":"Done"}]}"#;
        assert!(confirmed_status(readback, "task1", "Done"));
        assert!(!confirmed_status(readback, "task1", "InProgress"));
        assert!(!confirmed_status(readback, "task2", "Done"));
    }
}
