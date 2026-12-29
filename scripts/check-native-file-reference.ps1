param([switch] $DataOnly, [switch] $MinWindowOnly, [switch] $CodexOnly)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms

function Find-Window($desktop) {
  $desktop.Refresh()
  if ($desktop.HasExited) { throw 'AgentTerm exited before showing its window' }
  if ($desktop.MainWindowHandle -eq 0) { return $null }
  return [System.Windows.Automation.AutomationElement]::FromHandle($desktop.MainWindowHandle)
}

function Wait-DesktopWindow($desktop) {
  $deadline = (Get-Date).AddSeconds(45)
  do {
    $window = Find-Window $desktop
    if ($window) { return $window }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  throw 'AgentTerm window not found'
}

function Close-Desktop($desktop) {
  if (-not $desktop.CloseMainWindow()) { throw 'AgentTerm rejected normal close' }
  if (-not $desktop.WaitForExit(30000)) { throw 'AgentTerm did not exit normally' }
  if ($desktop.ExitCode -ne 0) { throw "AgentTerm exited with code $($desktop.ExitCode)" }
}

function Write-ResourceSample($desktop, [string] $phase) {
  $rows = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name)
  $owned = [System.Collections.Generic.HashSet[int]]::new()
  [void] $owned.Add($desktop.Id)
  do {
    $changed = $false
    foreach ($row in $rows) {
      if ($owned.Contains([int]$row.ParentProcessId) -and $owned.Add([int]$row.ProcessId)) { $changed = $true }
    }
  } while ($changed)
  $counts = [ordered]@{ desktop = 0; daemon = 0; webview = 0; cli = 0; other = 0 }
  foreach ($item in @($rows | Where-Object { $owned.Contains([int]$_.ProcessId) })) {
    $process = Get-Process -Id $item.ProcessId -ErrorAction SilentlyContinue
    if (-not $process) { continue }
    $role = switch ($process.ProcessName.ToLowerInvariant()) {
      'agentterm' { 'desktop' }
      'agenttermd' { 'daemon' }
      'msedgewebview2' { 'webview' }
      'claude' { 'cli' }
      default { 'other' }
    }
    $counts[$role]++
    Write-Output ("Windows resource phase={0}, role={1}, pid={2}, rssBytes={3}, cpuSeconds={4:F3}" -f $phase, $role, $process.Id, $process.WorkingSet64, $process.CPU)
  }
  if ($counts.desktop -ne 1 -or $counts.cli -lt 1 -or $counts.webview -lt 1) { throw "Incomplete Windows desktop resource sample: $phase" }
  $logPaths = @((Join-Path $data 'daemon'), (Join-Path $env:CLAUDE_CONFIG_DIR 'projects'), (Join-Path $env:USERPROFILE '.claude/projects'))
  $files = @(foreach ($path in $logPaths) {
    if (Test-Path -LiteralPath $path -PathType Container) {
      Get-ChildItem -LiteralPath $path -Recurse -File | Where-Object { $_.Extension -in '.log', '.jsonl' }
    }
  })
  $logBytes = ($files | Sort-Object FullName -Unique | Measure-Object -Property Length -Sum).Sum
  Write-Output ("Windows resource phase={0}, trackedLogBytes={1}" -f $phase, [long]$logBytes)
}

function Find-Button($window, [string] $name, [bool] $prefix) {
  $type = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
  $buttons = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)
  foreach ($button in $buttons) {
    if ($button.Current.IsEnabled -and ($button.Current.Name -eq $name -or ($prefix -and $button.Current.Name.StartsWith($name)))) { return $button }
  }
  return $null
}

function Invoke-Button($button) {
  if (-not $button) { throw 'UIA button not found' }
  $pattern = $null
  if ($button.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
    $pattern.Invoke()
    return
  }
  # Chromium exposes aria-pressed buttons through TogglePattern instead of
  # InvokePattern. Toggling once is the equivalent click for this probe.
  $toggle = $null
  if ($button.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$toggle)) {
    $toggle.Toggle()
    return
  }
  throw "UIA button has no supported action pattern: $($button.Current.Name)"
}

function Wait-Button($window, [string] $name, [int] $seconds = 30, [bool] $prefix = $false) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $button = Find-Button $window $name $prefix
    if ($button) { return $button }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  $type = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
  $buttons = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)
  Write-Host ("UIA button names while looking for '{0}': {1}" -f $name, (($buttons | ForEach-Object { $_.Current.Name }) -join ' | '))
  throw "UIA button not found: $name"
}

function Wait-Text($window, [string] $text, [int] $seconds = 30) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $condition = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $text)
    if ($window.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $condition)) { return }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  throw "UIA text not found: $text"
}

