$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName UIAutomationClient
Add-Type -AssemblyName UIAutomationTypes

function Find-Window([string] $title) {
  $root = [System.Windows.Automation.AutomationElement]::RootElement
  $condition = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::NameProperty, $title)
  return $root.FindFirst([System.Windows.Automation.TreeScope]::Children, $condition)
}

function Find-Button($window, [string] $name) {
  $type = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
  $buttons = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)
  foreach ($button in $buttons) {
    if ($button.Current.Name -eq $name -or $button.Current.Name -like "*$name*") { return $button }
  }
  return $null
}

function Invoke-Button($button) {
  if (-not $button) { throw 'UIA button not found' }
  if ($button.TryGetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern, [ref]$pattern)) {
    $pattern.Invoke()
    return
  }
  # Chromium exposes aria-pressed buttons through TogglePattern instead of
  # InvokePattern. Toggling once is the equivalent click for this probe.
  if ($button.TryGetCurrentPattern([System.Windows.Automation.TogglePattern]::Pattern, [ref]$toggle)) {
    $toggle.Toggle()
    return
  }
  throw "UIA button has no supported action pattern: $($button.Current.Name)"
}

function Wait-Button($window, [string] $name, [int] $seconds = 30) {
  $deadline = (Get-Date).AddSeconds($seconds)
  do {
    $button = Find-Button $window $name
    if ($button) { return $button }
    Start-Sleep -Milliseconds 250
  } while ((Get-Date) -lt $deadline)
  $type = New-Object System.Windows.Automation.PropertyCondition([System.Windows.Automation.AutomationElement]::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
  $buttons = $window.FindAll([System.Windows.Automation.TreeScope]::Descendants, $type)
  Write-Output ("UIA button names while looking for '{0}': {1}" -f $name, (($buttons | ForEach-Object { $_.Current.Name }) -join ' | '))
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

$exe = Join-Path $PWD 'target/release/agentterm.exe'
$data = Join-Path $env:RUNNER_TEMP 'agentterm-native-file-reference'
$project = Join-Path $data 'project'
function Write-Utf8Json([string] $path, [string] $content) {
  # Windows PowerShell 5.1 writes a UTF-8 BOM for -Encoding utf8. Rust
  # serde_json reads these probe files as strict UTF-8, so keep them BOM-free.
  $encoding = New-Object System.Text.UTF8Encoding($false)
  [System.IO.File]::WriteAllText($path, $content, $encoding)
}
New-Item -ItemType Directory -Force -Path $project | Out-Null
[System.IO.File]::WriteAllText((Join-Path $project 'reference-sample.md'), '# native reference', (New-Object System.Text.UTF8Encoding($false)))
$canonical = (Resolve-Path $project).Path
$env:AGENTTERM_DAEMON_DATA_DIR = $data
$env:AGENTTERM_NATIVE_ACCEPTANCE_EXIT = '1'
$env:CLAUDE_CONFIG_DIR = Join-Path $data 'claude'
$env:ANTHROPIC_API_KEY = 'agentterm-native-file-reference'
$env:ANTHROPIC_BASE_URL = 'http://127.0.0.1:18765'
New-Item -ItemType Directory -Force -Path $env:CLAUDE_CONFIG_DIR | Out-Null
$onboarding = @{ hasCompletedOnboarding = $true; theme = 'dark'; customApiKeyResponses = @{ approved = @('file-reference'); rejected = @() }; projects = @{ $canonical = @{ hasTrustDialogAccepted = $true } } } | ConvertTo-Json -Depth 8
Write-Utf8Json (Join-Path $env:CLAUDE_CONFIG_DIR '.claude.json') $onboarding
$projectsJson = @{ schema = 1; projects = @(@{ id = $canonical; name = (Split-Path $canonical -Leaf); path = $canonical }) } | ConvertTo-Json -Depth 5
Write-Utf8Json (Join-Path $data 'agentterm-projects.json') $projectsJson
New-Item -ItemType File -Force -Path (Join-Path $data 'agentterm-projects.json.lock') | Out-Null

$fixture = Start-Process -FilePath 'node' -ArgumentList 'scripts/native-file-reference-fixture.mjs','18765' -WorkingDirectory $PWD -PassThru -WindowStyle Hidden
for ($attempt = 0; $attempt -lt 60; $attempt++) {
  try {
    $tcp = [Net.Sockets.TcpClient]::new('127.0.0.1', 18765)
    $tcp.Dispose()
    break
  } catch {
    if ($attempt -eq 59) { throw 'Claude fixture did not start listening' }
    Start-Sleep -Milliseconds 250
  }
}
$desktop = Start-Process -FilePath $exe -WorkingDirectory (Split-Path $exe) -PassThru
try {
  $window = $null
  $deadline = (Get-Date).AddSeconds(45)
  do { $window = Find-Window 'AgentTerm'; if (-not $window) { Start-Sleep -Milliseconds 250 } } while (-not $window -and (Get-Date) -lt $deadline)
  if (-not $window) { throw 'AgentTerm window not found' }
  Invoke-Button (Wait-Button $window 'Claude Code' 45)
  Invoke-Button (Wait-Button $window '文件' 45)
  Invoke-Button (Wait-Button $window 'reference-sample.md' 45)
  Invoke-Button (Wait-Button $window '引用到当前 Agent' 45)
  Wait-Text $window '已放入当前 Agent 输入区' 30
  Write-Output 'Windows native project-file reference accepted'
  if (-not $desktop.CloseMainWindow()) { throw 'AgentTerm rejected normal close' }
  if (-not $desktop.WaitForExit(30000)) { throw 'AgentTerm did not exit normally' }
  if ($desktop.ExitCode -ne 0) { throw "AgentTerm exited with code $($desktop.ExitCode)" }
} finally {
  if (-not $desktop.HasExited) { Stop-Process -Id $desktop.Id -Force -ErrorAction SilentlyContinue }
  if (-not $fixture.HasExited) { Stop-Process -Id $fixture.Id -Force -ErrorAction SilentlyContinue }
}
