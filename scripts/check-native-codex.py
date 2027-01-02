"""Exercise real Codex and Claude CLIs with isolated loopback model fixtures."""

import argparse
from contextlib import contextmanager
import csv
from hashlib import sha256
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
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

    @staticmethod
    def is_codex_thread_title_request(request, messages):
        client_metadata = request.get("client_metadata")
        if not isinstance(client_metadata, dict):
            return False
        metadata = client_metadata.get("x-codex-turn-metadata")
        if isinstance(metadata, str):
            try:
                metadata = json.loads(metadata)
            except (TypeError, ValueError):
                return False
        if not isinstance(metadata, dict) or metadata.get("thread_source") != "thread_title":
            return False
        if request.get("tools") not in (None, []):
            return False
        text = request.get("text")
        text_format = text.get("format") if isinstance(text, dict) else None
        schema = text_format.get("schema") if isinstance(text_format, dict) else None
        properties = schema.get("properties") if isinstance(schema, dict) else None
        title = properties.get("title") if isinstance(properties, dict) else None
        required = schema.get("required") if isinstance(schema, dict) else None
        if not (
            isinstance(text_format, dict)
            and text_format.get("type") == "json_schema"
            and text_format.get("name") == "codex_output_schema"
            and text_format.get("strict") is True
            and isinstance(schema, dict)
            and schema.get("type") == "object"
            and schema.get("additionalProperties") is False
            and isinstance(required, list)
            and "title" in required
            and isinstance(title, dict)
            and title.get("type") == "string"
            and title.get("minLength") == 1
            and title.get("maxLength") == 36
        ):
            return False
        return (
            bool(messages)
            and all(role == "user" for role, _ in messages)
            and "Generate a concise" in messages[-1][1]
            and "User prompt:" in messages[-1][1]
        )

    def handle_codex_thread_title_request(self, request, messages):
        if not self.is_codex_thread_title_request(request, messages):
            return False
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        try:
            self.write_response(json.dumps({"title": "AgentTerm Codex fixture"}))
        except ConnectionError:
            pass
        return True

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        if self.path != "/v1/responses" or not 0 < length <= 2_000_000:
            self.send_error(400)
            return
        messages = input_text(json.loads(self.rfile.read(length)))
        if "agentterm-test-interrupt-active" in messages:
            self.server.interrupt_sampling_started.touch()
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            deadline = time.monotonic() + 12
            while (
                not self.server.interrupt_returned.exists()
                and time.monotonic() < deadline
            ):
                time.sleep(0.02)
            return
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
        digest = sha256(reply.encode("utf-8")).hexdigest()[:16]
        response_id = f"resp-{digest}"
        events = [
            {"type": "response.created", "response": {"id": response_id}},
            {
                "type": "response.output_item.done",
                "item": {
                    "id": f"msg-{digest}",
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
            model.sampling_started = root / "sampling-started"
            model.steer_consumed = Event()
            model.interrupt_sampling_started = root / "interrupt-sampling-started"
            model.interrupt_returned = root / "interrupt-returned"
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
                if (
                    not model.sampling_started.exists()
                    or not model.steer_consumed.is_set()
                    or not model.interrupt_sampling_started.exists()
                    or not model.interrupt_returned.exists()
                ):
                    raise RuntimeError(
                        "the model transport did not receive active, steered, and interruptible input"
                    )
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

    def message_response_bytes(self, request, block, delta, stop_reason):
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
        return "".join(
            f"event: {event['type']}\ndata: {json.dumps(event)}\n\n"
            for event in events
        ).encode("utf-8")

    def json_message_response_bytes(self, request, content, stop_reason):
        usage = {"input_tokens": 1, "output_tokens": 1}
        message = {
            "id": "msg_fixture_" + stop_reason, "type": "message", "role": "assistant",
            "model": request["model"], "content": content, "stop_reason": stop_reason,
            "stop_sequence": None, "usage": usage,
        }
        return json.dumps(message).encode("utf-8")

    def write_response_bytes(self, request, response):
        self.send_response(200)
        content_type = "text/event-stream" if request.get("stream") is True else "application/json"
        self.send_header("Content-Type", content_type)
        self.end_headers()
        self.wfile.write(response)

    def write_text_response(self, request, answer):
        print(f"Claude fixture response: {answer}", flush=True)
        if request.get("stream") is True:
            response = self.message_response_bytes(
                request, {"type": "text", "text": ""},
                {"type": "text_delta", "text": answer}, "end_turn",
            )
        else:
            response = self.json_message_response_bytes(
                request, [{"type": "text", "text": answer}], "end_turn"
            )
        self.write_response_bytes(request, response)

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
    session_a_markers = (
        "session-a-deny",
        "session-a-continued",
        "session-a-switch",
        "session-a-after-close",
        "session-a-resumed",
    )
    marker_order = (
        "session-a-deny",
        "session-b-pending",
        "session-a-continued",
        "session-b",
        "session-a-switch",
        "session-a-after-close",
        "session-a-resumed",
    )
    def request_write(self, request, tool_id, path, content):
        self.write_response_bytes(request, self.request_write_bytes(request, tool_id, path, content))

    def request_write_bytes(self, request, tool_id, path, content):
        fields = {"file_path": str(path), "content": content}
        if request.get("stream") is True:
            return self.message_response_bytes(
                request, {"type": "tool_use", "id": tool_id, "name": "Write", "input": {}},
                {"type": "input_json_delta", "partial_json": json.dumps(fields)}, "tool_use",
            )
        return self.json_message_response_bytes(
            request, [{"type": "tool_use", "id": tool_id, "name": "Write", "input": fields}],
            "tool_use",
        )

    def tool_results(self, request, tool_id):
        return [block for message in request["messages"] if message["role"] == "user"
                for block in self.text_blocks(message["content"])
                if block.get("type") == "tool_result" and block.get("tool_use_id") == tool_id]

    def latest_tool_results(self, request, tool_id):
        if not request.get("messages"):
            return []
        latest = request["messages"][-1]
        if latest.get("role") != "user":
            return []
        return [
            block for block in self.text_blocks(latest.get("content", []))
            if block.get("type") == "tool_result" and block.get("tool_use_id") == tool_id
        ]

    @staticmethod
    def normalize_path(text):
        return text.replace("/", "\\")

    @staticmethod
    def conversation_fingerprint(request):
        canonical = json.dumps(
            request.get("messages", []), sort_keys=True, separators=(",", ":"), ensure_ascii=True
        ).encode("utf-8")
        return sha256(canonical).hexdigest()

    def prompt_messages(self, request):
        messages = []
        for message in request["messages"]:
            if message["role"] != "user":
                continue
            text = "\n".join(
                block.get("text", "")
                for block in self.text_blocks(message["content"])
                if block.get("type") == "text"
            )
            messages.append(self.normalize_path(text))
        return messages

    def marker_occurrences(self, request):
        counts = {marker: 0 for marker in self.server.session_references}
        for message in self.prompt_messages(request):
            for marker, path in self.server.session_references.items():
                if self.normalize_path(path) in message:
                    counts[marker] += 1
        return counts

    def reference_message_count(self, request):
        reference = self.normalize_path(self.server.reference)
        return sum(1 for message in self.prompt_messages(request) if reference in message)

    def marker_in_text(self, text):
        normalized = self.normalize_path(text)
        matches = {
            marker for marker, path in self.server.session_references.items()
            if self.normalize_path(path) in normalized
        }
        if not matches:
            return None
        if len(matches) != 1:
            return "__invalid__"
        return next(iter(matches))

    @staticmethod
    def message_text(message):
        return "\n".join(
            block.get("text", "")
            for block in ClaudeMessagesFixture.text_blocks(message["content"])
            if block.get("type") == "text"
        )

    def current_marker(self, request):
        latest = request["messages"][-1]
        if latest.get("role") != "user":
            return None
        return self.marker_in_text(self.message_text(latest))

    def mixed_marker_error(self, request):
        for message in request["messages"]:
            if message.get("role") != "user":
                continue
            if self.marker_in_text(self.message_text(message)) == "__invalid__":
                return "a user message mixed session markers"
        return None

    def context_error(self, request, marker, expected_markers, require_approval, require_denial):
        if marker not in self.marker_order:
            return "unknown session marker"
        mixed = self.mixed_marker_error(request)
        if mixed:
            return mixed
        session_a = marker in self.session_a_markers
        counts = self.marker_occurrences(request)
        missing = [
            f"{candidate}=0"
            for candidate in self.marker_order
            if candidate in expected_markers and counts.get(candidate, 0) == 0
        ]
        duplicate = [
            f"{candidate}={counts[candidate]}"
            for candidate in self.marker_order
            if candidate in expected_markers and counts.get(candidate, 0) > 1
        ]
        unexpected = [
            f"{candidate}={counts[candidate]}"
            for candidate in self.marker_order
            if candidate not in expected_markers and counts.get(candidate, 0) > 0
        ]
        if missing or duplicate or unexpected:
            return (
                "session context did not match the expected conversation "
                f"(missing={','.join(missing) or 'none'}, "
                f"duplicate={','.join(duplicate) or 'none'}, "
                f"unexpected={','.join(unexpected) or 'none'})"
            )
        if session_a:
            if self.reference_message_count(request) != 1:
                return "first-session reference context was missing or duplicated"
        elif self.reference_message_count(request) != 0:
            return "second session inherited the first session's reference"

        approved = self.tool_results(request, self.approved_tool_id)
        denied = self.tool_results(request, self.denied_tool_id)
        if not session_a:
            if approved or denied:
                return "second session inherited a first-session tool receipt"
            return None
        if require_approval:
            if len(approved) != 1 or approved[0].get("is_error") is True:
                return "first-session approval receipt did not survive"
        elif approved:
            return "first-session approval receipt arrived before approval"
        if require_denial:
            if not self.has_denial(request, require_approval=require_approval):
                return "first-session original tool denial receipt did not survive"
        elif denied:
            return "first-session denial receipt arrived before Esc"
        return None

    def auxiliary_context_error(self, request):
        if self.server.denied_output.exists() or self.server.denied_output.is_file():
            return "rejected Write reached the project"
        counts = self.marker_occurrences(request)
        session_a_seen = any(counts.get(marker, 0) for marker in self.session_a_markers)
        session_b_seen = any(
            counts.get(marker, 0) for marker in self.marker_order
            if marker not in self.session_a_markers
        )
        if session_a_seen and session_b_seen:
            return "session context crossed tab boundaries"
        reference_count = self.reference_message_count(request)
        if session_b_seen and reference_count != 0:
            return "second session inherited the first session's reference"
        if session_a_seen and reference_count > 1:
            return "first-session reference context was duplicated"
        for marker in self.marker_order:
            if counts.get(marker, 0) and not (self.server.root / f"{marker}-submit").is_file():
                return "desktop submission was missing for the session marker"

        approved = self.tool_results(request, self.approved_tool_id)
        denied = self.tool_results(request, self.denied_tool_id)
        if session_b_seen:
            if approved or denied:
                return "second session inherited a first-session tool receipt"
        else:
            if denied and (
                not (self.server.root / "deny").is_file()
                or len(denied) != 1 or denied[0].get("is_error") is not True
                or not self.has_denial(request, require_approval=bool(approved))
            ):
                return "first-session denial receipt was premature or malformed"
            if approved and (
                not (self.server.root / "approve").is_file()
                or len(approved) != 1 or approved[0].get("is_error") is True
            ):
                return "first-session approval receipt was premature or malformed"
        return None

    def reject(self, marker, reason):
        safe_marker = marker if marker in self.marker_order else "request"
        print(f"Claude desktop pending isolation rejected {safe_marker}: {reason}", flush=True)
        (self.server.root / "session-isolation-error").touch()
        self.send_error(400)

    def marker_preconditions_error(self, marker):
        root = self.server.root
        index = self.marker_order.index(marker)
        required = self.marker_order[:index]
        required_files = {
            "session-a-deny": ("accepted",),
            "session-a-continued": ("deny",),
            "session-a-after-close": ("session-b-closed",),
        }.get(marker, ())
        if not all((root / name).is_file() for name in required):
            return "required prior marker was missing"
        if not all((root / name).is_file() for name in required_files):
            return "required native action was missing"
        later = self.marker_order[index + 1:]
        if any((root / name).exists() for name in later):
            return "a later marker appeared before this stage"
        if marker == "session-b-pending" and (
            self.server.denied_output.exists()
            or any((root / name).exists() for name in (
                "deny", "denial-receipt", "approval-error", "denial-error",
                "session-isolation-error",
            ))
        ):
            return "first-session pending state changed before second-session input"
        return None

    def report_marker_request(self, request, marker, has_write):
        counts = self.marker_occurrences(request)
        if marker == "__invalid__":
            safe_marker = "invalid"
            current_count = sum(counts.values())
        else:
            safe_marker = marker if marker in self.marker_order else "invalid"
            current_count = counts.get(marker, 0)
        duplicate_count = sum(max(0, count - 1) for count in counts.values())
        print(
            f"Claude desktop request marker={safe_marker} "
            f"hasWrite={str(has_write).lower()} stream={str(request.get('stream') is True).lower()} "
            f"markerCount={current_count} duplicateMarkerCount={duplicate_count}",
            flush=True,
        )

    def report_auxiliary_request(self, request):
        counts = self.marker_occurrences(request)
        a_count = sum(counts.get(marker, 0) for marker in self.session_a_markers)
        b_count = sum(
            counts.get(marker, 0) for marker in self.marker_order
            if marker not in self.session_a_markers
        )
        print(
            f"Claude desktop auxiliary request hasWrite=false "
            f"stream={str(request.get('stream') is True).lower()} "
            f"markerA={a_count} markerB={b_count}",
            flush=True,
        )

    def handle_auxiliary(self, request):
        self.report_auxiliary_request(request)
        error = self.auxiliary_context_error(request)
        if error:
            self.reject("request", error)
            return
        self.write_text_response(request, "AT-NATIVE-AUXILIARY")

    def write_marker_main_response(self, request, marker):
        if marker == "session-a-deny":
            self.request_write(
                request, self.denied_tool_id, self.server.denied_output, "must not be written"
            )
        else:
            self.write_text_response(request, "Confirmed " + marker)

    def handle_marker(self, request, marker, has_write):
        root = self.server.root
        with self.server.marker_lock:
            self.report_marker_request(request, marker, has_write)
            counts = self.marker_occurrences(request)
            if counts.get(marker, 0) != 1:
                self.reject(marker, "session marker must appear exactly once in a user message")
                return
            if not (root / f"{marker}-submit").is_file():
                self.reject(marker, "desktop submission was missing for the session marker")
                return
            session_a = marker in self.session_a_markers
            index = self.marker_order.index(marker)
            allowed = tuple(
                candidate for candidate in self.marker_order[:index + 1]
                if (candidate in self.session_a_markers) == session_a
            )
            preconditions = self.marker_preconditions_error(marker)
            if preconditions:
                self.reject(marker, preconditions)
                return
            require_approval = session_a
            require_denial = session_a and marker != "session-a-deny"
            error = self.context_error(request, marker, allowed, require_approval, require_denial)
            if error:
                self.reject(marker, error)
                return

            conversation = self.conversation_fingerprint(request)
            accepted = self.server.marker_results.get(marker)
            if accepted is not None:
                if not (root / marker).is_file():
                    self.reject(marker, "verified main result was missing its stage marker")
                    return
                if accepted["conversation"] != conversation:
                    self.reject(marker, "same marker was submitted in a different conversation context")
                    return
                print(f"Claude fixture same-turn replay: {marker} kind={accepted['kind']}", flush=True)
                if accepted["kind"] == "write":
                    self.write_text_response(request, "AT-NATIVE-REPLAY-NO-TOOL")
                else:
                    self.write_text_response(request, "Confirmed " + marker)
                return
            if (root / marker).exists():
                self.reject(marker, "stage marker existed without a verified main request")
                return

            self.write_marker_main_response(request, marker)
            if marker == "session-a-continued":
                (root / "denial-receipt").touch()
            (root / marker).touch()
            self.server.marker_results[marker] = {
                "conversation": conversation,
                "kind": "write" if marker == "session-a-deny" else "text",
            }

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
        root = self.server.root
        has_write = any(tool.get("name") == "Write" for tool in request.get("tools", []))
        if not has_write:
            self.handle_auxiliary(request)
            return

        marker = self.current_marker(request)
        if marker == "__invalid__":
            self.report_marker_request(request, marker, has_write)
            self.reject(marker, "request mixed multiple session markers")
            return
        if marker:
            self.handle_marker(request, marker, has_write)
            return

        denied_results = self.latest_tool_results(request, self.denied_tool_id)
        approved_results = self.latest_tool_results(request, self.approved_tool_id)
        if denied_results:
            if not (root / "deny").is_file() or self.server.denied_output.exists():
                (root / "denial-error").touch()
                self.send_error(400)
                return
            if not (root / "session-a-deny").is_file() or not (root / "session-b-pending").is_file():
                self.reject("session-a-deny", "first-session denial arrived outside the required pending window")
                return
            error = self.context_error(
                request, "session-a-deny", ("session-a-deny",), True, True
            )
            if error:
                self.reject("session-a-deny", error)
                return
            self.write_text_response(request, "Write declined")
            (root / "denial-receipt").touch()
            return
        if approved_results:
            counts = self.marker_occurrences(request)
            if ((not (root / "approve").is_file()) or len(approved_results) != 1
                    or approved_results[0].get("is_error") is True
                    or any(counts.values()) or self.reference_message_count(request) == 0):
                (root / "approval-error").touch()
                self.send_error(400)
                return
            self.write_text_response(request, "AT-NATIVE-APPROVAL-FIXTURE")
            (root / "accepted").touch()
            return

        if self.reference_message_count(request) == 0:
            self.send_error(400)
            return
        if not (root / "submit").is_file():
            (root / "early").touch()
            self.send_error(400)
            return
        with self.server.resource_lock:
            if not (root / "active-model-request").exists():
                (root / "active-model-request").touch()
                deadline = time.monotonic() + 25
                while not (root / "active-resource-sampled").is_file():
                    if time.monotonic() >= deadline:
                        (root / "resource-timeout").touch()
                        self.send_error(503)
                        return
                    time.sleep(0.1)
        self.request_write(request, self.approved_tool_id, self.server.output, "approved desktop fixture")
        (root / "received").touch()


class DesktopCodexFixture(ResponsesFixture):
    first_reply = "AT-DESKTOP-CODEX-FIRST-REPLY"
    second_reply = "AT-DESKTOP-CODEX-SECOND-REPLY"
    third_reply = "AT-DESKTOP-CODEX-THIRD-REPLY"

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
        if self.handle_codex_thread_title_request(request, messages):
            return
        first_path = normalize_reference_message(str(self.server.first_reference))
        second_path = normalize_reference_message(str(self.server.second_reference))
        third_path = normalize_reference_message(str(self.server.third_reference))
        first_users = [
            (index, text) for index, (role, text) in enumerate(messages)
            if role == "user" and normalize_reference_message(text) == first_path
        ]
        second_users = [
            (index, text) for index, (role, text) in enumerate(messages)
            if role == "user" and normalize_reference_message(text) == second_path
        ]
        third_users = [
            (index, text) for index, (role, text) in enumerate(messages)
            if role == "user" and normalize_reference_message(text) == third_path
        ]
        last_message = messages[-1] if messages else None

        if third_users:
            first_assistants = [
                index for index, (role, text) in enumerate(messages)
                if role == "assistant" and text.strip() == self.first_reply
            ]
            second_assistants = [
                index for index, (role, text) in enumerate(messages)
                if role == "assistant" and text.strip() == self.second_reply
            ]
            if not (self.server.root / "codex-third-submit").is_file():
                self.touch("codex-early")
                self.send_error(400)
                return
            if (not (self.server.root / "codex-first").is_file()
                    or not (self.server.root / "codex-second").is_file()
                    or not (self.server.root / "codex-resume-verified").is_file()
                    or len(first_users) != 1 or len(first_assistants) != 1
                    or len(second_users) != 1 or len(second_assistants) != 1
                    or len(third_users) != 1
                    or (self.server.root / "codex-third").exists()
                    or last_message != ("user", third_users[0][1])
                    or min(index for index, _ in first_users) >= min(first_assistants)
                    or min(first_assistants) >= min(index for index, _ in second_users)
                    or min(index for index, _ in second_users) >= min(second_assistants)
                    or min(second_assistants) >= min(index for index, _ in third_users)):
                self.touch("codex-context-error")
                self.send_error(400)
                return
            if not self.send_reply(self.third_reply):
                self.touch("codex-stream-error")
                return
            self.touch("codex-third")
            return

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


class DesktopCodexRecoveryFixture(ResponsesFixture):
    before_reply = "AT-DESKTOP-CODEX-RECOVERY-BEFORE-REPLY"
    after_reply = "AT-DESKTOP-CODEX-RECOVERY-AFTER-REPLY"

    def touch(self, name):
        (self.server.root / name).touch()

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
        if self.handle_codex_thread_title_request(request, messages):
            return
        before = normalize_reference_message(str(self.server.before_reference))
        after = normalize_reference_message(str(self.server.after_reference))
        before_users = [
            (index, text) for index, (role, text) in enumerate(messages)
            if role == "user" and normalize_reference_message(text) == before
        ]
        after_users = [
            (index, text) for index, (role, text) in enumerate(messages)
            if role == "user" and normalize_reference_message(text) == after
        ]
        last_message = messages[-1] if messages else None
        if after_users:
            if ((self.server.root / "recovery-explicit-confirm").exists() is False
                    or (self.server.root / "recovery-native-resume").exists() is False):
                self.touch("recovery-auto-retry")
                self.send_error(409)
                return
            if not (self.server.root / "codex-recovery-after-submit").is_file():
                self.touch("recovery-early")
                self.send_error(400)
                return
            if (len(before_users) != 1 or len(after_users) != 1
                    or last_message != ("user", after_users[0][1])
                    or min(index for index, _ in before_users)
                    >= min(index for index, _ in after_users)):
                self.touch("recovery-context-error")
                self.send_error(400)
                return
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            self.write_response(self.after_reply)
            self.touch("recovery-after")
            return
        if before_users:
            if not (self.server.root / "codex-recovery-before-submit").is_file():
                self.touch("recovery-early")
                self.send_error(400)
                return
            if (self.server.root / "recovery-long-active").exists():
                self.touch("recovery-auto-retry")
                self.send_error(409)
                return
            self.touch("recovery-long-active")
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            deadline = time.monotonic() + 120
            try:
                while not (self.server.root / "recovery-crash-requested").exists():
                    if time.monotonic() >= deadline:
                        self.touch("recovery-long-timeout")
                        return
                    self.wfile.write(b": long-running\n\n")
                    self.wfile.flush()
                    time.sleep(0.2)
                while True:
                    self.wfile.write(b": crash-pending\n\n")
                    self.wfile.flush()
                    time.sleep(0.1)
            except (ConnectionError, OSError):
                self.touch("recovery-disconnected")
                return
        self.touch("recovery-unexpected")
        self.send_error(400)


class DesktopCodexApprovalFixture(ResponsesFixture):
    approval_call_id = "call_desktop_codex_approval"
    cancel_call_id = "call_desktop_codex_cancel"
    approval_reply = "AT-DESKTOP-CODEX-APPROVAL-REPLY"
    continue_reply = "AT-DESKTOP-CODEX-CONTINUE-REPLY"
    tool_marker = "AT-DESKTOP-CODEX-TOOL-EXECUTED"

    def touch(self, name):
        (self.server.root / name).touch()

    @staticmethod
    def function_calls(payload, call_id):
        return [
            item for item in payload.get("input", [])
            if isinstance(item, dict)
            and item.get("type") == "function_call"
            and item.get("call_id") == call_id
            and item.get("name") == "exec_command"
        ]

    @staticmethod
    def function_outputs(payload, call_id):
        outputs = []
        for item in payload.get("input", []):
            if not (isinstance(item, dict)
                    and item.get("type") == "function_call_output"
                    and item.get("call_id") == call_id):
                continue
            output = item.get("output", "")
            outputs.append(output if isinstance(output, str) else json.dumps(output))
        return outputs

    @staticmethod
    def reference_messages(messages, path):
        expected = normalize_reference_message(str(path))
        return [
            index for index, (role, text) in enumerate(messages)
            if role == "user" and normalize_reference_message(text) == expected
        ]

    @staticmethod
    def reply_messages(messages, reply):
        return [
            index for index, (role, text) in enumerate(messages)
            if role == "assistant" and text.strip() == reply
        ]

    def send_tool_call(self, call_id, command, justification):
        arguments = json.dumps({
            "cmd": command,
            "workdir": str(self.server.project).removeprefix("\\\\?\\"),
            "yield_time_ms": 10000,
            "sandbox_permissions": "require_escalated",
            "justification": justification,
        })
        response_id = f"resp-{call_id}"
        events = [
            {"type": "response.created", "response": {"id": response_id}},
            {
                "type": "response.output_item.done",
                "item": {
                    "type": "function_call",
                    "call_id": call_id,
                    "name": "exec_command",
                    "arguments": arguments,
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
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        try:
            for event in events:
                self.wfile.write(f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode())
        except ConnectionError:
            return False
        return True

    def has_cancellation_receipt(self, output):
        normalized = output.casefold()
        return "aborted by user" in normalized

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        if self.path.split("?", 1)[0] != "/v1/responses" or not 0 < length <= 2_000_000:
            self.send_error(400)
            return
        try:
            payload = json.loads(self.rfile.read(length))
        except (TypeError, ValueError):
            self.send_error(400)
            return
        messages = response_messages(payload)
        if self.handle_codex_thread_title_request(payload, messages):
            return
        last_message = messages[-1] if messages else None
        approval_users = self.reference_messages(messages, self.server.approval_reference)
        cancel_users = self.reference_messages(messages, self.server.cancel_reference)
        continue_users = self.reference_messages(messages, self.server.continue_reference)
        approval_assistants = self.reply_messages(messages, self.approval_reply)
        approval_calls = self.function_calls(payload, self.approval_call_id)
        cancel_calls = self.function_calls(payload, self.cancel_call_id)
        approval_outputs = self.function_outputs(payload, self.approval_call_id)
        cancel_outputs = self.function_outputs(payload, self.cancel_call_id)
        turn_aborted = any(
            role == "user" and "<turn_aborted>" in text
            for role, text in messages
        )

        if continue_users:
            order = [
                approval_users[0] if len(approval_users) == 1 else -1,
                approval_assistants[0] if len(approval_assistants) == 1 else -1,
                cancel_users[0] if len(cancel_users) == 1 else -1,
                continue_users[0] if len(continue_users) == 1 else -1,
            ]
            approval_output_ok = (
                len(approval_outputs) == 1 and self.tool_marker in approval_outputs[0]
            )
            cancel_output_ok = (
                len(cancel_outputs) == 1 and self.has_cancellation_receipt(cancel_outputs[0])
            )
            files_ok = (
                self.server.approval_output.is_file()
                and self.server.approval_output.read_text(encoding="utf-8")
                == self.server.approval_content
                and not self.server.cancel_output.exists()
            )
            distinct_calls = self.approval_call_id != self.cancel_call_id
            continue_submit = (self.server.root / "codex-continue-submit").is_file()
            cancel_key = (self.server.root / "codex-cancel-key").is_file()
            continue_absent = not (self.server.root / "codex-continue").exists()
            order_ok = order == sorted(order) and -1 not in order
            last_continue = last_message == ("user", messages[continue_users[0]][1])
            if not (distinct_calls
                    and continue_submit and cancel_key
                    and len(approval_calls) == 1 and len(cancel_calls) == 1
                    and approval_output_ok and cancel_output_ok and turn_aborted and files_ok
                    and order_ok and last_continue and continue_absent):
                print(
                    "Codex approval continuation mismatch: "
                    f"users=({len(approval_users)},{len(approval_assistants)},"
                    f"{len(cancel_users)},{len(continue_users)}) "
                    f"calls=({len(approval_calls)},{len(cancel_calls)}) "
                    f"outputs=({len(approval_outputs)},{len(cancel_outputs)}) "
                    f"distinct_calls={distinct_calls} continue_submit={continue_submit} "
                    f"cancel_key={cancel_key} turn_aborted={turn_aborted} "
                    f"approval_output_ok={approval_output_ok} cancel_output_ok={cancel_output_ok} "
                    f"files_ok={files_ok} order_ok={order_ok} last_continue={last_continue} "
                    f"continue_absent={continue_absent}",
                    flush=True,
                )
                self.touch("codex-context-error")
                self.send_error(400)
                return
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            try:
                self.write_response(self.continue_reply)
            except ConnectionError:
                self.touch("codex-stream-error")
                return
            self.touch("codex-continue")
            return

        if cancel_users:
            if (not (self.server.root / "codex-cancel-trigger-submit").is_file()
                    or len(approval_users) != 1 or len(approval_assistants) != 1
                    or len(cancel_users) != 1 or len(approval_outputs) != 1
                    or len(approval_calls) != 1
                    or not (self.tool_marker in approval_outputs[0])
                    or not self.server.approval_output.is_file()
                    or self.server.cancel_output.exists()
                    or last_message != ("user", messages[cancel_users[0]][1])
                    or not (approval_users[0] < approval_assistants[0] < cancel_users[0])):
                self.touch("codex-context-error")
                self.send_error(400)
                return
            if not self.send_tool_call(
                self.cancel_call_id,
                self.server.cancel_command,
                "AgentTerm desktop cancellation fixture",
            ):
                self.touch("codex-stream-error")
                return
            self.touch("codex-cancel-requested")
            return

        if approval_outputs:
            if not (self.server.root / "codex-approval-key").is_file():
                self.touch("codex-approval-error")
                self.send_error(400)
                return
            approval_output_ok = (
                len(approval_outputs) == 1 and self.tool_marker in approval_outputs[0]
            )
            files_ok = (
                self.server.approval_output.is_file()
                and self.server.approval_output.read_text(encoding="utf-8")
                == self.server.approval_content
                and not self.server.cancel_output.exists()
            )
            if not (approval_output_ok and files_ok and len(approval_calls) == 1
                    and len(approval_users) == 1 and len(cancel_users) == 0
                    and not (self.server.root / "codex-approved").exists()):
                self.touch("codex-approval-error")
                self.send_error(400)
                return
            self.send_response(200)
            self.send_header("Content-Type", "text/event-stream")
            self.end_headers()
            try:
                self.write_response(self.approval_reply)
            except ConnectionError:
                self.touch("codex-stream-error")
                return
            self.touch("codex-approved")
            return

        if approval_users:
            if (not (self.server.root / "codex-approval-trigger-submit").is_file()
                    or len(approval_users) != 1 or len(cancel_users) != 0
                    or last_message != ("user", messages[approval_users[0]][1])
                    or self.server.approval_output.exists()
                    or self.server.cancel_output.exists()):
                self.touch("codex-context-error")
                self.send_error(400)
                return
            if not self.send_tool_call(
                self.approval_call_id,
                self.server.approval_command,
                "AgentTerm desktop approval fixture",
            ):
                self.touch("codex-stream-error")
                return
            self.touch("codex-approval-requested")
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


class WindowsTeamClaudeFixture(ClaudeMessagesFixture):
    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        if self.path.split("?", 1)[0] != "/v1/messages" or not 0 < length <= 2_000_000:
            self.send_error(400)
            return
        try:
            request = json.loads(self.rfile.read(length))
            prompt = "\n".join(sorted(self.user_prompts(request)))
            reply = build_team_fixture_report(prompt, self.server)
        except (KeyError, TypeError, ValueError, RuntimeError) as error:
            self.server.team_errors.append(str(error))
            print(f"Windows team Claude fixture rejected a request: {error}", flush=True)
            self.send_error(400)
            return
        self.write_text_response(request, reply if reply is not None else "AT-TEAM-CLAUDE-IDLE")


class WindowsTeamCodexFixture(ResponsesFixture):
    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0"))
        if self.path.split("?", 1)[0] != "/v1/responses" or not 0 < length <= 2_000_000:
            self.send_error(400)
            return
        try:
            request = json.loads(self.rfile.read(length))
            prompt = "\n".join(sorted(input_text(request)))
            reply = build_team_fixture_report(prompt, self.server)
        except (KeyError, TypeError, ValueError, RuntimeError) as error:
            self.server.team_errors.append(str(error))
            print(f"Windows team Codex fixture rejected a request: {error}", flush=True)
            self.send_error(400)
            return
        print(f"Windows Codex fixture response: {reply}", flush=True)
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        self.write_response(reply if reply is not None else "AT-TEAM-CODEX-IDLE")


def check_team_fixture_calls(calls):
    source_calls = [call for call in calls if call.get("goal") == SOURCE_PLAN_GOAL]
    second_calls = [call for call in calls if call.get("goal") == SECOND_PROJECT_GOAL]
    if len(source_calls) + len(second_calls) != len(calls):
        goals = [call.get("goal") for call in calls]
        raise RuntimeError(f"Unexpected team fixture goals: {goals!r}")
    expected_steps = ["planner", "agent-1", "team-reviewer", "team-reviewer"]
    actual_steps = [call["stepId"] for call in source_calls]
    if actual_steps != expected_steps:
        raise RuntimeError(f"Automatic team CLI calls differed from the expected retry-only review: {actual_steps!r}")
    planner, agent, first_review, retry_review = source_calls
    if (
        planner["returnedStatus"] != "ready"
        or agent["returnedStatus"] != "ready"
    ):
        raise RuntimeError("Planner or ordered worker did not receive the expected status")
    if (
        first_review["returnedStatus"] != "pass"
        or first_review["canPass"] is not False
        or first_review["pendingCount"] != 2
        or first_review["blockerCount"] < 1
        or first_review["latestReportIndex"] != 0
        or first_review["diagnosticRequired"] is not True
        or first_review["historyCount"] != 0
        or first_review["qaCount"] != 0
    ):
        raise RuntimeError(f"Initial reviewer fixture did not receive the pending report and deliberately return pass: {first_review!r}")
    if (
        retry_review["returnedStatus"] != "pass"
        or retry_review["canPass"] is not True
        or retry_review["pendingCount"] != 0
        or retry_review["blockerCount"] != 0
        or retry_review["latestReportIndex"] != 1
        or retry_review["diagnosticRequired"] is not True
        or retry_review["historyCount"] != 1
        or retry_review["qaCount"] != 1
        or retry_review["replyCount"] != 1
        or retry_review["dispatchId"] == first_review["dispatchId"]
    ):
        raise RuntimeError(f"Retried reviewer fixture did not receive only the new complete report and reply: {retry_review!r}")
    second_steps = [call["stepId"] for call in second_calls]
    if second_steps != ["planner", "agent-1", "team-reviewer"]:
        raise RuntimeError(
            f"Second project team CLI calls differed from the expected independent flow: {second_steps!r}"
        )
    second_planner, second_agent, second_review = second_calls
    if (
        second_planner["returnedStatus"] != "ready"
        or second_agent["returnedStatus"] != "ready"
        or second_review["returnedStatus"] != "blocked"
        or second_review["canPass"] is not None
        or second_review["diagnosticRequired"] is not None
        or second_review["pendingCount"] != 0
        or second_review["blockerCount"] != 0
        or second_review["latestReportIndex"] is not None
        or second_review["historyCount"] != 0
        or second_review["qaCount"] != 0
        or second_review["replyCount"] != 0
    ):
        raise RuntimeError(
            f"Second project team fixture did not remain independent of diagnostic review: {second_review!r}"
        )


def print_desktop_team_failure(root, cli_name, model):
    print(
        f"Windows {cli_name} team fixture calls after failure: "
        f"{[call['stepId'] for call in model.team_calls]}",
        flush=True,
    )
    documents = sorted(root.rglob("agentterm-task-*-*.log"))
    categories = sorted({
        path.parent.name if path.parent.name == "daemon" else "other"
        for path in documents
    })
    print(
        f"Windows {cli_name} team documents: count={len(documents)} "
        f"categories={categories}",
        flush=True,
    )
    for path in documents:
        try:
            lines = path.read_text(encoding="utf-8").splitlines()
            if len(lines) < 2:
                continue
            document = json.loads(lines[-1]).get("document", {})
            events = [event for event in document.get("events", []) if event.get("stepId")]
            print(
                f"Windows {cli_name} document team events: count={len(events)}",
                flush=True,
            )
            for last in events[-3:]:
                print(
                    f"Windows {cli_name} team event: "
                    f"state={last.get('state')} step={last.get('stepId')} "
                    f"summary={str(last.get('summary', ''))[:240]}",
                    flush=True,
                )
        except (OSError, TypeError, ValueError):
            continue
    for ledger in sorted(root.rglob("agentterm-main-task-ledger.log")):
        try:
            lines = ledger.read_text(encoding="utf-8").splitlines()
            if not lines:
                raise RuntimeError("Task ledger was empty")
            header_version = parse_ledger_header(lines[0])
            record = parse_ledger_record(lines[-1].split("\t"), header_version)
            print(f"Windows {cli_name} ledger phase: {record['phase']}", flush=True)
        except (OSError, IndexError, ValueError, RuntimeError) as error:
            print(f"Windows {cli_name} ledger phase unavailable: {error}", flush=True)
            continue


def register_desktop_fixture_project(root, project, extra_projects=()):
    projects = []
    for candidate in (project, *extra_projects):
        canonical = str(candidate)
        prefix = "\\\\?\\"
        if not canonical.startswith(prefix):
            canonical = prefix + canonical
        projects.append({
            "id": canonical,
            "path": canonical,
            "name": candidate.name,
        })
    (root / "agentterm-projects.json").write_text(json.dumps({
        "schema": 1, "projects": projects,
    }), encoding="utf-8")
    (root / "agentterm-projects.json.lock").touch()


def desktop_probe_script(root):
    # Windows PowerShell 5.1 needs a UTF-8 BOM for the localized UI names.
    script = root / "native-probe.ps1"
    source = Path(__file__).with_name("check-native-file-reference.ps1")
    script.write_text(source.read_text(encoding="utf-8"), encoding="utf-8-sig")
    return [
        "powershell.exe", "-NoProfile", "-STA", "-ExecutionPolicy", "Bypass",
        "-File", str(script), "-ResourceScriptDirectory", str(source.parent.resolve()),
    ]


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


TEAMBITION_FIXTURE_ORG = "tbOrg01"
TEAMBITION_FIXTURE_PROJECT = "tbProject01"
TEAMBITION_FIXTURE_TASK = "tbTask01"
TEAMBITION_FIXTURE_TITLE = "AT-TEAMBITION-SOURCE-TITLE"
TEAMBITION_FIXTURE_NOTE = "AT-TEAMBITION-SOURCE-NOTE"
SOURCE_PLAN_SCOPE = "Constant expression through isolated local gateway"
MANUAL_PLAN_GOAL = "Verify manual read-only task plan"
MANUAL_PLAN_SCOPE = "Constant expression through isolated local gateway"
SOURCE_PLAN_GOAL = "Verify Teambition read-only query evidence"
SECOND_PROJECT_GOAL = "Verify second project active task"
SECOND_PROJECT_SCOPE = "Second project independent reserved work"
QUEUED_FIRST_GOAL = "Verify FIFO queued task one"
QUEUED_SECOND_GOAL = "Verify FIFO queued task two"
QUEUED_PROMOTION_SCOPE = "Queue promotion explicit"
REPORT_CONCLUSION = "Synthetic manual conclusion based on the retained evidence"
REPORT_LIMIT_ONE = "Synthetic limit one"
REPORT_LIMIT_TWO = "Synthetic limit two"
REPORT_PENDING_ONE = "Synthetic pending item one"
REPORT_PENDING_TWO = "Synthetic pending item two"
SECOND_REPORT_CONCLUSION = "Synthetic completed conclusion after closing pending items"
SECOND_REPORT_LIMIT_ONE = "Synthetic completed limit one"
SECOND_REPORT_LIMIT_TWO = "Synthetic completed limit two"
TEAM_REVIEW_REPLY = "已生成待核实为空的最新排障报告，请仅重试最终审查。"
TEAM_REVIEW_PASS_SUMMARY = "独立最终审查通过：最新排障报告待核实为空，原生查询与报告证据已核对。"
TEAM_PROMPT_MARKER = "AgentTerm 受限团队接力"


def extract_team_prompt(text):
    if TEAM_PROMPT_MARKER not in text:
        return None
    contract_marker = "response_contract="
    materials_marker = "materials="
    contract_start = text.rfind(contract_marker)
    if contract_start < 0:
        raise RuntimeError("Team prompt was missing response_contract")
    materials_start = text.rfind(materials_marker, 0, contract_start)
    if materials_start < 0:
        raise RuntimeError("Team prompt was missing materials")
    contract_text = text[contract_start + len(contract_marker):].splitlines()[0].strip()
    materials_text = text[materials_start + len(materials_marker):contract_start].strip()
    return json.loads(contract_text), json.loads(materials_text)


def build_team_fixture_report(prompt, server):
    parsed = extract_team_prompt(prompt)
    if parsed is None:
        return None
    contract, materials = parsed
    step = contract["step_id"]
    if contract.get("version") != 2 or step not in (
        "planner",
        "agent-1",
        "team-reviewer",
    ):
        raise RuntimeError(f"Unexpected team contract: {contract!r}")
    report = dict(contract)
    report.pop("assignments", None)
    goal = materials.get("goal")
    diagnostics = materials.get("diagnosticReview")
    latest_report = diagnostics.get("latestReport") if diagnostics else None
    pending_items = latest_report.get("pendingItems", []) if latest_report else []
    backend_gate = diagnostics.get("backendGate") if diagnostics else None
    can_pass = backend_gate.get("canPass") if backend_gate else None
    diagnostic_required = diagnostics.get("required") if diagnostics else None
    blockers = backend_gate.get("blockers", []) if backend_gate else []
    qa_history = materials.get("qaHistory", [])
    if step == "planner":
        if diagnostics is not None:
            raise RuntimeError("Planner prompt unexpectedly contained diagnosticReview")
        if goal in (SOURCE_PLAN_GOAL, SECOND_PROJECT_GOAL):
            try:
                server.team_parallel_barrier.wait(240)
            except BrokenBarrierError as error:
                raise RuntimeError(
                    "Team planner barrier was interrupted before both projects arrived"
                ) from error
            reached = getattr(server, "team_barrier_reached", None)
            release = getattr(server, "team_release_path", None)
            if reached is None or release is None:
                raise RuntimeError("Team planner barrier paths were unavailable")
            reached.touch(exist_ok=True)
            deadline = time.monotonic() + 120
            while not release.exists():
                if time.monotonic() >= deadline:
                    raise RuntimeError(
                        "Team planner barrier was not released by the installed probe"
                    )
                time.sleep(0.1)
            server.team_parallel_released.set()
        report["status"] = "ready"
        report["assignments"] = [{
            "title": "核对最新排障报告与原生查询证据",
            "assignee": "报告核对员",
            "acceptance": "确认最新排障报告、原生查询证据与后端补证门禁一致。",
        }]
        report["summary"] = "规划完成：安排一名报告核对员核对排障报告与原生查询证据。"
    elif step == "agent-1":
        if diagnostics is not None:
            raise RuntimeError("Worker prompt unexpectedly contained diagnosticReview")
        report["status"] = "ready"
        report["summary"] = "已完成排障报告与原生查询证据核对，等待独立最终审查。"
    else:
        if goal == SECOND_PROJECT_GOAL:
            if diagnostics is not None or diagnostic_required is not None or can_pass is not None:
                raise RuntimeError(
                    "Second project reviewer unexpectedly contained a diagnostic gate"
                )
            report["status"] = "blocked"
            report["summary"] = "第二项目独立团队审查等待补充验收材料。"
        else:
            if not diagnostics or diagnostic_required is not True or not isinstance(can_pass, bool):
                raise RuntimeError("Final reviewer prompt lacked diagnosticReview backendGate")
            reply_answers = [
                item for item in qa_history
                if item.get("stepId") == "team-reviewer" and item.get("answer") == TEAM_REVIEW_REPLY
            ]
            if can_pass is False:
                if not pending_items or not blockers or reply_answers:
                    raise RuntimeError("Initial reviewer fixture did not receive the pending report gate")
                # Deliberately misreport pass; the backend must force this to blocked.
                report["status"] = "pass"
                report["summary"] = "CLI 误报通过：忽略尚未清理的待核实事项与后端门禁。"
            else:
                if pending_items or blockers or len(reply_answers) != 1:
                    raise RuntimeError("Retried reviewer fixture did not receive the complete report and reply")
                report["status"] = "pass"
                report["summary"] = TEAM_REVIEW_PASS_SUMMARY
    server.team_calls.append({
        "goal": goal,
        "stepId": step,
        "dispatchId": contract["dispatch_id"],
        "returnedStatus": report["status"],
        "canPass": can_pass,
        "pendingCount": len(pending_items),
        "blockerCount": len(blockers),
        "latestReportIndex": latest_report.get("reportIndex") if latest_report else None,
        "diagnosticRequired": diagnostic_required,
        "historyCount": len(diagnostics.get("previousReports", [])) if diagnostics else 0,
        "qaCount": len(qa_history),
        "replyCount": len([
            item for item in qa_history
            if item.get("stepId") == "team-reviewer" and item.get("answer") == TEAM_REVIEW_REPLY
        ]),
    })
    return json.dumps(report, ensure_ascii=False, separators=(",", ":"))


def build_teambition_fixture(root):
    fixture_dir = root / "teambition-bin"
    fixture_dir.mkdir()
    calls_log = root / "teambition-calls.log"
    compiler = Path(r"C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe")
    if not compiler.is_file():
        discovered = shutil.which("csc.exe")
        if not discovered:
            raise RuntimeError("Windows C# compiler is unavailable for the Teambition fixture")
        compiler = Path(discovered)
    source = fixture_dir / "TeambitionFixture.cs"
    executable = fixture_dir / "teambition-cli.exe"
    template = """using System;
using System.IO;
using System.Text;

internal static class Program
{
    private static readonly string LogPath = __LOG__;

    private static int Main(string[] args)
    {
        bool project = args.Length == 4
            && args[0] == "project"
            && args[1] == "query"
            && args[2] == "--project-id=tbProject01"
            && args[3] == "--json";
        bool tasks = args.Length == 6
            && args[0] == "project"
            && args[1] == "task-query"
            && args[2] == "--project-id=tbProject01"
            && args[3] == "--unfinished"
            && args[4] == "--page-size=5"
            && args[5] == "--json";
        File.AppendAllText(
            LogPath,
            (project || tasks ? "ok\\t" : "reject\\t") + string.Join("\\t", args) + "\\n",
            new UTF8Encoding(false));
        if (project)
        {
            Console.WriteLine("{\\"code\\":200,\\"result\\":[{\\"id\\":\\"tbProject01\\",\\"name\\":\\"AgentTerm Teambition Fixture\\",\\"organizationId\\":\\"tbOrg01\\"}]}");
            return 0;
        }
        if (tasks)
        {
            Console.WriteLine("{\\"code\\":200,\\"result\\":[{\\"id\\":\\"tbTask01\\",\\"projectId\\":\\"tbProject01\\",\\"content\\":\\"AT-TEAMBITION-SOURCE-TITLE\\",\\"note\\":\\"AT-TEAMBITION-SOURCE-NOTE\\",\\"isArchived\\":false}],\\"nextPageToken\\":null}");
            return 0;
        }
        Console.Error.WriteLine("Rejected unexpected teambition-cli invocation");
        return 2;
    }
}
"""
    source.write_text(template.replace("__LOG__", json.dumps(str(calls_log))), encoding="utf-8")
    subprocess.run(
        [str(compiler), "/nologo", "/target:exe", f"/out:{executable}", str(source)],
        check=True,
        timeout=60,
    )
    if not executable.is_file():
        raise RuntimeError("Teambition fixture did not compile")
    return fixture_dir, calls_log


def check_teambition_fixture_calls(calls_log):
    lines = calls_log.read_text(encoding="utf-8").splitlines() if calls_log.is_file() else []
    calls = [line.split("\t") for line in lines]
    expected = [
        ["ok", "project", "query", f"--project-id={TEAMBITION_FIXTURE_PROJECT}", "--json"],
        [
            "ok",
            "project",
            "task-query",
            f"--project-id={TEAMBITION_FIXTURE_PROJECT}",
            "--unfinished",
            "--page-size=5",
            "--json",
        ],
    ]
    if calls != expected:
        raise RuntimeError(f"Teambition fixture read calls differed: {calls!r}")


def decode_ledger_field(value):
    raw = bytes.fromhex(value)
    return raw.decode("utf-8")


def decode_ledger_queue(value):
    if not value:
        return []
    queue = []
    for entry in value.split(","):
        fields = entry.split(".")
        if len(fields) not in (4, 5):
            raise RuntimeError("Task ledger queue entry shape was unexpected")
        try:
            queue.append({
                "taskId": decode_ledger_field(fields[0]),
                "projectId": decode_ledger_field(fields[1]),
                "requestId": decode_ledger_field(fields[2]),
                "summary": decode_ledger_field(fields[3]),
            })
        except ValueError as error:
            raise RuntimeError("Task ledger queue entry was invalid") from error
    return queue


LEDGER_PHASES = {
    "reserved",
    "recoveredReserved",
    "running",
    "verifying",
    "waitingInput",
    "waitingApproval",
    "pausing",
    "recoveryRequired",
}


def parse_ledger_header(line):
    fields = line.split("\t")
    if (
        len(fields) != 2
        or fields[0] != "AGENTTERM_TASK_LEDGER"
        or fields[1] not in {"1", "2", "3"}
    ):
        raise RuntimeError(f"Task ledger header was unexpected: {line!r}")
    return fields[1]


def parse_ledger_record(fields, header_version):
    if header_version == "3":
        if len(fields) != 7 or fields[0] != "v3":
            raise RuntimeError("Task ledger v3 record shape was unexpected")
        try:
            revision = int(fields[1])
            int(fields[2])
            capacity = int(fields[3])
        except ValueError as error:
            raise RuntimeError("Task ledger v3 record counters were invalid") from error
        if revision <= 0 or not 1 <= capacity <= 64:
            raise RuntimeError(
                f"Task ledger v3 record counters were invalid: revision={revision}, capacity={capacity}"
            )
        active = fields[4]
        if not active:
            return {
                "revision": revision,
                "capacity": capacity,
                "active": [],
                "queue": decode_ledger_queue(fields[5]),
                "phase": "idle",
                "task": None,
            }
        slots = active.split(",")
        if not slots or len(slots) > capacity:
            raise RuntimeError(
                f"Task ledger v3 record active slots exceeded capacity {capacity}: found {len(slots)}"
            )
        parsed_slots = []
        for raw_slot in slots:
            slot = raw_slot.split(".")
            if len(slot) != 5:
                raise RuntimeError("Task ledger v3 active slot shape was unexpected")
            if slot[0] not in LEDGER_PHASES:
                raise RuntimeError(f"Task ledger v3 active slot phase was unexpected: {slot[0]!r}")
            try:
                generation = int(slot[4])
                task = decode_ledger_field(slot[1])
            except ValueError as error:
                raise RuntimeError("Task ledger v3 active slot was invalid") from error
            if generation <= 0:
                raise RuntimeError("Task ledger v3 active slot generation was invalid")
            if not task:
                raise RuntimeError("Task ledger v3 active slot task id was invalid")
            parsed_slots.append({
                "phase": slot[0],
                "task": task,
                "projectId": decode_ledger_field(slot[2]),
                "ownerId": decode_ledger_field(slot[3]),
                "generation": generation,
            })
        return {
            "revision": revision,
            "capacity": capacity,
            "active": parsed_slots,
            "queue": decode_ledger_queue(fields[5]),
            "phase": parsed_slots[0]["phase"],
            "task": parsed_slots[0]["task"],
        }
    if len(fields) != 8 or fields[0] == "v3" or not fields[0].isdigit():
        raise RuntimeError("Task ledger legacy record shape was unexpected")
    if fields[2] != "idle" and fields[2] not in LEDGER_PHASES:
        raise RuntimeError(f"Task ledger legacy record phase was unexpected: {fields[2]!r}")
    return {
        "revision": int(fields[0]),
        "capacity": 1,
        "active": (
            [{
                "phase": fields[2],
                "task": decode_ledger_field(fields[3]) if fields[2] != "idle" else None,
                "projectId": decode_ledger_field(fields[4]) if fields[2] != "idle" else None,
                "ownerId": decode_ledger_field(fields[5]) if fields[2] != "idle" else None,
                "generation": int(fields[1]),
            }]
            if fields[2] != "idle"
            else []
        ),
        "queue": decode_ledger_queue(fields[6]),
        "phase": fields[2],
        "task": decode_ledger_field(fields[3]) if fields[2] != "idle" else None,
    }


def ledger_slot(record, task_id):
    return next(
        (slot for slot in record["active"] if slot["task"] == task_id),
        None,
    )


def ledger_active_ids(record):
    return {slot["task"] for slot in record["active"]}


def ledger_queue_ids(record):
    return [item["taskId"] for item in record["queue"]]


def check_task_documents(root, project, second_project, cli_name):
    ledger_path = root / "agentterm-main-task-ledger.log"
    ledger_lines = ledger_path.read_text(encoding="utf-8").splitlines()
    if not ledger_lines:
        raise RuntimeError("Task ledger was empty")
    header_version = parse_ledger_header(ledger_lines[0])
    ledger_records = []
    for line in ledger_lines[1:]:
        if not line:
            continue
        ledger_records.append(parse_ledger_record(line.split("\t"), header_version))
    if not ledger_records:
        raise RuntimeError("Task ledger had no state records")
    registered = json.loads(
        (root / "agentterm-projects.json").read_text(encoding="utf-8")
    )
    registered_by_name = {
        item["name"]: item["id"] for item in registered["projects"]
    }
    project_id = registered_by_name[project.name]
    second_project_id = registered_by_name[second_project.name]
    if Path(project_id.removeprefix("\\\\?\\")).resolve() != project.resolve():
        raise RuntimeError("First project registration did not bind the expected directory")
    if (
        Path(second_project_id.removeprefix("\\\\?\\")).resolve()
        != second_project.resolve()
    ):
        raise RuntimeError("Second project registration did not bind the expected directory")
    if any(
        record["revision"] != index + 1
        for index, record in enumerate(ledger_records)
    ):
        raise RuntimeError("Task ledger revisions were not contiguous")

    manual_index = next(
        (
            index
            for index, record in enumerate(ledger_records)
            if len(record["active"]) == 1
            and not record["active"][0]["task"].startswith("teambition-plan:")
        ),
        None,
    )
    if manual_index is None:
        raise RuntimeError("Existing manual plan entry was not reserved through the ordinary path")
    manual_record = ledger_records[manual_index]
    manual_slot = manual_record["active"][0]
    manual_task = manual_slot["task"]
    if manual_slot["phase"] != "reserved":
        raise RuntimeError("Manual plan entry did not start from a reserved phase")
    if manual_slot["projectId"] != project_id:
        raise RuntimeError("Manual plan entry did not bind the first project")
    manual_cancel_index = next(
        (
            index
            for index in range(manual_index + 1, len(ledger_records))
            if not ledger_records[index]["active"]
        ),
        None,
    )
    if manual_cancel_index is None:
        raise RuntimeError("Manual reservation was not cancelled through the ordinary path")

    source_index = next(
        (
            index
            for index, record in enumerate(ledger_records)
            if any(
                slot["task"].startswith("teambition-plan:")
                for slot in record["active"]
            )
        ),
        None,
    )
    if source_index is None:
        raise RuntimeError("Source plan was not reserved with the dedicated task identity")
    source_record = ledger_records[source_index]
    source_slot = next(
        slot
        for slot in source_record["active"]
        if slot["task"].startswith("teambition-plan:")
    )
    source_task = source_slot["task"]
    if source_slot["phase"] != "reserved":
        raise RuntimeError("Source plan did not start from a reserved phase")
    if source_slot["projectId"] != project_id:
        raise RuntimeError("Source plan did not bind the first project")

    second_index, second_slot = next(
        (
            (index, slot)
            for index in range(source_index + 1, len(ledger_records))
            for slot in ledger_records[index]["active"]
            if slot["projectId"] == second_project_id
        ),
        (None, None),
    )
    if second_index is None or second_slot is None:
        raise RuntimeError("Second project did not occupy a second active slot")
    second_task = second_slot["task"]
    if len(ledger_records[second_index]["active"]) != 2:
        raise RuntimeError("Second project task did not coexist with the source task")

    queue_two_index = next(
        (
            index
            for index in range(second_index + 1, len(ledger_records))
            if len(ledger_records[index]["queue"]) >= 2
        ),
        None,
    )
    if queue_two_index is None:
        raise RuntimeError("Two queued tasks were not retained in FIFO order")
    queued_first, queued_second = ledger_records[queue_two_index]["queue"][:2]
    if (
        queued_first["projectId"] != project_id
        or queued_second["projectId"] != project_id
        or queued_first["summary"] != QUEUED_FIRST_GOAL
        or queued_second["summary"] != QUEUED_SECOND_GOAL
    ):
        raise RuntimeError("FIFO queue identity, summary, or project was not preserved")

    capacity_three_index = next(
        (
            index
            for index in range(queue_two_index + 1, len(ledger_records))
            if ledger_records[index]["capacity"] == 3
        ),
        None,
    )
    if capacity_three_index is None:
        raise RuntimeError("Capacity did not increase while two tasks remained active")
    capacity_three = ledger_records[capacity_three_index]
    if (
        len(capacity_three["active"]) != 2
        or ledger_queue_ids(capacity_three)
        != [queued_first["taskId"], queued_second["taskId"]]
    ):
        raise RuntimeError("Capacity increase automatically promoted a queued task")
    capacity_restored_index = next(
        (
            index
            for index in range(capacity_three_index + 1, len(ledger_records))
            if ledger_records[index]["capacity"] == 2
        ),
        None,
    )
    if capacity_restored_index is None:
        raise RuntimeError("Capacity did not return to 2 after the probe")
    if len(ledger_records[capacity_restored_index]["queue"]) != 2:
        raise RuntimeError("Capacity restoration changed FIFO queue order")

    source_release_index = next(
        (
            index
            for index in range(second_index + 1, len(ledger_records))
            if ledger_slot(ledger_records[index], source_task) is None
        ),
        None,
    )
    if source_release_index is None:
        raise RuntimeError("Automatic team flow did not release the source task on manual confirmation")
    source_release = ledger_records[source_release_index]
    if (
        not ledger_slot(source_release, second_task)
        or ledger_queue_ids(source_release)
        != [queued_first["taskId"], queued_second["taskId"]]
    ):
        raise RuntimeError("Releasing one slot disturbed the other task or FIFO queue")

    if not any(
        ledger_slot(record, source_task) is not None
        and ledger_slot(record, source_task)["phase"] in ("running", "verifying")
        and ledger_slot(record, second_task) is not None
        and ledger_slot(record, second_task)["phase"] in ("running", "verifying")
        for record in ledger_records[second_index:source_release_index]
    ):
        raise RuntimeError(
            "Two different project tasks were never concurrently running in the shared ledger"
        )

    source_phase_records = [
        ledger_records[index]
        for index in range(source_index, source_release_index)
        if ledger_slot(ledger_records[index], source_task) is not None
    ]
    source_phases = {
        ledger_slot(record, source_task)["phase"]
        for record in source_phase_records
    }
    if not {"running", "verifying", "waitingInput"}.issubset(source_phases):
        raise RuntimeError(f"Automatic team ledger phases were incomplete: {source_phases!r}")
    source_waiting_index = max(
        index
        for index in range(source_index, source_release_index)
        if ledger_slot(ledger_records[index], source_task)
        and ledger_slot(ledger_records[index], source_task)["phase"] == "waitingInput"
    )
    source_waiting_revision = ledger_records[source_waiting_index]["revision"]
    if ledger_slot(ledger_records[source_waiting_index], second_task) is None:
        raise RuntimeError("Source team progress disturbed the second project task")
    if source_release["revision"] != source_waiting_revision + 1:
        raise RuntimeError("Manual completion did not release from the final waiting revision")

    second_release_index = next(
        (
            index
            for index in range(source_release_index + 1, len(ledger_records))
            if ledger_slot(ledger_records[index], second_task) is None
        ),
        None,
    )
    if second_release_index is None:
        raise RuntimeError("Second project task was not manually ended after the source release")
    second_release = ledger_records[second_release_index]
    if (
        second_release["active"]
        or ledger_queue_ids(second_release)
        != [queued_first["taskId"], queued_second["taskId"]]
    ):
        raise RuntimeError("Releasing the second active slot auto-promoted or disturbed the queue")
    second_phase_records = [
        ledger_records[index]
        for index in range(second_index, second_release_index)
        if ledger_slot(ledger_records[index], second_task) is not None
    ]
    second_phases = {
        ledger_slot(record, second_task)["phase"]
        for record in second_phase_records
    }
    if not {"running", "verifying", "waitingInput"}.issubset(second_phases):
        raise RuntimeError(
            f"Second project team ledger phases were incomplete: {second_phases!r}"
        )
    second_waiting_index = max(
        index
        for index in range(second_index, second_release_index)
        if ledger_slot(ledger_records[index], second_task)
        and ledger_slot(ledger_records[index], second_task)["phase"] == "waitingInput"
    )
    second_waiting_revision = ledger_records[second_waiting_index]["revision"]
    if second_release["revision"] != second_waiting_revision + 1:
        raise RuntimeError("Manual end did not release from the second task's final waiting revision")

    first_queue_shrink_index = next(
        (
            index
            for index in range(second_release_index + 1, len(ledger_records))
            if len(ledger_records[index]["queue"]) < 2
        ),
        None,
    )
    if first_queue_shrink_index is None:
        raise RuntimeError("Explicit FIFO promotion did not consume the first queued task")
    promoted_record = ledger_records[first_queue_shrink_index]
    if (
        not ledger_slot(promoted_record, queued_first["taskId"])
        or ledger_queue_ids(promoted_record) != [queued_second["taskId"]]
    ):
        raise RuntimeError("Explicit promotion skipped FIFO or consumed more than one item")
    if len(promoted_record["active"]) != 1:
        raise RuntimeError("Explicit promotion did not fill exactly one released slot")

    promoted_cancel_index = next(
        (
            index
            for index in range(first_queue_shrink_index + 1, len(ledger_records))
            if ledger_slot(ledger_records[index], queued_first["taskId"]) is None
        ),
        None,
    )
    if promoted_cancel_index is None:
        raise RuntimeError("Promoted queued task was not cancelled after acceptance")
    if (
        ledger_records[promoted_cancel_index]["active"]
        or ledger_queue_ids(ledger_records[promoted_cancel_index])
        != [queued_second["taskId"]]
    ):
        raise RuntimeError("Cancelling the promoted task disturbed the remaining FIFO item")
    final_index = next(
        (
            index
            for index in range(promoted_cancel_index + 1, len(ledger_records))
            if not ledger_records[index]["active"]
            and not ledger_records[index]["queue"]
        ),
        None,
    )
    if final_index is None:
        raise RuntimeError("Remaining queued task was not cancelled through the queue entry")
    final_record = ledger_records[final_index]
    if final_record["capacity"] != 2:
        raise RuntimeError("Installed desktop did not keep main-task capacity 2 after restart")
    if final_record["phase"] != "idle" or final_record["task"] is not None:
        raise RuntimeError("Final task ledger state was not idle")

    documents = []
    for path in root.glob("agentterm-task-*.log"):
        lines = path.read_text(encoding="utf-8").splitlines()
        if not lines or lines[0] != "AGENTTERM_TASK_DOCUMENT\t1":
            raise RuntimeError(f"Invalid task document header: {path.name}")
        current = None
        for line in lines[1:]:
            if not line:
                continue
            record = json.loads(line)
            current = record["document"]
        if current is not None:
            documents.append((path, current))
    if len(documents) != 4:
        raise RuntimeError(
            f"Expected manual, source, second-project, and promoted documents, found {len(documents)}"
        )
    manual_documents = [
        (path, document) for path, document in documents
        if document.get("source") is None
        and document["plan"]["goal"] == MANUAL_PLAN_GOAL
        and document["plan"]["scope"] == MANUAL_PLAN_SCOPE
    ]
    if len(manual_documents) != 1 or manual_documents[0][1]["artifacts"]:
        raise RuntimeError("Manual plan entry document was not retained without data artifacts")
    manual_path, manual_document = manual_documents[0]
    if manual_document["plan"]["taskId"] != manual_task:
        raise RuntimeError("Manual plan entry document did not match the ordinary task ledger identity")
    if manual_document.get("manualDecisions"):
        raise RuntimeError("Cancelled manual reservation unexpectedly recorded a manual release decision")
    expected_manual_name = (
        f"agentterm-task-{sha256(manual_task.encode('utf-8')).hexdigest()}-"
        f"{manual_document['plan']['generation']}.log"
    )
    if manual_path.name != expected_manual_name:
        raise RuntimeError("Manual plan document filename did not bind its task and generation")
    second_project_documents = [
        (path, document) for path, document in documents
        if document["plan"]["goal"] == SECOND_PROJECT_GOAL
    ]
    if len(second_project_documents) != 1:
        raise RuntimeError("Second project active task document was missing or duplicated")
    _, second_document = second_project_documents[0]
    if (
        second_document["plan"]["taskId"] != second_task
        or second_document["plan"]["projectId"] != second_project_id
        or second_document["plan"]["scope"] != SECOND_PROJECT_SCOPE
        or second_document["artifacts"]
        or second_document.get("evidence") is not None
    ):
        raise RuntimeError("Second project task document was not independent of data artifacts")
    second_team_events = [
        event for event in second_document.get("events", [])
        if event.get("team") is not None
    ]
    expected_second_team_events = [
        ("planner", "running"),
        ("planner", "reported"),
        ("agent-1", "running"),
        ("agent-1", "reported"),
        ("team-reviewer", "running"),
        ("team-reviewer", "blocked"),
    ]
    if [
        (event.get("stepId"), event.get("state"))
        for event in second_team_events
    ] != expected_second_team_events:
        raise RuntimeError(
            "Second project team event chain was unexpected: "
            f"{[(event.get('stepId'), event.get('state')) for event in second_team_events]!r}"
        )
    if len(second_team_events[1]["team"].get("assignments", [])) != 1:
        raise RuntimeError("Second project planner did not persist its single ordered assignment")
    second_session_hashes = []
    for event in (second_team_events[1], second_team_events[3], second_team_events[5]):
        session_hash = event["team"].get("sessionHash", "")
        if len(session_hash) != 64 or any(ch not in "0123456789abcdef" for ch in session_hash):
            raise RuntimeError("Second project team result retained an invalid session identity")
        second_session_hashes.append(session_hash)
    if len(set(second_session_hashes)) != 3:
        raise RuntimeError("Second project team roles did not use fresh isolated sessions")
    second_decisions = second_document.get("manualDecisions", [])
    if len(second_decisions) != 1:
        raise RuntimeError(
            f"Expected one second-project manual end decision, found {len(second_decisions)}"
        )
    second_decision = second_decisions[0]
    second_decision_identity = {
        "taskId": second_decision.get("taskId"),
        "generation": second_decision.get("generation"),
        "projectId": second_decision.get("projectId"),
        "kind": second_decision.get("kind"),
        "documentRevision": second_decision.get("documentRevision"),
        "ledgerRevision": second_decision.get("ledgerRevision"),
        "decidedAtMs": second_decision.get("decidedAtMs"),
        "evidence": None,
        "artifactBinding": None,
    }
    expected_second_decision_id = sha256(
        json.dumps(
            second_decision_identity,
            ensure_ascii=False,
            separators=(",", ":"),
        ).encode("utf-8")
    ).hexdigest()
    if (
        second_decision.get("kind") != "manualEnd"
        or second_decision.get("taskId") != second_task
        or second_decision.get("generation") != second_document["plan"]["generation"]
        or second_decision.get("projectId") != second_project_id
        or second_decision.get("documentRevision") != second_document["revision"] - 1
        or second_decision.get("ledgerRevision") != second_waiting_revision
        or not isinstance(second_decision.get("decidedAtMs"), int)
        or second_decision["decidedAtMs"] <= 0
        or second_decision.get("evidence") is not None
        or second_decision.get("artifactBinding") is not None
        or second_decision.get("decisionId") != expected_second_decision_id
    ):
        raise RuntimeError(
            "Second project manual end decision did not bind its task, project, and ledger revision"
        )
    promoted_documents = [
        (path, document) for path, document in documents
        if document["plan"]["goal"] == QUEUED_FIRST_GOAL
    ]
    if len(promoted_documents) != 1:
        raise RuntimeError("Promoted FIFO task document was missing or duplicated")
    _, promoted_document = promoted_documents[0]
    if (
        promoted_document["plan"]["taskId"] != queued_first["taskId"]
        or promoted_document["plan"]["projectId"] != project_id
        or promoted_document["plan"]["scope"] != QUEUED_PROMOTION_SCOPE
        or promoted_document["artifacts"]
        or promoted_document["events"]
        or promoted_document.get("manualDecisions")
    ):
        raise RuntimeError("Promoted FIFO document did not bind the explicit user plan")
    source_documents = [(path, document) for path, document in documents if document.get("source")]
    if len(source_documents) != 1:
        raise RuntimeError(f"Expected one source-bound task document, found {len(source_documents)}")
    document_path, document = source_documents[0]
    source = document["source"]
    if (
        source["sourceSystem"],
        source["sourceOrganizationId"],
        source["sourceProjectId"],
        source["sourceTaskId"],
        source["title"],
        source["description"],
    ) != (
        "teambition",
        TEAMBITION_FIXTURE_ORG,
        TEAMBITION_FIXTURE_PROJECT,
        TEAMBITION_FIXTURE_TASK,
        TEAMBITION_FIXTURE_TITLE,
        TEAMBITION_FIXTURE_NOTE,
    ):
        raise RuntimeError("Task document did not preserve the exact Teambition source identity and note")
    plan = document["plan"]
    if plan["projectId"] != project_id or plan["outputDir"] != project_id or plan["owner"] != "主 Agent":
        raise RuntimeError("Source plan did not use the registered local project and explicit defaults")
    if plan["goal"] != SOURCE_PLAN_GOAL or plan["scope"] != SOURCE_PLAN_SCOPE:
        raise RuntimeError("Source plan did not preserve the manually confirmed local goal and scope")
    local_plan_text = f"{plan['goal']}\n{plan['scope']}"
    source_identity = f"{TEAMBITION_FIXTURE_ORG}/{TEAMBITION_FIXTURE_PROJECT}/{TEAMBITION_FIXTURE_TASK}"
    if any(
        value in local_plan_text
        for value in (TEAMBITION_FIXTURE_TITLE, TEAMBITION_FIXTURE_NOTE, source_identity)
    ):
        raise RuntimeError("Source identity or note leaked into the local plan goal or scope")
    if not source["boardTaskId"]:
        raise RuntimeError("Source plan did not retain the board task identity")
    expected_task_id = "teambition-plan:" + sha256(
        f"teambition-plan\0{source['boardTaskId']}".encode("utf-8")
    ).hexdigest()
    if source_task != expected_task_id or plan["taskId"] != expected_task_id:
        raise RuntimeError("Source reservation task identity did not bind the imported board task")
    expected_source_name = (
        f"agentterm-task-{sha256(expected_task_id.encode('utf-8')).hexdigest()}-"
        f"{plan['generation']}.log"
    )
    if document_path.name != expected_source_name:
        raise RuntimeError("Source plan document filename did not bind its task and generation")

    artifacts = document["artifacts"]
    if len(artifacts) != 12:
        raise RuntimeError(f"Source task document did not retain exactly twelve expected artifacts: {len(artifacts)}")
    query_json = [artifact for artifact in artifacts if artifact["label"] == "只读数据查询证据 JSON"]
    query_markdown = [artifact for artifact in artifacts if artifact["label"] == "只读数据查询证据"]
    if len(query_json) != 2 or len(query_markdown) != 2:
        raise RuntimeError("Source task document did not retain both query evidence versions")
    markdown_by_path = {artifact["relativePath"]: artifact for artifact in query_markdown}
    statuses = set()
    query_artifacts_by_status = {}
    for artifact in query_json:
        content = (project / artifact["relativePath"]).read_bytes()
        digest = sha256(content).hexdigest()
        if (
            digest != artifact["sha256"]
            or len(content) != artifact["bytes"]
            or artifact["relativePath"] != f"agentterm-readonly-query-{digest}.json"
        ):
            raise RuntimeError("Query evidence artifact digest did not match its task document entry")
        markdown_artifact = markdown_by_path.get(artifact["relativePath"].removesuffix(".json") + ".md")
        if markdown_artifact is None:
            raise RuntimeError("Query evidence JSON lacked its matching Markdown version")
        markdown_content = (project / markdown_artifact["relativePath"]).read_bytes()
        if (
            sha256(markdown_content).hexdigest() != markdown_artifact["sha256"]
            or len(markdown_content) != markdown_artifact["bytes"]
        ):
            raise RuntimeError("Query evidence Markdown digest did not match its task document entry")
        evidence = json.loads(content.decode("utf-8"))
        statuses.add(evidence["status"])
        query_artifacts_by_status[evidence["status"]] = artifact
        if (
            evidence["jobCode"] != "unified-desktop-fixture"
            or evidence["scope"] != "Constant expression"
            or evidence["engine"] != "maxcompute"
        ):
            raise RuntimeError("Query evidence did not bind the single refreshed job and explicit scope")
    if statuses != {"RUNNING", "SUCCESS"}:
        raise RuntimeError(f"Source task document query evidence statuses were {statuses!r}")

    registrations = document.get("readonlyQueryEvidence", [])
    if len(registrations) != 2:
        raise RuntimeError(f"Source task document retained {len(registrations)} native query registrations")
    query_registrations = [item for item in registrations if item.get("origin") == "query"]
    refresh_registrations = [item for item in registrations if item.get("origin") == "refresh"]
    if len(query_registrations) != 1 or len(refresh_registrations) != 1:
        raise RuntimeError("Native query and refresh provenance were not retained separately")
    query_registration = query_registrations[0]
    refresh_registration = refresh_registrations[0]
    running_artifact = query_artifacts_by_status["RUNNING"]
    completed_artifact = query_artifacts_by_status["SUCCESS"]
    if (
        query_registration["artifactId"] != running_artifact["id"]
        or query_registration.get("parentArtifactId") is not None
        or query_registration.get("jobCode") != "unified-desktop-fixture"
    ):
        raise RuntimeError("Native query root registration did not bind the RUNNING evidence")
    if (
        refresh_registration["artifactId"] != completed_artifact["id"]
        or refresh_registration.get("parentArtifactId") != running_artifact["id"]
        or refresh_registration.get("jobCode") != "unified-desktop-fixture"
    ):
        raise RuntimeError("Native refresh registration did not bind the SUCCESS evidence to its parent")

    designs = [artifact for artifact in artifacts if artifact["label"] == "建模设计草稿"]
    if len(designs) != 1 or not designs[0]["relativePath"].endswith("-design.md"):
        raise RuntimeError("Source task document did not retain exactly one modeling design")
    prefix = designs[0]["relativePath"].removesuffix("-design.md")
    parts = ("design.md", "fields.csv", "schedule.md", "ddl.sql", "dml.sql", "roots.json")
    expected_paths = {f"{prefix}-{part}" for part in parts}
    modeling = [artifact for artifact in artifacts if artifact["relativePath"] in expected_paths]
    if len(modeling) != len(parts) or {artifact["relativePath"] for artifact in modeling} != expected_paths:
        raise RuntimeError("Source task document did not retain all six modeling artifacts")
    for artifact in modeling:
        content = (project / artifact["relativePath"]).read_bytes()
        if sha256(content).hexdigest() != artifact["sha256"] or len(content) != artifact["bytes"]:
            raise RuntimeError("Modeling artifact digest did not match its task document entry")

    diagnostic_reports = document.get("diagnosticReports", [])
    if len(diagnostic_reports) != 2:
        raise RuntimeError(f"Expected two diagnostic report records, found {len(diagnostic_reports)}")
    report_artifacts = [artifact for artifact in artifacts if artifact["label"] == "统一排障报告"]
    if len(report_artifacts) != 2 or len({item["id"] for item in report_artifacts}) != 2:
        raise RuntimeError("Diagnostic report artifacts were missing or duplicated")
    report_artifacts_by_id = {artifact["id"]: artifact for artifact in report_artifacts}
    evidence_source_ids = {running_artifact["id"], completed_artifact["id"]}
    expected_reports = (
        {
            "conclusion": REPORT_CONCLUSION,
            "limitations": [REPORT_LIMIT_ONE, REPORT_LIMIT_TWO],
            "pendingItems": [REPORT_PENDING_ONE, REPORT_PENDING_TWO],
        },
        {
            "conclusion": SECOND_REPORT_CONCLUSION,
            "limitations": [SECOND_REPORT_LIMIT_ONE, SECOND_REPORT_LIMIT_TWO],
            "pendingItems": [],
        },
    )
    for report_record, expected in zip(diagnostic_reports, expected_reports):
        report_artifact = report_artifacts_by_id.get(report_record.get("artifactId"))
        if report_artifact is None:
            raise RuntimeError("Diagnostic report record did not reference a registered report artifact")
        if (
            report_record.get("pendingReview") is not True
            or report_record.get("conclusion") != expected["conclusion"]
            or report_record.get("limitations") != expected["limitations"]
            or report_record.get("pendingItems") != expected["pendingItems"]
            or len(report_record.get("evidenceArtifactIds", [])) != 2
            or set(report_record.get("evidenceArtifactIds", [])) != evidence_source_ids
        ):
            raise RuntimeError("Diagnostic report record did not preserve its manual inputs, evidence sources, and fixed pending review")
        report_bytes = (project / report_artifact["relativePath"]).read_bytes()
        report_sha256 = sha256(report_bytes).hexdigest()
        if (
            report_sha256 != report_artifact["sha256"]
            or len(report_bytes) != report_artifact["bytes"]
            or report_artifact["relativePath"] != f"agentterm-diagnostic-report-{report_sha256}.md"
        ):
            raise RuntimeError("Diagnostic report file digest did not match its task document entry")
        report_text = report_bytes.decode("utf-8")
        if (
            report_text.count("### 查询组 ") != 1
            or "- 合并状态：SUCCESS" not in report_text
            or "原生查询创建" not in report_text
            or "原生查询续查" not in report_text
            or "- 报告固定标记：待复核（人工判断与查询事实分开）" not in report_text
            or "- 待复核：是（后端固定派生，不能通过表单设为已复核）" not in report_text
            or expected["conclusion"] not in report_text
            or any(item not in report_text for item in expected["limitations"])
            or any(item not in report_text for item in expected["pendingItems"])
            or source_identity not in report_text
            or TEAMBITION_FIXTURE_TITLE not in report_text
            or TEAMBITION_FIXTURE_NOTE in report_text
            or "- 来源原文：未复制到本报告" not in report_text
        ):
            raise RuntimeError("Diagnostic report content did not match unified evidence, source isolation, manual fields, and pending-review rules")
        for evidence_artifact in query_json:
            if (
                evidence_artifact["relativePath"] not in report_text
                or evidence_artifact["sha256"] not in report_text
            ):
                raise RuntimeError("Diagnostic report did not retain both evidence paths and real SHA-256 values")
    final_report_text = (
        project / report_artifacts_by_id[diagnostic_reports[1]["artifactId"]]["relativePath"]
    ).read_text(encoding="utf-8")
    if (
        "未填写人工待核实事项" not in final_report_text
        or REPORT_PENDING_ONE in final_report_text
        or REPORT_PENDING_TWO in final_report_text
    ):
        raise RuntimeError("Latest diagnostic report did not fully replace the old pending items")
    report_files = list(project.glob("agentterm-diagnostic-report-*.md"))
    if (
        len(report_files) != 2
        or {path.name for path in report_files} != {
            artifact["relativePath"] for artifact in report_artifacts
        }
    ):
        raise RuntimeError("Diagnostic reports generated duplicate or unregistered report files")

    team_events = [
        event for event in document.get("events", [])
        if event.get("team") is not None
    ]
    expected_team_events = [
        ("planner", "running"),
        ("planner", "reported"),
        ("agent-1", "running"),
        ("agent-1", "reported"),
        ("team-reviewer", "running"),
        ("team-reviewer", "blocked"),
        ("team-reviewer", "running"),
        ("team-reviewer", "reported"),
    ]
    actual_team_events = [
        (event.get("stepId"), event.get("state"))
        for event in team_events
    ]
    if actual_team_events != expected_team_events:
        raise RuntimeError(f"Automatic team attempt event chain was unexpected: {actual_team_events!r}")
    if len(team_events[1]["team"].get("assignments", [])) != 1:
        raise RuntimeError("Planner did not persist its single ordered assignment")
    blocked_review = team_events[5]
    if not blocked_review.get("summary", "").startswith("后端诊断材料门禁未通过"):
        raise RuntimeError("Backend did not force the misreported CLI pass into a blocked review")
    retry_start = team_events[6]
    if retry_start["team"].get("reply") != TEAM_REVIEW_REPLY:
        raise RuntimeError("Retry final reviewer start did not retain the submitted reply")
    if team_events[7].get("summary") != TEAM_REVIEW_PASS_SUMMARY:
        raise RuntimeError("Retried final reviewer did not persist its pass opinion")
    session_hashes = []
    for event in (team_events[1], team_events[3], blocked_review, team_events[7]):
        session_hash = event["team"].get("sessionHash", "")
        if len(session_hash) != 64 or any(ch not in "0123456789abcdef" for ch in session_hash):
            raise RuntimeError("Team result did not retain a valid hashed session identity")
        session_hashes.append(session_hash)
    if len(set(session_hashes)) != 4:
        raise RuntimeError("Automatic team roles did not use fresh isolated sessions")
    input_hashes = [
        team_events[4]["team"].get("inputSha256", ""),
        retry_start["team"].get("inputSha256", ""),
    ]
    if (
        any(len(value) != 64 or any(ch not in "0123456789abcdef" for ch in value) for value in input_hashes)
        or input_hashes[0] == input_hashes[1]
    ):
        raise RuntimeError("Final reviewer inputs did not bind the pre- and post-repair diagnostic reports")
    evidence_gate = document.get("evidence") or {}
    if (
        evidence_gate.get("checkerVersion") != "team-evidence-v1"
        or evidence_gate.get("workerPassed") is not True
        or evidence_gate.get("reviewerPassed") is not True
    ):
        raise RuntimeError("Retried automatic team did not produce valid independent evidence")

    manual_decisions = document.get("manualDecisions", [])
    if len(manual_decisions) != 1:
        raise RuntimeError(f"Expected one persisted manual release decision, found {len(manual_decisions)}")
    decision = manual_decisions[0]
    decision_id = decision.get("decisionId", "")
    binding = decision.get("artifactBinding")
    artifact_digest = sha256(
        json.dumps(artifacts, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    ).hexdigest()
    decision_identity = {
        "taskId": decision.get("taskId"),
        "generation": decision.get("generation"),
        "projectId": decision.get("projectId"),
        "kind": decision.get("kind"),
        "documentRevision": decision.get("documentRevision"),
        "ledgerRevision": decision.get("ledgerRevision"),
        "decidedAtMs": decision.get("decidedAtMs"),
        "evidence": decision.get("evidence"),
        "artifactBinding": binding,
    }
    expected_decision_id = sha256(
        json.dumps(decision_identity, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    ).hexdigest()
    if (
        decision.get("kind") != "manualCompletion"
        or decision.get("taskId") != expected_task_id
        or decision.get("generation") != plan["generation"]
        or decision.get("projectId") != project_id
        or decision.get("documentRevision") != document["revision"] - 1
        or decision.get("ledgerRevision") != source_waiting_revision
        or not isinstance(decision.get("decidedAtMs"), int)
        or decision["decidedAtMs"] <= 0
        or len(decision_id) != 64
        or any(ch not in "0123456789abcdef" for ch in decision_id)
        or decision_id != expected_decision_id
        or decision.get("evidence") != document.get("evidence")
        or not isinstance(binding, dict)
        or binding.get("prefixLen") != len(artifacts)
        or binding.get("artifactIds") != [artifact["id"] for artifact in artifacts]
        or binding.get("artifactsSha256") != artifact_digest
    ):
        raise RuntimeError("Manual completion decision did not bind the released task, evidence, ledger revision, and artifact snapshot")

    print(
        f"Windows {cli_name} automatic team ran planner/worker, forced CLI pass to blocked, "
        "retried only the independent reviewer after a complete replacement report, kept occupancy, "
        "and released through a recorded manual completion decision",
        flush=True,
    )


def desktop_team_binaries():
    names = ("AGENTTERM_TEAM_CLAUDE_BIN", "AGENTTERM_TEAM_CODEX_BIN")
    paths = []
    for name in names:
        value = os.getenv(name)
        if not value:
            raise RuntimeError(f"{name} is required for the official CLI team acceptance")
        path = Path(value).resolve(strict=True)
        if not path.is_file():
            raise RuntimeError(f"{name} did not point to a file")
        paths.append(path)
    return tuple(paths)


def prepare_desktop_team_env(
    root, project, fixture_dir, cli_name, claude_bin, codex_bin, port, extra_projects=()
):
    env = {
        key: value for key, value in os.environ.items()
        if not key.startswith(("ANTHROPIC_", "CLAUDE_CODE_", "OPENAI_", "CODEX_"))
        and key not in ("CLAUDECODE", "CI", "WEBVIEW2_USER_DATA_FOLDER")
    }
    home = root / "home"
    home.mkdir()
    (home / "AppData" / "Local" / "Temp").mkdir(parents=True, exist_ok=True)
    path_key = next((key for key in env if key.upper() == "PATH"), "PATH")
    env[path_key] = os.pathsep.join([
        str(claude_bin.parent),
        str(codex_bin.parent),
        str(fixture_dir),
        env.get(path_key, ""),
    ])
    env.update(
        HOME=str(home),
        USERPROFILE=str(home),
        NO_PROXY="127.0.0.1,localhost",
        no_proxy="127.0.0.1,localhost",
        AGENTTERM_DAEMON_DATA_DIR=str(root),
        AGENTTERM_NATIVE_ACCEPTANCE_EXIT="1",
        WEBVIEW2_USER_DATA_FOLDER=str(root / "webview"),
    )
    if cli_name == "claude":
        config = root / "claude-config"
        config.mkdir()
        fixture_key = "agentterm-loopback-fixture"
        trusted_projects = {
            candidate.resolve().as_posix().removeprefix("//?/"): {
                "hasTrustDialogAccepted": True,
            }
            for candidate in (project, *extra_projects)
        }
        onboarding = json.dumps({
            "hasCompletedOnboarding": True,
            "theme": "dark",
            "customApiKeyResponses": {"approved": [fixture_key[-20:]], "rejected": []},
            "projects": trusted_projects,
        })
        for directory in (home, config):
            (directory / ".claude.json").write_text(onboarding, encoding="utf-8")
        env.update(
            CLAUDE_CONFIG_DIR=str(config),
            ANTHROPIC_BASE_URL=f"http://127.0.0.1:{port}",
            ANTHROPIC_MODEL="claude-sonnet-4-6",
            ANTHROPIC_API_KEY=fixture_key,
            DISABLE_AUTOUPDATER="1",
            DISABLE_TELEMETRY="1",
            DISABLE_ERROR_REPORTING="1",
            CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
        )
    elif cli_name == "codex":
        codex_home = root / "codex-home"
        codex_home.mkdir()
        write_desktop_codex_config(
            codex_home, project, port, extra_projects=extra_projects
        )
        env.update(
            CODEX_HOME=str(codex_home),
            CODEX_APP_SERVER_DISABLE_MANAGED_CONFIG="1",
        )
    else:
        raise RuntimeError(f"Unsupported Windows team CLI: {cli_name}")
    return env


def check_desktop_data_for_cli(base_root, cli_name, claude_bin, codex_bin, gateway):
    root = base_root / cli_name
    project = root / "project"
    second_project = root / "project-two"
    root.mkdir()
    project.mkdir()
    second_project.mkdir()
    if cli_name == "codex":
        subprocess.run(["git", "init", "--quiet", str(project)], check=True)
        subprocess.run(["git", "init", "--quiet", str(second_project)], check=True)
    register_desktop_fixture_project(root, project, (second_project,))
    fixture_dir, fixture_calls = build_teambition_fixture(root)
    fixture_type = WindowsTeamClaudeFixture if cli_name == "claude" else WindowsTeamCodexFixture
    with ThreadingHTTPServer(("127.0.0.1", 0), fixture_type) as model:
        model.team_calls, model.team_errors = [], []
        model.team_parallel_barrier = Barrier(2)
        model.team_parallel_released = Event()
        model.team_barrier_reached = root / "team-planner-barrier-reached"
        model.team_release_path = root / "release-team-planner-barrier"
        env = prepare_desktop_team_env(
            root,
            project,
            fixture_dir,
            cli_name,
            claude_bin,
            codex_bin,
            model.server_port,
            extra_projects=(second_project,),
        )
        model_thread = Thread(target=model.serve_forever)
        model_thread.start()
        try:
            try:
                subprocess.run(
                    [*desktop_probe_script(root), "-DataOnly", "-CliTool", cli_name],
                    env=env,
                    check=True,
                    timeout=600,
                )
            except subprocess.CalledProcessError as error:
                print_desktop_team_failure(root, cli_name, model)
                if model.team_errors:
                    raise RuntimeError(
                        f"Windows {cli_name} team model fixture rejected requests: {model.team_errors!r}"
                    ) from error
                raise
            check_teambition_fixture_calls(fixture_calls)
            if (gateway.submissions, gateway.polls, gateway.rejected) != (1, 13, 0):
                raise RuntimeError("Data workbench did not submit once and refresh the same gateway job")
            receipts = [
                json.loads(path.read_text(encoding="utf-8"))
                for path in project.glob("agentterm-readonly-query-*.json")
            ]
            by_status = {receipt["status"]: receipt for receipt in receipts}
            if len(receipts) != 2 or set(by_status) != {"RUNNING", "SUCCESS"}:
                raise RuntimeError("Data workbench did not retain both query evidence versions")
            initial, completed = by_status["RUNNING"], by_status["SUCCESS"]
            keys = ("jobCode", "scope", "sqlSha256", "queriedAt")
            if any(initial[key] != completed[key] for key in keys) or completed["totalRows"] != 1:
                raise RuntimeError("Refreshed query evidence lost the original job identity")
            print(f"Windows {cli_name} data workbench stored pending and complete evidence for one job", flush=True)
            check_modeling_artifacts(project, gateway.model_ddl)
            print(f"Windows {cli_name} data workbench generated six matching modeling artifacts", flush=True)
            if model.team_errors:
                raise RuntimeError(f"Windows {cli_name} team model fixture errors: {model.team_errors!r}")
            if not model.team_parallel_released.is_set():
                raise RuntimeError(
                    f"Windows {cli_name} did not run two project planners concurrently"
                )
            check_team_fixture_calls(model.team_calls)
            check_task_documents(root, project, second_project, cli_name)
        finally:
            model.shutdown()
            model_thread.join()


def check_desktop_data():
    if os.name != "nt" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("Native data probe requires an isolated GitHub-hosted Windows runner")
    claude_bin, codex_bin = desktop_team_binaries()
    selected_cli = os.getenv("AGENTTERM_DESKTOP_DATA_CLI", "").strip()
    if selected_cli:
        if selected_cli not in ("claude", "codex"):
            raise RuntimeError(
                f"Unsupported AGENTTERM_DESKTOP_DATA_CLI: {selected_cli}"
            )
        desktop_data_clis = (selected_cli,)
    else:
        desktop_data_clis = ("claude", "codex")
    with tempfile.TemporaryDirectory(prefix="at-data-", dir=os.environ["RUNNER_TEMP"]) as temporary:
        base_root = Path(temporary).resolve()
        with ThreadingHTTPServer(("127.0.0.1", 8001), DesktopDataGatewayFixture) as gateway:
            gateway_thread = Thread(target=gateway.serve_forever)
            gateway_thread.start()
            try:
                for cli_name in desktop_data_clis:
                    gateway.submissions, gateway.polls, gateway.rejected = 0, 0, 0
                    gateway.model_ddl = []
                    check_desktop_data_for_cli(
                        base_root, cli_name, claude_bin, codex_bin, gateway
                    )
                    print(
                        f"Windows {cli_name} data workbench completed; waiting 10 seconds for desktop, CLI and WebView helper processes to exit",
                        flush=True,
                    )
                    time.sleep(10)
            finally:
                gateway.shutdown()
                gateway_thread.join()
        for cli_name in desktop_data_clis:
            ledger_path = base_root / cli_name / "agentterm-main-task-ledger.log"
            lines = ledger_path.read_text(encoding="utf-8").splitlines()
            header_version = parse_ledger_header(lines[0])
            records = [
                parse_ledger_record(line.split("\t"), header_version)
                for line in lines[1:]
                if line
            ]
            if not records or records[-1]["capacity"] != 2:
                raise RuntimeError(
                    f"Windows {cli_name} data workbench did not persist capacity 2 after restart"
                )
        print("Windows installed desktop verified multislot ledger parsing and persisted capacity 2", flush=True)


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
        markers = ("session-a-deny", "session-b-pending", "session-a-continued", "session-b",
                   "session-a-switch", "session-a-after-close", "session-a-resumed")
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
            model.marker_lock = Lock()
            model.marker_results = {}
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
                        or not (root / "denial-receipt").is_file()
                        or not (root / "session-b-closed").is_file() or model.denied_output.exists()):
                    raise RuntimeError("Native denial did not prevent the second project write")
                if (root / "session-isolation-error").exists() or not all((root / marker).is_file() for marker in markers):
                    raise RuntimeError("Claude session receipts did not confirm isolation and resume")
                if (root / "resource-timeout").exists() or not (root / "active-resource-sampled").is_file():
                    raise RuntimeError("Active desktop and CLI resource window was not sampled")
            finally:
                model.shutdown()
                model_thread.join()


def write_desktop_codex_config(codex_home, project, port, extra_projects=()):
    project_keys = []
    for candidate in (project, *extra_projects):
        project_path = str(candidate).removeprefix("\\\\?\\")
        if project_path not in project_keys:
            project_keys.append(project_path)
        if os.name == "nt":
            verbatim = "\\\\?\\" + project_path
            if verbatim not in project_keys:
                project_keys.append(verbatim)
    lines = [
        'model = "agentterm-probe"',
        'model_provider = "agentterm_fixture"',
        'approval_policy = "on-request"',
        'approvals_reviewer = "user"',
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


def wait_for_desktop_daemon_exit(root):
    if os.name != "nt":
        return

    import msvcrt

    lock_path = root / "daemon" / "agenttermd.lock"
    # The daemon holds this byte-range lock for its lifetime.
    deadline = time.monotonic() + 30
    while lock_path.exists():
        try:
            with lock_path.open("r+b", buffering=0) as lock_file:
                lock_file.seek(0)
                msvcrt.locking(lock_file.fileno(), msvcrt.LK_NBLCK, 1)
            return
        except FileNotFoundError:
            return
        except OSError:
            if time.monotonic() >= deadline:
                raise RuntimeError(
                    "Windows Codex desktop daemon did not stop"
                ) from None
            time.sleep(0.1)


DESKTOP_CODEX_CLEANUP_FAILURES = {
    "Windows Codex desktop daemon did not stop",
    "Windows Codex desktop temp files remained locked",
    "Windows Codex desktop temp cleanup failed",
    "Windows Codex desktop temp directory was not removed",
}


def cleanup_desktop_codex_temp_directory(root):
    cleanup_env = dict(os.environ, AGENTTERM_DAEMON_DATA_DIR=str(root))
    acceptance_exe = os.environ.get("AGENTTERM_NATIVE_ACCEPTANCE_EXE", "")
    daemon = Path(acceptance_exe).with_name("agenttermd.exe") if acceptance_exe else None
    if daemon is not None and daemon.is_file():
        try:
            subprocess.run(
                [str(daemon), "--stop"],
                env=cleanup_env,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
                timeout=10,
                check=False,
            )
        except (OSError, subprocess.SubprocessError):
            pass
    wait_for_desktop_daemon_exit(root)

    cleanup_deadline = time.monotonic() + 30
    absent_since = None
    last_sharing_violation = False
    # Keep observing after deletion so a late daemon state save is removed too.
    while True:
        now = time.monotonic()
        if root.exists():
            if now >= cleanup_deadline:
                if last_sharing_violation:
                    raise RuntimeError(
                        "Windows Codex desktop temp files remained locked"
                    )
                raise RuntimeError(
                    "Windows Codex desktop temp directory was not removed"
                )
            absent_since = None
            try:
                shutil.rmtree(root)
                last_sharing_violation = False
            except FileNotFoundError:
                last_sharing_violation = False
            except OSError as error:
                sharing_violation = getattr(error, "winerror", None) in {32, 33}
                last_sharing_violation = sharing_violation
                if not sharing_violation:
                    raise RuntimeError(
                        "Windows Codex desktop temp cleanup failed"
                    ) from None
        else:
            last_sharing_violation = False
            if absent_since is None:
                absent_since = now
            elif now - absent_since >= 1.0:
                break
        time.sleep(0.1)
    if root.exists():
        raise RuntimeError("Windows Codex desktop temp directory was not removed")


def desktop_codex_cleanup_failure_note(error):
    if isinstance(error, RuntimeError) and len(error.args) == 1:
        reason = error.args[0]
        if isinstance(reason, str) and reason in DESKTOP_CODEX_CLEANUP_FAILURES:
            return f"Cleanup also failed: {reason}"
    return "Cleanup also failed: Windows Codex desktop temp cleanup failed"


@contextmanager
def desktop_codex_temp_directory():
    root = Path(
        tempfile.mkdtemp(prefix="at-desktop-codex-", dir=os.environ["RUNNER_TEMP"])
    ).resolve()
    try:
        yield root
    except BaseException as error:
        try:
            cleanup_desktop_codex_temp_directory(root)
        except Exception as cleanup_error:
            error.add_note(desktop_codex_cleanup_failure_note(cleanup_error))
        raise
    else:
        cleanup_desktop_codex_temp_directory(root)


def check_desktop_codex():
    if os.name != "nt" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError("Native Codex desktop probe requires an isolated GitHub-hosted Windows runner")
    if not shutil.which("codex"):
        raise RuntimeError("Real Codex CLI is not available on PATH")
    with desktop_codex_temp_directory() as root:
        home, codex_home, project = (root / name for name in ("home", "codex", "project"))
        for path in (home, codex_home, project):
            path.mkdir()
        (home / "AppData" / "Local" / "Temp").mkdir(parents=True, exist_ok=True)
        first_reference = project / "codex-first.md"
        second_reference = project / "codex-second.md"
        third_reference = project / "codex-third.md"
        first_reference.write_text("# first codex reference\n", encoding="utf-8")
        second_reference.write_text("# second codex reference\n", encoding="utf-8")
        third_reference.write_text("# third codex reference\n", encoding="utf-8")
        register_desktop_fixture_project(root, project)
        with ThreadingHTTPServer(("127.0.0.1", 0), DesktopCodexFixture) as model:
            model.root = root
            model.first_reference = first_reference
            model.second_reference = second_reference
            model.third_reference = third_reference
            write_desktop_codex_config(codex_home, project, model.server_port)
            model_thread = Thread(target=model.serve_forever)
            model_thread.start()
            try:
                env = {key: value for key, value in os.environ.items()
                       if not key.startswith(("ANTHROPIC_", "CLAUDE_CODE_", "OPENAI_", "CODEX_"))
                       and key not in ("CLAUDECODE", "CI", "WEBVIEW2_USER_DATA_FOLDER")}
                env.update(
                    HOME=str(home), USERPROFILE=str(home), CODEX_HOME=str(codex_home),
                    NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost",
                    AGENTTERM_DAEMON_DATA_DIR=str(root), AGENTTERM_NATIVE_ACCEPTANCE_EXIT="1",
                    WEBVIEW2_USER_DATA_FOLDER=str(root / "webview"),
                )
                try:
                    subprocess.run([*desktop_probe_script(root), "-CodexOnly"],
                                   env=env, check=True, timeout=360)
                except subprocess.CalledProcessError as error:
                    diagnostics = [
                        marker for marker in (
                            "codex-early", "codex-context-error", "codex-unexpected", "codex-stream-error",
                            "codex-first", "codex-second", "codex-resume-verified", "codex-third",
                        ) if (root / marker).exists()
                    ]
                    if list((codex_home / "sessions").rglob("*.jsonl")):
                        diagnostics.append("session-file-present")
                    raise RuntimeError(
                        "Windows Codex desktop probe failed with exit code "
                        f"{error.returncode}; safe markers: {', '.join(diagnostics) or 'none'}"
                    ) from error
                if (root / "codex-early").exists():
                    raise RuntimeError("Codex submitted a project reference before Enter")
                if not all((root / marker).is_file() for marker in (
                    "codex-first", "codex-second", "codex-resume-verified", "codex-third",
                )):
                    raise RuntimeError("Codex did not complete the resumed desktop reference turns")
                if ((root / "codex-context-error").exists() or (root / "codex-unexpected").exists()
                        or (root / "codex-stream-error").exists()):
                    raise RuntimeError("Codex did not preserve context across the native resume")
                print("Windows installed desktop resumed an explicit Codex session and sent a third file reference through the real CLI", flush=True)
            finally:
                model.shutdown()
                model_thread.join()


def check_desktop_codex_recovery():
    if os.name != "nt" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError(
            "Native Codex recovery probe requires an isolated GitHub-hosted Windows runner"
        )
    if not shutil.which("codex"):
        raise RuntimeError("Real Codex CLI is not available on PATH")
    with desktop_codex_temp_directory() as root:
        home, codex_home, project = (
            root / name for name in ("home", "codex", "project")
        )
        for path in (home, codex_home, project):
            path.mkdir()
        (home / "AppData" / "Local" / "Temp").mkdir(parents=True, exist_ok=True)
        before_reference = project / "codex-recovery-before.md"
        after_reference = project / "codex-recovery-after.md"
        before_reference.write_text("# long-running codex reference\n", encoding="utf-8")
        after_reference.write_text("# resumed codex reference\n", encoding="utf-8")
        register_desktop_fixture_project(root, project)
        with ThreadingHTTPServer(("127.0.0.1", 0), DesktopCodexRecoveryFixture) as model:
            model.root = root
            model.before_reference = before_reference
            model.after_reference = after_reference
            write_desktop_codex_config(codex_home, project, model.server_port)
            model_thread = Thread(target=model.serve_forever)
            model_thread.start()
            try:
                env = {
                    key: value for key, value in os.environ.items()
                    if not key.startswith(("ANTHROPIC_", "CLAUDE_CODE_", "OPENAI_", "CODEX_"))
                    and key not in ("CLAUDECODE", "CI", "WEBVIEW2_USER_DATA_FOLDER")
                }
                env.update(
                    HOME=str(home), USERPROFILE=str(home), CODEX_HOME=str(codex_home),
                    NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost",
                    AGENTTERM_DAEMON_DATA_DIR=str(root), AGENTTERM_NATIVE_ACCEPTANCE_EXIT="1",
                    AGENTTERM_DESKTOP_DAEMON_PTY="0",
                    WEBVIEW2_USER_DATA_FOLDER=str(root / "webview"),
                )
                try:
                    subprocess.run(
                        [*desktop_probe_script(root), "-CodexRecoveryOnly"],
                        env=env, check=True, timeout=360,
                    )
                except subprocess.CalledProcessError as error:
                    diagnostics = [
                        marker for marker in (
                            "recovery-long-active", "recovery-auto-retry", "recovery-old-process-exited",
                            "recovery-disconnected", "recovery-explicit-confirm",
                            "recovery-native-resume", "recovery-context-error",
                            "recovery-unexpected", "recovery-after",
                        ) if (root / marker).exists()
                    ]
                    raise RuntimeError(
                        "Windows Codex recovery probe failed with exit code "
                        f"{error.returncode}; safe markers: {', '.join(diagnostics) or 'none'}"
                    ) from error
                required = (
                    "recovery-long-active", "recovery-old-process-exited",
                    "recovery-disconnected", "recovery-explicit-confirm",
                    "recovery-native-resume", "recovery-after",
                )
                if not all((root / marker).is_file() for marker in required):
                    raise RuntimeError("Windows Codex recovery did not complete every required step")
                if any((root / marker).exists() for marker in (
                    "recovery-auto-retry", "recovery-context-error",
                    "recovery-unexpected", "recovery-long-timeout", "recovery-early",
                )):
                    raise RuntimeError("Windows Codex recovery replayed or crossed the original context")
                print(
                    "Windows installed desktop kept a long Codex request active, verified the old CLI exited, "
                    "and resumed only after explicit confirmation",
                    flush=True,
                )
            finally:
                model.shutdown()
                model_thread.join()


def check_desktop_codex_approval():
    if os.name != "nt" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError(
            "Native Codex desktop approval probe requires an isolated GitHub-hosted Windows runner"
        )
    if not shutil.which("codex"):
        raise RuntimeError("Real Codex CLI is not available on PATH")
    content = DesktopCodexApprovalFixture.tool_marker + "-FILE"
    with desktop_codex_temp_directory() as root:
        home, codex_home, project = (root / name for name in ("home", "codex", "project"))
        for path in (home, codex_home, project):
            path.mkdir()
        (home / "AppData" / "Local" / "Temp").mkdir(parents=True, exist_ok=True)
        approval_reference = project / "codex-approval-trigger.md"
        cancel_reference = project / "codex-cancel-trigger.md"
        continue_reference = project / "codex-continue.md"
        for reference in (approval_reference, cancel_reference, continue_reference):
            reference.write_text("# isolated Codex approval\n", encoding="utf-8")
        helper = project / "codex_approval_action.py"
        helper.write_text(
            "from pathlib import Path\n"
            "import sys\n"
            f"Path(sys.argv[1]).write_text({content!r}, encoding='utf-8')\n"
            f"print({DesktopCodexApprovalFixture.tool_marker!r})\n",
            encoding="utf-8",
        )
        approval_output = project / "codex-approved.txt"
        cancel_output = project / "codex-cancelled.txt"
        approval_command = subprocess.list2cmdline([
            sys.executable, str(helper), str(approval_output),
        ])
        cancel_command = subprocess.list2cmdline([
            sys.executable, str(helper), str(cancel_output),
        ])
        register_desktop_fixture_project(root, project)
        with ThreadingHTTPServer(("127.0.0.1", 0), DesktopCodexApprovalFixture) as model:
            model.root = root
            model.project = project
            model.approval_reference = approval_reference
            model.cancel_reference = cancel_reference
            model.continue_reference = continue_reference
            model.approval_command = approval_command
            model.cancel_command = cancel_command
            model.approval_output = approval_output
            model.cancel_output = cancel_output
            model.approval_content = content
            write_desktop_codex_config(codex_home, project, model.server_port)
            model_thread = Thread(target=model.serve_forever)
            model_thread.start()
            try:
                env = {key: value for key, value in os.environ.items()
                       if not key.startswith(("ANTHROPIC_", "CLAUDE_CODE_", "OPENAI_", "CODEX_"))
                       and key not in ("CLAUDECODE", "CI", "WEBVIEW2_USER_DATA_FOLDER")}
                env.update(
                    HOME=str(home), USERPROFILE=str(home), CODEX_HOME=str(codex_home),
                    NO_PROXY="127.0.0.1,localhost", no_proxy="127.0.0.1,localhost",
                    AGENTTERM_DAEMON_DATA_DIR=str(root), AGENTTERM_NATIVE_ACCEPTANCE_EXIT="1",
                    WEBVIEW2_USER_DATA_FOLDER=str(root / "webview"),
                )
                try:
                    subprocess.run([*desktop_probe_script(root), "-CodexApprovalOnly"],
                                   env=env, check=True, timeout=240)
                except subprocess.CalledProcessError as error:
                    diagnostics = [
                        marker for marker in (
                            "codex-early", "codex-context-error", "codex-unexpected", "codex-stream-error",
                            "codex-approval-error",
                            "codex-approval-requested", "codex-approved",
                            "codex-cancel-requested", "codex-continue",
                        ) if (root / marker).exists()
                    ]
                    if list((codex_home / "sessions").rglob("*.jsonl")):
                        diagnostics.append("session-file-present")
                    raise RuntimeError(
                        "Windows Codex desktop approval probe failed with exit code "
                        f"{error.returncode}; safe markers: {', '.join(diagnostics) or 'none'}"
                    ) from error
                if (root / "codex-early").exists():
                    raise RuntimeError("Codex submitted an approval fixture request before Enter")
                if not all((root / marker).is_file() for marker in (
                    "codex-approved", "codex-continue",
                )):
                    raise RuntimeError("Codex did not complete approval, cancellation and continuation")
                if ((root / "codex-context-error").exists() or (root / "codex-unexpected").exists()
                        or (root / "codex-stream-error").exists()
                        or (root / "codex-approval-error").exists()):
                    raise RuntimeError("Codex did not preserve approval and Abort receipts with same-session context")
                if (not approval_output.is_file()
                        or approval_output.read_text(encoding="utf-8") != content):
                    raise RuntimeError("Approved Codex command did not create the expected file")
                if cancel_output.exists():
                    raise RuntimeError("Cancelled Codex command created a project file")
                print(
                    "Windows installed desktop completed a real Codex approval, Esc Abort and same-session continuation",
                    flush=True,
                )
            finally:
                model.shutdown()
                model_thread.join()


def external_codex_history_session_id(codex_home, project):
    sessions = codex_home / "sessions"
    if not sessions.is_dir():
        raise RuntimeError("Real Codex CLI did not create a rollout directory")
    expected_project = os.path.normcase(os.path.realpath(project))
    session_ids = []
    for rollout in sorted(sessions.rglob("*.jsonl")):
        try:
            with rollout.open(encoding="utf-8") as stream:
                first_line = stream.readline()
            record = json.loads(first_line)
        except (OSError, ValueError):
            raise RuntimeError("Real Codex CLI wrote unreadable rollout metadata") from None
        if not isinstance(record, dict) or record.get("type") != "session_meta":
            raise RuntimeError("Real Codex CLI rollout did not begin with session_meta")
        payload = record.get("payload")
        if not isinstance(payload, dict):
            raise RuntimeError("Real Codex CLI rollout metadata was incomplete")
        session_id = payload.get("id")
        cwd = payload.get("cwd")
        timestamp = payload.get("timestamp")
        if not all(isinstance(value, str) and value for value in (session_id, cwd, timestamp)):
            raise RuntimeError("Real Codex CLI rollout metadata was incomplete")
        if cwd.startswith("\\\\?\\"):
            cwd = cwd[4:]
        if os.path.normcase(os.path.realpath(cwd)) != expected_project:
            raise RuntimeError(
                "Real Codex CLI rollout did not map to the isolated fixture project"
            )
        session_ids.append(session_id)
    if len(session_ids) != 1:
        raise RuntimeError("Expected exactly one real Codex rollout for external history")
    return session_ids[0]


def check_desktop_external_history():
    if os.name != "nt" or os.getenv("RUNNER_ENVIRONMENT") != "github-hosted":
        raise RuntimeError(
            "External Codex history desktop probe requires an isolated GitHub-hosted Windows runner"
        )
    codex = shutil.which("codex")
    if not codex:
        raise RuntimeError("Real Codex CLI is not available on PATH")
    with desktop_codex_temp_directory() as root:
        home, codex_home, project = (
            root / name for name in ("home", "codex", "project")
        )
        for path in (home, codex_home, project):
            path.mkdir()
        (home / "AppData" / "Local" / "Temp").mkdir(parents=True, exist_ok=True)
        with ThreadingHTTPServer(("127.0.0.1", 0), ResponsesFixture) as model:
            write_desktop_codex_config(codex_home, project, model.server_port)
            model_thread = Thread(target=model.serve_forever)
            model_thread.start()
            try:
                base_env = {
                    key: value
                    for key, value in os.environ.items()
                    if not key.startswith(
                        ("ANTHROPIC_", "CLAUDE_CODE_", "OPENAI_", "CODEX_")
                    )
                    and key
                    not in (
                        "CLAUDECODE",
                        "CI",
                        "WEBVIEW2_USER_DATA_FOLDER",
                        "AGENTTERM_DAEMON_DATA_DIR",
                        "AGENTTERM_NATIVE_ACCEPTANCE_EXIT",
                        "AGENTTERM_DESKTOP_DAEMON_PTY",
                    )
                }
                external_env = dict(
                    base_env,
                    HOME=str(home),
                    USERPROFILE=str(home),
                    CODEX_HOME=str(codex_home),
                    NO_PROXY="127.0.0.1,localhost",
                    no_proxy="127.0.0.1,localhost",
                )
                try:
                    external = subprocess.Popen(
                        [
                            codex,
                            "-a",
                            "never",
                            "exec",
                            "--skip-git-repo-check",
                            "agentterm-test-first",
                        ],
                        cwd=project,
                        env=external_env,
                        stdin=subprocess.DEVNULL,
                        stdout=subprocess.DEVNULL,
                        stderr=subprocess.DEVNULL,
                    )
                except OSError:
                    raise RuntimeError(
                        "Real Codex CLI could not start for external history"
                    ) from None
                external_pid = external.pid
                try:
                    returncode = external.wait(timeout=120)
                except subprocess.TimeoutExpired:
                    external.kill()
                    try:
                        external.wait(timeout=10)
                    except subprocess.TimeoutExpired:
                        pass
                    raise RuntimeError(
                        "Real Codex CLI did not exit after creating external history"
                    ) from None
                if returncode != 0 or external.poll() is None:
                    raise RuntimeError(
                        "Real Codex CLI did not create external history and exit normally"
                    )
                # Persist the original PID only after AgentTerm's desktop has not
                # yet been started and the independent CLI has already exited.
                (root / "external-history-external-exited").touch()
                session_id = external_codex_history_session_id(codex_home, project)
                register_desktop_fixture_project(root, project)
                (root / "agentterm-external-history-fixture.json").write_text(
                    json.dumps({
                        "externalPid": external_pid,
                        "sessionId": session_id,
                    }),
                    encoding="utf-8",
                )
                (root / "external-history-fixture-prepared").touch()
                desktop_env = dict(base_env)
                desktop_env.update(
                    HOME=str(home),
                    USERPROFILE=str(home),
                    CODEX_HOME=str(codex_home),
                    NO_PROXY="127.0.0.1,localhost",
                    no_proxy="127.0.0.1,localhost",
                    AGENTTERM_DAEMON_DATA_DIR=str(root),
                    AGENTTERM_NATIVE_ACCEPTANCE_EXIT="1",
                    AGENTTERM_DESKTOP_DAEMON_PTY="0",
                    WEBVIEW2_USER_DATA_FOLDER=str(root / "webview"),
                )
                try:
                    subprocess.run(
                        [*desktop_probe_script(root), "-ExternalHistoryOnly"],
                        env=desktop_env,
                        check=True,
                        timeout=360,
                    )
                except subprocess.CalledProcessError as error:
                    diagnostics = [
                        marker
                        for marker in (
                            "external-history-external-exited",
                            "external-history-fixture-prepared",
                            "external-history-dialog-ready",
                            "external-history-live-counts-ready",
                            "external-history-history-text-ready",
                            "external-history-selection-ready",
                            "external-history-preflight-text-ready",
                            "external-history-checkbox-ready",
                            "external-history-checkbox-confirmed",
                            "external-history-preflight-ready",
                            "external-history-native-resume",
                            "external-history-managed-read",
                        )
                        if (root / marker).exists()
                    ]
                    raise RuntimeError(
                        "Windows external Codex history probe failed with exit code "
                        f"{error.returncode}; safe markers: "
                        f"{', '.join(diagnostics) or 'none'}"
                    ) from None
                except subprocess.TimeoutExpired:
                    raise RuntimeError(
                        "Windows external Codex history probe timed out"
                    ) from None
                except OSError:
                    raise RuntimeError(
                        "Windows external Codex history probe could not start"
                    ) from None
                required = (
                    "external-history-external-exited",
                    "external-history-fixture-prepared",
                    "external-history-dialog-ready",
                    "external-history-preflight-ready",
                    "external-history-native-resume",
                    "external-history-managed-read",
                )
                if not all((root / marker).is_file() for marker in required):
                    raise RuntimeError(
                        "Windows external Codex history probe did not complete every required step"
                    )
                print(
                    "Windows installed desktop resumed real external Codex history "
                    "as a new managed session and excluded it from external live discovery",
                    flush=True,
                )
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
    if sys.argv[1:] == ["--desktop-codex-recovery"]:
        check_desktop_codex_recovery()
        return
    if sys.argv[1:] == ["--desktop-codex-approval"]:
        check_desktop_codex_approval()
        return
    if sys.argv[1:] == ["--desktop-external-history"]:
        check_desktop_external_history()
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
