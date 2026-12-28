//! Restricted read-only bridge to the local data-mcp gateway.
//!
//! The gateway owns DataWorks authentication. AgentTerm only sends an explicit
//! read query to the fixed loopback endpoint and stores non-secret evidence in
//! the current task directory.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::time::Duration;

const HOST: &str = "127.0.0.1:8001";
const PATH: &str = "/mcp";
const MAX_SQL_BYTES: usize = 64 * 1024;
const MAX_RESPONSE_BYTES: u64 = 2 * 1024 * 1024;
const MAX_POLL_ATTEMPTS: usize = 12;

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ReadonlyQueryInput {
    pub engine: String,
    pub sql: String,
    pub scope: String,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryEvidence {
    queried_at: String,
    engine: String,
    scope: String,
    sql_sha256: String,
    job_code: Option<String>,
    status: String,
    total_rows: Option<u64>,
    total_chars: Option<u64>,
    result_sha256: Option<String>,
    error: Option<String>,
}

impl QueryEvidence {
    fn record_poll_result(&mut self, result: &Value) {
        self.status = match result["status"].as_str() {
            Some("RUNNING") => "RUNNING",
            Some("SUCCESS") => "SUCCESS",
            Some("FAILED") => "FAILED",
            Some("CANCELLED") => "CANCELLED",
            Some("NOT_FOUND") => "NOT_FOUND",
            _ => "ERROR",
        }
        .into();
        if self.status == "SUCCESS" {
            self.total_rows = result["total_rows"].as_u64();
            self.total_chars = result["total_chars"].as_u64();
            self.result_sha256 = result["sha256"]
                .as_str()
                .filter(|digest| {
                    digest.len() == 64 && digest.bytes().all(|byte| byte.is_ascii_hexdigit())
                })
                .map(str::to_owned);
            if self.total_rows.is_none()
                || self.total_chars.is_none()
                || self.result_sha256.is_none()
            {
                self.status = "ERROR".into();
                self.error =
                    Some("查询已结束，证据缺少行数、字符数或有效哈希，请按作业号核实".into());
            }
        } else if self.status != "RUNNING" {
            self.error = Some("查询未成功结束，请按作业号核实".into());
        }
    }
}

fn request(method: &str, arguments: Value) -> Result<Value, String> {
    let body = serde_json::to_vec(&json!({
        "jsonrpc": "2.0",
        "id": 1,
        "method": "tools/call",
        "params": {"name": method, "arguments": arguments}
    }))
    .map_err(|_| "只读查询请求编码失败".to_string())?;
    let mut stream =
        TcpStream::connect(HOST).map_err(|error| format!("无法连接本地 data-mcp：{error}"))?;
    let timeout = Some(Duration::from_secs(30));
    stream
        .set_read_timeout(timeout)
        .and_then(|_| stream.set_write_timeout(timeout))
        .map_err(|error| format!("data-mcp 超时设置失败：{error}"))?;
    write!(
        stream,
        "POST {PATH} HTTP/1.1\r\nHost: {HOST}\r\nAccept: application/json, text/event-stream\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
        body.len()
    )
    .and_then(|_| stream.write_all(&body))
    .map_err(|error| format!("发送 data-mcp 请求失败：{error}"))?;
    let mut response = Vec::new();
    stream
        .take(MAX_RESPONSE_BYTES + 1)
        .read_to_end(&mut response)
        .map_err(|error| format!("读取 data-mcp 响应失败：{error}"))?;
    if response.len() as u64 > MAX_RESPONSE_BYTES {
        return Err("data-mcp 响应超过大小上限".into());
    }
    parse_response(&response)
}

fn parse_response(response: &[u8]) -> Result<Value, String> {
    let split = response
        .windows(4)
        .position(|window| window == b"\r\n\r\n")
        .ok_or("data-mcp 响应头不完整")?;
    let headers = std::str::from_utf8(&response[..split]).map_err(|_| "data-mcp 响应头无效")?;
    let mut lines = headers.lines();
    let status = lines.next().and_then(|line| line.split_whitespace().nth(1));
    if status != Some("200") {
        return Err("本地 data-mcp 网关未返回成功状态".into());
    }
    let body = &response[split + 4..];
    let chunked = lines
        .filter_map(|line| line.split_once(':'))
        .any(|(name, value)| {
            name.eq_ignore_ascii_case("transfer-encoding")
                && value.trim().eq_ignore_ascii_case("chunked")
        });
    let decoded;
    let body = if chunked {
        decoded = decode_chunks(body).ok_or("data-mcp 分块响应不完整")?;
        decoded.as_slice()
    } else {
        body
    };
    let envelope: Value = serde_json::from_slice(body)
        .ok()
        .or_else(|| {
            body.split(|byte| *byte == b'\n')
                .filter_map(|line| line.strip_prefix(b"data: "))
                .filter_map(|data| serde_json::from_slice::<Value>(data).ok())
                .find(|message| message["id"] == 1)
        })
        .ok_or("data-mcp 响应缺少 JSON 结果")?;
    if envelope["id"] != 1
        || envelope.get("result").is_none()
        || envelope["result"]["isError"] == true
    {
        return Err("data-mcp 工具调用失败".into());
    }
    if let Some(structured) = envelope.pointer("/result/structuredContent") {
        return Ok(structured.clone());
    }
    let text = envelope
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .ok_or_else(|| "data-mcp 缺少工具结果".to_string())?;
    serde_json::from_str(text).map_err(|_| "data-mcp 工具结果 JSON 无效".to_string())
}

fn decode_chunks(mut body: &[u8]) -> Option<Vec<u8>> {
    let mut decoded = Vec::new();
    loop {
        let end = body.windows(2).position(|window| window == b"\r\n")?;
        let header = std::str::from_utf8(&body[..end]).ok()?;
        let size = usize::from_str_radix(header.split(';').next()?, 16).ok()?;
        body = &body[end + 2..];
        if size == 0 {
            return body.ends_with(b"\r\n").then_some(decoded);
        }
        let (chunk, rest) = body.split_at_checked(size)?;
        body = rest.strip_prefix(b"\r\n")?;
        decoded.extend_from_slice(chunk);
    }
}

pub fn check_model_roots(engine: &str, ddl: &str) -> Result<Value, String> {
    let result = request(
        "check_column_roots",
        json!({"engine": engine, "column_names": ddl}),
    )?;
    if result["error"] == "auth_error" {
        return Err("本地 data-mcp 登录状态不可用".into());
    }
    Ok(result)
}

fn strip_comments(sql: &str) -> String {
    sql.lines()
        .map(|line| line.split_once("--").map_or(line, |(prefix, _)| prefix))
        .collect::<Vec<_>>()
        .join(" ")
}

fn validate_readonly_sql(sql: &str) -> Result<(), String> {
    if sql.is_empty() || sql.len() > MAX_SQL_BYTES || sql.bytes().any(|byte| byte == 0) {
        return Err("只读 SQL 不能为空、不能超过64KiB或包含控制字符".into());
    }
    let normalized = strip_comments(sql).trim().to_ascii_uppercase();
    let statement = normalized.strip_suffix(';').unwrap_or(&normalized).trim();
    if statement.is_empty() || statement.contains(';') {
        return Err("只读查询只能包含一条 SQL".into());
    }
    let allowed = [
        "SELECT ",
        "SELECT\n",
        "WITH ",
        "WITH\n",
        "SHOW ",
        "SHOW\n",
        "DESC ",
        "DESC\n",
        "DESCRIBE ",
        "DESCRIBE\n",
    ];
    if !allowed.iter().any(|prefix| statement.starts_with(prefix)) {
        return Err("只读入口仅允许 SELECT、WITH...SELECT、SHOW 或 DESC".into());
    }
    for keyword in [
        "INSERT", "UPDATE", "DELETE", "ALTER", "DROP", "CREATE", "TRUNCATE", "GRANT", "REVOKE",
        "INTO", "LOCK", "COPY", "CALL",
    ] {
        if statement
            .split(|character: char| !character.is_ascii_alphanumeric() && character != '_')
            .any(|word| word == keyword)
        {
            return Err(format!("只读 SQL 含有禁止关键字：{keyword}"));
        }
    }
    Ok(())
}

fn hash(value: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    format!("{:x}", Sha256::digest(value))
}

fn text_field(value: &str, name: &str) -> Result<(), String> {
    if value.trim().is_empty() || value.len() > 512 || value.chars().any(char::is_control) {
        return Err(format!("{name} 不能为空且不得超过512字节"));
    }
    Ok(())
}

pub fn run(input: &ReadonlyQueryInput) -> QueryEvidence {
    let queried_at = chrono::Utc::now().to_rfc3339();
    let sql_sha256 = hash(input.sql.as_bytes());
    let base = |status: &str, error: Option<String>| QueryEvidence {
        queried_at: queried_at.clone(),
        engine: match input.engine.as_str() {
            "maxcompute" => "maxcompute",
            _ => "UNKNOWN",
        }
        .into(),
        scope: if input.scope.len() <= 512 {
            agentterm_core::automation::redact_sensitive_text(&input.scope)
        } else {
            String::new()
        },
        sql_sha256: sql_sha256.clone(),
        job_code: None,
        status: status.into(),
        total_rows: None,
        total_chars: None,
        result_sha256: None,
        error,
    };
    if let Err(error) = text_field(&input.scope, "查询范围") {
        return base("REJECTED", Some(error));
    }
    if input.engine != "maxcompute" {
        return base(
            "REJECTED",
            Some("只读查询使用 MaxCompute；Hologres 只读连接尚未启用".into()),
        );
    }
    if let Err(error) = validate_readonly_sql(&input.sql) {
        return base("REJECTED", Some(error));
    }
    let submitted = match request(
        "submit_query",
        json!({"engine": input.engine, "sql": input.sql}),
    ) {
        Ok(value) => value,
        Err(error) => return base("ERROR", Some(error)),
    };
    let job_code = submitted["job_code"].as_str().filter(|code| {
        !code.is_empty()
            && code.len() <= 128
            && code
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'_'))
    });
    let Some(job_code) = job_code else {
        let reason = match submitted["error"].as_str() {
            Some("auth_error") => "本地 data-mcp 登录状态不可用",
            Some("forbidden") => "data-mcp 的只读校验已拒绝该查询",
            _ => "data-mcp 未返回有效作业号",
        };
        return base("ERROR", Some(reason.into()));
    };
    let mut last = base("RUNNING", None);
    last.job_code = Some(job_code.to_string());
    for _ in 0..MAX_POLL_ATTEMPTS {
        let result = match request(
            "get_query_result",
            json!({"job_code": job_code, "preview_chars": 0, "wait_seconds": 5}),
        ) {
            Ok(value) => value,
            Err(error) => {
                last.status = "ERROR".into();
                last.error = Some(error);
                return last;
            }
        };
        last.record_poll_result(&result);
        if last.status != "RUNNING" {
            return last;
        }
    }
    last.error = Some("等待查询终态超时，保留 job_code 供后续核实，未自动重提".into());
    last
}

