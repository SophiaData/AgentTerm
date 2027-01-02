#!/usr/bin/env python3
"""Collect and validate packaged AgentTerm resource baselines.

The artifact deliberately contains only labels, counts, byte sizes, CPU
seconds, timestamps, PIDs, parent PIDs, start identities, and explicit
unavailable reasons. It never stores command lines, environments, paths,
credentials, or transcript/log contents.
"""

from __future__ import annotations

import argparse
import base64
import calendar
import json
import os
from pathlib import Path
import shutil
import stat
import subprocess
import sys
import tempfile
import threading
import time
from typing import Any, Iterable
import urllib.error
import urllib.request


SCHEMA_VERSION = 1
ARTIFACT_KIND = "agentterm.packaged-resource-baseline"
MAX_PROCESSES = 16_384
MAX_PROCESS_TABLE_BYTES = 4 * 1024 * 1024
MAX_PROCESS_COMMAND_TIMEOUT_SECONDS = 15
MAX_RPC_BYTES = 256 * 1024
MAX_STORAGE_ENTRIES = 50_000
MAX_STORAGE_BYTES = 512 * 1024 * 1024
MAX_STORAGE_DEPTH = 16
REQUIRED_PHASES = ("idle-1", "idle-2", "cli-ready", "active-1", "active-2")
BUDGET_METRIC_MAP = {
    "coldStartMsMax": "coldStartMs",
    "idleWorkbenchRssBytesMax": "idleWorkbenchRssBytesPeak",
    "idleDaemonRssBytesMax": "idleDaemonRssBytesPeak",
    "idleWorkbenchCpuSecondsMax": "idleWorkbenchCpuSeconds",
    "idleDaemonCpuSecondsMax": "idleDaemonCpuSeconds",
    "activeWorkbenchRssBytesMax": "activeWorkbenchRssBytesPeak",
    "activeDaemonRssBytesMax": "activeDaemonRssBytesPeak",
    "activeAgentRssBytesMax": "activeAgentRssBytesPeak",
    "activeTotalRssBytesMax": "activeTotalRssBytesPeak",
    "activeWorkbenchCpuSecondsMax": "activeWorkbenchCpuSeconds",
    "activeDaemonCpuSecondsMax": "activeDaemonCpuSeconds",
    "activeAgentCpuSecondsMax": "activeAgentCpuSeconds",
    "activeTotalCpuSecondsMax": "activeTotalCpuSeconds",
    "appDataPeakBytesMax": "appDataPeakBytes",
    "appDataGrowthBytesMax": "appDataGrowthBytes",
    "cliProfilePeakBytesMax": "cliProfilePeakBytes",
    "cliProfileGrowthBytesMax": "cliProfileGrowthBytes",
    "logTranscriptPeakBytesMax": "logTranscriptPeakBytes",
    "logTranscriptGrowthBytesMax": "logTranscriptGrowthBytes",
    "residualProcessesMax": "residualProcesses",
}
REQUIRED_BUDGET_KEYS = tuple(BUDGET_METRIC_MAP)
LOG_SUFFIXES = {".log", ".jsonl", ".ndjson"}


class ProbeError(RuntimeError):
    def __init__(self, code: str):
        self.code = code
        super().__init__(code)


class ProcessRow:
    __slots__ = ("pid", "parent_pid", "rss_bytes", "cpu_seconds", "started_at_ms")

    def __init__(
        self,
        pid: int,
        parent_pid: int,
        rss_bytes: int | None,
        cpu_seconds: float | None,
        started_at_ms: int | None,
    ):
        self.pid = pid
        self.parent_pid = parent_pid
        self.rss_bytes = rss_bytes
        self.cpu_seconds = cpu_seconds
        self.started_at_ms = started_at_ms


def utc_now() -> str:
    return time.strftime("%Y-%m-%dT%H:%M:%SZ", time.gmtime())


def epoch_ms() -> int:
    return int(time.time() * 1000)


def load_json(path: Path) -> dict[str, Any]:
    try:
        return json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        raise ProbeError("artifact_unreadable") from error


def write_json(path: Path, value: dict[str, Any]) -> None:
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_name(path.name + ".tmp")
    temporary.write_text(
        json.dumps(value, ensure_ascii=False, indent=2, sort_keys=True) + "\n",
        encoding="utf-8",
    )
    os.replace(temporary, path)


def run_bounded_command(
    argv: list[str],
    *,
    timeout: float,
    max_bytes: int,
    env: dict[str, str] | None = None,
) -> bytes:
    """Run one read-only probe command with timeout and output-byte caps."""
    try:
        process = subprocess.Popen(
            argv,
            stdin=subprocess.DEVNULL,
            stdout=subprocess.PIPE,
            stderr=subprocess.STDOUT,
            env=env,
        )
    except OSError as error:
        raise ProbeError("platform_command_unavailable") from error
    buffer = bytearray()
    oversized = False

    def reader() -> None:
        nonlocal oversized
        assert process.stdout is not None
        while True:
            chunk = process.stdout.read(65_536)
            if not chunk:
                return
            if len(buffer) + len(chunk) > max_bytes:
                oversized = True
                try:
                    process.kill()
                except OSError:
                    pass
                return
            buffer.extend(chunk)

    thread = threading.Thread(target=reader, daemon=True)
    thread.start()
    try:
        process.wait(timeout=timeout)
    except subprocess.TimeoutExpired as error:
        try:
            process.kill()
        except OSError:
            pass
        process.wait(timeout=5)
        thread.join(timeout=2)
        raise ProbeError("platform_command_timeout") from error
    thread.join(timeout=2)
    if thread.is_alive():
        raise ProbeError("platform_command_output_limit")
    if oversized:
        raise ProbeError("platform_command_output_limit")
    if process.returncode != 0:
        raise ProbeError("platform_command_failed")
    return bytes(buffer)


def parse_macos_cpu_seconds(value: str) -> float:
    days = 0
    if "-" in value:
        day_text, value = value.split("-", 1)
        days = int(day_text)
    fields = value.split(":")
    if len(fields) == 2:
        seconds = int(fields[0]) * 60 + float(fields[1])
    elif len(fields) == 3:
        seconds = int(fields[0]) * 3600 + int(fields[1]) * 60 + float(fields[2])
    else:
        raise ProbeError("process_table_invalid")
    return days * 86_400 + seconds


def parse_macos_process_table(output: bytes) -> dict[int, ProcessRow]:
    try:
        text = output.decode("utf-8", errors="strict")
    except UnicodeDecodeError as error:
        raise ProbeError("process_table_invalid") from error
    table: dict[int, ProcessRow] = {}
    for line in text.splitlines():
        if not line.strip():
            continue
        fields = line.split()
        if len(fields) != 9:
            raise ProbeError("process_table_invalid")
        try:
            pid = int(fields[0])
            parent_pid = int(fields[1])
            rss_bytes = int(fields[2]) * 1024
            cpu_seconds = parse_macos_cpu_seconds(fields[3])
            started = time.strptime(
                " ".join(fields[4:]), "%a %b %d %H:%M:%S %Y"
            )
            started_at_ms = calendar.timegm(started) * 1000
        except (ValueError, OverflowError) as error:
            raise ProbeError("process_table_invalid") from error
        if pid <= 0:
            continue
        if pid in table:
            raise ProbeError("process_table_duplicate_pid")
        if len(table) >= MAX_PROCESSES:
            raise ProbeError("process_limit_exceeded")
        table[pid] = ProcessRow(
            pid,
            parent_pid,
            rss_bytes,
            cpu_seconds,
            started_at_ms,
        )
    if not table:
        raise ProbeError("process_table_unavailable")
    return table


