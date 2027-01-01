param(
  [string]$ExePath = "",
  [int]$TimeoutSeconds = 30
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot 'windows-smoke.ps1')

function Invoke-PrivacyAttempt($Smoke, $Consent) {
  $capture = 'phase=capture_open ok=true'
  $denied = '\[microphone\] recording access: (Denied|Restricted)'
  $expected = if ($Consent -eq 'Deny') { $denied } else { $capture }
  $forbidden = if ($Consent -eq 'Deny') { $capture } else { $denied }
  $Smoke.Log = Join-Path $env:TEMP "microphone-$Consent.log"
  $desktop = Start-SmokeDesktop $Smoke
  try {
    Invoke-SmokeCommand $Smoke $desktop '--toggle-dictation'
    if (-not (Wait-LogPattern $Smoke.Log $expected $TimeoutSeconds)) {
      throw "Microphone $Consent did not produce the expected permission or capture outcome."
    }
    if ($Consent -eq 'Allow') { Invoke-SmokeCommand $Smoke $desktop '--cancel' }
    if ($desktop.HasExited -or (Get-Content -LiteralPath $Smoke.Log -Raw -Encoding UTF8) -match $forbidden) {
      throw "Unexpected recording outcome for microphone $Consent."
    }
  } finally {
    Stop-SmokeProcess $desktop
  }
}

Assert-DisposableSmokeAccount
Invoke-OpenLessSmoke $ExePath {
  param($smoke)
  # Only use pre-existing consent keys in a disposable profile. Removing an
  # entire key could discard unrelated activity recorded during the probe.
  $mic = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\CapabilityAccessManager\ConsentStore\microphone'
  $previous = @{}
  foreach ($key in @($mic, "$mic\NonPackaged")) {
    $previous[$key] = Get-ItemPropertyValue -LiteralPath $key -Name Value
    if ($previous[$key] -notin @('Allow', 'Deny')) { throw "Unknown initial privacy setting at $key." }
  }
  try {
    foreach ($consent in @('Deny', 'Allow')) {
      foreach ($key in $previous.Keys) {
        Set-ItemProperty -LiteralPath $key -Name Value -Value $consent
      }
      Invoke-PrivacyAttempt $smoke $consent
    }
  } finally {
    foreach ($key in $previous.Keys) {
      Set-ItemProperty -LiteralPath $key -Name Value -Value $previous[$key]
      if ((Get-ItemPropertyValue -LiteralPath $key -Name Value) -cne $previous[$key]) {
        throw "Failed to restore consent at $key."
      }
    }
  }
}
Write-Host "Windows microphone privacy smoke passed."
