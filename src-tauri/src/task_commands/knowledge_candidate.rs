use std::path::{Component, Path, PathBuf};
use std::time::Duration;

use serde::Deserialize;

use super::ExternalOperationInput;
use crate::task_document::{Document, DocumentStore};
use crate::task_process::{ProcessSpec, run};
use crate::teambition::ExternalExecution;
use crate::tools::{ResolveResult, candidate_search_dirs, resolve_binary};

const PROPOSE: &str = r#"
import { readFileSync } from 'node:fs';
import { pathToFileURL } from 'node:url';
const [, , entrypoint, root] = process.argv;
const { propose } = await import(pathToFileURL(entrypoint).href);
const input = JSON.parse(readFileSync(0, 'utf8'));
console.log(JSON.stringify(propose(root, input)));
"#;

pub(super) struct KnowledgeCandidate {
    binary: PathBuf,
    root: PathBuf,
    script: PathBuf,
    pub(super) title: String,
    payload: Vec<u8>,
}

impl KnowledgeCandidate {
    pub(super) fn prepare(
        store: &DocumentStore,
        document: &Document,
        input: &ExternalOperationInput,
    ) -> Result<Self, String> {
        if input.external_system != "agent-memory" || input.action != "propose" {
            return Err("知识候选只支持向 agent-memory 执行 propose".into());
        }
        let root = std::env::var_os("AGENTTERM_KNOWLEDGE_ROOT")
            .map(PathBuf::from)
            .ok_or("请先设置 AGENTTERM_KNOWLEDGE_ROOT 为本机审核库根目录，并重启 AgentTerm")?;
        let binary_name = if cfg!(windows) { "node.exe" } else { "node" };
        let ResolveResult::Found(binary) = resolve_binary(&[binary_name], &candidate_search_dirs())
        else {
            return Err("未找到 Node.js 原生程序，无法调用知识候选审核入口".into());
        };
        Self::prepare_at(store, document, input, root, binary)
    }

    fn prepare_at(
        store: &DocumentStore,
        document: &Document,
        input: &ExternalOperationInput,
        root: PathBuf,
        binary: PathBuf,
    ) -> Result<Self, String> {
        if !root.is_absolute() || Path::new(&input.external_object) != root.join("inbox") {
            return Err("具体对象必须与 AGENTTERM_KNOWLEDGE_ROOT 下的绝对 inbox 路径一致".into());
        }
        if !plain_entry(&root, true) {
            return Err("知识审核库根目录必须是普通目录".into());
        }
        let root = root.canonicalize().map_err(|_| "知识审核库根目录无效")?;
        let scripts = root.join("scripts");
        let script = scripts.join("kb.mjs");
        if !plain_entry(&scripts, true)
            || !plain_entry(&script, false)
            || !plain_entry(&root.join("inbox"), true)
        {
            return Err("知识审核库必须已有普通 scripts/kb.mjs 和 inbox 目录".into());
        }
        let [id] = input.artifact_ids.as_slice() else {
            return Err("知识候选必须绑定一份已登记的 Markdown 草案".into());
        };
        let artifact = document
            .artifacts
            .iter()
            .find(|artifact| {
                artifact.id == *id
                    && Path::new(&artifact.relative_path)
                        .extension()
                        .is_some_and(|ext| ext.eq_ignore_ascii_case("md"))
            })
            .ok_or("知识候选必须绑定一份已登记的 Markdown 草案")?;
        let preview = store.preview(id)?;
        if preview.content.trim().is_empty() {
            return Err("知识候选草案不能为空".into());
        }
        let payload = serde_json::to_vec(&serde_json::json!({
            "title": artifact.label,
            "body": preview.content,
            "source": format!("AgentTerm/{}/{}", document.plan.task_id, artifact.sha256),
        }))
        .map_err(|_| "知识候选无法编码")?;
        if payload.len() > 32 * 1024 {
            return Err("知识候选标题、正文及来源合计不得超过 32 KiB（JSON 编码后）".into());
        }
        let binary = binary.canonicalize().map_err(|_| "Node.js 路径无效")?;
        Ok(Self {
            binary,
            root,
            script,
            title: artifact.label.clone(),
            payload,
        })
    }

    pub(super) fn inbox(&self) -> PathBuf {
        self.root.join("inbox")
    }

    pub(super) fn submit(self) -> ExternalExecution {
        if !plain_entry(&self.root.join("scripts"), true)
            || !plain_entry(&self.script, false)
            || !plain_entry(&self.inbox(), true)
        {
            return unknown();
        }
        let output = run(
            ProcessSpec {
                binary: self.binary,
                args: vec![
                    "--input-type=module".into(),
                    "--eval".into(),
                    PROPOSE.into(),
                    "--".into(),
                    "agentterm-knowledge-proposal".into(),
                    node_path(&self.script),
                    node_path(&self.root),
                ],
                cwd: self.root.clone(),
                input: self.payload,
            },
            Duration::from_secs(30),
        );
        let path = output
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Proposal>(&bytes).ok())
            .and_then(|response| verified_receipt(&self.root, response));
        match path {
            Some(path) => ExternalExecution {
                status: "SUCCEEDED",
                detail: format!("知识候选已送审，待审核条目 {path}"),
            },
            None => unknown(),
        }
    }
}

