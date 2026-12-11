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
  [DllImport("user32.dll")] public static extern int GetDlgCtrlID(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool EnumChildWindows(IntPtr hWnd, EnumProc lpEnumFunc, IntPtr lParam);
  [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hWnd);
  [DllImport("user32.dll", CharSet = CharSet.Unicode)] public static extern IntPtr SendMessage(IntPtr hWnd, int msg, IntPtr wParam, string lParam);
  [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "SendMessage")] public static extern int GetText(IntPtr hWnd, int msg, int wParam, StringBuilder lParam);
  public static List<string> Children(IntPtr parent) {
    var lines = new List<string>();
    EnumProc callback = null;
    callback = (hWnd, lParam) => {
      var klass = new StringBuilder(256);
      GetClassName(hWnd, klass, klass.Capacity);
      lines.Add(hWnd.ToInt64().ToString() + "\t" + GetDlgCtrlID(hWnd).ToString() + "\t" + klass);
      return true;
    };
    EnumChildWindows(parent, callback, IntPtr.Zero);
    return lines;
  }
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
$children = @([AgentTermWindows]::Children($chosen.Handle) | ForEach-Object {
    $parts = $_ -split "`t", 3
    [pscustomobject]@{
        Handle = [IntPtr][int64]$parts[0]
        Id = [int]$parts[1]
        Class = $parts[2]
    }
})
foreach ($child in $children) {
    if ($child.Class -match "Edit|ComboBox|Button") {
        Write-Output "CHILD id=$($child.Id) class=$($child.Class) hwnd=$($child.Handle.ToInt64())"
    }
}
$combo = $children | Where-Object { $_.Class -eq "ComboBox" } | Select-Object -Last 1
$edit = $null
if ($combo) {
    $edit = $children | Where-Object { $_.Class -eq "Edit" -and $_.Id -eq $combo.Id } | Select-Object -First 1
}
if (-not $edit) {
    $edit = $children | Where-Object { $_.Id -eq 1148 -and $_.Class -eq "Edit" } | Select-Object -First 1
}
$accept = $children | Where-Object { $_.Id -eq 1 -and $_.Class -eq "Button" } | Select-Object -First 1
if (-not $edit -or -not $accept) {
    Write-Output "DLG_ITEM_MISSING edit=$([bool]$edit) accept=$([bool]$accept)"
    exit 1
}
Write-Output "DLG_ITEM edit=$($edit.Handle.ToInt64()) class=$($edit.Class) accept=$($accept.Handle.ToInt64())"
[void][AgentTermWindows]::SendMessage($edit.Handle, 0x000C, [IntPtr]::Zero, $Folder)
$readBack = New-Object System.Text.StringBuilder 4096
[void][AgentTermWindows]::GetText($edit.Handle, 0x000D, $readBack.Capacity, $readBack)
$applied = $readBack.ToString()
if ($applied -eq $Folder) {
    Write-Output "PATH_APPLIED filename-text-is-not-the-selected-folder"
} else {
    Write-Output "PATH_NOT_APPLIED length=$($applied.Length)"
}
# A folder picker returns the folder it is showing. Navigate there, then accept.
Add-Type -AssemblyName System.Windows.Forms
$foreground = [AgentTermWindows]::SetForegroundWindow($chosen.Handle)
Write-Output "FOREGROUND $foreground"
if (-not $foreground) {
    $cancel = $children | Where-Object { $_.Id -eq 2 -and $_.Class -eq "Button" } | Select-Object -First 1
    if ($cancel) {
        [void][AgentTermWindows]::SendMessage($cancel.Handle, 0x00F5, [IntPtr]::Zero, $null)
        Write-Output "DIALOG_CANCELLED"
    }
    Write-Output "PREPARED_FOLDER_NOT_SELECTED"
    exit 1
}
Start-Sleep -Milliseconds 300
[System.Windows.Forms.SendKeys]::SendWait("%d")
Start-Sleep -Milliseconds 200
[System.Windows.Forms.SendKeys]::SendWait("^a")
[System.Windows.Forms.SendKeys]::SendWait($Folder)
[System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
Start-Sleep -Milliseconds 1000
Write-Output "ADDRESS_SENT"
if (-not [AgentTermWindows]::IsWindowVisible($chosen.Handle)) {
    Write-Output "DIALOG_CLOSED_BY_NAVIGATION"
    exit 0
}
[void][AgentTermWindows]::SendMessage($accept.Handle, 0x00F5, [IntPtr]::Zero, $null)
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
