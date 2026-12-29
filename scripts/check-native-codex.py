"""Exercise real Codex and Claude CLIs with isolated loopback model fixtures."""

import argparse
from contextlib import contextmanager
import csv
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import re
import signal
import shutil
import subprocess
import sys
import tempfile
from threading import Barrier, BrokenBarrierError, Event, Lock, Thread
import time


def input_text(payload):
    return {
        part.get("text")
        for message in payload.get("input", [])
        if message.get("role") == "user"
        for part in message.get("content", [])
        if part.get("type") == "input_text"
    }


def response_messages(payload):
    messages = []
    for item in payload.get("input", []):
        if not isinstance(item, dict):
            continue
        role = item.get("role")
        item_type = item.get("type")
        if item_type == "message":
            if role not in ("user", "assistant"):
                continue
            normalized_role = role
        elif role in ("assistant", "agent") or item_type in ("assistant_message", "agent_message"):
            normalized_role = "assistant"
        else:
            continue
        content = item.get("content", item.get("text", []))
        if isinstance(content, str):
            parts = [content]
        elif isinstance(content, list):
            parts = [part.get("text", "") for part in content
                     if isinstance(part, dict)
                     and part.get("type") in ("input_text", "output_text")]
        else:
            parts = []
        messages.append((normalized_role, "\n".join(parts)))
    return messages


def normalize_reference_message(text):
    stripped = text.strip()
    if len(stripped) >= 2 and stripped[0] == stripped[-1] and stripped[0] in ('"', "'"):
        stripped = stripped[1:-1]
    return stripped.replace("/", "\\").rstrip("\\").casefold()


