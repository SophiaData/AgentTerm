#!/usr/bin/env python3
"""Measure packaged macOS resources with a real daemon-managed Claude CLI."""

from __future__ import annotations

import argparse
import base64
from http.server import ThreadingHTTPServer
import importlib.util
import json
import os
from pathlib import Path
import signal
import subprocess
import sys
import tempfile
import threading
import time
from typing import Any
import urllib.error
import urllib.request
import uuid

import resource_baseline as resources


def load_claude_fixture_base():
    path = Path(__file__).with_name("check-native-codex.py")
    spec = importlib.util.spec_from_file_location("agentterm_native_codex", path)
    if spec is None or spec.loader is None:
        raise resources.ProbeError("loopback_fixture_unavailable")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module.ClaudeMessagesFixture


def make_fixture_class(base: type):
    class ActivePromptFixture(base):
        def do_POST(self):
            length = int(self.headers.get("Content-Length", "0"))
            if (
                self.path.split("?", 1)[0] != "/v1/messages"
                or not 0 < length <= 2_000_000
            ):
                self.send_error(400)
                return
            try:
                request = json.loads(self.rfile.read(length))
                prompts = self.user_prompts(request)
            except (ValueError, KeyError, TypeError):
                self.send_error(400)
                return
            if "agentterm-resource-active" not in prompts:
                self.send_error(400)
                return
            self.server.started.set()
            if not self.server.release.wait(45):
                self.send_error(504)
                return
            try:
                self.write_text_response(request, "AT-RESOURCE-OK")
            except (BrokenPipeError, ConnectionError):
                return
            self.server.responded.set()

    return ActivePromptFixture


def read_bounded_text(path: Path, limit: int = 4096) -> str:
    try:
        raw = path.read_bytes()
    except OSError as error:
        raise resources.ProbeError("daemon_runtime_unavailable") from error
    if len(raw) > limit:
        raise resources.ProbeError("daemon_runtime_limit")
    try:
        return raw.decode("utf-8").strip()
    except UnicodeDecodeError as error:
        raise resources.ProbeError("daemon_runtime_invalid") from error


def http_json(
    url: str,
    token: str,
    *,
    payload: dict[str, Any] | None = None,
    timeout: float = 5,
) -> dict[str, Any]:
    headers = {"Authorization": "Bearer " + token}
    data = None
    if payload is not None:
        headers["Content-Type"] = "application/json"
        data = json.dumps(payload).encode("utf-8")
    request = urllib.request.Request(url, data=data, headers=headers, method="POST" if data else "GET")
    try:
        with urllib.request.urlopen(request, timeout=timeout) as response:
            body = response.read(resources.MAX_RPC_BYTES + 1)
    except (OSError, urllib.error.URLError, urllib.error.HTTPError) as error:
        raise resources.ProbeError("daemon_rpc_unavailable") from error
    if len(body) > resources.MAX_RPC_BYTES:
        raise resources.ProbeError("daemon_rpc_output_limit")
    try:
        decoded = json.loads(body.decode("utf-8"))
    except (UnicodeDecodeError, ValueError) as error:
        raise resources.ProbeError("daemon_rpc_invalid") from error
    if not isinstance(decoded, dict):
        raise resources.ProbeError("daemon_rpc_invalid")
    return decoded


