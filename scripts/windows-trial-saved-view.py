"""P06 hooks for the embedded Python driver in windows-trial-smoke.ps1.

Pass sys.modules[__name__] from that driver. Save after the directory row has
been rechecked, immediately before cold-restart. Reopen after the P07
persisted-after-restart check, immediately before finish. The parent owns both
processes and the receipt. Only the UI creates a view.
"""

import hashlib
import json
import ntpath
import os
import sys
from pathlib import Path
from uuid import UUID, uuid4


CATALOG_FILE = "agentterm-saved-work-views-local.json"
CONFIG_FILE = "agentterm-delivery-config.json"


def _digest(value):
    encoded = json.dumps(value, ensure_ascii=False, separators=(",", ":")).encode("utf-8")
    return hashlib.sha256(encoded).hexdigest()


def _require_absent(path):
    try:
        path.lstat()
    except FileNotFoundError:
        return
    raise RuntimeError(f"Expected a fresh local trial without {path.name}")


def _registered_id(raw, project):
    # P07 creates a fresh v2 registration. Keep its exact ID, including \\?\.
    if not raw.endswith(b"\n"):
        raise ValueError("Incomplete P07 project journal")
    record = json.loads(raw.splitlines()[-1])
    rows = record["projects"]
    if (record["schema"] != 2 or len(rows) != 1
            or record["sha256"] != _digest([record["revision"], rows])):
        raise ValueError("Expected the one checksummed P07 project registration")
    row = rows[0]
    path = ntpath.normcase(row["path"].removeprefix("\\\\?\\"))
    expected = ntpath.normcase(str(project).removeprefix("\\\\?\\"))
    if row["name"] != project.name or path != expected or row["id"] != row["path"]:
        raise ValueError("The registered directory does not identify this P07 project")
    return row["id"]


def _catalog_record(raw, name, expected):
    record = json.loads(raw)
    catalog = record["catalog"]
    if (record["schema"] != 1 or catalog["scope"] is not None
            or record["sha256"] != _digest(catalog)):
        raise ValueError("Invalid schema, local scope or saved-view checksum")
    if len(catalog["views"]) != 1 or catalog["revision"] != 1:
        raise ValueError("Expected one newly created view in the runner's local catalog")
    view = catalog["views"][0]
    identifier = UUID(view["id"].removeprefix("view-"))
    if (identifier.version != 4 or view["id"] != f"view-{identifier}"
            or view["name"] != name or view["revision"] != 1
            or view["archived"] is not False or view["pinned"] is not False):
        raise ValueError("Saved view identity or revision differs from this trial")
    if view["snapshot"] != expected:
        raise ValueError("Saved filter, projectFilter, query or display differs from the UI trial")
    return dict(scope=catalog["scope"], catalogRevision=catalog["revision"],
                catalogSha256=record["sha256"], fileSha256=hashlib.sha256(raw).hexdigest(),
                id=view["id"], name=view["name"], revision=view["revision"], snapshot=view["snapshot"])


def _trial_launch(driver, number):
    env = os.environ
    if (os.name != "nt" or env.get("GITHUB_ACTIONS") != "true"
            or env.get("TRIAL_RUNNER_ENVIRONMENT") != "github-hosted"
            or env.get("RUNNER_OS") != "Windows"
            or env.get("GITHUB_EVENT_NAME") not in ("push", "workflow_dispatch")):
        raise RuntimeError("P06 native hooks require the P07 GitHub-hosted Windows trial")
    run, attempt = env["GITHUB_RUN_ID"], env["GITHUB_RUN_ATTEMPT"]
    if not (run.isdecimal() and attempt.isdecimal()
            and (run, attempt) == (driver.state["runId"], driver.state["trialAttempt"])):
        raise RuntimeError("P07 receipt does not match this run and attempt")
    trial = Path(env["RUNNER_TEMP"]).resolve(strict=True) / f"p07-{run}-{attempt}"
    project = trial / "projects" / f"P07-Trial-{run}-{attempt}"
    if driver.work.resolve(strict=True) != trial or driver.project.resolve(strict=True) != project:
        raise RuntimeError("P06 requires the directory registered by this P07 run")
    processes = driver.state["processes"]
    if len(processes) != number or driver.app.poll() is not None:
        raise RuntimeError(f"Expected live P07 launch {number}")
    owner = {key: processes[-1][key] for key in ("pid", "hwnd", "created", "sha256")}
    if (owner["pid"] != driver.app.pid or owner["hwnd"] != hex(driver.main)
            or owner["sha256"] != driver.state["exeSha256"].lower()):
        raise RuntimeError("P06 window or executable differs from the P07 launch receipt")

    data = Path(env["LOCALAPPDATA"])
    _require_absent(data / CONFIG_FILE)
    project_id = _registered_id((data / "agentterm-projects.json").read_bytes(), project)
    return owner, data / CATALOG_FILE, project_id


