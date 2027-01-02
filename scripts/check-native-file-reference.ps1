param(
  [switch] $DataOnly,
  [switch] $MinWindowOnly,
  [switch] $CodexOnly,
  [switch] $CodexApprovalOnly,
  [switch] $CodexRecoveryOnly,
  [switch] $ExternalHistoryOnly,
  [ValidateSet('claude', 'codex')]
  [string] $CliTool = 'claude',
  [string] $ResourceScriptDirectory = $PSScriptRoot
)

$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes
Add-Type -AssemblyName System.Windows.Forms

$script:ResourceArtifact = $env:AGENTTERM_RESOURCE_ARTIFACT
$script:ResourceRunner = if ($env:AGENTTERM_RESOURCE_RUNNER) {
  $env:AGENTTERM_RESOURCE_RUNNER
} else {
  'windows-latest'
}

function Get-ResourceStorageOptions([string] $DataDirectory) {
  $options = @('--storage', 'appData', $DataDirectory)
  if ($env:CLAUDE_CONFIG_DIR) {
    $options += @('--storage', 'cliProfile', $env:CLAUDE_CONFIG_DIR)
  }
  if ($env:USERPROFILE) {
    $options += @('--storage', 'cliProfile', (Join-Path $env:USERPROFILE '.claude'))
  }
  return $options
}

function Invoke-ResourceRecorder([string[]] $Arguments) {
  if (-not $script:ResourceArtifact) { return }
  $resourceScript = Join-Path $ResourceScriptDirectory 'resource_baseline.py'
  & python $resourceScript @Arguments
  if ($LASTEXITCODE -ne 0) {
    throw "Packaged resource recorder failed during $($Arguments[0])"
  }
}

function Invoke-ResourceStart {
  $arguments = @(
    'start',
    '--artifact', $script:ResourceArtifact,
    '--platform', 'windows',
    '--runner', $script:ResourceRunner
  )
  if ($env:GITHUB_SHA) {
    $arguments += @('--commit', $env:GITHUB_SHA)
  }
  $arguments += Get-ResourceStorageOptions $data
  Invoke-ResourceRecorder $arguments
}

function Invoke-ResourceSample(
  [string] $Phase,
  [int] $RootPid,
  [int[]] $AgentPids,
  [switch] $RequireAgent,
  [switch] $ExpectAgentAbsent
) {
  if (-not $script:ResourceArtifact) { return }
  $arguments = @(
    'sample',
    '--artifact', $script:ResourceArtifact,
    '--phase', $Phase,
    '--root-pid', [string]$RootPid,
    '--daemon-data-dir', $data
  )
  foreach ($processId in @($AgentPids)) {
    $arguments += @('--agent-pid', [string]$processId)
  }
  if ($RequireAgent) { $arguments += '--require-agent' }
  if ($ExpectAgentAbsent) { $arguments += '--expect-agent-absent' }
  $arguments += Get-ResourceStorageOptions $data
  Invoke-ResourceRecorder $arguments
}

function Invoke-ResourceExitCheck {
  if (-not $script:ResourceArtifact) { return }
  $arguments = @(
    'verify-exit',
    '--artifact', $script:ResourceArtifact,
    '--phase', 'post-exit',
    '--wait-ms', '10000'
  )
  $arguments += Get-ResourceStorageOptions $data
  Invoke-ResourceRecorder $arguments
  Invoke-ResourceRecorder @(
    'evaluate',
    '--artifact', $script:ResourceArtifact,
    '--budgets', (Join-Path $ResourceScriptDirectory 'resource-budgets.json')
  )
}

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

function Stop-DesktopForRetry($desktop) {
  if ($desktop.HasExited) { return }
  $rows = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId)
  $owned = [System.Collections.Generic.HashSet[int]]::new()
  [void] $owned.Add($desktop.Id)
  do {
    $changed = $false
    foreach ($row in $rows) {
      if ($owned.Contains([int]$row.ParentProcessId) -and $owned.Add([int]$row.ProcessId)) { $changed = $true }
    }
  } while ($changed)
  foreach ($row in $rows) {
    if ($owned.Contains([int]$row.ProcessId)) {
      Stop-Process -Id ([int]$row.ProcessId) -Force -ErrorAction SilentlyContinue
    }
  }
  Wait-Process -Id $desktop.Id -Timeout 10 -ErrorAction SilentlyContinue
  if (-not $desktop.HasExited) {
    throw 'AgentTerm retry cleanup did not terminate the unresponsive desktop'
  }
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
  $agentProcessIds = [System.Collections.Generic.List[int]]::new()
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
    if ($role -eq 'cli') {
      $agentProcessIds.Add([int]$process.Id)
    }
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
  if ($script:ResourceArtifact) {
    $recordedPhase = switch ($phase) {
      'idle-before-model' { 'cli-ready' }
      'active-model-start' { 'active-1' }
      'active-model-end' { 'active-2' }
      'after-approved-write' { 'active-after-approval' }
      default { $phase }
    }
    Invoke-ResourceSample `
      -Phase $recordedPhase `
      -RootPid ([int]$desktop.Id) `
      -AgentPids ($agentProcessIds.ToArray()) `
      -RequireAgent
  }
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
    try {
      $pattern.Invoke()
    } catch [System.Windows.Automation.ElementNotEnabledException] {
      # React may disable the button while accepting the UI action. The
      # following state assertions verify whether the action completed.
    }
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

function Wait-TextContaining($window, [string] $text, [int] $seconds = 30) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $elements = $window.FindAll(
      [System.Windows.Automation.TreeScope]::Descendants,
      [System.Windows.Automation.Condition]::TrueCondition
    )
    foreach ($element in $elements) {
      if ($element.Current.Name -and $element.Current.Name.Contains($text)) { return }
    }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  throw "UIA text containing '$text' not found"
}

function Get-WorkbenchScrollPattern($window) {
  $nameCondition = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::NameProperty,
    '任务工作台'
  )
  $matches = $window.FindAll(
    [System.Windows.Automation.TreeScope]::Descendants,
    $nameCondition
  )
  $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
  foreach ($match in $matches) {
    $element = $match
    while ($element) {
      $scroll = $null
      if ($element.TryGetCurrentPattern(
          [System.Windows.Automation.ScrollPattern]::Pattern,
          [ref]$scroll
        ) -and $scroll.Current.VerticallyScrollable) {
        return $scroll
      }
      $element = $walker.GetParent($element)
    }
  }
  return $null
}

function Scroll-WorkbenchToBottom($window) {
  $scroll = Get-WorkbenchScrollPattern $window
  if ($null -ne $scroll) {
    $scroll.SetScrollPercent(-1.0, 100.0)
    Start-Sleep -Milliseconds 250
  }
}

function Test-ElementVisibleInWindow($window, $element) {
  try {
    if ($element.Current.IsOffscreen) { return $false }
    $bounds = $element.Current.BoundingRectangle
    if ($bounds.IsEmpty -or $bounds.Width -le 0 -or $bounds.Height -le 0) { return $false }
    $client = New-Object ProbeWindow+Rect
    if (-not [ProbeWindow]::GetClientScreenRect(
        [IntPtr] $window.Current.NativeWindowHandle,
        [ref] $client
      )) {
      return $false
    }
    if ($bounds.Left -lt $client.Left -or $bounds.Right -gt $client.Right -or
        $bounds.Top -lt $client.Top -or $bounds.Bottom -gt $client.Bottom) {
      return $false
    }
    $point = New-Object System.Windows.Point
    if (-not $element.TryGetClickablePoint([ref] $point)) { return $false }
    if ($point.X -lt $client.Left -or $point.X -gt $client.Right -or
        $point.Y -lt $client.Top -or $point.Y -gt $client.Bottom) {
      return $false
    }
    return $true
  } catch [System.Windows.Automation.ElementNotAvailableException] {
    return $false
  }
}

function Get-VerticalScrollContainer($element) {
  $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
  $current = $element
  try {
    while ($null -ne $current) {
      $scroll = $null
      if ($current.TryGetCurrentPattern(
          [System.Windows.Automation.ScrollPattern]::Pattern,
          [ref] $scroll
        ) -and $scroll.Current.VerticallyScrollable) {
        return [pscustomobject]@{
          Element = $current
          Pattern = $scroll
        }
      }
      $current = $walker.GetParent($current)
    }
  } catch [System.Windows.Automation.ElementNotAvailableException] {
  }
  return $null
}

function Scroll-ControlIntoViewByBounds($window, $control) {
  $container = Get-VerticalScrollContainer $control
  if ($null -eq $container) { return $false }
  try {
    $containerRect = $container.Element.Current.BoundingRectangle
    $targetRect = $control.Current.BoundingRectangle
    if ($containerRect.IsEmpty -or $targetRect.IsEmpty) { return $false }
    $client = New-Object ProbeWindow+Rect
    if (-not [ProbeWindow]::GetClientScreenRect(
        [IntPtr] $window.Current.NativeWindowHandle,
        [ref] $client
      )) {
      return $false
    }
    $viewportLeft = [Math]::Max([double] $containerRect.Left, [double] $client.Left)
    $viewportTop = [Math]::Max([double] $containerRect.Top, [double] $client.Top)
    $viewportRight = [Math]::Min([double] $containerRect.Right, [double] $client.Right)
    $viewportBottom = [Math]::Min([double] $containerRect.Bottom, [double] $client.Bottom)
    if ($viewportRight -le $viewportLeft -or $viewportBottom -le $viewportTop) { return $false }
    if ($targetRect.Left -ge $viewportLeft -and $targetRect.Right -le $viewportRight -and
        $targetRect.Top -ge $viewportTop -and $targetRect.Bottom -le $viewportBottom) {
      return $false
    }

    $pattern = $container.Pattern
    $viewportHeight = $viewportBottom - $viewportTop
    $margin = [Math]::Min(24.0, $viewportHeight / 4.0)
    if ($targetRect.Top -lt $viewportTop) {
      $pixelDelta = [double] $targetRect.Top - ($viewportTop + $margin)
    } else {
      $pixelDelta = [double] $targetRect.Bottom - ($viewportBottom - $margin)
    }
    $currentPercent = [double] $pattern.Current.VerticalScrollPercent
    $viewPercent = [double] $pattern.Current.VerticalViewSize
    if ($currentPercent -ge 0.0 -and $currentPercent -le 100.0 -and
        $viewPercent -gt 0.0 -and $viewPercent -lt 100.0) {
      $scrollableHeight = $viewportHeight * (100.0 - $viewPercent) / $viewPercent
      if ($scrollableHeight -gt 1.0) {
        $nextPercent = $currentPercent + ($pixelDelta / $scrollableHeight) * 100.0
        $nextPercent = [Math]::Max(0.0, [Math]::Min(100.0, $nextPercent))
        if ([Math]::Abs($nextPercent - $currentPercent) -ge 0.25) {
          $pattern.SetScrollPercent(-1.0, $nextPercent)
          return $true
        }
      }
    }
    if ($pixelDelta -lt 0.0) {
      $pattern.ScrollVertical([System.Windows.Automation.ScrollAmount]::LargeDecrement)
    } else {
      $pattern.ScrollVertical([System.Windows.Automation.ScrollAmount]::LargeIncrement)
    }
    return $true
  } catch [System.Windows.Automation.ElementNotAvailableException] {
    return $false
  }
}

function Ensure-ComboBoxVisible($window, $combo, [string] $nameContains) {
  $deadline = (Get-Date).AddSeconds(5)
  do {
    try {
      if (Test-ElementVisibleInWindow $window $combo) { return $combo }
      $scrollItem = $null
      if ($combo.TryGetCurrentPattern(
          [System.Windows.Automation.ScrollItemPattern]::Pattern,
          [ref] $scrollItem
        )) {
        $scrollItem.ScrollIntoView()
      }
      Start-Sleep -Milliseconds 150
      if (Test-ElementVisibleInWindow $window $combo) { return $combo }
      if (Scroll-ControlIntoViewByBounds $window $combo) {
        Start-Sleep -Milliseconds 150
        if (Test-ElementVisibleInWindow $window $combo) { return $combo }
      }
    } catch [System.Windows.Automation.ElementNotAvailableException] {
    }
    try {
      $combo = Find-ComboBox $window $nameContains 1
    } catch {
    }
    Start-Sleep -Milliseconds 100
  } while ((Get-Date) -lt $deadline)
  throw "Combo box '$nameContains' did not become visible in the AgentTerm client area"
}

function Get-UiaTextPattern($window) {
  $candidates = @($window)
  $documentType = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
    [System.Windows.Automation.ControlType]::Document
  )
  $candidates += @($window.FindAll(
    [System.Windows.Automation.TreeScope]::Descendants,
    $documentType
  ))
  foreach ($candidate in $candidates) {
    $pattern = $null
    if ($candidate.TryGetCurrentPattern(
        [System.Windows.Automation.TextPattern]::Pattern,
        [ref]$pattern
      )) {
      return $pattern
    }
  }
  return $null
}

function Get-UiaDocumentText($window) {
  $pattern = Get-UiaTextPattern $window
  if ($null -eq $pattern) { return $null }
  try {
    $documentText = $pattern.DocumentRange.GetText(-1)
    if ($documentText) { return $documentText }
  } catch [System.Windows.Automation.ElementNotAvailableException] {
  }
  return $null
}

function Get-UiaDocumentTexts($window) {
  $texts = @()
  $candidates = @($window)
  $documentType = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
    [System.Windows.Automation.ControlType]::Document
  )
  $candidates += @($window.FindAll(
    [System.Windows.Automation.TreeScope]::Descendants,
    $documentType
  ))
  foreach ($candidate in $candidates) {
    $pattern = $null
    if ($candidate.TryGetCurrentPattern(
        [System.Windows.Automation.TextPattern]::Pattern,
        [ref]$pattern
      )) {
      try {
        $documentText = $pattern.DocumentRange.GetText(-1)
        if ($documentText -and -not ($texts -contains $documentText)) {
          $texts += $documentText
        }
      } catch [System.Windows.Automation.ElementNotAvailableException] {
      }
    }
  }
  return $texts
}

function Get-WorkbenchTimeoutTextNames($window) {
  try {
    $elements = $window.FindAll(
      [System.Windows.Automation.TreeScope]::Descendants,
      [System.Windows.Automation.Condition]::TrueCondition
    )
    $names = @()
    foreach ($element in $elements) {
      try {
        $name = $element.Current.Name
      } catch [System.Windows.Automation.ElementNotAvailableException] {
        continue
      }
      if ($name -and $name -match '占用|排队|容量|请选择|主任务') {
        $names += $name
      }
    }
    return @($names | Sort-Object -Unique)
  } catch [System.Windows.Automation.ElementNotAvailableException] {
    return @()
  }
}

function Wait-WorkbenchTextContaining($window, [string] $text, [int] $seconds = 30) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $documentText = Get-UiaDocumentText $window
    if ($null -ne $documentText) {
      if ($documentText.Contains($text)) { return }
    } else {
      try {
        Wait-TextContaining $window $text 1
        return
      } catch {
      }
    }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  $names = @(Get-WorkbenchTimeoutTextNames $window)
  Write-Output ("UIA workbench timeout text: expected='{0}'; names={1}" -f $text, ($names -join ' | '))
  Write-Output (Get-LedgerStateDiagnostic)
  throw "UIA text containing '$text' not found"
}

function Wait-ButtonsContaining($window, [string] $text, [int] $count, [int] $seconds = 60) {
  $type = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $buttons = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)
    $matched = @($buttons | Where-Object { $_.Current.Name -and $_.Current.Name.Contains($text) })
    if ($matched.Count -ge $count) { return $matched }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  $names = @($buttons | ForEach-Object { $_.Current.Name } | Where-Object { $_ })
  Write-Host ("UIA button names while looking for {0} containing '{1}': {2}" -f $count, $text, ($names -join ' | '))
  throw "UIA buttons containing '$text' were fewer than $count"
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

function Click-DataButtonOnce($window, [string] $name) {
  $button = Wait-Button $window $name 30
  if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) {
    [void] [ProbeWindow]::SetForegroundWindow($desktop.MainWindowHandle)
    Start-Sleep -Milliseconds 250
  }
  $scroll = $null
  if ($button.TryGetCurrentPattern([System.Windows.Automation.ScrollItemPattern]::Pattern, [ref]$scroll)) {
    $scroll.ScrollIntoView()
  }
  Start-Sleep -Milliseconds 500
  $deadline = (Get-Date).AddSeconds(15)
  do {
    if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) {
      [void] [ProbeWindow]::SetForegroundWindow($desktop.MainWindowHandle)
      Start-Sleep -Milliseconds 200
    }
    $button = Find-Button $window $name $false
    if ($button -and -not $button.Current.IsOffscreen) {
      $point = New-Object System.Windows.Point
      if ($button.TryGetClickablePoint([ref]$point) -and
          [ProbeWindow]::ClickWithinWindow($desktop.MainWindowHandle, [int]$point.X, [int]$point.Y)) {
        Write-Output "Windows data workbench invoked: $name"
        return
      }
    }
    Start-Sleep -Milliseconds 200
  } while ((Get-Date) -lt $deadline)
  throw "Data workbench button could not be clicked after layout settled: $name"
}

