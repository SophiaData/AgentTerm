use serde::{Deserialize, Serialize};

use crate::model::{ApprovalRequest, ApprovalResponse, Capabilities, Host, SessionSnapshot};

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RpcRequest {
    pub jsonrpc: String,
    pub id: String,
    pub method: String,
    #[serde(default)]
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RpcResponse {
    pub jsonrpc: String,
    pub id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub result: Option<serde_json::Value>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub error: Option<RpcError>,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RpcError {
    pub code: String,
    pub message: String,
    pub retryable: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
pub struct RpcEvent {
    pub jsonrpc: String,
    pub method: String,
    pub params: serde_json::Value,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(tag = "kind", content = "value")]
pub enum RpcResult {
    Hello(Capabilities),
    Capabilities(Capabilities),
    Sessions(Vec<SessionSnapshot>),
    Hosts(Vec<Host>),
    Approval(ApprovalResponse),
    Approvals(Vec<ApprovalRequest>),
    ApprovalResponses(Vec<ApprovalResponse>),
    Empty,
}

impl RpcResult {
    pub fn into_value(self) -> serde_json::Value {
        serde_json::to_value(self).expect("control-plane result is serializable")
    }
}

pub fn ok_response(id: String, result: RpcResult) -> RpcResponse {
    RpcResponse {
        jsonrpc: "2.0".to_string(),
        id,
        result: Some(result.into_value()),
        error: None,
    }
}

pub fn error_response(id: String, error: RpcError) -> RpcResponse {
    RpcResponse {
        jsonrpc: "2.0".to_string(),
        id,
        result: None,
        error: Some(error),
    }
}

pub fn error(code: &str, message: impl Into<String>, retryable: bool) -> RpcError {
    RpcError {
        code: code.to_string(),
        message: message.into(),
        retryable,
    }
}

pub fn parse_approval(
    params: &serde_json::Value,
) -> Result<(String, String, ApprovalResponse), RpcError> {
    let session_id = params
        .get("sessionId")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| error("INVALID_PARAMS", "sessionId is required", false))?;
    let request_id = params
        .get("requestId")
        .and_then(serde_json::Value::as_str)
        .filter(|value| !value.is_empty())
        .ok_or_else(|| error("INVALID_PARAMS", "requestId is required", false))?;
    let option_id = params
        .get("optionId")
        .and_then(serde_json::Value::as_str)
        .map(str::to_owned);
    Ok((
        session_id.to_owned(),
        request_id.to_owned(),
        ApprovalResponse {
            request_id: request_id.to_owned(),
            option_id,
            revision: params
                .get("expectedRevision")
                .and_then(serde_json::Value::as_u64)
                .unwrap_or(0),
            session_id: None,
        },
    ))
}
