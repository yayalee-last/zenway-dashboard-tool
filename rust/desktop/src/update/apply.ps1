# Windows PowerShell 5.1. Only the parent and this particular staging directory
# participate. Never rename or recursively delete an installation directory.
$ErrorActionPreference = 'Stop'
$stage = [IO.Path]::GetFullPath($PSScriptRoot)
$root = [IO.Path]::GetDirectoryName($stage)
$launch = [IO.Path]::Combine($root, 'ZentaoWidget.exe')
$files = @('zentao-mcp.exe', 'ZentaoWidget.exe', 'rust-package.json')
$parentExited = $false
$preserve = $false
$ownStage = $false

function Write-UpdateLog([string]$message) {
  try { [IO.File]::AppendAllText($env:ZT_UPDATE_LOG, ((Get-Date).ToString('o') + ' ' + $message + [Environment]::NewLine)) } catch {}
}

function Assert-Regular([string]$path) {
  $attributes = [IO.File]::GetAttributes($path)
  if ($attributes -band ([IO.FileAttributes]::ReparsePoint -bor [IO.FileAttributes]::Directory)) {
    throw 'Expected a regular file.'
  }
}

function Get-UpdateFileHash([string]$path) {
  $stream = [IO.File]::OpenRead($path)
  try {
    $sha = [Security.Cryptography.SHA256]::Create()
    try { return [BitConverter]::ToString($sha.ComputeHash($stream)).Replace('-', '') }
    finally { $sha.Dispose() }
  } finally { $stream.Dispose() }
}

function Test-PackageHashes([string]$dir) {
  $marker = [IO.Path]::Combine($dir, 'rust-package.json')
  $bytes = [IO.File]::ReadAllBytes($marker)
  $sha = [Security.Cryptography.SHA256]::Create()
  try { $hash = [BitConverter]::ToString($sha.ComputeHash($bytes)).Replace('-', '') } finally { $sha.Dispose() }
  if ($hash -ne $env:ZT_MARKER_HASH) { throw 'Package identity changed.' }
  $package = [Text.Encoding]::UTF8.GetString($bytes) | ConvertFrom-Json
  if ((Get-UpdateFileHash ([IO.Path]::Combine($dir, 'ZentaoWidget.exe'))) -ne $package.desktopSha256 -or
      (Get-UpdateFileHash ([IO.Path]::Combine($dir, 'zentao-mcp.exe'))) -ne $package.mcpSha256) {
    throw 'Package SHA-256 mismatch.'
  }
}

function Start-Widget {
  $info = New-Object Diagnostics.ProcessStartInfo
  $info.FileName = $launch
  $info.WorkingDirectory = $root
  $info.UseShellExecute = $false
  $info.WindowStyle = [Diagnostics.ProcessWindowStyle]::Normal
  foreach ($key in @('ZT_PARENT_PID', 'ZT_MARKER_HASH', 'ZT_UPDATE_LOG')) { $info.EnvironmentVariables.Remove($key) }
  return [Diagnostics.Process]::Start($info)
}

try {
  if ([IO.Path]::GetFileName($stage) -notmatch '^\.zentao-update-[A-Za-z0-9]+$' -or
      ([IO.File]::GetAttributes($stage) -band [IO.FileAttributes]::ReparsePoint) -or
      ([IO.File]::GetAttributes($root) -band [IO.FileAttributes]::ReparsePoint)) {
    throw 'Unexpected staging directory.'
  }
  $parentProcess = [Diagnostics.Process]::GetProcessById([int]$env:ZT_PARENT_PID)
  if ([IO.Path]::GetFullPath($parentProcess.MainModule.FileName) -ne $launch) { throw 'Unexpected parent process.' }
  foreach ($name in $files) {
    Assert-Regular ([IO.Path]::Combine($root, $name))
    Assert-Regular ([IO.Path]::Combine($stage, $name))
    if ([IO.File]::Exists([IO.Path]::Combine($stage, $name + '.bak'))) { throw 'Backup already exists.' }
  }
  Test-PackageHashes $stage
  $ownStage = $true
  [IO.File]::WriteAllText([IO.Path]::Combine($stage, 'ready'), 'ready')
  if (-not $parentProcess.WaitForExit(30000)) { throw 'Timed out waiting for the parent process.' }
  $parentExited = $true

  foreach ($name in $files) {
    $source = [IO.Path]::Combine($stage, $name)
    $target = [IO.Path]::Combine($root, $name)
    Assert-Regular $source
    Assert-Regular $target
    [IO.File]::Replace($source, $target, $source + '.bak')
  }
  Test-PackageHashes $root
  $widget = Start-Widget
  if ($widget.WaitForExit(1500)) { throw 'Updated widget exited during startup.' }
  Write-UpdateLog 'Update applied successfully.'
  exit 0
} catch {
  Write-UpdateLog ('Update failed: ' + $_.Exception.Message)
  if ($parentExited) {
    foreach ($name in $files) {
      $backup = [IO.Path]::Combine($stage, $name + '.bak')
      if (-not [IO.File]::Exists($backup)) { continue }
      $target = [IO.Path]::Combine($root, $name)
      try {
        Assert-Regular $backup
        if ([IO.File]::Exists($target)) {
          [IO.File]::Replace($backup, $target, [IO.Path]::Combine($stage, $name + '.failed'))
        } else {
          [IO.File]::Move($backup, $target)
        }
      } catch {
        $preserve = $true
        Write-UpdateLog ('Rollback failed, backup retained in ' + $stage + ': ' + $_.Exception.Message)
      }
    }
    if (-not $preserve) {
      Write-UpdateLog 'Previous version restored.'
      try { $null = Start-Widget } catch { Write-UpdateLog 'Could not restart the previous version.' }
    }
  }
  exit 1
} finally {
  if ($ownStage -and -not $preserve) {
    try {
      foreach ($name in $files) {
        $path = [IO.Path]::Combine($stage, $name)
        [IO.File]::Delete($path)
        [IO.File]::Delete($path + '.bak')
        [IO.File]::Delete($path + '.failed')
      }
      [IO.File]::Delete([IO.Path]::Combine($stage, 'ready'))
      [IO.File]::Delete($PSCommandPath)
      [IO.Directory]::Delete($stage, $false)
    } catch { Write-UpdateLog 'Staging cleanup incomplete.' }
  }
}