function Focus-FormField($window, [string] $name) {
  $field = Find-FormField $window $name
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
    $focusedType = $focused.Current.ControlType
    if ([ProbeWindow]::GetForegroundWindow() -eq $desktop.MainWindowHandle -and
        ($focusedType -eq [System.Windows.Automation.ControlType]::Edit -or
          $focusedType -eq [System.Windows.Automation.ControlType]::Spinner) -and
        $focused.Current.Name.Trim() -eq $name) { return }
    if ((Get-Date) -ge $deadline) {
      throw "Form field did not retain focus: $name. Focused: $($focused.Current.ControlType.ProgrammaticName) $($focused.Current.Name)"
    }
  } while ($true)
}

function Set-FormText($window, [string] $name, [string] $value) {
  $field = Find-FormField $window $name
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
    $focusedType = $focused.Current.ControlType
    if ([ProbeWindow]::GetForegroundWindow() -eq $desktop.MainWindowHandle -and
        ($focusedType -eq [System.Windows.Automation.ControlType]::Edit -or
          $focusedType -eq [System.Windows.Automation.ControlType]::Spinner) -and
        $focused.Current.Name.Trim() -eq $name) { break }
    if ((Get-Date) -ge $deadline) {
      throw "Form field did not retain focus: $name. Focused: $($focused.Current.ControlType.ProgrammaticName) $($focused.Current.Name)"
    }
  } while ($true)
  [System.Windows.Forms.SendKeys]::SendWait('^a')
  if ($value) {
    [System.Windows.Forms.Clipboard]::SetText($value)
    [System.Windows.Forms.SendKeys]::SendWait('^v')
  } else {
    [System.Windows.Forms.SendKeys]::SendWait('{BACKSPACE}')
  }
  $deadline = (Get-Date).AddSeconds(5)
  while ($pattern.Current.Value.Replace("`r`n", "`n") -ne $value.Replace("`r`n", "`n")) {
    if ((Get-Date) -ge $deadline) { throw "Form field did not accept the pasted value: $name" }
    Start-Sleep -Milliseconds 100
  }
  Write-Output "Windows data workbench filled: $name"
}

function Find-FormField($window, [string] $name, [int] $seconds = 20) {
  $controlTypes = @(
    [System.Windows.Automation.ControlType]::Edit,
    [System.Windows.Automation.ControlType]::Spinner
  )
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    foreach ($controlType in $controlTypes) {
      $type = New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        $controlType
      )
      $fields = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)
      $field = $fields | Where-Object { $_.Current.IsEnabled -and $_.Current.Name.Trim() -eq $name } | Select-Object -First 1
      if ($field) { return $field }
    }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  $diagnostics = foreach ($controlType in $controlTypes) {
    $type = New-Object System.Windows.Automation.PropertyCondition(
      [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
      $controlType
    )
    $fields = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)
    $fieldNames = ($fields | ForEach-Object { $_.Current.Name }) -join ' | '
    "$($controlType.ProgrammaticName) names: $fieldNames"
  }
  $diagnostic = $diagnostics -join '; '
  Write-Output $diagnostic
  throw "Form field not found: $name. $diagnostic"
}

function Get-FormText($window, [string] $name) {
  $field = Find-FormField $window $name
  $pattern = $null
  if (-not $field.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$pattern)) {
    throw "Form field value is unavailable: $name"
  }
  return $pattern.Current.Value
}

function Find-ComboBox($window, [string] $nameContains, [int] $seconds = 20) {
  $type = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::ComboBox)
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $combos = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)
    foreach ($combo in $combos) {
      if (-not $nameContains -or $combo.Current.Name.Contains($nameContains)) { return $combo }
    }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  Write-Output ('UIA combo names: ' + (($combos | ForEach-Object { $_.Current.Name }) -join ' | '))
  throw "Combo box not found: $nameContains"
}

function Get-ComboBoxSelection($combo) {
  $values = @()
  $valuePattern = $null
  if ($combo.TryGetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern, [ref]$valuePattern)) {
    $value = $valuePattern.Current.Value
    if ($value -and $value.Trim()) { $values += $value }
  }
  $selection = $null
  if ($combo.TryGetCurrentPattern([System.Windows.Automation.SelectionPattern]::Pattern, [ref]$selection)) {
    $selected = @($selection.Current.GetSelection())
    if ($selected.Count -gt 0) {
      $values += ($selected | ForEach-Object { $_.Current.Name })
    }
  }
  $itemType = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::ListItem)
  $items = $combo.FindAll([System.Windows.Automation.TreeScope]::Descendants, $itemType)
  foreach ($item in $items) {
    $itemSelection = $null
    if ($item.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$itemSelection) -and
        $itemSelection.Current.IsSelected) { $values += $item.Current.Name }
  }
  return (($values | Where-Object { $_ }) -join ',')
}

function Test-ComboBoxSelection($selection, [string] $expected, [bool] $exact) {
  if (-not $exact) { return $selection.Contains($expected) }
  return (@($selection -split ',' | Where-Object { $_.Trim() -eq $expected }).Count -gt 0)
}

function Select-ComboBoxOption($window, [string] $nameContains, [string] $expectedContains, [int] $optionIndex = 1, [bool] $exact = $false) {
  $combo = Find-ComboBox $window $nameContains
  if (Test-ComboBoxSelection (Get-ComboBoxSelection $combo) $expectedContains $exact) { return }
  if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) {
    [void] [ProbeWindow]::SetForegroundWindow($desktop.MainWindowHandle)
    Start-Sleep -Milliseconds 250
  }
  $combo = Ensure-ComboBoxVisible $window $combo $nameContains
  $opened = $false
  $point = New-Object System.Windows.Point
  if ($combo.TryGetClickablePoint([ref]$point) -and
      [ProbeWindow]::ClickWithinWindow($desktop.MainWindowHandle, [int]$point.X, [int]$point.Y)) {
    $opened = $true
  } else {
    $expand = $null
    if ($combo.TryGetCurrentPattern([System.Windows.Automation.ExpandCollapsePattern]::Pattern, [ref]$expand)) {
      try {
        $expand.Expand()
        $opened = $true
      } catch {
      }
    }
  }
  if ($opened) {
    Start-Sleep -Milliseconds 300
    $itemType = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::ListItem)
    $candidates = @($combo.FindAll([System.Windows.Automation.TreeScope]::Descendants, $itemType))
    if ($candidates.Count -eq 0) {
      $candidates = @($window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $itemType))
    }
    $option = $candidates | Where-Object {
      if ($exact) { $_.Current.Name -eq $expectedContains }
      else { $_.Current.Name.Contains($expectedContains) }
    } | Select-Object -First 1
    if (-not $option) {
      throw "Combo box '$nameContains' was opened but option '$expectedContains' was not found"
    }
    $selection = $null
    if (-not $option.TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$selection)) {
      throw "Combo box option '$expectedContains' does not support SelectionItemPattern"
    }
    $selection.Select()
    $deadline = (Get-Date).AddSeconds(10)
    do {
      $combo = Find-ComboBox $window $nameContains
      $selected = Get-ComboBoxSelection $combo
      if (Test-ComboBoxSelection $selected $expectedContains $exact) { return }
      Start-Sleep -Milliseconds 200
    } while ((Get-Date) -lt $deadline)
    throw "Combo box '$nameContains' opened and selected '$expectedContains' but readback was '$selected'"
  }

  Start-Sleep -Milliseconds 300
  $combo = Ensure-ComboBoxVisible $window $combo $nameContains
  [void] [ProbeWindow]::SetForegroundWindow($desktop.MainWindowHandle)
  $combo.SetFocus()
  [System.Windows.Forms.SendKeys]::SendWait('{HOME}')
  for ($index = 0; $index -lt $optionIndex; $index++) {
    [System.Windows.Forms.SendKeys]::SendWait('{DOWN}')
  }
  [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
  $deadline = (Get-Date).AddSeconds(10)
  do {
    $combo = Find-ComboBox $window $nameContains
    if (Test-ComboBoxSelection (Get-ComboBoxSelection $combo) $expectedContains $exact) { return }
    Start-Sleep -Milliseconds 200
  } while ((Get-Date) -lt $deadline)
  throw "Combo box '$nameContains' did not select '$expectedContains'. Current: '$(Get-ComboBoxSelection $combo)'"
}

function Select-ProjectByKeyboard($window, [string] $expected, [int] $optionIndex) {
  $combo = Find-ComboBox $window '所属项目'
  if (Test-ComboBoxSelection (Get-ComboBoxSelection $combo) $expected $true) { return }
  [void] [ProbeWindow]::SetForegroundWindow($desktop.MainWindowHandle)
  Start-Sleep -Milliseconds 250
  Focus-FormField $window '任务目标'
  [System.Windows.Forms.SendKeys]::SendWait('+{TAB}')
  Start-Sleep -Milliseconds 200
  [System.Windows.Forms.SendKeys]::SendWait('+{TAB}')
  Start-Sleep -Milliseconds 300
  $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
  if ($focused.Current.ControlType -ne [System.Windows.Automation.ControlType]::ComboBox -or
      -not $focused.Current.Name.Contains('所属项目')) {
    throw "Project selector did not retain keyboard focus. Focused: $($focused.Current.ControlType.ProgrammaticName) $($focused.Current.Name)"
  }
  [System.Windows.Forms.SendKeys]::SendWait('{HOME}')
  for ($index = 0; $index -lt $optionIndex; $index++) {
    Start-Sleep -Milliseconds 150
    [System.Windows.Forms.SendKeys]::SendWait('{DOWN}')
  }
  Start-Sleep -Milliseconds 150
  [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
  $deadline = (Get-Date).AddSeconds(10)
  do {
    $combo = Find-ComboBox $window '所属项目'
    if (Test-ComboBoxSelection (Get-ComboBoxSelection $combo) $expected $true) { return }
    Start-Sleep -Milliseconds 200
  } while ((Get-Date) -lt $deadline)
  throw "Project selector did not select '$expected'. Current: '$(Get-ComboBoxSelection $combo)'"
}

function Assert-ComboBoxSelection($window, [string] $nameContains, [string] $expectedContains, [bool] $enabled, [bool] $exact = $false) {
  $combo = Find-ComboBox $window $nameContains
  if ($combo.Current.IsEnabled -ne $enabled) {
    throw "Combo box '$nameContains' enabled state was $($combo.Current.IsEnabled), expected $enabled"
  }
  $selected = Get-ComboBoxSelection $combo
  if (-not (Test-ComboBoxSelection $selected $expectedContains $exact)) {
    throw "Combo box '$nameContains' selected '$selected', expected '$expectedContains'"
  }
}

function Set-ConfirmationCheckbox($window) {
  $type = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::CheckBox)
  $deadline = (Get-Date).AddSeconds(20)
  do {
    $boxes = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)
    $box = $boxes | Where-Object { $_.Current.Name.Contains('我已确认负责人') } | Select-Object -First 1
    if ($box) { break }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  if (-not $box) { throw 'Source plan confirmation checkbox was not found' }
  $toggle = $null
  if (-not $box.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$toggle)) {
    throw 'Source plan confirmation checkbox state was unavailable'
  }
  if ($toggle.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::On) { return }
  $scroll = $null
  if ($box.TryGetCurrentPattern([System.Windows.Automation.ScrollItemPattern]::Pattern, [ref]$scroll)) {
    $scroll.ScrollIntoView()
  }
  $point = New-Object System.Windows.Point
  if (-not $box.TryGetClickablePoint([ref]$point) -or
      -not [ProbeWindow]::ClickWithinWindow($desktop.MainWindowHandle, [int]$point.X, [int]$point.Y)) {
    throw 'Cannot click the source plan confirmation checkbox'
  }
  $deadline = (Get-Date).AddSeconds(10)
  do {
    if ($toggle.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::On) { return }
    Start-Sleep -Milliseconds 100
  } while ((Get-Date) -lt $deadline)
  throw 'Source plan confirmation checkbox did not become checked'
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

function Open-ArtifactPreview($window, [string] $name) {
  $condition = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $name)
  $deadline = (Get-Date).AddSeconds(20)
  do {
    $labels = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)
    foreach ($candidate in $labels) {
      $row = $candidate
      $walker = [System.Windows.Automation.TreeWalker]::ControlViewWalker
      while ($row -and $row.Current.ControlType -ne [System.Windows.Automation.ControlType]::ListItem) {
        $row = $walker.GetParent($row)
      }
      if ($row) {
        Invoke-DataButton $row '查看内容'
        return
      }
    }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  throw "Artifact row not found: $name"
}

function Set-ReportEvidenceCheckboxes($window) {
  $type = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::CheckBox)
  $deadline = (Get-Date).AddSeconds(20)
  do {
    $boxes = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)
    $evidenceBoxes = @($boxes | Where-Object { $_.Current.Name -match '只读数据查询证据 JSON|agentterm-readonly-query-[0-9a-f]{64}\.json' })
    if ($evidenceBoxes.Count -eq 2) { break }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  if ($evidenceBoxes.Count -ne 2) {
    Write-Output ('UIA report checkbox names: ' + (($boxes | ForEach-Object { $_.Current.Name }) -join ' | '))
    throw "Expected two query evidence checkboxes, found $($evidenceBoxes.Count)"
  }
  foreach ($box in $evidenceBoxes) {
    $toggle = $null
    if (-not $box.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$toggle)) {
      throw 'Query evidence checkbox state was unavailable'
    }
    if ($toggle.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::On) { continue }
    $clickDeadline = (Get-Date).AddSeconds(10)
    do {
      $scroll = $null
      if ($box.TryGetCurrentPattern([System.Windows.Automation.ScrollItemPattern]::Pattern, [ref]$scroll)) {
        $scroll.ScrollIntoView()
      }
      if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) {
        [void] [ProbeWindow]::SetForegroundWindow($desktop.MainWindowHandle)
      }
      Start-Sleep -Milliseconds 150
      $point = New-Object System.Windows.Point
      if ($box.TryGetClickablePoint([ref]$point) -and
          [ProbeWindow]::ClickWithinWindow($desktop.MainWindowHandle, [int]$point.X, [int]$point.Y)) {
        break
      }
      if ((Get-Date) -ge $clickDeadline) {
        throw 'Cannot click a query evidence checkbox for the diagnostic report'
      }
    } while ($true)
    $boxDeadline = (Get-Date).AddSeconds(10)
    while ($toggle.Current.ToggleState -ne [System.Windows.Automation.ToggleState]::On) {
      if ((Get-Date) -ge $boxDeadline) { throw 'Query evidence checkbox did not become checked' }
      Start-Sleep -Milliseconds 100
    }
  }
}

function Ensure-ReportFormOpen($window) {
  try {
    [void] (Find-FormField $window '人工排查结论' 1)
    return
  } catch {
    # The form may be collapsed after the task document changes.
  }
  Invoke-DataButton $window '生成排障报告'
  [void] (Find-FormField $window '人工排查结论' 20)
}

function Read-LedgerLines {
  param(
    [string] $LedgerPath,
    [int] $Tail = 0
  )
  $maxAttempts = 20
  for ($attempt = 1; $attempt -le $maxAttempts; $attempt++) {
    try {
      if ($Tail -gt 0) {
        return @(Get-Content -LiteralPath $LedgerPath -Tail $Tail -ErrorAction Stop)
      }
      return @(Get-Content -LiteralPath $LedgerPath -ErrorAction Stop)
    } catch [System.IO.IOException] {
      if ($attempt -eq $maxAttempts) { throw }
      Start-Sleep -Milliseconds 50
    }
  }
}

function Get-LedgerTailField {
  param(
    [string] $LedgerPath,
    [int] $Index
  )
  $tail = [string] (Read-LedgerLines -LedgerPath $LedgerPath -Tail 1)
  $fields = $tail -split "`t"
  if ($fields.Count -le $Index) {
    throw "Task ledger tail did not have field index $Index"
  }
  return $fields[$Index]
}

function Get-LedgerCapacity($LedgerPath) {
  $lines = @(Read-LedgerLines -LedgerPath $LedgerPath)
  if ($lines.Count -le 1) { return 1 }
  $fields = ([string] $lines[-1]) -split "`t"
  if ($fields.Count -gt 3 -and $fields[0] -eq 'v3') {
    return [int] $fields[3]
  }
  return 1
}

function Get-LedgerStateDiagnostic([string] $LedgerPath = '') {
  try {
    if ([string]::IsNullOrEmpty($LedgerPath)) {
      if ([string]::IsNullOrEmpty($data)) {
        return 'ledger=unavailable error=dataDirectoryUnavailable'
      }
      $LedgerPath = Join-Path $data 'agentterm-main-task-ledger.log'
    }
    if (-not (Test-Path -LiteralPath $LedgerPath -PathType Leaf)) {
      return 'ledger=unavailable error=fileMissing'
    }
    $lines = @(Read-LedgerLines -LedgerPath $LedgerPath)
    if ($lines.Count -le 1) {
      return 'ledger=unavailable error=recordMissing'
    }
    $fields = ([string] $lines[-1]) -split "`t"
    if ($fields[0] -eq 'v3') {
      if ($fields.Count -ne 7) {
        return "ledger=v3 malformedFields=$($fields.Count)"
      }
      $revision = [long] $fields[1]
      $capacity = [int] $fields[3]
      $activeCount = 0
      if (-not [string]::IsNullOrEmpty($fields[4])) {
        $activeCount = @($fields[4] -split ',').Count
      }
      $queueCount = 0
      if (-not [string]::IsNullOrEmpty($fields[5])) {
        $queueCount = @($fields[5] -split ',').Count
      }
      return "ledger=v3 active=$activeCount queue=$queueCount capacity=$capacity revision=$revision"
    }
    if ($fields.Count -ge 3 -and $fields[0] -match '^\d+$') {
      $revision = [long] $fields[0]
      $activeCount = if ($fields[2] -eq 'idle') { 0 } else { 1 }
      $queueCount = 0
      if ($fields.Count -ge 8 -and -not [string]::IsNullOrEmpty($fields[6])) {
        $queueCount = @($fields[6] -split ',').Count
      }
      return "ledger=legacy active=$activeCount queue=$queueCount capacity=1 revision=$revision"
    }
    return "ledger=unavailable error=unexpectedVersion($($fields[0]))"
  } catch {
    return "ledger=unavailable error=$($_.Exception.GetType().Name)"
  }
}

