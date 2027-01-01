. (Join-Path $PSScriptRoot 'windows-smoke-credentials.ps1')

# Shared by the suite and by each standalone probe. Never start an unknown
# executable to ask which installation it owns, even with --cancel.
function Resolve-SmokeExecutable([string]$Path) {
  if ([string]::IsNullOrWhiteSpace($Path)) {
    $Path = Join-Path $PSScriptRoot "../../../target/verify-openless/windows-smoke/debug/openless.exe"
  }
  if (-not (Test-Path -LiteralPath $Path -PathType Leaf)) {
    throw "Missing verification build. Run windows-smoke-suite.ps1 -Build."
  }
  return (Get-Item -LiteralPath $Path).FullName
}

function Read-SmokeIdentity([IO.Stream]$Binary) {
  # Both build constants are embedded as UTF-8 by crates/build-support. Retain
  # enough overlap for a constant split across reads, including its full UUID.
  $uuid = '[0-9a-f]{8}-(?:[0-9a-f]{4}-){3}[0-9a-f]{12}'
  $ids = @{}
  $directories = @{}
  $buffer = New-Object byte[] 1048576
  $tail = ""
  $verificationDiagnostics = $false
  while (($length = $Binary.Read($buffer, 0, $buffer.Length)) -gt 0) {
    $text = $tail + [Text.Encoding]::ASCII.GetString($buffer, 0, $length)
    # Earlier verify builds still applied the signed-in user's IME setting.
    if ($text.Contains('[microphone] recording access: ')) { $verificationDiagnostics = $true }
    foreach ($match in [regex]::Matches($text, "com\.openless\.verify\.($uuid)")) {
      $ids[$match.Groups[1].Value] = $true
    }
    foreach ($match in [regex]::Matches($text, "OpenLess Verify ($uuid)")) {
      $directories[$match.Groups[1].Value] = $true
    }
    $tail = $text.Substring([Math]::Max(0, $text.Length - 64))
  }
  $id = @($ids.Keys)[0]
  if (-not $verificationDiagnostics -or $ids.Count -ne 1 -or $directories.Count -ne 1 -or -not $directories.ContainsKey($id)) {
    throw "Refusing executable without a unique, matching OpenLess verification identity."
  }
  return [pscustomobject]@{ Bundle = "com.openless.verify.$id"; Directory = "OpenLess Verify $id" }
}

function Test-DisposableAccount($Account, $Sid, $RunnerEnvironment) {
  return ($Account.Name -eq 'WDAGUtilityAccount' -and $Sid.EndsWith('-504')) -or
    ($Account.Name -eq 'runneradmin' -and $RunnerEnvironment -eq 'github-hosted') -or
    ($Account.Description -ceq 'OpenLess disposable smoke account')
}

function Assert-DisposableSmokeAccount {
  # Redirecting folders does not isolate HKCU, WinRT, or the clipboard. Use a disposable
  # Windows Sandbox, hosted CI runner or explicitly provisioned local test user.
  $user = [Security.Principal.WindowsIdentity]::GetCurrent()
  $sid = $user.User.Value
  $account = Get-CimInstance Win32_UserAccount -Filter "SID='$sid' AND LocalAccount=True"
  if (-not (Test-DisposableAccount $account $sid $env:RUNNER_ENVIRONMENT)) {
    throw "Desktop input and privacy probes require a disposable test account. Provision a separate local user with description 'OpenLess disposable smoke account', or use Windows Sandbox or a hosted runner."
  }
  foreach ($folder in @('ApplicationData', 'LocalApplicationData')) {
    $path = [Environment]::GetFolderPath($folder)
    if (-not $path -or (Test-Path -LiteralPath (Join-Path $path 'OpenLess'))) {
      throw "Refusing desktop input or privacy changes in an existing or unresolved installation profile."
    }
  }
}

function Set-SmokeEnvironment($Name, $Value) {
  if ($null -eq $Value) {
    Remove-Item -LiteralPath "Env:$Name" -ErrorAction SilentlyContinue
  } else {
    [Environment]::SetEnvironmentVariable($Name, $Value)
  }
}

function Invoke-SmokeProfile($Identity, [scriptblock]$Body) {
  $homePath = Join-Path ([IO.Path]::GetTempPath()) ("openless-smoke-" + [guid]::NewGuid())
  $local = Join-Path $homePath 'Local'
  $roaming = Join-Path $homePath 'Roaming'
  $temp = Join-Path $homePath 'Temp'
  $data = Join-Path (Join-Path $local $Identity.Directory) 'Data'
  $settings = @{
    HOME = $homePath; USERPROFILE = $homePath; LOCALAPPDATA = $local; APPDATA = $roaming
    TEMP = $temp; TMP = $temp; TMPDIR = $temp; RUST_LOG = 'info'; RUST_LOG_STYLE = 'never'
  }
  foreach ($key in [Environment]::GetEnvironmentVariables().Keys) {
    if ($key -like 'OPENLESS_*') { $settings[$key] = $null }
  }
  $settings.OPENLESS_SHOW_MAIN_ON_START = '1'
  $saved = @{}
  New-Item -ItemType Directory -Path $homePath -ErrorAction Stop | Out-Null
  try {
    foreach ($dir in @($roaming, $data, $temp)) { [IO.Directory]::CreateDirectory($dir) | Out-Null }
    foreach ($key in $settings.Keys) {
      $saved[$key] = [Environment]::GetEnvironmentVariable($key)
      Set-SmokeEnvironment $key $settings[$key]
    }
    & $Body $data $Identity.Bundle
  } finally {
    foreach ($key in $saved.Keys) { Set-SmokeEnvironment $key $saved[$key] }
    Remove-Item -LiteralPath $homePath -Recurse -Force -ErrorAction Stop
  }
}

