# Complete the native folder dialog opened by AgentTerm.
# The script is ASCII-only so Windows PowerShell 5.1 does not misread it.
# Exits 0 only after the select button is invoked.
param(
    [Parameter(Mandatory = $true)]
    [string]$Folder
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient
if (-not (Test-Path -LiteralPath $Folder)) {
    New-Item -ItemType Directory -Force -Path $Folder | Out-Null
}

Add-Type @"
using System;
using System.Text;
using System.Collections.Generic;
using System.Runtime.InteropServices;
public class AgentTermWindows {
  public delegate bool EnumProc(IntPtr hWnd, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool EnumWindows(EnumProc lpEnumFunc, IntPtr lParam);
  [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr hWnd, StringBuilder lpString, int nMaxCount);
  [DllImport("user32.dll")] public static extern int GetClassName(IntPtr hWnd, StringBuilder lpString, int nMaxCount);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
  public static List<string> TopLevel() {
    var lines = new List<string>();
    EnumProc callback = (hWnd, lParam) => {
      if (!IsWindowVisible(hWnd)) return true;
      var title = new StringBuilder(512);
      var klass = new StringBuilder(256);
      GetWindowText(hWnd, title, title.Capacity);
      GetClassName(hWnd, klass, klass.Capacity);
      var codes = "";
      foreach (var ch in title.ToString()) codes += ((int)ch).ToString("X4") + ".";
      lines.Add(hWnd.ToInt64().ToString() + "\t" + klass + "\t" + title + "\t" + codes);
      return true;
    };
    EnumWindows(callback, IntPtr.Zero);
    return lines;
  }
}
"@

function Convert-Row($line) {
    $parts = $line -split "`t", 4
    return @{
        Handle = [IntPtr][int64]$parts[0]
        Class = $parts[1]
        Title = $parts[2]
        Codes = $parts[3]
    }
}

$deadline = (Get-Date).AddSeconds(12)
$chosen = $null
while ((Get-Date) -lt $deadline -and -not $chosen) {
    $rows = @([AgentTermWindows]::TopLevel() | ForEach-Object { Convert-Row $_ })
    $dialogs = @($rows | Where-Object {
        $_.Class -eq "#32770" -and $_.Title -and $_.Title -ne "System Properties"
    })
    if ($dialogs.Count -eq 1) {
        $chosen = $dialogs[0]
        break
    }
    Start-Sleep -Milliseconds 400
}

if (-not $chosen) {
    foreach ($line in [AgentTermWindows]::TopLevel()) { Write-Output "WIN $line" }
    Write-Output "DIALOG_NOT_FOUND"
    exit 1
}

Write-Output "DIALOG_HWND $($chosen.Handle.ToInt64()) class=$($chosen.Class) codes=$($chosen.Codes)"
$dialog = [System.Windows.Automation.AutomationElement]::FromHandle($chosen.Handle)
$buttonType = [System.Windows.Automation.ControlType]::Button
$editType = [System.Windows.Automation.ControlType]::Edit
$buttons = $dialog.FindAll(
    [System.Windows.Automation.TreeScope]::Descendants,
    (New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        $buttonType
    ))
)
$edits = $dialog.FindAll(
    [System.Windows.Automation.TreeScope]::Descendants,
    (New-Object System.Windows.Automation.PropertyCondition(
        [System.Windows.Automation.AutomationElement]::ControlTypeProperty,
        $editType
    ))
)
foreach ($button in $buttons) {
    $codes = -join ($button.Current.Name.ToCharArray() | ForEach-Object { '{0:X4}.' -f [int]$_ })
    Write-Output "BUTTON codes=$codes"
}
foreach ($edit in $edits) {
    $codes = -join ($edit.Current.Name.ToCharArray() | ForEach-Object { '{0:X4}.' -f [int]$_ })
    Write-Output "EDIT codes=$codes"
}

$filename = $null
foreach ($edit in $edits) {
    $editName = $edit.Current.Name
    if ($editName -match "File name|Folder") {
        $filename = $edit
        break
    }
}
if (-not $filename -and $edits.Count -gt 0) {
    $filename = $edits.Item($edits.Count - 1)
}
if (-not $filename) {
    Write-Output "FILENAME_EDIT_NOT_FOUND"
    exit 1
}

$valuePattern = $filename.GetCurrentPattern(
    [System.Windows.Automation.ValuePattern]::Pattern
)
$valuePattern.SetValue($Folder)
Write-Output "FILENAME_SET"

$select = $null
foreach ($button in $buttons) {
    $buttonName = $button.Current.Name
    # 9009 62E9 6587 4EF6 5939 is the Chinese label. Select Folder is the English label.
    $codes = -join ($buttonName.ToCharArray() | ForEach-Object { '{0:X4}' -f [int]$_ })
    if ($buttonName -eq "Select Folder" -or $codes -eq "900962E965874EF65939") {
        $select = $button
        break
    }
}
if (-not $select) {
    Write-Output "SELECT_BUTTON_NOT_FOUND"
    exit 1
}
$invoke = $select.GetCurrentPattern(
    [System.Windows.Automation.InvokePattern]::Pattern
)
$invoke.Invoke()
Write-Output "DIALOG_INVOKED"
exit 0
