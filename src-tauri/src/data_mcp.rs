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
    preview: Option<String>,
    error: Option<String>,
}

impl QueryEvidence {
    pub fn sql_sha256(&self) -> &str {
        &self.sql_sha256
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
        .read_to_end(&mut response)
        .map_err(|error| format!("读取 data-mcp 响应失败：{error}"))?;
    let body = response
        .split(|byte| *byte == b'\r' || *byte == b'\n')
        .collect::<Vec<_>>();
    let payload = body
        .iter()
        .find_map(|line| line.strip_prefix(b"data: "))
        .ok_or_else(|| "data-mcp 响应不是可识别的 SSE 消息".to_string())?;
    let envelope: Value =
        serde_json::from_slice(payload).map_err(|_| "data-mcp 响应 JSON 无效".to_string())?;
    if envelope.get("result").is_none() {
        let message = envelope
            .pointer("/error/message")
            .and_then(Value::as_str)
            .unwrap_or("data-mcp 返回未知错误");
        return Err(message.to_string());
    }
    if envelope
        .pointer("/result/isError")
        .and_then(Value::as_bool)
        .unwrap_or(false)
    {
        let message = envelope
            .pointer("/result/content/0/text")
            .and_then(Value::as_str)
            .unwrap_or("data-mcp 工具调用失败");
        return Err(message.to_string());
    }
    let text = envelope
        .pointer("/result/content/0/text")
        .and_then(Value::as_str)
        .ok_or_else(|| "data-mcp 缺少工具结果".to_string())?;
    serde_json::from_str(text).map_err(|_| "data-mcp 工具结果 JSON 无效".to_string())
}

pub fn check_model_roots(engine: &str, ddl: &str) -> Result<Value, String> {
    request(
        "check_column_roots",
        json!({"engine": engine, "column_names": ddl}),
    )
}

fn strip_comments(sql: &str) -> String {
    sql.lines()
        .map(|line| line.split_once("--").map_or(line, |(prefix, _)| prefix))
        .collect::<Vec<_>>()
        .join(" ")
}

pub fn validate_readonly_sql(sql: &str) -> Result<(), String> {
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
        engine: input.engine.clone(),
        scope: input.scope.clone(),
        sql_sha256: sql_sha256.clone(),
        job_code: None,
        status: status.into(),
        total_rows: None,
        total_chars: None,
        result_sha256: None,
        preview: None,
        error,
    };
    if let Err(error) = text_field(&input.scope, "查询范围") {
        return base("REJECTED", Some(error));
    }
    if input.engine != "maxcompute" && input.engine != "hologres" {
        return base(
            "REJECTED",
            Some("数据引擎只能是 maxcompute 或 hologres".into()),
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
    let Some(job_code) = submitted.get("job_code").and_then(Value::as_str) else {
        return base("ERROR", Some("data-mcp 未返回 job_code".into()));
    };
    let mut last = base("RUNNING", None);
    last.job_code = Some(job_code.to_string());
    for _ in 0..MAX_POLL_ATTEMPTS {
        let result = match request(
            "get_query_result",
            json!({"job_code": job_code, "preview_chars": 10240, "wait_seconds": 5}),
        ) {
            Ok(value) => value,
            Err(error) => {
                last.status = "ERROR".into();
                last.error = Some(error);
                return last;
            }
        };
        last.status = result
            .get("status")
            .and_then(Value::as_str)
            .unwrap_or("UNKNOWN")
            .into();
        last.total_rows = result.get("total_rows").and_then(Value::as_u64);
        last.total_chars = result.get("total_chars").and_then(Value::as_u64);
        last.result_sha256 = result
            .get("sha256")
            .and_then(Value::as_str)
            .map(str::to_string);
        last.preview = result
            .get("preview")
            .and_then(Value::as_str)
            .map(str::to_string);
        if matches!(
            last.status.as_str(),
            "SUCCESS" | "FAILED" | "ERROR" | "CANCELLED"
        ) {
            if last.status != "SUCCESS" {
                last.error = result
                    .get("error")
                    .and_then(Value::as_str)
                    .map(str::to_string)
                    .or_else(|| {
                        result
                            .get("message")
                            .and_then(Value::as_str)
                            .map(str::to_string)
                    });
            }
            return last;
        }
    }
    last.error = Some("等待查询终态超时，保留 job_code 供后续核实，未自动重提".into());
    last
}

pub fn evidence_markdown(evidence: &QueryEvidence) -> String {
    format!(
        "# 只读数据查询证据\n\n- 查询时间：{}\n- 数据引擎：{}\n- 查询范围：{}\n- SQL SHA-256：{}\n- job_code：{}\n- 状态：{}\n- 结果行数：{}\n- 结果字符数：{}\n- 结果 SHA-256：{}\n- 结果预览：\n\n```text\n{}\n```\n- 错误：{}\n",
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
        evidence.preview.as_deref().unwrap_or("无"),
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
    use super::validate_readonly_sql;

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
    }
}