def parse_windows_process_table(output: bytes) -> dict[int, ProcessRow]:
    try:
        raw = json.loads(output.decode("utf-8", errors="strict"))
    except (UnicodeDecodeError, ValueError) as error:
        raise ProbeError("process_table_invalid") from error
    if isinstance(raw, dict):
        rows = [raw]
    elif isinstance(raw, list):
        rows = raw
    else:
        raise ProbeError("process_table_invalid")
    if len(rows) > MAX_PROCESSES:
        raise ProbeError("process_limit_exceeded")
    table: dict[int, ProcessRow] = {}
    for item in rows:
        if not isinstance(item, dict):
            raise ProbeError("process_table_invalid")
        try:
            pid = int(item["pid"])
            parent_pid = int(item["parentPid"])
            rss_value = item.get("rssBytes")
            cpu_value = item.get("cpuSeconds")
            started_value = item.get("startedAtMs")
            rss_bytes = None if rss_value is None else max(0, int(rss_value))
            cpu_seconds = None if cpu_value is None else max(0.0, float(cpu_value))
            started_at_ms = None if started_value is None else int(started_value)
        except (KeyError, TypeError, ValueError) as error:
            raise ProbeError("process_table_invalid") from error
        if pid <= 0:
            continue
        if pid in table:
            raise ProbeError("process_table_duplicate_pid")
        table[pid] = ProcessRow(
            pid,
            parent_pid,
            rss_bytes,
            cpu_seconds,
            started_at_ms,
        )
    if not table:
        raise ProbeError("process_table_unavailable")
    return table


def windows_process_table() -> dict[int, ProcessRow]:
    shell = shutil.which("pwsh") or shutil.which("powershell.exe")
    if not shell:
        raise ProbeError("platform_command_unavailable")
    script = r"""
$ErrorActionPreference = 'Stop'
$rows = @(Get-CimInstance Win32_Process | ForEach-Object {
  $created = $null
  if ($null -ne $_.CreationDate) {
    $created = ([DateTimeOffset]$_.CreationDate).ToUnixTimeMilliseconds()
  }
  $rss = $null
  if ($null -ne $_.WorkingSetSize) { $rss = [uint64]$_.WorkingSetSize }
  [pscustomobject]@{
    pid = [int]$_.ProcessId
    parentPid = [int]$_.ParentProcessId
    rssBytes = $rss
    cpuSeconds = ([double]$_.KernelModeTime + [double]$_.UserModeTime) / 10000000.0
    startedAtMs = $created
  }
})
ConvertTo-Json -InputObject $rows -Compress -Depth 2
"""
    encoded = base64.b64encode(script.encode("utf-16le")).decode("ascii")
    output = run_bounded_command(
        [
            shell,
            "-NoLogo",
            "-NoProfile",
            "-NonInteractive",
            "-EncodedCommand",
            encoded,
        ],
        timeout=MAX_PROCESS_COMMAND_TIMEOUT_SECONDS,
        max_bytes=MAX_PROCESS_TABLE_BYTES,
    )
    return parse_windows_process_table(output)


def macos_process_table() -> dict[int, ProcessRow]:
    environment = os.environ.copy()
    environment["LC_ALL"] = "C"
    environment["TZ"] = "UTC"
    output = run_bounded_command(
        ["/bin/ps", "-axo", "pid=,ppid=,rss=,time=,lstart="],
        timeout=MAX_PROCESS_COMMAND_TIMEOUT_SECONDS,
        max_bytes=MAX_PROCESS_TABLE_BYTES,
        env=environment,
    )
    return parse_macos_process_table(output)


def current_process_table() -> dict[int, ProcessRow]:
    if os.name == "nt":
        return windows_process_table()
    if sys.platform == "darwin":
        return macos_process_table()
    raise ProbeError("platform_unsupported")


def storage_limits(
    max_entries: int = MAX_STORAGE_ENTRIES,
    max_bytes: int = MAX_STORAGE_BYTES,
    max_depth: int = MAX_STORAGE_DEPTH,
) -> dict[str, int]:
    return {
        "max_entries": max_entries,
        "max_bytes": max_bytes,
        "max_depth": max_depth,
    }


def scan_storage(
    specifications: Iterable[tuple[str, str]],
    limits: dict[str, int] | None = None,
) -> dict[str, dict[str, Any]]:
    """Scan configured roots without following links or reading file bodies."""
    limits = limits or storage_limits()
    grouped: dict[str, list[Path]] = {}
    for label, path in specifications:
        grouped.setdefault(label, []).append(Path(path))
    results: dict[str, dict[str, Any]] = {}
    for label in sorted(grouped):
        unique: list[Path] = []
        missing_roots = 0
        seen: set[str] = set()
        for candidate in grouped[label]:
            if not candidate.exists():
                missing_roots += 1
                continue
            try:
                resolved = candidate.resolve(strict=True)
            except OSError as error:
                raise ProbeError("storage_unavailable") from error
            key = os.path.normcase(str(resolved))
            if key not in seen:
                seen.add(key)
                unique.append(resolved)
        if not unique:
            results[label] = {
                "status": "unavailable",
                "unavailableReason": "not_created",
                "bytes": None,
                "fileCount": None,
                "directoryCount": None,
                "logTranscriptBytes": None,
                "otherBytes": None,
                "missingRootCount": missing_roots,
                "symlinkCount": None,
            }
            continue
        unique.sort(key=lambda value: len(str(value)))
        deduplicated: list[Path] = []
        for candidate in unique:
            if any(
                candidate == existing or existing in candidate.parents
                for existing in deduplicated
            ):
                continue
            deduplicated.append(candidate)
        unique = deduplicated
        entries = 0
        files = 0
        directories = 0
        total_bytes = 0
        log_bytes = 0
        symlinks = 0
        for root in unique:
            stack: list[tuple[Path, int]] = [(root, 0)]
            while stack:
                directory, depth = stack.pop()
                try:
                    iterator = os.scandir(directory)
                except OSError as error:
                    raise ProbeError("storage_unavailable") from error
                with iterator:
                    for entry in iterator:
                        entries += 1
                        if entries > limits["max_entries"]:
                            raise ProbeError("storage_limit_exceeded")
                        try:
                            if entry.is_symlink():
                                symlinks += 1
                                continue
                            metadata = entry.stat(follow_symlinks=False)
                        except OSError as error:
                            raise ProbeError("storage_unavailable") from error
                        if stat.S_ISDIR(metadata.st_mode):
                            directories += 1
                            if depth >= limits["max_depth"]:
                                raise ProbeError("storage_limit_exceeded")
                            stack.append((Path(entry.path), depth + 1))
                        elif stat.S_ISREG(metadata.st_mode):
                            files += 1
                            total_bytes += metadata.st_size
                            if total_bytes > limits["max_bytes"]:
                                raise ProbeError("storage_limit_exceeded")
                            if Path(entry.name).suffix.lower() in LOG_SUFFIXES:
                                log_bytes += metadata.st_size
        results[label] = {
            "status": "available",
            "unavailableReason": None,
            "bytes": total_bytes,
            "fileCount": files,
            "directoryCount": directories,
            "logTranscriptBytes": log_bytes,
            "otherBytes": total_bytes - log_bytes,
            "missingRootCount": missing_roots,
            "symlinkCount": symlinks,
        }
    return results


