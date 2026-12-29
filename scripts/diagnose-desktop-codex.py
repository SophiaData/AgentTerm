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
import sys
import tempfile
import threading
import time

try:
    import tomllib
except ModuleNotFoundError:
    tomllib = None


OUTPUT_LIMIT = 200_000
WAIT_SECONDS = 8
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

    def do_GET(self):
        self.server.mcp_request_seen = True
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", "2")
        self.end_headers()
        self.wfile.write(b"{}")

    def do_POST_MCP(self):
        self.server.mcp_request_seen = True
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
        self.server.mcp_request_seen = True
        self.send_response(200)
        self.end_headers()

    def do_POST(self):
        if self.path.split("?", 1)[0] != "/v1/responses":
            self.do_POST_MCP()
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
    if variant in ("exact", "no_scheduler"):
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
        "",
        "[model_providers.agentterm_fixture]",
        'name = "AgentTerm loopback fixture"',
        f'base_url = "http://127.0.0.1:{port}/v1"',
        'wire_api = "responses"',
        "requires_openai_auth = false",
        "request_max_retries = 0",
        "stream_max_retries = 0",
    ]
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


def run_conpty(codex_binary, args, project, env):
    try:
        from winpty import Backend, PtyProcess
    except Exception as error:
        return {
            "launched": False,
            "alive_after_wait": False,
            "exit_code": None,
            "output_bytes": 0,
            "labels": [],
            "exception": safe_exception(error),
        }

    chunks = []
    total = 0
    chunk_lock = threading.Lock()
    reader_error = []
    process = None
    launched = False
    alive_after_wait = False
    exit_code = None
    exception = None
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
        launched = True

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
        deadline = time.monotonic() + WAIT_SECONDS
        while time.monotonic() < deadline:
            if not process.isalive():
                break
            time.sleep(0.1)
        if process.isalive():
            alive_after_wait = True
            try:
                process.terminate(force=True)
            except Exception:
                pass
        else:
            try:
                exit_code = process.exitstatus
            except Exception:
                pass
        try:
            process.close(force=True)
        except Exception:
            pass
        reader.join(timeout=1.0)
    except Exception as error:
        exception = safe_exception(error)
        if process is not None:
            try:
                process.close(force=True)
            except Exception:
                pass

    text = "".join(chunks)
    return {
        "launched": launched,
        "alive_after_wait": alive_after_wait,
        "exit_code": exit_code if isinstance(exit_code, int) else None,
        "output_bytes": len(text.encode("utf-8", errors="replace")),
        "labels": safe_labels(text),
        "exception": exception or (reader_error[0] if reader_error else None),
    }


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
                env = clean_environment(home, codex_home, codex_binary)
                args = build_args(codex_binary, variant, server.server_port)
                result = run_conpty(codex_binary, args, project, env)
                session_file = any(codex_home.rglob("*.jsonl"))
                result.update({
                    "diagnostic": "conpty",
                    "variant": variant,
                    "config_parse_ok": config_parse_ok,
                    "trust_key_count": trust_key_count,
                    "scheduler_args": variant not in ("no_scheduler", "app_server_basis"),
                    "session_file": session_file,
                    "model_request_seen": bool(server.request_seen),
                    "mcp_request_seen": bool(server.mcp_request_seen),
                })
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
    variants = ("exact", "single_trust", "no_trust", "no_scheduler", "app_server_basis")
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
