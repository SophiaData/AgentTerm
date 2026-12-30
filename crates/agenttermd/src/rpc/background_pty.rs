//! Administrative JSON-RPC surface for daemon-owned direct PTY sessions.

use agentterm_core::protocol::{self, RpcError, RpcResult};
use serde::Deserialize;
use serde_json::Value;

use super::SharedState;
use crate::background_pty::{BackgroundPtyError, StartRequest};

const DEFAULT_ROWS: u16 = 24;
const DEFAULT_COLS: u16 = 80;

fn default_rows() -> u16 {
    DEFAULT_ROWS
}

fn default_cols() -> u16 {
    DEFAULT_COLS
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartParams {
    program: String,
    #[serde(default)]
    args: Vec<String>,
    cwd: String,
    #[serde(default = "default_rows")]
    rows: u16,
    #[serde(default = "default_cols")]
    cols: u16,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SessionParams {
    session_id: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct AttachParams {
    session_id: String,
    #[serde(default)]
    after_offset: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct InputParams {
    session_id: String,
    data: String,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct ResizeParams {
    session_id: String,
    rows: u16,
    cols: u16,
}

pub(super) fn handle(
    method: &str,
    params: &Value,
    state: &SharedState,
) -> Result<RpcResult, RpcError> {
    let service = {
        let guard = state
            .lock()
            .map_err(|_| protocol::error("INTERNAL", "控制面状态不可用", true))?;
        guard
            .background_pty
            .clone()
            .ok_or_else(|| protocol::error("METHOD_NOT_FOUND", "控制面不支持该方法", false))?
    };
    match method {
        protocol::BACKGROUND_PTY_START => {
            let params: StartParams = parse_params(params)?;
            map_result(
                service
                    .start(StartRequest {
                        program: params.program,
                        args: params.args,
                        cwd: params.cwd,
                        rows: params.rows,
                        cols: params.cols,
                    })
                    .map(RpcResult::BackgroundPtySession),
            )
        }
        protocol::BACKGROUND_PTY_LIST => {
            parse_empty_params(params)?;
            map_result(service.list().map(RpcResult::BackgroundPtySessions))
        }
        protocol::BACKGROUND_PTY_SNAPSHOT => {
            let params: SessionParams = parse_params(params)?;
            map_result(
                service
                    .snapshot(&params.session_id)
                    .map(RpcResult::BackgroundPtySnapshot),
            )
        }
        protocol::BACKGROUND_PTY_ATTACH => {
            let params: AttachParams = parse_params(params)?;
            map_result(
                service
                    .attach(&params.session_id, params.after_offset)
                    .map(RpcResult::BackgroundPtyAttachment),
            )
        }
        protocol::BACKGROUND_PTY_INPUT => {
            let params: InputParams = parse_params(params)?;
            map_result(
                service
                    .input(&params.session_id, &params.data)
                    .map(RpcResult::BackgroundPtyInput),
            )
        }
        protocol::BACKGROUND_PTY_RESIZE => {
            let params: ResizeParams = parse_params(params)?;
            map_result(
                service
                    .resize(&params.session_id, params.rows, params.cols)
                    .map(RpcResult::BackgroundPtySession),
            )
        }
        protocol::BACKGROUND_PTY_STOP => {
            let params: SessionParams = parse_params(params)?;
            map_result(
                service
                    .stop(&params.session_id)
                    .map(RpcResult::BackgroundPtySession),
            )
        }
        _ => Err(protocol::error(
            "METHOD_NOT_FOUND",
            "控制面不支持该方法",
            false,
        )),
    }
}

fn parse_params<T: for<'de> Deserialize<'de>>(params: &Value) -> Result<T, RpcError> {
    serde_json::from_value(params.clone())
        .map_err(|error| protocol::error("INVALID_PARAMS", format!("参数无效：{error}"), false))
}

fn parse_empty_params(params: &Value) -> Result<(), RpcError> {
    if params.is_null() || params.as_object().is_some_and(serde_json::Map::is_empty) {
        Ok(())
    } else {
        Err(protocol::error(
            "INVALID_PARAMS",
            "pty/list 不接受参数",
            false,
        ))
    }
}

fn map_result<T>(result: Result<T, BackgroundPtyError>) -> Result<T, RpcError> {
    result.map_err(|error| RpcError {
        code: error.code.to_string(),
        message: error.message,
        retryable: error.retryable,
    })
}