def runtime_daemon_pid(daemon_data_dir: str, wait_ms: int = 10_000) -> int:
    root = Path(daemon_data_dir)
    endpoint_path = root / "daemon" / "endpoint"
    token_path = root / "daemon" / "session.token"
    deadline = time.monotonic() + wait_ms / 1000.0
    while True:
        if endpoint_path.is_file() and token_path.is_file():
            try:
                endpoint = endpoint_path.read_text(encoding="utf-8").strip()
                token = token_path.read_text(encoding="utf-8").strip()
            except OSError:
                endpoint = ""
                token = ""
            if endpoint.isdigit() and 1 <= int(endpoint) <= 65_535 and 0 < len(token) <= 512:
                payload = json.dumps(
                    {
                        "jsonrpc": "2.0",
                        "id": "resource-baseline",
                        "method": "runtime.status",
                        "params": None,
                    }
                ).encode("utf-8")
                request = urllib.request.Request(
                    f"http://127.0.0.1:{endpoint}/rpc",
                    data=payload,
                    headers={
                        "Authorization": "Bearer " + token,
                        "Content-Type": "application/json",
                    },
                    method="POST",
                )
                try:
                    with urllib.request.urlopen(request, timeout=5) as response:
                        body = response.read(MAX_RPC_BYTES + 1)
                    if len(body) > MAX_RPC_BYTES:
                        raise ProbeError("rpc_output_limit")
                    decoded = json.loads(body.decode("utf-8"))
                    result = decoded.get("result")
                    if isinstance(result, dict) and result.get("kind") == "RuntimeStatus":
                        value = result.get("value")
                        if isinstance(value, dict):
                            pid = value.get("daemonPid")
                            if isinstance(pid, int) and pid > 0:
                                return pid
                except (
                    OSError,
                    ValueError,
                    UnicodeDecodeError,
                    urllib.error.URLError,
                    urllib.error.HTTPError,
                ):
                    pass
        if time.monotonic() >= deadline:
            raise ProbeError("daemon_status_unavailable")
        time.sleep(0.2)


def process_identity(
    proc: ProcessRow, *, require_start: bool = True
) -> dict[str, int]:
    if require_start and proc.started_at_ms is None:
        raise ProbeError("process_identity_unavailable")
    assert proc.started_at_ms is not None
    return {"pid": proc.pid, "startedAtMs": proc.started_at_ms}


def children_index(table: dict[int, ProcessRow]) -> dict[int, list[int]]:
    children: dict[int, list[int]] = {}
    for proc in table.values():
        children.setdefault(proc.parent_pid, []).append(proc.pid)
    for values in children.values():
        values.sort()
    return children


def subtree(
    table: dict[int, ProcessRow],
    children: dict[int, list[int]],
    root_pid: int,
) -> set[int]:
    if root_pid not in table:
        return set()
    owned: set[int] = {root_pid}
    stack = [root_pid]
    while stack:
        parent = stack.pop()
        for child in children.get(parent, ()):
            if child not in owned:
                owned.add(child)
                stack.append(child)
    return owned


def chain_reaches_root(
    table: dict[int, ProcessRow],
    pid: int,
    root_pid: int,
) -> bool:
    seen: set[int] = set()
    current = pid
    while current != root_pid:
        if current in seen or current not in table:
            return False
        seen.add(current)
        parent = table[current].parent_pid
        if parent <= 0 or parent == current or parent not in table:
            return False
        current = parent
    return True


def aggregate_group(
    table: dict[int, ProcessRow],
    pids: set[int],
    *,
    unavailable_reason: str | None = None,
) -> dict[str, Any]:
    if not pids:
        return {
            "status": "unavailable",
            "processCount": None,
            "rssBytes": None,
            "cpuSeconds": None,
            "unavailableReason": unavailable_reason or "not_present",
        }
    ordered = sorted(pids)
    if any(
        table[pid].rss_bytes is None or table[pid].cpu_seconds is None
        for pid in ordered
    ):
        return {
            "status": "unavailable",
            "processCount": len(ordered),
            "rssBytes": None,
            "cpuSeconds": None,
            "unavailableReason": "process_metrics_unavailable",
        }
    rss_bytes = sum(int(table[pid].rss_bytes) for pid in ordered)
    cpu_seconds = sum(float(table[pid].cpu_seconds) for pid in ordered)
    if rss_bytes <= 0:
        return {
            "status": "unavailable",
            "processCount": len(ordered),
            "rssBytes": None,
            "cpuSeconds": None,
            "unavailableReason": "rss_unavailable",
        }
    return {
        "status": "available",
        "processCount": len(ordered),
        "rssBytes": rss_bytes,
        "cpuSeconds": round(cpu_seconds, 6),
        "unavailableReason": None,
    }


def validate_identity(
    expected: dict[str, Any] | None,
    actual: dict[str, int],
    *,
    role: str,
) -> None:
    if not expected:
        return
    if int(expected.get("pid", -1)) != actual["pid"]:
        raise ProbeError(f"{role}_identity_changed")
    if int(expected.get("startedAtMs", -1)) != actual["startedAtMs"]:
        raise ProbeError("process_identity_mismatch")