fn unknown() -> ExternalExecution {
    ExternalExecution {
        status: "UNKNOWN",
        detail: "知识候选送审结果待核实，请核对审核收件箱；未自动重试".into(),
    }
}

fn node_path(path: &Path) -> String {
    let value = path.to_string_lossy();
    #[cfg(windows)]
    {
        if let Some(unc) = value.strip_prefix(r#"\\?\UNC\"#) {
            return format!(r#"\\{unc}"#);
        }
        if let Some(local) = value.strip_prefix(r#"\\?\"#) {
            return local.into();
        }
    }
    value.into_owned()
}

#[derive(Deserialize)]
struct Proposal {
    status: String,
    path: String,
}

fn verified_receipt(root: &Path, response: Proposal) -> Option<String> {
    let path = Path::new(&response.path);
    let mut parts = path.components();
    if response.status != "ok"
        || response.path.len() > 512
        || response.path.chars().any(char::is_control)
        || parts.next() != Some(Component::Normal("inbox".as_ref()))
        || !matches!(parts.next(), Some(Component::Normal(_)))
        || parts.next().is_some()
        || path.extension().is_none_or(|ext| ext != "md")
        || !plain_entry(&root.join("inbox"), true)
        || !plain_entry(&root.join(path), false)
    {
        return None;
    }
    Some(response.path)
}

fn plain_entry(path: &Path, directory: bool) -> bool {
    let Ok(metadata) = path.symlink_metadata() else {
        return false;
    };
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    if directory {
        metadata.is_dir()
    } else {
        metadata.is_file()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::task_document::{Step, TaskPlan};
    use std::fs;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn submits_the_recorded_markdown_through_the_configured_review_entrypoint() {
        let root = std::env::temp_dir().join(format!(
            "agentterm-knowledge-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir(&root).unwrap();
        let root = root.canonicalize().unwrap();
        fs::create_dir(root.join("scripts")).unwrap();
        fs::create_dir(root.join("inbox")).unwrap();
        fs::write(
            root.join("scripts/kb.mjs"),
            r#"
import { writeFileSync } from 'node:fs';
import { join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
if (process.argv[1] && resolve(process.argv[1]) === fileURLToPath(import.meta.url)) {
  process.exitCode = 2;
}
export function propose(root, { title, body, source }) {
  if (title !== '合成知识' || body !== '# Markdown 草案\n' || !source.startsWith('AgentTerm/')) {
    throw new Error('unexpected candidate');
  }
  const path = 'inbox/test.md';
  writeFileSync(join(root, path), body, { flag: 'wx' });
  return { status: 'ok', path };
}
"#,
        )
        .unwrap();
        let store = DocumentStore::at(&root, "knowledge-task", 1).unwrap();
        let root_string = root.to_string_lossy().into_owned();
        store
            .create(TaskPlan {
                task_id: "knowledge-task".into(),
                generation: 1,
                project_id: root_string.clone(),
                goal: "验证候选送审".into(),
                owner: "qa".into(),
                scope: "合成审核库".into(),
                output_dir: root_string,
                steps: vec![
                    Step {
                        id: "worker".into(),
                        title: "准备草案".into(),
                        assignee: "执行者".into(),
                    },
                    Step {
                        id: "reviewer".into(),
                        title: "复核".into(),
                        assignee: "验收者".into(),
                    },
                ],
            })
            .unwrap();
        let document = store
            .write_text_artifact("candidate.md", "合成知识", "# Markdown 草案\n")
            .unwrap();
        let mut input = ExternalOperationInput {
            operation_kind: "knowledge_candidate".into(),
            external_system: "agent-memory".into(),
            external_object: root.join("inbox").to_string_lossy().into_owned(),
            action: "propose".into(),
            authorization_id: "auth".into(),
            idempotency_key: "candidate-key".into(),
            artifact_ids: vec![document.artifacts[0].id.clone()],
            content: None,
            note: None,
            status_name: None,
        };
        let name = if cfg!(windows) { "node.exe" } else { "node" };
        let ResolveResult::Found(node) = resolve_binary(&[name], &candidate_search_dirs()) else {
            panic!("Node.js is required by the AgentTerm CI environment");
        };
        let execution =
            KnowledgeCandidate::prepare_at(&store, &document, &input, root.clone(), node.clone())
                .unwrap()
                .submit();
        assert_eq!(execution.status, "SUCCEEDED");
        assert!(execution.detail.contains("inbox/test.md"));
        assert_eq!(
            fs::read_to_string(root.join("inbox/test.md")).unwrap(),
            "# Markdown 草案\n"
        );
        input.external_object = root.join("knowledge").to_string_lossy().into_owned();
        assert!(KnowledgeCandidate::prepare_at(&store, &document, &input, root, node).is_err());
    }

    #[test]
    fn rejects_receipts_outside_the_inbox() {
        let root = std::env::temp_dir();
        for path in [
            "inbox/../draft.md",
            "knowledge/draft.md",
            "inbox/sub/draft.md",
        ] {
            assert!(
                verified_receipt(
                    &root,
                    Proposal {
                        status: "ok".into(),
                        path: path.into()
                    }
                )
                .is_none()
            );
        }
    }
}
