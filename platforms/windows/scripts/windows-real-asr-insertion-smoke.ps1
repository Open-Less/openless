param(
  [string]$ExePath = "",
  [ValidateSet("notepad", "browser", "wt-cmd", "wt-powershell", "win32edit")]
  [string]$Target = "notepad",
  [ValidateSet("volcengine", "foundry-local-whisper")]
  [string]$AsrProvider = "volcengine",
  [string]$Phrase = "OpenLess Windows real regression",
  [int]$TimeoutSeconds = 120,
  [string]$CredentialsPath,
  [int]$ManualSpeechSeconds = 8,
  [switch]$ManualSpeech,
  [switch]$AllowClipboardFallback,
  [switch]$RequireJsonCredentials,
  [switch]$DebugHotkeyEvents
)

$ErrorActionPreference = "Stop"

. (Join-Path $PSScriptRoot 'windows-smoke.ps1')

if (-not ("OpenLessRegressionWin32" -as [type])) {
Add-Type @"
using System;
using System.Runtime.InteropServices;

public static class OpenLessRegressionWin32 {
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

}

function Write-TextUtf8($Path, $Text) {
  $dir = Split-Path $Path -Parent
  if (-not (Test-Path $dir)) {
    New-Item -ItemType Directory -Path $dir | Out-Null
  }
  [System.IO.File]::WriteAllText($Path, $Text, [System.Text.UTF8Encoding]::new($false))
}

function Wait-SmokeHistory($Path, $TimeoutSeconds) {
  # The isolated database starts empty. Wait for the recording draft to
  # become a completed session, then compare the actual persisted payload.
  $query = @'
import json, pathlib, sqlite3, sys, time
path = pathlib.Path(sys.argv[1])
deadline = time.monotonic() + int(sys.argv[2])
with sqlite3.connect(path.as_uri() + "?mode=ro", uri=True) as db:
    while time.monotonic() < deadline:
        row = db.execute("SELECT payload FROM history_session ORDER BY seq LIMIT 1").fetchone()
        if row and json.loads(row[0]).get("errorCode") != "recording":
            print(json.dumps(json.loads(row[0]), ensure_ascii=True))
            sys.exit(0)
        time.sleep(0.25)
sys.exit(1)
'@
  $result = $query | python - $Path $TimeoutSeconds
  if ($LASTEXITCODE -ne 0 -or -not $result) { throw "No completed dictation in isolated history." }
  return $result | ConvertFrom-Json
}

function Send-KeyEdge($Vk, $KeyUp, $Extended = $true) {
  $flags = 0
  if ($Extended) {
    $flags = $flags -bor [OpenLessRegressionWin32]::KEYEVENTF_EXTENDEDKEY
  }
  if ($KeyUp) {
    $flags = $flags -bor [OpenLessRegressionWin32]::KEYEVENTF_KEYUP
  }
  $scanCode = if ($Vk -eq 0xA3 -or $Vk -eq 0xA2) { 0x1D } else { 0 }
  [OpenLessRegressionWin32]::keybd_event([byte]$Vk, [byte]$scanCode, $flags, [UIntPtr]::Zero)
}

function Focus-Window($Process) {
  if ($Process.HasExited) { throw "Smoke target exited." }
  Focus-SmokeHandle $Process.MainWindowHandle
}

function Focus-SmokeHandle([IntPtr]$Handle) {
  if ($Handle -eq [IntPtr]::Zero) { throw "Smoke target has no window." }
  [OpenLessRegressionWin32]::ShowWindow($Handle, 9) | Out-Null
  [OpenLessRegressionWin32]::SetForegroundWindow($Handle) | Out-Null
  Start-Sleep -Milliseconds 500
  if ([OpenLessRegressionWin32]::GetForegroundWindow() -ne $Handle) {
    throw "Another application has focus."
  }
}

function Resolve-BrowserPath {
  $programFiles = if ($env:ProgramFiles) { $env:ProgramFiles } else { Join-Path $env:SystemDrive "Program Files" }
  $programFilesX86 = if (${env:ProgramFiles(x86)}) { ${env:ProgramFiles(x86)} } else { Join-Path $env:SystemDrive "Program Files (x86)" }
  $roots = @(
    $programFilesX86,
    $programFiles,
    (Join-Path $env:LOCALAPPDATA "Microsoft\Edge\Application"),
    (Join-Path $env:LOCALAPPDATA "Google\Chrome\Application"),
    (Join-Path $env:LOCALAPPDATA "BraveSoftware\Brave-Browser\Application")
  ) | Where-Object { -not [string]::IsNullOrWhiteSpace($_) }
  $candidates = @()
  foreach ($root in $roots) {
    $candidates += Join-Path $root "Microsoft\Edge\Application\msedge.exe"
    $candidates += Join-Path $root "Google\Chrome\Application\chrome.exe"
    $candidates += Join-Path $root "BraveSoftware\Brave-Browser\Application\brave.exe"
    $candidates += Join-Path $root "msedge.exe"
    $candidates += Join-Path $root "chrome.exe"
    $candidates += Join-Path $root "brave.exe"
  }
  foreach ($candidate in $candidates) {
    if ($candidate -and (Test-Path $candidate)) {
      return $candidate
    }
  }
  throw "Neither Microsoft Edge nor Google Chrome was found."
}

function New-BrowserInputFixture {
  $path = Join-Path $env:TEMP "openless-browser-input-fixture.html"
  $html = @"
<!doctype html>
<html>
<head>
  <meta charset="utf-8">
  <title>OpenLess Browser Input Fixture</title>
  <style>
    body { font: 16px system-ui, sans-serif; margin: 32px; }
    textarea { width: 720px; height: 220px; font: 18px Consolas, monospace; }
  </style>
</head>
<body>
  <textarea id="target" autofocus></textarea>
  <script>
    const target = document.getElementById('target');
    target.focus();
    target.select();
    window.addEventListener('focus', () => target.focus());
    document.body.addEventListener('click', () => target.focus());
  </script>
</body>
</html>
"@
  Write-TextUtf8 $path $html
  return $path
}

function New-Win32EditHost {
  $sourcePath = Join-Path $env:TEMP "OpenLessWin32EditHost.cs"
  $exePath = Join-Path $env:TEMP "OpenLessWin32EditHost.exe"
  $source = @"
using System;
using System.Windows.Forms;

public static class OpenLessWin32EditHost {
  [STAThread]
  public static void Main() {
    Application.EnableVisualStyles();
    Application.SetCompatibleTextRenderingDefault(false);
    var form = new Form();
    form.Text = "OpenLess Win32 Edit Host";
    form.Width = 820;
    form.Height = 320;
    var box = new TextBox();
    box.Multiline = true;
    box.AcceptsReturn = true;
    box.AcceptsTab = true;
    box.Dock = DockStyle.Fill;
    box.Font = new System.Drawing.Font("Consolas", 18);
    form.Controls.Add(box);
    form.Shown += (sender, args) => box.Focus();
    Application.Run(form);
  }
}
"@
  $needsBuild = $true
  if ((Test-Path $exePath) -and (Test-Path $sourcePath)) {
    $needsBuild = (Get-Item $sourcePath).LastWriteTimeUtc -gt (Get-Item $exePath).LastWriteTimeUtc
  }
  if ($needsBuild) {
    [System.IO.File]::WriteAllText($sourcePath, $source, [System.Text.UTF8Encoding]::new($false))
    Add-Type -TypeDefinition $source `
      -ReferencedAssemblies @("System.Windows.Forms", "System.Drawing") `
      -OutputAssembly $exePath `
      -OutputType WindowsApplication
  }
  return $exePath
}

function Start-InputTarget($Smoke, $TargetName) {
  if ($TargetName -eq "notepad") {
    $leaf = "smoke-$([guid]::NewGuid()).txt"
    $fixture = Join-Path $env:TEMP $leaf
    Write-TextUtf8 $fixture ""
    $process = Start-SmokeProcess $Smoke 'notepad.exe' ('"' + $fixture + '"')
    Wait-SmokeWindow $process 15
    Focus-Window $process
    return [pscustomobject]@{ TargetTitle = $process.MainWindowTitle; TargetPid = $process.Id }
  }

  if ($TargetName -in @("wt-cmd", "wt-powershell")) {
    $wt = Get-Command wt.exe -ErrorAction Stop
    $profile = if ($TargetName -eq "wt-cmd") { "cmd.exe" } else { "powershell.exe" }
    $title = "OpenLess-$([guid]::NewGuid())"
    Start-SmokeProcess $Smoke $wt.Source @('-w','new','new-tab','--title',$title,'--suppressApplicationTitle',$profile) | Out-Null
    Start-Sleep -Seconds 2
    $handleLookup = @"
import sys
from pywinauto import Desktop

title = sys.argv[1]
for window in Desktop(backend='uia').windows():
    if window.class_name() == 'CASCADIA_HOSTING_WINDOW_CLASS' and window.window_text() == title:
        print(window.handle)
        raise SystemExit(0)
raise SystemExit(1)
"@
    $handlePath = Join-Path $env:TEMP "openless-terminal-handle.py"
    Write-TextUtf8 $handlePath $handleLookup
    try {
      $targetHandle = [int](python -X utf8 $handlePath $title)
    } finally {
      Remove-Item -LiteralPath $handlePath -Force -ErrorAction SilentlyContinue
    }
    Focus-SmokeHandle $targetHandle
    return [pscustomobject]@{ TargetHandle = $targetHandle }
  }
  if ($TargetName -eq "win32edit") {
    $process = Start-SmokeProcess $Smoke (New-Win32EditHost)
  } else {
    $url = ([System.Uri](New-BrowserInputFixture)).AbsoluteUri
    $profilePath = Join-Path $env:TEMP "openless-browser-smoke-profile"
    $process = Start-SmokeProcess $Smoke (Resolve-BrowserPath) @(
      "--new-window", ('--user-data-dir="' + $profilePath + '"'),
      "--no-first-run", "--disable-extensions", "--disable-background-mode", $url
    )
  }
  Wait-SmokeWindow $process 20
  Focus-Window $process
  return [pscustomobject]@{ Process = $process }
}

function Read-TargetContent($TargetInfo, $TargetName) {
  if ($TargetName -eq "notepad") {
    $readbackScript = @"
import sys
from pywinauto import Desktop

pid = int(sys.argv[1])
title = sys.argv[2]
out = sys.argv[3]
windows = [w for w in Desktop(backend='uia').windows() if getattr(w, 'process_id', lambda: None)() == pid]
win = None
for candidate in windows:
    if candidate.window_text() == title:
        win = candidate
        break
if win is None and windows:
    win = windows[0]
if win is None:
    raise SystemExit(2)
for descendant in win.descendants():
    if descendant.class_name() == 'RichEditD2DPT':
        value = descendant.window_text()
        open(out, 'w', encoding='utf-8').write(value)
        raise SystemExit(0)
raise SystemExit(1)
"@
    $readbackPath = Join-Path $env:TEMP "openless-notepad-readback.py"
    $outputPath = Join-Path $env:TEMP "openless-notepad-readback.txt"
    Write-TextUtf8 $readbackPath $readbackScript
    try {
      Remove-Item -LiteralPath $outputPath -Force -ErrorAction SilentlyContinue
      python -X utf8 $readbackPath $TargetInfo.TargetPid $TargetInfo.TargetTitle $outputPath | Out-Null
      Start-Sleep -Milliseconds 400
      if (Test-Path $outputPath) {
        return Get-Content -Raw -Encoding UTF8 $outputPath
      }
      return $null
    } finally {
      Remove-Item -LiteralPath $readbackPath -Force -ErrorAction SilentlyContinue
      Remove-Item -LiteralPath $outputPath -Force -ErrorAction SilentlyContinue
    }
  }

  if ($TargetName -eq "browser") {
    Focus-Window $TargetInfo.Process | Out-Null
    Start-Sleep -Milliseconds 400
    Send-CtrlChord 0x41
    Start-Sleep -Milliseconds 200
    Send-CtrlChord 0x43
    Start-Sleep -Milliseconds 400
    return Get-Clipboard -Raw -ErrorAction SilentlyContinue
  }

  if ($TargetName -in @("wt-cmd", "wt-powershell")) {
    $readbackScript = @"
import sys
from pywinauto import Desktop

handle = int(sys.argv[1])
out = sys.argv[2]
win = Desktop(backend='uia').window(handle=handle)
for descendant in win.descendants():
    if descendant.class_name() == 'TermControl':
        open(out, 'w', encoding='utf-8').write(descendant.window_text())
        raise SystemExit(0)
raise SystemExit(1)
"@
    $readbackPath = Join-Path $env:TEMP "openless-terminal-readback.py"
    $outputPath = Join-Path $env:TEMP "openless-terminal-readback.txt"
    Write-TextUtf8 $readbackPath $readbackScript
    try {
      Remove-Item -LiteralPath $outputPath -Force -ErrorAction SilentlyContinue
      python -X utf8 $readbackPath $TargetInfo.TargetHandle $outputPath | Out-Null
      if (Test-Path $outputPath) {
        return Get-Content -Raw -Encoding UTF8 $outputPath
      }
      return $null
    } finally {
      Remove-Item -LiteralPath $readbackPath -Force -ErrorAction SilentlyContinue
      Remove-Item -LiteralPath $outputPath -Force -ErrorAction SilentlyContinue
    }
  }

  if ($TargetName -eq "win32edit") {
    Focus-Window $TargetInfo.Process | Out-Null
    Start-Sleep -Milliseconds 400
    Send-CtrlChord 0x41
    Start-Sleep -Milliseconds 200
    Send-CtrlChord 0x43
    Start-Sleep -Milliseconds 400
    return Get-Clipboard -Raw -ErrorAction SilentlyContinue
  }

  return $null
}

function Send-CtrlChord($Vk) {
  Send-KeyEdge 0xA2 $false $false
  Start-Sleep -Milliseconds 80
  Send-KeyEdge $Vk $false $false
  Start-Sleep -Milliseconds 80
  Send-KeyEdge $Vk $true $false
  Start-Sleep -Milliseconds 80
  Send-KeyEdge 0xA2 $true $false
}

function Speak-TestPhrase($Text) {
  Add-Type -AssemblyName System.Speech
  $speaker = New-Object System.Speech.Synthesis.SpeechSynthesizer
  $speaker.Rate = -1
  $speaker.Volume = 100
  $speaker.Speak($Text)
}

Assert-DisposableSmokeAccount
Invoke-OpenLessSmoke $ExePath {
  param($smoke)
  Set-SmokeCredentials $smoke $CredentialsPath $AsrProvider -RequireArk:($RequireJsonCredentials -and $AsrProvider -eq 'volcengine')
  $preferences = @{
    launchAtLogin = $false; showCapsule = $true; activeAsrProvider = $AsrProvider
    activeLlmProvider = 'ark'; restoreClipboardAfterPaste = $true
  }
  Write-TextUtf8 (Join-Path $smoke.Data 'preferences.json') ($preferences | ConvertTo-Json)
  $logPath = $smoke.Log
  if ($DebugHotkeyEvents) { $env:RUST_LOG = 'info,openless::hotkey=debug' }
  $desktop = Start-SmokeDesktop $smoke
  $inputTarget = Start-InputTarget $smoke $Target
  $clipboardSentinel = "OPENLESS_OLD_CLIPBOARD_SENTINEL_$([guid]::NewGuid())"
  try {
    Set-SmokeClipboard $clipboardSentinel | Out-Null
    # Injected keys are intentionally ignored by the OS hook (tested separately).
    Invoke-SmokeCommand $smoke $desktop '--toggle-dictation'
    if (-not (Wait-LogPattern $logPath "phase=capture_open ok=true" 30)) {
      throw "OpenLess recording session did not start."
    }
    if ($ManualSpeech) {
      Write-Host "[action] Please speak into the real microphone for $ManualSpeechSeconds seconds."
      Start-Sleep -Seconds $ManualSpeechSeconds
    } else {
      Speak-TestPhrase $Phrase
    }
    Start-Sleep -Milliseconds 800
    Invoke-SmokeCommand $smoke $desktop '--toggle-dictation'
    $latest = Wait-SmokeHistory (Join-Path $smoke.Data 'openless.sqlite3') $TimeoutSeconds
    if ($null -eq $latest) {
      throw "History changed but latest item could not be read."
    }
    if ($latest.errorCode -eq "emptyTranscript") {
      throw "ASR returned an empty transcript. Hotkey, recorder, ASR session, history, and error status were exercised; real transcription still needs a microphone/audio route that captures the spoken phrase."
    }
    if ([string]::IsNullOrWhiteSpace($latest.rawTranscript) -or [string]::IsNullOrWhiteSpace($latest.finalText)) {
      throw "Latest history item is missing rawTranscript or finalText."
    }
    Assert-SmokeDelivery $latest $AllowClipboardFallback

    $targetText = Read-TargetContent $inputTarget $Target

    if ([string]::IsNullOrWhiteSpace($targetText)) {
      throw "$Target readback is empty."
    }
    $targetTextForComparison = $targetText.Replace("`r`n", "`n")
    $finalTextForComparison = ([string]$latest.finalText).Replace("`r`n", "`n")
    $targetStartsEmpty = $Target -in @("notepad", "browser", "win32edit")
    if ($targetStartsEmpty -and $targetTextForComparison -cne $finalTextForComparison) {
      throw "$Target readback does not exactly match latest finalText in an initially empty target; duplicate or partial insertion detected (expected length=$($finalTextForComparison.Length), actual length=$($targetTextForComparison.Length))."
    }
    if (-not $targetStartsEmpty -and -not $targetText.Contains($latest.finalText)) {
      if ($targetText.Contains($clipboardSentinel)) {
        throw "$Target readback contains the pre-dictation clipboard sentinel instead of latest finalText."
      }
      throw "$Target readback does not contain latest finalText; insertion was not proven at the target caret."
    }

    Write-Host "[ok] Final text length=$($latest.finalText.Length), insertStatus=$($latest.insertStatus)"
    Write-Host "[ok] $Target readback length=$($targetText.Length)"

    if (Test-Path $logPath) {
      $logText = Get-Content -Raw -Encoding UTF8 $logPath
      $forbiddenNativeDictationPattern = "Win\+H|Voice Typing|Windows\.Media\.SpeechRecognition|SpeechRecognizer|SAPI"
      if ($logText -match $forbiddenNativeDictationPattern) {
        throw "OpenLess log contains a native Windows dictation route marker; this smoke must use the OpenLess pipeline."
      }
    }
  } finally {
    if ($inputTarget.TargetHandle) {
      # The Windows Terminal broker may also own unrelated tabs.
      $shell = New-Object -ComObject WScript.Shell
      Focus-SmokeHandle $inputTarget.TargetHandle
      $shell.SendKeys("^+w")
    }
  }
}
Write-Host "Real ASR + direct insertion smoke ($Target, ASR=$AsrProvider) passed."
