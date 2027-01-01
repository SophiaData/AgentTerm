"""Exercise the actual daemon TLS listener with a temporary local test identity."""

import json
import os
from pathlib import Path
import re
import socket
import ssl
import subprocess
import sys
import tempfile
import time
import urllib.error
import urllib.request


def redact_browser_output(detail, admin_token):
    text = detail.replace(admin_token, "[redacted]")
    text = re.sub(
        r"https?://[^\s\"'`]+[?&]mobile=1#[^\s\"'`]*",
        "[redacted-pairing-link]",
        text,
        flags=re.IGNORECASE,
    )
    text = re.sub(
        r"#endpoint=[^\s\"'`]*",
        "#[redacted-pairing-link]",
        text,
        flags=re.IGNORECASE,
    )
    text = re.sub(
        r"Bearer\s+[^\s\"'`]+",
        "Bearer [redacted]",
        text,
        flags=re.IGNORECASE,
    )
    return re.sub(
        r"([?&#]token=)[^&\s\"'`]+",
        r"\1[redacted]",
        text,
        flags=re.IGNORECASE,
    )


def run_browser_acceptance(admin_endpoint, admin_token, probe):
    script = Path(__file__).with_name("check-mobile-browser.mjs")
    configuration = json.dumps({
        "adminEndpoint": admin_endpoint,
        "adminToken": admin_token,
    })
    result = subprocess.run(
        ["node", str(script), str(probe)],
        input=configuration,
        capture_output=True,
        encoding="utf-8",
        timeout=180,
        check=False,
    )
    if result.returncode != 0:
        detail = (result.stderr or result.stdout).strip()
        detail = redact_browser_output(detail, admin_token)
        raise AssertionError(
            "mobile browser acceptance failed: " + detail[-2000:]
        )
    print(result.stdout.strip())


