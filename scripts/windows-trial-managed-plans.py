"""Exercise M1 through the packaged WebView and system dialog using a synthetic project."""

import json


def _open_plans(driver, helpers):
    window = driver.wrapper(driver.main)
    navigation = helpers["_sidebar"](driver)
    driver.click(driver.control(navigation, "任务方案", "Button"), driver.main)
    driver.control(window, "任务方案")
    return window


def _click(driver, parent, name):
    driver.click(driver.control(parent, name, "Button"), driver.main)


def _events(task):
    raw = (task / "events.jsonl").read_text(encoding="utf-8")
    return [json.loads(line)["event"] for line in raw.splitlines()]


def _ledger_files(driver, root):
    return {path.name: driver.sha256(path)
            for path in root.glob("agentterm-main-task-ledger.log*")}


def _choose_confirmation(driver, detail, old_title, action, version=1):
    _click(driver, detail, "确认方案")
    hwnd = driver.wait("AgentTerm native plan confirmation", lambda:
                       driver.find_window("AgentTerm 方案确认", picker=True))
    dialog = driver.wrapper(hwnd)
    fields = driver.require_text(dialog, f"任务：{old_title}", f"方案版本：{version}")
    driver.click(driver.control(dialog, action, "Button"), hwnd)
    driver.wait("native plan confirmation closes", lambda:
                driver.find_window("AgentTerm 方案确认", picker=True) is None)
    return fields


def _occupancy(path):
    fields = path.read_text(encoding="utf-8").splitlines()[-1].split("\t")
    return dict(revision=int(fields[0]), generation=int(fields[1]), phase=fields[2],
                plan=json.loads(fields[6]) if len(fields) == 8 else None)


def save_before_restart(driver, helpers):
    driver.stage("m1-create-plan")
    owner, file, project_id = helpers["_trial_launch"](driver, 1)
    root = file.parent / "agentterm-managed-tasks"
    if root.exists():
        raise RuntimeError("Managed-task trial requires a fresh store")
    name = f"M1-Plan-{driver.state['runId']}-{driver.state['trialAttempt']}"
    revised_name = f"{name}-revised"
    script = driver.project / "check.py"
    script.write_bytes(b"assert 2 + 2 == 4\n")
    original_script = driver.sha256(script)
    region = _open_plans(driver, helpers)
    _click(driver, region, "新建任务方案")
    inputs = {
        "任务标题": name,
        "任务目标": "Summarize the trial fixture",
        "任务范围": "Read the synthetic fixture",
        "通过条件": "The synthetic sum is correct",
        "工作项目标": "Check the fixture",
        "产物相对路径": "report.md",
        "脚本相对路径": script.name,
        "脚本断言": "The fixed result is correct",
    }
    for label, value in inputs.items():
        driver.fill(driver.control(region, label, "Edit"), value, driver.main)
    _click(driver, region, "保存任务方案")
    detail = driver.control(region, "任务方案详情")
    driver.require_text(detail, "待批准", "脚本验收尚未执行")
    matches = list(root.glob("managed-*"))
    if len(matches) != 1:
        raise RuntimeError("Expected exactly one task directory")
    task = matches[0]
    first_path = task / "spec.json"
    first = json.loads(first_path.read_text(encoding="utf-8"))["spec"]
    first_digest = driver.sha256(first_path)
    if (first["taskId"] != task.name or first["projectId"] != project_id
            or first["input"]["title"] != name
            or first["input"]["acceptance"]["checks"][0]["script"]["sha256"] != original_script):
        raise ValueError("Initial task record differs from the real form")
    initial_events = _events(task)
    if [event["kind"] for event in initial_events] != ["specSaved"]:
        raise ValueError("Creating a plan should record exactly one initial save")

    driver.stage("m1-cancel-plan-confirmation")
    canceled = _choose_confirmation(driver, detail, name, "取消")
    driver.require_text(detail, "已取消方案确认", "待批准")
    if _events(task) != initial_events:
        raise ValueError("Canceling the system dialog changed the task log")

    driver.stage("m1-approve-synthetic-plan")
    ledger_before = _ledger_files(driver, file.parent)
    approved = _choose_confirmation(driver, detail, name, "批准方案")
    driver.require_text(detail, "方案已批准", "脚本验收尚未执行")
    claim_check = driver.require_text(detail, "核对时本机执行位置空闲。", "无前置依赖的工作项：work")
    if _ledger_files(driver, file.parent) != ledger_before:
        raise ValueError("Inspecting the execution slot changed the task ledger")
    approval_events = _events(task)
    if len(approval_events) != 2 or approval_events[0] != initial_events[0]:
        raise ValueError("Approval did not append exactly one event")
    approval = approval_events[1]["change"]["receipt"]
    if (approval_events[1]["kind"] != "planApproved"
            or approval["source"] != "localNativeDialog"
            or approval["plan"] != dict(taskId=task.name, planDigest=first["planDigest"], revision=1)):
        raise ValueError("Native approval targeted a different plan")

    driver.stage("m1-invalidate-and-revise-plan")
    script.write_bytes(b"assert 3 + 3 == 6\n")
    _click(driver, detail, "重新读取当前方案")
    driver.require_text(detail, "方案批准已失效", "脚本验收尚未执行")
    _click(driver, detail, "编辑方案")
    driver.fill(driver.control(region, "任务标题", "Edit"), revised_name, driver.main)
    driver.click(driver.control(region, "重新读取验收文件摘要", "CheckBox"), driver.main)
    _click(driver, region, "保存方案修订")
    detail = driver.control(region, "任务方案详情")
    driver.require_text(detail, "待批准", "验收契约 · 版本 2")
    revised_path = task / "revisions" / "2" / "spec.json"
    revised = json.loads(revised_path.read_text(encoding="utf-8"))["spec"]
    log = _events(task)
    if (driver.sha256(first_path) != first_digest or log[:2] != approval_events or len(log) != 3
            or log[2]["kind"] != "specRevised" or log[2]["change"]["revision"] != 2
            or revised["input"]["title"] != revised_name or revised["taskId"] != task.name
            or revised["input"]["acceptance"]["revision"] != 2
            or revised["input"]["acceptance"]["checks"][0]["script"]["sha256"] != driver.sha256(script)):
        raise ValueError("Revising did not preserve the original plan and freeze the current file")
    driver.screenshot("m1-01-revised", driver.main)
    driver.stage("m1-claim-approved-revision")
    _choose_confirmation(driver, detail, revised_name, "批准方案", 2)
    driver.require_text(detail, "方案已批准", "核对时本机执行位置空闲。")
    _click(driver, detail, "领取任务")
    driver.require_text(region, "任务方案已领取 · 版本 2")
    driver.control(detail, "运行任务", "Button")
    ledger_file = file.parent / "agentterm-main-task-ledger.log"
    claim = _occupancy(ledger_file)
    if (claim["phase"] != "reserved" or claim["plan"]["planRevision"] != 2
            or claim["plan"]["planDigest"] != revised["planDigest"]
            or claim["plan"]["initialItemIds"] != ["work"]):
        raise ValueError("Shared ledger failed to reserve the approved plan")
    driver.state["m1ManagedPlans"] = dict(
        status="saved", first=dict(process=owner, title=name, revisedTitle=revised_name,
                                  taskId=task.name, firstDigest=first_digest,
                                  revisionDigest=driver.sha256(revised_path),
                                  eventDigest=driver.sha256(task / "events.jsonl"),
                                  cancellationDialog=canceled, approvalDialog=approved,
                                  claimCheckDisplayed=claim_check, claim=claim))
    driver.persist()