function ConvertFrom-LedgerField([string] $Value) {
  $bytes = New-Object byte[] ($Value.Length / 2)
  for ($index = 0; $index -lt $bytes.Length; $index++) {
    $bytes[$index] = [Convert]::ToByte($Value.Substring($index * 2, 2), 16)
  }
  return [System.Text.Encoding]::UTF8.GetString($bytes)
}

function Get-ActiveSlots($LedgerPath) {
  $lines = @(Read-LedgerLines -LedgerPath $LedgerPath)
  if ($lines.Count -le 1) { return @() }
  $fields = ([string] $lines[-1]) -split "`t"
  if ($fields.Count -ne 7 -or $fields[0] -ne 'v3' -or [string]::IsNullOrEmpty($fields[4])) {
    return @()
  }
  $slots = @()
  foreach ($rawSlot in ($fields[4] -split ',')) {
    if ([string]::IsNullOrEmpty($rawSlot)) { continue }
    $parts = $rawSlot -split '\.'
    if ($parts.Count -ne 5) {
      throw "Active task ledger slot had unexpected shape: $rawSlot"
    }
    $slots += [pscustomobject]@{
      Phase = $parts[0]
      TaskId = ConvertFrom-LedgerField $parts[1]
      ProjectId = ConvertFrom-LedgerField $parts[2]
      OwnerId = ConvertFrom-LedgerField $parts[3]
      Generation = [long] $parts[4]
    }
  }
  return $slots
}

function Normalize-ProjectPath([string] $Path) {
  return $Path.Replace('\\?\', '')
}

function Get-ActiveTaskIdForProject($LedgerPath, [string] $ProjectPath, [int] $Seconds = 10) {
  $expected = Normalize-ProjectPath (Resolve-Path -LiteralPath $ProjectPath).Path
  $deadline = (Get-Date).AddSeconds($Seconds)
  do {
    $found = @(Get-ActiveSlots $LedgerPath | Where-Object {
      [string]::Equals(
        (Normalize-ProjectPath $_.ProjectId),
        $expected,
        [System.StringComparison]::OrdinalIgnoreCase
      )
    })
    if ($found.Count -gt 0) { return $found[0].TaskId }
    Start-Sleep -Milliseconds 200
  } while ((Get-Date) -lt $deadline)
  throw "No active task was found for project: $ProjectPath"
}

function Get-ActiveSlotButtons($window, [string] $TaskId) {
  $prefix = "$TaskId · "
  $matchedButtons = @()
  $type = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
    [System.Windows.Automation.ControlType]::Button
  )
  $buttons = $window.FindAll(
    [System.Windows.Automation.TreeScope]::Descendants,
    $type
  )
  foreach ($button in $buttons) {
    try {
      $name = [string] $button.Current.Name
      if ($name -eq $TaskId -or
          $name.StartsWith(
            $prefix,
            [System.StringComparison]::Ordinal
          )) {
        $matchedButtons += $button
      }
    } catch [System.Windows.Automation.ElementNotAvailableException] {
    }
  }
  return $matchedButtons
}

function Find-ActiveSlotButton($window, [string] $TaskId) {
  $buttons = @(Get-ActiveSlotButtons $window $TaskId)
  if ($buttons.Count -eq 0) { return $null }
  return $buttons[0]
}

function Get-ActiveSlotToggleState($button) {
  if ($null -eq $button) { return $null }
  $toggle = $null
  if ($button.TryGetCurrentPattern(
      [System.Windows.Automation.TogglePattern]::Pattern,
      [ref]$toggle
    )) {
    try {
      return $toggle.Current.ToggleState
    } catch [System.Windows.Automation.ElementNotAvailableException] {
    }
  }
  return $null
}

function Test-ActiveTaskConfirmed($window, [string] $Goal) {
  $activeTaskPattern = (
    '(?m)^[ \t]*当前任务[ \t]*\r?\n[ \t]*' +
    [System.Text.RegularExpressions.Regex]::Escape($Goal) +
    '[ \t]*(?=\r?\n|$)'
  )
  foreach ($documentText in @(Get-UiaDocumentTexts $window)) {
    if ($documentText -and
        [System.Text.RegularExpressions.Regex]::IsMatch(
          $documentText,
          $activeTaskPattern
        )) {
      return $true
    }
  }
  return $false
}

function Get-ActiveSlotButtonDiagnostic($window, [string] $TaskId) {
  try {
    $buttons = @(Get-ActiveSlotButtons $window $TaskId)
  } catch {
    return "UIA enum error: $($_.Exception.Message)"
  }
  if ($buttons.Count -eq 0) {
    return 'button=<not found in UIA tree>'
  }
  $states = @()
  foreach ($button in $buttons) {
    try {
      $name = [string] $button.Current.Name
      $enabled = [string] $button.Current.IsEnabled
      $offscreen = [string] $button.Current.IsOffscreen
      $toggleState = Get-ActiveSlotToggleState $button
      $toggle = if ($null -eq $toggleState) {
        '<unsupported>'
      } else {
        $toggleState.ToString()
      }
      $states += (
        "name='$name' enabled=$enabled toggle=$toggle offscreen=$offscreen"
      )
    } catch {
      $states += 'element=<unavailable>'
    }
  }
  return ($states -join '; ')
}

function Get-ActiveSlotScrollDiagnostic($window) {
  try {
    $scroll = Get-WorkbenchScrollPattern $window
  } catch {
    return "lookup error: $($_.Exception.Message)"
  }
  if ($null -eq $scroll) {
    return 'found=false'
  }
  try {
    $percent = $scroll.Current.VerticalScrollPercent
    $vertical = $scroll.Current.VerticallyScrollable
    $percentText = $percent.ToString(
      'F2',
      [System.Globalization.CultureInfo]::InvariantCulture
    )
    return "found=true verticallyScrollable=$vertical verticalScrollPercent=$percentText"
  } catch {
    return 'found=true verticalScrollPercent=<unavailable>'
  }
}

function Format-ActiveSlotRect($Rect) {
  if ($null -eq $Rect) { return '<unavailable>' }
  try {
    return (@(
      "left=$($Rect.Left)",
      "top=$($Rect.Top)",
      "right=$($Rect.Right)",
      "bottom=$($Rect.Bottom)"
    ) -join ' ')
  } catch {
    return '<unavailable>'
  }
}

function Get-ActiveSlotClickDiagnostic($window, [string] $TaskId, $ClickPoint, $ButtonRect, $ClientRect, $ScreenRect, [string] $ClickResult, [bool] $ClickSent) {
  $pointText = '<unavailable>'
  if ($null -ne $ClickPoint) {
    $pointText = "x=$($ClickPoint.X) y=$($ClickPoint.Y)"
  }
  $foreground = [ProbeWindow]::GetForegroundWindow()
  $expected = $desktop.MainWindowHandle
  $buttonText = Get-ActiveSlotButtonDiagnostic $window $TaskId
  return (@(
    "point=$pointText",
    "buttonRect=$(Format-ActiveSlotRect $ButtonRect)",
    "clientRect=$(Format-ActiveSlotRect $ClientRect)",
    "screenRect=$(Format-ActiveSlotRect $ScreenRect)",
    "foreground=$($foreground.ToInt64())",
    "expectedForeground=$($expected.ToInt64())",
    "clickSent=$ClickSent",
    "result=$ClickResult",
    "button=[$buttonText]"
  ) -join '; ')
}

function Get-ActiveTaskTextSummary($window) {
  $texts = @(Get-UiaDocumentTexts $window)
  $snippets = @()
  foreach ($documentText in $texts) {
    if (-not $documentText) { continue }
    $found = [System.Text.RegularExpressions.Regex]::Matches(
      $documentText,
      '当前任务[\s\S]{0,220}'
    )
    foreach ($match in $found) {
      $snippet = ($match.Value -replace '\s+', ' ').Trim()
      if ($snippet) {
        if ($snippet.Length -gt 240) {
          $snippet = $snippet.Substring(0, 240)
        }
        $snippets += $snippet
      }
    }
  }
  $summary = @($snippets | Select-Object -Unique | Select-Object -First 3)
  if ($summary.Count -eq 0) {
    foreach ($documentText in $texts) {
      if ($documentText -and $documentText.Contains('任务工作台')) {
        $excerpt = ($documentText -replace '\s+', ' ').Trim()
        if ($excerpt.Length -gt 240) {
          $excerpt = $excerpt.Substring(0, 240)
        }
        return "no 当前任务 text; workbench excerpt='$excerpt'"
      }
    }
    return 'no 当前任务 text'
  }
  return ($summary -join ' | ')
}

function Select-ActiveSlot($window, [string] $TaskId, [string] $Goal) {
  $deadline = (Get-Date).AddSeconds(60)
  $handle = $desktop.MainWindowHandle
  $scroll = Get-WorkbenchScrollPattern $window
  if ($null -ne $scroll) {
    try {
      $scroll.SetScrollPercent(-1.0, 0.0)
      Start-Sleep -Milliseconds 250
    } catch [System.Windows.Automation.ElementNotAvailableException] {
    } catch [System.InvalidOperationException] {
    }
  }
  $lastHiddenScan = $null
  $lastAction = 'none'
  $clickAt = $null
  $clickPoint = $null
  $buttonRect = $null
  $clientRect = $null
  $screenRect = $null
  $clickResult = 'not attempted'
  do {
    $button = Find-ActiveSlotButton $window $TaskId
    $toggleState = $null
    $enabled = $false
    $offscreen = $true
    if ($null -ne $button) {
      try {
        $enabled = [bool] $button.Current.IsEnabled
        $offscreen = [bool] $button.Current.IsOffscreen
        $toggleState = Get-ActiveSlotToggleState $button
      } catch [System.Windows.Automation.ElementNotAvailableException] {
        $button = $null
      }
    }
    $currentTaskConfirmed = Test-ActiveTaskConfirmed $window $Goal
    if ($currentTaskConfirmed -and
        $null -ne $button -and
        $toggleState -eq [System.Windows.Automation.ToggleState]::On) {
      return
    }
    if ($null -ne $clickAt) {
      if ((Get-Date) -ge $deadline) {
        $lastAction = 'pointer click did not reach Toggle On and exact goal'
        break
      }
      $lastAction = 'pointer click sent; waiting for Toggle On and exact goal'
      Start-Sleep -Milliseconds 250
      continue
    }
    if ($null -eq $button) {
      $lastAction = 'target button absent; waiting for UIA tree'
      if ($null -eq $lastHiddenScan -or
          ((Get-Date) - $lastHiddenScan).TotalMilliseconds -ge 1000) {
        if ($null -eq $scroll) {
          $scroll = Get-WorkbenchScrollPattern $window
        }
        if ($null -ne $scroll) {
          try {
            $before = $scroll.Current.VerticalScrollPercent
            $scroll.Scroll(
              [System.Windows.Automation.ScrollAmount]::NoAmount,
              [System.Windows.Automation.ScrollAmount]::LargeIncrement
            )
            Start-Sleep -Milliseconds 250
            $after = $scroll.Current.VerticalScrollPercent
            if ([Math]::Abs($after - $before) -lt 0.1) {
              $scroll.SetScrollPercent(-1.0, 0.0)
            }
          } catch [System.Windows.Automation.ElementNotAvailableException] {
          } catch [System.InvalidOperationException] {
          }
        }
        $lastHiddenScan = Get-Date
      }
      Start-Sleep -Milliseconds 250
      continue
    }
    if ($toggleState -eq [System.Windows.Automation.ToggleState]::On) {
      $lastAction = 'toggle On; waiting for current task confirmation'
      Start-Sleep -Milliseconds 250
      continue
    }
    if (-not $enabled) {
      $lastAction = 'target button disabled; waiting'
      Start-Sleep -Milliseconds 250
      continue
    }

    if ([ProbeWindow]::GetForegroundWindow() -ne $handle) {
      [void] [ProbeWindow]::SetForegroundWindow($handle)
      Start-Sleep -Milliseconds 250
    }
    if ([ProbeWindow]::GetForegroundWindow() -ne $handle) {
      $clickResult = 'foreground unavailable before pointer click'
      $lastAction = 'waiting for AgentTerm foreground'
      Start-Sleep -Milliseconds 250
      continue
    }

    $button = Find-ActiveSlotButton $window $TaskId
    if ($null -eq $button) {
      $lastAction = 'target button disappeared before pointer click'
      Start-Sleep -Milliseconds 250
      continue
    }
    $visibilityAttempted = $false
    $itemScroll = $null
    if ($button.TryGetCurrentPattern(
        [System.Windows.Automation.ScrollItemPattern]::Pattern,
        [ref]$itemScroll
      )) {
      try {
        $itemScroll.ScrollIntoView()
        $visibilityAttempted = $true
      } catch {
      }
    }
    if (-not $visibilityAttempted) {
      try {
        $button.SetFocus()
        $visibilityAttempted = $true
      } catch {
      }
    }
    if ($visibilityAttempted) {
      Start-Sleep -Milliseconds 200
    }
    $button = Find-ActiveSlotButton $window $TaskId
    if ($null -ne $button) {
      try {
        $offscreen = [bool] $button.Current.IsOffscreen
      } catch [System.Windows.Automation.ElementNotAvailableException] {
        $button = $null
      }
    }
    if ($null -ne $button -and $offscreen) {
      $scroll = Get-WorkbenchScrollPattern $window
      if ($null -ne $scroll) {
        try {
          $scroll.Scroll(
            [System.Windows.Automation.ScrollAmount]::NoAmount,
            [System.Windows.Automation.ScrollAmount]::LargeIncrement
          )
          Start-Sleep -Milliseconds 250
          $button = Find-ActiveSlotButton $window $TaskId
        } catch [System.Windows.Automation.ElementNotAvailableException] {
        } catch [System.InvalidOperationException] {
        }
      }
    }
    if ($null -ne $button) {
      try {
        $offscreen = [bool] $button.Current.IsOffscreen
        $enabled = [bool] $button.Current.IsEnabled
        $toggleState = Get-ActiveSlotToggleState $button
      } catch [System.Windows.Automation.ElementNotAvailableException] {
        $button = $null
      }
    }
    if ($null -eq $button) {
      $clickResult = 'target button disappeared during visibility preparation'
      $lastAction = 'waiting for target button to reappear'
      Start-Sleep -Milliseconds 250
      continue
    }
    if ($offscreen) {
      $clickResult = 'button remained offscreen after visibility attempts'
      $lastAction = 'waiting for visible target button'
      Start-Sleep -Milliseconds 250
      continue
    }
    if (-not $enabled -or
        $toggleState -eq [System.Windows.Automation.ToggleState]::On) {
      Start-Sleep -Milliseconds 250
      continue
    }
    if ([ProbeWindow]::GetForegroundWindow() -ne $handle) {
      $clickResult = 'foreground changed before pointer click'
      $lastAction = 'waiting for AgentTerm foreground'
      Start-Sleep -Milliseconds 250
      continue
    }

    $clickPoint = $null
    $buttonRect = $null
    $clientRect = $null
    $screenRect = $null
    try {
      $buttonRect = $button.Current.BoundingRectangle
    } catch [System.Windows.Automation.ElementNotAvailableException] {
      $clickResult = 'button bounding rectangle became unavailable'
      $lastAction = 'waiting for stable target button geometry'
      Start-Sleep -Milliseconds 250
      continue
    }
    $point = New-Object System.Windows.Point
    if (-not $button.TryGetClickablePoint([ref]$point)) {
      $clickResult = 'button clickable point unavailable'
      $lastAction = 'waiting for clickable target button'
      Start-Sleep -Milliseconds 250
      continue
    }
    $clickX = [int][Math]::Round($point.X)
    $clickY = [int][Math]::Round($point.Y)
    $clickPoint = [pscustomobject]@{ X = $clickX; Y = $clickY }
    $buttonRectValid = (
      $null -ne $buttonRect -and
      -not $buttonRect.IsEmpty -and
      $buttonRect.Width -gt 0 -and
      $buttonRect.Height -gt 0
    )
    if (-not $buttonRectValid -or
        $clickX -le $buttonRect.Left -or
        $clickX -ge $buttonRect.Right -or
        $clickY -le $buttonRect.Top -or
        $clickY -ge $buttonRect.Bottom) {
      $clickResult = 'clickable point was not strictly inside button rectangle'
      $lastAction = 'rejected invalid target button geometry'
      Start-Sleep -Milliseconds 250
      continue
    }
    $clientRect = New-Object ProbeWindow+Rect
    if (-not [ProbeWindow]::GetClientScreenRect($handle, [ref]$clientRect)) {
      $clickResult = 'AgentTerm client rectangle unavailable'
      $lastAction = 'rejected click without verified client rectangle'
      Start-Sleep -Milliseconds 250
      continue
    }
    $screenRect = [ProbeWindow]::GetVirtualScreenRect()
    $clientRectValid = (
      $clickX -gt $clientRect.Left -and
      $clickX -lt $clientRect.Right -and
      $clickY -gt $clientRect.Top -and
      $clickY -lt $clientRect.Bottom
    )
    if (-not $clientRectValid) {
      $clickResult = 'clickable point was not strictly inside AgentTerm client area'
      $lastAction = 'rejected click outside window client area'
      Start-Sleep -Milliseconds 250
      continue
    }
    $screenRectValid = (
      $clickX -gt $screenRect.Left -and
      $clickX -lt $screenRect.Right -and
      $clickY -gt $screenRect.Top -and
      $clickY -lt $screenRect.Bottom
    )
    if (-not $screenRectValid) {
      $clickResult = 'clickable point was not strictly inside virtual screen'
      $lastAction = 'rejected click outside screen bounds'
      Start-Sleep -Milliseconds 250
      continue
    }
    if (-not [ProbeWindow]::ClickWithinWindow($handle, $clickX, $clickY)) {
      $clickResult = 'ClickWithinWindow rejected the validated point'
      $lastAction = 'pointer click hit-test rejected the point'
      Start-Sleep -Milliseconds 250
      continue
    }
    $clickAt = Get-Date
    $deadline = $clickAt.AddSeconds(20)
    $clickResult = "pointer click sent at ($clickX,$clickY)"
    $lastAction = 'pointer click sent; waiting for Toggle On and exact goal'
    Start-Sleep -Milliseconds 300
  } while ((Get-Date) -lt $deadline)

  $buttonDiagnostic = Get-ActiveSlotButtonDiagnostic $window $TaskId
  $scrollDiagnostic = Get-ActiveSlotScrollDiagnostic $window
  $textSummary = Get-ActiveTaskTextSummary $window
  $clickDiagnostic = Get-ActiveSlotClickDiagnostic $window $TaskId $clickPoint $buttonRect $clientRect $screenRect $clickResult ($null -ne $clickAt)
  $message = @(
    "Active task slot selection failed: taskId='$TaskId', goal='$Goal'; ",
    "button=[$buttonDiagnostic]; ",
    "click=[$clickDiagnostic]; ",
    "scroll=[$scrollDiagnostic]; ",
    "lastAction=$lastAction; ",
    "currentTask=[$textSummary]"
  ) -join ''
  throw $message
}