class ResponsesFixture(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        pass

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        if self.path != "/v1/responses" or not 0 < length <= 2_000_000:
            self.send_error(400)
            return
        messages = input_text(json.loads(self.rfile.read(length)))
        if "agentterm-test-steer" in messages:
            reply = "agentterm-test-steer-consumed"
            self.server.steer_consumed.set()
        elif "agentterm-test-active" in messages:
            # Keep the sampling request open so the proxy has a live turn to steer.
            self.server.sampling_started.touch()
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            self.server.steer_consumed.wait(12)
            reply = "agentterm-test-initial-sampling"
            self.write_response(reply, allow_disconnect=True)
            return
        elif "agentterm-test-first" in messages:
            reply = "agentterm-test-first-complete"
        else:
            self.send_error(400)
            return
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.write_response(reply)

    def write_response(self, reply, allow_disconnect=False):
        response_id = f"resp-{reply}"
        events = [
            {"type": "response.created", "response": {"id": response_id}},
            {
                "type": "response.output_item.done",
                "item": {
                    "id": f"msg-{reply}",
                    "type": "message",
                    "role": "assistant",
                    "content": [{"type": "output_text", "text": reply}],
                },
            },
            {
                "type": "response.completed",
                "response": {
                    "id": response_id,
                    "usage": {"input_tokens": 1, "output_tokens": 1, "total_tokens": 2},
                },
            },
        ]
        try:
            for event in events:
                self.wfile.write(f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode())
        except ConnectionError:
            if not allow_disconnect:
                raise
            # Codex may interrupt the previous sample when a steering message arrives.


@contextmanager
def app_server(binary, directory, project, env, check):
    socket = directory / "app-server-control" / "app-server-control.sock"
    flags = subprocess.CREATE_NEW_PROCESS_GROUP if os.name == "nt" else 0
    with subprocess.Popen(
        [str(binary), "app-server", "--listen", "unix://"],
        stdin=subprocess.DEVNULL, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        cwd=project, env=env, creationflags=flags,
    ) as server:
        try:
            deadline = time.monotonic() + 20
            ready_env = dict(env, AGENTTERM_CODEX_PROBE_PHASE="ready")
            while True:
                if server.poll() is not None or time.monotonic() >= deadline:
                    raise RuntimeError("isolated Codex control socket did not become ready")
                if socket.exists() or socket.is_symlink():
                    ready = subprocess.run(
                        check, env=ready_env, capture_output=True, timeout=5,
                    )
                    if ready.returncode == 0 and b"1 passed; 0 failed; 0 ignored" in ready.stdout:
                        break
                time.sleep(0.1)
            yield
        finally:
            if server.poll() is None:
                try:
                    if os.name == "nt":
                        server.send_signal(signal.CTRL_BREAK_EVENT)
                    else:
                        server.terminate()
                    server.wait(timeout=10)
                except (OSError, subprocess.TimeoutExpired):
                    server.kill()
                    server.wait(timeout=5)


def rust_probe_binary():
    cargo = subprocess.run(
        ["cargo", "test", "-p", "agentterm", "--lib", "--no-run", "--message-format=json"],
        check=True, stdout=subprocess.PIPE, text=True, encoding="utf-8", timeout=240,
    )
    artifacts = [json.loads(line) for line in cargo.stdout.splitlines()]
    (probe_binary,) = (
        artifact["executable"] for artifact in artifacts
        if artifact.get("reason") == "compiler-artifact"
        and artifact["target"]["name"] == "agentterm_lib"
        and artifact["profile"]["test"]
        and artifact.get("executable")
    )
    return Path(probe_binary).resolve(strict=True)


def run_probe(check, env, label, timeout=100):
    result = subprocess.run(
        check, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
        text=True, encoding="utf-8", errors="replace", timeout=timeout,
    )
    print(result.stdout, end="", flush=True)
    result.check_returncode()
    if "1 passed; 0 failed; 0 ignored" not in result.stdout:
        raise RuntimeError(f"{label} test did not run")


def check_codex(binary, probe_binary):
    with tempfile.TemporaryDirectory(prefix="at-codex-", dir=os.getenv("RUNNER_TEMP")) as temporary:
        root = Path(temporary).resolve()
        home, codex_home, project = (root / name for name in ("home", "codex", "project"))
        for path in (home, codex_home, project):
            path.mkdir(mode=0o700)
        with ThreadingHTTPServer(("127.0.0.1", 0), ResponsesFixture) as model:
            model.sampling_started, model.steer_consumed = root / "sampling-started", Event()
            port = model.server_port
            (codex_home / "config.toml").write_text(
                f'''model = "agentterm-probe"
model_provider = "agentterm_fixture"
approval_policy = "never"
sandbox_mode = "read-only"
web_search = "disabled"
chatgpt_base_url = "http://127.0.0.1:{port}"
[features]
plugins = false
apps = false
[model_providers.agentterm_fixture]
name = "AgentTerm loopback fixture"
base_url = "http://127.0.0.1:{port}/v1"
wire_api = "responses"
request_max_retries = 0
stream_max_retries = 0
''',
                encoding="utf-8",
            )
            model_thread = Thread(target=model.serve_forever)
            model_thread.start()
            try:
                # The child and its proxy resolve all account state under this probe.
                env = dict(os.environ)
                for key in ("OPENAI_API_KEY", "CODEX_API_KEY", "CODEX_ACCESS_TOKEN"):
                    env.pop(key, None)
                env.update(
                    CODEX_HOME=str(codex_home),
                    CODEX_APP_SERVER_DISABLE_MANAGED_CONFIG="1",
                    NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost",
                    PATH=str(binary.parent) + os.pathsep + os.environ["PATH"],
                    AGENTTERM_CODEX_PROBE_PROJECT=str(project),
                )
                env["HOME"] = env["USERPROFILE"] = str(home)
                check = [str(probe_binary),
                         "codex_sessions::tests::native_turn_steering_and_persisted_resume",
                         "--exact", "--ignored", "--nocapture"]
                for phase in ("steer", "resume"):
                    env["AGENTTERM_CODEX_PROBE_PHASE"] = phase
                    with app_server(binary, codex_home, project, env, check):
                        run_probe(check, env, f"native Codex {phase}")
                if not model.sampling_started.exists() or not model.steer_consumed.is_set():
                    raise RuntimeError("the model transport did not receive both active and steered input")
            finally:
                model.shutdown()
                model_thread.join()


class ClaudeMessagesFixture(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        pass

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        if self.path.split("?", 1)[0] != "/v1/messages" or not 0 < length <= 2_000_000:
            print("Claude fixture rejected an unexpected request", flush=True)
            self.send_error(400)
            return
        request = json.loads(self.rfile.read(length))
        prompts = self.user_prompts(request)
        if "agentterm-claude-resume" in prompts and "agentterm-claude-first" in prompts:
            answer = "AT-CLAUDE-CONTEXT-RESTORED"
            self.server.resumed.set()
        elif "agentterm-claude-first" in prompts and "agentterm-claude-resume" not in prompts:
            answer = "AT-CLAUDE-FIRST-OK"
            self.server.started.set()
        else:
            print("Claude fixture did not find the expected user markers", flush=True)
            self.send_error(400)
            return
        self.write_text_response(request, answer)

    def user_prompts(self, request):
        return {
            block["text"]
            for message in request["messages"]
            if message["role"] == "user"
            for block in self.text_blocks(message["content"])
            if block.get("type") == "text"
        }

    def write_message_response(self, request, block, delta, stop_reason):
        usage = {"input_tokens": 1, "output_tokens": 1}
        message = {
            "id": "msg_fixture_" + stop_reason, "type": "message", "role": "assistant",
            "model": request["model"], "content": [], "stop_reason": None,
            "stop_sequence": None, "usage": usage,
        }
        events = [
            {"type": "message_start", "message": message},
            {"type": "content_block_start", "index": 0, "content_block": block},
            {"type": "content_block_delta", "index": 0, "delta": delta},
            {"type": "content_block_stop", "index": 0},
            {"type": "message_delta", "delta": {"stop_reason": stop_reason, "stop_sequence": None}, "usage": usage},
            {"type": "message_stop"},
        ]
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for event in events:
            self.wfile.write(f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode())

    def write_text_response(self, request, answer):
        print(f"Claude fixture response: {answer}", flush=True)
        self.write_message_response(request, {"type": "text", "text": ""},
                                    {"type": "text_delta", "text": answer}, "end_turn")

    @staticmethod
    def text_blocks(content):
        return [{"type": "text", "text": content}] if isinstance(content, str) else content


class ManagedCoderFixture(ClaudeMessagesFixture):
    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        if self.path.split("?", 1)[0] != "/v1/messages" or not 0 < length <= 2_000_000:
            self.send_error(400)
            return
        request = json.loads(self.rfile.read(length))
        history = [block for message in request["messages"] for block in self.text_blocks(message["content"])]
        if not any("agentterm-managed-delivery" in block.get("text", "") for block in history):
            self.send_error(400)
            return
        prompts = "\n".join(block.get("text", "") for block in history)
        marker = "agentterm-managed-delivery"
        for suffix in ("-left", "-right"):
            if marker + suffix in prompts:
                marker += suffix
                break
        if any(block.get("tool_use_id") == "toolu_fixture_write" for block in history):
            if any(block.get("tool_use_id") == "toolu_fixture_write" and block.get("is_error") for block in history):
                print("Managed Claude fixture received a Write tool error", flush=True)
                self.send_error(400)
                return
            self.server.tool_completed.set()
            print("Managed Claude fixture observed a successful Write tool result", flush=True)
            block = {"type": "text", "text": ""}
            delta = {"type": "text_delta", "text": "Wrote result.txt."}
            stop = "end_turn"
        else:
            if not any(tool.get("name") == "Write" for tool in request.get("tools", [])):
                self.send_error(400)
                return
            if marker != "agentterm-managed-delivery":
                try:
                    position = self.server.parallel_coders.wait(30)
                except BrokenBarrierError:
                    self.send_error(503)
                    return
                if position == 0:
                    self.server.parallel_started.set()
            block = {"type": "tool_use", "id": "toolu_fixture_write", "name": "Write", "input": {}}
            delta = {"type": "input_json_delta", "partial_json": json.dumps({
                "file_path": "result.txt", "content": marker + "\n",
            })}
            stop = "tool_use"
        usage = {"input_tokens": 1, "output_tokens": 1}
        message = {
            "id": "msg_fixture_" + stop, "type": "message", "role": "assistant", "model": request["model"],
            "content": [], "stop_reason": None, "stop_sequence": None, "usage": usage,
        }
        events = [
            {"type": "message_start", "message": message},
            {"type": "content_block_start", "index": 0, "content_block": block},
            {"type": "content_block_delta", "index": 0, "delta": delta},
            {"type": "content_block_stop", "index": 0},
            {"type": "message_delta", "delta": {"stop_reason": stop, "stop_sequence": None}, "usage": usage},
            {"type": "message_stop"},
        ]
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for event in events:
            self.wfile.write(f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode())


class ManagedReviewerFixture(ResponsesFixture):
    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        if self.path != "/v1/responses" or not 0 < length <= 2_000_000:
            self.send_error(400)
            return
        messages = input_text(json.loads(self.rfile.read(length)))
        passed = any(
            "read-only Reviewer" in text and "project_check=exit=0" in text
            and "Complete tracked diff" in text and "+agentterm-managed-delivery" in text
            for text in messages
        )
        if passed:
            self.server.evidence_seen.set()
            print("Managed Codex fixture observed the authorized patch and project-check exit 0", flush=True)
        reply = json.dumps({"decision": "APPROVE" if passed else "BLOCKED_NEEDS_HUMAN",
                            "summary": "Verified fixture line and bound script evidence" if passed else "Missing evidence"})
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.write_response(reply)


def check_managed_delivery(codex, claude):
    with tempfile.TemporaryDirectory(prefix="at-delivery-", dir=os.getenv("RUNNER_TEMP")) as temporary:
        root = Path(temporary).resolve()
        home, codex_home, claude_home = (root / name for name in ("home", "codex", "claude"))
        for path in (home, codex_home, claude_home):
            path.mkdir(mode=0o700)
        with ThreadingHTTPServer(("127.0.0.1", 0), ManagedCoderFixture) as coder, \
                ThreadingHTTPServer(("127.0.0.1", 0), ManagedReviewerFixture) as reviewer:
            coder.tool_completed, reviewer.evidence_seen = Event(), Event()
            coder.parallel_coders, coder.parallel_started = Barrier(2), Event()
            (codex_home / "config.toml").write_text(f'''model = "agentterm-probe"
model_provider = "agentterm_fixture"
approval_policy = "never"
sandbox_mode = "read-only"
web_search = "disabled"
[features]
plugins = false
apps = false
[model_providers.agentterm_fixture]
name = "AgentTerm loopback fixture"
base_url = "http://127.0.0.1:{reviewer.server_port}/v1"
wire_api = "responses"
request_max_retries = 0
stream_max_retries = 0
''', encoding="utf-8")
            threads = [Thread(target=server.serve_forever) for server in (coder, reviewer)]
            for thread in threads:
                thread.start()
            try:
                env = {key: value for key, value in os.environ.items()
                       if not key.startswith(("ANTHROPIC_", "CLAUDE_CODE_", "OPENAI_", "CODEX_")) and key != "CLAUDECODE"}
                env.update(HOME=str(home), USERPROFILE=str(home), CODEX_HOME=str(codex_home),
                           CLAUDE_CONFIG_DIR=str(claude_home), ANTHROPIC_BASE_URL=f"http://127.0.0.1:{coder.server_port}",
                           ANTHROPIC_API_KEY="agentterm-loopback-fixture", DISABLE_AUTOUPDATER="1",
                           DISABLE_TELEMETRY="1", DISABLE_ERROR_REPORTING="1", CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
                           NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost",
                           PATH=os.pathsep.join((str(codex.parent), str(claude.parent), os.environ["PATH"])),
                           AGENTTERM_DAEMON_DATA_DIR=str(root / "data"), AGENTTERM_DELIVERY_PROBE_ROOT=str(root))
                compiled = subprocess.run(
                    ["cargo", "test", "-p", "agenttermd", "--lib", "--no-run", "--message-format=json"],
                    check=True, stdout=subprocess.PIPE, text=True, encoding="utf-8", timeout=210,
                )
                artifacts = [json.loads(line) for line in compiled.stdout.splitlines()]
                (binary,) = (item["executable"] for item in artifacts if item.get("reason") == "compiler-artifact"
                             and item["target"]["name"] == "agenttermd" and item["profile"]["test"] and item.get("executable"))
                run_probe([binary, "workflow_runtime::tests::native_delivery::native_managed_delivery",
                           "--exact", "--ignored", "--nocapture"], env, "native managed delivery", timeout=100)
                if not coder.tool_completed.is_set() or not reviewer.evidence_seen.is_set():
                    raise RuntimeError("Managed roles did not produce the expected file and review evidence")
                parallel_root = root / "parallel"
                parallel_root.mkdir()
                parallel_env = dict(env, AGENTTERM_DAEMON_DATA_DIR=str(parallel_root / "data"),
                                    AGENTTERM_DELIVERY_PROBE_ROOT=str(parallel_root))
                run_probe([binary, "workflow_runtime::tests::native_delivery::native_parallel_delivery",
                           "--exact", "--ignored", "--nocapture"], parallel_env, "native parallel delivery")
                if not coder.parallel_started.is_set():
                    raise RuntimeError("Parallel Coder requests did not overlap")
            finally:
                for server in (coder, reviewer):
                    server.shutdown()
                for thread in threads:
                    thread.join()


def check_claude(binary, probe_binary, interactive=False):
    with tempfile.TemporaryDirectory(prefix="at-claude-", dir=os.getenv("RUNNER_TEMP")) as temporary:
        root = Path(temporary).resolve()
        home, config, project = (root / name for name in ("home", "claude", "project"))
        for path in (home, config, project):
            path.mkdir(mode=0o700)
        fixture_key = "agentterm-loopback-fixture"
        if interactive:
            project_path = project.resolve().as_posix().removeprefix("//?/")
            onboarding = json.dumps({
                "hasCompletedOnboarding": True,
                "theme": "dark",
                "customApiKeyResponses": {"approved": [fixture_key[-20:]], "rejected": []},
                "projects": {project_path: {"hasTrustDialogAccepted": True}},
            })
            for directory in (home, config):
                (directory / ".claude.json").write_text(onboarding, encoding="utf-8")
        with ThreadingHTTPServer(("127.0.0.1", 0), ClaudeMessagesFixture) as model:
            model.started, model.resumed = Event(), Event()
            model_thread = Thread(target=model.serve_forever)
            model_thread.start()
            try:
                env = {
                    key: value for key, value in os.environ.items()
                    if not key.startswith(("ANTHROPIC_", "CLAUDE_CODE_")) and key != "CLAUDECODE"
                }
                env.update(
                    HOME=str(home), USERPROFILE=str(home), CLAUDE_CONFIG_DIR=str(config),
                    ANTHROPIC_BASE_URL=f"http://127.0.0.1:{model.server_port}",
                    ANTHROPIC_API_KEY=fixture_key,
                    DISABLE_AUTOUPDATER="1", DISABLE_TELEMETRY="1", DISABLE_ERROR_REPORTING="1",
                    CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
                    NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost",
                    AGENTTERM_CLAUDE_PROBE_PROJECT=str(project), AGENTTERM_CLAUDE_PROBE_BINARY=str(binary),
                )
                probe_name = "native_claude_resume"
                if interactive:
                    env.pop("CI", None)
                    probe_name = "native_claude_interactive_resume"
                run_probe(
                    [str(probe_binary), f"sessions::native_claude_tests::{probe_name}",
                     "--exact", "--ignored", "--nocapture"], env, probe_name, timeout=190,
                )
                if not model.started.is_set() or not model.resumed.is_set():
                    raise RuntimeError("Claude did not send the original context with the resumed request")
            finally:
                model.shutdown()
                model_thread.join()


class DesktopReferenceFixture(ClaudeMessagesFixture):
    approved_tool_id = "toolu_desktop_approval"
    denied_tool_id = "toolu_desktop_denial"

    def request_write(self, request, tool_id, path, content):
        self.write_message_response(
            request, {"type": "tool_use", "id": tool_id, "name": "Write", "input": {}},
            {"type": "input_json_delta", "partial_json": json.dumps({
                "file_path": str(path), "content": content,
            })}, "tool_use",
        )

    def tool_results(self, request, tool_id):
        return [block for message in request["messages"] if message["role"] == "user"
                for block in self.text_blocks(message["content"])
                if block.get("type") == "tool_result" and block.get("tool_use_id") == tool_id]

    def has_denial(self, request, require_approval=False):
        if not (self.server.root / "deny").is_file() or self.server.denied_output.exists():
            return False
        if require_approval:
            approved = self.tool_results(request, self.approved_tool_id)
            if len(approved) != 1 or approved[0].get("is_error") is True:
                print("Claude denial: approved Write receipt was missing from the same conversation", flush=True)
                return False
        denied = self.tool_results(request, self.denied_tool_id)
        if len(denied) != 1 or denied[0].get("is_error") is not True:
            print(f"Claude denial: {len(denied)} matching results, expected one error receipt", flush=True)
            return False
        content = self.text_blocks(denied[0].get("content", []))
        reason = " ".join(block.get("text", "") for block in content).lower()
        return any(phrase in reason for phrase in ("user rejected", "interrupted by user", "user denied",
                                                   "user declined", "rejected by the user", "denied by the user",
                                                   "declined by the user", "doesn't want to proceed"))

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        if self.path.split("?", 1)[0] != "/v1/messages" or not 0 < length <= 2_000_000:
            self.send_error(400)
            return
        request = json.loads(self.rfile.read(length))
        prompts = self.user_prompts(request)
        has_reference = any(self.server.reference in prompt.replace("/", "\\") for prompt in prompts)
        latest_message = request["messages"][-1]
        if latest_message["role"] == "user":
            latest = [block["text"].replace("/", "\\") for block in self.text_blocks(latest_message["content"])
                      if block.get("type") == "text"]
            for marker, path in self.server.session_references.items():
                if not any(path in text for text in latest):
                    continue
                expects_reference = marker != "session-b"
                other_reference = self.server.session_references["session-b"]
                has_other_context = any(other_reference in prompt.replace("/", "\\") for prompt in prompts)
                prior_reference = self.server.session_references["session-a-after-close"]
                resumed_context = any(prior_reference in prompt.replace("/", "\\") for prompt in prompts)
                if (not (self.server.root / f"{marker}-submit").is_file()
                        or has_reference != expects_reference or (expects_reference and has_other_context)
                        or (marker == "session-a-resumed" and not resumed_context)):
                    (self.server.root / "session-isolation-error").touch()
                    self.send_error(400)
                    return
                if marker == "session-a-deny":
                    approved = self.tool_results(request, self.approved_tool_id)
                    if (not (self.server.root / "accepted").is_file()
                            or len(approved) != 1 or approved[0].get("is_error") is True
                            or not any(tool.get("name") == "Write" for tool in request.get("tools", []))):
                        self.send_error(400)
                        return
                    self.request_write(request, self.denied_tool_id, self.server.denied_output, "must not be written")
                    (self.server.root / marker).touch()
                    return
                if marker == "session-a-continued" and not self.has_denial(request, require_approval=True):
                    (self.server.root / "denial-error").touch()
                    self.send_error(400)
                    return
                self.write_text_response(request, "Confirmed " + marker)
                (self.server.root / marker).touch()
                return
        if not has_reference:
            self.send_error(400)
            return
        if not (self.server.root / "submit").is_file():
            (self.server.root / "early").touch()
            self.send_error(400)
            return
        if self.tool_results(request, self.denied_tool_id):
            if not self.has_denial(request):
                (self.server.root / "denial-error").touch()
                self.send_error(400)
                return
            self.write_text_response(request, "Write declined")
            return
        tool_id = self.approved_tool_id
        results = self.tool_results(request, tool_id)
        if results:
            if (not (self.server.root / "approve").is_file()
                    or any(block.get("is_error") for block in results)):
                (self.server.root / "approval-error").touch()
                self.send_error(400)
                return
            self.write_text_response(request, "AT-NATIVE-APPROVAL-FIXTURE")
            (self.server.root / "accepted").touch()
            return
        if not any(tool.get("name") == "Write" for tool in request.get("tools", [])):
            self.send_error(400)
            return
        with self.server.resource_lock:
            if not (self.server.root / "active-model-request").exists():
                (self.server.root / "active-model-request").touch()
                deadline = time.monotonic() + 25
                while not (self.server.root / "active-resource-sampled").is_file():
                    if time.monotonic() >= deadline:
                        (self.server.root / "resource-timeout").touch()
                        self.send_error(503)
                        return
                    time.sleep(0.1)
        self.request_write(request, tool_id, self.server.output, "approved desktop fixture")
        (self.server.root / "received").touch()


class DesktopCodexFixture(ResponsesFixture):
    first_reply = "AT-DESKTOP-CODEX-FIRST-REPLY"
    second_reply = "AT-DESKTOP-CODEX-SECOND-REPLY"

    def touch(self, name):
        (self.server.root / name).touch()

    def send_reply(self, reply):
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        try:
            self.write_response(reply)
        except ConnectionError:
            return False
        return True

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        if self.path.split("?", 1)[0] != "/v1/responses" or not 0 < length <= 2_000_000:
            self.send_error(400)
            return
        try:
            request = json.loads(self.rfile.read(length))
        except (TypeError, ValueError):
            self.send_error(400)
            return
        messages = response_messages(request)
        first_path = normalize_reference_message(str(self.server.first_reference))
        second_path = normalize_reference_message(str(self.server.second_reference))
        first_users = [
            (index, text) for index, (role, text) in enumerate(messages)
            if role == "user" and normalize_reference_message(text) == first_path
        ]
        second_users = [
            (index, text) for index, (role, text) in enumerate(messages)
            if role == "user" and normalize_reference_message(text) == second_path
        ]
        last_message = messages[-1] if messages else None

        if second_users:
            if not (self.server.root / "codex-second-submit").is_file():
                self.touch("codex-early")
                self.send_error(400)
                return
            assistant_turns = [
                index for index, (role, text) in enumerate(messages)
                if role == "assistant" and text.strip() == self.first_reply
            ]
            if (not (self.server.root / "codex-first").is_file()
                    or len(first_users) != 1 or len(assistant_turns) != 1 or len(second_users) != 1
                    or (self.server.root / "codex-second").exists()
                    or last_message != ("user", second_users[0][1])
                    or min(index for index, _ in first_users) >= min(assistant_turns)
                    or min(assistant_turns) >= min(index for index, _ in second_users)):
                self.touch("codex-context-error")
                self.send_error(400)
                return
            if not self.send_reply(self.second_reply):
                self.touch("codex-stream-error")
                return
            self.touch("codex-second")
            return

        if first_users:
            if not (self.server.root / "codex-first-submit").is_file():
                self.touch("codex-early")
                self.send_error(400)
                return
            if (len(first_users) != 1 or (self.server.root / "codex-first").exists()
                    or last_message != ("user", first_users[0][1])):
                self.touch("codex-context-error")
                self.send_error(400)
                return
            if not self.send_reply(self.first_reply):
                self.touch("codex-stream-error")
                return
            self.touch("codex-first")
            return

        self.touch("codex-unexpected")
        self.send_error(400)


class DesktopDataGatewayFixture(BaseHTTPRequestHandler):
    def log_message(self, *_args):
        return

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        if self.path != "/mcp" or not 0 < length <= 65536:
            self.send_error(400)
            return
        request = json.loads(self.rfile.read(length))
        params = request["params"]
        if request.get("method") != "tools/call":
            self.server.rejected += 1
            self.send_error(400)
            return
        tool, arguments = params["name"], params["arguments"]
        if tool == "submit_query" and arguments == {"engine": "maxcompute", "sql": "SELECT 1"}:
            self.server.submissions += 1
            payload = {"job_code": "unified-desktop-fixture"}
        elif (tool == "get_query_result" and arguments.get("job_code") == "unified-desktop-fixture"
                and arguments.get("preview_chars") == 0):
            self.server.polls += 1
            payload = {"status": "RUNNING"}
            if self.server.polls > 12:
                payload = {"status": "SUCCESS", "total_rows": 1, "total_chars": 5,
                           "sha256": "03d5c78064dda861841d5d1aa73ecd49d9ef22c4a7081cce6e5e2cfba469096a"}
        elif tool == "check_column_roots" and arguments.get("engine") == "hologres":
            ddl = arguments.get("column_names", "")
            self.server.model_ddl.append(ddl)
            print("Windows modeling fixture received the complete DDL", flush=True)
            payload = {"results": [{"field_name": "order_id", "is_valid": True}]}
        else:
            self.server.rejected += 1
            self.send_error(400)
            return
        body = json.dumps({"jsonrpc": "2.0", "id": request["id"],
                           "result": {"structuredContent": payload}}).encode()
        self.send_response(200)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def register_desktop_fixture_project(root, project):
    canonical = str(project)
    prefix = "\\\\?\\"
    if not canonical.startswith(prefix):
        canonical = prefix + canonical
    (root / "agentterm-projects.json").write_text(json.dumps({
        "schema": 1, "projects": [{"id": canonical, "path": canonical, "name": project.name}],
    }), encoding="utf-8")
    (root / "agentterm-projects.json.lock").touch()


def desktop_probe_script(root):
    # Windows PowerShell 5.1 needs a UTF-8 BOM for the localized UI names.
    script = root / "native-probe.ps1"
    source = Path(__file__).with_name("check-native-file-reference.ps1")
    script.write_text(source.read_text(encoding="utf-8"), encoding="utf-8-sig")
    return ["powershell.exe", "-NoProfile", "-STA", "-ExecutionPolicy", "Bypass", "-File", str(script)]


def check_modeling_artifacts(project, validated_ddl):
    parts = ("design.md", "fields.csv", "schedule.md", "ddl.sql", "dml.sql", "roots.json")
    designs = list(project.glob("agentterm-model-*-design.md"))
    if len(designs) != 1:
        raise RuntimeError("Expected exactly one modeling design artifact")
    prefix = designs[0].name.removesuffix("-design.md")
    paths = {part: project / f"{prefix}-{part}" for part in parts}
    if any(not path.is_file() for path in paths.values()):
        raise RuntimeError("Modeling delivery is missing an artifact")
    ddl = paths["ddl.sql"].read_bytes()
    roots = json.loads(paths["roots.json"].read_text(encoding="utf-8"))
    expected_ddl = "CREATE TABLE agentterm_order_draft (\n  order_id TEXT NOT NULL\n);\n"
    if validated_ddl != [expected_ddl] or ddl.decode("utf-8") != expected_ddl or roots != {
        "engine": "hologres", "ddlSha256": sha256(ddl).hexdigest(),
        "fields": [{"fieldName": "order_id", "valid": True}],
    }:
        raise RuntimeError("Modeling root receipt did not bind the actual DDL")
    with paths["fields.csv"].open(encoding="utf-8", newline="") as fields:
        if list(csv.DictReader(fields)) != [{
            "column_name": "order_id", "data_type": "TEXT", "is_nullable": "false",
            "description": "Order identifier", "source_column": "order_id", "root_check": "pass",
        }]:
            raise RuntimeError("Delivered field mapping did not match the form")
    dml = paths["dml.sql"].read_text(encoding="utf-8")
    expected_dml = ("INSERT INTO agentterm_order_draft (order_id)\nSELECT\n"
                    "  CAST(order_id AS TEXT) AS order_id\nFROM fixture_orders\nWHERE order_id IS NOT NULL;\n")
    if not dml.endswith(expected_dml):
        raise RuntimeError("DML did not match the approved modeling input")
    design = paths["design.md"].read_text(encoding="utf-8")
    schedule = paths["schedule.md"].read_text(encoding="utf-8")
    if any(paths[part].name not in design for part in parts if part != "design.md") or "Daily from fixture" not in schedule:
        raise RuntimeError("Modeling design references or schedule are incomplete")


def check_desktop_data():
    if os.name != "nt" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("Native data probe requires an isolated GitHub-hosted Windows runner")
    with tempfile.TemporaryDirectory(prefix="at-data-", dir=os.environ["RUNNER_TEMP"]) as temporary:
        root = Path(temporary).resolve()
        project = root / "project"
        project.mkdir()
        register_desktop_fixture_project(root, project)
        env = dict(os.environ, AGENTTERM_DAEMON_DATA_DIR=str(root), AGENTTERM_NATIVE_ACCEPTANCE_EXIT="1",
                   WEBVIEW2_USER_DATA_FOLDER=str(root / "webview"))
        with ThreadingHTTPServer(("127.0.0.1", 8001), DesktopDataGatewayFixture) as gateway:
            gateway.submissions, gateway.polls, gateway.rejected = 0, 0, 0
            gateway.model_ddl = []
            gateway_thread = Thread(target=gateway.serve_forever)
            gateway_thread.start()
            try:
                subprocess.run([*desktop_probe_script(root), "-DataOnly"], env=env, check=True, timeout=300)
                if (gateway.submissions, gateway.polls, gateway.rejected) != (1, 13, 0):
                    raise RuntimeError("Data workbench did not submit once and refresh the same gateway job")
                receipts = [json.loads(path.read_text(encoding="utf-8"))
                            for path in project.glob("agentterm-readonly-query-*.json")]
                by_status = {receipt["status"]: receipt for receipt in receipts}
                if len(receipts) != 2 or set(by_status) != {"RUNNING", "SUCCESS"}:
                    raise RuntimeError("Data workbench did not retain both query evidence versions")
                initial, completed = by_status["RUNNING"], by_status["SUCCESS"]
                keys = ("jobCode", "scope", "sqlSha256", "queriedAt")
                if any(initial[key] != completed[key] for key in keys) or completed["totalRows"] != 1:
                    raise RuntimeError("Refreshed query evidence lost the original job identity")
                print("Windows data workbench stored pending and complete evidence for one job", flush=True)
                check_modeling_artifacts(project, gateway.model_ddl)
                print("Windows data workbench generated six matching modeling artifacts", flush=True)
            finally:
                gateway.shutdown()
                gateway_thread.join()


def check_desktop_min_window():
    if os.name != "nt" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("Native minimum-window probe requires an isolated GitHub-hosted Windows runner")
    with tempfile.TemporaryDirectory(prefix="at-min-window-", dir=os.environ["RUNNER_TEMP"]) as temporary:
        root = Path(temporary).resolve()
        project = root / "project"
        project.mkdir()
        register_desktop_fixture_project(root, project)
        env = dict(os.environ, AGENTTERM_DAEMON_DATA_DIR=str(root),
                   AGENTTERM_NATIVE_ACCEPTANCE_EXIT="1",
                   WEBVIEW2_USER_DATA_FOLDER=str(root / "webview"))
        subprocess.run([*desktop_probe_script(root), "-MinWindowOnly"],
                       env=env, check=True, timeout=120)
        print("Windows installed desktop remained usable at the configured 720x520 minimum", flush=True)


def check_desktop_reference():
    if os.name != "nt" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("Native reference probe requires an isolated GitHub-hosted Windows runner")
    with tempfile.TemporaryDirectory(prefix="at-ref-", dir=os.environ["RUNNER_TEMP"]) as temporary:
        root = Path(temporary).resolve()
        home, config, project = (root / name for name in ("home", "claude", "project"))
        for path in (home, config, project):
            path.mkdir()
        sample = project / "reference-sample.md"
        sample.write_text("# native reference\n", encoding="utf-8")
        session_references = {}
        markers = ("session-a-deny", "session-a-continued", "session-b", "session-a-switch",
                   "session-a-after-close", "session-a-resumed")
        for marker in markers:
            path = project / f"{marker}.md"
            path.write_text("# isolated session\n", encoding="utf-8")
            session_references[marker] = str(path)
        register_desktop_fixture_project(root, project)
        fixture_key = "agentterm-loopback-fixture"
        onboarding = json.dumps({
            "hasCompletedOnboarding": True, "theme": "dark",
            "customApiKeyResponses": {"approved": [fixture_key[-20:]], "rejected": []},
            "projects": {project.as_posix().removeprefix("//?/"): {"hasTrustDialogAccepted": True}},
        })
        for directory in (home, config):
            (directory / ".claude.json").write_text(onboarding, encoding="utf-8")
        with ThreadingHTTPServer(("127.0.0.1", 0), DesktopReferenceFixture) as model:
            model.root, model.reference = root, str(sample).removeprefix("\\\\?\\")
            model.output = project / "approved.txt"
            model.denied_output = project / "denied.txt"
            model.session_references = session_references
            model.resource_lock = Lock()
            model_thread = Thread(target=model.serve_forever)
            model_thread.start()
            try:
                env = {key: value for key, value in os.environ.items()
                       if not key.startswith(("ANTHROPIC_", "CLAUDE_CODE_"))
                       and key not in ("CLAUDECODE", "CI", "WEBVIEW2_USER_DATA_FOLDER")}
                env.update(HOME=str(home), USERPROFILE=str(home), CLAUDE_CONFIG_DIR=str(config),
                           ANTHROPIC_BASE_URL=f"http://127.0.0.1:{model.server_port}",
                           ANTHROPIC_MODEL="claude-sonnet-4-6", ANTHROPIC_API_KEY=fixture_key,
                           DISABLE_AUTOUPDATER="1", DISABLE_TELEMETRY="1", DISABLE_ERROR_REPORTING="1",
                           CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1", NO_PROXY="127.0.0.1,localhost",
                           AGENTTERM_DAEMON_DATA_DIR=str(root), AGENTTERM_NATIVE_ACCEPTANCE_EXIT="1",
                           WEBVIEW2_USER_DATA_FOLDER=str(root / "webview"))
                subprocess.run(desktop_probe_script(root), env=env, check=True, timeout=350)
                if (root / "early").exists() or not (root / "received").is_file():
                    raise RuntimeError("Claude did not receive the project file reference after Enter")
                if (not (root / "accepted").is_file() or (root / "approval-error").exists()
                        or not model.output.is_file()
                        or model.output.read_text(encoding="utf-8") != "approved desktop fixture"):
                    raise RuntimeError("Native approval did not produce the expected Claude tool result")
                if (not (root / "deny").is_file() or (root / "denial-error").exists()
                        or model.denied_output.exists()):
                    raise RuntimeError("Native denial did not prevent the second project write")
                if (root / "session-isolation-error").exists() or not all((root / marker).is_file() for marker in markers):
                    raise RuntimeError("Claude session receipts did not confirm isolation and resume")
                if (root / "resource-timeout").exists() or not (root / "active-resource-sampled").is_file():
                    raise RuntimeError("Active desktop and CLI resource window was not sampled")
            finally:
                model.shutdown()
                model_thread.join()


ANSI_ESCAPE = re.compile(r"\x1b(?:\[[0-?]*[ -/]*[@-~]|\][^\x07]*(?:\x07|\x1b\\)|.)")
CODEX_DIAGNOSTIC_READ_LIMIT = 256 * 1024
CODEX_DIAGNOSTIC_PHRASES = {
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


def safe_diagnostic_labels(text):
    cleaned = ANSI_ESCAPE.sub("", text).lower()
    labels = [
        label
        for label, phrases in CODEX_DIAGNOSTIC_PHRASES.items()
        if any(phrase in cleaned for phrase in phrases)
    ]
    return sorted(set(labels))


def numeric_exit_code(reason):
    if not isinstance(reason, str):
        return None
    text = reason.strip()
    if re.fullmatch(r"-?\d+", text):
        return int(text)
    match = re.search(r"\bcode\s*[:=]?\s*(-?\d+)\b", text, re.IGNORECASE)
    if match:
        return int(match.group(1))
    return None


def read_session_history_summary(root):
    path = root / "agentterm-session-history.json"
    summary = {
        "historyFound": path.is_file(),
        "historyParseOk": None,
        "historyEndEvents": 0,
        "codexHistoryEndEvents": 0,
        "exitCode": None,
        "output_bytes": None,
    }
    if not summary["historyFound"]:
        return summary

    parse_ok = True
    tool_by_session = {}
    any_end_seen = False
    codex_end_seen = False
    last_any_exit_code = None
    last_any_output_bytes = None
    last_codex_exit_code = None
    last_codex_output_bytes = None
    try:
        with path.open("r", encoding="utf-8", errors="replace") as history:
            for line in history:
                line = line.strip()
                if not line:
                    continue
                try:
                    row = json.loads(line)
                except (TypeError, ValueError):
                    parse_ok = False
                    continue
                event = row.get("event") if isinstance(row, dict) else None
                if not isinstance(event, dict):
                    parse_ok = False
                    continue
                kind = event.get("kind")
                if kind == "start":
                    record = event.get("record")
                    if not isinstance(record, dict):
                        parse_ok = False
                        continue
                    session_id = record.get("id")
                    tool_id = record.get("toolId", record.get("tool_id"))
                    if isinstance(session_id, str):
                        tool_by_session[session_id] = str(tool_id or "").casefold()
                    continue
                if kind != "end":
                    continue

                summary["historyEndEvents"] += 1
                any_end_seen = True
                session_id = event.get("id")
                is_codex = isinstance(session_id, str) and tool_by_session.get(session_id) in {
                    "codex", "codex cli",
                }
                if is_codex:
                    summary["codexHistoryEndEvents"] += 1
                    codex_end_seen = True

                reason = event.get("exitReason", event.get("exit_reason"))
                exit_code = numeric_exit_code(reason)
                raw_output_bytes = event.get("outputBytes", event.get("output_bytes"))
                output_bytes = (
                    raw_output_bytes
                    if isinstance(raw_output_bytes, int)
                    and not isinstance(raw_output_bytes, bool)
                    and raw_output_bytes >= 0
                    else None
                )
                last_any_exit_code = exit_code
                last_any_output_bytes = output_bytes
                if is_codex:
                    last_codex_exit_code = exit_code
                    last_codex_output_bytes = output_bytes
    except OSError:
        parse_ok = False

    summary["historyParseOk"] = parse_ok
    if codex_end_seen:
        summary["exitCode"] = last_codex_exit_code
        summary["output_bytes"] = last_codex_output_bytes
    elif any_end_seen:
        summary["exitCode"] = last_any_exit_code
        summary["output_bytes"] = last_any_output_bytes
    return summary


def read_limited_diagnostic_text(path):
    try:
        with path.open("rb") as handle:
            return handle.read(CODEX_DIAGNOSTIC_READ_LIMIT).decode("utf-8", errors="ignore")
    except OSError:
        return ""


def read_codex_artifact_summary(codex_home):
    logs = sorted(codex_home.rglob("logs_*.sqlite"))
    tui_logs = sorted(codex_home.rglob("codex-tui.log"))
    session_root = codex_home / "sessions"
    sessions = sorted(session_root.rglob("*.jsonl")) if session_root.is_dir() else []
    previews = [read_limited_diagnostic_text(path) for path in (logs[:4] + tui_logs[:4])]
    return {
        "logsSqlite": bool(logs),
        "logsSqliteCount": len(logs),
        "codexTuiLog": bool(tui_logs),
        "codexTuiLogCount": len(tui_logs),
        "sessionFiles": bool(sessions),
        "sessionFileCount": len(sessions),
        "labels": safe_diagnostic_labels("\n".join(previews)),
    }


def codex_failure_diagnostics(root, codex_home, markers, returncode):
    history = read_session_history_summary(root)
    artifacts = read_codex_artifact_summary(codex_home)
    marker_text = "|".join(markers) if markers else "none"
    label_text = "|".join(artifacts["labels"]) if artifacts["labels"] else "none"
    return (
        "Windows Codex desktop probe failed: "
        f"returnCode={returncode}, markers={marker_text}, "
        f"historyFound={history['historyFound']}, "
        f"historyParseOk={history['historyParseOk']}, "
        f"historyEndEvents={history['historyEndEvents']}, "
        f"codexHistoryEndEvents={history['codexHistoryEndEvents']}, "
        f"exitCode={history['exitCode']}, "
        f"output_bytes={history['output_bytes']}, "
        f"logsSqlite={artifacts['logsSqlite']}, "
        f"logsSqliteCount={artifacts['logsSqliteCount']}, "
        f"codexTuiLog={artifacts['codexTuiLog']}, "
        f"codexTuiLogCount={artifacts['codexTuiLogCount']}, "
        f"sessionFiles={artifacts['sessionFiles']}, "
        f"sessionFileCount={artifacts['sessionFileCount']}, "
        f"labels={label_text}"
    )


def write_desktop_codex_config(codex_home, project, port):
    project_path = str(project).removeprefix("\\\\?\\")
    project_keys = [project_path]
    if os.name == "nt":
        verbatim = "\\\\?\\" + project_path
        if verbatim != project_path:
            project_keys.append(verbatim)
    lines = [
        'model = "agentterm-probe"',
        'model_provider = "agentterm_fixture"',
        'approval_policy = "on-request"',
        'sandbox_mode = "workspace-write"',
        'web_search = "disabled"',
        'check_for_update_on_startup = false',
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
    (codex_home / "config.toml").write_text("\n".join(lines) + "\n", encoding="utf-8")


def check_desktop_codex():
    if os.name != "nt" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("Native Codex desktop probe requires an isolated GitHub-hosted Windows runner")
    if not shutil.which("codex"):
        raise RuntimeError("Real Codex CLI is not available on PATH")
    with tempfile.TemporaryDirectory(prefix="at-desktop-codex-", dir=os.environ["RUNNER_TEMP"]) as temporary:
        root = Path(temporary).resolve()
        home, codex_home, project = (root / name for name in ("home", "codex", "project"))
        for path in (home, codex_home, project):
            path.mkdir()
        (home / "AppData" / "Local" / "Temp").mkdir(parents=True, exist_ok=True)
        first_reference = project / "codex-first.md"
        second_reference = project / "codex-second.md"
        first_reference.write_text("# first codex reference\n", encoding="utf-8")
        second_reference.write_text("# second codex reference\n", encoding="utf-8")
        register_desktop_fixture_project(root, project)
        with ThreadingHTTPServer(("127.0.0.1", 0), DesktopCodexFixture) as model:
            model.root = root
            model.first_reference = first_reference
            model.second_reference = second_reference
            write_desktop_codex_config(codex_home, project, model.server_port)
            model_thread = Thread(target=model.serve_forever)
            model_thread.start()
            try:
                env = {key: value for key, value in os.environ.items()
                       if not key.startswith(("ANTHROPIC_", "CLAUDE_CODE_", "OPENAI_", "CODEX_"))
                       and key not in ("CLAUDECODE", "CI", "WEBVIEW2_USER_DATA_FOLDER")}
                env.update(
                    HOME=str(home), USERPROFILE=str(home), CODEX_HOME=str(codex_home),
                    CODEX_APP_SERVER_DISABLE_MANAGED_CONFIG="1",
                    NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost",
                    AGENTTERM_DAEMON_DATA_DIR=str(root), AGENTTERM_NATIVE_ACCEPTANCE_EXIT="1",
                    WEBVIEW2_USER_DATA_FOLDER=str(root / "webview"),
                )
                try:
                    subprocess.run([*desktop_probe_script(root), "-CodexOnly"],
                                   env=env, check=True, timeout=240)
                except subprocess.CalledProcessError as error:
                    markers = [
                        marker for marker in (
                            "codex-early", "codex-context-error", "codex-unexpected", "codex-stream-error",
                            "codex-first", "codex-second",
                        ) if (root / marker).exists()
                    ]
                    diagnostics = codex_failure_diagnostics(
                        root, codex_home, markers, error.returncode,
                    )
                    print(diagnostics, flush=True)
                    raise RuntimeError(diagnostics) from None
                if (root / "codex-early").exists():
                    raise RuntimeError("Codex submitted a project reference before Enter")
                if not all((root / marker).is_file() for marker in ("codex-first", "codex-second")):
                    raise RuntimeError("Codex did not complete both desktop reference turns")
                if ((root / "codex-context-error").exists() or (root / "codex-unexpected").exists()
                        or (root / "codex-stream-error").exists()):
                    raise RuntimeError("Codex did not preserve separate user turns and the first assistant reply")
                print("Windows installed desktop sent two Codex file references through the real CLI", flush=True)
            finally:
                model.shutdown()
                model_thread.join()


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    if sys.argv[1:] == ["--desktop-data"]:
        check_desktop_data()
        return
    if sys.argv[1:] == ["--desktop-min-window"]:
        check_desktop_min_window()
        return
    if sys.argv[1:] == ["--desktop-reference"]:
        check_desktop_reference()
        return
    if sys.argv[1:] == ["--desktop-codex"]:
        check_desktop_codex()
        return
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("codex", type=Path)
    parser.add_argument("claude", type=Path)
    parser.add_argument("--managed-delivery-only", action="store_true")
    args = parser.parse_args()
    codex = args.codex.resolve(strict=True)
    claude = args.claude.resolve(strict=True)
    if not args.managed_delivery_only:
        probe = rust_probe_binary()
        check_codex(codex, probe)
        check_claude(claude, probe)
        check_claude(claude, probe, interactive=True)
    check_managed_delivery(codex, claude)


if __name__ == "__main__":
    main()