pub fn evidence_markdown(evidence: &QueryEvidence) -> String {
    format!(
        "# 只读数据查询证据\n\n- 查询时间：{}\n- 数据引擎：{}\n- 查询范围：{}\n- SQL SHA-256：{}\n- job_code：{}\n- 状态：{}\n- 结果行数：{}\n- 结果字符数：{}\n- 结果 SHA-256：{}\n- 错误：{}\n",
        evidence.queried_at,
        evidence.engine,
        evidence.scope,
        evidence.sql_sha256,
        evidence.job_code.as_deref().unwrap_or("未返回"),
        evidence.status,
        evidence
            .total_rows
            .map_or("未返回".into(), |value| value.to_string()),
        evidence
            .total_chars
            .map_or("未返回".into(), |value| value.to_string()),
        evidence.result_sha256.as_deref().unwrap_or("未返回"),
        evidence.error.as_deref().unwrap_or("无")
    )
}

pub fn evidence_json(evidence: &QueryEvidence) -> Result<String, String> {
    serde_json::to_string_pretty(evidence).map_err(|_| "只读查询证据编码失败".into())
}

pub fn evidence_artifact_suffix(evidence: &QueryEvidence) -> Result<String, String> {
    Ok(hash(evidence_json(evidence)?.as_bytes()))
}