function Invoke-OpenLessSmoke([string]$Path, [scriptblock]$Test) {
  $exe = Resolve-SmokeExecutable $Path
  $binary = [IO.File]::OpenRead($exe)
  try {
    $identity = Read-SmokeIdentity $binary
    if (Get-Process -Name openless -ErrorAction SilentlyContinue) {
      throw "Another OpenLess process is running. Refusing to interfere with its hotkeys or instance."
    }
    Invoke-SmokeProfile $identity {
      param($data, $bundle)
      $smoke = [pscustomobject]@{
        Exe = $exe; Data = $data; Bundle = $bundle
        Log = Join-Path $env:TEMP 'openless.log'
        Credentials = [Collections.Generic.Stack[string]]::new()
        Processes = [Collections.Generic.List[Diagnostics.Process]]::new()
      }
      try {
        & $Test $smoke
      } finally {
        $failures = @()
        foreach ($process in $smoke.Processes) {
          try { Stop-SmokeProcess $process } catch { $failures += $_.Exception.Message }
        }
        Clear-SmokeCredentials $smoke
        if ($failures) { throw ($failures -join [Environment]::NewLine) }
      }
    }
  } finally {
    $binary.Dispose()
  }
}

function Start-SmokeProcess($Smoke, $File, [string[]]$Arguments, [string]$Log) {
  $options = @{ FilePath = $File; PassThru = $true }
  if ($Arguments) { $options.ArgumentList = $Arguments }
  if ($Log) { $options.RedirectStandardError = $Log }
  $process = Start-Process @options
  $Smoke.Processes.Add($process)
  return $process
}

function Stop-SmokeProcess([Diagnostics.Process]$Process) {
  if ($null -ne $Process -and -not $Process.HasExited) {
    $Process.Kill()
    if (-not $Process.WaitForExit(5000)) { throw "Smoke child did not stop: $($Process.Id)" }
  }
}

function Wait-SmokeWindow($Process, $TimeoutSeconds) {
  $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
  while (-not $Process.HasExited -and (Get-Date) -lt $deadline) {
    $Process.Refresh()
    if ($Process.MainWindowHandle -ne 0) { return }
    Start-Sleep -Milliseconds 250
  }
  throw "No window owned by smoke child $($Process.Id). Refusing to use a different process."
}

function Wait-LogPattern($Path, $Pattern, $TimeoutSeconds) {
  $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
  while ((Get-Date) -lt $deadline) {
    if ((Test-Path -LiteralPath $Path) -and ((Get-Content -LiteralPath $Path -Raw -Encoding UTF8) -match $Pattern)) {
      return $true
    }
    Start-Sleep -Milliseconds 250
  }
  return $false
}

function Start-SmokeDesktop($Smoke, $TimeoutSeconds = 20) {
  $process = Start-SmokeProcess $Smoke $Smoke.Exe -Log $Smoke.Log
  $installed = '\[hotkey\] Windows low-level keyboard hook \u5df2\u542f\u52a8'
  if (-not (Wait-LogPattern $Smoke.Log $installed $TimeoutSeconds) -or $process.HasExited) {
    throw "OpenLess did not install the Windows keyboard hook within $TimeoutSeconds seconds."
  }
  if (-not (Test-Path -LiteralPath (Join-Path $Smoke.Data 'desktop.lock') -PathType Leaf)) {
    throw "The running desktop did not lock its isolated data directory."
  }
  return $process
}

function Invoke-SmokeCommand($Smoke, $Desktop, [ValidateSet('--toggle-dictation','--cancel')]$Intent) {
  if ($Desktop.HasExited) { throw 'The verification desktop exited.' }
  $child = Start-SmokeProcess $Smoke $Smoke.Exe $Intent
  if (-not $child.WaitForExit(10000) -or $child.ExitCode -ne 0) {
    throw "The verification desktop did not accept $Intent."
  }
}

function Set-SmokeClipboard([string]$Text, [uint32]$ExpectedSequence = 0) {
  if (-not ('SmokeClipboardVersion' -as [type])) {
    Add-Type @"
using System.Runtime.InteropServices;
public static class SmokeClipboardVersion {
  [DllImport("user32.dll")]
  public static extern uint GetClipboardSequenceNumber();
}
"@
  }
  if ($ExpectedSequence -and [SmokeClipboardVersion]::GetClipboardSequenceNumber() -ne $ExpectedSequence) {
    throw 'The clipboard changed during the smoke test. Leaving the newer copy intact.'
  }
  Set-Clipboard -Value $Text
  $sequence = [SmokeClipboardVersion]::GetClipboardSequenceNumber()
  if (-not $sequence -or (Get-Clipboard -Raw) -cne $Text) { throw 'Clipboard fixture was not established.' }
  return $sequence
}

function Assert-SmokeDelivery($Session, [bool]$AllowClipboardFallback) {
  if ($Session.insertStatus -ceq 'inserted') { return }
  if (-not $AllowClipboardFallback -or $Session.insertStatus -cne 'copiedFallback') {
    throw "Expected confirmed insertion, got '$($Session.insertStatus)'."
  }
  if ((Get-Clipboard -Raw) -cne $Session.finalText) {
    throw "Clipboard fallback did not contain the exact final text."
  }
  Write-Warning 'Verified clipboard copy. Direct insertion still requires target readback.'
}
