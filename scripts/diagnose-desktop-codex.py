"""Temporary read-only diagnostic for native Codex ConPTY startup.

Only fixed labels, safe exception class names, booleans and counts are written
to stdout. Raw terminal output and request bodies remain in memory.
"""

from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import shutil
import subprocess
import sys
import tempfile
import threading
import time

try:
    import tomllib
except ModuleNotFoundError:
    tomllib = None


OUTPUT_LIMIT = 200_000
ARTIFACT_READ_LIMIT = 256 * 1024
BASELINE_WAIT_SECONDS = 8
STARTUP_SECONDS = 2
DELAYED_STARTUP_SECONDS = 8
PASTE_TO_ENTER_SECONDS = 2
ENTER_SETTLE_SECONDS = 0.2
MODEL_WAIT_SECONDS = 45
PASTE_VARIANTS = {"exact", "registry_env", "registry_path", "registry_profile"}
RAW_CONPTY_VARIANTS = {
    "raw_portable",
    "raw_flags",
    "raw_flag1",
    "raw_flag2",
    "raw_flag4",
    "raw_handles",
    "raw_baseline",
}
RAW_QUICK_VARIANTS = {"raw_flag1", "raw_flag2", "raw_flag4"}
ALL_PASTE_VARIANTS = PASTE_VARIANTS | RAW_CONPTY_VARIANTS
REGISTRY_ENV_FIELDS = (
    "PATH",
    "USERPROFILE",
    "HOME",
    "APPDATA",
    "LOCALAPPDATA",
    "HOMEDRIVE",
    "HOMEPATH",
    "TEMP",
    "TMP",
    "PATHEXT",
    "COMSPEC",
)
ANSI_ESCAPE = re.compile(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07]*(?:\x07|\x1b\\)|.)")
SAFE_PHRASES = {
    "config_load": (
        "error loading config",
        "failed to load config",
        "error parsing",
        "invalid config",
        "unknown field",
        "missing field",
        "invalid type",
        "config.toml",
    ),
    "duplicate_key": (
        "duplicate key",
        "duplicate field",
        "duplicate table",
        "already defined",
        "redefinition",
    ),
    "windows_sandbox": (
        "windows sandbox",
        "sandbox setup",
        "sandbox failed",
        "sandbox error",
        "sandbox unavailable",
        "createprocessasuser",
        "restricted token",
    ),
    "onboarding": (
        "welcome to codex",
        "onboarding",
        "choose how you want",
        "connect your account",
        "model provider",
    ),
    "trust": (
        "trust this folder",
        "trust the folder",
        "trust this project",
        "do you trust",
        "project trust",
    ),
    "login": (
        "please log in",
        "not logged in",
        "login required",
        "sign in",
        "authenticate",
        "unauthorized",
    ),
    "cli_args": (
        "unexpected argument",
        "unrecognized option",
        "unknown option",
        "required arguments",
        "error: the argument",
        "invalid value",
        "conflicts with",
        "usage:",
    ),
    "terminal": (
        "not a tty",
        "not a terminal",
        "terminal does not",
        "conpty",
        "console mode",
        "failed to initialize terminal",
        "no console",
    ),
    "panic": (
        "panicked at",
        "thread 'main' panicked",
        "thread \"main\" panicked",
        "rust backtrace",
    ),
    "network": (
        "connection refused",
        "failed to connect",
        "error sending request",
        "dns error",
        "timed out",
        "connection reset",
        "network error",
    ),
    "process_launch": (
        "failed to spawn",
        "program not found",
        "cannot find the file",
        "no such file or directory",
    ),
    "permission": (
        "access is denied",
        "permission denied",
        "os error 5",
    ),
}


def safe_exception(error):
    name = type(error).__name__
    if re.fullmatch(r"[A-Za-z_][A-Za-z0-9_]*", name or ""):
        return name
    return "exception"


def safe_labels(text):
    cleaned = ANSI_ESCAPE.sub("", text).lower()
    labels = [
        label
        for label, phrases in SAFE_PHRASES.items()
        if any(phrase in cleaned for phrase in phrases)
    ]
    return sorted(set(labels))


