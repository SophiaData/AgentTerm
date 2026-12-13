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
  [DllImport("user32.dll")] public static extern IntPtr SetFocus(IntPtr hWnd);
  [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr hWnd, int msg, IntPtr wParam, IntPtr lParam);
  [DllImport("user32.dll", CharSet = CharSet.Unicode, EntryPoint = "GetWindowText")] public static extern int GetWindowTextW(IntPtr hWnd, StringBuilder lpString, int nMaxCount);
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
  public static List<string> ChildLabels(IntPtr parent) {
    var lines = new List<string>();
    EnumProc callback = (hWnd, lParam) => {
      var klass = new StringBuilder(128);
      var title = new StringBuilder(512);
      GetClassName(hWnd, klass, klass.Capacity);
      GetWindowTextW(hWnd, title, title.Capacity);
      var text = title.ToString();
      if (text.Length > 0) lines.Add(klass + "\t" + text);
      return true;
    };
    EnumChildWindows(parent, callback, IntPtr.Zero);
    return lines;
  }
  public static void PressEnter(IntPtr hWnd) {
    SetFocus(hWnd);
    PostMessage(hWnd, 0x0100, (IntPtr)0x0D, IntPtr.Zero);
    PostMessage(hWnd, 0x0101, (IntPtr)0x0D, IntPtr.Zero);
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
    Write-Output "PATH_APPLIED"
} else {
    Write-Output "PATH_NOT_APPLIED length=$($applied.Length)"
}
# The previous Enter closed the dialog while it was still showing Documents.
# Navigate with the address bar, read the shown folder, then press the accept
# button that closed the dialog before. If it stays open, close it explicitly.
function Write-Locations($handle) {
    foreach ($label in [AgentTermWindows]::ChildLabels($handle)) {
        if ($label -match "project|Documents|temp|:[\\/]") {
            Write-Output "LOCATION $label"
        }
    }
}
Add-Type -AssemblyName System.Windows.Forms
$foreground = [AgentTermWindows]::SetForegroundWindow($chosen.Handle)
Write-Output "FOREGROUND $foreground"
function Send-Address {
    param($FolderPath, $IsForeground)
    if (-not $IsForeground) { return }
    $keys = {
        param($Path)
        Add-Type -AssemblyName System.Windows.Forms
        Start-Sleep -Milliseconds 300
        [System.Windows.Forms.SendKeys]::SendWait("%d")
        Start-Sleep -Milliseconds 200
        [System.Windows.Forms.SendKeys]::SendWait("^a")
        [System.Windows.Forms.SendKeys]::SendWait($Path)
        [System.Windows.Forms.SendKeys]::SendWait("{ENTER}")
    }
    $job = Start-Job -ScriptBlock $keys -ArgumentList $FolderPath
    if (Wait-Job $job -Timeout 8) {
        Write-Output "ADDRESS_ENTER"
    } else {
        Stop-Job $job
        Write-Output "ADDRESS_TIMEOUT"
    }
    Remove-Job $job -Force
}
Send-Address $Folder $foreground
if (-not [AgentTermWindows]::IsWindowVisible($chosen.Handle)) {
    Write-Output "DIALOG_CLOSED_BY_NAVIGATION"
    exit 0
}
Write-Locations $chosen.Handle
$navigated = @([AgentTermWindows]::ChildLabels($chosen.Handle) | Where-Object { $_ -like "*$Folder*" })
if ($navigated.Count -eq 0 -and [AgentTermWindows]::IsWindowVisible($chosen.Handle)) {
    Write-Output "NAVIGATION_RETRY"
    Send-Address $Folder $foreground
    Start-Sleep -Milliseconds 400
    Write-Locations $chosen.Handle
    $navigated = @([AgentTermWindows]::ChildLabels($chosen.Handle) | Where-Object { $_ -like "*$Folder*" })
}
if ($navigated.Count -gt 0) { Write-Output "NAVIGATED" } else { Write-Output "NAVIGATION_FAILED" }
if ($navigated.Count -eq 0) {
    $cancel = $children | Where-Object { $_.Id -eq 2 -and $_.Class -eq "Button" } | Select-Object -First 1
    if ($cancel) {
        [void][AgentTermWindows]::SendMessage($cancel.Handle, 0x00F5, [IntPtr]::Zero, $null)
    }
    [void][AgentTermWindows]::PostMessage($chosen.Handle, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 400
    Write-Output "DIALOG_CANCELLED_WITHOUT_FOLDER"
    exit 1
}
$acceptNow = $null
foreach ($row in [AgentTermWindows]::Children($chosen.Handle)) {
    $parts = $row -split "`t", 3
    if ($parts.Length -ge 3 -and $parts[1] -eq "1" -and $parts[2] -eq "Button") {
        $acceptNow = [IntPtr][int64]$parts[0]
        break
    }
}
if (-not $acceptNow) {
    Write-Output "ACCEPT_MISSING"
    exit 1
}
try {
    [void][AgentTermWindows]::SendMessage($acceptNow, 0x00F5, [IntPtr]::Zero, $null)
    Write-Output "ACCEPT_CLICKED"
} catch {
    Write-Output "ACCEPT_FAILED $($_.Exception.Message)"
    exit 1
}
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
    $cancel = $children | Where-Object { $_.Id -eq 2 -and $_.Class -eq "Button" } | Select-Object -First 1
    if ($cancel) {
        [void][AgentTermWindows]::SendMessage($cancel.Handle, 0x00F5, [IntPtr]::Zero, $null)
    }
    [void][AgentTermWindows]::PostMessage($chosen.Handle, 0x0010, [IntPtr]::Zero, [IntPtr]::Zero)
    Start-Sleep -Milliseconds 500
    if ([AgentTermWindows]::IsWindowVisible($chosen.Handle)) {
        Write-Output "DIALOG_STILL_OPEN"
        exit 1
    }
    Write-Output "DIALOG_FORCE_CLOSED"
    exit 0
}
Write-Output "DIALOG_CLOSED"
exit 0
