"""Exercise AgentTerm's proxy against a real Codex and a loopback Responses fixture."""

from contextlib import contextmanager
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
from threading import Event, Thread
import time


def input_text(payload):
    return {
        part.get("text")
        for message in payload.get("input", [])
        if message.get("role") == "user"
        for part in message.get("content", [])
        if part.get("type") == "input_text"
    }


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
            self.write_response(reply)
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

    def write_response(self, reply):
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
            # Codex may interrupt the previous sample when a steering message arrives.
            pass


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
        prompts = {
            block["text"]
            for message in request["messages"]
            if message["role"] == "user"
            for block in self.text_blocks(message["content"])
            if block.get("type") == "text"
        }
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
        print(f"Claude fixture response: {answer}", flush=True)
        usage = {"input_tokens": 1, "output_tokens": 1}
        message = {
            "id": "msg_" + answer, "type": "message", "role": "assistant",
            "model": request["model"], "content": [], "stop_reason": None,
            "stop_sequence": None, "usage": usage,
        }
        events = [
            {"type": "message_start", "message": message},
            {"type": "content_block_start", "index": 0, "content_block": {"type": "text", "text": ""}},
            {"type": "content_block_delta", "index": 0, "delta": {"type": "text_delta", "text": answer}},
            {"type": "content_block_stop", "index": 0},
            {"type": "message_delta", "delta": {"stop_reason": "end_turn", "stop_sequence": None}, "usage": usage},
            {"type": "message_stop"},
        ]
        self.send_response(200)
        self.send_header("Content-Type", "text/event-stream")
        self.end_headers()
        for event in events:
            self.wfile.write(f"event: {event['type']}\ndata: {json.dumps(event)}\n\n".encode())

    @staticmethod
    def text_blocks(content):
        return [{"type": "text", "text": content}] if isinstance(content, str) else content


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


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    probe = rust_probe_binary()
    check_codex(Path(sys.argv[1]).resolve(strict=True), probe)
    check_claude(Path(sys.argv[2]).resolve(strict=True), probe)
    check_claude(Path(sys.argv[2]).resolve(strict=True), probe, interactive=True)


if __name__ == "__main__":
    main()
