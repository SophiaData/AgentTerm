# Start the debug AgentTerm executable and record whether it stays up.
# This does not create a task, link a session, click a node, or trigger execution.
$ErrorActionPreference = "Stop"
$PSNativeCommandUseErrorActionPreference = $false

$exe = Join-Path (Get-Location) "src-tauri\target\debug\agentterm.exe"
if (-not (Test-Path -LiteralPath $exe)) {
    throw "missing $exe; build the debug binary before this launch check"
}

$root = if ($env:RUNNER_TEMP) { $env:RUNNER_TEMP } else { [System.IO.Path]::GetTempPath() }
$root = Join-Path $root "agentterm-isolated-launch"
$localAppData = Join-Path $root "localappdata"
$appData = Join-Path $root "appdata"
$webview = Join-Path $root "webview"
foreach ($dir in @($root, $localAppData, $appData, $webview)) {
    New-Item -ItemType Directory -Force -Path $dir | Out-Null
}

$env:LOCALAPPDATA = $localAppData
$env:APPDATA = $appData
$env:WEBVIEW2_USER_DATA_FOLDER = $webview

Write-Output "LAUNCH_SESSION id=$([System.Diagnostics.Process]::GetCurrentProcess().SessionId)"
Write-Output "LAUNCH_DATA webview=$webview"
try {
    $who = & query.exe user 2>&1 | Out-String
    Write-Output "LAUNCH_QUERY_USER"
    Write-Output $who
} catch {
    Write-Output "LAUNCH_QUERY_USER unavailable: $($_.Exception.Message)"
}

$stdout = Join-Path $root "stdout.txt"
$stderr = Join-Path $root "stderr.txt"
$proc = $null
try {
    $proc = Start-Process -FilePath $exe -WorkingDirectory (Split-Path -Parent $exe) `
        -PassThru -WindowStyle Normal `
        -RedirectStandardOutput $stdout -RedirectStandardError $stderr
} catch {
    Write-Output "LAUNCH_START_REDIRECT_FAILED $($_.Exception.Message)"
    $proc = Start-Process -FilePath $exe -WorkingDirectory (Split-Path -Parent $exe) `
        -PassThru -WindowStyle Normal
}

$deadline = (Get-Date).AddSeconds(20)
$sawWindow = $false
while ((Get-Date) -lt $deadline) {
    $proc.Refresh()
    if ($proc.HasExited) { break }
    if ($proc.MainWindowHandle -ne [IntPtr]::Zero) {
        $sawWindow = $true
        break
    }
    Start-Sleep -Milliseconds 500
}

$proc.Refresh()
if (-not $proc.HasExited -and $proc.MainWindowHandle -ne [IntPtr]::Zero) {
    $sawWindow = $true
}
$alive = -not $proc.HasExited
$exit = if ($proc.HasExited) { $proc.ExitCode } else { "" }
$hex = if ($proc.HasExited) { "0x{0:X8}" -f ([uint32]($proc.ExitCode -band 0xFFFFFFFF)) } else { "" }
$hwnd = if ($proc.HasExited) { "" } else { $proc.MainWindowHandle }
Write-Output "LAUNCH_RESULT alive=$alive window=$sawWindow hwnd=$hwnd exit=$exit hex=$hex"

foreach ($log in @($stdout, $stderr)) {
    if (Test-Path -LiteralPath $log) {
        Write-Output "---- $(Split-Path -Leaf $log) ----"
        Get-Content -LiteralPath $log -Tail 40
    }
}

if ($alive) {
    & taskkill.exe /T /F /PID $proc.Id | Out-String | Write-Output
    Write-Output "LAUNCH_CHECK process stayed alive. No task was created, no session was linked, no node was clicked, and execution was not triggered."
    exit 0
}

Write-Output "LAUNCH_CHECK process exited. This is not a GUI acceptance."
exit 1
