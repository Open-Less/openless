param(
  [ValidateSet("notepad", "powershell", "cmd", "wt")]
  [string]$Target = "powershell",
  [int]$RestoreDelayMs = 150,
  [int]$PasteSettleDelayMs = 900
)

$ErrorActionPreference = "Stop"
. (Join-Path $PSScriptRoot "windows-smoke.ps1")

Add-Type @"
using System;
using System.Runtime.InteropServices;

public static class ClipboardRestoreSmokeWin32 {
  [DllImport("user32.dll")]
  public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

  [DllImport("user32.dll")]
  public static extern bool SetForegroundWindow(IntPtr hWnd);

  [DllImport("user32.dll")]
  public static extern IntPtr GetForegroundWindow();

  [DllImport("user32.dll")]
  public static extern void keybd_event(byte bVk, byte bScan, int dwFlags, UIntPtr dwExtraInfo);

  public const int KEYEVENTF_EXTENDEDKEY = 0x0001;
  public const int KEYEVENTF_KEYUP = 0x0002;
}
"@

function Send-KeyEdge($Vk, $KeyUp, $Extended = $false) {
  $flags = 0
  if ($Extended) {
    $flags = $flags -bor [ClipboardRestoreSmokeWin32]::KEYEVENTF_EXTENDEDKEY
  }
  if ($KeyUp) {
    $flags = $flags -bor [ClipboardRestoreSmokeWin32]::KEYEVENTF_KEYUP
  }
  $scanCode = if ($Vk -eq 0xA2 -or $Vk -eq 0xA3) { 0x1D } else { 0 }
  [ClipboardRestoreSmokeWin32]::keybd_event([byte]$Vk, [byte]$scanCode, $flags, [UIntPtr]::Zero)
}

function Send-CtrlChord($Vk) {
  Send-KeyEdge 0xA2 $false $false
  Start-Sleep -Milliseconds 70
  Send-KeyEdge $Vk $false $false
  Start-Sleep -Milliseconds 70
  Send-KeyEdge $Vk $true $false
  Start-Sleep -Milliseconds 70
  Send-KeyEdge 0xA2 $true $false
}

function Send-EnterKey {
  Send-KeyEdge 0x0D $false $false
  Start-Sleep -Milliseconds 70
  Send-KeyEdge 0x0D $true $false
}

function Focus-Window($Process) {
  if ($null -eq $Process -or $Process.MainWindowHandle -eq 0) {
    throw "Target window is unavailable."
  }
  [ClipboardRestoreSmokeWin32]::ShowWindow($Process.MainWindowHandle, 9) | Out-Null
  [ClipboardRestoreSmokeWin32]::SetForegroundWindow($Process.MainWindowHandle) | Out-Null
  Start-Sleep -Milliseconds 500
  if ([ClipboardRestoreSmokeWin32]::GetForegroundWindow() -ne $Process.MainWindowHandle) {
    throw "Another application has focus."
  }
}

function Start-TargetWindow($TargetName) {
  switch ($TargetName) {
    "notepad" { return Start-Process notepad.exe -PassThru }
    "powershell" { return Start-Process powershell.exe -ArgumentList "-NoLogo", "-NoProfile" -PassThru }
    "cmd" { return Start-Process cmd.exe -ArgumentList "/d" -PassThru }
    "wt" {
      $wt = Get-Command wt.exe -ErrorAction Stop
      $title = "OpenLess-$([guid]::NewGuid())"
      Start-Process $wt.Source -ArgumentList "-w", "new", "new-tab", "--title", $title, "--suppressApplicationTitle", "powershell.exe", "-NoLogo", "-NoProfile"
      $deadline = (Get-Date).AddSeconds(20)
      while ((Get-Date) -lt $deadline) {
        $window = Get-Process -Name WindowsTerminal -ErrorAction SilentlyContinue |
          Where-Object { $_.MainWindowTitle -eq $title }
        if (@($window).Count -eq 1) { return $window }
        Start-Sleep -Milliseconds 250
      }
      throw "The private Windows Terminal window did not open."
    }
  }
}

function Wait-FileText($Path, $Expected, $TimeoutSeconds) {
  $deadline = (Get-Date).AddSeconds($TimeoutSeconds)
  while ((Get-Date) -lt $deadline) {
    if (Test-Path $Path) {
      $content = Get-Content -Raw -Encoding UTF8 $Path
      if ($content.Contains($Expected)) {
        return $true
      }
    }
    Start-Sleep -Milliseconds 200
  }
  return $false
}

Assert-DisposableSmokeAccount
$marker = "OPENLESS_CLIPBOARD_RESTORE_OK"
$outputPath = Join-Path $env:TEMP "openless-clipboard-restore-$([guid]::NewGuid()).txt"

switch ($Target) {
  "notepad" {
    $payload = $marker
  }
  "cmd" {
    $payload = "echo $marker > `"$outputPath`""
  }
  default {
    $payload = "Set-Content -Path `"$outputPath`" -Value `"$marker`""
  }
}

$targetProcess = $null
try {
  $targetProcess = Start-TargetWindow $Target
  if ($null -eq $targetProcess) {
    throw "Failed to start target window: $Target"
  }
  Wait-SmokeWindow $targetProcess 15
  $windowHandle = $targetProcess.MainWindowHandle
  Focus-Window $targetProcess
  $sequence = Set-SmokeClipboard $payload
  Start-Sleep -Milliseconds 150

  Send-CtrlChord 0x56
  Start-Sleep -Milliseconds $RestoreDelayMs
  # A delayed terminal must never execute the user's original clipboard.
  Set-SmokeClipboard 'OPENLESS_OLDER_CLIPBOARD' $sequence | Out-Null

  if ($Target -eq "notepad") {
    Start-Sleep -Milliseconds $PasteSettleDelayMs
    Send-CtrlChord 0x41
    Start-Sleep -Milliseconds 120
    Send-CtrlChord 0x43
    Start-Sleep -Milliseconds 200
    $result = Get-Clipboard -Raw -ErrorAction SilentlyContinue
    if (-not $result.Contains($marker)) {
      throw "Notepad readback did not contain the pasted marker."
    }
  } else {
    Start-Sleep -Milliseconds 120
    if ([ClipboardRestoreSmokeWin32]::GetForegroundWindow() -ne $windowHandle) {
      throw "Terminal lost focus before Enter."
    }
    Send-EnterKey
    if (-not (Wait-FileText $outputPath $marker 6)) {
      throw "Terminal target did not execute the pasted command before clipboard restore."
    }
  }

  Write-Host "[ok] target=$Target restoreDelayMs=$RestoreDelayMs"
} finally {
  if ($Target -eq 'wt') {
    # The Terminal broker may own other sessions. Close only our unique window.
    if ($targetProcess -and -not $targetProcess.HasExited) {
      $targetProcess.Refresh()
      if ($targetProcess.MainWindowHandle -eq $windowHandle) { $targetProcess.CloseMainWindow() | Out-Null }
    }
  } else {
    Stop-SmokeProcess $targetProcess
  }
  Remove-Item -LiteralPath $outputPath -Force -ErrorAction SilentlyContinue
}