def analyze_process_table(
    table: dict[int, ProcessRow],
    *,
    root_pid: int,
    daemon_pid: int,
    agent_pids: list[int],
    expected_identities: dict[str, Any] | None = None,
    require_agent: bool = False,
    expect_agent_absent: bool = False,
) -> dict[str, Any]:
    if root_pid not in table:
        raise ProbeError("root_missing")
    root = table[root_pid]
    root_identity = process_identity(root)
    validate_identity(
        (expected_identities or {}).get("desktop"),
        root_identity,
        role="desktop",
    )
    if daemon_pid not in table:
        raise ProbeError("daemon_missing")
    daemon = table[daemon_pid]
    daemon_identity = process_identity(daemon)
    validate_identity(
        (expected_identities or {}).get("daemon"),
        daemon_identity,
        role="daemon",
    )
    if not chain_reaches_root(table, daemon_pid, root_pid):
        raise ProbeError("incomplete_parent_chain")

    if require_agent and not agent_pids:
        raise ProbeError("agent_missing")
    if expect_agent_absent and agent_pids:
        raise ProbeError("agent_unexpected")

    previous_agents = {
        (int(item["pid"]), int(item["startedAtMs"]))
        for item in (expected_identities or {}).get("agents", [])
        if isinstance(item, dict)
        and isinstance(item.get("pid"), int)
        and isinstance(item.get("startedAtMs"), int)
    }
    if expect_agent_absent:
        for pid, started_at in previous_agents:
            existing = table.get(pid)
            if existing is None:
                continue
            if existing.started_at_ms is None:
                raise ProbeError("process_identity_unavailable")
            if existing.started_at_ms == started_at:
                raise ProbeError("agent_residual")

    agent_roots = sorted(set(agent_pids))
    known_agent_identities: list[dict[str, int]] = []
    for pid in agent_roots:
        if pid not in table:
            raise ProbeError("agent_missing")
        identity = process_identity(table[pid], require_start=True)
        for previous in previous_agents:
            if previous[0] == pid and previous[1] != identity["startedAtMs"]:
                raise ProbeError("process_identity_mismatch")
        if not chain_reaches_root(table, pid, root_pid):
            raise ProbeError("incomplete_parent_chain")
        known_agent_identities.append(identity)

    children = children_index(table)
    root_tree = subtree(table, children, root_pid)
    daemon_tree = subtree(table, children, daemon_pid)
    agent_tree: set[int] = set()
    for pid in agent_roots:
        agent_tree.update(subtree(table, children, pid))
    workbench_tree = root_tree - daemon_tree - agent_tree
    daemon_only = daemon_tree - agent_tree
    if not workbench_tree:
        raise ProbeError("workbench_empty")
    if not daemon_only:
        raise ProbeError("daemon_empty")

    for pid in sorted(root_tree | daemon_tree | agent_tree):
        proc = table[pid]
        if pid == root_pid:
            continue
        parent = table.get(proc.parent_pid)
        if parent is None:
            raise ProbeError("incomplete_parent_chain")
        if (
            proc.started_at_ms is None
            or parent.started_at_ms is None
            or proc.started_at_ms < parent.started_at_ms
        ):
            raise ProbeError("process_birth_inconsistent")

    workbench_group = aggregate_group(table, workbench_tree)
    daemon_group = aggregate_group(table, daemon_only)
    if agent_tree:
        agent_group = aggregate_group(table, agent_tree)
    else:
        reason = "confirmed_absent" if previous_agents else "not_started"
        agent_group = aggregate_group(table, agent_tree, unavailable_reason=reason)
    total_group = aggregate_group(table, root_tree | daemon_tree | agent_tree)
    for group_name, group in (
        ("workbench", workbench_group),
        ("daemon", daemon_group),
        ("total", total_group),
    ):
        if group["status"] != "available":
            raise ProbeError(f"{group_name}_metrics_unavailable")
    if require_agent and agent_group["status"] != "available":
        raise ProbeError("agent_metrics_unavailable")

    processes: list[dict[str, Any]] = []
    for pid in sorted(root_tree | daemon_tree | agent_tree):
        proc = table[pid]
        if pid == root_pid:
            role = "desktop"
        elif pid in agent_tree:
            role = "agent"
        elif pid in daemon_only:
            role = "daemon"
        else:
            role = "workbench"
        processes.append(
            {
                "pid": pid,
                "parentPid": proc.parent_pid,
                "role": role,
                "startedAtMs": proc.started_at_ms,
                "rssBytes": proc.rss_bytes,
                "cpuSeconds": None
                if proc.cpu_seconds is None
                else round(proc.cpu_seconds, 6),
            }
        )

    return {
        "groups": {
            "workbench": workbench_group,
            "daemon": daemon_group,
            "agent": agent_group,
            "total": total_group,
        },
        "processes": processes,
        "identities": {
            "desktop": root_identity,
            "daemon": daemon_identity,
            "agents": [
                {"pid": pid, "startedAtMs": started}
                for pid, started in sorted(
                    previous_agents
                    | {
                        (identity["pid"], identity["startedAtMs"])
                        for identity in known_agent_identities
                    }
                )
            ],
        },
        "parentChainComplete": True,
    }


def storage_specs(arguments: list[list[str]] | None) -> list[tuple[str, str]]:
    return [(str(item[0]), str(item[1])) for item in (arguments or [])]


def start_artifact(
    artifact_path: Path,
    *,
    platform: str,
    runner: str,
    commit: str,
    specifications: list[tuple[str, str]],
) -> None:
    if not commit:
        raise ProbeError("commit_unavailable")
    artifact = {
        "schemaVersion": SCHEMA_VERSION,
        "kind": ARTIFACT_KIND,
        "metadata": {
            "platform": platform,
            "runner": runner,
            "commit": commit,
            "workflow": os.environ.get("GITHUB_WORKFLOW") or "packages.yml",
            "runId": os.environ.get("GITHUB_RUN_ID"),
            "runAttempt": os.environ.get("GITHUB_RUN_ATTEMPT"),
            "createdAt": utc_now(),
            "units": {
                "time": "milliseconds",
                "memory": "bytes",
                "cpu": "cpu-seconds",
                "storage": "bytes",
                "cpuPercent": "percent",
            },
        },
        "coldStartMs": None,
        "baselineStorage": {},
        "samples": [],
        "identities": {"desktop": None, "daemon": None, "agents": []},
        "exitChecks": [],
        "agentOutput": None,
        "evaluation": {
            "status": "pending",
            "evaluatedAt": None,
        },
    }
    write_json(artifact_path, artifact)
    artifact["baselineStorage"] = scan_storage(specifications)
    write_json(artifact_path, artifact)


def record_cold_start(artifact_path: Path, cold_start_ms: int) -> None:
    artifact = load_json(artifact_path)
    if cold_start_ms <= 0:
        raise ProbeError("cold_start_unavailable")
    artifact["coldStartMs"] = cold_start_ms
    artifact.setdefault("metadata", {})["coldStartRecordedAt"] = utc_now()
    write_json(artifact_path, artifact)


def record_sample(
    artifact_path: Path,
    *,
    phase: str,
    root_pid: int,
    daemon_data_dir: str,
    agent_pids: list[int],
    require_agent: bool,
    expect_agent_absent: bool,
    specifications: list[tuple[str, str]],
) -> None:
    artifact = load_json(artifact_path)
    daemon_pid = runtime_daemon_pid(daemon_data_dir)
    table = current_process_table()
    analyzed = analyze_process_table(
        table,
        root_pid=root_pid,
        daemon_pid=daemon_pid,
        agent_pids=agent_pids,
        expected_identities=artifact.get("identities"),
        require_agent=require_agent,
        expect_agent_absent=expect_agent_absent,
    )
    sampled_at_ms = epoch_ms()
    artifact["identities"] = analyzed["identities"]
    artifact["samples"].append(
        {
            "phase": phase,
            "sampledAt": utc_now(),
            "sampledAtMs": sampled_at_ms,
            "complete": True,
            "parentChainComplete": analyzed["parentChainComplete"],
            "rootPid": root_pid,
            "daemonPid": daemon_pid,
            "agentPids": sorted(set(agent_pids)),
            "groups": analyzed["groups"],
            "processes": analyzed["processes"],
            "storage": scan_storage(specifications),
        }
    )
    write_json(artifact_path, artifact)