#[cfg(test)]
mod tests {
    use super::{QueryEvidence, parse_response, validate_readonly_sql};
    use serde_json::json;

    fn running_evidence() -> QueryEvidence {
        QueryEvidence {
            queried_at: "2026-12-28T19:44:27Z".into(),
            engine: "maxcompute".into(),
            scope: "constant SQL".into(),
            sql_sha256: super::hash(b"SELECT 1"),
            job_code: Some("unified-receipt".into()),
            status: "RUNNING".into(),
            total_rows: None,
            total_chars: None,
            result_sha256: None,
            error: None,
        }
    }

    #[test]
    fn records_complete_query_evidence_including_empty_results() {
        let mut evidence = running_evidence();
        evidence.record_poll_result(&json!({"status": "RUNNING", "total_rows": 0}));
        assert!(evidence.total_rows.is_none());

        let digest = super::hash(b"");
        evidence.record_poll_result(&json!({
            "status": "SUCCESS", "total_rows": 0, "total_chars": 0, "sha256": digest
        }));
        assert_eq!(evidence.status, "SUCCESS");
        assert_eq!(evidence.total_rows, Some(0));
        assert_eq!(evidence.total_chars, Some(0));
        assert_eq!(evidence.result_sha256.as_deref(), Some(digest.as_str()));
        assert!(evidence.error.is_none());
    }