def verify_after_restart(driver, helpers):
    driver.stage("m1-reopen-plan-and-history")
    owner, file, _ = helpers["_trial_launch"](driver, 2)
    receipt = driver.state["m1ManagedPlans"]
    saved = receipt["first"]
    task = file.parent / "agentterm-managed-tasks" / saved["taskId"]
    region = _open_plans(driver, helpers)
    _click(driver, region, saved["revisedTitle"])
    detail = driver.control(region, "任务方案详情")
    driver.require_text(detail, "方案已批准", "验收契约 · 版本 2")
    driver.require_text(region, "上次领取待核实 · 版本 2")
    ledger_file = file.parent / "agentterm-main-task-ledger.log"
    if _occupancy(ledger_file) != saved["claim"]:
        raise ValueError("Restart changed the retained claim")
    _click(driver, region, "接回领取")
    driver.require_text(region, "任务方案已领取 · 版本 2")
    recovered = _occupancy(ledger_file)
    if recovered != dict(saved["claim"], phase="recoveredReserved",
                         revision=saved["claim"]["revision"] + 1):
        raise ValueError("Recovery did not keep the original generation and plan")
    _click(driver, region, "取消领取")
    driver.require_text(detail, "核对时本机执行位置空闲。")
    canceled = _occupancy(ledger_file)
    if canceled != dict(recovered, phase="idle", plan=None, revision=recovered["revision"] + 1):
        raise ValueError("Canceling the claim did not release its execution slot")
    combo = driver.control(detail, "方案版本", "ComboBox")
    driver.foreground(driver.main)
    combo.element_info.element.SetFocus()
    driver.keyboard.send_keys("{END}", vk_packet=False)
    driver.require_text(region, saved["title"])
    displayed = driver.require_text(detail, "历史版本", "验收契约 · 版本 1", "脚本验收尚未执行",
                                    "项目中的验收文件已与此历史版本的记录不同。")
    if any(item.is_visible() for name in ("确认方案", "编辑方案")
           for item in detail.descendants(title=name, control_type="Button")):
        raise RuntimeError("A historical revision exposed editing or confirmation")
    if (driver.sha256(task / "spec.json") != saved["firstDigest"]
            or driver.sha256(task / "revisions/2/spec.json") != saved["revisionDigest"]
            or driver.sha256(task / "events.jsonl") != saved["eventDigest"]):
        raise ValueError("Opening history changed the saved snapshots or events")
    driver.screenshot("m1-02-history", driver.main)
    receipt.update(status="passed", reopened=dict(process=owner, displayed=displayed,
                                                   recovered=recovered, canceled=canceled))
    driver.persist()
