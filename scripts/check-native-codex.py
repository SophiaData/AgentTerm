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


def main():
    sys.stdout.reconfigure(encoding="utf-8")
    binary = Path(sys.argv[1]).resolve(strict=True)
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
    probe_binary = Path(probe_binary).resolve(strict=True)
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
                        result = subprocess.run(
                            check, env=env, stdout=subprocess.PIPE, stderr=subprocess.STDOUT,
                            text=True, encoding="utf-8", errors="replace", timeout=100,
                        )
                        print(result.stdout, end="", flush=True)
                        result.check_returncode()
                        if "1 passed; 0 failed; 0 ignored" not in result.stdout:
                            raise RuntimeError(f"native Codex {phase} test did not run")
                if not model.sampling_started.exists() or not model.steer_consumed.is_set():
                    raise RuntimeError("the model transport did not receive both active and steered input")
            finally:
                model.shutdown()
                model_thread.join()


if __name__ == "__main__":
    main()