function Invoke-DataButton($window, [string] $name) {
  $deadline = (Get-Date).AddSeconds(30)
  do {
    $button = Find-Button $window $name $false
    if ($button) {
      $scroll = $null
      if ($button.TryGetCurrentPattern([System.Windows.Automation.ScrollItemPattern]::Pattern, [ref]$scroll)) {
        $scroll.ScrollIntoView()
      }
      $point = New-Object System.Windows.Point
      if ($button.TryGetClickablePoint([ref]$point) -and
          [ProbeWindow]::ClickWithinWindow($desktop.MainWindowHandle, [int]$point.X, [int]$point.Y)) {
        Write-Output "Windows data workbench invoked: $name"
        return
      }
    }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  throw "Data workbench button did not become invokable: $name"
}

function Set-FormText($window, [string] $name, [string] $value) {
  $type = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Edit)
  $deadline = (Get-Date).AddSeconds(20)
  do {
    $edits = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)
    $field = $edits | Where-Object { $_.Current.IsEnabled -and $_.Current.Name.Trim() -eq $name } | Select-Object -First 1
    if ($field) { break }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  if (-not $field) {
    Write-Output ('UIA edit names: ' + (($edits | ForEach-Object { $_.Current.Name }) -join ' | '))
    throw "Form field not found: $name"
  }
  $pattern = $null
  if (-not $field.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) { throw "Form field cannot accept text: $name" }
  $scroll = $null
  if ($field.TryGetCurrentPattern([System.Windows.Automation.ScrollItemPattern]::Pattern, [ref]$scroll)) {
    $scroll.ScrollIntoView()
  }
  $deadline = (Get-Date).AddSeconds(8)
  do {
    if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) {
      [void] [ProbeWindow]::SetForegroundWindow($desktop.MainWindowHandle)
    }
    $point = New-Object System.Windows.Point
    if ($field.TryGetClickablePoint([ref]$point)) {
      [void] [ProbeWindow]::ClickWithinWindow($desktop.MainWindowHandle, [int]$point.X, [int]$point.Y)
    }
    Start-Sleep -Milliseconds 250
    $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
    if ([ProbeWindow]::GetForegroundWindow() -eq $desktop.MainWindowHandle -and
        $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit -and
        $focused.Current.Name.Trim() -eq $name) { break }
    if ((Get-Date) -ge $deadline) {
      throw "Form field did not retain focus: $name. Focused: $($focused.Current.ControlType.ProgrammaticName) $($focused.Current.Name)"
    }
  } while ($true)
  [System.Windows.Forms.Clipboard]::SetText($value)
  [System.Windows.Forms.SendKeys]::SendWait('^a')
  [System.Windows.Forms.SendKeys]::SendWait('^v')
  $deadline = (Get-Date).AddSeconds(5)
  while ($pattern.Current.Value -ne $value) {
    if ((Get-Date) -ge $deadline) { throw "Form field did not accept the pasted value: $name" }
    Start-Sleep -Milliseconds 100
  }
  Write-Output "Windows data workbench filled: $name"
}

function Open-QueryEvidence($window) {
  $name = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, '只读数据查询证据 JSON')
  $label = $window.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $name)
  $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
  while ($label -and $label.Current.ControlType -ne [System.Windows.Automation.ControlType]::ListItem) {
    $label = $walker.GetParent($label)
  }
  if (-not $label) { throw 'Query JSON evidence row not found' }
  Invoke-DataButton $label '查看内容'
}

function Test-DataWorkbench($window) {
  if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) {
    [void] [ProbeWindow]::SetForegroundWindow($desktop.MainWindowHandle)
    Start-Sleep -Milliseconds 250
  }
  Invoke-DataButton $window '看板：多 Worktree 看板'
  Wait-Text $window '任务工作台' 30
  $deadline = (Get-Date).AddSeconds(30)
  do {
    if (Find-Button $window '保存任务计划' $false) { break }
    $initialize = Find-Button $window '启用任务记录' $false
    if ($initialize -and -not (Test-Path -LiteralPath (Join-Path $data 'agentterm-main-task-ledger.log'))) {
      Invoke-DataButton $window '启用任务记录'
    }
    Start-Sleep -Milliseconds 500
  } while ((Get-Date) -lt $deadline)
  if (-not (Test-Path -LiteralPath (Join-Path $data 'agentterm-main-task-ledger.log'))) { throw 'Task ledger initialization did not produce the ledger file' }
  [void] (Wait-Button $window '保存任务计划' 30)
  Write-Output 'Windows data task plan form is ready'
  Set-FormText $window '任务目标' 'Verify read-only query evidence'
  Set-FormText $window '工作范围' 'Constant expression through isolated local gateway'
  Invoke-DataButton $window '保存任务计划'
  try {
    [void] (Wait-Button $window '生成只读排障草稿' 30)
  } catch {
    $textType = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Text)
    $messages = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $textType) | Where-Object {
      $_.Current.Name -match '未能|请先|任务|账本|计划|目录|占用|待核实'
    }
    Write-Output ('Data task form feedback: ' + (($messages | ForEach-Object { $_.Current.Name } | Select-Object -Last 25) -join ' | '))
    throw
  }
  Write-Output 'Windows read-only task card is ready'
  Set-FormText $window '查询范围' 'Constant expression'
  Set-FormText $window '只读 SQL' 'SELECT 1'
  Invoke-DataButton $window '执行只读查询'
  Wait-Text $window '查询记录已保存。请打开任务产物查看状态和作业号。' 45
  Open-QueryEvidence $window
  Invoke-DataButton $window '刷新查询结果'
  Wait-Text $window '已按原作业号核对结果，请查看任务产物。' 45

  Invoke-DataButton $window '生成建模草稿'
  Set-FormText $window '来源表' 'fixture_orders'
  Set-FormText $window '目标表（本地候选）' 'agentterm_order_draft'
  Set-FormText $window '数据粒度' 'One row per order'
  Set-FormText $window '调度及水位计划' 'Daily from fixture'
  Set-FormText $window '源数据过滤条件' 'order_id IS NOT NULL'
  Set-FormText $window '主键字段（逗号分隔）' 'order_id'
  Set-FormText $window '目标字段' 'order_id'
  Set-FormText $window '来源字段' 'order_id'
  Set-FormText $window '字段类型' 'TEXT'
  Set-FormText $window '字段说明' 'Order identifier'
  $name = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, '可为空')
  $options = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $name)
  $nullable = $options | Where-Object { $_.Current.ControlType -eq [System.Windows.Automation.ControlType]::CheckBox } | Select-Object -First 1
  $toggle = $null
  if (-not $nullable -or -not $nullable.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$toggle)) { throw 'Model field nullability checkbox is unavailable' }
  if ($toggle.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::On) {
    $point = New-Object System.Windows.Point
    if (-not $nullable.TryGetClickablePoint([ref]$point) -or
        -not [ProbeWindow]::ClickWithinWindow($desktop.MainWindowHandle, [int]$point.X, [int]$point.Y)) { throw 'Cannot click the model field nullability checkbox' }
  }
  $deadline = (Get-Date).AddSeconds(5)
  while ($toggle.Current.ToggleState -ne [System.Windows.Automation.ToggleState]::Off) {
    if ((Get-Date) -ge $deadline) { throw 'Model key field remained nullable' }
    Start-Sleep -Milliseconds 100
  }
  Invoke-DataButton $window '校验词根并生成本地交付包'
  $deadline = (Get-Date).AddSeconds(45)
  while (-not (Get-ChildItem -LiteralPath (Join-Path $data 'project') -Filter 'agentterm-model-*-design.md' -File)) {
    if ((Get-Date) -ge $deadline) { throw 'Modeling delivery did not produce a design artifact' }
    Start-Sleep -Milliseconds 250
  }
}