def wait_for_daemon(daemon_data_dir: Path, timeout: float = 25) -> tuple[int, str]:
    endpoint_path = daemon_data_dir / "daemon" / "endpoint"
    token_path = daemon_data_dir / "daemon" / "session.token"
    deadline = time.monotonic() + timeout
    last_error = "daemon_unavailable"
    while time.monotonic() < deadline:
        if endpoint_path.is_file() and token_path.is_file():
            try:
                endpoint_text = read_bounded_text(endpoint_path)
                token = read_bounded_text(token_path, 1024)
                if not endpoint_text.isdigit():
                    raise resources.ProbeError("daemon_runtime_invalid")
                port = int(endpoint_text)
                if not 1 <= port <= 65_535 or not 0 < len(token) <= 512:
                    raise resources.ProbeError("daemon_runtime_invalid")
                health = http_json(f"http://127.0.0.1:{port}/healthz", token)
                features = health.get("features")
                if not isinstance(features, list):
                    raise resources.ProbeError("daemon_capabilities_unavailable")
                if "pty/start" not in features or "pty/direct" not in features:
                    raise resources.ProbeError("background_pty_unavailable")
                return port, token
            except resources.ProbeError as error:
                if error.code == "background_pty_unavailable":
                    raise
                last_error = error.code
        time.sleep(0.2)
    raise resources.ProbeError(last_error)


class DaemonClient:
    def __init__(self, port: int, token: str):
        self.endpoint = f"http://127.0.0.1:{port}/rpc"
        self.token = token
        self.sequence = 0

    def rpc(self, method: str, params: dict[str, Any]) -> Any:
        self.sequence += 1
        response = http_json(
            self.endpoint,
            self.token,
            payload={
                "jsonrpc": "2.0",
                "id": f"resource-{self.sequence}",
                "method": method,
                "params": params,
            },
        )
        if "error" in response:
            raise resources.ProbeError("daemon_rpc_rejected")
        result = response.get("result")
        if not isinstance(result, dict):
            raise resources.ProbeError("daemon_rpc_invalid")
        return result.get("value")


def claude_launch_arguments(session_id: str) -> list[str]:
    return [
        "--session-id",
        session_id,
        "--permission-mode",
        "manual",
        "--model",
        "claude-sonnet-4-6",
        "--strict-mcp-config",
        "--mcp-config",
        '{"mcpServers":{}}',
        "--tools",
        "",
    ]


def session_state(value: Any) -> str:
    return str(value or "").lower()


TERMINAL_QUERIES = (
    (b"\x1b[6n", "\x1b[1;1R"),
    (b"\x1b[c", "\x1b[?1;2c"),
    (b"\x1b[>c", "\x1b[>0;0;0c"),
)


def decode_snapshot_output(snapshot: dict[str, Any]) -> bytes:
    encoded = snapshot.get("outputBase64")
    if not isinstance(encoded, str):
        return b""
    try:
        return base64.b64decode(encoded, validate=True)
    except (ValueError, TypeError) as error:
        raise resources.ProbeError("agent_output_invalid") from error


def terminal_text(raw: bytes) -> str:
    text = raw.decode("utf-8", errors="ignore")
    output: list[str] = []
    escape = 0
    for character in text:
        if escape == 0:
            if character == "\x1b":
                escape = 1
            elif character.isprintable():
                output.append(character)
        elif escape == 1:
            if character == "[":
                escape = 2
            elif character == "]":
                escape = 3
            else:
                escape = 0
        elif escape == 2:
            if "\x40" <= character <= "\x7e":
                escape = 0
        elif escape == 3:
            if character == "\x07":
                escape = 0
            elif character == "\x1b":
                escape = 4
        elif character == "\\":
            escape = 0
    return "".join(output)


def snapshot_session(client: DaemonClient, session_id: str) -> tuple[dict[str, Any], bytes]:
    snapshot = client.rpc("pty/snapshot", {"sessionId": session_id})
    if not isinstance(snapshot, dict):
        raise resources.ProbeError("agent_snapshot_invalid")
    session = snapshot.get("session")
    if not isinstance(session, dict):
        raise resources.ProbeError("agent_snapshot_invalid")
    return session, decode_snapshot_output(snapshot)


def answer_terminal_queries(
    client: DaemonClient,
    session_id: str,
    output: bytes,
    answered: set[bytes],
) -> None:
    for query, response in TERMINAL_QUERIES:
        if query not in answered and query in output:
            client.rpc(
                "pty/input",
                {"sessionId": session_id, "data": response},
            )
            answered.add(query)


