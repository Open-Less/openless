<#
.SYNOPSIS
Build and exercise an isolated Windows verification desktop.
.DESCRIPTION
-Build uses the local Cargo workflow. Reuse that executable with the standalone
scripts or supply -ExePath for a matching verification build. Real ASR uses a
read-only -CredentialsPath fixture with providers.asr.volcengine.appKey and
accessKey, and optionally providers.llm.ark.apiKey. It requires Python 3.
Microphone privacy and clipboard probes require a disposable desktop account
with clipboard sharing disabled. To run only the runtime probe on a personal
desktop use -SkipPrivacy -SkipHotkey -SkipRealAsr.
#>
param(
  [string]$ExePath = "",
  [string]$Phrase = "OpenLess Windows regression suite phrase. OpenLess Windows regression suite phrase.",
  [ValidateSet("notepad", "browser", "win32edit")]
  [string[]]$Targets = @("notepad", "browser"),
  [string]$CredentialsPath,
  [switch]$Build,
  [switch]$SkipRuntime,
  [switch]$SkipHotkey,
  [switch]$SkipRealAsr,
  [switch]$SkipPrivacy,
  [switch]$DebugHotkeyEvents
)

$ErrorActionPreference = "Stop"

. (Join-Path $PSScriptRoot 'windows-smoke.ps1')

function Invoke-Step($Name, [scriptblock]$Block) {
  Write-Host ""
  Write-Host "== $Name =="
  $start = Get-Date
  try {
    & $Block
    $elapsed = [int]((Get-Date) - $start).TotalSeconds
    Write-Host "[ok] $Name (${elapsed}s)"
  } catch {
    $elapsed = [int]((Get-Date) - $start).TotalSeconds
    Write-Host "[fail] $Name (${elapsed}s)"
    throw
  }
}

function Invoke-Script($Path, [hashtable]$Parameters = @{}) {
  $resolved = (Resolve-Path $Path).Path
  & $resolved @Parameters
}

function Test-PowerShellSyntax($Path) {
  $tokens = $null
  $errors = $null
  [System.Management.Automation.Language.Parser]::ParseFile(
    (Resolve-Path $Path).Path,
    [ref]$tokens,
    [ref]$errors
  ) | Out-Null
  if ($errors.Count) {
    throw ($errors | Out-String)
  }
}

$scriptsToParse = @(
  "windows-smoke.ps1",
  "windows-smoke-credentials.ps1",
  "windows-runtime-smoke.ps1",
  "windows-hotkey-os-hook-smoke.ps1",
  "windows-real-asr-insertion-smoke.ps1",
  "windows-microphone-privacy-smoke.ps1"
)

Write-Host "OpenLess Windows smoke suite"
if ($SkipRuntime -and $SkipHotkey -and $SkipRealAsr -and $SkipPrivacy) {
  throw "Select at least one smoke test."
}
if (-not ($SkipPrivacy -and $SkipHotkey -and $SkipRealAsr)) { Assert-DisposableSmokeAccount }
if ($Build -and $ExePath) { throw "Use -Build or supply a verification executable, not both." }

Invoke-Step "PowerShell syntax" {
  foreach ($script in $scriptsToParse) {
    Test-PowerShellSyntax (Join-Path $PSScriptRoot $script)
  }
}

if ($Build) {
  Invoke-Step "Windows verification build" {
    & node (Join-Path $PSScriptRoot "windows-smoke-build.mjs")
    if ($LASTEXITCODE -ne 0) { throw "Windows verification build failed." }
  }
}
$ExePath = Resolve-SmokeExecutable $ExePath

if (-not $SkipRuntime) {
  Invoke-Step "Runtime smoke" {
    Invoke-Script (Join-Path $PSScriptRoot "windows-runtime-smoke.ps1") @{
      ExePath = $ExePath
    }
  }
}

if (-not $SkipHotkey) {
  Invoke-Step "OS hotkey smoke" {
    Invoke-Script (Join-Path $PSScriptRoot "windows-hotkey-os-hook-smoke.ps1") @{
      ExePath = $ExePath
    }
  }
}

if (-not $SkipRealAsr) {
  foreach ($target in $Targets) {
    Invoke-Step "Real ASR direct insertion: $target" {
      $parameters = @{
        ExePath = $ExePath
        Target = $target
        Phrase = $Phrase
        CredentialsPath = $CredentialsPath
      }
      if ($DebugHotkeyEvents) {
        $parameters.DebugHotkeyEvents = $true
      }
      Invoke-Script (Join-Path $PSScriptRoot "windows-real-asr-insertion-smoke.ps1") $parameters
    }
  }
}

if (-not $SkipPrivacy) {
  Invoke-Step "Microphone privacy deny/restore" {
    Invoke-Script (Join-Path $PSScriptRoot "windows-microphone-privacy-smoke.ps1") @{
      ExePath = $ExePath
    }
  }
}

Write-Host "Windows smoke suite passed."
