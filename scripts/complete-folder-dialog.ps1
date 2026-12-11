# Complete the native folder dialog opened by AgentTerm.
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
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr hWnd, EnumProc lpEnumFunc, IntPtr lParam);
  [DllImport("user32.dll")] public static extern int GetWindowText(IntPtr hWnd, StringBuilder lpString, int nMaxCount);
  [DllImport("user32.dll")] public static extern int GetClassName(IntPtr hWnd, StringBuilder lpString, int nMaxCount);
  [DllImport("user32.dll")] public static extern bool IsWindowVisible(IntPtr hWnd);
  public static List<string> Dump(IntPtr parent) {
    var lines = new List<string>();
    EnumProc callback = (hWnd, lParam) => {
      if (!IsWindowVisible(hWnd)) return true;
      var title = new StringBuilder(512);
      var klass = new StringBuilder(256);
      GetWindowText(hWnd, title, title.Capacity);
      GetClassName(hWnd, klass, klass.Capacity);
      lines.Add("WIN class=" + klass + " name=" + title);
      return true;
    };
    if (parent == IntPtr.Zero) EnumWindows(callback, IntPtr.Zero);
    else EnumChildWindows(parent, callback, IntPtr.Zero);
    return lines;
  }
}
"@

function Write-VisibleWindows {
    foreach ($line in [AgentTermWindows]::Dump([IntPtr]::Zero)) {
        Write-Output $line
    }
}

$root = [System.Windows.Automation.AutomationElement]::RootElement
$deadline = (Get-Date).AddSeconds(12)
$dialog = $null
$seen = $false
while ((Get-Date) -lt $deadline -and -not $dialog) {
    foreach ($line in [AgentTermWindows]::Dump([IntPtr]::Zero)) {
        if ($line -like "*name=选择项目文件夹*") { $seen = $true }
    }
    if ($seen) {
        $dialog = $root.FindFirst(
            [System.Windows.Automation.TreeScope]::Children,
            (New-Object System.Windows.Automation.PropertyCondition(
                [System.Windows.Automation.AutomationElement]::NameProperty,
                "选择项目文件夹"
            ))
        )
    }
    if (-not $dialog) {
        $seen = $false
        Start-Sleep -Milliseconds 400
    }
}

if (-not $dialog) {
    Write-VisibleWindows
    Write-Output "DIALOG_NOT_FOUND"
    exit 1
}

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
foreach ($button in $buttons) { Write-Output "BUTTON $($button.Current.Name)" }
foreach ($edit in $edits) { Write-Output "EDIT $($edit.Current.Name)" }

$filename = $null
foreach ($edit in $edits) {
    if ($edit.Current.Name -match "文件名|File name|Folder") {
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
Write-Output "FILENAME_SET $Folder"

$select = $null
foreach ($button in $buttons) {
    if ($button.Current.Name -match "选择文件夹|Select Folder") {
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
Write-Output "DIALOG_INVOKED $($select.Current.Name)"
exit 0