function Assert-TerminalFocus($desktop) {
  if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) { throw 'AgentTerm is not the foreground window' }
  $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
  if ($focused.Current.ControlType -ne [System.Windows.Automation.ControlType]::Edit) { throw 'CLI input did not receive focus' }
  $ancestor = $focused
  $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
  while ($ancestor -and $ancestor.Current.NativeWindowHandle -ne $desktop.MainWindowHandle.ToInt64()) {
    $ancestor = $walker.GetParent($ancestor)
  }
  if (-not $ancestor) { throw 'CLI input is outside the probe window' }
}

function Wait-SessionTabs($window, [int] $count) {
  $name = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, '已打开的会话')
  $type = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::TabItem)
  $found = 0
  $deadline = (Get-Date).AddSeconds(30)
  do {
    $tabBar = $window.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $name)
    if ($tabBar) {
      $tabs = $tabBar.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)
      $found = $tabs.Count
      if ($found -eq $count) { return $tabs }
    }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  throw "Expected $count session tabs in the open session bar, found $found"
}

function Select-SessionTab($tab) {
  $selection = $null
  if ($tab.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$selection)) {
    $selection.Select()
  } else {
    Invoke-Button $tab
  }
}

function Clear-ReferenceNotice($window) {
  # Each reference must produce a new acknowledgement. A previous tab's
  # notice can remain visible until explicitly dismissed.
  $noticeName = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, '已放入当前 Agent 输入区')
  $oldNotice = $window.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $noticeName)
  if (-not $oldNotice) { return }
  $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
  $notice = $walker.GetParent($oldNotice)
  $close = $null
  while ($notice -and -not $notice.Equals($window)) {
    $close = Find-Button $notice '关闭' $false
    if ($close) { break }
    $notice = $walker.GetParent($notice)
  }
  if (-not $close) { throw 'Unable to dismiss the previous reference notice' }
  Invoke-Button $close
  $clearDeadline = (Get-Date).AddSeconds(5)
  while ($window.FindFirst([System.Windows.Automation.TreeScope]::Descendants, $noticeName)) {
    if ((Get-Date) -ge $clearDeadline) { throw 'Previous reference notice did not clear' }
    Start-Sleep -Milliseconds 100
  }
}