def wait_for_claude_ready(
    client: DaemonClient,
    session_id: str,
    *,
    timeout: float = 50,
) -> None:
    deadline = time.monotonic() + timeout
    answered: set[bytes] = set()
    while time.monotonic() < deadline:
        session, output = snapshot_session(client, session_id)
        if session_state(session.get("state")) == "exited":
            raise resources.ProbeError("agent_ready_not_observed")
        answer_terminal_queries(client, session_id, output, answered)
        screen = terminal_text(output)
        if "Trust this folder" in screen or "No, exit" in screen:
            raise resources.ProbeError("agent_directory_trust_missing")
        if "bypass permissions" in screen:
            raise resources.ProbeError("agent_permission_policy_unexpected")
        if any(
            marker in screen
            for marker in (
                "for shortcuts",
                "for help",
                "? for",
                'Try "',
            )
        ):
            return
        time.sleep(0.1)
    raise resources.ProbeError("agent_ready_not_observed")


def wait_for_model_request(
    client: DaemonClient,
    session_id: str,
    model: Any,
    *,
    timeout: float = 50,
) -> None:
    deadline = time.monotonic() + timeout
    answered: set[bytes] = set()
    while time.monotonic() < deadline:
        if model.started.wait(0.2):
            return
        session, output = snapshot_session(client, session_id)
        if session_state(session.get("state")) == "exited":
            raise resources.ProbeError("loopback_request_not_observed")
        answer_terminal_queries(client, session_id, output, answered)
    raise resources.ProbeError("loopback_request_not_observed")


def wait_for_terminal_text(
    client: DaemonClient,
    session_id: str,
    marker: str,
    *,
    timeout: float = 20,
) -> None:
    deadline = time.monotonic() + timeout
    answered: set[bytes] = set()
    while time.monotonic() < deadline:
        session, output = snapshot_session(client, session_id)
        answer_terminal_queries(client, session_id, output, answered)
        if marker in terminal_text(output):
            return
        if session_state(session.get("state")) == "exited":
            raise resources.ProbeError("agent_response_not_observed")
        time.sleep(0.1)
    raise resources.ProbeError("agent_response_not_observed")


def read_ready(
    path: Path,
    host: subprocess.Popen,
    timeout: float = 50,
) -> dict[str, Any]:
    deadline = time.monotonic() + timeout
    while time.monotonic() < deadline:
        if host.poll() is not None:
            raise resources.ProbeError("macos_host_exited")
        if path.is_file():
            try:
                decoded = json.loads(path.read_text(encoding="utf-8"))
            except (OSError, ValueError):
                decoded = None
            if isinstance(decoded, dict):
                return decoded
        time.sleep(0.1)
    raise resources.ProbeError("macos_window_unavailable")


def close_host(
    host: subprocess.Popen,
    shutdown_path: Path,
    desktop_pid: int | None,
    desktop_identity: tuple[int, int] | None,
) -> None:
    try:
        shutdown_path.write_text("shutdown\n", encoding="ascii")
    except OSError:
        pass
    try:
        host.wait(timeout=35)
    except subprocess.TimeoutExpired:
        host.terminate()
        try:
            host.wait(timeout=5)
        except subprocess.TimeoutExpired:
            host.kill()
            host.wait(timeout=5)
    if desktop_pid is not None and desktop_identity is not None:
        table = resources.current_process_table()
        current = table.get(desktop_pid)
        if (
            current is not None
            and current.started_at_ms == desktop_identity[1]
        ):
            try:
                os.kill(desktop_pid, signal.SIGTERM)
            except OSError:
                pass


def stop_isolated_daemon(daemon_binary: Path, environment: dict[str, str]) -> None:
    if not daemon_binary.is_file():
        return
    try:
        subprocess.run(
            [str(daemon_binary), "--stop"],
            env=environment,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.DEVNULL,
            stderr=subprocess.DEVNULL,
            timeout=10,
            check=False,
        )
    except (OSError, subprocess.SubprocessError):
        pass


