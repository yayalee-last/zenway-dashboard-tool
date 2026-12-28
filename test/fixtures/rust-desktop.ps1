param([Parameter(Mandatory=$true)][int]$AppId, [ValidateSet('ball','panel')][string]$Mode)
# Interact only with windows owned by this fixture. Never send global mouse or key input.
$ErrorActionPreference = 'Stop'
[Console]::OutputEncoding = New-Object Text.UTF8Encoding($false)
Add-Type -AssemblyName UIAutomationClient,UIAutomationTypes
$ui = [System.Windows.Automation.AutomationElement]
$owner = [System.Windows.Automation.PropertyCondition]::new($ui::ProcessIdProperty, $AppId)
function Find-WidgetControl([string]$Selector) {
  $windows = $ui::RootElement.FindAll([System.Windows.Automation.TreeScope]::Children, $owner)
  foreach ($w in $windows) {
    if ($Selector.StartsWith('#')) {
      $condition = [System.Windows.Automation.PropertyCondition]::new($ui::AutomationIdProperty, $Selector.Substring(1))
    } elseif ($Selector.StartsWith('@')) {
      $condition = [System.Windows.Automation.PropertyCondition]::new($ui::ControlTypeProperty, [System.Windows.Automation.ControlType]::Button)
    } else {
      $condition = [System.Windows.Automation.PropertyCondition]::new($ui::ControlTypeProperty, [System.Windows.Automation.ControlType]::Text)
    }
    foreach ($control in $w.FindAll([System.Windows.Automation.TreeScope]::Descendants, $condition)) {
      if ($Selector.StartsWith('#') -or $control.Current.Name -like ('*'+$Selector.TrimStart('@')+'*')) {
        return $control
      }
    }
  }
}
function Wait-WidgetControl([string]$Selector) {
  $limit = [DateTime]::UtcNow.AddSeconds(8)
  do {
    try {
      $control = Find-WidgetControl $Selector
      if ($control -and $control.Current.IsEnabled) { return $control }
    } catch [System.Windows.Automation.ElementNotAvailableException] {}
    Start-Sleep -Milliseconds 150
  } while ([DateTime]::UtcNow -lt $limit)
  throw "Missing widget control $Selector"
}
function Invoke-WidgetControl([string]$Selector) {
  $control = Wait-WidgetControl $Selector
  $control.GetCurrentPattern([System.Windows.Automation.InvokePattern]::Pattern).Invoke()
  Start-Sleep -Milliseconds 180
}
if ($Mode -eq 'panel') {
  $null = Wait-WidgetControl 'fixture-task'
  Invoke-WidgetControl '#btn-set'
  $null = Wait-WidgetControl '@AI 接入'
  Invoke-WidgetControl '#btn-test'
  $null = Wait-WidgetControl '连上了'
  Invoke-WidgetControl '#btn-save'
  $null = Wait-WidgetControl 'fixture-bug'
  $previous = (Wait-WidgetControl '@开始').GetRuntimeId() -join ','
  Invoke-WidgetControl '#btn-refresh'
  # Refresh replaces the list. Never invoke a stale control or replay a write.
  $deadline = [DateTime]::UtcNow.AddSeconds(8)
  while (((Wait-WidgetControl '@开始').GetRuntimeId() -join ',') -eq $previous) {
    if ([DateTime]::UtcNow -ge $deadline) { throw 'Refresh did not replace the task row' }
    Start-Sleep -Milliseconds 120
  }
  $null = Wait-WidgetControl 'fixture-task'
  Invoke-WidgetControl '@开始'
  Invoke-WidgetControl '#tm-cancel'
  Invoke-WidgetControl '@开始'
  Invoke-WidgetControl '#tm-ok'
  $null = Wait-WidgetControl '进行中'
} else {
  Invoke-WidgetControl '@fixture-task'
  $null = Wait-WidgetControl 'fixture-description'
  Invoke-WidgetControl '@sample.txt'
  Invoke-WidgetControl '@sample.txt'
  Invoke-WidgetControl '#dt-back'
  Invoke-WidgetControl '#btn-hide'
  Invoke-WidgetControl '@fixture-bug'
  $null = Wait-WidgetControl 'fixture-steps'
  Invoke-WidgetControl '@comment.mp4'
  Invoke-WidgetControl '@comment.mp4'
  Invoke-WidgetControl '#dt-back'
  Invoke-WidgetControl '#btn-hide'
  # This task is fourth in the preview. Only the current member finishes.
  Invoke-WidgetControl '@fixture-team'
  Invoke-WidgetControl '@完成我的分工'
  Invoke-WidgetControl '#tm-ok'
  $null = Wait-WidgetControl 'fixture-task'
}
Write-Output "Verified $Mode"
