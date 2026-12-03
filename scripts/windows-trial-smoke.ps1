# Exercise the same run's desktop package on a fresh GitHub-hosted Windows VM.
$ErrorActionPreference = 'Stop'
Set-StrictMode -Version Latest
if ($env:GITHUB_ACTIONS -ne 'true' -or $env:TRIAL_RUNNER_ENVIRONMENT -ne 'github-hosted' -or
    $env:RUNNER_OS -ne 'Windows' -or $env:GITHUB_EVENT_NAME -notin @('push', 'workflow_dispatch')) {
    throw 'This native trial requires a push or manual Windows package job on a GitHub-hosted runner.'
}

$runnerTemp = (Get-Item -LiteralPath $env:RUNNER_TEMP).FullName
$evidence = Join-Path $runnerTemp 'p07-evidence'
$trial = Join-Path $runnerTemp "p07-$($env:GITHUB_RUN_ID)-$($env:GITHUB_RUN_ATTEMPT)"
$null = New-Item -ItemType Directory -Path $evidence
$receiptPath = Join-Path $evidence 'receipt.json'
$receipt = [ordered]@{
    status = 'incomplete'; stage = 'package'; commit = $env:GITHUB_SHA
    runId = $env:GITHUB_RUN_ID; trialAttempt = $env:GITHUB_RUN_ATTEMPT
    startedUtc = [DateTime]::UtcNow.ToString('o')
}
function Write-Receipt {
    $receipt | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $receiptPath -Encoding utf8
}
Write-Receipt
try {
    $null = New-Item -ItemType Directory -Path $trial
    $packageDir = Join-Path $runnerTemp 'p07-package'
    $build = Get-Content -Raw -LiteralPath (Join-Path $packageDir 'trial-build.json') | ConvertFrom-Json
    if ($build.commit -cne $env:GITHUB_SHA -or $build.runId -ne $env:GITHUB_RUN_ID -or
        $build.exeSha256 -notmatch '^[a-fA-F0-9]{64}$') { throw 'Package identity mismatch.' }
    $packages = @(Get-ChildItem -LiteralPath $packageDir -File -Filter '*.tgz')
    if ($packages.Count -ne 1 -or $packages[0].Name -cne $build.package -or
        (Get-FileHash -LiteralPath $packages[0].FullName).Hash -ne $build.packageSha256) {
        throw 'Desktop npm archive does not match the build receipt.'
    }
    & tar.exe -xzf $packages[0].FullName -C $trial package/vendor/agentterm.exe
    if ($LASTEXITCODE -ne 0) { throw 'Desktop executable could not be extracted.' }
    $exe = (Get-Item -LiteralPath (Join-Path $trial 'package/vendor/agentterm.exe')).FullName
    if ((Get-FileHash -LiteralPath $exe).Hash -ne $build.exeSha256) { throw 'Packaged executable SHA-256 mismatch.' }
    $receipt.buildAttempt = $build.buildAttempt
    $receipt.packageSha256 = $build.packageSha256
    $receipt.exeSha256 = $build.exeSha256
    $receipt.stage = 'interactive-desktop'
    Write-Receipt
    $sessionId = [Diagnostics.Process]::GetCurrentProcess().SessionId
    if ($sessionId -eq 0 -or ![Environment]::UserInteractive) { throw "No interactive Windows session (session $sessionId)." }
    $data = [Environment]::GetFolderPath('LocalApplicationData')
    if (!$data -or (Test-Path -Path (Join-Path $data 'agentterm-*')) -or
        (Test-Path -LiteralPath (Join-Path $data 'com.sophiadata.agentterm')) -or
        (Get-Process -Name 'agentterm' -ErrorAction SilentlyContinue)) {
        throw 'The runner already has AgentTerm state or a running instance.'
    }
    $receipt.stage = 'desktop-driver'
    Write-Receipt
    & python -m venv (Join-Path $trial 'venv')
    if ($LASTEXITCODE -ne 0) { throw 'Could not create the runner-local UI Automation environment.' }
    $python = Join-Path $trial 'venv/Scripts/python.exe'
    & $python -m pip --isolated --disable-pip-version-check --timeout 15 --retries 2 install --quiet --no-cache-dir pywinauto==0.6.9 Pillow==11.3.0
    if ($LASTEXITCODE -ne 0) { throw 'Could not install the runner-local UI Automation driver.' }

    # One entry point owns the receipt and Python UIA driver. All driver files stay in RUNNER_TEMP.
    $driver = @'
import ctypes
import hashlib
import json
import os
import runpy
import subprocess
import sys
import time
from ctypes import wintypes
from datetime import datetime, timezone
from pathlib import Path

import win32con
import win32gui
import win32process
import win32ts
from comtypes import COMError
from PIL import ImageGrab
from pywinauto import Desktop, keyboard, mouse
from pywinauto.controls.hwndwrapper import HwndWrapper
from pywinauto.uia_defines import NoPatternInterfaceError


exe, evidence, work, saved_view_script, managed_plans_script = map(Path, sys.argv[1:])
receipt = evidence / "receipt.json"
state = json.loads(receipt.read_text(encoding="utf-8-sig"))
state.update(processes=[], checks=[], screenshots=[], searches=[])
project = work / "projects" / ("P07-Trial-" + state["runId"] + "-" + state["trialAttempt"])
description = "Description " + project.name
context = "Context " + project.name
app = None
main = None
desktop = None


def persist():
    pending = receipt.with_suffix(".tmp")
    pending.write_text(json.dumps(state, ensure_ascii=False, indent=2), encoding="utf-8")
    pending.replace(receipt)


def stage(name):
    state["stage"] = name
    persist()


def check(name, **observed):
    state["checks"].append(dict(name=name, pid=app.pid, hwnd=hex(main), **observed))
    persist()


def sha256(path):
    with path.open("rb") as source:
        return hashlib.file_digest(source, "sha256").hexdigest()


def desktop_name(handle):
    buf = ctypes.create_unicode_buffer(256)
    used = wintypes.DWORD()
    if not ctypes.windll.user32.GetUserObjectInformationW(
            wintypes.HANDLE(handle), 2, buf, ctypes.sizeof(buf), ctypes.byref(used)):
        raise OSError("Cannot inspect the input desktop")
    return buf.value


def verify_desktop():
    user = ctypes.windll.user32
    user.OpenInputDesktop.restype = wintypes.HANDLE
    user.GetThreadDesktop.restype = wintypes.HANDLE
    user.GetProcessWindowStation.restype = wintypes.HANDLE
    session = win32ts.ProcessIdToSessionId(os.getpid())
    input_desktop = user.OpenInputDesktop(0, False, 1)  # DESKTOP_READOBJECTS
    if not input_desktop:
        raise RuntimeError("Windows has no accessible input desktop")
    try:
        station = desktop_name(user.GetProcessWindowStation())
        active = desktop_name(input_desktop)
        current = desktop_name(user.GetThreadDesktop(ctypes.windll.kernel32.GetCurrentThreadId()))
        connection = win32ts.WTSQuerySessionInformation(0, session, win32ts.WTSConnectState)
        state["desktop"] = dict(session=session, station=station, input=active, current=current,
                                connection=connection)
        if session == 0 or connection != 0 or station.lower() != "winsta0" or current != active or active.lower() != "default":
            raise RuntimeError("Runner does not have a connected interactive Default desktop")
    finally:
        user.CloseDesktop(wintypes.HANDLE(input_desktop))


def image_path():
    if app.poll() is not None:
        raise RuntimeError(f"Started AgentTerm PID {app.pid} exited with {app.returncode}")
    image = Path(win32process.GetModuleFileNameEx(int(app._handle), 0)).resolve()
    if image != exe or sha256(image) != state["exeSha256"].lower():
        raise RuntimeError("Live process image differs from the packaged executable")
    return image


def wait(label, probe, timeout=18):
    end = time.monotonic() + timeout
    last_error = None
    while time.monotonic() < end:
        if app.poll() is not None:
            raise RuntimeError(f"AgentTerm exited while waiting for {label} ({app.returncode})")
        try:
            value = probe()
            if value:
                return value
        except Exception as error:
            last_error = error
        time.sleep(0.18)
    raise RuntimeError(f"Missing or unavailable: {label}" + (f" ({last_error})" if last_error else ""))


def find_window(title, picker=False):
    found = []
    def visit(hwnd, _):
        if (win32gui.IsWindowVisible(hwnd) and win32process.GetWindowThreadProcessId(hwnd)[1] == app.pid
                and win32gui.GetWindowText(hwnd) == title
                and (win32gui.GetClassName(hwnd) == "#32770") == picker):
            found.append(hwnd)
        return True
    win32gui.EnumWindows(visit, None)
    return found[0] if len(found) == 1 else None


def foreground(hwnd):
    if app.poll() is not None or win32process.GetWindowThreadProcessId(hwnd)[1] != app.pid:
        raise RuntimeError("Window identity differs from the started process")
    if win32gui.GetForegroundWindow() != hwnd:
        HwndWrapper(hwnd).set_focus()
    if win32gui.GetForegroundWindow() != hwnd:
        raise RuntimeError("Cannot establish foreground ownership")


def start():
    global app, main
    app = subprocess.Popen([str(exe)], cwd=exe.parent, stdin=subprocess.DEVNULL,
                           stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
    # A process handle, its module path and its top-level HWND must refer to the same PID.
    main = None
    hwnd = wait("AgentTerm main window for the started PID", lambda: find_window("AgentTerm"), 45)
    image = image_path()
    created = win32process.GetProcessTimes(int(app._handle))["CreationTime"].isoformat()
    state["processes"].append(dict(pid=app.pid, hwnd=hex(hwnd), created=created,
                                   image=str(image), sha256=sha256(image)))
    persist()
    main = hwnd
    win32gui.ShowWindow(main, win32con.SW_MAXIMIZE)
    foreground(main)


def stop():
    global app, main
    if app is None:
        return
    if app.poll() is not None:
        result = app.returncode
        app = main = None
        raise RuntimeError(f"AgentTerm exited before the controlled stop (exit {result})")
    image_path()
    app.terminate()  # The retained subprocess handle belongs solely to this runner.
    result = app.wait(timeout=15)
    if state["processes"] and state["processes"][-1]["pid"] == app.pid:
        state["processes"][-1]["controlledStopExit"] = result
    app = main = None


def wrapper(hwnd):
    return desktop.window(handle=hwnd).wrapper_object()


def control(parent, name, kind=None, prefix=False):
    def match():
        properties = {"control_type": kind} if kind else {}
        if not prefix:
            properties["title"] = name
        elements = parent.descendants(**properties)
        for item in elements:
            title = item.element_info.name
            if not (title.startswith(name) if prefix else title == name) or not item.is_enabled():
                continue
            if not item.is_visible():
                try:
                    item.iface_scroll_item.ScrollIntoView()
                except Exception:
                    try:
                        if item.element_info.element.CurrentIsKeyboardFocusable:
                            item.set_focus()
                    except Exception:
                        continue
            if item.is_visible():
                return item
        return None
    return wait(name, match)


def require_text(region, *expected):
    # A WebView status, table cell or paragraph can be a text range with no named control.
    def text_sources():
        nodes = [region, *region.descendants()]
        for node in nodes:
            if node.is_visible():
                yield "Name", node.element_info.name
        document = region.parent()
        while document is not None:
            if document.element_info.control_type == "Document":
                try:
                    pattern = document.iface_text
                    for node in nodes:
                        try:
                            span = pattern.RangeFromChild(node.element_info.element)
                            if span:
                                yield "RangeFromChild", span.GetText(-1)
                        except (COMError, ValueError):
                            continue
                except NoPatternInterfaceError:
                    pass
                break
            if document.element_info.handle == main:
                break
            document = document.parent()
        for node in nodes:
            try:
                yield "TextPattern", node.iface_text.DocumentRange.GetText(-1)
            except (COMError, ValueError, NoPatternInterfaceError):
                continue

    def read():
        if not region.is_visible():
            return None
        found = {}
        sources = set()
        for source, text in text_sources():
            # Text ranges may contain tab-delimited cells, hard line breaks and embedded objects.
            lines = (text or "").replace("\t", "\n").replace("\ufffc", "\n").splitlines()
            if lines:
                sources.add(source)
            for value in [*(line.strip() for line in lines), " ".join((text or "").split())]:
                if value in expected:
                    found[value] = source
            if len(found) == len(expected):
                return found
        raise RuntimeError(f"Matched {len(found)}/{len(expected)}; UIA sources: {', '.join(sorted(sources)) or 'none'}")

    return wait("displayed text in " + region.element_info.name + ": " + ", ".join(expected), read)


def click(item, hwnd):
    foreground(hwnd)

    def hit_point():
        bounds = item.rectangle()
        origin = win32gui.ClientToScreen(hwnd, (0, 0))
        end = win32gui.ClientToScreen(hwnd, win32gui.GetClientRect(hwnd)[2:])
        left, top = max(bounds.left, origin[0]), max(bounds.top, origin[1])
        right, bottom = min(bounds.right, end[0]), min(bounds.bottom, end[1])
        if left >= right or top >= bottom:
            return None
        for proportion in (2, 1, 3):
            point = ((left + right) // 2, top + (bottom - top) * proportion // 4)
            hit = win32gui.WindowFromPoint(point)
            if not hit or win32gui.GetAncestor(hit, 2) != hwnd:
                continue
            at = desktop.from_point(*point)
            while at is not None:
                if at.element_info == item.element_info:
                    return point
                at = at.parent()
        return None

    if hit_point() is None:
        try:
            item.iface_scroll_item.ScrollIntoView()
        except (COMError, NoPatternInterfaceError):
            if item.element_info.element.CurrentIsKeyboardFocusable:
                item.set_focus()
    point = wait("unobstructed control " + item.element_info.name, hit_point)
    if win32gui.GetForegroundWindow() != hwnd:
        raise RuntimeError("Foreground changed before the click")
    mouse.click(coords=point)


def value_of(item):
    try:
        return item.iface_value.CurrentValue
    except Exception:
        return item.iface_text.DocumentRange.GetText(-1).rstrip("\r\n")


def fill(item, text, hwnd):
    click(item, hwnd)
    foreground(hwnd)
    try:
        value = item.iface_value
    except NoPatternInterfaceError:
        # Some multiline edits only implement TextPattern. Type only into the confirmed editor.
        wait("keyboard focus in " + item.element_info.name, lambda:
             item.element_info.element.CurrentHasKeyboardFocus
             or any(child.element_info.element.CurrentHasKeyboardFocus for child in item.descendants()))
        foreground(hwnd)
        keyboard.send_keys("^a", vk_packet=False)
        keyboard.send_keys(text, with_spaces=True, vk_packet=True)
    else:
        if value.CurrentIsReadOnly:
            raise RuntimeError("Read-only field: " + item.element_info.name)
        value.SetValue(text)
    wait("value in " + item.element_info.name, lambda: value_of(item) == text)


def screenshot(name, hwnd):
    foreground(hwnd)
    client = win32gui.GetClientRect(hwnd)
    box = (*win32gui.ClientToScreen(hwnd, (0, 0)), *win32gui.ClientToScreen(hwnd, client[2:]))
    for x in (1, 3):
        for y in (1, 3):
            point = (box[0] + client[2] * x // 4, box[1] + client[3] * y // 4)
            hit = win32gui.WindowFromPoint(point)
            if not hit or win32gui.GetAncestor(hit, 2) != hwnd:
                raise RuntimeError("Another window obscures the screenshot")
    image = ImageGrab.grab(bbox=box, all_screens=True).convert("RGB")
    if min(image.size) < 200 or all(high - low < 8 for low, high in image.getextrema()):
        raise RuntimeError("The window screenshot is blank or unusable")
    path = evidence / (name + ".png")
    image.save(path)
    state["screenshots"].append(dict(file=path.name, sha256=sha256(path), pid=app.pid,
                                     hwnd=hex(hwnd), size=image.size))
    persist()


def search(term, take_snapshot=False):
    window = wrapper(main)
    click(control(window, "全局搜索", "Button"), main)
    field = control(window, "搜索任务、项目和会话")
    options = control(window, "搜索结果")

    def option_names():
        return {entry.element_info.name for entry in options.descendants(control_type="ListItem")}

    before = wait("unfiltered search options", option_names)
    fill(field, term, main)

    def filtered():
        names = option_names()
        return bool(before - names) and any(name.startswith(term) for name in names)

    wait("filtered search results for " + term, filtered)
    group = options
    if term == project.name:
        group = control(options, "项目", "Group")
    item = control(group, term, "ListItem", prefix=True)
    state["searches"].append(dict(pid=app.pid, hwnd=hex(main), query=value_of(field),
                                  matchedOption=item.element_info.name))
    persist()
    if take_snapshot:
        screenshot("03-search-after-restart", main)
    click(item, main)


def choose_folder():
    picker = wait("owned Select Folder dialog", lambda: find_window("选择项目文件夹", picker=True))
    dialog = wrapper(picker)
    foreground(picker)

    def address():
        return next((edit for edit in dialog.descendants(control_type="Edit")
                     if edit.element_info.element.CurrentHasKeyboardFocus
                     and edit.is_visible() and edit.is_enabled()), None)

    keyboard.send_keys("%d", vk_packet=False)
    edit = wait("native address bar", address)
    fill(edit, str(project.parent), picker)
    foreground(picker)
    keyboard.send_keys("{ENTER}")

    def project_folder():
        for label in dialog.descendants(title=project.name):
            node = label
            while node is not None and node.element_info != dialog.element_info:
                if node.element_info.control_type in ("ListItem", "DataItem", "TreeItem"):
                    if node.is_visible() and node.is_enabled():
                        return node
                    break
                node = node.parent()
        return None

    folder = wait("project folder in the native picker", project_folder)
    click(folder, picker)

    def selected_folder():
        try:
            if folder.iface_selection_item.CurrentIsSelected:
                return True
        except NoPatternInterfaceError:
            pass
        for field in dialog.descendants(control_type="Edit"):
            if field.is_visible() and field.is_enabled() and value_of(field) in (project.name, str(project)):
                return True
        return False

    wait("selected project folder", selected_folder)
    select = wait("native Select Folder button", lambda: next(
        (b for b in dialog.descendants(control_type="Button")
         if b.element_info.automation_id == "1" and b.is_visible() and b.is_enabled()), None))
    click(select, picker)
    wait("Select Folder dialog to close", lambda: not win32gui.IsWindowVisible(picker))


def verify_details():
    detail = control(wrapper(main), "项目详情")
    control(detail, "编辑资料", "Button")
    return detail, require_text(detail, project.name, description, context)


try:
    saved_view_trial = runpy.run_path(str(saved_view_script))
    managed_plans_trial = runpy.run_path(str(managed_plans_script))
    driver = sys.modules[__name__]
    stage("interactive-desktop")
    verify_desktop()
    desktop = Desktop(backend="uia")
    project.mkdir(parents=True)
    state["project"] = str(project)
    stage("first-launch")
    start()
    stage("empty-project-directory")
    search("全部项目")
    directory = control(wrapper(main), "项目工作区")
    table = control(directory, "项目目录")
    empty = require_text(table, "尚未登记项目目录。")
    if table.descendants(control_type="Button"):
        raise RuntimeError("The directory contains project buttons alongside the empty message")
    check("empty-directory", displayedText=empty)
    stage("register-project")
    click(control(directory, "添加项目", "Button"), main)
    choose_folder()
    table = control(wrapper(main), "项目目录")
    row = control(table, project.name, "Button")
    location = require_text(table, str(project))
    screenshot("01-registered", main)
    check("registered-directory", directory=str(project), displayedText=location)
    click(row, main)
    stage("edit-and-save")
    detail = control(wrapper(main), "项目详情")
    click(control(detail, "编辑资料", "Button"), main)
    fill(control(detail, "项目说明", "Edit"), description, main)
    fill(control(detail, "执行上下文", "Edit"), context, main)
    click(control(detail, "保存项目资料", "Button"), main)
    detail, saved = verify_details()
    screenshot("02-saved", main)
    check("saved-values", description=description, executionContext=context, displayedText=saved)
    click(control(detail, "返回项目列表", "Button"), main)
    control(control(wrapper(main), "项目目录"), project.name, "Button")
    saved_view_trial["save_before_restart"](driver)
    managed_plans_trial["save_before_restart"](driver, saved_view_trial)
    stage("cold-restart")
    stop()
    start()
    stage("find-and-reopen-project")
    search(project.name, take_snapshot=True)
    detail, reopened = verify_details()
    screenshot("04-reopened", main)
    click(control(detail, "编辑资料", "Button"), main)
    for label, expected in (("项目说明", description), ("执行上下文", context)):
        editor = control(detail, label, "Edit")
        wait("persisted editor " + label, lambda: value_of(editor) == expected)
    click(control(detail, "取消编辑", "Button"), main)
    verify_details()
    check("persisted-after-restart", description=description, executionContext=context, displayedText=reopened)
    saved_view_trial["verify_after_restart"](driver)
    managed_plans_trial["verify_after_restart"](driver, saved_view_trial)
    stage("finish")
    stop()
    state["status"] = "passed"
except Exception as error:
    state.update(status="failed", error=str(error))
    if main and app and app.poll() is None:
        try:
            front = win32gui.GetForegroundWindow()
            if front == main or (front and front == find_window("选择项目文件夹", picker=True)):
                screenshot("failure", front)
        except Exception as capture_error:
            state["screenshotError"] = str(capture_error)
finally:
    try:
        stop()
    except Exception as error:
        state.update(status="failed", cleanupError=str(error))
    state["finishedUtc"] = datetime.now(timezone.utc).isoformat()
    persist()
if state["status"] != "passed":
    sys.exit(f"Windows trial failed at {state['stage']}: {state.get('error') or state.get('cleanupError')}")
'@
    $driverPath = Join-Path $trial 'uia-trial.py'
    Set-Content -LiteralPath $driverPath -Value $driver -Encoding utf8
    $launch = [Diagnostics.ProcessStartInfo]::new()
    $launch.FileName = $python
    $launch.UseShellExecute = $false
    $launch.CreateNoWindow = $true
    $savedViewScript = (Get-Item -LiteralPath (Join-Path $PSScriptRoot 'windows-trial-saved-view.py')).FullName
    $managedPlansScript = (Get-Item -LiteralPath (Join-Path $PSScriptRoot 'windows-trial-managed-plans.py')).FullName
    foreach ($arg in @('-I', '-X', 'utf8', $driverPath, $exe, $evidence, $trial, $savedViewScript, $managedPlansScript)) {
        $launch.ArgumentList.Add($arg)
    }
    $driverProcess = [Diagnostics.Process]::Start($launch)
    try {
        if (!$driverProcess.WaitForExit(300000)) {
            $driverProcess.Kill($true)
            throw 'Windows UI Automation timed out. The receipt records the last attempted stage.'
        }
        if ($driverProcess.ExitCode -ne 0) {
            $failed = Get-Content -LiteralPath $receiptPath -Raw | ConvertFrom-Json -AsHashtable
            $reason = @($failed['error'], $failed['cleanupError'], "UI Automation exited with code $($driverProcess.ExitCode).") |
                Where-Object { $_ } | Select-Object -First 1
            throw "Windows trial failed at $($failed.stage): $reason"
        }
    } finally {
        $driverProcess.Dispose()
    }
    $verified = Get-Content -LiteralPath $receiptPath -Raw | ConvertFrom-Json
    $firstWindowShots = @('01-registered.png', '02-saved.png', 'p06-01-saved-view.png', 'm1-01-revised.png')
    $expectedShots = $firstWindowShots + @('03-search-after-restart.png', '04-reopened.png', 'p06-02-applied-view.png', 'm1-02-history.png')
    if ($verified.status -ne 'passed' -or $verified.processes.Count -ne 2 -or $verified.searches.Count -ne 2 -or
        $verified.processes[0].created -eq $verified.processes[1].created -or
        ($verified.checks.name -join ',') -cne 'empty-directory,registered-directory,saved-values,persisted-after-restart' -or
        ($verified.screenshots.file -join ',') -cne ($expectedShots -join ',')) {
        throw 'Native trial evidence is incomplete.'
    }
    $viewTrial = $verified.p06SavedView
    if ($viewTrial.status -cne 'passed' -or $viewTrial.saved.process.pid -ne $verified.processes[0].pid -or
        $viewTrial.reopened.process.pid -ne $verified.processes[1].pid -or
        $viewTrial.reopened.disk.id -cne $viewTrial.saved.disk.id -or
        $viewTrial.reopened.disk.fileSha256 -cne $viewTrial.saved.disk.fileSha256 -or
        $viewTrial.reopened.query -cne $viewTrial.expected.query) {
        throw 'The saved-view receipt does not identify the original view across both launches.'
    }
    $planTrial = $verified.m1ManagedPlans
    if ($planTrial.status -cne 'passed' -or $planTrial.first.process.pid -ne $verified.processes[0].pid -or
        $planTrial.reopened.process.pid -ne $verified.processes[1].pid) {
        throw 'The managed-plan receipt does not identify both packaged processes.'
    }
    $expectedQueries = @('全部项目', [IO.Path]::GetFileName($verified.project))
    foreach ($i in 0..1) {
        $search = $verified.searches[$i]
        $owner = $verified.processes[$i]
        if ($search.pid -ne $owner.pid -or $search.hwnd -ne $owner.hwnd -or
            $search.query -cne $expectedQueries[$i] -or
            !$search.matchedOption.StartsWith($expectedQueries[$i], [StringComparison]::Ordinal)) {
            throw "Search receipt does not match the query or window for launch $($i + 1)."
        }
    }
    foreach ($entry in $verified.checks) {
        $owner = $verified.processes[[int]($entry.name -eq 'persisted-after-restart')]
        $required = switch ($entry.name) {
            'empty-directory' { '尚未登记项目目录。' }
            'registered-directory' { $verified.project }
            default {
                $expectedQueries[1]
                "Description $($expectedQueries[1])"
                "Context $($expectedQueries[1])"
            }
        }
        if ($entry.pid -ne $owner.pid -or $entry.hwnd -ne $owner.hwnd) { throw "Wrong window in $($entry.name)." }
        foreach ($literal in $required) {
            $read = $entry.displayedText.PSObject.Properties[$literal]
            if (!$read -or $read.Name -cne $literal -or $read.Value -cnotin @('Name', 'RangeFromChild', 'TextPattern')) {
                throw "Missing displayed text in $($entry.name): $literal"
            }
        }
    }
    for ($i = 0; $i -lt $verified.screenshots.Count; $i++) {
        $shot = $verified.screenshots[$i]
        $owner = $verified.processes[[int]($i -ge $firstWindowShots.Count)]
        if ($owner.image -ne $exe -or $owner.sha256 -ne $build.exeSha256 -or $owner.pid -ne $shot.pid -or
            $owner.hwnd -ne $shot.hwnd -or (Get-FileHash -LiteralPath (Join-Path $evidence $shot.file)).Hash -ne $shot.sha256) {
            throw 'Screenshot, process or executable identity mismatch.'
        }
    }
    Write-Host "Project, saved-view and managed-plan native trials passed for $($verified.commit), executable SHA-256 $($verified.exeSha256)."
} catch {
    $lastReceipt = Get-Content -LiteralPath $receiptPath -Raw | ConvertFrom-Json -AsHashtable
    $lastReceipt.status = 'failed'
    if (!$lastReceipt.Contains('error')) { $lastReceipt.error = $_.Exception.Message }
    $lastReceipt | ConvertTo-Json -Depth 8 | Set-Content -LiteralPath $receiptPath -Encoding utf8
    throw
}