function Wait-ActiveSlotPhase($LedgerPath, [string] $TaskId, [string] $Phase, [int] $Seconds = 120) {
  $deadline = (Get-Date).AddSeconds($Seconds)
  do {
    $slot = @(Get-ActiveSlots $LedgerPath | Where-Object { $_.TaskId -eq $TaskId }) | Select-Object -First 1
    if ($slot -and $slot.Phase -eq $Phase) { return }
    Start-Sleep -Milliseconds 200
  } while ((Get-Date) -lt $deadline)
  $last = @(Get-ActiveSlots $LedgerPath | Where-Object { $_.TaskId -eq $TaskId }) | Select-Object -First 1
  $actual = if ($last) { $last.Phase } else { 'missing' }
  throw "Active task '$TaskId' did not reach phase '$Phase'; current phase was '$actual'"
}

function Test-CapacityControl($window, [string] $LedgerPath) {
  $capacityInput = Find-FormField $window '容量（1–64）' 30
  $expectedInitial = Get-LedgerCapacity $LedgerPath
  $initialCapacityText = $capacityInput.GetCurrentPattern(
    [System.Windows.Automation.ValuePattern]::Pattern
  ).Current.Value
  if ([int] $initialCapacityText -ne $expectedInitial) {
    throw 'Capacity input did not match the ledger capacity before change'
  }
  Set-FormText $window '容量（1–64）' '0'
  Invoke-DataButton $window '保存容量'
  Wait-TextContaining $window '容量须为 1 至 64 的整数' 15
  if ((Get-LedgerCapacity $LedgerPath) -ne $expectedInitial) {
    throw 'Capacity 0 changed the task ledger'
  }
  Set-FormText $window '容量（1–64）' '65'
  Invoke-DataButton $window '保存容量'
  Wait-TextContaining $window '容量须为 1 至 64 的整数' 15
  if ((Get-LedgerCapacity $LedgerPath) -ne $expectedInitial) {
    throw 'Capacity 65 changed the task ledger'
  }
  Set-FormText $window '容量（1–64）' '2'
  Invoke-DataButton $window '保存容量'
  Wait-WorkbenchTextContaining $window '主任务容量已设为 2' 30
  $deadline = (Get-Date).AddSeconds(15)
  do {
    $capacity = Get-LedgerCapacity $LedgerPath
    if ($capacity -eq 2) { break }
    Start-Sleep -Milliseconds 200
  } while ((Get-Date) -lt $deadline)
  if ($capacity -ne 2) { throw "Capacity was not persisted as 2: $capacity" }
  Write-Output 'Windows data workbench set main-task capacity to 2 without project or session dependency'
}

function Test-DataWorkbench($window) {
  $cliLauncher = if ($CliTool -eq 'codex') { 'Codex' } else { 'Claude Code' }
  $ledgerPath = Join-Path $data 'agentterm-main-task-ledger.log'
  Invoke-Button (Wait-Button $window $cliLauncher 45 $true)
  [void] (Wait-SessionTabs $window 1)
  Write-Output "Windows team acceptance launched official $cliLauncher session"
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
  Test-CapacityControl $window $ledgerPath
  Select-ProjectByKeyboard $window 'project' 1
  Set-FormText $window '任务目标' 'Verify manual read-only task plan'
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
  Write-Output 'Windows existing manual task plan entry reserved through its normal UI'
  Invoke-DataButton $window '取消这项任务'
  [void] (Wait-Button $window '确认取消任务' 20)
  Invoke-DataButton $window '确认取消任务'
  Wait-Text $window '任务已取消，计划和文件记录已保留。' 30
  [void] (Wait-Button $window '保存任务计划' 30)
  Write-Output 'Windows existing manual task plan cancelled before Teambition intake'

  $openBoard = Find-Button $window '打开看板' $false
  if ($openBoard) { Invoke-DataButton $window '打开看板' }
  Invoke-DataButton $window '导入外部任务'
  Select-ComboBoxOption $window '本地项目' 'project' 1 $true
  Set-FormText $window 'Teambition 项目 ID' 'tbProject01'
  Invoke-DataButton $window '查询未完成任务'
  Wait-TextContaining $window 'AgentTerm Teambition Fixture' 30
  Select-ComboBoxOption $window '来源任务' 'AT-TEAMBITION-SOURCE-TITLE' 1
  Wait-TextContaining $window 'AT-TEAMBITION-SOURCE-NOTE' 20
  Invoke-DataButton $window '导入所选任务'
  Wait-Text $window '外部任务已导入，可在工作流中确认派发。' 30
  Invoke-DataButton $window '进入工作台排障计划'
  Wait-Text $window '确认本地排障计划' 30
  Wait-TextContaining $window 'tbOrg01/tbProject01/tbTask01' 20
  Wait-TextContaining $window 'AT-TEAMBITION-SOURCE-TITLE' 20
  Wait-TextContaining $window 'AT-TEAMBITION-SOURCE-NOTE' 20
  Assert-ComboBoxSelection $window '所属项目' 'project' $false $true
  if ((Get-FormText $window '本地任务目标（可修改）') -ne 'AT-TEAMBITION-SOURCE-TITLE') {
    throw 'Source plan did not prefill the local goal from the source title'
  }
  if ((Get-FormText $window '负责人') -ne '主 Agent') {
    throw 'Source plan did not default the owner to 主 Agent'
  }
  if ((Get-FormText $window '交付目录') -ne '.') {
    throw 'Source plan did not default the output directory to the project root'
  }
  Set-FormText $window '本地任务目标（可修改）' 'Verify Teambition read-only query evidence'
  Set-FormText $window '工作范围' 'Constant expression through isolated local gateway'
  if ((Get-FormText $window '本地任务目标（可修改）') -match 'AT-TEAMBITION-SOURCE-NOTE' -or
      (Get-FormText $window '工作范围') -match 'AT-TEAMBITION-SOURCE-NOTE') {
    throw 'Source note was copied into the local plan fields'
  }
  $ledgerSize = (Get-Item -LiteralPath $ledgerPath).Length
  if ((Get-Item -LiteralPath $ledgerPath).Length -ne $ledgerSize) {
    throw 'Source plan wrote to the task ledger before manual confirmation'
  }
  Set-ConfirmationCheckbox $window
  [void] (Wait-Button $window '确认并预留排障计划' 20)
  if ((Get-Item -LiteralPath $ledgerPath).Length -ne $ledgerSize) {
    throw 'Ticking confirmation wrote to the task ledger before submit'
  }
  Invoke-DataButton $window '确认并预留排障计划'
  Wait-Text $window '已按来源任务预留本地排障计划；尚未派发、未写回看板。' 45
  [void] (Wait-Button $window '生成只读排障草稿' 30)
  Invoke-Button (Wait-Button $window '刷新状态' 30)
  Start-Sleep -Milliseconds 500
  Click-DataButtonOnce $window '关联当前会话'
  Wait-TextContaining $window '当前 CLI 会话已关联到任务记录。' 20
  Wait-TextContaining $window '已关联 CLI 会话' 20
  $sourceTaskId = Get-ActiveTaskIdForProject $ledgerPath (Join-Path $data 'project')
  Write-Output 'Windows Teambition source was imported, reviewed, explicitly confirmed, and reserved as one local task'

  Invoke-DataButton $window '安排新任务'
  [void] (Wait-Button $window '保存任务计划' 30)
  Select-ProjectByKeyboard $window 'project-two' 2
  Set-FormText $window '任务目标' 'Verify second project active task'
  Set-FormText $window '工作范围' 'Second project independent reserved work'
  Invoke-DataButton $window '保存任务计划'
  $secondTaskId = Get-ActiveTaskIdForProject $ledgerPath (Join-Path $data 'project-two')
  Invoke-Button (Wait-Button $window '刷新状态' 30)
  Wait-WorkbenchTextContaining $window '当前 2/2 占用 · 0 项排队' 30
  Write-Output 'Windows data workbench occupied two main slots for two different projects'

  Set-FormText $window '容量（1–64）' '1'
  Invoke-DataButton $window '保存容量'
  Wait-WorkbenchTextContaining $window '新容量低于当前活动主任务数' 20
  if ((Get-LedgerCapacity $ledgerPath) -ne 2) {
    throw 'Capacity below active count changed the task ledger'
  }

  Invoke-DataButton $window '加入排队'
  [void] (Wait-Button $window '保存任务计划' 30)
  Select-ProjectByKeyboard $window 'project' 1
  Set-FormText $window '任务目标' 'Verify FIFO queued task one'
  Set-FormText $window '工作范围' 'Queued behind two active slots'
  Invoke-DataButton $window '保存任务计划'
  Wait-WorkbenchTextContaining $window '当前 2/2 占用 · 1 项排队' 30
  Invoke-DataButton $window '加入排队'
  [void] (Wait-Button $window '保存任务计划' 30)
  Select-ProjectByKeyboard $window 'project' 1
  Set-FormText $window '任务目标' 'Verify FIFO queued task two'
  Set-FormText $window '工作范围' 'Second queued FIFO task'
  Invoke-DataButton $window '保存任务计划'
  Wait-WorkbenchTextContaining $window '当前 2/2 占用 · 2 项排队' 30
  Write-Output 'Windows data workbench retained two queued tasks in FIFO order while both slots were occupied'

  Set-FormText $window '容量（1–64）' '3'
  Invoke-DataButton $window '保存容量'
  Wait-WorkbenchTextContaining $window '主任务容量已设为 3，当前 2 项运行、2 项排队。' 30
  Wait-WorkbenchTextContaining $window '当前 2/3 占用 · 2 项排队' 20
  Set-FormText $window '容量（1–64）' '2'
  Invoke-DataButton $window '保存容量'
  Wait-WorkbenchTextContaining $window '主任务容量已设为 2，当前 2 项运行、2 项排队。' 30
  Wait-WorkbenchTextContaining $window '当前 2/2 占用 · 2 项排队' 20
  Write-Output 'Windows data workbench increasing capacity did not auto-promote the FIFO queue'

  Invoke-DataButton $window '会话：会话与 Worktree'
  [void] (Wait-SessionTabs $window 1)
  Invoke-Button (Wait-Button $window 'project-two' 30)
  Wait-TextContaining $window '在 project-two 中打开 Agent' 20
  Click-DataButtonOnce $window ("{0} 打开原生 CLI" -f $cliLauncher)
  [void] (Wait-SessionTabs $window 2)
  [void] (Wait-SelectedSessionTab $window 1 2)
  Invoke-DataButton $window '看板：多 Worktree 看板'
  Wait-Text $window '任务工作台' 30
  Select-ActiveSlot $window $secondTaskId 'Verify second project active task'
  Click-DataButtonOnce $window '关联当前会话'
  Wait-TextContaining $window '当前 CLI 会话已关联到任务记录。' 20
  Wait-TextContaining $window '已关联 CLI 会话' 20
  Click-DataButtonOnce $window '自动拆解并派发'
  Wait-TextContaining $window '自动拆解请求已提交，仅表示已受理' 30
  [void] (Wait-ButtonsContaining $window '派发中' 1 30)
  Write-Output 'Windows second project task was dispatched through its own CLI session'

  Invoke-DataButton $window '会话：会话与 Worktree'
  $sessionTabs = @(Wait-SessionTabs $window 2)
  Select-SessionTab $sessionTabs[0]
  [void] (Wait-SelectedSessionTab $window 0 2)
  Invoke-DataButton $window '看板：多 Worktree 看板'
  Wait-Text $window '任务工作台' 30
  Select-ActiveSlot $window $sourceTaskId 'Verify Teambition read-only query evidence'
  Wait-WorkbenchTextContaining $window '当前 2/2 占用 · 2 项排队' 20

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
  Wait-Text $window '建模设计、字段、调度和 SQL 草稿已生成并登记为任务产物。' 45
  $deadline = (Get-Date).AddSeconds(45)
  while (-not (Get-ChildItem -LiteralPath (Join-Path $data 'project') -Filter 'agentterm-model-*-design.md' -File)) {
    if ((Get-Date) -ge $deadline) { throw 'Modeling delivery did not produce a design artifact' }
    Start-Sleep -Milliseconds 250
  }

  $ledgerBeforeReport = (Get-Item -LiteralPath $ledgerPath).Length
  Ensure-ReportFormOpen $window
  Set-ReportEvidenceCheckboxes $window
  Set-FormText $window '人工排查结论' 'Synthetic manual conclusion based on the retained evidence'
  Set-FormText $window '限制（每行一项）' "Synthetic limit one`nSynthetic limit two"
  Set-FormText $window '待核实事项（每行一项）' "Synthetic pending item one`nSynthetic pending item two"
  Invoke-DataButton $window '生成并登记排障报告'
  Wait-Text $window '排障报告已生成并登记为任务产物，固定标记为待复核。' 45
  if ((Get-Item -LiteralPath $ledgerPath).Length -ne $ledgerBeforeReport) {
    throw 'Generating the diagnostic report changed the task ledger or released the active task'
  }
  [void] (Wait-Button $window '取消这项任务' 15)
  Open-ArtifactPreview $window '统一排障报告'
  Wait-Text $window '已核对版本的内容' 20
  Wait-TextContaining $window '只读异常排查报告' 20
  Wait-TextContaining $window 'Synthetic manual conclusion based on the retained evidence' 20
  Wait-TextContaining $window 'Synthetic limit one' 20
  Wait-TextContaining $window 'Synthetic pending item one' 20
  Wait-TextContaining $window '待复核：是（后端固定派生，不能通过表单设为已复核）' 20
  Wait-TextContaining $window '原生查询创建' 20
  Wait-TextContaining $window '原生查询续查' 20
  Wait-TextContaining $window '来源原文：未复制到本报告' 20
  Write-Output 'Windows Teambition diagnostic report was generated once, previewed from its artifact, and remained pending review on the same active task'

  Invoke-DataButton $window '关闭文件预览'
  Click-DataButtonOnce $window '自动拆解并派发'
  $dispatchDeadline = (Get-Date).AddSeconds(20)
  $dispatchAccepted = $false
  do {
    $elements = $window.FindAll(
      [System.Windows.Automation.TreeScope]::Descendants,
      [System.Windows.Automation.Condition]::TrueCondition
    )
    $names = @($elements | ForEach-Object { $_.Current.Name } | Where-Object { $_ })
    $accepted = $names | Where-Object { $_.Contains('自动拆解请求已提交，仅表示已受理') } | Select-Object -First 1
    if ($accepted) {
      Write-Output "Windows data workbench dispatch feedback: $accepted"
      $dispatchAccepted = $true
      break
    }
    if ($names | Where-Object { $_.Contains('这次操作未能确认成功') }) {
      $feedback = @($names | Where-Object {
        $_ -match '这次操作未能确认成功|当前|请先|不能|无法|失败|会话|计划|团队|派发'
      } | Select-Object -Unique -Last 20)
      Write-Output ('Windows data workbench dispatch error: ' + ($feedback -join ' | '))
      throw 'Data workbench rejected automatic team dispatch'
    }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $dispatchDeadline)
  if (-not $dispatchAccepted) {
    $feedback = @($names | Where-Object {
      $_ -match '自动拆解|团队|派发|当前任务|请先|不能|无法|失败'
    } | Select-Object -Unique -Last 20)
    Write-Output ('Windows data workbench dispatch feedback timeout: ' + ($feedback -join ' | '))
    throw 'Data workbench did not report automatic team dispatch acceptance or an error'
  }
  [void] (Wait-ButtonsContaining $window '派发中' 2 60)
  $barrierReachedPath = Join-Path $data 'team-planner-barrier-reached'
  $barrierDeadline = (Get-Date).AddSeconds(180)
  while (-not (Test-Path -LiteralPath $barrierReachedPath)) {
    if ((Get-Date) -ge $barrierDeadline) {
      throw 'Two project-scoped planners did not reach the team fixture barrier together'
    }
    Start-Sleep -Milliseconds 200
  }
  $barrierSlots = @(Get-ActiveSlots $ledgerPath)
  $barrierTaskIds = @($barrierSlots | ForEach-Object { $_.TaskId })
  if ($barrierSlots.Count -ne 2 -or
      -not ($barrierTaskIds -contains $sourceTaskId) -or
      -not ($barrierTaskIds -contains $secondTaskId)) {
    throw 'Concurrent team barrier did not cover both active project tasks'
  }
  if (@($barrierSlots | Where-Object { @('running', 'verifying') -notcontains $_.Phase }).Count -gt 0) {
    throw 'Concurrent team barrier found an active task that was not running'
  }
  [void] (Wait-ButtonsContaining $window '派发中' 2 30)
  New-Item -ItemType File -Path (Join-Path $data 'release-team-planner-barrier') | Out-Null
  Write-Output 'Windows two different project tasks held simultaneous dispatch-active runtimes and advanced independently'
  Wait-TextContaining $window '后端诊断材料门禁未通过' 180
  Wait-Text $window '回复当前步骤' 30
  Wait-TextContaining $window '最新尝试等待你的补充' 20
  Wait-ActiveSlotPhase $ledgerPath $secondTaskId 'waitingInput' 120
  Write-Output "Windows $CliTool automatic team was dispatched with the pending report and the CLI misreport was blocked by the backend"

  Ensure-ReportFormOpen $window
  Set-ReportEvidenceCheckboxes $window
  Set-FormText $window '人工排查结论' 'Synthetic completed conclusion after closing pending items'
  Set-FormText $window '限制（每行一项）' "Synthetic completed limit one`nSynthetic completed limit two"
  Set-FormText $window '待核实事项（每行一项）' ''
  Invoke-DataButton $window '生成并登记排障报告'
  Wait-Text $window '排障报告已生成并登记为任务产物，固定标记为待复核。' 45
  Write-Output "Windows $CliTool generated a replacement diagnostic report with no pending items"

  Set-FormText $window '你的回复' '已生成待核实为空的最新排障报告，请仅重试最终审查。'
  Invoke-DataButton $window '提交回复并重试当前步骤'
  [void] (Wait-Button $window '确认完成并释放任务' 180)
  Wait-TextContaining $window '最终审查已回报，等待人工核对' 30
  $ledgerTail = [string] (Read-LedgerLines -LedgerPath $ledgerPath -Tail 1)
  $ledgerTailFields = $ledgerTail -split "`t"
  $ledgerPhase = $null
  if ($ledgerTailFields[0] -eq 'v3') {
    if ($ledgerTailFields.Count -ne 7) {
      throw "Final review ledger v3 record shape was unexpected: field count $($ledgerTailFields.Count)"
    }
    try {
      $ledgerRevision = [long] $ledgerTailFields[1]
      [void] ([long] $ledgerTailFields[2])
      $ledgerCapacity = [int] $ledgerTailFields[3]
    } catch {
      throw 'Final review ledger v3 counters were invalid'
    }
    if ($ledgerRevision -le 0 -or $ledgerCapacity -lt 1 -or $ledgerCapacity -gt 64) {
      throw "Final review ledger v3 counters were unexpected: revision=$ledgerRevision capacity=$ledgerCapacity"
    }
    $activeSlots = [string] $ledgerTailFields[4]
    if ([string]::IsNullOrEmpty($activeSlots)) {
      throw 'Final review ledger v3 had no active slot while waiting for manual confirmation'
    }
    $slots = $activeSlots -split ','
    if ($slots.Count -gt $ledgerCapacity) {
      throw "Final review ledger v3 active slots exceeded capacity: found $($slots.Count), capacity $ledgerCapacity"
    }
    foreach ($slot in $slots) {
      $slotFields = $slot -split '\.'
      $emptySlotField = @($slotFields | Where-Object { [string]::IsNullOrEmpty($_) }).Count -gt 0
      if ($slotFields.Count -ne 5 -or $emptySlotField) {
        throw "Final review ledger v3 active slot shape was unexpected: $slot"
      }
      if ($slotFields[1] -notmatch '^[0-9a-f]+$' -or
          $slotFields[2] -notmatch '^[0-9a-f]+$' -or
          $slotFields[3] -notmatch '^[0-9a-f]+$') {
        throw 'Final review ledger v3 active slot encoding was unexpected'
      }
      try {
        $slotGeneration = [long] $slotFields[4]
      } catch {
        throw "Final review ledger v3 active slot generation was invalid: $($slotFields[4])"
      }
      if ($slotGeneration -le 0) {
        throw "Final review ledger v3 active slot generation was invalid: $slotGeneration"
      }
      if ($slotFields[0] -eq 'waitingInput') {
        $ledgerPhase = $slotFields[0]
      }
    }
  } elseif ($ledgerTailFields.Count -ge 3 -and $ledgerTailFields[0] -match '^\d+$') {
    $ledgerPhase = $ledgerTailFields[2]
  } else {
    throw "Final review ledger record version or shape was unexpected: $($ledgerTailFields[0])"
  }
  if ($ledgerPhase -ne 'waitingInput') {
    throw 'Final review did not keep the task occupied in waitingInput'
  }
  Write-Output "Windows $CliTool retried only the independent final reviewer and kept the task occupied"

  Invoke-DataButton $window '确认完成并释放任务'
  Wait-Text $window '确认任务已完成并释放占用？' 20
  Invoke-DataButton $window '确认完成并释放'
  Wait-Text $window '任务已确认完成并释放，可以安排下一项任务。' 30
  Write-Output "Windows $CliTool recorded manual completion and released the task"

  Wait-WorkbenchTextContaining $window '当前 1/2 占用 · 2 项排队' 30
  Select-ActiveSlot $window $secondTaskId 'Verify second project active task'
  [void] (Wait-Button $window '人工结束并释放任务' 180)
  Click-DataButtonOnce $window '人工结束并释放任务'
  [void] (Wait-Button $window '确认人工结束并释放' 20)
  Click-DataButtonOnce $window '确认人工结束并释放'
  Wait-TextContaining $window '已人工结束并释放任务；这不代表步骤或任务验收通过' 30
  Wait-WorkbenchTextContaining $window '当前 0/2 占用 · 2 项排队' 30
  Start-Sleep -Milliseconds 1500
  Wait-WorkbenchTextContaining $window '当前 0/2 占用 · 2 项排队' 10
  Write-Output 'Windows data workbench released both active project slots without auto-promoting the FIFO queue'

  Invoke-DataButton $window '补全计划并预留'
  [void] (Wait-Button $window '补全并预留队首' 30)
  Set-FormText $window '工作范围' 'Queue promotion explicit'
  Invoke-DataButton $window '补全并预留队首'
  Wait-Text $window '队首计划已核对并预留，尚未启动 CLI。' 45
  Wait-WorkbenchTextContaining $window '当前 1/2 占用 · 1 项排队' 30
  Write-Output 'Windows data workbench explicitly promoted exactly one FIFO item'

  Invoke-DataButton $window '取消这项任务'
  [void] (Wait-Button $window '确认取消任务' 20)
  Invoke-DataButton $window '确认取消任务'
  Wait-Text $window '任务已取消，计划和文件记录已保留。' 30
  Wait-WorkbenchTextContaining $window '当前 0/2 占用 · 1 项排队' 30
  Write-Output 'Windows data workbench cancelled the promoted task without auto-promoting the remaining FIFO item'
  Invoke-DataButton $window '取消排队'
  Scroll-WorkbenchToBottom $window
  Click-DataButtonOnce $window '确认取消排队'
  Wait-WorkbenchTextContaining $window '当前 0/2 占用 · 0 项排队' 30
  Wait-Text $window '当前没有排队任务。' 20

  Invoke-DataButton $window '查看历史'
  $historyButton = Wait-Button $window '查看任务 teambition-plan:' 30 $true
  Invoke-Button $historyButton
  Wait-Text $window '人工决定' 30
  Wait-Text $window '人工已确认本地验收' 30
  Wait-TextContaining $window '人工确认完成' 20
  Wait-Text $window '证据已核验' 30
  Write-Output "Windows $CliTool task history exposed the recorded manual completion and verified evidence"
}