def observed_identities(artifact: dict[str, Any]) -> dict[tuple[str, int], dict[str, int]]:
    identities: dict[tuple[str, int], dict[str, int]] = {}
    for sample in artifact.get("samples", []):
        for process in sample.get("processes", []):
            pid = process.get("pid")
            started = process.get("startedAtMs")
            role = process.get("role")
            if (
                isinstance(pid, int)
                and isinstance(started, int)
                and isinstance(role, str)
            ):
                identities[(role, pid)] = {"pid": pid, "startedAtMs": started}
    for role in ("desktop", "daemon"):
        item = artifact.get("identities", {}).get(role)
        if isinstance(item, dict):
            pid = item.get("pid")
            started = item.get("startedAtMs")
            if isinstance(pid, int) and isinstance(started, int):
                identities[(role, pid)] = {
                    "pid": pid,
                    "startedAtMs": started,
                }
    for item in artifact.get("identities", {}).get("agents", []):
        if not isinstance(item, dict):
            continue
        pid = item.get("pid")
        started = item.get("startedAtMs")
        if isinstance(pid, int) and isinstance(started, int):
            identities[("agent", pid)] = {"pid": pid, "startedAtMs": started}
    return identities


def find_residuals(
    table: dict[int, ProcessRow],
    identities: dict[tuple[str, int], dict[str, int]],
) -> tuple[list[dict[str, Any]], int]:
    residuals: list[dict[str, Any]] = []
    reused = 0
    for (role, pid), expected in sorted(identities.items()):
        current = table.get(pid)
        if current is None:
            continue
        if current.started_at_ms is None:
            raise ProbeError("process_identity_unavailable")
        if current.started_at_ms == expected["startedAtMs"]:
            residuals.append(
                {
                    "pid": pid,
                    "parentPid": current.parent_pid,
                    "role": role,
                    "startedAtMs": current.started_at_ms,
                }
            )
        else:
            reused += 1
    return residuals, reused


def verify_exit(
    artifact_path: Path,
    *,
    phase: str,
    wait_ms: int,
    specifications: list[tuple[str, str]],
) -> None:
    artifact = load_json(artifact_path)
    identities = observed_identities(artifact)
    if not identities:
        raise ProbeError("no_process_identities")
    deadline = time.monotonic() + wait_ms / 1000.0
    residuals: list[dict[str, Any]] = []
    reused = 0
    while True:
        residuals, reused = find_residuals(current_process_table(), identities)
        if not residuals or time.monotonic() >= deadline:
            break
        time.sleep(0.25)
    artifact["exitChecks"].append(
        {
            "phase": phase,
            "checkedAt": utc_now(),
            "checkedIdentities": len(identities),
            "reusedPidCount": reused,
            "residualProcessCount": len(residuals),
            "residuals": residuals,
            "confirmedAbsent": len(residuals) == 0,
            "storage": scan_storage(specifications),
        }
    )
    write_json(artifact_path, artifact)
    if residuals:
        raise ProbeError("residual_processes")


def find_phase(artifact: dict[str, Any], phase: str) -> dict[str, Any]:
    matches = [item for item in artifact.get("samples", []) if item.get("phase") == phase]
    if not matches:
        raise ProbeError("required_phase_missing")
    return matches[-1]


def available_group(sample: dict[str, Any], group: str) -> dict[str, Any]:
    value = sample.get("groups", {}).get(group)
    if not isinstance(value, dict) or value.get("status") != "available":
        raise ProbeError(f"{group}_metrics_unavailable")
    if value.get("processCount") is None or value.get("rssBytes") is None:
        raise ProbeError(f"{group}_metrics_unavailable")
    if value.get("cpuSeconds") is None:
        raise ProbeError(f"{group}_cpu_unavailable")
    if int(value["rssBytes"]) <= 0:
        raise ProbeError(f"{group}_rss_unavailable")
    return value


def cpu_delta(first: dict[str, Any], second: dict[str, Any], group: str) -> float:
    before = float(available_group(first, group)["cpuSeconds"])
    after = float(available_group(second, group)["cpuSeconds"])
    if after + 0.000001 < before:
        raise ProbeError("cpu_counter_regressed")
    return round(max(0.0, after - before), 6)


def rss_peak(samples: Iterable[dict[str, Any]], group: str) -> int:
    return max(int(available_group(sample, group)["rssBytes"]) for sample in samples)


def storage_peak(
    artifact: dict[str, Any],
    label: str,
) -> tuple[int, int, int, int]:
    baseline = artifact.get("baselineStorage", {}).get(label)
    if not isinstance(baseline, dict) or baseline.get("status") != "available":
        raise ProbeError("baseline_storage_unavailable")
    snapshots: list[dict[str, Any]] = []
    for sample in artifact.get("samples", []):
        value = sample.get("storage", {}).get(label)
        if isinstance(value, dict) and value.get("status") == "available":
            snapshots.append(value)
    for check in artifact.get("exitChecks", []):
        value = check.get("storage", {}).get(label)
        if isinstance(value, dict) and value.get("status") == "available":
            snapshots.append(value)
    if not snapshots:
        raise ProbeError("storage_snapshot_unavailable")
    baseline_bytes = int(baseline["bytes"])
    baseline_logs = int(baseline["logTranscriptBytes"])
    peak_bytes = max(
        [baseline_bytes] + [int(item["bytes"]) for item in snapshots]
    )
    peak_logs = max(
        [baseline_logs] + [int(item["logTranscriptBytes"]) for item in snapshots]
    )
    return baseline_bytes, baseline_logs, peak_bytes, peak_logs