function Send-SessionProbe($desktop, $window, [string] $marker) {
  Clear-ReferenceNotice $window
  $filename = "$marker.md"
  if (-not (Find-Button $window $filename $false)) {
    Invoke-Button (Wait-Button $window '文件' 30)
  }
  Invoke-Button (Wait-Button $window $filename 30)
  Invoke-Button (Wait-Button $window '引用到当前 Agent' 30)
  Wait-Text $window '已放入当前 Agent 输入区' 30
  Start-Sleep -Seconds 2
  Assert-TerminalFocus $desktop
  New-Item -ItemType File -Path (Join-Path $data "$marker-submit") | Out-Null
  [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
  $deadline = (Get-Date).AddSeconds(45)
  while (-not (Test-Path -LiteralPath (Join-Path $data $marker))) {
    if (Test-Path -LiteralPath (Join-Path $data 'session-isolation-error')) { throw 'Session context crossed tab boundaries' }
    if (Test-Path -LiteralPath (Join-Path $data 'denial-error')) { throw 'Claude did not report a user denial for the second Write' }
    if ((Get-Date) -ge $deadline) { throw "Missing model receipt for $marker" }
    Start-Sleep -Milliseconds 250
  }
}

function Send-CodexReference($desktop, $window, [string] $marker) {
  Clear-ReferenceNotice $window
  $filename = "$marker.md"
  if (-not (Find-Button $window $filename $false)) {
    Invoke-Button (Wait-Button $window '文件' 30)
  }
  Invoke-Button (Wait-Button $window $filename 30)
  Invoke-Button (Wait-Button $window '引用到当前 Agent' 45)
  Wait-Text $window '已放入当前 Agent 输入区' 30
  $holdDeadline = (Get-Date).AddSeconds(2)
  do {
    if (Test-Path -LiteralPath (Join-Path $data 'codex-early')) {
      throw "Codex submitted $marker before Enter"
    }
    if (Test-Path -LiteralPath (Join-Path $data 'codex-unexpected')) {
      throw 'Codex sent an unexpected Responses request'
    }
    Start-Sleep -Milliseconds 100
  } while ((Get-Date) -lt $holdDeadline)
  Assert-TerminalFocus $desktop
  Write-Output ("Codex desktop phase=before-enter, marker={0}, codexProcesses={1}" -f $marker, (Get-CodexChildCount $desktop))
  New-Item -ItemType File -Path (Join-Path $data "$marker-submit") | Out-Null
  [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
  Write-Output ("Codex desktop phase=after-enter, marker={0}, codexProcesses={1}" -f $marker, (Get-CodexChildCount $desktop))
  $deadline = (Get-Date).AddSeconds(45)
  while (-not (Test-Path -LiteralPath (Join-Path $data $marker))) {
    if (Test-Path -LiteralPath (Join-Path $data 'codex-early')) { throw 'Codex submitted a project reference before Enter' }
    if (Test-Path -LiteralPath (Join-Path $data 'codex-context-error')) { throw 'Codex did not preserve separate user turns and the first assistant reply' }
    if (Test-Path -LiteralPath (Join-Path $data 'codex-unexpected')) { throw 'Codex sent an unexpected Responses request' }
    if (Test-Path -LiteralPath (Join-Path $data 'codex-stream-error')) { throw 'Codex closed the local Responses stream before receiving the response' }
    if ((Get-Date) -ge $deadline) { throw "Missing model receipt for $marker" }
    Start-Sleep -Milliseconds 250
  }
  if (Test-Path -LiteralPath (Join-Path $data 'codex-context-error')) { throw 'Codex did not preserve separate user turns and the first assistant reply' }
  if (Test-Path -LiteralPath (Join-Path $data 'codex-unexpected')) { throw 'Codex sent an unexpected Responses request' }
  if (Test-Path -LiteralPath (Join-Path $data 'codex-stream-error')) { throw 'Codex closed the local Responses stream before receiving the response' }
}

function Get-CodexChildCount($desktop) {
  $rows = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name)
  $owned = [System.Collections.Generic.HashSet[int]]::new()
  [void] $owned.Add($desktop.Id)
  do {
    $changed = $false
    foreach ($row in $rows) {
      if ($owned.Contains([int]$row.ParentProcessId) -and $owned.Add([int]$row.ProcessId)) { $changed = $true }
    }
  } while ($changed)
  $count = 0
  foreach ($row in $rows) {
    if ($owned.Contains([int]$row.ProcessId) -and $row.Name -ieq 'codex.exe') { $count++ }
  }
  return $count
}

$exe = $env:AGENTTERM_NATIVE_ACCEPTANCE_EXE
$data = $env:AGENTTERM_DAEMON_DATA_DIR
if ($env:RUNNER_ENVIRONMENT -ne 'github-hosted') { throw 'This probe requires an isolated GitHub-hosted runner' }
if (-not $exe -or -not (Test-Path -LiteralPath $exe -PathType Leaf)) { throw 'Run with the installed AgentTerm executable' }
if (-not $data -or -not (Test-Path -LiteralPath (Join-Path $data 'agentterm-projects.json'))) { throw 'Run through the isolated Python fixture' }
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class ProbeWindow {
  [StructLayout(LayoutKind.Sequential)] public struct Rect {
    public int Left, Top, Right, Bottom;
  }
  [StructLayout(LayoutKind.Sequential)] private struct Point { public int X, Y; }
  [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
  [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
  [DllImport("user32.dll")] public static extern bool GetClientRect(IntPtr window, out Rect rect);
  [DllImport("user32.dll")] public static extern uint GetDpiForWindow(IntPtr window);
  [DllImport("user32.dll")] public static extern IntPtr SetThreadDpiAwarenessContext(IntPtr context);
  [DllImport("user32.dll")] public static extern bool SetWindowPos(IntPtr window, IntPtr insertAfter, int x, int y, int width, int height, uint flags);
  [DllImport("user32.dll")] private static extern IntPtr WindowFromPoint(Point point);
  [DllImport("user32.dll")] private static extern IntPtr GetAncestor(IntPtr window, uint flags);
  [DllImport("user32.dll")] private static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] private static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
  public static bool ClickWithinWindow(IntPtr window, int x, int y) {
    var hit = WindowFromPoint(new Point { X = x, Y = y });
    if (GetForegroundWindow() != window || GetAncestor(hit, 2) != window || !SetCursorPos(x, y)) return false;
    mouse_event(2, 0, 0, 0, UIntPtr.Zero);
    mouse_event(4, 0, 0, 0, UIntPtr.Zero);
    return true;
  }
}
'@
function Test-MinimumWindow($desktop) {
  $previousDpi = [ProbeWindow]::SetThreadDpiAwarenessContext([IntPtr](-4))
  $handle = $desktop.MainWindowHandle
  $dpi = [ProbeWindow]::GetDpiForWindow($handle)
  if ($dpi -eq 0) { throw 'Windows desktop DPI unavailable' }
  $targetWidth = [int][Math]::Round(720 * $dpi / 96.0)
  $targetHeight = [int][Math]::Round(520 * $dpi / 96.0)
  $rect = New-Object ProbeWindow+Rect
  $client = New-Object ProbeWindow+Rect
  if (-not [ProbeWindow]::GetWindowRect($handle, [ref]$rect) -or
      -not [ProbeWindow]::GetClientRect($handle, [ref]$client)) {
    throw 'Windows desktop window rectangle was unavailable'
  }
  $outerWidth = $targetWidth + ($rect.Right - $rect.Left) - ($client.Right - $client.Left)
  $outerHeight = $targetHeight + ($rect.Bottom - $rect.Top) - ($client.Bottom - $client.Top)
  $deadline = (Get-Date).AddSeconds(10)
  do {
    if (-not [ProbeWindow]::SetWindowPos($handle, [IntPtr]::Zero, $rect.Left, $rect.Top, $outerWidth, $outerHeight, 0x0016)) {
      throw 'Windows desktop minimum-size resize was rejected'
    }
    Start-Sleep -Milliseconds 100
    if (-not [ProbeWindow]::GetClientRect($handle, [ref]$client)) {
      throw 'Windows desktop window rectangle disappeared after resize'
    }
    $width = $client.Right - $client.Left
    $height = $client.Bottom - $client.Top
    if ([Math]::Abs($width - $targetWidth) -le 2 -and [Math]::Abs($height - $targetHeight) -le 2) {
      [void] [ProbeWindow]::SetThreadDpiAwarenessContext($previousDpi)
      $window = Find-Window $desktop
      $button = Wait-Button $window 'Claude Code' 30 $true
      $point = New-Object System.Windows.Point
      if ($button.Current.IsOffscreen -or -not $button.TryGetClickablePoint([ref]$point)) {
        throw 'Claude Code launcher is not visible and clickable at the minimum size'
      }
      Write-Output ("Windows minimum client area: width={0}, height={1}, dpi={2}" -f $width, $height, $dpi)
      [void] [ProbeWindow]::SetThreadDpiAwarenessContext([IntPtr](-4))
      try {
        if (-not [ProbeWindow]::SetWindowPos($handle, [IntPtr]::Zero, $rect.Left, $rect.Top, ($rect.Right - $rect.Left), ($rect.Bottom - $rect.Top), 0x0016)) {
          throw 'Windows desktop original size could not be restored'
        }
      } finally {
        [void] [ProbeWindow]::SetThreadDpiAwarenessContext($previousDpi)
      }
      return
    }
    # The non-client frame can change after the first resize. Correct the
    # request using the measured client area, not the initial frame estimate.
    $outerWidth += $targetWidth - $width
    $outerHeight += $targetHeight - $height
  } while ((Get-Date) -lt $deadline)
  throw "Windows minimum client size did not match the target: $width x $height at $dpi DPI"
}

function Test-DesktopForeground($desktop) {
  $deadline = (Get-Date).AddSeconds(2)
  do {
    if ([ProbeWindow]::GetForegroundWindow() -eq $desktop.MainWindowHandle) { return $true }
    [void] [ProbeWindow]::SetForegroundWindow($desktop.MainWindowHandle)
    Start-Sleep -Milliseconds 100
  } while ((Get-Date) -lt $deadline)
  return $false
}

function Test-FocusedEditInDesktop($desktop) {
  if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) { return $false }
  $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
  if (-not $focused -or $focused.Current.ControlType -ne [System.Windows.Automation.ControlType]::Edit) { return $false }
  $ancestor = $focused
  $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
  while ($ancestor -and $ancestor.Current.NativeWindowHandle -ne $desktop.MainWindowHandle.ToInt64()) {
    $ancestor = $walker.GetParent($ancestor)
  }
  return [bool]$ancestor
}

function Focus-SearchInput($desktop, $searchField) {
  if (-not (Test-DesktopForeground $desktop)) { return $false }
  $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
  if ($focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit -and
      $focused.Current.Name.Trim() -eq '在终端中搜索') { return $true }
  $point = New-Object System.Windows.Point
  if ($searchField.TryGetClickablePoint([ref]$point)) {
    [void] [ProbeWindow]::ClickWithinWindow($desktop.MainWindowHandle, [int]$point.X, [int]$point.Y)
  }
  $deadline = (Get-Date).AddSeconds(2)
  do {
    if (-not (Test-DesktopForeground $desktop)) { return $false }
    $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
    if ($focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit -and
        $focused.Current.Name.Trim() -eq '在终端中搜索') { return $true }
    Start-Sleep -Milliseconds 100
  } while ((Get-Date) -lt $deadline)
  return $false
}

function Get-CodexTerminalSearchDiagnostic($desktop, $window) {
  $result = [ordered]@{
    SearchOpened = $false
    ReplayNotice = $false
    FocusVerified = $false
    Tested = 0
    Matches = @()
    Error = 'none'
  }
  try {
    $endedCondition = New-Object System.Windows.Automation.PropertyCondition(
      [System.Windows.Automation.AutomationElement]::NameProperty,
      '进程已结束，输出保留在下方'
    )
    $deadline = (Get-Date).AddSeconds(3)
    do {
      $result.ReplayNotice = $null -ne $window.FindFirst(
        [System.Windows.Automation.TreeScope]::Descendants,
        $endedCondition
      )
      if ($result.ReplayNotice) { break }
      Start-Sleep -Milliseconds 100
    } while ((Get-Date) -lt $deadline)

    if (-not (Test-DesktopForeground $desktop)) {
      $result.Error = 'foreground'
      return [pscustomobject]$result
    }
    if (Test-FocusedEditInDesktop $desktop) {
      $result.FocusVerified = $true
    } else {
      $hostCondition = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::NameProperty,
        'CLI 输入与输出'
      )
      $terminalHost = $window.FindFirst(
        [System.Windows.Automation.TreeScope]::Descendants,
        $hostCondition
      )
      if (-not $terminalHost) {
        $result.Error = 'terminal_host'
        return [pscustomobject]$result
      }
      $point = New-Object System.Windows.Point
      if ($terminalHost.TryGetClickablePoint([ref]$point)) {
        [void] [ProbeWindow]::ClickWithinWindow($desktop.MainWindowHandle, [int]$point.X, [int]$point.Y)
      } else {
        $rect = $terminalHost.Current.BoundingRectangle
        if ($rect.IsEmpty -or $rect.Width -le 0 -or $rect.Height -le 0) {
          $result.Error = 'terminal_rect'
          return [pscustomobject]$result
        }
        [void] [ProbeWindow]::ClickWithinWindow(
          $desktop.MainWindowHandle,
          [int]($rect.Left + $rect.Width / 2),
          [int]($rect.Top + $rect.Height / 2)
        )
      }
      $deadline = (Get-Date).AddSeconds(2)
      do {
        if (Test-DesktopForeground $desktop) {
          if (Test-FocusedEditInDesktop $desktop) {
            $result.FocusVerified = $true
            break
          }
        }
        Start-Sleep -Milliseconds 100
      } while ((Get-Date) -lt $deadline)
    }
    if (-not $result.FocusVerified) {
      $result.Error = 'focus'
      return [pscustomobject]$result
    }

    [System.Windows.Forms.SendKeys]::SendWait('^f')
    $searchCondition = New-Object System.Windows.Automation.PropertyCondition(
      [System.Windows.Automation.AutomationElement]::NameProperty,
      '在终端中搜索'
    )
    $searchField = $null
    $deadline = (Get-Date).AddSeconds(3)
    do {
      $searchField = $window.FindFirst(
        [System.Windows.Automation.TreeScope]::Descendants,
        $searchCondition
      )
      if ($searchField) { break }
      Start-Sleep -Milliseconds 100
    } while ((Get-Date) -lt $deadline)
    if (-not $searchField) {
      $result.Error = 'open_search'
      return [pscustomobject]$result
    }
    $result.SearchOpened = $true
    $valuePattern = $null
    if (-not $searchField.TryGetCurrentPattern(
        [System.Windows.Automation.ValuePattern]::Pattern,
        [ref]$valuePattern
      )) {
      $result.Error = 'value_pattern'
      return [pscustomobject]$result
    }

    $probes = @(
      @{ Label = 'config_error'; Terms = @('error loading config', 'failed to load config', 'invalid config', 'config.toml') },
      @{ Label = 'duplicate_key'; Terms = @('duplicate key', 'duplicate field', 'already defined') },
      @{ Label = 'invalid_value'; Terms = @('invalid value') },
      @{ Label = 'model'; Terms = @('model_provider', 'model not found', 'invalid model', 'model') },
      @{ Label = 'sandbox'; Terms = @('workspace-write', 'sandbox') },
      @{ Label = 'terminal'; Terms = @('not a tty', 'not a terminal', 'conpty', 'console mode', 'terminal') },
      @{ Label = 'cursor'; Terms = @('cursor') },
      @{ Label = 'mcp'; Terms = @('mcp_servers', 'mcp') },
      @{ Label = 'agentterm_scheduler'; Terms = @('agentterm_scheduler') },
      @{ Label = 'permission'; Terms = @('permission denied', 'access is denied', 'os error 5') },
      @{ Label = 'unexpected'; Terms = @('unexpected argument', 'unrecognized option', 'unknown option', 'unexpected') },
      @{ Label = 'directory'; Terms = @('working directory', 'current directory', 'directory') },
      @{ Label = 'required'; Terms = @('required') },
      @{ Label = 'os_error'; Terms = @('os error') },
      @{ Label = 'login'; Terms = @('login required', 'not logged in', 'please log in', 'authenticate') },
      @{ Label = 'trust'; Terms = @('trust this folder', 'do you trust', 'trust_level') },
      @{ Label = 'panic'; Terms = @('panicked at', 'rust backtrace') },
      @{ Label = 'launch'; Terms = @('program not found', 'cannot find the file', 'failed to spawn', 'no such file') },
      @{ Label = 'network'; Terms = @('connection refused', 'failed to connect', 'timed out', 'connection reset') },
      @{ Label = 'onboarding'; Terms = @('welcome to codex', 'onboarding') },
      @{ Label = 'generic_error'; Terms = @('error') },
      @{ Label = 'codex_mention'; Terms = @('codex') }
    )
    $missCondition = New-Object System.Windows.Automation.PropertyCondition(
      [System.Windows.Automation.AutomationElement]::NameProperty,
      '无匹配'
    )
    $matched = [System.Collections.Generic.List[string]]::new()
    $runSearch = $true
    foreach ($probe in $probes) {
      foreach ($term in $probe.Terms) {
        if (-not (Focus-SearchInput $desktop $searchField)) {
          $runSearch = $false
          $result.Error = 'search_focus'
          break
        }
        [System.Windows.Forms.Clipboard]::SetText($term)
        [System.Windows.Forms.SendKeys]::SendWait('^a')
        [System.Windows.Forms.SendKeys]::SendWait('^v')
        $deadline = (Get-Date).AddSeconds(2)
        while ($valuePattern.Current.Value -ne $term) {
          if ((Get-Date) -ge $deadline) { break }
          Start-Sleep -Milliseconds 50
        }
        if ($valuePattern.Current.Value -ne $term) {
          $runSearch = $false
          $result.Error = 'search_input'
          break
        }
        $result.Tested += 1
        Start-Sleep -Milliseconds 100
        if (-not (Focus-SearchInput $desktop $searchField)) {
          $runSearch = $false
          $result.Error = 'search_focus'
          break
        }
        [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
        Start-Sleep -Milliseconds 250
        $miss = $null -ne $window.FindFirst(
          [System.Windows.Automation.TreeScope]::Descendants,
          $missCondition
        )
        if (-not $miss) {
          [void] $matched.Add($probe.Label)
          break
        }
      }
      if (-not $runSearch) { break }
    }
    $result.Matches = @($matched)
    if (Test-DesktopForeground $desktop) {
      $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
      if ($focused -and $focused.Current.ControlType -eq [System.Windows.Automation.ControlType]::Edit -and
          $focused.Current.Name.Trim() -eq '在终端中搜索') {
        [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
      }
    }
  } catch {
    $result.Error = 'terminal_search_exception'
  }
  return [pscustomobject]$result
}

$desktop = Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe) -WindowStyle Normal -PassThru
try {
  $window = Wait-DesktopWindow $desktop
  if ($DataOnly) {
    Test-DataWorkbench $window
    Close-Desktop $desktop
    return
  }
  $launcher = if ($CodexOnly) { 'Codex' } else { 'Claude Code' }
  try {
    [void] (Wait-Button $window $launcher 45 $true)
  } catch {
    $buttonType = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
    if ($window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $buttonType).Count -ne 0) { throw }
    Write-Output 'Windows native launcher accessibility tree was empty. Retrying desktop startup once.'
    Close-Desktop $desktop
    $desktop = Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe) -WindowStyle Normal -PassThru
    $window = Wait-DesktopWindow $desktop
    [void] (Wait-Button $window $launcher 45 $true)
  }
  if (-not $CodexOnly) {
    Test-MinimumWindow $desktop
  }
  if ($MinWindowOnly) {
    Close-Desktop $desktop
    return
  }
  $window = Find-Window $desktop
  if ($CodexOnly) {
    Invoke-Button (Wait-Button $window 'Codex' 30 $true)
    Write-Host 'AgentTerm Codex CLI launcher invoked'
    Write-Output ("Codex desktop phase=launched, codexProcesses={0}" -f (Get-CodexChildCount $desktop))
    Start-Sleep -Seconds 8
    $desktop.Refresh()
    $startupProcessCount = Get-CodexChildCount $desktop
    Write-Output ("Codex desktop phase=startup-ready, codexProcesses={0}, desktopAlive={1}" -f $startupProcessCount, (-not $desktop.HasExited))
    try {
      if ($startupProcessCount -eq 0) {
        $terminalDiagnostic = Get-CodexTerminalSearchDiagnostic $desktop $window
        $matched = @($terminalDiagnostic.Matches)
        $matchText = 'none'
        if ($matched.Count -gt 0) { $matchText = $matched -join '|' }
        Write-Output ("Codex desktop phase=terminal-search, searchOpened={0}, focusVerified={1}, replayNotice={2}, tested={3}, matches={4}, error={5}" -f $terminalDiagnostic.SearchOpened, $terminalDiagnostic.FocusVerified, $terminalDiagnostic.ReplayNotice, $terminalDiagnostic.Tested, $matchText, $terminalDiagnostic.Error)
        throw 'Codex exited before model receipt'
      }
      Send-CodexReference $desktop $window 'codex-first'
      Write-Output 'Codex desktop phase=first-reference-received'
      Send-CodexReference $desktop $window 'codex-second'
      Write-Output 'Codex desktop phase=second-reference-received'
    } catch {
      $sessions = Join-Path $env:CODEX_HOME 'sessions'
      $hasSession = (Test-Path -LiteralPath $sessions -PathType Container) -and
        @(Get-ChildItem -LiteralPath $sessions -Recurse -File -Filter '*.jsonl' -ErrorAction SilentlyContinue).Count -gt 0
      $codexHome = $env:CODEX_HOME
      $logsSqlite = $false
      $codexTuiLog = $false
      if ($codexHome -and (Test-Path -LiteralPath $codexHome -PathType Container)) {
        $logsSqlite = @(Get-ChildItem -LiteralPath $codexHome -Recurse -File -Filter 'logs_*.sqlite' -ErrorAction SilentlyContinue).Count -gt 0
        $codexTuiLog = @(Get-ChildItem -LiteralPath $codexHome -Recurse -File -Filter 'codex-tui.log' -ErrorAction SilentlyContinue).Count -gt 0
      }
      $desktop.Refresh()
      $diagnostics = @(
        "codexProcesses=$(Get-CodexChildCount $desktop)",
        "desktopAlive=$(-not $desktop.HasExited)",
        "sessionFile=$hasSession",
        "logsSqlite=$logsSqlite",
        "codexTuiLog=$codexTuiLog",
        "responsesBeforeSubmit=$([bool](Test-Path -LiteralPath (Join-Path $data 'codex-early')))",
        "responsesFirst=$([bool](Test-Path -LiteralPath (Join-Path $data 'codex-first')))",
        "responsesSecond=$([bool](Test-Path -LiteralPath (Join-Path $data 'codex-second')))"
      ) -join ', '
      Write-Output ("Codex desktop phase=failed, {0}" -f $diagnostics)
      throw
    }
    Start-Sleep -Seconds 2
    Write-Output 'Windows native Codex retained the first turn and sent two project-file references from the installed desktop'
    Close-Desktop $desktop
    return
  }
  Invoke-Button (Wait-Button $window 'Claude Code' 30 $true)
  Write-Host 'AgentTerm CLI launcher invoked'
  Invoke-Button (Wait-Button $window '文件' 45)
  Write-Host 'AgentTerm session file panel invoked'
  Invoke-Button (Wait-Button $window 'reference-sample.md' 45)
  Invoke-Button (Wait-Button $window '引用到当前 Agent' 45)
  Wait-Text $window '已放入当前 Agent 输入区' 30
  Start-Sleep -Seconds 2
  if (Test-Path -LiteralPath (Join-Path $data 'early')) { throw 'Project reference was sent before Enter' }
  # Only send Enter in the dedicated GitHub-hosted test window.
  if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) {
    [void] [ProbeWindow]::SetForegroundWindow($desktop.MainWindowHandle)
    Start-Sleep -Milliseconds 200
  }
  # The reference insertion focuses xterm's textarea. Confirm that focus
  # belongs to an edit control under this window before sending a key.
  Assert-TerminalFocus $desktop
  Write-ResourceSample $desktop 'idle-before-model'
  New-Item -ItemType File -Path (Join-Path $data 'submit') | Out-Null
  [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
  $deadline = (Get-Date).AddSeconds(45)
  while (-not (Test-Path -LiteralPath (Join-Path $data 'active-model-request'))) {
    if ((Get-Date) -ge $deadline) { throw 'Claude did not open the active model request' }
    Start-Sleep -Milliseconds 250
  }
  Write-ResourceSample $desktop 'active-model-start'
  Start-Sleep -Seconds 2
  Write-ResourceSample $desktop 'active-model-end'
  New-Item -ItemType File -Path (Join-Path $data 'active-resource-sampled') | Out-Null
  $deadline = (Get-Date).AddSeconds(45)
  while (-not (Test-Path -LiteralPath (Join-Path $data 'received'))) {
    if ((Get-Date) -ge $deadline) { throw 'Claude did not receive the exact referenced file path' }
    Start-Sleep -Milliseconds 250
  }
  if (Test-Path -LiteralPath (Join-Path $data 'early')) { throw 'Project reference was sent before Enter' }
  Write-Output 'Windows native project-file reference received by Claude after Enter'
  $output = Join-Path $data 'project/approved.txt'
  $approvalError = Join-Path $data 'approval-error'
  $accepted = Join-Path $data 'accepted'
  $deadline = (Get-Date).AddSeconds(3)
  do {
    if ((Test-Path -LiteralPath $output) -or (Test-Path -LiteralPath $approvalError)) { throw 'Claude tool ran or returned before native approval' }
    Start-Sleep -Milliseconds 100
  } while ((Get-Date) -lt $deadline)
  Assert-TerminalFocus $desktop
  if (Test-Path -LiteralPath $output) { throw 'Claude wrote before native approval' }
  New-Item -ItemType File -Path (Join-Path $data 'approve') | Out-Null
  [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
  $deadline = (Get-Date).AddSeconds(45)
  while (-not (Test-Path -LiteralPath $accepted)) {
    if (Test-Path -LiteralPath $approvalError) { throw 'Claude tool result rejected by the approval fixture' }
    if ((Get-Date) -ge $deadline) { throw 'Claude produced no successful tool result after native approval' }
    Start-Sleep -Milliseconds 250
  }
  if ((Get-Content -Raw -LiteralPath $output) -ne 'approved desktop fixture') { throw 'Approved file content did not match the fixture' }
  Write-Output 'Windows native Claude approval released the exact project write'
  Write-ResourceSample $desktop 'after-approved-write'

  Send-SessionProbe $desktop $window 'session-a-deny'
  $deniedOutput = Join-Path $data 'project/denied.txt'
  $deadline = (Get-Date).AddSeconds(3)
  do {
    if (Test-Path -LiteralPath $deniedOutput) { throw 'First approval allowed a second project write' }
    if (Test-Path -LiteralPath (Join-Path $data 'denial-error')) { throw 'Second Write returned before Esc' }
    Start-Sleep -Milliseconds 100
  } while ((Get-Date) -lt $deadline)
  Assert-TerminalFocus $desktop
  New-Item -ItemType File -Path (Join-Path $data 'deny') | Out-Null
  [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
  # Esc can end the turn. The next user request must carry the matching rejection.
  Start-Sleep -Seconds 1
  Send-SessionProbe $desktop $window 'session-a-continued'
  if (Test-Path -LiteralPath $deniedOutput) { throw 'Rejected Claude write reached the project' }
  Write-Output 'Windows native Claude Esc rejected the second Write and the original conversation continued'

  Invoke-Button (Wait-Button $window '新建会话' 30)
  Invoke-Button (Wait-Button $window 'Claude Code' 30 $true)
  $tabs = @(Wait-SessionTabs $window 2)
  Send-SessionProbe $desktop $window 'session-b'
  Select-SessionTab $tabs[0]
  Send-SessionProbe $desktop $window 'session-a-switch'
  $tabs = @(Wait-SessionTabs $window 2)
  Select-SessionTab $tabs[1]
  Invoke-Button (Wait-Button $window '结束会话' 30)
  Invoke-Button (Wait-Button $window '确认结束' 30)
  [void] (Wait-SessionTabs $window 1)
  Send-SessionProbe $desktop $window 'session-a-after-close'
  Write-Output 'Windows native Claude sessions stayed isolated across switch and close'
  Close-Desktop $desktop

  $desktop = Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe) -WindowStyle Normal -PassThru
  $window = Wait-DesktopWindow $desktop
  # The normal exit writes an automatic recovery snapshot for the one live tab.
  [void] (Wait-SessionTabs $window 1)
  Send-SessionProbe $desktop $window 'session-a-resumed'
  if (Test-Path -LiteralPath $deniedOutput) { throw 'Rejected Claude write appeared after desktop restart' }
  Write-Output 'Windows installed desktop resumed the original Claude conversation after app exit'
  Close-Desktop $desktop
} finally {
  if (-not $desktop.HasExited) {
    [void] $desktop.CloseMainWindow()
    if (-not $desktop.WaitForExit(30000)) {
      Stop-Process -Id $desktop.Id -Force -ErrorAction SilentlyContinue
      Wait-Process -Id $desktop.Id -Timeout 10 -ErrorAction SilentlyContinue
    }
  }
  $daemon = Join-Path (Split-Path $exe) 'agenttermd.exe'
  if (Test-Path -LiteralPath $daemon -PathType Leaf) {
    $stop = Start-Process -FilePath $daemon -ArgumentList '--stop' -WindowStyle Hidden -PassThru
    if (-not $stop.WaitForExit(10000)) {
      Stop-Process -Id $stop.Id -Force -ErrorAction SilentlyContinue
    }
  }
}
