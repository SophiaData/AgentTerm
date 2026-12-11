# Complete the native folder dialog opened by AgentTerm.
# The script is ASCII-only so Windows PowerShell 5.1 does not misread it.
# Exits 0 only after the select button is invoked.
param(
    [Parameter(Mandatory = $true)]
    [string]$Folder
)

$ErrorActionPreference = "Stop"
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
  [DllImport("user32.dll")] public static extern IntPtr GetDlgItem(IntPtr hDlg, int nIDDlgItem);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr hWnd, int msg, IntPtr wParam, string lParam);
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
# 1148 is the file-name control and 1 is the accept button on a #32770 dialog.
# The visible UIA names were column headers and Search, not Select Folder.
$edit = [AgentTermWindows]::GetDlgItem($chosen.Handle, 1148)
$accept = [AgentTermWindows]::GetDlgItem($chosen.Handle, 1)
Write-Output "DLG_ITEM edit=$($edit.ToInt64()) accept=$($accept.ToInt64())"
if ($edit -eq [IntPtr]::Zero -or $accept -eq [IntPtr]::Zero) {
    Write-Output "DLG_ITEM_MISSING"
    exit 1
}
[void][AgentTermWindows]::SendMessage($edit, 0x000C, [IntPtr]::Zero, $Folder)
[void][AgentTermWindows]::SendMessage($accept, 0x00F5, [IntPtr]::Zero, $null)
$closed = $false
$closeDeadline = (Get-Date).AddSeconds(5)
while ((Get-Date) -lt $closeDeadline) {
    if (-not [AgentTermWindows]::IsWindowVisible($chosen.Handle)) {
        $closed = $true
        break
    }
    Start-Sleep -Milliseconds 200
}
if (-not $closed) {
    Write-Output "DIALOG_STILL_OPEN"
    exit 1
}
Write-Output "DIALOG_CLOSED"
exit 0