function Verify-CapacityAfterRestart($desktop, $window) {
  $ledgerPath = Join-Path $data 'agentterm-main-task-ledger.log'
  $capacityInput = Find-FormField $window '容量（1–64）' 30
  $capacityText = $capacityInput.GetCurrentPattern(
    [System.Windows.Automation.ValuePattern]::Pattern
  ).Current.Value
  if ([int] $capacityText -ne 2) {
    throw "Restarted desktop did not show persisted capacity 2: $capacityText"
  }
  if ((Get-LedgerCapacity $ledgerPath) -ne 2) {
    throw 'Restarted desktop ledger capacity was not 2'
  }
  Wait-WorkbenchTextContaining $window '当前 0/2 占用 · 0 项排队' 20
  Wait-Text $window '可以安排新任务' 20
  Write-Output 'Windows installed desktop kept main-task capacity 2 after restart'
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

function Wait-SelectedSessionTab($window, [int] $index, [int] $count) {
  $deadline = (Get-Date).AddSeconds(15)
  do {
    $tabs = @(Wait-SessionTabs $window $count)
    if ($index -ge 0 -and $index -lt $tabs.Count) {
      $selected = @()
      for ($i = 0; $i -lt $tabs.Count; $i++) {
        $selection = $null
        if ($tabs[$i].TryGetCurrentPattern([System.Windows.Automation.SelectionItemPattern]::Pattern, [ref]$selection) -and
            $selection.Current.IsSelected) { $selected += $i }
      }
      if ($selected.Count -eq 1 -and $selected[0] -eq $index) { return $tabs[$index] }
    }
    Start-Sleep -Milliseconds 100
  } while ((Get-Date) -lt $deadline)
  throw "Session tab $index was not the single selected tab"
}

function Assert-TerminalFocusForElement($desktop, $element) {
  Assert-TerminalFocus $desktop
  $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
  $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
  $ancestor = $focused
  while ($ancestor) {
    if ($ancestor.Equals($element)) { return }
    $ancestor = $walker.GetParent($ancestor)
  }
  throw 'CLI input focus was not inside the selected terminal'
}

function Wait-TerminalFocusForElement($desktop, $element, [int] $seconds = 10) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    try {
      Assert-TerminalFocusForElement $desktop $element
      return
    } catch {
      if ((Get-Date) -ge $deadline) { throw }
    }
    Start-Sleep -Milliseconds 100
  } while ($true)
}

function Find-TerminalContainer($element) {
  $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
  $current = $element
  while ($current) {
    if ($current.Current.Name -eq 'CLI 输入与输出') { return $current }
    $current = $walker.GetParent($current)
  }
  return $null
}

function Test-TerminalInputVisible($inputElement) {
  $container = Find-TerminalContainer $inputElement
  if ($container) { return -not $container.Current.IsOffscreen }
  return -not $inputElement.Current.IsOffscreen
}

function Get-VisibleTerminalInput($window) {
  $typeCondition = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
    [System.Windows.Automation.ControlType]::Edit
  )
  $nameCondition = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::NameProperty,
    'Terminal input'
  )
  $condition = New-Object System.Windows.Automation.AndCondition($typeCondition, $nameCondition)
  $inputs = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)
  $total = @()
  $visible = @()
  foreach ($inputElement in $inputs) {
    $total += $inputElement
    if (Test-TerminalInputVisible $inputElement) { $visible += $inputElement }
  }
  if ($visible.Count -gt 1) { throw 'Multiple visible CLI terminal inputs were found' }
  if ($visible.Count -eq 1) { return $visible[0] }
  if ($total.Count -eq 1) { return $total[0] }
  return $null
}

function Wait-VisibleTerminalInput($window, [int] $seconds = 10) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $terminalInput = Get-VisibleTerminalInput $window
    if ($terminalInput) { return $terminalInput }
    Start-Sleep -Milliseconds 100
  } while ((Get-Date) -lt $deadline)
  throw 'Visible CLI terminal input was not found for the selected session'
}

function Wait-SessionFocus($desktop, $window, [int] $index, [int] $count) {
  [void] (Wait-SelectedSessionTab $window $index $count)
  $terminalInput = Wait-VisibleTerminalInput $window
  Wait-TerminalFocusForElement $desktop $terminalInput
  [void] (Wait-SelectedSessionTab $window $index $count)
}

function Click-Terminal($desktop, $window, [int] $index, [int] $count) {
  [void] (Wait-SelectedSessionTab $window $index $count)
  $terminalInput = Wait-VisibleTerminalInput $window
  $focused = [System.Windows.Automation.AutomationElement]::FocusedElement
  if ($focused -and $focused.Equals($terminalInput)) {
    Assert-TerminalFocus $desktop
    [void] (Wait-SelectedSessionTab $window $index $count)
    return
  }
  $target = Find-TerminalContainer $terminalInput
  if (-not $target) { $target = $terminalInput }
  $clicked = $false
  foreach ($candidate in @($target, $terminalInput)) {
    $point = New-Object System.Windows.Point
    if ($candidate.TryGetClickablePoint([ref]$point) -and
        [ProbeWindow]::ClickWithinWindow($desktop.MainWindowHandle, [int]$point.X, [int]$point.Y)) {
      $clicked = $true
      break
    }
  }
  if ($clicked) {
    try {
      Wait-TerminalFocusForElement $desktop $terminalInput 3
      [void] (Wait-SelectedSessionTab $window $index $count)
      return
    } catch {
      if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) {
        throw 'AgentTerm is not foreground for terminal focus'
      }
      $terminalInput.SetFocus()
    }
  } else {
    if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) {
      throw 'AgentTerm is not foreground for terminal focus'
    }
    $terminalInput.SetFocus()
  }
  Wait-TerminalFocusForElement $desktop $terminalInput
  [void] (Wait-SelectedSessionTab $window $index $count)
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

function Get-ClaudeTranscriptMetadata([string] $root) {
  if (-not (Test-Path -LiteralPath $root -PathType Container)) { return $null }
  try {
    $metadata = @{}
    foreach ($file in @(Get-ChildItem -LiteralPath $root -Recurse -File -Filter '*.jsonl' -ErrorAction Stop)) {
      $metadata[$file.Name] = [pscustomobject]@{
        Length = [long]$file.Length
        WriteTicks = [long]$file.LastWriteTimeUtc.Ticks
      }
    }
    return $metadata
  } catch {
    return $null
  }
}

function Wait-ClaudeTranscriptBaseline([string] $root, [int] $seconds = 10) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $metadata = Get-ClaudeTranscriptMetadata $root
    if ($null -ne $metadata) {
      foreach ($entry in $metadata.Values) {
        if ($entry.Length -gt 0) { return $metadata }
      }
    }
    Start-Sleep -Milliseconds 100
  } while ((Get-Date) -lt $deadline)
  throw 'Claude transcript baseline is unreadable or empty before the final session probe'
}

function Test-ClaudeTranscriptMetadataEqual($left, $right) {
  if ($null -eq $left -or $null -eq $right -or $left.Count -ne $right.Count) { return $false }
  foreach ($name in $left.Keys) {
    if (-not $right.ContainsKey($name) -or
        $left[$name].Length -ne $right[$name].Length -or
        $left[$name].WriteTicks -ne $right[$name].WriteTicks) {
      return $false
    }
  }
  return $true
}

function Test-ClaudeTranscriptMetadataGrew($baseline, $current) {
  if ($null -eq $baseline -or $null -eq $current) { return $false }
  $grew = $false
  foreach ($name in $baseline.Keys) {
    if (-not $current.ContainsKey($name) -or
        $current[$name].Length -lt $baseline[$name].Length) {
      return $false
    }
    if ($current[$name].Length -gt $baseline[$name].Length) { $grew = $true }
  }
  foreach ($name in $current.Keys) {
    if (-not $baseline.ContainsKey($name) -and $current[$name].Length -gt 0) {
      $grew = $true
    }
  }
  return $grew
}

