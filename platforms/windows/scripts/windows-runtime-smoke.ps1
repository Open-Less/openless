param(
  [string]$ExePath = "",
  [int]$StartupTimeoutSeconds = 12,
  [switch]$RequireCredentials,
  [string]$CredentialsPath
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot 'windows-smoke.ps1')

Invoke-OpenLessSmoke $ExePath {
  param($smoke)
  if ($RequireCredentials -or $CredentialsPath) {
    Set-SmokeCredentials $smoke $CredentialsPath 'volcengine' -RequireArk:$RequireCredentials
  }
  $process = Start-SmokeDesktop $smoke $StartupTimeoutSeconds
  Start-Sleep -Seconds 4
  $process.Refresh()
  if ($process.HasExited -or -not $process.Responding) {
    throw "OpenLess exited during startup or is not responding."
  }
  Write-Host "[ok] Process responding, keyboard hook installed. pid=$($process.Id)"
}
Write-Host "Runtime smoke passed."
