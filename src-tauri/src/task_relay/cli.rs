//! CLI adapter selection: binary resolution and per-adapter process specs.

use super::model::RelayError;
use crate::task_process::ProcessSpec;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Cli {
    Claude,
    Codex,
}

impl Cli {
    fn binaries(self) -> &'static [&'static str] {
        match self {
            Self::Claude => &["claude"],
            Self::Codex => &["codex"],
        }
    }
    pub(super) fn resolve(self) -> Result<PathBuf, RelayError> {
        self.resolve_in(&crate::tools::candidate_search_dirs())
    }
    pub(super) fn resolve_in(self, dirs: &[PathBuf]) -> Result<PathBuf, RelayError> {
        resolve_native(self.binaries(), dirs)
    }
    pub(super) fn spec(self, binary: &Path, cwd: &Path, prompt: String) -> ProcessSpec {
        let (args, input) = match self {
            Self::Claude => (
                [
                    "-p",
                    "--output-format",
                    "json",
                    "--no-session-persistence",
                    "--tools",
                    "",
                    "--strict-mcp-config",
                    "--mcp-config",
                    r#"{"mcpServers":{}}"#,
                    "--disallowedTools",
                    "mcp__*",
                    "--disable-slash-commands",
                ]
                .into_iter()
                .map(String::from)
                .collect(),
                prompt.into_bytes(),
            ),
            Self::Codex => (
                vec![
                    "-a".into(),
                    "never".into(),
                    "exec".into(),
                    "--sandbox".into(),
                    "read-only".into(),
                    "--web-search".into(),
                    "disabled".into(),
                    "--no-subagents".into(),
                    "-c".into(),
                    "mcp_servers={}".into(),
                    "--json".into(),
                    "-".into(),
                ],
                prompt.into_bytes(),
            ),
        };
        ProcessSpec {
            binary: binary.to_path_buf(),
            args,
            cwd: cwd.to_path_buf(),
            input,
        }
    }
}

pub(super) fn resolve_native(binaries: &[&str], dirs: &[PathBuf]) -> Result<PathBuf, RelayError> {
    match crate::tools::resolve_binary(binaries, dirs) {
        crate::tools::ResolveResult::Found(path) => {
            // Resolve relative PATH entries before Command changes cwd.
            let path = path
                .canonicalize()
                .map_err(|_| RelayError::CliUnavailable)?;
            if !path.is_file() {
                return Err(RelayError::CliUnavailable);
            }
            #[cfg(windows)]
            if !path
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
            {
                return Err(RelayError::NativeBinaryRequired);
            }
            Ok(path)
        }
        _ => Err(RelayError::CliUnavailable),
    }
}