def evaluate_artifact_data(
    artifact: dict[str, Any],
    budgets: dict[str, Any],
) -> tuple[dict[str, Any], dict[str, int | float], list[str]]:
    metadata = artifact.get("metadata", {})
    platform = metadata.get("platform")
    if platform not in ("windows", "macos"):
        raise ProbeError("platform_invalid")
    required = [find_phase(artifact, phase) for phase in REQUIRED_PHASES]
    idle_one, idle_two, cli_ready, active_one, active_two = required
    for sample in required:
        if sample.get("complete") is not True:
            raise ProbeError("required_sample_incomplete")
        if sample.get("parentChainComplete") is not True:
            raise ProbeError("incomplete_parent_chain")

    for idle in (idle_one, idle_two):
        available_group(idle, "workbench")
        available_group(idle, "daemon")
        agent = idle.get("groups", {}).get("agent")
        if not isinstance(agent, dict) or agent.get("status") != "unavailable":
            raise ProbeError("idle_agent_unavailable_state_invalid")
        if agent.get("unavailableReason") != "not_started":
            raise ProbeError("idle_agent_state_invalid")

    for active in (cli_ready, active_one, active_two):
        available_group(active, "workbench")
        available_group(active, "daemon")
        available_group(active, "agent")
        available_group(active, "total")

    active_agents_one = {
        (item["pid"], item["startedAtMs"])
        for item in active_one.get("processes", [])
        if item.get("role") == "agent"
        and isinstance(item.get("pid"), int)
        and isinstance(item.get("startedAtMs"), int)
    }
    active_agents_two = {
        (item["pid"], item["startedAtMs"])
        for item in active_two.get("processes", [])
        if item.get("role") == "agent"
        and isinstance(item.get("pid"), int)
        and isinstance(item.get("startedAtMs"), int)
    }
    if not active_agents_one or not active_agents_one.intersection(active_agents_two):
        raise ProbeError("agent_identity_changed")

    cold_start = artifact.get("coldStartMs")
    if not isinstance(cold_start, int) or cold_start <= 0:
        raise ProbeError("cold_start_unavailable")
    idle_duration_ms = int(idle_two["sampledAtMs"]) - int(idle_one["sampledAtMs"])
    active_duration_ms = int(active_two["sampledAtMs"]) - int(active_one["sampledAtMs"])
    if idle_duration_ms <= 0 or active_duration_ms <= 0:
        raise ProbeError("sample_interval_invalid")

    idle_workbench_cpu = cpu_delta(idle_one, idle_two, "workbench")
    idle_daemon_cpu = cpu_delta(idle_one, idle_two, "daemon")
    active_workbench_cpu = cpu_delta(active_one, active_two, "workbench")
    active_daemon_cpu = cpu_delta(active_one, active_two, "daemon")
    active_agent_cpu = cpu_delta(active_one, active_two, "agent")
    active_total_cpu = cpu_delta(active_one, active_two, "total")

    (
        app_data_baseline,
        app_data_log_baseline,
        app_data_peak,
        app_data_log_peak,
    ) = storage_peak(artifact, "appData")
    (
        cli_baseline,
        cli_log_baseline,
        cli_peak,
        cli_log_peak,
    ) = storage_peak(artifact, "cliProfile")
    app_data_growth = app_data_peak - app_data_baseline
    app_data_log_growth = app_data_log_peak - app_data_log_baseline
    cli_growth = cli_peak - cli_baseline
    cli_log_growth = cli_log_peak - cli_log_baseline
    log_peak = max(cli_log_peak, app_data_log_peak)

    exit_check = None
    for check in reversed(artifact.get("exitChecks", [])):
        if check.get("phase") == "post-exit":
            exit_check = check
            break
    if not exit_check:
        raise ProbeError("exit_check_missing")
    if exit_check.get("confirmedAbsent") is not True:
        raise ProbeError("residual_processes")
    if int(exit_check.get("residualProcessCount", -1)) != 0:
        raise ProbeError("residual_processes")
    if int(exit_check.get("checkedIdentities", 0)) <= 0:
        raise ProbeError("exit_check_incomplete")

    metrics: dict[str, int | float] = {
        "coldStartMs": cold_start,
        "idleWorkbenchRssBytesPeak": rss_peak((idle_one, idle_two), "workbench"),
        "idleDaemonRssBytesPeak": rss_peak((idle_one, idle_two), "daemon"),
        "idleWorkbenchCpuSeconds": idle_workbench_cpu,
        "idleDaemonCpuSeconds": idle_daemon_cpu,
        "idleWorkbenchCpuPercent": round(
            idle_workbench_cpu / (idle_duration_ms / 1000.0) * 100.0, 3
        ),
        "idleDaemonCpuPercent": round(
            idle_daemon_cpu / (idle_duration_ms / 1000.0) * 100.0, 3
        ),
        "activeDurationMs": active_duration_ms,
        "activeWorkbenchRssBytesPeak": rss_peak(
            (cli_ready, active_one, active_two), "workbench"
        ),
        "activeDaemonRssBytesPeak": rss_peak(
            (cli_ready, active_one, active_two), "daemon"
        ),
        "activeAgentRssBytesPeak": rss_peak(
            (cli_ready, active_one, active_two), "agent"
        ),
        "activeTotalRssBytesPeak": rss_peak(
            (cli_ready, active_one, active_two), "total"
        ),
        "activeWorkbenchCpuSeconds": active_workbench_cpu,
        "activeDaemonCpuSeconds": active_daemon_cpu,
        "activeAgentCpuSeconds": active_agent_cpu,
        "activeTotalCpuSeconds": active_total_cpu,
        "activeWorkbenchCpuPercent": round(
            active_workbench_cpu / (active_duration_ms / 1000.0) * 100.0, 3
        ),
        "activeDaemonCpuPercent": round(
            active_daemon_cpu / (active_duration_ms / 1000.0) * 100.0, 3
        ),
        "activeAgentCpuPercent": round(
            active_agent_cpu / (active_duration_ms / 1000.0) * 100.0, 3
        ),
        "activeTotalCpuPercent": round(
            active_total_cpu / (active_duration_ms / 1000.0) * 100.0, 3
        ),
        "appDataPeakBytes": app_data_peak,
        "appDataGrowthBytes": app_data_growth,
        "cliProfilePeakBytes": cli_peak,
        "cliProfileGrowthBytes": cli_growth,
        "logTranscriptPeakBytes": log_peak,
        "logTranscriptGrowthBytes": max(cli_log_growth, app_data_log_growth),
        "residualProcesses": int(exit_check["residualProcessCount"]),
    }
    agent_output = artifact.get("agentOutput")
    if isinstance(agent_output, dict) and isinstance(agent_output.get("bytes"), int):
        metrics["agentOutputBytes"] = agent_output["bytes"]

    check_status = budgets.get("status")
    checks: list[dict[str, Any]] = []
    if check_status == "calibrated":
        platform_budgets = budgets.get("platforms", {}).get(platform)
        if not isinstance(platform_budgets, dict):
            raise ProbeError("budget_profile_missing")
        for key in REQUIRED_BUDGET_KEYS:
            if key not in platform_budgets:
                raise ProbeError("budget_key_missing")
        for key, budget in platform_budgets.items():
            metric_key = BUDGET_METRIC_MAP.get(key, key)
            if metric_key not in metrics or not isinstance(budget, (int, float)):
                continue
            actual = metrics[metric_key]
            passed = actual <= budget
            checks.append(
                {
                    "metric": key,
                    "actual": actual,
                    "budget": budget,
                    "pass": passed,
                }
            )
        failed = [item for item in checks if not item["pass"]]
        evaluation = {
            "status": "failed" if failed else "pass",
            "budgetStatus": "calibrated",
            "budgetProfile": budgets.get("platformProfile"),
            "evaluatedAt": utc_now(),
            "checks": checks,
            "failed": len(failed),
        }
    elif check_status == "observe":
        evaluation = {
            "status": "observed",
            "budgetStatus": "observe",
            "evaluatedAt": utc_now(),
            "checks": [],
            "failed": 0,
        }
    else:
        raise ProbeError("budget_status_invalid")

    summary = [
        f"### AgentTerm packaged resource baseline ({metadata.get('runner')})",
        "",
        f"- Commit: `{metadata.get('commit')}`",
        f"- Result: `{evaluation['status']}` (budget: `{evaluation['budgetStatus']}`)",
        f"- Cold start: {metrics['coldStartMs']} ms",
        f"- Idle workbench RSS peak: {metrics['idleWorkbenchRssBytesPeak']} bytes; daemon: {metrics['idleDaemonRssBytesPeak']} bytes",
        f"- Idle CPU delta: workbench {metrics['idleWorkbenchCpuSeconds']} cpu-s; daemon {metrics['idleDaemonCpuSeconds']} cpu-s",
        f"- Active RSS peak: workbench {metrics['activeWorkbenchRssBytesPeak']} bytes; daemon {metrics['activeDaemonRssBytesPeak']} bytes; agent {metrics['activeAgentRssBytesPeak']} bytes; total {metrics['activeTotalRssBytesPeak']} bytes",
        f"- Active CPU delta: workbench {metrics['activeWorkbenchCpuSeconds']} cpu-s; daemon {metrics['activeDaemonCpuSeconds']} cpu-s; agent {metrics['activeAgentCpuSeconds']} cpu-s; total {metrics['activeTotalCpuSeconds']} cpu-s",
        f"- Storage peak: appData {metrics['appDataPeakBytes']} bytes; CLI profile {metrics['cliProfilePeakBytes']} bytes; log/transcript {metrics['logTranscriptPeakBytes']} bytes",
        f"- Post-exit residual processes: {metrics['residualProcesses']}",
    ]
    if evaluation["status"] == "failed":
        failed_names = ", ".join(item["metric"] for item in evaluation["checks"] if not item["pass"])
        summary.append(f"- Failed budget checks: {failed_names}")
    return evaluation, metrics, summary