    #[test]
    fn keeps_job_code_when_success_lacks_complete_evidence() {
        let digest = super::hash(b"1");
        let complete = json!({
            "status": "SUCCESS", "total_rows": 1, "total_chars": 5, "sha256": digest
        });
        for field in ["total_rows", "total_chars", "sha256"] {
            let mut result = complete.clone();
            result[field] = json!("invalid");
            let mut evidence = running_evidence();
            evidence.record_poll_result(&result);
            assert_eq!(evidence.status, "ERROR", "{field}");
            assert_eq!(evidence.job_code.as_deref(), Some("unified-receipt"));
            assert!(evidence.error.as_deref().unwrap().contains("证据缺少"));
        }
    }

    #[test]
    fn decodes_chunked_mcp_sse_and_json_responses() {
        let payload = r#"{"id":1,"result":{"structuredContent":{"status":"SUCCESS"}}}"#;
        let frame = format!("event: message\r\ndata: {payload}\r\n\r\n");
        let (first, second) = frame.split_at(30);
        let response = format!(
            "HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n{:x}\r\n{first}\r\n{:x}\r\n{second}\r\n0\r\n\r\n",
            first.len(),
            second.len()
        );
        assert_eq!(
            parse_response(response.as_bytes()).unwrap()["status"],
            "SUCCESS"
        );
        assert!(parse_response(&response.as_bytes()[..response.len() - 2]).is_err());
        let response = format!("HTTP/1.1 200 OK\r\n\r\n{payload}");
        assert_eq!(
            parse_response(response.as_bytes()).unwrap()["status"],
            "SUCCESS"
        );
    }

    #[test]
    fn accepts_single_read_query_with_terminal_semicolon() {
        assert!(validate_readonly_sql("-- scope\nSELECT 1;").is_ok());
        assert!(validate_readonly_sql("WITH rows AS (SELECT 1) SELECT * FROM rows").is_ok());
        assert!(validate_readonly_sql("DESC giikin.example_table").is_ok());
    }

    #[test]
    fn rejects_writes_and_multiple_statements() {
        assert!(validate_readonly_sql("INSERT INTO t SELECT 1").is_err());
        assert!(validate_readonly_sql("SELECT 1; SELECT 2").is_err());
        assert!(validate_readonly_sql("SELECT 1; DROP TABLE t").is_err());
        assert!(validate_readonly_sql("SELECT 1 INTO new_table").is_err());
    }

    #[test]
    fn rejects_unverified_query_engine_before_connecting() {
        let evidence = super::run(&super::ReadonlyQueryInput {
            engine: "hologres".into(),
            scope: "schema.table".into(),
            sql: "SELECT 1".into(),
        });
        assert_eq!(evidence.status, "REJECTED");
        assert!(evidence.job_code.is_none());
    }
}
