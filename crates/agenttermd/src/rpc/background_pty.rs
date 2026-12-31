//! Administrative JSON-RPC surface for daemon-owned direct PTY sessions.

use std::collections::HashMap;
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use agentterm_core::protocol::{self, RpcError, RpcEvent, RpcResult};
use serde::Deserialize;
use serde_json::Value;

use super::SharedState;
use crate::background_pty::{
    BackgroundPtyError, BackgroundPtyService, OutputSubscriber, OutputWake, StartRequest,
};

const DEFAULT_ROWS: u16 = 24;
const DEFAULT_COLS: u16 = 80;
const MAX_WEBSOCKET_PTY_SUBSCRIPTIONS: usize = 16;

fn default_rows() -> u16 {
    DEFAULT_ROWS
}

fn default_cols() -> u16 {
    DEFAULT_COLS
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StartParams {
    #[serde(default)]
    session_id: Option<String>,
    program: String,
    #[serde(default)]
    args: Vec<String>,
    cwd: String,
    #[serde(default = "default_rows")]
    rows: u16,
    #[serde(default = "default_cols")]
    cols: u16,
    #[serde(default)]
    schedule_token: Option<String>,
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

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct SubscribeParams {
    session_id: String,
    #[serde(default)]
    after_offset: Option<u64>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct UnsubscribeParams {
    session_id: String,
    subscription_id: String,
}

#[derive(Default)]
pub(crate) struct WebsocketPtyStreams {
    subscriptions: HashMap<String, WebsocketPtySubscription>,
    wake: Arc<OutputWake>,
}

struct WebsocketPtySubscription {
    service: Arc<BackgroundPtyService>,
    session_id: String,
    subscriber: Arc<Mutex<OutputSubscriber>>,
    overflowed: Arc<AtomicBool>,
}

impl WebsocketPtyStreams {
    pub(crate) fn is_empty(&self) -> bool {
        self.subscriptions.is_empty()
    }

    pub(crate) fn wake_generation(&self) -> u64 {
        self.wake.generation()
    }

    pub(crate) fn wait_for_activity(&self, observed: u64) {
        self.wake
            .wait_for_change(observed, Duration::from_millis(50));
    }

    pub(crate) fn has_overflow(&self) -> bool {
        self.subscriptions
            .values()
            .any(|subscription| subscription.overflowed.load(Ordering::SeqCst))
    }

    pub(crate) fn drain_events(&mut self) -> Vec<RpcEvent> {
        let mut subscription_ids: Vec<_> = self.subscriptions.keys().cloned().collect();
        subscription_ids.sort();
        let mut events = Vec::new();
        let mut finished = Vec::new();
        for subscription_id in subscription_ids {
            let Some(subscription) = self.subscriptions.get(&subscription_id) else {
                continue;
            };
            let (mut subscription_events, done) = match subscription.subscriber.lock() {
                Ok(mut subscriber) => {
                    subscriber.drain_events(&subscription.session_id, &subscription_id)
                }
                Err(_) => (Vec::new(), true),
            };
            events.append(&mut subscription_events);
            if done {
                finished.push(subscription_id);
            }
        }
        for subscription_id in finished {
            if let Some(subscription) = self.subscriptions.remove(&subscription_id) {
                let _ = subscription
                    .service
                    .unsubscribe(&subscription.session_id, &subscription_id);
            }
        }
        events
    }

    fn handle(
        &mut self,
        method: &str,
        params: &Value,
        service: Arc<BackgroundPtyService>,
    ) -> Result<RpcResult, RpcError> {
        match method {
            protocol::BACKGROUND_PTY_SUBSCRIBE => {
                if self.subscriptions.len() >= MAX_WEBSOCKET_PTY_SUBSCRIPTIONS {
                    return Err(protocol::error(
                        "LIMIT_EXCEEDED",
                        format!(
                            "单个 WebSocket 连接最多 {MAX_WEBSOCKET_PTY_SUBSCRIPTIONS} 个 PTY 流订阅"
                        ),
                        false,
                    ));
                }
                let params: SubscribeParams = parse_params(params)?;
                let stream = service
                    .subscribe_with_wake(
                        &params.session_id,
                        params.after_offset,
                        Arc::clone(&self.wake),
                    )
                    .map_err(map_error)?;
                let subscription_id = stream.response.subscription_id.clone();
                let session_id = stream.response.session.session_id.clone();
                self.subscriptions.insert(
                    subscription_id,
                    WebsocketPtySubscription {
                        service,
                        session_id,
                        subscriber: stream.subscriber,
                        overflowed: stream.overflowed,
                    },
                );
                Ok(RpcResult::BackgroundPtySubscription(stream.response))
            }
            protocol::BACKGROUND_PTY_UNSUBSCRIBE => {
                let params: UnsubscribeParams = parse_params(params)?;
                let Some(subscription) = self.subscriptions.get(&params.subscription_id) else {
                    return Err(protocol::error(
                        "NOT_FOUND",
                        "该连接没有此 PTY 流订阅",
                        false,
                    ));
                };
                if subscription.session_id != params.session_id {
                    return Err(protocol::error(
                        "INVALID_PARAMS",
                        "sessionId 与 subscriptionId 不匹配",
                        false,
                    ));
                }
                let subscription = self
                    .subscriptions
                    .remove(&params.subscription_id)
                    .expect("checked above");
                subscription
                    .service
                    .unsubscribe(&subscription.session_id, &params.subscription_id)
                    .map_err(map_error)?;
                Ok(RpcResult::Empty)
            }
            _ => Err(protocol::error(
                "METHOD_NOT_FOUND",
                "控制面不支持该方法",
                false,
            )),
        }
    }
}

impl Drop for WebsocketPtyStreams {
    fn drop(&mut self) {
        for (subscription_id, subscription) in self.subscriptions.drain() {
            let _ = subscription
                .service
                .unsubscribe(&subscription.session_id, &subscription_id);
        }
    }
}

pub(super) fn handle(
    method: &str,
    params: &Value,
    state: &SharedState,
    streams: Option<&mut WebsocketPtyStreams>,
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
    if matches!(
        method,
        protocol::BACKGROUND_PTY_SUBSCRIBE | protocol::BACKGROUND_PTY_UNSUBSCRIBE
    ) {
        let streams = streams.ok_or_else(|| {
            protocol::error(
                "INVALID_REQUEST",
                format!("{method} 仅支持 WebSocket"),
                false,
            )
        })?;
        return streams.handle(method, params, service);
    }
    match method {
        protocol::BACKGROUND_PTY_START => {
            let params: StartParams = parse_params(params)?;
            map_result(
                service
                    .start(StartRequest {
                        session_id: params.session_id,
                        program: params.program,
                        args: params.args,
                        cwd: params.cwd,
                        rows: params.rows,
                        cols: params.cols,
                        schedule_token: params.schedule_token,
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
        protocol::BACKGROUND_PTY_BLOCK_INPUT => {
            let params: SessionParams = parse_params(params)?;
            map_result(
                service
                    .block_input(&params.session_id)
                    .map(RpcResult::BackgroundPtySession),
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
        protocol::BACKGROUND_PTY_FORGET => {
            let params: SessionParams = parse_params(params)?;
            map_result(
                service
                    .forget(&params.session_id)
                    .map(|()| RpcResult::Empty),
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
    result.map_err(map_error)
}

fn map_error(error: BackgroundPtyError) -> RpcError {
    RpcError {
        code: error.code.to_string(),
        message: error.message,
        retryable: error.retryable,
    }
}

#[cfg(test)]
mod tests {
    use super::StartParams;
    use serde_json::json;

    #[test]
    fn start_params_accept_a_missing_schedule_token_for_backward_compatibility() {
        let params: StartParams =
            serde_json::from_value(json!({"program": "unused", "cwd": "unused"})).unwrap();
        assert_eq!(params.schedule_token, None);
    }
}