def evaluate_artifact(artifact_path: Path, budgets_path: Path) -> int:
    artifact = load_json(artifact_path)
    budgets = load_json(budgets_path)
    evaluation, metrics, summary = evaluate_artifact_data(artifact, budgets)
    artifact["evaluation"] = evaluation
    artifact["metrics"] = metrics
    write_json(artifact_path, artifact)
    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary_path:
        with open(summary_path, "a", encoding="utf-8") as summary_file:
            summary_file.write("\n".join(summary) + "\n\n")
    return 0 if evaluation["status"] in ("pass", "observed") else 1


def record_failure(artifact_path: Path, code: str) -> None:
    if not artifact_path.is_file():
        return
    try:
        artifact = load_json(artifact_path)
    except ProbeError:
        return
    artifact["evaluation"] = {
        "status": "failed",
        "reason": code,
        "evaluatedAt": utc_now(),
    }
    try:
        write_json(artifact_path, artifact)
    except OSError:
        pass
    summary_path = os.environ.get("GITHUB_STEP_SUMMARY")
    if summary_path:
        try:
            with open(summary_path, "a", encoding="utf-8") as summary_file:
                summary_file.write(
                    f"\n### AgentTerm packaged resource baseline\n\n- Result: `failed` (`{code}`)\n\n"
                )
        except OSError:
            pass


def self_test() -> None:
    def rows(*items: ProcessRow) -> dict[int, ProcessRow]:
        return {item.pid: item for item in items}

    base = rows(
        ProcessRow(100, 1, 500, 1.0, 1000),
        ProcessRow(101, 100, 200, 0.1, 1100),
        ProcessRow(110, 100, 300, 0.2, 1200),
        ProcessRow(120, 110, 400, 0.5, 1300),
    )
    analyzed = analyze_process_table(
        base,
        root_pid=100,
        daemon_pid=110,
        agent_pids=[120],
        require_agent=True,
    )
    assert analyzed["groups"]["workbench"]["rssBytes"] == 700
    assert analyzed["groups"]["daemon"]["rssBytes"] == 300
    assert analyzed["groups"]["agent"]["rssBytes"] == 400
    assert analyzed["groups"]["total"]["rssBytes"] == 1400
    assert analyzed["parentChainComplete"] is True

    missing_root = rows(
        ProcessRow(110, 100, 300, 0.2, 1200),
        ProcessRow(120, 110, 400, 0.5, 1300),
    )
    try:
        analyze_process_table(
            missing_root,
            root_pid=100,
            daemon_pid=110,
            agent_pids=[120],
            require_agent=True,
        )
    except ProbeError as error:
        assert error.code == "root_missing"
    else:
        raise AssertionError("missing root was accepted")

    incomplete = rows(
        ProcessRow(100, 1, 500, 1.0, 1000),
        ProcessRow(110, 100, 300, 0.2, 1200),
        ProcessRow(130, 999, 400, 0.5, 1300),
    )
    try:
        analyze_process_table(
            incomplete,
            root_pid=100,
            daemon_pid=110,
            agent_pids=[130],
            require_agent=True,
        )
    except ProbeError as error:
        assert error.code == "incomplete_parent_chain"
    else:
        raise AssertionError("incomplete parent chain was accepted")

    try:
        analyze_process_table(
            base,
            root_pid=100,
            daemon_pid=110,
            agent_pids=[120],
            expected_identities={
                "desktop": {"pid": 100, "startedAtMs": 999},
                "daemon": {"pid": 110, "startedAtMs": 1200},
                "agents": [],
            },
            require_agent=True,
        )
    except ProbeError as error:
        assert error.code == "process_identity_mismatch"
    else:
        raise AssertionError("PID/start identity mismatch was accepted")

    inconsistent_birth = dict(base)
    inconsistent_birth[121] = ProcessRow(121, 120, 50, 0.01, 1250)
    try:
        analyze_process_table(
            inconsistent_birth,
            root_pid=100,
            daemon_pid=110,
            agent_pids=[120],
            require_agent=True,
        )
    except ProbeError as error:
        assert error.code == "process_birth_inconsistent"
    else:
        raise AssertionError("child born before parent was accepted")

    try:
        run_bounded_command(
            [sys.executable, "-c", "print('x' * 4096)"],
            timeout=5,
            max_bytes=512,
        )
    except ProbeError as error:
        assert error.code == "platform_command_output_limit"
    else:
        raise AssertionError("oversized command output was accepted")

    with tempfile.TemporaryDirectory(prefix="agentterm-resource-self-test-") as directory:
        root = Path(directory)
        (root / "large.log").write_bytes(b"x" * 2048)
        try:
            scan_storage(
                [("probe", str(root))],
                limits=storage_limits(max_entries=10, max_bytes=1024, max_depth=4),
            )
        except ProbeError as error:
            assert error.code == "storage_limit_exceeded"
        else:
            raise AssertionError("oversized storage scan was accepted")

    identities = {("agent", 120): {"pid": 120, "startedAtMs": 1300}}
    residuals, reused = find_residuals(base, identities)
    assert len(residuals) == 1 and reused == 0
    reused_table = rows(ProcessRow(120, 110, 400, 0.5, 2300))
    residuals, reused = find_residuals(reused_table, identities)
    assert not residuals and reused == 1

    unavailable = aggregate_group(
        rows(ProcessRow(200, 100, None, 0.1, 2000)),
        {200},
    )
    assert unavailable["status"] == "unavailable"
    assert unavailable["unavailableReason"] == "process_metrics_unavailable"

    valid_artifact = {
        "metadata": {
            "platform": "windows",
            "runner": "windows-latest",
            "commit": "self-test",
        },
        "coldStartMs": 1000,
        "baselineStorage": {
            "appData": {
                "status": "available",
                "bytes": 100,
                "logTranscriptBytes": 0,
            },
            "cliProfile": {
                "status": "available",
                "bytes": 100,
                "logTranscriptBytes": 0,
            },
        },
        "samples": [],
        "exitChecks": [
            {
                "phase": "post-exit",
                "confirmedAbsent": True,
                "checkedIdentities": 1,
                "residualProcessCount": 0,
                "storage": {
                    "appData": {
                        "status": "available",
                        "bytes": 150,
                        "logTranscriptBytes": 50,
                    },
                    "cliProfile": {
                        "status": "available",
                        "bytes": 150,
                        "logTranscriptBytes": 50,
                    },
                },
            }
        ],
    }

    def group_entry(rss: int, cpu: float) -> dict[str, Any]:
        return {
            "status": "available",
            "processCount": 1,
            "rssBytes": rss,
            "cpuSeconds": cpu,
            "unavailableReason": None,
        }

    def build_sample(
        phase: str,
        at_ms: int,
        workbench_rss: int,
        daemon_rss: int,
        agent_rss: int | None,
        workbench_cpu: float,
        daemon_cpu: float,
        agent_cpu: float | None = None,
    ) -> dict[str, Any]:
        agent_group = (
            group_entry(agent_rss, float(agent_cpu))
            if agent_rss is not None and agent_cpu is not None
            else {
                "status": "unavailable",
                "processCount": None,
                "rssBytes": None,
                "cpuSeconds": None,
                "unavailableReason": "not_started",
            }
        )
        total_rss = workbench_rss + daemon_rss + (agent_rss or 0)
        total_cpu = workbench_cpu + daemon_cpu + (agent_cpu or 0)
        return {
            "phase": phase,
            "sampledAtMs": at_ms,
            "complete": True,
            "parentChainComplete": True,
            "groups": {
                "workbench": group_entry(workbench_rss, workbench_cpu),
                "daemon": group_entry(daemon_rss, daemon_cpu),
                "agent": agent_group,
                "total": group_entry(total_rss, total_cpu),
            },
            "processes": (
                [
                    {
                        "pid": 120,
                        "startedAtMs": 1300,
                        "role": "agent",
                    }
                ]
                if agent_rss is not None
                else []
            ),
            "storage": {},
        }

    valid_artifact["samples"] = [
        build_sample("idle-1", 1000, 700, 300, None, 1.0, 0.2),
        build_sample("idle-2", 6000, 710, 301, None, 1.1, 0.3),
        build_sample("cli-ready", 7000, 720, 302, 400, 1.2, 0.4, 0.5),
        build_sample("active-1", 8000, 730, 303, 410, 1.3, 0.5, 0.6),
        build_sample("active-2", 10000, 740, 304, 420, 1.4, 0.6, 0.7),
    ]
    budgets = {
        "status": "calibrated",
        "platformProfile": "self-test",
        "platforms": {
            "windows": {
                **{
                    key: 1_000_000_000
                    for key in REQUIRED_BUDGET_KEYS
                },
                "coldStartMsMax": 5000,
                "residualProcessesMax": 0,
            }
        },
    }
    evaluation, _, _ = evaluate_artifact_data(valid_artifact, budgets)
    assert evaluation["status"] == "pass"
    failed_artifact = json.loads(json.dumps(valid_artifact))
    failed_artifact["coldStartMs"] = 6000
    evaluation, _, _ = evaluate_artifact_data(failed_artifact, budgets)
    assert evaluation["status"] == "failed"
    residual_artifact = json.loads(json.dumps(valid_artifact))
    residual_artifact["exitChecks"][0]["residualProcessCount"] = 1
    residual_artifact["exitChecks"][0]["confirmedAbsent"] = False
    try:
        evaluate_artifact_data(residual_artifact, budgets)
    except ProbeError as error:
        assert error.code == "residual_processes"
    else:
        raise AssertionError("residual process check was accepted")
    print("packaged resource baseline self-test passed")