function Wait-ClaudeTranscriptCommit([string] $root, $baseline, [int] $seconds = 20) {
  $deadline = (Get-Date).AddSeconds($seconds)
  $stableSince = $null
  $last = $null
  do {
    $current = Get-ClaudeTranscriptMetadata $root
    if (-not (Test-ClaudeTranscriptMetadataGrew $baseline $current)) {
      $stableSince = $null
      $last = $current
    } elseif ($null -eq $stableSince -or -not (Test-ClaudeTranscriptMetadataEqual $last $current)) {
      $last = $current
      $stableSince = Get-Date
    } elseif (((Get-Date) - $stableSince).TotalMilliseconds -ge 750) {
      return
    }
    Start-Sleep -Milliseconds 100
  } while ((Get-Date) -lt $deadline)
  throw 'Claude transcript metadata did not grow and settle after the final session probe'
}

function Send-SessionProbe($desktop, $window, [string] $marker, [int] $sessionIndex = -1, [int] $sessionCount = 0, [switch] $WaitForClaudeTranscript) {
  if ($sessionIndex -ge 0) { [void] (Wait-SelectedSessionTab $window $sessionIndex $sessionCount) }
  Clear-ReferenceNotice $window
  $filename = "$marker.md"
  if (-not (Find-Button $window $filename $false)) {
    Invoke-Button (Wait-Button $window '文件' 30)
  }
  Invoke-Button (Wait-Button $window $filename 30)
  Invoke-Button (Wait-Button $window '引用到当前 Agent' 30)
  Wait-Text $window '已放入当前 Agent 输入区' 30
  Start-Sleep -Seconds 2
  if ($sessionIndex -ge 0) { Wait-SessionFocus $desktop $window $sessionIndex $sessionCount } else { Assert-TerminalFocus $desktop }
  Write-Output "Windows native session phase=$marker-focused"
  $transcriptRoot = ''
  $transcriptBaseline = @()
  if ($WaitForClaudeTranscript) {
    if (-not $env:CLAUDE_CONFIG_DIR) { throw 'Isolated Claude transcript root is not configured' }
    $transcriptRoot = Join-Path $env:CLAUDE_CONFIG_DIR 'projects'
    $transcriptBaseline = Wait-ClaudeTranscriptBaseline $transcriptRoot 10
  }
  New-Item -ItemType File -Path (Join-Path $data "$marker-submit") | Out-Null
  if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) { throw 'AgentTerm lost foreground before session Enter' }
  [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
  $deadline = (Get-Date).AddSeconds(45)
  while (-not (Test-Path -LiteralPath (Join-Path $data $marker))) {
    if (Test-Path -LiteralPath (Join-Path $data 'session-isolation-error')) { throw 'Session context crossed tab boundaries' }
    if (Test-Path -LiteralPath (Join-Path $data 'denial-error')) { throw 'Claude did not report a user denial for the second Write' }
    if (Test-Path -LiteralPath (Join-Path $data 'approval-error')) { throw 'Claude did not preserve the first Write approval receipt' }
    if ((Get-Date) -ge $deadline) { throw "Missing model receipt for $marker" }
    Start-Sleep -Milliseconds 250
  }
  if ($transcriptRoot) { Wait-ClaudeTranscriptCommit $transcriptRoot $transcriptBaseline 20 }
}

function Wait-CodexMarker([string] $marker, [int] $seconds = 45) {
  $deadline = (Get-Date).AddSeconds($seconds)
  while (-not (Test-Path -LiteralPath (Join-Path $data $marker))) {
    if (Test-Path -LiteralPath (Join-Path $data 'codex-early')) { throw 'Codex submitted a project request before Enter' }
    if (Test-Path -LiteralPath (Join-Path $data 'codex-context-error')) { throw 'Codex did not preserve the expected session context' }
    if (Test-Path -LiteralPath (Join-Path $data 'codex-approval-error')) { throw 'Codex did not return the expected approval receipt' }
    if (Test-Path -LiteralPath (Join-Path $data 'codex-unexpected')) { throw 'Codex sent an unexpected Responses request' }
    if (Test-Path -LiteralPath (Join-Path $data 'codex-stream-error')) { throw 'Codex closed the local Responses stream before receiving the response' }
    if ((Get-Date) -ge $deadline) { throw "Missing model receipt for $marker" }
    Start-Sleep -Milliseconds 250
  }
  if (Test-Path -LiteralPath (Join-Path $data 'codex-early')) { throw 'Codex submitted a project request before Enter' }
  if (Test-Path -LiteralPath (Join-Path $data 'codex-context-error')) { throw 'Codex did not preserve the expected session context' }
  if (Test-Path -LiteralPath (Join-Path $data 'codex-approval-error')) { throw 'Codex did not return the expected approval receipt' }
  if (Test-Path -LiteralPath (Join-Path $data 'codex-unexpected')) { throw 'Codex sent an unexpected Responses request' }
  if (Test-Path -LiteralPath (Join-Path $data 'codex-stream-error')) { throw 'Codex closed the local Responses stream before receiving the response' }
}

function Send-CodexReference($desktop, $window, [string] $marker, [string] $waitMarker = '', [switch] $NoCompletionWait) {
  if (-not $waitMarker) { $waitMarker = $marker }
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
  New-Item -ItemType File -Path (Join-Path $data "$marker-submit") | Out-Null
  [System.Windows.Forms.SendKeys]::SendWait('{ENTER}')
  if (-not $NoCompletionWait) {
    Wait-CodexMarker $waitMarker
  }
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

function Get-CodexChildIds($desktop) {
  $rows = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name)
  $owned = [System.Collections.Generic.HashSet[int]]::new()
  [void] $owned.Add($desktop.Id)
  do {
    $changed = $false
    foreach ($row in $rows) {
      if ($owned.Contains([int]$row.ParentProcessId) -and $owned.Add([int]$row.ProcessId)) { $changed = $true }
    }
  } while ($changed)
  return @($rows |
    Where-Object { $owned.Contains([int]$_.ProcessId) -and $_.Name -ieq 'codex.exe' } |
    ForEach-Object { [int]$_.ProcessId })
}

function Get-CodexSessionIds {
  $sessions = Join-Path $env:CODEX_HOME 'sessions'
  if (-not (Test-Path -LiteralPath $sessions -PathType Container)) { return @() }
  $ids = foreach ($file in @(Get-ChildItem -LiteralPath $sessions -Recurse -File -Filter '*.jsonl' -ErrorAction SilentlyContinue)) {
    try {
      $first = Get-Content -LiteralPath $file.FullName -TotalCount 1 -ErrorAction Stop
      if (-not $first) { continue }
      $record = $first | ConvertFrom-Json -ErrorAction Stop
    } catch {
      continue
    }
    if ($record.type -ne 'session_meta' -or -not $record.payload) { continue }
    $id = [string]$record.payload.id
    if ($id) { $id }
  }
  return @($ids | Sort-Object -Unique)
}

function Get-CodexRecoverySessionId {
  $path = Join-Path $data 'agentterm-update-recovery.json'
  if (-not (Test-Path -LiteralPath $path -PathType Leaf)) {
    throw 'Codex desktop exit did not write a recovery snapshot'
  }
  try {
    $envelope = Get-Content -LiteralPath $path -Raw | ConvertFrom-Json -ErrorAction Stop
  } catch {
    throw 'Codex desktop recovery snapshot was not readable'
  }
  if ($envelope.schema -ne 1 -or -not $envelope.payload) {
    throw 'Codex desktop recovery snapshot had an unexpected shape'
  }
  $sessions = @($envelope.payload.sessions | Where-Object { $_.toolId -eq 'codex' })
  if ($sessions.Count -ne 1) {
    throw "Expected one Codex recovery session, found $($sessions.Count)"
  }
  $resumeId = ([string]$sessions[0].cliSessionId).Trim()
  if (-not $resumeId) {
    throw 'Codex recovery session did not include an explicit cliSessionId'
  }
  return $resumeId
}

function Wait-CodexResumeCommand($desktop, [string] $resumeId) {
  $deadline = (Get-Date).AddSeconds(45)
  $resumePattern = '(?i)(?:^|\s)resume\s+' + [regex]::Escape($resumeId) + '(?=\s|$)'
  do {
    $rows = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name, CommandLine)
    $owned = [System.Collections.Generic.HashSet[int]]::new()
    [void] $owned.Add($desktop.Id)
    do {
      $changed = $false
      foreach ($row in $rows) {
        if ($owned.Contains([int]$row.ParentProcessId) -and $owned.Add([int]$row.ProcessId)) { $changed = $true }
      }
    } while ($changed)
    foreach ($row in $rows) {
      if (-not $owned.Contains([int]$row.ProcessId) -or $row.Name -ine 'codex.exe') { continue }
      $commandLine = [string]$row.CommandLine
      if ($commandLine -match '(?i)(?:^|\s)--last(?:\s|$)') {
        throw 'Codex resumed with --last instead of the explicit session id'
      }
      if ($commandLine -match $resumePattern) { return }
    }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  throw 'Codex did not start with resume <explicit session id>'
}

function Open-ExternalHistoryDialog($desktop, $window) {
  $button = Wait-Button $window '外部会话' 30 $true
  Invoke-Button $button
  Wait-Text $window '外部 Claude Code / Codex 会话' 15
}

function Get-ExternalHistoryStartFailure($window) {
  try {
    $startFailed = $false
    $errorMessage = ''
    $elements = $window.FindAll(
      [System.Windows.Automation.TreeScope]::Descendants,
      [System.Windows.Automation.Condition]::TrueCondition
    )
    foreach ($element in $elements) {
      $name = [string]$element.Current.Name
      if (-not $name) { continue }
      if ($name.Contains('会话启动失败')) {
        $startFailed = $true
      }
      if ($name.StartsWith(
          '无法启动会话：',
          [System.StringComparison]::Ordinal
        )) {
        $errorMessage = $name
      }
    }
    if (-not $startFailed -and -not $errorMessage) {
      return 'none'
    }
    if (-not $errorMessage) {
      return 'startFailedWithoutMessage'
    }
    if ($errorMessage.Contains('外部历史恢复校验未通过')) {
      return 'externalHistoryValidationRejected'
    }
    if ($errorMessage.Contains('外部历史恢复参数组合不合法') -or
        $errorMessage.Contains('外部历史恢复参数不完整')) {
      return 'externalHistoryInvalidArguments'
    }
    if ($errorMessage.Contains('无效的 CLI') -or
        $errorMessage.Contains('无法确认原对话') -or
        $errorMessage.Contains('无法确认待核实的历史记录')) {
      return 'invalidCliOrResumeIdentifier'
    }
    if ($errorMessage.Contains('会话已存在') -or
        $errorMessage.Contains('此对话仍在运行') -or
        $errorMessage.Contains('仍在运行') -or
        $errorMessage.Contains('占用') -or
        $errorMessage.Contains('冲突')) {
      return 'sessionConflict'
    }
    if ($errorMessage.Contains('不支持的工具') -or
        $errorMessage.Contains('未安装') -or
        $errorMessage.Contains('工具不可用') -or
        $errorMessage.Contains('工具未找到')) {
      return 'toolUnavailable'
    }
    if ($errorMessage.Contains('会话历史暂时不可用') -or
        $errorMessage.Contains('会话管理暂时不可用') -or
        $errorMessage.Contains('会话历史尚未配置') -or
        $errorMessage.Contains('会话历史已经配置')) {
      return 'sessionHistoryOrStateUnavailable'
    }
    if ($errorMessage.Contains('无法启动') -or
        $errorMessage.Contains('启动失败') -or
        $errorMessage.Contains('资源') -or
        $errorMessage.Contains('ENOENT') -or
        $errorMessage.Contains('EACCES') -or
        $errorMessage.Contains('EPERM')) {
      return 'resourceOrStartFailure'
    }
    return 'unclassified'
  } catch {
    return 'unclassified'
  }
}

function Get-ExternalHistorySafePanelTexts($window) {
  try {
    $titleCondition = New-Object System.Windows.Automation.PropertyCondition(
      [System.Windows.Automation.AutomationElement]::NameProperty,
      '外部 Claude Code / Codex 会话'
    )
    $closeCondition = New-Object System.Windows.Automation.PropertyCondition(
      [System.Windows.Automation.AutomationElement]::NameProperty,
      '关闭外部会话列表'
    )
    $historyCondition = New-Object System.Windows.Automation.PropertyCondition(
      [System.Windows.Automation.AutomationElement]::NameProperty,
      'CLI 历史记录'
    )
    $panel = $null
    $titleMatches = @($window.FindAll(
      [System.Windows.Automation.TreeScope]::Descendants,
      $titleCondition
    ))
    foreach ($candidate in $titleMatches) {
      if ($null -ne $candidate.FindFirst(
          [System.Windows.Automation.TreeScope]::Descendants,
          $closeCondition
        )) {
        $panel = $candidate
        break
      }
    }
    if ($null -eq $panel) {
      $closeElement = $window.FindFirst(
        [System.Windows.Automation.TreeScope]::Descendants,
        $closeCondition
      )
      if ($null -ne $closeElement) {
        $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
        $current = $walker.GetParent($closeElement)
        for ($depth = 0; $depth -lt 12 -and $null -ne $current; $depth++) {
          if (($null -ne $current.FindFirst(
                [System.Windows.Automation.TreeScope]::Descendants,
                $titleCondition
              )) -and
              ($null -ne $current.FindFirst(
                [System.Windows.Automation.TreeScope]::Descendants,
                $historyCondition
              ))) {
            $panel = $current
            break
          }
          $current = $walker.GetParent($current)
        }
      }
    }
    if ($null -eq $panel) { return @() }

    $preflightReasons = @(
      '所选历史记录已不可用',
      '该提供方的历史记录暂时不可用',
      '历史记录已变化，请刷新后重试',
      '目标项目未登记或路径已变化',
      '无法读取当前会话状态',
      '该历史已被 AgentTerm 受管会话占用',
      '该外部会话仍在运行',
      '存在无法核实的同提供方外部进程',
      '无法核实当前外部进程状态',
      '无法确认该历史记录可恢复'
    )
    $fixedTexts = @(
      '当前无法发现外部会话',
      '未找到受信任的历史目录',
      '无法读取受信任的历史目录',
      '受信任的历史目录类型或路径无效',
      '项目列表暂时不可用',
      '项目路径无法按 Claude 目录规则安全映射',
      '历史元数据无效',
      '历史发现超过安全上限',
      '外部发现超过安全上限',
      '检测到符号链接、junction 或重解析点，已失败关闭',
      '历史身份或项目映射存在冲突',
      '当前未发现该提供方的历史记录',
      '当前未发现可展示的 CLI 历史记录提供方',
      '当前未发现外部存活的 Claude Code / Codex 会话。',
      '无法确认该历史记录可恢复',
      '无法确认恢复会话是否已启动，请在现有会话状态中核实；不会自动重试。',
      '无法读取外部存活会话，请稍后重试。',
      '无法读取 CLI 历史记录，请稍后重试。',
      '请选择一条 CLI 历史记录后执行只读预检。',
      '所选历史记录已失效，请重新选择。',
      '所选历史记录已不可用',
      '该提供方的历史记录暂时不可用',
      '历史记录已变化，请刷新后重试',
      '目标项目未登记或路径已变化',
      '无法读取当前会话状态',
      '该历史已被 AgentTerm 受管会话占用',
      '该外部会话仍在运行',
      '存在无法核实的同提供方外部进程',
      '无法核实当前外部进程状态',
      '未找到唯一匹配的已登记项目，已禁止启动。',
      '存在多个匹配的已登记项目，已禁止启动。',
      '未找到匹配的已安装工具，已禁止启动。',
      '无法启动外部历史恢复会话，请检查当前运行状态后重试。',
      '原因未确认',
      '当前平台不支持只读发现',
      '无法读取本机进程快照',
      '进程数量超过安全上限',
      '无法核对 AgentTerm 受管进程身份',
      '无法读取可靠的进程启动时间',
      '当前权限或进程状态不允许读取工作目录',
      '没有可核对的父进程',
      '父进程不在本次快照中',
      '无法核对父子启动时间',
      '父子启动时间倒置，已失败关闭',
      '当前权限或进程状态不允许读取命令行',
      '命令行没有显式会话标识',
      '命令行会话标识无效',
      '命令行存在多个不同会话标识',
      '操作系统未提供可靠的终端窗口或会话映射',
      '正在只读检查进程快照',
      '正在只读检查 CLI 历史元数据',
      '正在重新检查历史与当前占用状态'
    )
    $allowedPrefixes = @(
      '当前无法发现外部会话',
      '不可发现',
      '只读预检已通过',
      '无法确认',
      '不能恢复',
      '仍未确认'
    )
    $safe = [System.Collections.Generic.HashSet[string]]::new(
      [System.StringComparer]::Ordinal
    )
    $elements = $panel.FindAll(
      [System.Windows.Automation.TreeScope]::Descendants,
      [System.Windows.Automation.Condition]::TrueCondition
    )
    foreach ($element in $elements) {
      $name = [string]$element.Current.Name
      if (-not $name) { continue }
      $normalized = ([regex]::Replace($name, '\s+', ' ')).Trim()
      if (-not $normalized -or $normalized.Length -gt 4096) { continue }
      if ($normalized.StartsWith(
          '预检未通过',
          [System.StringComparison]::Ordinal
        )) {
        $reason = $null
        foreach ($candidate in $preflightReasons) {
          if ($normalized.Contains($candidate)) {
            $reason = $candidate
            break
          }
        }
        if ($null -eq $reason) {
          [void] $safe.Add('预检未通过')
        } else {
          [void] $safe.Add("预检未通过：$reason")
        }
        continue
      }
      $matchedFixed = $false
      foreach ($text in $fixedTexts) {
        if ($normalized.Contains($text)) {
          [void] $safe.Add($text)
          $matchedFixed = $true
        }
      }
      foreach ($prefix in $allowedPrefixes) {
        if (-not $normalized.StartsWith(
            $prefix,
            [System.StringComparison]::Ordinal
          )) {
          continue
        }
        if ($prefix -eq '无法确认' -and $matchedFixed) { continue }
        [void] $safe.Add($prefix)
      }
    }
    $selected = [System.Collections.Generic.List[string]]::new()
    $totalLength = 0
    foreach ($text in @($safe | Sort-Object)) {
      if ($selected.Count -ge 8) { break }
      $extraLength = if ($selected.Count -eq 0) { $text.Length } else { $text.Length + 3 }
      if ($totalLength + $extraLength -gt 512) { continue }
      [void] $selected.Add($text)
      $totalLength += $extraLength
    }
    return @($selected)
  } catch {
    return @()
  }
}

