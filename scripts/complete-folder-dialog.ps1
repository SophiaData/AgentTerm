# Complete the native "选择项目文件夹" dialog opened by AgentTerm.
# Prints what was found. Exits 0 only after the select button is invoked.
param(
    [Parameter(Mandatory = $true)]
    [string]$Folder
)

$ErrorActionPreference = "Stop"
Add-Type -AssemblyName UIAutomationClient

if (-not (Test-Path -LiteralPath $Folder)) {
    New-Item -ItemType Directory -Force -Path $Folder | Out-Null
}

$root = [System.Windows.Automation.AutomationElement]::RootElement
$deadline = (Get-Date).AddSeconds(12)
$dialog = $null
$windows = $null
while ((Get-Date) -lt $deadline -and -not $dialog) {
    $windows = $root.FindAll(
        [System.Windows.Automation.TreeScope]::Children,
        [System.Windows.Automation.Condition]::TrueCondition
    )
    foreach ($window in $windows) {
        if ($window.Current.Name -eq "选择项目文件夹") {
            $dialog = $window
            break
        }
    }
    if (-not $dialog) { Start-Sleep -Milliseconds 400 }
}

if (-not $dialog) {
    foreach ($window in $windows) { Write-Output "WINDOW $($window.Current.Name)" }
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
    $editName = $edit.Current.Name
    if ($editName -match "文件名|File name|Folder") {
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

$valuePattern = $filename.GetCurrentPattern([System.Windows.Automation.ValuePattern]::Pattern)
$valuePattern.SetValue($Folder)
Write-Output "FILENAME_SET $Folder"

$select = $null
foreach ($button in $buttons) {
    $buttonName = $button.Current.Name
    if ($buttonName -match "选择文件夹|Select Folder") {
        $select = $button
        break
    }
}
if (-not $select) {
    Write-Output "SELECT_BUTTON_NOT_FOUND"
    exit 1
}
$invoke = $select.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern)
$invoke.Invoke()
Write-Output "DIALOG_INVOKED $($select.Current.Name)"
exit 0
