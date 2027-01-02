//! CLI session history lookup for resumed terminals: maps a tool launch back
//! to the CLI session id recorded by claude, codex or agy history files.
//!
//! Moved verbatim from `sessions.rs`; helpers used only here stay private, shared ones are `pub(super)`.

use super::*;

#[derive(Debug, Clone, Default)]
pub(crate) struct CliSessionStores {
    pub claude_projects_dir: Option<PathBuf>,
    pub codex_sessions_dir: Option<PathBuf>,
    pub agy_history_jsonl: Option<PathBuf>,
}

impl CliSessionStores {
    pub fn from_env() -> Self {
        let home = std::env::var_os("USERPROFILE")
            .or_else(|| std::env::var_os("HOME"))
            .map(PathBuf::from);
        Self::from_roots(
            home,
            std::env::var_os("CLAUDE_CONFIG_DIR").map(PathBuf::from),
            std::env::var_os("CODEX_HOME").map(PathBuf::from),
        )
    }

    fn from_roots(home: Option<PathBuf>, claude: Option<PathBuf>, codex: Option<PathBuf>) -> Self {
        Self {
            claude_projects_dir: claude
                .or_else(|| home.as_ref().map(|root| root.join(".claude")))
                .map(|root| root.join("projects")),
            codex_sessions_dir: codex
                .or_else(|| home.as_ref().map(|root| root.join(".codex")))
                .map(|root| root.join("sessions")),
            agy_history_jsonl: home.map(|root| {
                root.join(".gemini")
                    .join("antigravity-cli")
                    .join("history.jsonl")
            }),
        }
    }
}

#[cfg(test)]
#[test]
fn explicit_cli_roots_override_home_history() {
    let home = PathBuf::from("home");
    let claude = PathBuf::from("isolated-claude");
    let codex = PathBuf::from("isolated-codex");
    let stores = CliSessionStores::from_roots(
        Some(home.clone()),
        Some(claude.clone()),
        Some(codex.clone()),
    );
    assert_eq!(stores.claude_projects_dir, Some(claude.join("projects")));
    assert_eq!(stores.codex_sessions_dir, Some(codex.join("sessions")));
    let defaults = CliSessionStores::from_roots(Some(home.clone()), None, None);
    assert_eq!(
        defaults.claude_projects_dir,
        Some(home.join(".claude").join("projects"))
    );
    assert_eq!(
        defaults.codex_sessions_dir,
        Some(home.join(".codex").join("sessions"))
    );
    let no_home = CliSessionStores::from_roots(None, Some(claude.clone()), Some(codex.clone()));
    assert_eq!(no_home.claude_projects_dir, Some(claude.join("projects")));
    assert_eq!(no_home.codex_sessions_dir, Some(codex.join("sessions")));
}

pub(super) fn normalize_comparable_path(path: &str) -> String {
    let stripped = strip_windows_verbatim(std::path::Path::new(path));
    let mut text = stripped.to_string_lossy().replace('/', "\\");
    while text.len() > 3 && text.ends_with('\\') {
        text.pop();
    }
    if !cfg!(windows) {
        text = stripped.to_string_lossy().trim_end_matches('/').to_string();
        if text.is_empty() && stripped.as_os_str() == "/" {
            text = "/".to_string();
        }
    } else {
        text = text.to_ascii_lowercase();
    }
    text
}

pub(super) fn encode_claude_project_dir(project_path: &str) -> String {
    let clean = strip_windows_verbatim(std::path::Path::new(project_path));
    clean
        .to_string_lossy()
        .chars()
        .map(|ch| {
            if ch.is_ascii_alphanumeric() || ch == '-' {
                ch
            } else {
                '-'
            }
        })
        .collect()
}

pub(super) fn parse_rfc3339_ms(raw: &str) -> Option<u64> {
    chrono::DateTime::parse_from_rfc3339(raw)
        .ok()
        .and_then(|dt| u64::try_from(dt.timestamp_millis()).ok())
}