def _sidebar(driver):
    window = driver.wrapper(driver.main)
    if not any(node.is_visible() for node in window.descendants(title="工作导航")):
        rail = driver.control(window, "应用导航")
        driver.click(driver.control(rail, "工作", "Button"), driver.main)
    return driver.control(window, "工作导航")


def _shortcut(driver, name):
    shortcuts = driver.control(_sidebar(driver), "视图快捷入口")
    driver.click(driver.control(shortcuts, name, "Button"), driver.main)


def _choice(driver, fields, name, label, key):
    # A closed WebView2 select may expose the selected option through either
    # SelectionPattern or its value. Never match an unselected list item.
    combo = driver.control(fields, name, "ComboBox")
    accepted = {label: key, key: key}
    unavailable = (driver.NoPatternInterfaceError, driver.COMError, ValueError)

    def read():
        try:
            selected = combo.iface_selection.GetCurrentSelection()
            if selected and selected.Length == 1:
                selected_name = selected.GetElement(0).CurrentName
                if selected_name:
                    return accepted.get(selected_name)
        except unavailable:
            pass
        for pattern in ("iface_value", "iface_legacy_iaccessible"):
            try:
                value = getattr(combo, pattern).CurrentValue
                if value in accepted:
                    return accepted[value]
            except unavailable:
                continue
        return None

    return driver.wait(f"{name} selected value {label}", read)


def _editor_snapshot(driver, window, expected):
    # Read the new-view form. Its initial state is a copy of the live work
    # filters. Reading the saved row's edit form here would also pass if Apply
    # failed to restore the project or display on the actual work list.
    fields = driver.control(window, "视图筛选", "Group")
    project_id = expected["projectFilter"]
    observed = dict(filter=_choice(driver, fields, "任务状态", "已结束", "ended"),
                    projectFilter=_choice(driver, fields, "项目", project_id, project_id),
                    query=driver.value_of(driver.control(fields, "关键词", "Edit")),
                    display=_choice(driver, fields, "显示方式", "表格", "table"))
    if observed != expected:
        raise ValueError("The current work list does not provide the four expected filters")
    return observed


