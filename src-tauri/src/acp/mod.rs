use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::{HashSet, VecDeque};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use tauri::{AppHandle, Emitter};

use crate::schedule_mcp::SessionBridge;
use crate::session_history::is_valid_cli_session_id;
#[cfg(windows)]
use crate::sessions::WinJob;
use crate::sessions::{
    ENV_BLOCKLIST, SessionInfo, SessionManager, new_uuid_v4, strip_windows_verbatim,
};
use crate::tools::{is_windows_batch, resolve_direct_command, windows_cmd_executable};

const MAX_MESSAGES: usize = 400;
const MAX_MESSAGE_CHARS: usize = 64 * 1024;
const MAX_TOOL_CALLS: usize = 200;
const MAX_TOOL_DETAIL_CHARS: usize = 8 * 1024;
const MAX_STDERR_CHARS: usize = 500;
const WRITER_QUEUE_CAP: usize = 128;
const MAX_PENDING_PERMISSIONS: usize = 32;
const MAX_PROMPT_IMAGES: usize = 4;
const MAX_IMAGE_BASE64_BYTES: usize = 10 * 1024 * 1024;
const MAX_FILE_SEARCH_SCAN: usize = 2500;
const MAX_FILE_SEARCH_DEPTH: usize = 6;
const MAX_FILE_SEARCH_RESULTS: usize = 25;
static MOBILE_APPROVAL_POLLERS: OnceLock<Mutex<HashSet<String>>> = OnceLock::new();

mod commands;
mod model;
mod policy;
mod process;
mod protocol;
mod search;
mod session;
mod state;
mod writer;

#[cfg(test)]
mod tests;

pub use commands::*;
pub use model::*;
pub use policy::*;
pub(crate) use process::*;
pub(crate) use protocol::*;
pub(crate) use search::search_project_files_in_dir;
pub(crate) use session::{AcpEmitWarningThrottle, AcpSessionHandle, warn_acp_emit_failure};
pub(crate) use state::{AcpState, mobile_permission_options};
pub(crate) use writer::AcpWriter;