fn system_time_ms(time: std::time::SystemTime) -> Option<u64> {
    time.duration_since(std::time::UNIX_EPOCH)
        .ok()
        .map(|elapsed| elapsed.as_millis() as u64)
}

/// A UUID allocated at launch is not proof that Claude saved a conversation.
/// Check only the exact project transcript and retain no message bodies.
pub(super) fn confirm_claude_history(record: &mut SessionRecord, stores: &CliSessionStores) {
    if record.tool_id != "claude" {
        return;
    }
    let Some(id) = record.cli_session_id.as_deref() else {
        return;
    };
    let verified = stores.claude_projects_dir.as_ref().is_some_and(|root| {
        let folder = root.join(encode_claude_project_dir(&record.project_path));
        let path = folder.join(format!("{id}.jsonl"));
        if !is_valid_uuid(id)
            || !folder.symlink_metadata().is_ok_and(|meta| meta.is_dir())
            || !path.symlink_metadata().is_ok_and(|meta| meta.is_file())
        {
            return false;
        }
        let Ok(file) = std::fs::File::open(path) else {
            return false;
        };
        let expected = normalize_comparable_path(&record.project_path);
        BufReader::new(file.take(256 * 1024))
            .lines()
            .take(64)
            .map_while(Result::ok)
            .filter_map(|line| serde_json::from_str::<serde_json::Value>(&line).ok())
            .any(|value| {
                matches!(value["type"].as_str(), Some("user" | "assistant"))
                    && value["sessionId"].as_str() == Some(id)
                    && value["cwd"]
                        .as_str()
                        .is_some_and(|cwd| normalize_comparable_path(cwd) == expected)
            })
    });
    if !verified {
        record.cli_session_id = None;
    }
}

fn read_claude_session_candidates(
    claude_projects_dir: &std::path::Path,
    project_path: &str,
) -> Vec<(String, u64)> {
    let encoded = encode_claude_project_dir(project_path);
    let project_dir = claude_projects_dir.join(encoded);
    let Ok(entries) = std::fs::read_dir(project_dir) else {
        return Vec::new();
    };
    let mut candidates = Vec::new();
    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|ext| ext.to_str()) != Some("jsonl") {
            continue;
        }
        let Some(stem) = path.file_stem().and_then(|s| s.to_str()) else {
            continue;
        };
        if !is_valid_uuid(stem) {
            continue;
        }
        let mut timestamp_ms = None;
        if let Ok(file) = std::fs::File::open(&path) {
            let reader = BufReader::new(file);
            for line in reader.lines().take(20).map_while(Result::ok) {
                if let Ok(value) = serde_json::from_str::<serde_json::Value>(&line)
                    && let Some(ts) = value.get("timestamp").and_then(|v| v.as_str())
                    && let Some(ms) = parse_rfc3339_ms(ts)
                {
                    timestamp_ms = Some(ms);
                    break;
                }
            }
        }
        if timestamp_ms.is_none()
            && let Ok(meta) = entry.metadata()
        {
            timestamp_ms = meta
                .created()
                .ok()
                .and_then(system_time_ms)
                .or_else(|| meta.modified().ok().and_then(system_time_ms));
        }
        if let Some(ms) = timestamp_ms {
            candidates.push((stem.to_string(), ms));
        }
    }
    candidates
}

fn collect_codex_files(
    dir: &std::path::Path,
    depth: usize,
    min_modified_ms: Option<u64>,
    out: &mut Vec<PathBuf>,
) {
    const MAX_CODEX_FILES: usize = 2000;
    if depth > 4 || out.len() >= MAX_CODEX_FILES {
        return;
    }
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= MAX_CODEX_FILES {
            break;
        }
        let path = entry.path();
        if path.is_dir() {
            collect_codex_files(&path, depth + 1, min_modified_ms, out);
        } else if path
            .file_name()
            .and_then(|n| n.to_str())
            .is_some_and(|name| name.starts_with("rollout-") && name.ends_with(".jsonl"))
        {
            if let Some(min_ms) = min_modified_ms
                && let Ok(meta) = entry.metadata()
                && let Ok(modified) = meta.modified()
                && let Some(mod_ms) = system_time_ms(modified)
                && mod_ms < min_ms
            {
                continue;
            }
            out.push(path);
        }
    }
}