def main():
    binary = Path(sys.argv[1]).resolve(strict=True)
    assets = Path(sys.argv[2]).resolve(strict=True)
    options = sys.argv[3:]
    browser_probe = None
    if "--browser" in options:
        position = options.index("--browser")
        if position + 1 >= len(options):
            raise SystemExit("--browser requires a Playwright probe directory")
        browser_probe = Path(options[position + 1]).resolve(strict=True)
    with tempfile.TemporaryDirectory(prefix="agentterm-mobile-") as directory:
        root = Path(directory)
        ca_certificate = root / "ca-cert.pem"
        ca_key = root / "ca-key.pem"
        certificate = root / "cert.pem"
        private_key = root / "key.pem"
        csr = root / "server.csr"
        ca_config = root / "ca.cnf"
        extensions = root / "server-ext.cnf"
        ca_config.write_text(
            "[req]\n"
            "distinguished_name = req_distinguished_name\n"
            "prompt = no\n"
            "x509_extensions = v3_ca\n"
            "\n"
            "[req_distinguished_name]\n"
            "CN = AgentTerm test CA\n"
            "\n"
            "[v3_ca]\n"
            "basicConstraints = critical, CA:TRUE\n"
            "keyUsage = critical, keyCertSign, cRLSign\n"
            "subjectKeyIdentifier = hash\n",
            encoding="ascii",
        )
        subprocess.run(
            ["openssl", "req", "-x509", "-newkey", "rsa:2048", "-nodes",
             "-keyout", str(ca_key), "-out", str(ca_certificate), "-days", "1",
             "-config", str(ca_config)],
            check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        subprocess.run(
            ["openssl", "req", "-new", "-newkey", "rsa:2048", "-nodes",
             "-keyout", str(private_key), "-out", str(csr),
             "-subj", "/CN=localhost"],
            check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        extensions.write_text(
            "basicConstraints=critical,CA:FALSE\n"
            "keyUsage=critical,digitalSignature,keyEncipherment\n"
            "authorityKeyIdentifier=keyid,issuer\n"
            "subjectAltName=DNS:localhost\n",
            encoding="ascii",
        )
        subprocess.run(
            ["openssl", "x509", "-req", "-in", str(csr),
             "-CA", str(ca_certificate), "-CAkey", str(ca_key),
             "-CAcreateserial", "-days", "1", "-out", str(certificate),
             "-extfile", str(extensions)],
            check=True, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL,
        )
        ports = []
        for _ in range(2):
            with socket.socket() as sock:
                sock.bind(("127.0.0.1", 0))
                ports.append(sock.getsockname()[1])
        tls_port, remote_port = ports
        environment = os.environ.copy()
        project = (root / "remote-project").resolve()
        project.mkdir()
        project_id = str(project)
        if os.name == "nt" and not project_id.startswith("\\\\?\\"):
            project_id = "\\\\?\\" + project_id
        for arguments in [
            ["init", "-q"],
            ["-c", "user.name=CI", "-c", "user.email=ci@example.invalid",
             "commit", "--allow-empty", "-qm", "base"],
        ]:
            subprocess.run(["git", "-C", str(project), *arguments], check=True)
        # Exercise the real scheduler and subprocess lifecycle without using a
        # runner's provider credentials. A fixture is not a native CLI verdict.
        worker = root / "remote-worker.py"
        receipt = root / "started.txt"
        worker.write_text(
            "import os, pathlib, sys, time\n"
            "with pathlib.Path(sys.argv[1]).open('a', encoding='ascii') as out:\n"
            "    out.write(os.environ['AGENTTERM_RUN_ID'] + '\\n')\n"
            "time.sleep(12)\n", encoding="ascii",
        )
        environment.update({
            "AGENTTERM_CODER_BIN": sys.executable,
            "AGENTTERM_CODER_ARGS_JSON": json.dumps([str(worker), str(receipt)]),
            "AGENTTERM_REVIEWER_BIN": sys.executable,
            "AGENTTERM_REVIEWER_ARGS_JSON": json.dumps(["-c", "raise SystemExit(1)"]),
            "AGENTTERM_DAEMON_DATA_DIR": str(root / "data"),
            "AGENTTERM_MOBILE_BIND": f"127.0.0.1:{tls_port}",
            "AGENTTERM_MOBILE_ENDPOINT": f"https://localhost:{tls_port}",
            "AGENTTERM_MOBILE_CERT": str(certificate),
            "AGENTTERM_MOBILE_KEY": str(private_key),
            "AGENTTERM_REMOTE_BIND": f"0.0.0.0:{remote_port}",
            "AGENTTERM_REMOTE_CERT": str(certificate),
            "AGENTTERM_REMOTE_KEY": str(private_key),
            "AGENTTERM_REMOTE_CA": str(ca_certificate),
        })
        if "--bundled" in options:
            environment.pop("AGENTTERM_MOBILE_ASSETS", None)
        else:
            environment["AGENTTERM_MOBILE_ASSETS"] = str(assets)
        (root / "data").mkdir()
        process = subprocess.Popen([str(binary)], env=environment,
                                   stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
        local_endpoint = None
        admin = None
        controller = None
        controller_endpoint = None
        controller_session = None
        try:
            def await_endpoint(child, data):
                runtime = data / "daemon"
                deadline = time.monotonic() + 20
                while time.monotonic() < deadline:
                    assert child.poll() is None, "daemon exited during startup"
                    if (runtime / "endpoint").is_file() and (runtime / "session.token").is_file():
                        endpoint = (runtime / "endpoint").read_text().strip()
                        authorization = (runtime / "session.token").read_text().strip()
                        if endpoint and authorization:
                            return "http://127.0.0.1:" + endpoint, authorization
                    time.sleep(0.1)
                raise AssertionError("daemon endpoint unavailable")

            local_endpoint, admin = await_endpoint(process, root / "data")
            controller_dir = root / "controller"
            controller_dir.mkdir()
            client_env = {key: value for key, value in os.environ.items()
                          if not key.startswith(("AGENTTERM_REMOTE_", "AGENTTERM_MOBILE_"))}
            client_env["AGENTTERM_DAEMON_DATA_DIR"] = str(controller_dir)
            client_env["AGENTTERM_REMOTE_CA"] = str(ca_certificate)
            controller = subprocess.Popen([str(binary)], env=client_env,
                                          stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
            controller_endpoint, controller_session = await_endpoint(controller, controller_dir)
            assert controller_endpoint != local_endpoint
            secure_endpoint = environment["AGENTTERM_MOBILE_ENDPOINT"]
            context = ssl.create_default_context(cafile=str(ca_certificate))

            def request(endpoint, path, authorization=None, payload=None, tls=None):
                headers = {"Content-Type": "application/json"}
                if authorization is not None:
                    headers["Authorization"] = "Bearer " + authorization
                data = None if payload is None else json.dumps(payload).encode()
                req = urllib.request.Request(endpoint + path, data=data, headers=headers)
                try:
                    with urllib.request.urlopen(req, context=tls, timeout=5) as response:
                        return response.status, response.read()
                except urllib.error.HTTPError as error:
                    return error.code, error.read()

            def rpc(endpoint, authorization, method, params=None, tls=None):
                status, body = request(endpoint, "/rpc", authorization, {
                    "jsonrpc": "2.0", "id": "mobile-check", "method": method,
                    "params": params,
                }, tls)
                return status, json.loads(body)

            def local(method, params=None):
                if method.startswith("host/"):
                    endpoint, access = controller_endpoint, controller_session
                else:
                    endpoint, access = local_endpoint, admin
                status, result = rpc(endpoint, access, method, params)
                if status != 200 or "error" in result:
                    code = result.get("error", {}).get("code", "invalid")
                    raise AssertionError(f"{method}: {status} {code}")
                return result["result"].get("value")

            assert local("mobile/endpoint") == secure_endpoint
            remote_endpoint = f"https://localhost:{remote_port}"
            remote_pair = local("remote/pairingCreate")
            registration = {
                "id": "remote-fixture", "name": "localhost",
                "address": f"127.0.0.1:{remote_port}",
                "transport": "lan", "enabled": True,
                "pairingToken": remote_pair,
            }
            local("host/register", registration)
            assert local("host/list")[0].get("pairingToken") is None
            status, remote_health = request(
                remote_endpoint, "/healthz",
                remote_pair, tls=context,
            )
            assert status == 200 and json.loads(remote_health)["status"] == "ok"
            local("host/connect", {"id": "remote-fixture"})
            status, denied = rpc(
                remote_endpoint,
                remote_pair,
                "daemon/stop",
                tls=context,
            )
            assert status == 403 and process.poll() is None and "error" in denied
            status, denied = rpc(
                remote_endpoint,
                remote_pair,
                "board/taskCreate",
                {"task": {}},
                tls=context,
            )
            assert status == 403 and "error" in denied
            host = {"id": "remote-fixture"}
            for forbidden in ["board/snapshot", "remote/authorize", "workflow.promote",
                              "remote/pairingCreate", "host/taskStart", "board/humanFinalize"]:
                status, _ = rpc(remote_endpoint, remote_pair, forbidden, {}, context)
                assert status == 403, forbidden
            status, _ = request(remote_endpoint, "/identity", tls=context)
            assert status == 401
            status, _ = request(remote_endpoint, "/healthz", admin, tls=context)
            assert status == 401
            _, unbound = rpc(remote_endpoint, remote_pair, "remote/status", {}, context)
            assert "error" in unbound
            local("board/taskImport", {"task": {
                "id": "fixture-task", "projectId": project_id, "title": "fixture",
                "sourceSystem": "fixture", "sourceTaskId": "fixture-task",
                "status": "Todo", "maxReviewRounds": 1, "reviewRound": 0,
                "humanApproved": False, "createdAt": 0, "updatedAt": 0,
            }})
            entry = {"dispatch": {
                "issueId": "fixture-issue", "taskId": "fixture-task", "worktreeId": "",
            }}
            queued = local("workflow.enqueue", entry)
            previous = local("remote/preview")["task"]
            local("workflow.cancel_queued", {"taskId": "fixture-task", "sequence": queued[0]["sequence"]})
            local("workflow.enqueue", entry)
            _, stale = rpc(local_endpoint, admin, "remote/authorize", previous)
            assert "error" in stale
            current = local("remote/preview")["task"]
            assert previous["runId"] != current["runId"]
            _, revoked = rpc(local_endpoint, admin, "remote/authorize", {**current, "baseSha": "wrong"})
            assert "error" in revoked
            local("remote/authorize", current)
            assert local("host/taskStatus", host) == current
            start = {"runId": current["runId"]}
            for params in [{"runId": previous["runId"]}, {**start, "argv": ["invalid"]}]:
                _, rejected = rpc(remote_endpoint, remote_pair, "remote/start", params, context)
                assert "error" in rejected
            launched = local("host/taskStart", {**host, **start})
            assert launched["status"] == "RUNNING" and launched["runId"] == current["runId"]
            _, repeated = rpc(remote_endpoint, remote_pair, "remote/start", start, context)
            assert "error" in repeated
            deadline = time.monotonic() + 5
            while time.monotonic() < deadline:
                if receipt.exists() and receipt.stat().st_size:
                    break
                time.sleep(0.05)
            assert receipt.read_text().splitlines() == [current["runId"]]
            local("host/forget", host)
            _, disconnected = rpc(controller_endpoint, controller_session, "host/taskStatus", host)
            assert disconnected["error"]["code"] == "NOT_FOUND"
            local("host/register", registration)
            observed = local("host/taskStatus", host)
            assert observed["runId"] == current["runId"] and observed["status"] != "QUEUED"
            assert local("workflow.queue") == []
            _, isolated = rpc(controller_endpoint, controller_session, "board/snapshot")
            assert isolated["result"]["value"]["tasks"] == []
            assert local("board/snapshot")["tasks"][0]["humanApproved"] is False
            assert receipt.read_text().splitlines() == [current["runId"]]
            print("HTTPS: two isolated daemons, one admitted worker, reconnect verified, replay denied")
            local("remote/pairingRevoke")
            _, denied = rpc(controller_endpoint, controller_session, "host/taskStatus", host)
            assert denied["error"]["code"] == "HOST_AUTH_FAILED"
            status, _ = request(remote_endpoint, "/healthz", remote_pair, tls=context)
            assert status == 401
            status, page = request(secure_endpoint, "/?mobile=1", tls=context)
            assert status == 200 and b'id="root"' in page
            assert page == (assets / "index.html").read_bytes()
            asset = re.search(rb'src="(/assets/[^" ]+\.js)"', page)
            assert asset is not None, "built mobile page has no JavaScript entry"
            status, javascript = request(secure_endpoint, asset.group(1).decode(), tls=context)
            assert status == 200 and len(javascript) > 0
            status, _ = request(secure_endpoint, "/identity", tls=context)
            assert status == 404
            status, _ = rpc(secure_endpoint, admin, "daemon/stop", tls=context)
            assert status == 401 and process.poll() is None
            pair = local("mobile/pairingCreate")
            status, _ = request(remote_endpoint, "/healthz", pair, tls=context)
            assert status == 401
            local("session/register", {"id": "fixture", "toolId": "codex"})
            local("acp/permissionSync", {
                "sessionId": "fixture", "requestId": "approval", "prompt": "fixture",
                "revision": 3, "options": [{"id": "allow", "label": "Allow"}],
            })
            status, listed = rpc(secure_endpoint, pair, "acp/permissionList", tls=context)
            assert status == 200 and listed["result"]["value"][0]["revision"] == 3
            status, connected = rpc(secure_endpoint, pair, "mobile/status", tls=context)
            assert status == 200 and connected["result"]["kind"] == "MobileStatus"
            assert connected["result"]["value"]["paired"] is True
            assert connected["result"]["value"]["pending_approvals"] == 1
            status, received = rpc(secure_endpoint, pair, "acp/permissionRespond", {
                "sessionId": "fixture", "requestId": "approval", "optionId": "allow",
                "expectedRevision": 3,
            }, context)
            assert status == 200 and received["result"]["kind"] == "Approval"
            receipts = local("acp/drainPermissionResponses", {"sessionId": "fixture"})
            assert len(receipts) == 1 and receipts[0]["optionId"] == "allow"
            status, connected = rpc(secure_endpoint, pair, "mobile/status", tls=context)
            assert status == 200 and connected["result"]["value"]["pending_approvals"] == 0
            local("mobile/pairingRevoke")
            status, _ = rpc(secure_endpoint, pair, "mobile/status", tls=context)
            assert status == 401
            print("Mobile HTTPS: verified TLS, bundled page, scoped approval, receipt and revocation")
            if browser_probe is not None:
                run_browser_acceptance(local_endpoint, admin, browser_probe)
        finally:
            if controller is not None and controller.poll() is None:
                try:
                    if controller_endpoint and controller_session:
                        rpc(controller_endpoint, controller_session, "daemon/stop")
                        controller.wait(timeout=10)
                except (OSError, subprocess.TimeoutExpired):
                    pass
                finally:
                    if controller.poll() is None:
                        controller.terminate()
                        controller.wait(timeout=10)
            if process.poll() is None and local_endpoint and admin:
                try:
                    rpc(local_endpoint, admin, "daemon/stop")
                    process.wait(timeout=10)
                except Exception:
                    pass
            if process.poll() is None:
                process.terminate()
                process.wait(timeout=10)
        assert process.returncode == 0, "daemon failed normal shutdown"
        assert controller.returncode == 0, "controller failed normal shutdown"


if __name__ == "__main__":
    main()