def run(arguments: argparse.Namespace) -> int:
    artifact = arguments.artifact
    budgets = arguments.budgets
    fixture_class = make_fixture_class(load_claude_fixture_base())
    with tempfile.TemporaryDirectory(
        prefix="agentterm-macos-resources-",
        dir=os.environ.get("RUNNER_TEMP"),
    ) as temporary:
        root = Path(temporary).resolve()
        home = root / "home"
        claude_config = home / ".claude"
        project = root / "project"
        data = root / "data"
        for directory in (home, claude_config, project, data):
            directory.mkdir(parents=True, exist_ok=True)
        fixture_key = "agentterm-loopback-fixture"
        onboarding = json.dumps(
            {
                "hasCompletedOnboarding": True,
                "theme": "dark",
                "customApiKeyResponses": {
                    "approved": [fixture_key[-20:]],
                    "rejected": [],
                },
                "projects": {
                    project.as_posix(): {"hasTrustDialogAccepted": True}
                },
            }
        )
        for directory in (home, claude_config):
            (directory / ".claude.json").write_text(onboarding, encoding="utf-8")

        storage_specs = [
            ("appData", str(data)),
            ("cliProfile", str(home)),
        ]
        resources.start_artifact(
            artifact,
            platform="macos",
            runner=arguments.runner_label,
            commit=arguments.commit or os.environ.get("GITHUB_SHA", ""),
            specifications=storage_specs,
        )

        with ThreadingHTTPServer(("127.0.0.1", 0), fixture_class) as model:
            model.started = threading.Event()
            model.responded = threading.Event()
            model.release = threading.Event()
            model_thread = threading.Thread(target=model.serve_forever, daemon=True)
            model_thread.start()
            environment = {
                key: value
                for key, value in os.environ.items()
                if not key.startswith(
                    ("ANTHROPIC_", "CLAUDE_CODE_", "OPENAI_", "CODEX_")
                )
                and key not in ("CLAUDECODE", "CI")
            }
            environment.update(
                HOME=str(home),
                CLAUDE_CONFIG_DIR=str(claude_config),
                ANTHROPIC_BASE_URL=f"http://127.0.0.1:{model.server_port}",
                ANTHROPIC_MODEL="claude-sonnet-4-6",
                ANTHROPIC_API_KEY=fixture_key,
                DISABLE_AUTOUPDATER="1",
                DISABLE_TELEMETRY="1",
                DISABLE_ERROR_REPORTING="1",
                CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC="1",
                NO_PROXY="127.0.0.1,localhost",
                no_proxy="127.0.0.1,localhost",
                PATH=str(arguments.claude.parent)
                + os.pathsep
                + os.environ.get("PATH", ""),
                AGENTTERM_DAEMON_DATA_DIR=str(data),
                AGENTTERM_BACKGROUND_PTY="1",
            )
            ready_path = root / "ready.json"
            shutdown_path = root / "shutdown"
            host = subprocess.Popen(
                [
                    str(arguments.host_helper),
                    str(arguments.app_executable),
                    str(ready_path),
                    str(shutdown_path),
                ],
                env=environment,
                stdin=subprocess.DEVNULL,
                stdout=subprocess.DEVNULL,
                stderr=subprocess.DEVNULL,
            )
            desktop_pid: int | None = None
            desktop_identity: tuple[int, int] | None = None
            session_id: str | None = None
            client: DaemonClient | None = None
            normal_host_exit = False
            try:
                ready = read_ready(ready_path, host)
                desktop_pid = ready.get("pid")
                cold_start = ready.get("coldStartMs")
                if not isinstance(desktop_pid, int) or desktop_pid <= 0:
                    raise resources.ProbeError("macos_desktop_pid_unavailable")
                if not isinstance(cold_start, int) or cold_start <= 0:
                    raise resources.ProbeError("cold_start_unavailable")
                table = resources.current_process_table()
                desktop_row = table.get(desktop_pid)
                if desktop_row is None or desktop_row.started_at_ms is None:
                    raise resources.ProbeError("root_missing")
                desktop_identity = (desktop_pid, desktop_row.started_at_ms)
                resources.record_cold_start(artifact, cold_start)

                port, token = wait_for_daemon(data)
                client = DaemonClient(port, token)
                time.sleep(4)
                resources.record_sample(
                    artifact,
                    phase="idle-1",
                    root_pid=desktop_pid,
                    daemon_data_dir=str(data),
                    agent_pids=[],
                    require_agent=False,
                    expect_agent_absent=True,
                    specifications=storage_specs,
                )
                time.sleep(5)
                resources.record_sample(
                    artifact,
                    phase="idle-2",
                    root_pid=desktop_pid,
                    daemon_data_dir=str(data),
                    agent_pids=[],
                    require_agent=False,
                    expect_agent_absent=True,
                    specifications=storage_specs,
                )

                session_uuid = str(uuid.uuid4())
                start = client.rpc(
                    "pty/start",
                    {
                        "sessionId": "resource-probe",
                        "program": str(arguments.claude),
                        "args": claude_launch_arguments(session_uuid),
                        "cwd": str(project),
                        "rows": 42,
                        "cols": 130,
                    },
                )
                if not isinstance(start, dict):
                    raise resources.ProbeError("agent_start_invalid")
                session_id = start.get("sessionId")
                agent_pid = start.get("pid")
                start_offset = start.get("offset")
                if not isinstance(session_id, str) or not session_id:
                    raise resources.ProbeError("agent_session_unavailable")
                if not isinstance(agent_pid, int) or agent_pid <= 0:
                    raise resources.ProbeError("agent_pid_unavailable")
                if not isinstance(start_offset, int) or start_offset < 0:
                    raise resources.ProbeError("agent_output_offset_unavailable")

                wait_for_claude_ready(client, session_id)
                client.rpc(
                    "pty/input",
                    {
                        "sessionId": session_id,
                        "data": "agentterm-resource-active",
                    },
                )
                time.sleep(0.16)
                client.rpc(
                    "pty/input",
                    {"sessionId": session_id, "data": "\r"},
                )
                wait_for_model_request(client, session_id, model)
                resources.record_sample(
                    artifact,
                    phase="cli-ready",
                    root_pid=desktop_pid,
                    daemon_data_dir=str(data),
                    agent_pids=[agent_pid],
                    require_agent=True,
                    expect_agent_absent=False,
                    specifications=storage_specs,
                )
                time.sleep(1)
                resources.record_sample(
                    artifact,
                    phase="active-1",
                    root_pid=desktop_pid,
                    daemon_data_dir=str(data),
                    agent_pids=[agent_pid],
                    require_agent=True,
                    expect_agent_absent=False,
                    specifications=storage_specs,
                )
                time.sleep(2)
                resources.record_sample(
                    artifact,
                    phase="active-2",
                    root_pid=desktop_pid,
                    daemon_data_dir=str(data),
                    agent_pids=[agent_pid],
                    require_agent=True,
                    expect_agent_absent=False,
                    specifications=storage_specs,
                )

                model.release.set()
                if not model.responded.wait(15):
                    raise resources.ProbeError("loopback_response_not_observed")
                wait_for_terminal_text(client, session_id, "AT-RESOURCE-OK")
                time.sleep(0.7)
                client.rpc(
                    "pty/input",
                    {"sessionId": session_id, "data": "/exit"},
                )
                time.sleep(0.16)
                client.rpc(
                    "pty/input",
                    {"sessionId": session_id, "data": "\r"},
                )

                final_snapshot: dict[str, Any] | None = None
                deadline = time.monotonic() + 30
                while time.monotonic() < deadline:
                    session, _ = snapshot_session(client, session_id)
                    if session_state(session.get("state")) == "exited":
                        snapshot = client.rpc(
                            "pty/snapshot",
                            {"sessionId": session_id},
                        )
                        if isinstance(snapshot, dict):
                            final_snapshot = snapshot
                            break
                    time.sleep(0.2)
                if final_snapshot is None:
                    raise resources.ProbeError("agent_exit_not_confirmed")
                session = final_snapshot.get("session")
                if not isinstance(session, dict):
                    raise resources.ProbeError("agent_snapshot_invalid")
                exit_code = session.get("exitCode")
                if exit_code is not None and exit_code != 0:
                    raise resources.ProbeError("agent_exit_failed")
                final_offset = session.get("offset")
                if not isinstance(final_offset, int) or final_offset < start_offset:
                    raise resources.ProbeError("agent_output_offset_invalid")
                output_bytes = final_offset - start_offset
                if output_bytes <= 0:
                    raise resources.ProbeError("agent_output_missing")
                encoded_output = final_snapshot.get("outputBase64")
                if isinstance(encoded_output, str):
                    try:
                        base64.b64decode(encoded_output, validate=True)
                    except (ValueError, TypeError) as error:
                        raise resources.ProbeError("agent_output_invalid") from error
                artifact_data = resources.load_json(artifact)
                artifact_data["agentOutput"] = {
                    "stream": "daemon-pty",
                    "startOffsetBytes": start_offset,
                    "endOffsetBytes": final_offset,
                    "bytes": output_bytes,
                    "exitCode": exit_code,
                    "observedAt": resources.utc_now(),
                }
                resources.write_json(artifact, artifact_data)

                time.sleep(0.7)
                resources.record_sample(
                    artifact,
                    phase="post-cli-exit",
                    root_pid=desktop_pid,
                    daemon_data_dir=str(data),
                    agent_pids=[],
                    require_agent=False,
                    expect_agent_absent=True,
                    specifications=storage_specs,
                )

                shutdown_path.write_text("shutdown\n", encoding="ascii")
                host.wait(timeout=35)
                if host.returncode != 0:
                    raise resources.ProbeError("macos_normal_exit_failed")
                normal_host_exit = True
                resources.verify_exit(
                    artifact,
                    phase="post-exit",
                    wait_ms=10_000,
                    specifications=storage_specs,
                )
                return resources.evaluate_artifact(artifact, budgets)
            finally:
                model.release.set()
                if client is not None and session_id:
                    try:
                        client.rpc("pty/stop", {"sessionId": session_id})
                    except resources.ProbeError:
                        pass
                if not normal_host_exit:
                    close_host(
                        host,
                        shutdown_path,
                        desktop_pid,
                        desktop_identity,
                    )
                stop_isolated_daemon(
                    arguments.daemon,
                    environment,
                )
                model.shutdown()
                model_thread.join(timeout=5)