fn read_codex_session_candidates(
    codex_sessions_dir: &std::path::Path,
    min_modified_ms: Option<u64>,
) -> Vec<(String, String, u64)> {
    let mut files = Vec::new();
    collect_codex_files(codex_sessions_dir, 0, min_modified_ms, &mut files);
    let mut candidates = Vec::new();
    for path in files {
        let Ok(file) = std::fs::File::open(&path) else {
            continue;
        };
        let mut first_line = String::new();
        if BufReader::new(file.take(64 * 1024))
            .read_line(&mut first_line)
            .is_err()
        {
            continue;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(&first_line) else {
            continue;
        };
        if value.get("type").and_then(|v| v.as_str()) != Some("session_meta") {
            continue;
        }
        let Some(payload) = value.get("payload") else {
            continue;
        };
        let Some(id) = payload.get("id").and_then(|v| v.as_str()) else {
            continue;
        };
        if !is_valid_cli_session_id("codex", id) {
            continue;
        }
        let Some(cwd) = payload.get("cwd").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(ts_ms) = payload
            .get("timestamp")
            .and_then(|v| v.as_str())
            .and_then(parse_rfc3339_ms)
        else {
            continue;
        };
        candidates.push((id.to_string(), normalize_comparable_path(cwd), ts_ms));
    }
    candidates
}

fn read_agy_session_candidates(agy_history_jsonl: &std::path::Path) -> Vec<(String, String, u64)> {
    let Ok(file) = std::fs::File::open(agy_history_jsonl) else {
        return Vec::new();
    };
    let mut earliest_by_id: HashMap<String, (String, u64)> = HashMap::new();
    for line in BufReader::new(file.take(crate::journal::HARD_READ_LIMIT))
        .lines()
        .map_while(Result::ok)
    {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let Ok(value) = serde_json::from_str::<serde_json::Value>(trimmed) else {
            continue;
        };
        let Some(id) = value.get("conversationId").and_then(|v| v.as_str()) else {
            continue;
        };
        if !is_valid_cli_session_id("agy", id) {
            continue;
        }
        let Some(workspace) = value.get("workspace").and_then(|v| v.as_str()) else {
            continue;
        };
        let Some(ts_ms) = value.get("timestamp").and_then(|v| v.as_u64()) else {
            continue;
        };
        let norm_ws = normalize_comparable_path(workspace);
        earliest_by_id
            .entry(id.to_string())
            .and_modify(|existing| {
                if ts_ms < existing.1 {
                    *existing = (norm_ws.clone(), ts_ms);
                }
            })
            .or_insert((norm_ws, ts_ms));
    }
    earliest_by_id
        .into_iter()
        .map(|(id, (ws, ts))| (id, ws, ts))
        .collect()
}

pub(crate) fn resolve_missing_cli_sessions(
    records: &mut [SessionRecord],
    skip_ids: &HashSet<String>,
    stores: &CliSessionStores,
) -> Vec<(String, String)> {
    let claimed: HashSet<String> = records
        .iter()
        .filter_map(|record| record.cli_session_id.clone())
        .collect();

    let mut min_codex_start: Option<u64> = None;
    let mut need_codex = false;
    let mut need_agy = false;
    for r in records.iter() {
        if r.cli_session_id.is_some() {
            continue;
        }
        if r.tool_id == "codex" {
            need_codex = true;
            let start_bound = r.started_at_ms.saturating_sub(15_000);
            min_codex_start = Some(match min_codex_start {
                Some(prev) => prev.min(start_bound),
                None => start_bound,
            });
        } else if r.tool_id == "agy" {
            need_agy = true;
        }
    }

    let codex_candidates = if need_codex {
        stores
            .codex_sessions_dir
            .as_deref()
            .map(|dir| read_codex_session_candidates(dir, min_codex_start))
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let agy_candidates = if need_agy {
        stores
            .agy_history_jsonl
            .as_deref()
            .map(read_agy_session_candidates)
            .unwrap_or_default()
    } else {
        Vec::new()
    };
    let mut claude_cache: HashMap<String, Vec<(String, u64)>> = HashMap::new();

    // Include skipped/live records in ambiguity detection. Exiting one tab must
    // never claim another tab's unbound CLI ID just because it is closer in time.
    let mut candidates_by_record = vec![Vec::<String>::new(); records.len()];
    let mut candidate_owners: HashMap<String, usize> = HashMap::new();
    for idx in 0..records.len() {
        if records[idx].cli_session_id.is_some() {
            continue;
        }
        let start = records[idx].started_at_ms;
        let window_start = start.saturating_sub(15_000);
        let window_end = match records[idx].ended_at_ms {
            Some(ended) => ended.saturating_add(5_000).max(start),
            None => start.saturating_add(120_000),
        };
        let norm_proj = normalize_comparable_path(&records[idx].project_path);

        let mut candidates: Vec<String> = match records[idx].tool_id.as_str() {
            "claude" => {
                if let Some(dir) = stores.claude_projects_dir.as_deref() {
                    let entries = claude_cache
                        .entry(records[idx].project_path.clone())
                        .or_insert_with(|| {
                            read_claude_session_candidates(dir, &records[idx].project_path)
                        });
                    entries
                        .iter()
                        .filter(|(id, ts)| {
                            !claimed.contains(id) && *ts >= window_start && *ts <= window_end
                        })
                        .map(|(id, _)| id.clone())
                        .collect()
                } else {
                    Vec::new()
                }
            }
            "codex" => codex_candidates
                .iter()
                .filter(|(id, cwd, ts)| {
                    !claimed.contains(id)
                        && *cwd == norm_proj
                        && *ts >= window_start
                        && *ts <= window_end
                })
                .map(|(id, _, _)| id.clone())
                .collect(),
            "agy" => agy_candidates
                .iter()
                .filter(|(id, cwd, ts)| {
                    !claimed.contains(id)
                        && *cwd == norm_proj
                        && *ts >= start.saturating_sub(5_000)
                        && *ts <= window_end
                })
                .map(|(id, _, _)| id.clone())
                .collect(),
            _ => Vec::new(),
        };
        candidates.sort();
        candidates.dedup();
        for id in &candidates {
            *candidate_owners.entry(id.clone()).or_default() += 1;
        }
        candidates_by_record[idx] = candidates;
    }

    let mut newly_bound = Vec::new();
    for (idx, candidates) in candidates_by_record.into_iter().enumerate() {
        if skip_ids.contains(&records[idx].id) {
            continue;
        }
        if let [cli_id] = candidates.as_slice()
            && candidate_owners.get(cli_id) == Some(&1)
        {
            records[idx].cli_session_id = Some(cli_id.clone());
            newly_bound.push((records[idx].id.clone(), cli_id.clone()));
        }
    }
    newly_bound
}

pub(super) fn resolve_single_session_on_exit(history: &SessionHistory, exit_id: &str) {
    let Ok(mut records) = history.list() else {
        return;
    };
    let Some(target) = records.iter().find(|item| item.id == exit_id) else {
        return;
    };
    if target.cli_session_id.is_some() || !matches!(target.tool_id.as_str(), "codex" | "agy") {
        return;
    }
    let skip_ids: HashSet<String> = records
        .iter()
        .filter(|item| item.id != exit_id)
        .map(|item| item.id.clone())
        .collect();
    let stores = CliSessionStores::from_env();
    for (id, cli_id) in resolve_missing_cli_sessions(&mut records, &skip_ids, &stores) {
        if id == exit_id && history.record_cli_session(&id, &cli_id).is_err() {
            eprintln!("AgentTerm could not persist CLI session binding on exit");
        }
    }
}