function Find-ExternalHistoryCheckbox($window) {
  $notice = '将新开 AgentTerm 受管 CLI 进程并原生 resume，不是接管、attach 或注入原外部进程。'
  $type = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
    [System.Windows.Automation.ControlType]::CheckBox
  )
  $boxes = @($window.FindAll(
    [System.Windows.Automation.TreeScope]::Descendants,
    $type
  ))
  foreach ($box in $boxes) {
    if ([string]$box.Current.Name -and $box.Current.Name.Contains($notice)) {
      return $box
    }
  }
  $condition = New-Object System.Windows.Automation.PropertyCondition(
    [System.Windows.Automation.AutomationElement]::NameProperty,
    $notice
  )
  $labels = @($window.FindAll(
    [System.Windows.Automation.TreeScope]::Descendants,
    $condition
  ))
  $walker = [System.Windows.Automation.TreeWalker]::RawViewWalker
  foreach ($label in $labels) {
    $current = $label
    while ($null -ne $current) {
      try {
        $candidate = $current.FindFirst(
          [System.Windows.Automation.TreeScope]::Descendants,
          $type
        )
        if ($null -ne $candidate) { return $candidate }
      } catch [System.Windows.Automation.ElementNotAvailableException] {
      }
      try {
        $current = $walker.GetParent($current)
      } catch [System.Windows.Automation.ElementNotAvailableException] {
        $current = $null
      }
    }
  }
  return $null
}

function Wait-ExternalHistoryCheckbox($window, [int] $seconds = 45) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $box = Find-ExternalHistoryCheckbox $window
    if ($null -ne $box) {
      $toggle = $null
      if (-not $box.TryGetCurrentPattern(
          [System.Windows.Automation.TogglePattern]::Pattern,
          [ref]$toggle
        )) {
        throw 'External history confirmation checkbox state was unavailable'
      }
      if ($box.Current.IsEnabled) { return $box }
    }
    Start-Sleep -Milliseconds 200
  } while ((Get-Date) -lt $deadline)
  throw 'External history confirmation checkbox did not become enabled'
}

function Confirm-ExternalHistoryCheckbox($desktop, $window, $checkbox) {
  $toggle = $null
  if (-not $checkbox.TryGetCurrentPattern(
      [System.Windows.Automation.TogglePattern]::Pattern,
      [ref]$toggle
    )) {
    throw 'External history confirmation checkbox state was unavailable'
  }
  if ($toggle.Current.ToggleState -ne [System.Windows.Automation.ToggleState]::Off) {
    throw 'External history confirmation checkbox was not initially unchecked'
  }
  $scrollItem = $null
  if ($checkbox.TryGetCurrentPattern(
      [System.Windows.Automation.ScrollItemPattern]::Pattern,
      [ref]$scrollItem
    )) {
    $scrollItem.ScrollIntoView()
    Start-Sleep -Milliseconds 150
  }
  if (-not (Test-ElementVisibleInWindow $window $checkbox)) {
    [void] (Scroll-ControlIntoViewByBounds $window $checkbox)
    Start-Sleep -Milliseconds 150
  }
  if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) {
    [void] [ProbeWindow]::SetForegroundWindow($desktop.MainWindowHandle)
    Start-Sleep -Milliseconds 200
  }
  $deadline = (Get-Date).AddSeconds(15)
  do {
    $current = Find-ExternalHistoryCheckbox $window
    if ($null -eq $current) {
      Start-Sleep -Milliseconds 100
      continue
    }
    $currentToggle = $null
    if (-not $current.TryGetCurrentPattern(
        [System.Windows.Automation.TogglePattern]::Pattern,
        [ref]$currentToggle
      )) {
      Start-Sleep -Milliseconds 100
      continue
    }
    if ($currentToggle.Current.ToggleState -eq [System.Windows.Automation.ToggleState]::On) {
      return
    }
    if ($currentToggle.Current.ToggleState -ne [System.Windows.Automation.ToggleState]::Off) {
      throw 'External history confirmation checkbox entered an unexpected state'
    }
    $point = New-Object System.Windows.Point
    if ($current.TryGetClickablePoint([ref]$point) -and
        [ProbeWindow]::ClickWithinWindow(
          $desktop.MainWindowHandle,
          [int]$point.X,
          [int]$point.Y
        )) {
      Start-Sleep -Milliseconds 200
    } else {
      Start-Sleep -Milliseconds 100
    }
  } while ((Get-Date) -lt $deadline)
  throw 'External history confirmation checkbox did not become checked'
}

function Wait-ExternalHistoryCounts(
  $window,
  [int] $expectedLive,
  $expectedManaged = $null,
  [int] $seconds = 45
) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $liveCounts = @()
    $managedCounts = @()
    $elements = $window.FindAll(
      [System.Windows.Automation.TreeScope]::Descendants,
      [System.Windows.Automation.Condition]::TrueCondition
    )
    foreach ($element in $elements) {
      $name = [string]$element.Current.Name
      if (-not $name) { continue }
      if ($name -match '外部存活\s+(\d+)') {
        $liveCounts += [int]$Matches[1]
      }
      if ($name -match '已排除 AgentTerm 受管根\s+(\d+)') {
        $managedCounts += [int]$Matches[1]
      }
    }
    $liveReady = $liveCounts.Count -gt 0 -and
      @($liveCounts | Where-Object { $_ -ne $expectedLive }).Count -eq 0
    $managedReady = $true
    if ($null -ne $expectedManaged) {
      $managedReady = $managedCounts.Count -gt 0 -and
        @($managedCounts | Where-Object { $_ -ne $expectedManaged }).Count -eq 0
    }
    if ($liveReady -and $managedReady) { return }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  $liveSummary = @($liveCounts | Sort-Object -Unique) -join ','
  $managedSummary = @($managedCounts | Sort-Object -Unique) -join ','
  Write-Output (
    "External history counts timeout: liveCounts=[$liveSummary] managedCounts=[$managedSummary]"
  )
  throw 'External history counts did not match the expected managed external state'
}

function Wait-ExternalHistorySessionText(
  $window,
  [string] $sessionId,
  [int] $seconds = 45
) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $elements = $window.FindAll(
      [System.Windows.Automation.TreeScope]::Descendants,
      [System.Windows.Automation.Condition]::TrueCondition
    )
    foreach ($element in $elements) {
      $name = [string]$element.Current.Name
      if ($name -and $name.Contains($sessionId)) { return }
    }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  throw 'External history dialog did not show the fixture session ID'
}