def build_parser() -> argparse.ArgumentParser:
    parser = argparse.ArgumentParser(description=__doc__)
    subcommands = parser.add_subparsers(dest="command", required=True)

    def storage_arguments(command: argparse.ArgumentParser) -> None:
        command.add_argument(
            "--storage",
            action="append",
            nargs=2,
            metavar=("LABEL", "PATH"),
            default=[],
        )

    start = subcommands.add_parser("start")
    start.add_argument("--artifact", type=Path, required=True)
    start.add_argument("--platform", choices=("windows", "macos"), required=True)
    start.add_argument("--runner", required=True)
    start.add_argument(
        "--commit",
        default=os.environ.get("GITHUB_SHA", ""),
    )
    storage_arguments(start)

    cold = subcommands.add_parser("cold-start")
    cold.add_argument("--artifact", type=Path, required=True)
    cold.add_argument("--ms", type=int, required=True)

    sample = subcommands.add_parser("sample")
    sample.add_argument("--artifact", type=Path, required=True)
    sample.add_argument("--phase", required=True)
    sample.add_argument("--root-pid", type=int, required=True)
    sample.add_argument("--daemon-data-dir", required=True)
    sample.add_argument("--agent-pid", action="append", type=int, default=[])
    state = sample.add_mutually_exclusive_group()
    state.add_argument("--require-agent", action="store_true")
    state.add_argument("--expect-agent-absent", action="store_true")
    storage_arguments(sample)

    exit_check = subcommands.add_parser("verify-exit")
    exit_check.add_argument("--artifact", type=Path, required=True)
    exit_check.add_argument("--phase", default="post-exit")
    exit_check.add_argument("--wait-ms", type=int, default=10_000)
    storage_arguments(exit_check)

    evaluate = subcommands.add_parser("evaluate")
    evaluate.add_argument("--artifact", type=Path, required=True)
    evaluate.add_argument("--budgets", type=Path, required=True)

    subcommands.add_parser("self-test")
    return parser


def main() -> int:
    parser = build_parser()
    arguments = parser.parse_args()
    artifact_path = getattr(arguments, "artifact", None)
    try:
        if arguments.command == "self-test":
            self_test()
            return 0
        if arguments.command == "start":
            start_artifact(
                arguments.artifact,
                platform=arguments.platform,
                runner=arguments.runner,
                commit=arguments.commit,
                specifications=storage_specs(arguments.storage),
            )
            return 0
        if arguments.command == "cold-start":
            record_cold_start(arguments.artifact, arguments.ms)
            return 0
        if arguments.command == "sample":
            record_sample(
                arguments.artifact,
                phase=arguments.phase,
                root_pid=arguments.root_pid,
                daemon_data_dir=arguments.daemon_data_dir,
                agent_pids=arguments.agent_pid,
                require_agent=arguments.require_agent,
                expect_agent_absent=arguments.expect_agent_absent,
                specifications=storage_specs(arguments.storage),
            )
            return 0
        if arguments.command == "verify-exit":
            verify_exit(
                arguments.artifact,
                phase=arguments.phase,
                wait_ms=arguments.wait_ms,
                specifications=storage_specs(arguments.storage),
            )
            return 0
        if arguments.command == "evaluate":
            return evaluate_artifact(arguments.artifact, arguments.budgets)
        raise ProbeError("command_invalid")
    except ProbeError as error:
        if artifact_path is not None:
            record_failure(artifact_path, error.code)
        print(f"packaged resource baseline failed: {error.code}", file=sys.stderr)
        return 1


if __name__ == "__main__":
    raise SystemExit(main())