class LoopbackFixture(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        return

    def request_path(self):
        return self.path.split("?", 1)[0]

    def note_mcp_request(self):
        if self.request_path() == "/mcp":
            self.server.mcp_request_seen = True
            return True
        return False

    def do_GET(self):
        self.note_mcp_request()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", "2")
        self.end_headers()
        self.wfile.write(b"{}")

    def do_POST_MCP(self):
        length = int(self.headers.get("Content-Length", "0"))
        payload = {}
        if 0 < length <= 65536:
            try:
                payload = json.loads(self.rfile.read(length))
            except (TypeError, ValueError):
                payload = {}
        method = payload.get("method") if isinstance(payload, dict) else None
        request_id = payload.get("id") if isinstance(payload, dict) else None
        if not isinstance(method, str) or request_id is None:
            self.send_response(202)
            self.send_header("Content-Length", "0")
            self.end_headers()
            return
        if method == "initialize":
            result = {
                "protocolVersion": "2024-11-05",
                "capabilities": {"tools": {"listChanged": False}},
                "serverInfo": {"name": "agentterm-scheduler", "version": "0"},
            }
        elif method == "tools/list":
            result = {"tools": []}
        else:
            result = {}
        body = json.dumps({"jsonrpc": "2.0", "id": request_id, "result": result}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def do_DELETE(self):
        self.note_mcp_request()
        self.send_response(200)
        self.end_headers()

    def do_POST(self):
        path = self.request_path()
        if path == "/mcp":
            self.note_mcp_request()
            self.do_POST_MCP()
            return
        if path != "/v1/responses":
            self.send_error(404)
            return
        self.server.request_seen = True
        length = int(self.headers.get("Content-Length", "0"))
        if 0 < length <= 2_000_000:
            self.rfile.read(length)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        events = [
            {"type": "response.created", "response": {"id": "resp-diagnostic"}},
            {
                "type": "response.output_item.done",
                "item": {
                    "id": "msg-diagnostic",
                    "type": "message",
                    "role": "assistant",
                    "content": [{"type": "output_text", "text": "diagnostic-ok"}],
                },
            },
            {
                "type": "response.completed",
                "response": {
                    "id": "resp-diagnostic",
                    "usage": {"input_tokens": 1, "output_tokens": 1, "total_tokens": 2},
                },
            },
        ]
        try:
            for event in events:
                self.wfile.write(
                    f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode()
                )
            self.wfile.flush()
        except ConnectionError:
            pass


class LoopbackServer(ThreadingHTTPServer):
    daemon_threads = True

    def __init__(self, address, handler):
        super().__init__(address, handler)
        self.request_seen = False
        self.mcp_request_seen = False


def project_paths(project):
    path = str(project)
    if path.startswith("\\\\?\\UNC\\"):
        path = "\\\\" + path[len("\\\\?\\UNC\\"):]
    elif path.startswith("\\\\?\\"):
        path = path[len("\\\\?\\"):]
    return path, "\\\\?\\" + path


def build_config_text(project, port, variant):
    normal_path, verbatim_path = project_paths(project)
    if variant in ALL_PASTE_VARIANTS or variant == "no_scheduler":
        project_keys = [normal_path, verbatim_path]
    elif variant == "single_trust":
        project_keys = [normal_path]
    else:
        project_keys = []
    approval = "never" if variant == "app_server_basis" else "on-request"
    sandbox = "read-only" if variant == "app_server_basis" else "workspace-write"
    lines = [
        'model = "agentterm-probe"',
        'model_provider = "agentterm_fixture"',
        f'approval_policy = "{approval}"',
        f'sandbox_mode = "{sandbox}"',
        'web_search = "disabled"',
        "check_for_update_on_startup = false",
        f'chatgpt_base_url = "http://127.0.0.1:{port}"',
        "",
        "[features]",
        "plugins = false",
        "apps = false",
    ]
    if variant == "no_daemon":
        lines.append("daemon_auto_start = false")
    lines.extend([
        "",
        "[model_providers.agentterm_fixture]",
        'name = "AgentTerm loopback fixture"',
        f'base_url = "http://127.0.0.1:{port}/v1"',
        'wire_api = "responses"',
        "requires_openai_auth = false",
        "request_max_retries = 0",
        "stream_max_retries = 0",
    ])
    for key in project_keys:
        lines.extend(["", f"[projects.{json.dumps(key)}]", 'trust_level = "trusted"'])
    return "\n".join(lines) + "\n", len(project_keys)


def build_args(codex_binary, variant, port):
    if variant == "app_server_basis":
        args = [codex_binary, "--sandbox", "read-only", "--ask-for-approval", "never"]
    else:
        args = [codex_binary, "--sandbox", "workspace-write", "--ask-for-approval", "on-request"]
    if variant != "no_scheduler" and variant != "app_server_basis":
        scheduler_url = json.dumps(f"http://127.0.0.1:{port}/mcp")
        args.extend([
            "-c",
            f"mcp_servers.agentterm_scheduler.url={scheduler_url}",
            "-c",
            'mcp_servers.agentterm_scheduler.bearer_token_env_var="AGENTTERM_SCHEDULE_TOKEN"',
        ])
    return args


def clean_environment(home, codex_home, codex_binary):
    blocked = {
        "PORT", "ELECTRON_RENDERER_PORT", "ELECTRON_RUN_AS_NODE", "TMUX", "TMUX_PANE",
        "STY", "WINDOW", "ZELLIJ", "ZELLIJ_SESSION_NAME", "ZELLIJ_PANE_ID",
    }
    override_keys = {
        "HOME", "USERPROFILE", "CODEX_HOME", "NO_PROXY", "HTTP_PROXY", "HTTPS_PROXY",
        "ALL_PROXY", "TERM", "COLORTERM", "PYTHONUTF8", "PYTHONIOENCODING", "LANG",
        "LC_ALL", "AGENTTERM_SCHEDULE_TOKEN", "PATH",
        "CODEX_APP_SERVER_DISABLE_MANAGED_CONFIG",
    }
    env = {
        key: value
        for key, value in os.environ.items()
        if not key.upper().startswith(("ANTHROPIC_", "CLAUDE_CODE_", "OPENAI_", "CODEX_"))
        and key.upper() not in blocked
        and key.upper() not in override_keys
        and key.upper() not in ("CLAUDECODE", "CI", "WEBVIEW2_USER_DATA_FOLDER")
    }
    proxy = "http://127.0.0.1:9"
    env.update({
        "HOME": str(home),
        "USERPROFILE": str(home),
        "CODEX_HOME": str(codex_home),
        "CODEX_APP_SERVER_DISABLE_MANAGED_CONFIG": "1",
        "NO_PROXY": "127.0.0.1,localhost",
        "no_proxy": "127.0.0.1,localhost",
        "HTTP_PROXY": proxy,
        "HTTPS_PROXY": proxy,
        "ALL_PROXY": proxy,
        "http_proxy": proxy,
        "https_proxy": proxy,
        "all_proxy": proxy,
        "TERM": "xterm-256color",
        "COLORTERM": "truecolor",
        "PYTHONUTF8": "1",
        "PYTHONIOENCODING": "utf-8",
        "LANG": "C.UTF-8",
        "LC_ALL": "C.UTF-8",
        "AGENTTERM_SCHEDULE_TOKEN": "fixture-schedule-token",
        "PATH": os.pathsep.join([str(Path(codex_binary).parent), os.environ.get("PATH", "")]),
    })
    return env


def environment_key(environment, name):
    target = name.upper()
    return next((key for key in environment if key.upper() == target), None)


def environment_value(environment, name):
    key = environment_key(environment, name)
    return None if key is None else environment.get(key)


def remove_environment_key(environment, name):
    key = environment_key(environment, name)
    if key is not None:
        environment.pop(key, None)


def expand_registry_value(value):
    if not isinstance(value, str):
        return None
    import ctypes
    from ctypes import wintypes

    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    kernel32.ExpandEnvironmentStringsW.argtypes = [
        wintypes.LPCWSTR,
        wintypes.LPWSTR,
        wintypes.DWORD,
    ]
    kernel32.ExpandEnvironmentStringsW.restype = wintypes.DWORD
    required = kernel32.ExpandEnvironmentStringsW(value, None, 0)
    if required == 0:
        return value
    buffer = ctypes.create_unicode_buffer(required)
    written = kernel32.ExpandEnvironmentStringsW(value, buffer, required)
    if written == 0 or written > required:
        return value
    return buffer.value


def registry_environment(base_env):
    import winreg

    environment = dict(base_env)
    sources = (
        (
            winreg.HKEY_LOCAL_MACHINE,
            r"SYSTEM\CurrentControlSet\Control\Session Manager\Environment",
            False,
        ),
        (winreg.HKEY_CURRENT_USER, "Environment", True),
    )
    for hive, subkey, merge_path in sources:
        try:
            with winreg.OpenKey(hive, subkey) as key:
                index = 0
                while True:
                    try:
                        name, raw_value, _value_type = winreg.EnumValue(key, index)
                    except OSError:
                        break
                    index += 1
                    if not isinstance(name, str):
                        continue
                    if not merge_path and name.upper() == "USERNAME":
                        continue
                    value = expand_registry_value(raw_value)
                    if value is None:
                        continue
                    if merge_path and name.upper() == "PATH":
                        existing = environment_value(environment, "PATH")
                        if existing is not None:
                            value = existing + ";" + value
                    remove_environment_key(environment, name)
                    environment[name] = value
        except OSError:
            continue
    return environment


def portable_pty_environment(base_env, variant):
    if variant not in {"registry_env", "registry_path", "registry_profile"}:
        return dict(base_env)
    registry = registry_environment(base_env)
    if variant == "registry_env":
        environment = registry
    elif variant == "registry_path":
        environment = dict(base_env)
        registry_path = environment_value(registry, "PATH")
        if registry_path is not None:
            remove_environment_key(environment, "PATH")
            environment["PATH"] = registry_path
    else:
        environment = dict(base_env)
        for name in ("USERPROFILE", "APPDATA", "LOCALAPPDATA", "HOMEDRIVE", "HOMEPATH"):
            value = environment_value(registry, name)
            if value is not None:
                remove_environment_key(environment, name)
                environment[name] = value
    for name in (
        "PORT",
        "ELECTRON_RENDERER_PORT",
        "ELECTRON_RUN_AS_NODE",
        "TMUX",
        "TMUX_PANE",
        "STY",
        "WINDOW",
        "ZELLIJ",
        "ZELLIJ_SESSION_NAME",
        "ZELLIJ_PANE_ID",
    ):
        remove_environment_key(environment, name)
    for key, value in base_env.items():
        if key.upper() in {
            "TERM",
            "COLORTERM",
            "PYTHONUTF8",
            "PYTHONIOENCODING",
            "LANG",
            "LC_ALL",
        }:
            environment[key] = value
    environment["AGENTTERM_SCHEDULE_TOKEN"] = base_env["AGENTTERM_SCHEDULE_TOKEN"]
    return environment


def environment_delta(base_env, environment, codex_binary):
    changed = [
        name
        for name in REGISTRY_ENV_FIELDS
        if environment_value(base_env, name) != environment_value(environment, name)
    ]
    codex_directory = str(Path(codex_binary).parent).casefold()
    child_paths = [
        item.casefold()
        for item in (environment_value(environment, "PATH") or "").split(os.pathsep)
        if item
    ]
    return {
        "registry_overridden": changed,
        "codex_dir_on_child_path": codex_directory in child_paths,
        "userprofile_matches_home": (
            environment_value(environment, "USERPROFILE")
            == environment_value(base_env, "USERPROFILE")
        ),
        "codex_home_preserved": (
            environment_value(environment, "CODEX_HOME")
            == environment_value(base_env, "CODEX_HOME")
        ),
    }


def quote_windows_path(path):
    normalized = path.rstrip("\\")
    if not normalized or re.fullmatch(r"[A-Za-z]:", normalized):
        normalized += "\\"
    if any(marker in normalized for marker in ("$", "`", "%")) and "'" not in normalized:
        return "'" + normalized + "'"
    escaped = []
    backslashes = 0
    for character in normalized:
        if character == "\\":
            backslashes += 1
            continue
        if character == '"':
            escaped.append("\\" * (backslashes * 2 + 1) + '"')
        else:
            escaped.append("\\" * backslashes + character)
        backslashes = 0
    escaped.append("\\" * (backslashes * 2))
    return '"' + "".join(escaped) + '"'


def terminal_reference_payload(project):
    reference, _ = project_paths(project / "codex-first.md")
    return " " + quote_windows_path(reference) + " "


def read_artifact_preview(path):
    try:
        with path.open("rb") as handle:
            return handle.read(ARTIFACT_READ_LIMIT).decode("utf-8", errors="ignore")
    except OSError:
        return ""


def artifact_summary(codex_home):
    logs = sorted(codex_home.rglob("logs_*.sqlite"))
    tui_logs = sorted(codex_home.rglob("codex-tui.log"))
    session_root = codex_home / "sessions"
    sessions = sorted(session_root.rglob("*.jsonl")) if session_root.is_dir() else []
    previews = [read_artifact_preview(path) for path in (logs[:4] + tui_logs[:4])]
    return {
        "session_file": bool(sessions),
        "session_file_count": len(sessions),
        "logs_sqlite": bool(logs),
        "logs_sqlite_count": len(logs),
        "codex_tui_log": bool(tui_logs),
        "codex_tui_log_count": len(tui_logs),
        "artifact_labels": safe_labels("\n".join(previews)),
    }


def run_conpty(codex_binary, args, project, env, variant, server):
    result = {
        "launched": False,
        "action": "paste" if variant in PASTE_VARIANTS else "wait",
        "startup_wait_seconds": (
            DELAYED_STARTUP_SECONDS if variant == "exact_delayed"
            else STARTUP_SECONDS if variant in PASTE_VARIANTS
            else BASELINE_WAIT_SECONDS
        ),
        "alive_before_paste": None,
        "alive_after_paste": None,
        "alive_after_enter": None,
        "alive_after_model_wait": None,
        "alive_after_wait": None,
        "bracketed_paste": None,
        "paste_sent": False,
        "enter_sent": False,
        "exited": False,
        "natural_exit": False,
        "terminated_by_diagnostic": False,
        "model_request_before_enter": False,
        "model_request_after_enter": False,
        "exit_code": None,
        "output_bytes": 0,
        "labels": [],
        "exception": None,
    }
    try:
        from winpty import Backend, PtyProcess
    except Exception as error:
        result["exception"] = safe_exception(error)
        return result

    chunks = []
    total = 0
    chunk_lock = threading.Lock()
    reader_error = []
    process = None
    reader = None

    def current_output():
        with chunk_lock:
            return "".join(chunks)

    def is_alive():
        if process is None:
            return False
        try:
            return bool(process.isalive())
        except Exception:
            return False

    def wait_alive(seconds):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if not is_alive():
                return False
            time.sleep(0.1)
        return is_alive()

    def wait_model_or_exit(seconds):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if server_flag("request_seen"):
                return is_alive()
            if not is_alive():
                return False
            time.sleep(0.1)
        return is_alive()

    def read_exit_code():
        if process is None:
            return None
        try:
            status = process.exitstatus
        except Exception:
            return None
        return status if isinstance(status, int) and not isinstance(status, bool) else None

    def server_flag(name):
        try:
            return bool(getattr(server, name))
        except Exception:
            return False

    try:
        # PyWinpty Backend.ConPTY == 0; do not inherit an accidental WinPTY fallback.
        os.environ["PYWINPTY_BACKEND"] = str(Backend.ConPTY)
        process = PtyProcess.spawn(
            args,
            cwd=str(project),
            env={str(key): str(value) for key, value in env.items()},
            dimensions=(30, 100),
            backend=Backend.ConPTY,
        )
        result["launched"] = True

        def drain():
            nonlocal total
            while True:
                try:
                    chunk = process.read(4096)
                except (EOFError, OSError):
                    break
                except Exception as error:
                    reader_error.append(safe_exception(error))
                    break
                if not chunk:
                    break
                with chunk_lock:
                    if total < OUTPUT_LIMIT:
                        remaining = OUTPUT_LIMIT - total
                        chunks.append(chunk[:remaining])
                        total += min(len(chunk), remaining)

        reader = threading.Thread(target=drain, daemon=True)
        reader.start()

        if variant in PASTE_VARIANTS:
            startup_wait = (
                DELAYED_STARTUP_SECONDS if variant == "exact_delayed" else STARTUP_SECONDS
            )
            result["alive_before_paste"] = wait_alive(startup_wait)
            if result["alive_before_paste"]:
                bracketed = "\x1b[?2004h" in current_output()
                result["bracketed_paste"] = bracketed
                payload = terminal_reference_payload(project)
                if bracketed:
                    payload = "\x1b[200~" + payload + "\x1b[201~"
                process.write(payload)
                result["paste_sent"] = True
                result["alive_after_paste"] = wait_alive(PASTE_TO_ENTER_SECONDS)
                result["model_request_before_enter"] = server_flag("request_seen")
                if result["alive_after_paste"]:
                    process.write("\r")
                    result["enter_sent"] = True
                    result["alive_after_enter"] = wait_alive(ENTER_SETTLE_SECONDS)
                    if result["alive_after_enter"]:
                        result["alive_after_model_wait"] = wait_model_or_exit(MODEL_WAIT_SECONDS)
                    else:
                        result["alive_after_model_wait"] = False
                else:
                    result["alive_after_enter"] = False
                    result["alive_after_model_wait"] = False
            else:
                result["alive_after_paste"] = False
                result["alive_after_enter"] = False
                result["alive_after_model_wait"] = False
            result["model_request_after_enter"] = server_flag("request_seen")
            result["alive_after_wait"] = result["alive_after_model_wait"]
        else:
            alive_after_wait = wait_alive(BASELINE_WAIT_SECONDS)
            result["alive_after_wait"] = alive_after_wait
            result["alive_after_model_wait"] = alive_after_wait
    except Exception as error:
        result["exception"] = safe_exception(error)
    finally:
        if process is not None:
            natural_alive = is_alive()
            result["exited"] = not natural_alive
            result["natural_exit"] = not natural_alive
            if natural_alive:
                result["terminated_by_diagnostic"] = True
                try:
                    process.terminate(force=True)
                except Exception:
                    pass
                deadline = time.monotonic() + 2
                while time.monotonic() < deadline and is_alive():
                    time.sleep(0.05)
            result["exit_code"] = read_exit_code()
            if reader is not None:
                reader.join(timeout=1.0)
            try:
                process.close(force=True)
            except Exception:
                pass
        elif reader is not None:
            reader.join(timeout=1.0)

        text = current_output()
        result["output_bytes"] = len(text.encode("utf-8", errors="replace"))
        result["labels"] = safe_labels(text)
        if result["exception"] is None and reader_error:
            result["exception"] = reader_error[0]
    return result


def run_raw_conpty(codex_binary, args, project, env, variant, server):
    import ctypes
    from ctypes import wintypes

    result = {
        "launched": False,
        "action": "paste",
        "startup_wait_seconds": STARTUP_SECONDS,
        "alive_before_paste": None,
        "alive_after_paste": None,
        "alive_after_enter": None,
        "alive_after_model_wait": None,
        "alive_after_wait": None,
        "bracketed_paste": None,
        "paste_sent": False,
        "enter_sent": False,
        "exited": False,
        "natural_exit": False,
        "terminated_by_diagnostic": False,
        "model_request_before_enter": False,
        "model_request_after_enter": False,
        "exit_code": None,
        "output_bytes": 0,
        "labels": [],
        "exception": None,
        "win_error": None,
        "dsr_responded": False,
    }
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    INVALID_HANDLE_VALUE = wintypes.HANDLE(-1).value
    STARTF_USESTDHANDLES = 0x00000100
    EXTENDED_STARTUPINFO_PRESENT = 0x00080000
    CREATE_UNICODE_ENVIRONMENT = 0x00000400
    PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE = 0x00020016
    WAIT_OBJECT_0 = 0
    WAIT_TIMEOUT = 0x00000102

    class COORD(ctypes.Structure):
        _fields_ = [("X", ctypes.c_short), ("Y", ctypes.c_short)]

    class SECURITY_ATTRIBUTES(ctypes.Structure):
        _fields_ = [
            ("nLength", wintypes.DWORD),
            ("lpSecurityDescriptor", ctypes.c_void_p),
            ("bInheritHandle", wintypes.BOOL),
        ]

    class STARTUPINFOW(ctypes.Structure):
        _fields_ = [
            ("cb", wintypes.DWORD),
            ("lpReserved", wintypes.LPWSTR),
            ("lpDesktop", wintypes.LPWSTR),
            ("lpTitle", wintypes.LPWSTR),
            ("dwX", wintypes.DWORD),
            ("dwY", wintypes.DWORD),
            ("dwXSize", wintypes.DWORD),
            ("dwYSize", wintypes.DWORD),
            ("dwXCountChars", wintypes.DWORD),
            ("dwYCountChars", wintypes.DWORD),
            ("dwFillAttribute", wintypes.DWORD),
            ("dwFlags", wintypes.DWORD),
            ("wShowWindow", wintypes.WORD),
            ("cbReserved2", wintypes.WORD),
            ("lpReserved2", ctypes.c_void_p),
            ("hStdInput", wintypes.HANDLE),
            ("hStdOutput", wintypes.HANDLE),
            ("hStdError", wintypes.HANDLE),
        ]

    class STARTUPINFOEXW(ctypes.Structure):
        _fields_ = [
            ("StartupInfo", STARTUPINFOW),
            ("lpAttributeList", ctypes.c_void_p),
        ]

    class PROCESS_INFORMATION(ctypes.Structure):
        _fields_ = [
            ("hProcess", wintypes.HANDLE),
            ("hThread", wintypes.HANDLE),
            ("dwProcessId", wintypes.DWORD),
            ("dwThreadId", wintypes.DWORD),
        ]

    kernel32.CreatePipe.argtypes = [
        ctypes.POINTER(wintypes.HANDLE),
        ctypes.POINTER(wintypes.HANDLE),
        ctypes.POINTER(SECURITY_ATTRIBUTES),
        wintypes.DWORD,
    ]
    kernel32.CreatePipe.restype = wintypes.BOOL
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel32.CloseHandle.restype = wintypes.BOOL
    kernel32.CreatePseudoConsole.argtypes = [
        COORD,
        wintypes.HANDLE,
        wintypes.HANDLE,
        wintypes.DWORD,
        ctypes.POINTER(ctypes.c_void_p),
    ]
    kernel32.CreatePseudoConsole.restype = ctypes.c_long
    kernel32.ClosePseudoConsole.argtypes = [ctypes.c_void_p]
    kernel32.ClosePseudoConsole.restype = None
    kernel32.InitializeProcThreadAttributeList.argtypes = [
        ctypes.c_void_p,
        wintypes.DWORD,
        wintypes.DWORD,
        ctypes.POINTER(ctypes.c_size_t),
    ]
    kernel32.InitializeProcThreadAttributeList.restype = wintypes.BOOL
    kernel32.UpdateProcThreadAttribute.argtypes = [
        ctypes.c_void_p,
        wintypes.DWORD,
        ctypes.c_size_t,
        ctypes.c_void_p,
        ctypes.c_size_t,
        ctypes.c_void_p,
        ctypes.c_void_p,
    ]
    kernel32.UpdateProcThreadAttribute.restype = wintypes.BOOL
    kernel32.DeleteProcThreadAttributeList.argtypes = [ctypes.c_void_p]
    kernel32.DeleteProcThreadAttributeList.restype = None
    kernel32.CreateProcessW.argtypes = [
        wintypes.LPCWSTR,
        wintypes.LPWSTR,
        ctypes.c_void_p,
        ctypes.c_void_p,
        wintypes.BOOL,
        wintypes.DWORD,
        ctypes.c_void_p,
        wintypes.LPCWSTR,
        ctypes.POINTER(STARTUPINFOEXW),
        ctypes.POINTER(PROCESS_INFORMATION),
    ]
    kernel32.CreateProcessW.restype = wintypes.BOOL
    kernel32.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
    kernel32.WaitForSingleObject.restype = wintypes.DWORD
    kernel32.GetExitCodeProcess.argtypes = [
        wintypes.HANDLE,
        ctypes.POINTER(wintypes.DWORD),
    ]
    kernel32.GetExitCodeProcess.restype = wintypes.BOOL
    kernel32.TerminateProcess.argtypes = [wintypes.HANDLE, wintypes.UINT]
    kernel32.TerminateProcess.restype = wintypes.BOOL
    kernel32.ReadFile.argtypes = [
        wintypes.HANDLE,
        ctypes.c_void_p,
        wintypes.DWORD,
        ctypes.POINTER(wintypes.DWORD),
        ctypes.c_void_p,
    ]
    kernel32.ReadFile.restype = wintypes.BOOL
    kernel32.WriteFile.argtypes = [
        wintypes.HANDLE,
        ctypes.c_void_p,
        wintypes.DWORD,
        ctypes.POINTER(wintypes.DWORD),
        ctypes.c_void_p,
    ]
    kernel32.WriteFile.restype = wintypes.BOOL

    def close_handle(handle):
        if handle:
            try:
                kernel32.CloseHandle(handle)
            except Exception:
                pass

    def win_error():
        return ctypes.get_last_error() or None

    def process_alive(process_handle):
        if not process_handle:
            return False
        wait = kernel32.WaitForSingleObject(process_handle, 0)
        return wait == WAIT_TIMEOUT

    def wait_alive(process_handle, seconds):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if not process_alive(process_handle):
                return False
            time.sleep(0.1)
        return process_alive(process_handle)

    def wait_model_or_exit(process_handle, seconds):
        deadline = time.monotonic() + seconds
        while time.monotonic() < deadline:
            if server_flag("request_seen"):
                return process_alive(process_handle)
            if not process_alive(process_handle):
                return False
            time.sleep(0.1)
        return process_alive(process_handle)

    process_information = PROCESS_INFORMATION()
    process_handle = None
    attribute_buffer = None
    pseudo_console = ctypes.c_void_p()
    pseudo_console_created = False
    input_read = wintypes.HANDLE()
    input_write = wintypes.HANDLE()
    output_read = wintypes.HANDLE()
    output_write = wintypes.HANDLE()
    attribute_initialized = False
    reader = None
    chunks = []
    chunk_lock = threading.Lock()
    total = 0

    def current_output():
        with chunk_lock:
            return b"".join(chunks)

    def server_flag(name):
        try:
            return bool(getattr(server, name))
        except Exception:
            return False

    try:
        security = SECURITY_ATTRIBUTES(
            ctypes.sizeof(SECURITY_ATTRIBUTES),
            None,
            0,
        )
        if not kernel32.CreatePipe(
            ctypes.byref(input_read),
            ctypes.byref(input_write),
            ctypes.byref(security),
            0,
        ):
            result["win_error"] = win_error()
            raise OSError("CreatePipe")
        if not kernel32.CreatePipe(
            ctypes.byref(output_read),
            ctypes.byref(output_write),
            ctypes.byref(security),
            0,
        ):
            result["win_error"] = win_error()
            raise OSError("CreatePipe")
        flag_by_variant = {
            "raw_flag1": 1,
            "raw_flag2": 2,
            "raw_flag4": 4,
            "raw_handles": 0,
            "raw_baseline": 0,
        }
        flags = flag_by_variant.get(variant, 7)
        pseudo_console_result = kernel32.CreatePseudoConsole(
            COORD(100, 30),
            input_read,
            output_write,
            flags,
            ctypes.byref(pseudo_console),
        )
        if pseudo_console_result != 0:
            result["win_error"] = pseudo_console_result & 0xFFFFFFFF
            raise OSError("CreatePseudoConsole")
        pseudo_console_created = True
        close_handle(input_read)
        input_read = wintypes.HANDLE()
        close_handle(output_write)
        output_write = wintypes.HANDLE()

        attribute_size = ctypes.c_size_t(0)
        kernel32.InitializeProcThreadAttributeList(
            None,
            1,
            0,
            ctypes.byref(attribute_size),
        )
        attribute_buffer = ctypes.create_string_buffer(attribute_size.value)
        if not kernel32.InitializeProcThreadAttributeList(
            attribute_buffer,
            1,
            0,
            ctypes.byref(attribute_size),
        ):
            result["win_error"] = win_error()
            raise OSError("InitializeProcThreadAttributeList")
        attribute_initialized = True
        if not kernel32.UpdateProcThreadAttribute(
            attribute_buffer,
            0,
            PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE,
            pseudo_console.value,
            ctypes.sizeof(ctypes.c_void_p),
            None,
            None,
        ):
            result["win_error"] = win_error()
            raise OSError("UpdateProcThreadAttribute")

        startup = STARTUPINFOEXW()
        startup.StartupInfo.cb = ctypes.sizeof(STARTUPINFOEXW)
        startup.StartupInfo.dwFlags = STARTF_USESTDHANDLES
        if variant in {"raw_handles", "raw_portable"}:
            startup.StartupInfo.hStdInput = INVALID_HANDLE_VALUE
            startup.StartupInfo.hStdOutput = INVALID_HANDLE_VALUE
            startup.StartupInfo.hStdError = INVALID_HANDLE_VALUE
        startup.lpAttributeList = ctypes.cast(attribute_buffer, ctypes.c_void_p)

        executable = str(codex_binary)
        command_line = subprocess.list2cmdline(args)
        command_buffer = ctypes.create_unicode_buffer(command_line)
        application_buffer = ctypes.create_unicode_buffer(executable)
        cwd_buffer = ctypes.create_unicode_buffer(str(project))
        environment_parts = [
            f"{key}={value}"
            for key, value in env.items()
            if "=" not in key and "\0" not in key and "\0" not in value
        ]
        environment_parts.sort(key=lambda item: item.split("=", 1)[0].casefold())
        environment_text = "\0".join(environment_parts) + "\0\0"
        environment_buffer = ctypes.create_unicode_buffer(environment_text)

        application_name = application_buffer if variant == "raw_portable" else None
        if not kernel32.CreateProcessW(
            application_name,
            command_buffer,
            None,
            None,
            False,
            EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
            environment_buffer,
            cwd_buffer,
            ctypes.byref(startup),
            ctypes.byref(process_information),
        ):
            result["win_error"] = win_error()
            raise OSError("CreateProcessW")
        result["launched"] = True
        process_handle = process_information.hProcess
        process_information.hProcess = wintypes.HANDLE()
        close_handle(process_information.hThread)
        process_information.hThread = wintypes.HANDLE()

        def drain():
            nonlocal total
            buffer = ctypes.create_string_buffer(4096)
            bytes_read = wintypes.DWORD()
            while True:
                if not kernel32.ReadFile(
                    output_read,
                    buffer,
                    4096,
                    ctypes.byref(bytes_read),
                    None,
                ):
                    break
                if bytes_read.value == 0:
                    break
                data = buffer.raw[: bytes_read.value]
                with chunk_lock:
                    if total < OUTPUT_LIMIT:
                        remaining = OUTPUT_LIMIT - total
                        chunks.append(data[:remaining])
                        total += min(len(data), remaining)

        reader = threading.Thread(target=drain, daemon=True)
        reader.start()

        result["alive_before_paste"] = wait_alive(process_handle, STARTUP_SECONDS)
        deadline = time.monotonic() + 2
        while time.monotonic() < deadline:
            if b"\x1b[6n" in current_output() or b"\x1b[?2004h" in current_output():
                break
            time.sleep(0.05)
        bracketed = (
            b"\x1b[?2004h" in current_output()
            if result["alive_before_paste"]
            else None
        )
        dsr_responded = False
        if result["alive_before_paste"] and b"\x1b[6n" in current_output():
            written = wintypes.DWORD()
            dsr_reply = b"\x1b[1;1R"
            kernel32.WriteFile(
                input_write,
                dsr_reply,
                len(dsr_reply),
                ctypes.byref(written),
                None,
            )
            dsr_responded = written.value == len(dsr_reply)
            time.sleep(0.2)
            bracketed = b"\x1b[?2004h" in current_output()
        result["dsr_responded"] = dsr_responded
        if result["alive_before_paste"]:
            result["bracketed_paste"] = bracketed
        if (
            result["alive_before_paste"]
            and not bracketed
            and variant in RAW_QUICK_VARIANTS
        ):
            result["alive_after_wait"] = wait_alive(process_handle, 5)
            result["alive_after_model_wait"] = result["alive_after_wait"]
        elif result["alive_before_paste"]:
            payload = terminal_reference_payload(project)
            if bracketed:
                payload = "\x1b[200~" + payload + "\x1b[201~"
            payload_bytes = payload.encode("utf-8")
            written = wintypes.DWORD()
            kernel32.WriteFile(
                input_write,
                payload_bytes,
                len(payload_bytes),
                ctypes.byref(written),
                None,
            )
            result["paste_sent"] = written.value == len(payload_bytes)
            result["alive_after_paste"] = wait_alive(
                process_handle, PASTE_TO_ENTER_SECONDS
            )
            result["model_request_before_enter"] = server_flag("request_seen")
            if result["alive_after_paste"]:
                enter_bytes = b"\r"
                kernel32.WriteFile(
                    input_write,
                    enter_bytes,
                    len(enter_bytes),
                    ctypes.byref(written),
                    None,
                )
                result["enter_sent"] = True
                result["alive_after_enter"] = wait_alive(
                    process_handle, ENTER_SETTLE_SECONDS
                )
                if result["alive_after_enter"]:
                    result["alive_after_model_wait"] = wait_model_or_exit(
                        process_handle, MODEL_WAIT_SECONDS
                    )
                else:
                    result["alive_after_model_wait"] = False
            else:
                result["alive_after_enter"] = False
                result["alive_after_model_wait"] = False
        else:
            result["alive_after_paste"] = False
            result["alive_after_enter"] = False
            result["alive_after_model_wait"] = False
        result["model_request_after_enter"] = server_flag("request_seen")
        result["alive_after_wait"] = result["alive_after_model_wait"]
    except Exception as error:
        result["exception"] = type(error).__name__
    finally:
        was_alive = False
        if process_handle:
            was_alive = process_alive(process_handle)
            result["exited"] = not was_alive
            result["natural_exit"] = not was_alive
            if was_alive:
                result["terminated_by_diagnostic"] = True
                kernel32.TerminateProcess(process_handle, 2)
                kernel32.WaitForSingleObject(process_handle, 2000)
            exit_code = wintypes.DWORD()
            if kernel32.GetExitCodeProcess(process_handle, ctypes.byref(exit_code)):
                result["exit_code"] = int(exit_code.value)
            close_handle(process_handle)
            process_handle = None
        close_handle(input_write)
        close_handle(input_read)
        close_handle(output_write)
        if reader is not None and not was_alive:
            reader.join(timeout=1.0)
        if pseudo_console_created:
            kernel32.ClosePseudoConsole(pseudo_console)
        if reader is not None and was_alive:
            reader.join(timeout=1.0)
        if attribute_initialized:
            kernel32.DeleteProcThreadAttributeList(attribute_buffer)
        close_handle(output_read)
        raw_output = current_output()
        text = raw_output.decode("utf-8", errors="replace")
        result["output_bytes"] = len(raw_output)
        result["labels"] = safe_labels(text)
    return result


def run_variant(codex_binary, variant):
    with tempfile.TemporaryDirectory(
        prefix=f"at-codex-diag-{variant}-", dir=os.environ.get("RUNNER_TEMP")
    ) as temporary:
        root = Path(temporary).resolve()
        home, codex_home, project = (root / name for name in ("home", "codex", "project"))
        for path in (home, codex_home, project):
            path.mkdir()
        (project / "codex-first.md").write_text("# diagnostic\n", encoding="utf-8")
        with LoopbackServer(("127.0.0.1", 0), LoopbackFixture) as server:
            server_thread = threading.Thread(target=server.serve_forever, daemon=True)
            server_thread.start()
            try:
                config_text, trust_key_count = build_config_text(project, server.server_port, variant)
                (codex_home / "config.toml").write_text(config_text, encoding="utf-8")
                if tomllib is None:
                    config_parse_ok = None
                else:
                    try:
                        tomllib.loads(config_text)
                        config_parse_ok = True
                    except Exception:
                        config_parse_ok = False
                base_env = clean_environment(home, codex_home, codex_binary)
                env = portable_pty_environment(base_env, variant)
                args = build_args(codex_binary, variant, server.server_port)
                if variant in RAW_CONPTY_VARIANTS:
                    result = run_raw_conpty(
                        codex_binary, args, project, env, variant, server
                    )
                else:
                    result = run_conpty(
                        codex_binary, args, project, env, variant, server
                    )
                artifact = artifact_summary(codex_home)
                result.update({
                    "diagnostic": "conpty",
                    "variant": variant,
                    "config_parse_ok": config_parse_ok,
                    "trust_key_count": trust_key_count,
                    "scheduler_args": variant not in ("no_scheduler", "app_server_basis"),
                    "daemon_auto_start_disabled": variant == "no_daemon",
                    "model_request_seen": bool(server.request_seen),
                    "mcp_request_seen": bool(server.mcp_request_seen),
                })
                result.update(environment_delta(base_env, env, codex_binary))
                result.update(artifact)
                return result
            finally:
                server.shutdown()
                server_thread.join(timeout=2.0)


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    if os.name != "nt":
        print(json.dumps({"diagnostic": "setup", "error": "windows_required"}, sort_keys=True))
        return 1
    codex = shutil.which("codex")
    if not codex:
        print(json.dumps({"diagnostic": "setup", "error": "codex_missing"}, sort_keys=True))
        return 1
    variants = (
        "raw_portable",
        "raw_flags",
        "raw_flag1",
        "raw_flag2",
        "raw_flag4",
        "raw_handles",
        "raw_baseline",
    )
    for variant in variants:
        try:
            result = run_variant(codex, variant)
        except Exception as error:
            result = {
                "diagnostic": "conpty",
                "variant": variant,
                "exception": safe_exception(error),
            }
        print(json.dumps(result, sort_keys=True), flush=True)
    return 0


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Exception as error:
        print(json.dumps({"diagnostic": "fatal", "error": safe_exception(error)}, sort_keys=True))
        sys.exit(1)