def parse_arguments() -> argparse.Namespace:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--app-executable", type=Path, required=True)
    parser.add_argument("--daemon", type=Path, required=True)
    parser.add_argument("--host-helper", type=Path, required=True)
    parser.add_argument("--claude", type=Path, required=True)
    parser.add_argument("--artifact", type=Path, required=True)
    parser.add_argument("--budgets", type=Path, required=True)
    parser.add_argument("--runner-label", default="macos-latest")
    parser.add_argument("--commit", default=os.environ.get("GITHUB_SHA", ""))
    return parser.parse_args()


def main() -> int:
    arguments = parse_arguments()
    try:
        for label, path in (
            ("app executable", arguments.app_executable),
            ("bundled daemon", arguments.daemon),
            ("host helper", arguments.host_helper),
            ("Claude CLI", arguments.claude),
        ):
            if not path.is_file():
                raise resources.ProbeError("required_binary_missing")
        return run(arguments)
    except resources.ProbeError as error:
        resources.record_failure(arguments.artifact, error.code)
        print(f"macOS packaged resource acceptance failed: {error.code}", file=sys.stderr)
        return 1
    except (OSError, subprocess.SubprocessError):
        resources.record_failure(arguments.artifact, "macos_probe_failed")
        print("macOS packaged resource acceptance failed: macos_probe_failed", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