def save_before_restart(driver):
    driver.stage("p06-create-saved-view")
    owner, path, project_id = _trial_launch(driver, 1)
    _require_absent(path)
    name = f"P06-View-{driver.state['runId']}-{driver.state['trialAttempt']}-{uuid4().hex[:12]}"
    expected = dict(filter="ended", projectFilter=project_id, query="q-" + name, display="table")
    receipt = dict(status="creating", name=name, file=path.name, expected=expected)
    driver.state["p06SavedView"] = receipt
    driver.persist()

    window = driver.wrapper(driver.main)
    directory = driver.control(window, "项目目录")
    driver.click(driver.control(directory, driver.project.name, "Button"), driver.main)
    detail = driver.control(window, "项目详情")
    driver.click(driver.control(detail, "查看项目工作", "Button"), driver.main)
    toolbar = driver.control(window, "任务工具栏")
    status = driver.control(toolbar, "筛选任务状态", "ComboBox")
    driver.foreground(driver.main)
    status.element_info.element.SetFocus()
    driver.wait("keyboard focus on the work status filter", lambda:
                status.element_info.element.CurrentHasKeyboardFocus
                or any(child.element_info.element.CurrentHasKeyboardFocus for child in status.descendants()))
    driver.foreground(driver.main)
    driver.keyboard.send_keys("{END}", vk_packet=False)  # The final status is 已结束.
    driver.click(driver.control(toolbar, "任务表格", "Button"), driver.main)
    driver.fill(driver.control(toolbar, "搜索已同步任务"), expected["query"], driver.main)
    _shortcut(driver, "新建视图")
    snapshot = _editor_snapshot(driver, window, expected)
    driver.fill(driver.control(window, "视图名称", "Edit"), name, driver.main)
    _require_absent(path.with_name(CONFIG_FILE))
    driver.click(driver.control(window, "保存更改", "Button"), driver.main)
    driver.control(window, name, "Button")
    driver.screenshot("p06-01-saved-view", driver.main)

    driver.stage("p06-read-saved-view-file")
    disk = _catalog_record(path.read_bytes(), name, expected)
    receipt.update(status="saved", saved=dict(process=owner, current=snapshot, disk=disk))
    driver.persist()


def verify_after_restart(driver):
    driver.stage("p06-reopen-saved-view")
    owner, path, project_id = _trial_launch(driver, 2)
    receipt = driver.state["p06SavedView"]
    saved = receipt["saved"]
    first = driver.state["processes"][0]
    if (receipt["status"] != "saved" or "controlledStopExit" not in first
            or any(first[key] != value for key, value in saved["process"].items())
            or first["created"] == owner["created"]):
        raise RuntimeError("P06 needs the controlled stop and a distinct second EXE launch")
    name, expected = receipt["name"], receipt["expected"]
    if expected["projectFilter"] != project_id:
        raise ValueError("The P07 registered project ID changed across restart")
    before = _catalog_record(path.read_bytes(), name, expected)
    if before != saved["disk"]:
        raise ValueError("Catalog or original saved view identity changed on restart")

    window = driver.wrapper(driver.main)
    task_views = driver.control(_sidebar(driver), "任务视图")
    driver.click(driver.control(task_views, "全部任务", "Button", prefix=True), driver.main)
    toolbar = driver.control(window, "任务工具栏")
    search = driver.control(toolbar, "搜索已同步任务")
    driver.wait("initial empty work query", lambda: driver.value_of(search) == "")
    driver.click(driver.control(toolbar, "任务列表", "Button"), driver.main)
    _shortcut(driver, "全部视图")
    driver.click(driver.control(window, name, "Button"), driver.main)

    driver.stage("p06-verify-applied-filters")
    toolbar = driver.control(window, "任务工具栏")
    search = driver.control(toolbar, "搜索已同步任务")
    query = driver.wait("applied work query", lambda: driver.value_of(search) or None)
    if query != expected["query"]:
        raise ValueError("Selecting the saved view failed to restore the work-list query")
    # The live toolbar and its heading appear together only on the task list.
    title = driver.require_text(toolbar.parent(), name)
    driver.screenshot("p06-02-applied-view", driver.main)
    _shortcut(driver, "新建视图")
    if driver.value_of(driver.control(window, "视图名称", "Edit")) != "":
        raise ValueError("Expected a fresh snapshot of the live work list")
    applied = _editor_snapshot(driver, window, expected)
    driver.click(driver.control(window, "取消", "Button"), driver.main)
    driver.click(driver.control(window, "返回工作列表", "Button"), driver.main)
    driver.control(window, "任务工具栏")

    _require_absent(path.with_name(CONFIG_FILE))
    after = _catalog_record(path.read_bytes(), name, expected)
    if after != before:
        raise ValueError("Applying the original view or cancelling the draft changed its disk record")
    receipt.update(status="passed", reopened=dict(process=owner, displayedTitle=title, query=query,
                                                  current=applied, disk=after))
    driver.persist()


if __name__ == "__main__":
    sys.exit("Call save_before_restart and verify_after_restart from the native P07 driver.")