function Wait-ExternalHistoryResumePid(
  $desktop,
  [string] $resumeId,
  [int] $externalPid
) {
  $deadline = (Get-Date).AddSeconds(45)
  $resumePattern = '(?i)(?:^|\s)resume\s+' + [regex]::Escape($resumeId) + '(?=\s|$)'
  do {
    $rows = @(Get-CimInstance Win32_Process -Property ProcessId, ParentProcessId, Name, CommandLine)
    $owned = [System.Collections.Generic.HashSet[int]]::new()
    [void] $owned.Add($desktop.Id)
    do {
      $changed = $false
      foreach ($row in $rows) {
        if ($owned.Contains([int]$row.ParentProcessId) -and
            $owned.Add([int]$row.ProcessId)) {
          $changed = $true
        }
      }
    } while ($changed)
    foreach ($row in $rows) {
      if (-not $owned.Contains([int]$row.ProcessId) -or
          $row.Name -ine 'codex.exe') {
        continue
      }
      $commandLine = [string]$row.CommandLine
      if ($commandLine -match '(?i)(?:^|\s)--last(?:\s|$)') {
        throw 'External history resumed with --last instead of the explicit session ID'
      }
      if ($commandLine -match $resumePattern) {
        $resumedPid = [int]$row.ProcessId
        if ($resumedPid -eq $externalPid) {
          throw 'External history reused the already exited external process ID'
        }
        return $resumedPid
      }
    }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  throw 'External history did not start a new managed Codex process with resume <session ID>'
}

function Invoke-CodexApprovalFlow($desktop, $window) {
  $project = Join-Path $data 'project'
  $approvedOutput = Join-Path $project 'codex-approved.txt'
  $cancelledOutput = Join-Path $project 'codex-cancelled.txt'

  Send-CodexReference $desktop $window 'codex-approval-trigger' 'codex-approval-requested'
  Write-Output 'Codex desktop phase=approval-requested'
  if (Test-Path -LiteralPath $approvedOutput) {
    throw 'Codex executed the approved command before native approval'
  }
  Start-Sleep -Seconds 3
  if (Test-Path -LiteralPath $approvedOutput) {
    throw 'Codex executed the approved command while waiting for native approval'
  }
  Assert-TerminalFocus $desktop
  New-Item -ItemType File -Path (Join-Path $data 'codex-approval-key') | Out-Null
  [System.Windows.Forms.SendKeys]::SendWait('y')
  Wait-CodexMarker 'codex-approved'
  if (-not (Test-Path -LiteralPath $approvedOutput -PathType Leaf)) {
    throw 'Approved Codex command did not create the project file'
  }
  if ((Get-Content -LiteralPath $approvedOutput -Raw) -ne 'AT-DESKTOP-CODEX-TOOL-EXECUTED-FILE') {
    throw 'Approved Codex command wrote unexpected project content'
  }
  Write-Output 'Codex desktop phase=approval-approved'

  Send-CodexReference $desktop $window 'codex-cancel-trigger' 'codex-cancel-requested'
  Write-Output 'Codex desktop phase=cancel-requested'
  if (Test-Path -LiteralPath $cancelledOutput) {
    throw 'Codex executed the command before native Esc cancellation'
  }
  Start-Sleep -Seconds 3
  if (Test-Path -LiteralPath $cancelledOutput) {
    throw 'Codex executed the command while waiting for native Esc cancellation'
  }
  Assert-TerminalFocus $desktop
  New-Item -ItemType File -Path (Join-Path $data 'codex-cancel-key') | Out-Null
  [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
  Start-Sleep -Seconds 2
  if (Test-Path -LiteralPath $cancelledOutput) {
    throw 'Native Codex Esc cancellation allowed the command to write the project'
  }

  Send-CodexReference $desktop $window 'codex-continue'
  if (Test-Path -LiteralPath $cancelledOutput) {
    throw 'Native Codex Esc cancellation allowed the command to write the project'
  }
  Write-Output 'Codex desktop phase=cancel-aborted'
  Write-Output 'Codex desktop phase=continuation-received'
  Start-Sleep -Seconds 2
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
  [DllImport("user32.dll")] private static extern bool ClientToScreen(IntPtr window, ref Point point);
  [DllImport("user32.dll")] private static extern bool SetCursorPos(int x, int y);
  [DllImport("user32.dll")] private static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
  [DllImport("user32.dll")] private static extern int GetSystemMetrics(int index);
  public static bool GetClientScreenRect(IntPtr window, out Rect rect) {
    rect = new Rect();
    Rect client;
    if (!GetClientRect(window, out client)) return false;
    Point topLeft = new Point { X = client.Left, Y = client.Top };
    Point bottomRight = new Point { X = client.Right, Y = client.Bottom };
    if (!ClientToScreen(window, ref topLeft)) return false;
    if (!ClientToScreen(window, ref bottomRight)) return false;
    rect.Left = topLeft.X;
    rect.Top = topLeft.Y;
    rect.Right = bottomRight.X;
    rect.Bottom = bottomRight.Y;
    return true;
  }
  public static Rect GetVirtualScreenRect() {
    int left = GetSystemMetrics(76);
    int top = GetSystemMetrics(77);
    int width = GetSystemMetrics(78);
    int height = GetSystemMetrics(79);
    Rect rect;
    rect.Left = left;
    rect.Top = top;
    rect.Right = left + width;
    rect.Bottom = top + height;
    return rect;
  }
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
if ($script:ResourceArtifact) { Invoke-ResourceStart }
$launchWatch = [System.Diagnostics.Stopwatch]::StartNew()
$desktop = Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe) -WindowStyle Normal -PassThru
try {
  $window = Wait-DesktopWindow $desktop
  $coldStartMs = [int64]$launchWatch.ElapsedMilliseconds
  $launcher = if ($CodexOnly -or $CodexApprovalOnly -or $CodexRecoveryOnly -or $ExternalHistoryOnly -or ($DataOnly -and $CliTool -eq 'codex')) { 'Codex' } else { 'Claude Code' }
  try {
    [void] (Wait-Button $window $launcher 90 $true)
  } catch {
    $buttonType = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
    if ($window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $buttonType).Count -ne 0) { throw }
    Write-Output 'Windows native launcher accessibility tree was empty. Retrying desktop startup once.'
    try {
      Close-Desktop $desktop
    } catch {
      Write-Output ("Windows native launcher cleanup failed before retry: {0}" -f $_.Exception.Message)
      Stop-DesktopForRetry $desktop
    }
    $launchWatch.Restart()
    $desktop = Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe) -WindowStyle Normal -PassThru
    $window = Wait-DesktopWindow $desktop
    $coldStartMs = [int64]$launchWatch.ElapsedMilliseconds
    [void] (Wait-Button $window $launcher 90 $true)
  }
  if ($script:ResourceArtifact) {
    Invoke-ResourceRecorder @(
      'cold-start',
      '--artifact', $script:ResourceArtifact,
      '--ms', [string]$coldStartMs
    )
    Start-Sleep -Seconds 4
    Invoke-ResourceSample -Phase 'idle-1' -RootPid ([int]$desktop.Id) -AgentPids @() -ExpectAgentAbsent
    Start-Sleep -Seconds 5
    Invoke-ResourceSample -Phase 'idle-2' -RootPid ([int]$desktop.Id) -AgentPids @() -ExpectAgentAbsent
  }
  if ($DataOnly) {
    Test-DataWorkbench $window
    Close-Desktop $desktop
    $desktop = Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe) -WindowStyle Normal -PassThru
    $window = Wait-DesktopWindow $desktop
    [void] (Wait-Button $window $launcher 45 $true)
    Invoke-DataButton $window '看板：多 Worktree 看板'
    Wait-Text $window '任务工作台' 30
    Verify-CapacityAfterRestart $desktop $window
    Close-Desktop $desktop
    return
  }
  if (-not ($CodexOnly -or $CodexApprovalOnly -or $CodexRecoveryOnly -or $ExternalHistoryOnly)) {
    Test-MinimumWindow $desktop
  }
  if ($MinWindowOnly) {
    Close-Desktop $desktop
    return
  }
  $window = Find-Window $desktop
  if ($CodexApprovalOnly) {
    Invoke-Button (Wait-Button $window 'Codex' 30 $true)
    Write-Host 'AgentTerm Codex CLI launcher invoked'
    Write-Output ("Codex desktop phase=launched, codexProcesses={0}" -f (Get-CodexChildCount $desktop))
    try {
      Invoke-CodexApprovalFlow $desktop $window
      Write-Output 'Windows native Codex approved one command, cancelled another with Esc and continued in the same session'
      Close-Desktop $desktop
      return
    } catch {
      $sessions = Join-Path $env:CODEX_HOME 'sessions'
      $hasSession = (Test-Path -LiteralPath $sessions -PathType Container) -and
        @(Get-ChildItem -LiteralPath $sessions -Recurse -File -Filter '*.jsonl' -ErrorAction SilentlyContinue).Count -gt 0
      $diagnostics = @(
        "codexProcesses=$(Get-CodexChildCount $desktop)",
        "sessionFile=$hasSession",
        "approvalRequested=$([bool](Test-Path -LiteralPath (Join-Path $data 'codex-approval-requested')))",
        "approved=$([bool](Test-Path -LiteralPath (Join-Path $data 'codex-approved')))",
        "cancelRequested=$([bool](Test-Path -LiteralPath (Join-Path $data 'codex-cancel-requested')))",
        "continued=$([bool](Test-Path -LiteralPath (Join-Path $data 'codex-continue')))"
      ) -join ', '
      Write-Output ("Codex approval phase=failed, {0}" -f $diagnostics)
      throw
    }
  }
  if ($CodexRecoveryOnly) {
    Invoke-Button (Wait-Button $window 'Codex' 30 $true)
    Send-CodexReference $desktop $window 'codex-recovery-before' '' -NoCompletionWait
    $deadline = (Get-Date).AddSeconds(45)
    while (-not (Test-Path -LiteralPath (Join-Path $data 'recovery-long-active'))) {
      if ((Get-Date) -ge $deadline) { throw 'Codex did not enter the long-running request' }
      Start-Sleep -Milliseconds 250
    }
    $longStarted = Get-Date
    $recoveryDisconnected = Join-Path $data 'recovery-disconnected'
    $recoveryLongTimeout = Join-Path $data 'recovery-long-timeout'
    while (((Get-Date) - $longStarted).TotalSeconds -lt 60) {
      if ((Test-Path -LiteralPath $recoveryDisconnected) -or
          (Test-Path -LiteralPath $recoveryLongTimeout)) {
        throw 'The long-running model connection ended before forced termination'
      }
      if ((Get-CodexChildCount $desktop) -lt 1) {
        throw 'Codex was marked complete during a long-running request'
      }
      Start-Sleep -Milliseconds 250
    }
    if ((Test-Path -LiteralPath $recoveryDisconnected) -or
        (Test-Path -LiteralPath $recoveryLongTimeout)) {
      throw 'The long-running model connection ended before forced termination'
    }
    Write-Output 'Codex desktop phase=long-running-still-active'
    $oldCodexIds = @(Get-CodexChildIds $desktop)
    if ($oldCodexIds.Count -lt 1) { throw 'No Codex child process was found before forced termination' }
    New-Item -ItemType File -Path (Join-Path $data 'recovery-crash-requested') | Out-Null
    Stop-Process -Id $desktop.Id -Force
    if (-not $desktop.WaitForExit(10000)) {
      throw 'AgentTerm desktop did not terminate after forced kill'
    }
    $exitDeadline = (Get-Date).AddSeconds(20)
    do {
      $remaining = @($oldCodexIds | Where-Object {
        Get-Process -Id $_ -ErrorAction SilentlyContinue
      })
      if ($remaining.Count -eq 0) { break }
      if ((Get-Date) -ge $exitDeadline) { throw 'Old Codex process remained after desktop termination' }
      Start-Sleep -Milliseconds 250
    } while ($true)
    New-Item -ItemType File -Path (Join-Path $data 'recovery-old-process-exited') | Out-Null
    $disconnectDeadline = (Get-Date).AddSeconds(20)
    while (-not (Test-Path -LiteralPath (Join-Path $data 'recovery-disconnected'))) {
      if ((Get-Date) -ge $disconnectDeadline) { throw 'The long model request stayed connected after termination' }
      Start-Sleep -Milliseconds 250
    }

    $desktop = Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe) -WindowStyle Normal -PassThru
    $window = Wait-DesktopWindow $desktop
    Wait-TextContaining $window '结果待核实' 45
    [void] (Wait-Button $window '确认接续' 45)
    Start-Sleep -Seconds 2
    if ((Test-Path -LiteralPath (Join-Path $data 'recovery-auto-retry')) -or
        (Test-Path -LiteralPath (Join-Path $data 'recovery-after'))) {
      throw 'Codex automatically replayed the crashed request before explicit confirmation'
    }
    $sessionIds = @(Get-CodexSessionIds)
    if ($sessionIds.Count -ne 1) { throw "Expected one persisted Codex session, found $($sessionIds.Count)" }
    $resumeId = [string]$sessionIds[0]
    if ((Get-CodexChildCount $desktop) -ne 0) {
      throw 'Codex started automatically before explicit confirmation'
    }
    New-Item -ItemType File -Path (Join-Path $data 'recovery-explicit-confirm') | Out-Null
    Invoke-Button (Wait-Button $window '确认接续' 30)
    [void] (Wait-SessionTabs $window 1)
    Wait-CodexResumeCommand $desktop $resumeId
    New-Item -ItemType File -Path (Join-Path $data 'recovery-native-resume') | Out-Null
    Send-CodexReference $desktop $window 'codex-recovery-after' 'recovery-after' -NoCompletionWait
    Wait-CodexMarker 'recovery-after' 120
    Write-Output 'Windows installed desktop confirmed one explicit Codex recovery after forced termination'
    Close-Desktop $desktop
    return
  }
  if ($ExternalHistoryOnly) {
    $fixturePath = Join-Path $data 'agentterm-external-history-fixture.json'
    if (-not (Test-Path -LiteralPath $fixturePath -PathType Leaf)) {
      throw 'External history fixture metadata was missing'
    }
    try {
      $fixture = Get-Content -LiteralPath $fixturePath -Raw |
        ConvertFrom-Json -ErrorAction Stop
    } catch {
      throw 'External history fixture metadata was not readable'
    }
    $externalPid = 0
    if (-not [int]::TryParse([string]$fixture.externalPid, [ref]$externalPid) -or
        $externalPid -le 0) {
      throw 'External history fixture process metadata was invalid'
    }
    $sessionId = [string]$fixture.sessionId
    if (-not $sessionId) {
      throw 'External history fixture session metadata was missing'
    }
    if (Get-Process -Id $externalPid -ErrorAction SilentlyContinue) {
      throw 'External Codex process was still alive before desktop recovery'
    }
    $externalHistoryStage = 'dialog-open'
    try {
      Open-ExternalHistoryDialog $desktop $window
      New-Item -ItemType File -Path (
        Join-Path $data 'external-history-dialog-ready'
      ) | Out-Null

      $externalHistoryStage = 'live-counts'
      Wait-ExternalHistoryCounts $window 0 0 45
      New-Item -ItemType File -Path (
        Join-Path $data 'external-history-live-counts-ready'
      ) | Out-Null

      $externalHistoryStage = 'history-text'
      Wait-ExternalHistorySessionText $window $sessionId 45
      New-Item -ItemType File -Path (
        Join-Path $data 'external-history-history-text-ready'
      ) | Out-Null

      $externalHistoryStage = 'selection'
      Invoke-Button (Wait-Button $window '选择此历史' 30)
      New-Item -ItemType File -Path (
        Join-Path $data 'external-history-selection-ready'
      ) | Out-Null

      $externalHistoryStage = 'preflight-text'
      Wait-Text $window '只读预检已通过，仍需用户显式确认。' 45
      New-Item -ItemType File -Path (
        Join-Path $data 'external-history-preflight-text-ready'
      ) | Out-Null

      $externalHistoryStage = 'checkbox'
      $checkbox = Wait-ExternalHistoryCheckbox $window 45
      New-Item -ItemType File -Path (
        Join-Path $data 'external-history-checkbox-ready'
      ) | Out-Null
      New-Item -ItemType File -Path (
        Join-Path $data 'external-history-preflight-ready'
      ) | Out-Null
      Confirm-ExternalHistoryCheckbox $desktop $window $checkbox
      New-Item -ItemType File -Path (
        Join-Path $data 'external-history-checkbox-confirmed'
      ) | Out-Null
      Invoke-Button (Wait-Button $window '确认并启动受管会话' 30)
      [void] (Wait-SessionTabs $window 1)
      [void] (Wait-ExternalHistoryResumePid $desktop $sessionId $externalPid)
      New-Item -ItemType File -Path (
        Join-Path $data 'external-history-native-resume'
      ) | Out-Null

      Open-ExternalHistoryDialog $desktop $window
      Invoke-Button (Wait-Button $window '刷新' 30)
      Start-Sleep -Milliseconds 500
      [void] (Wait-Button $window '刷新' 30)
      Wait-ExternalHistoryCounts $window 0 1 45
      Wait-ExternalHistorySessionText $window $sessionId 45
      New-Item -ItemType File -Path (
        Join-Path $data 'external-history-managed-read'
      ) | Out-Null
      Write-Output 'Windows installed desktop resumed real external Codex history as a managed session and excluded it from external live discovery'
      Invoke-Button (Wait-Button $window '关闭外部会话列表' 30)
      Close-Desktop $desktop
      return
    } catch {
      $safeTexts = @()
      try {
        $safeTexts = @(Get-ExternalHistorySafePanelTexts $window)
      } catch {
        $safeTexts = @()
      }
      $safeTextSummary = if ($safeTexts.Count -gt 0) {
        $safeTexts -join ' | '
      } else {
        'none'
      }
      $startFailure = 'none'
      try {
        $startFailure = Get-ExternalHistoryStartFailure $window
      } catch {
        $startFailure = 'unclassified'
      }
      $diagnostics = @(
        "stage=$externalHistoryStage",
        "codexProcesses=$(Get-CodexChildCount $desktop)",
        "externalExited=$(-not [bool](Get-Process -Id $externalPid -ErrorAction SilentlyContinue))",
        "dialogReady=$([bool](Test-Path -LiteralPath (Join-Path $data 'external-history-dialog-ready')))",
        "liveCountsReady=$([bool](Test-Path -LiteralPath (Join-Path $data 'external-history-live-counts-ready')))",
        "historyTextReady=$([bool](Test-Path -LiteralPath (Join-Path $data 'external-history-history-text-ready')))",
        "selectionReady=$([bool](Test-Path -LiteralPath (Join-Path $data 'external-history-selection-ready')))",
        "preflightTextReady=$([bool](Test-Path -LiteralPath (Join-Path $data 'external-history-preflight-text-ready')))",
        "checkboxReady=$([bool](Test-Path -LiteralPath (Join-Path $data 'external-history-checkbox-ready')))",
        "checkboxConfirmed=$([bool](Test-Path -LiteralPath (Join-Path $data 'external-history-checkbox-confirmed')))",
        "preflightReady=$([bool](Test-Path -LiteralPath (Join-Path $data 'external-history-preflight-ready')))",
        "nativeResume=$([bool](Test-Path -LiteralPath (Join-Path $data 'external-history-native-resume')))",
        "managedRead=$([bool](Test-Path -LiteralPath (Join-Path $data 'external-history-managed-read')))",
        "startFailure=$startFailure",
        "safeTexts=$safeTextSummary"
      ) -join ', '
      Write-Output ("External history desktop phase=failed, {0}" -f $diagnostics)
      throw 'External history desktop phase failed'
    }
  }
  if ($CodexOnly) {
    Invoke-Button (Wait-Button $window 'Codex' 30 $true)
    Write-Host 'AgentTerm Codex CLI launcher invoked'
    Write-Output ("Codex desktop phase=launched, codexProcesses={0}" -f (Get-CodexChildCount $desktop))
    try {
      Send-CodexReference $desktop $window 'codex-first'
      Write-Output 'Codex desktop phase=first-reference-received'
      Send-CodexReference $desktop $window 'codex-second'
      Write-Output 'Codex desktop phase=second-reference-received'
      Start-Sleep -Seconds 2
      Close-Desktop $desktop
      $resumeId = Get-CodexRecoverySessionId
      $sessionIds = @(Get-CodexSessionIds)
      if ($sessionIds -notcontains $resumeId) {
        throw 'Codex recovery cliSessionId did not match the persisted native session'
      }
      $desktop = Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe) -WindowStyle Normal -PassThru
      $window = Wait-DesktopWindow $desktop
      [void] (Wait-SessionTabs $window 1)
      Wait-CodexResumeCommand $desktop $resumeId
      New-Item -ItemType File -Path (Join-Path $data 'codex-resume-verified') | Out-Null
      Write-Output 'Codex desktop phase=explicit-session-resumed'
      Send-CodexReference $desktop $window 'codex-third'
      Write-Output 'Codex desktop phase=third-reference-received'
      Start-Sleep -Seconds 2
      Write-Output 'Windows native Codex resumed one explicit session and sent a third project-file reference from the installed desktop'
      Close-Desktop $desktop
      return
    } catch {
      $sessions = Join-Path $env:CODEX_HOME 'sessions'
      $hasSession = (Test-Path -LiteralPath $sessions -PathType Container) -and
        @(Get-ChildItem -LiteralPath $sessions -Recurse -File -Filter '*.jsonl' -ErrorAction SilentlyContinue).Count -gt 0
      $diagnostics = @(
        "codexProcesses=$(Get-CodexChildCount $desktop)",
        "sessionFile=$hasSession",
        "responsesBeforeSubmit=$([bool](Test-Path -LiteralPath (Join-Path $data 'codex-early')))",
        "responsesFirst=$([bool](Test-Path -LiteralPath (Join-Path $data 'codex-first')))",
        "responsesSecond=$([bool](Test-Path -LiteralPath (Join-Path $data 'codex-second')))",
        "explicitResume=$([bool](Test-Path -LiteralPath (Join-Path $data 'codex-resume-verified')))",
        "responsesThird=$([bool](Test-Path -LiteralPath (Join-Path $data 'codex-third')))"
      ) -join ', '
      Write-Output ("Codex desktop phase=failed, {0}" -f $diagnostics)
      throw
    }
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
  [void] (Wait-SessionTabs $window 1)
  [void] (Wait-SelectedSessionTab $window 0 1)
  Assert-TerminalFocus $desktop
  Write-ResourceSample $desktop 'idle-before-model'
  New-Item -ItemType File -Path (Join-Path $data 'submit') | Out-Null
  if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) { throw 'AgentTerm lost foreground before initial terminal Enter' }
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
  [void] (Wait-SessionTabs $window 1)
  [void] (Wait-SelectedSessionTab $window 0 1)
  Assert-TerminalFocus $desktop
  if (Test-Path -LiteralPath $output) { throw 'Claude wrote before native approval' }
  New-Item -ItemType File -Path (Join-Path $data 'approve') | Out-Null
  if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) { throw 'AgentTerm lost foreground before approval Enter' }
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
  Write-Output 'Windows native Claude phase=after-approved-write'

  Send-SessionProbe $desktop $window 'session-a-deny' 0 1
  Write-Output 'Windows native Claude phase=session-a-deny-submitted'
  $deniedOutput = Join-Path $data 'project/denied.txt'
  $denialError = Join-Path $data 'denial-error'
  $sessionIsolationError = Join-Path $data 'session-isolation-error'
  $continuedReceipt = Join-Path $data 'session-a-continued'
  if ((Test-Path -LiteralPath $deniedOutput) -or (Test-Path -LiteralPath $denialError) -or
      (Test-Path -LiteralPath $approvalError) -or (Test-Path -LiteralPath $continuedReceipt)) {
    throw 'Second Write did not stay pending before cross-session input'
  }
  Write-Output 'Windows native Claude phase=session-a-pending'

  Invoke-Button (Wait-Button $window '新建会话' 30)
  Invoke-Button (Wait-Button $window 'Claude Code' 30 $true)
  [void] (Wait-SessionTabs $window 2)
  [void] (Wait-SelectedSessionTab $window 1 2)
  Write-Output 'Windows native Claude phase=session-b-selected'
  Send-SessionProbe $desktop $window 'session-b-pending' 1 2
  if ((Test-Path -LiteralPath $deniedOutput) -or (Test-Path -LiteralPath $denialError) -or
      (Test-Path -LiteralPath $approvalError) -or (Test-Path -LiteralPath $sessionIsolationError) -or
      (Test-Path -LiteralPath $continuedReceipt)) {
    throw 'Session A changed while session B received its independent reference'
  }
  Write-Output 'Windows native Claude kept session A pending while session B received its own reference'

  $tabs = @(Wait-SessionTabs $window 2)
  Select-SessionTab $tabs[0]
  Click-Terminal $desktop $window 0 2
  Assert-TerminalFocus $desktop
  Write-Output 'Windows native Claude phase=session-a-esc-ready'
  New-Item -ItemType File -Path (Join-Path $data 'deny') | Out-Null
  if ([ProbeWindow]::GetForegroundWindow() -ne $desktop.MainWindowHandle) { throw 'AgentTerm lost foreground before session Esc' }
  [System.Windows.Forms.SendKeys]::SendWait('{ESC}')
  if ((Test-Path -LiteralPath $deniedOutput) -or (Test-Path -LiteralPath $denialError)) {
    throw 'Claude did not keep the rejected Write out of the project'
  }
  Send-SessionProbe $desktop $window 'session-a-continued' 0 2
  if (Test-Path -LiteralPath $deniedOutput) { throw 'Rejected Claude write reached the project' }
  Write-Output 'Windows native Claude Esc rejected the second Write and the original conversation continued'

  $tabs = @(Wait-SessionTabs $window 2)
  Select-SessionTab $tabs[1]
  Send-SessionProbe $desktop $window 'session-b' 1 2
  $tabs = @(Wait-SessionTabs $window 2)
  Select-SessionTab $tabs[0]
  Send-SessionProbe $desktop $window 'session-a-switch' 0 2
  $tabs = @(Wait-SessionTabs $window 2)
  Select-SessionTab $tabs[1]
  [void] (Wait-SelectedSessionTab $window 1 2)
  Invoke-Button (Wait-Button $window '结束会话' 30)
  Invoke-Button (Wait-Button $window '确认结束' 30)
  [void] (Wait-SessionTabs $window 1)
  New-Item -ItemType File -Path (Join-Path $data 'session-b-closed') | Out-Null
  Send-SessionProbe $desktop $window 'session-a-after-close' 0 1 -WaitForClaudeTranscript
  Write-Output 'Windows native Claude sessions stayed isolated across switch and close'
  Close-Desktop $desktop

  $desktop = Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe) -WindowStyle Normal -PassThru
  $window = Wait-DesktopWindow $desktop
  # The normal exit writes an automatic recovery snapshot for the one live tab.
  [void] (Wait-SessionTabs $window 1)
  Send-SessionProbe $desktop $window 'session-a-resumed' 0 1
  if (Test-Path -LiteralPath $deniedOutput) { throw 'Rejected Claude write appeared after desktop restart' }
  Write-Output 'Windows installed desktop resumed the original Claude conversation after app exit'
  Close-Desktop $desktop
  Invoke-ResourceExitCheck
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
