param(
  [string]$ExePath = "",
  [int]$TimeoutSeconds = 20,
  [int]$VirtualKey = 0xA3,
  [int]$Iterations = 20
)

$ErrorActionPreference = "Stop"

. (Join-Path $PSScriptRoot 'windows-smoke.ps1')

Add-Type @"
using System;
using System.Runtime.InteropServices;

public static class OpenLessInput {
  [DllImport("user32.dll")]
  public static extern bool ShowWindow(IntPtr hWnd, int nCmdShow);

  [DllImport("user32.dll")]
  public static extern bool SetForegroundWindow(IntPtr hWnd);

  [DllImport("user32.dll")]
  public static extern IntPtr GetForegroundWindow();

  [DllImport("user32.dll")]
  public static extern void keybd_event(byte bVk, byte bScan, int dwFlags, UIntPtr dwExtraInfo);

  [DllImport("user32.dll", SetLastError = true)]
  private static extern uint SendInput(uint nInputs, INPUT[] pInputs, int cbSize);

  [StructLayout(LayoutKind.Sequential)]
  private struct MOUSEINPUT {
    public int dx;
    public int dy;
    public uint mouseData;
    public uint dwFlags;
    public uint time;
    public UIntPtr dwExtraInfo;
  }

  [StructLayout(LayoutKind.Sequential)]
  private struct KEYBDINPUT {
    public ushort wVk;
    public ushort wScan;
    public uint dwFlags;
    public uint time;
    public UIntPtr dwExtraInfo;
  }

  [StructLayout(LayoutKind.Explicit)]
  private struct INPUT_UNION {
    [FieldOffset(0)] public MOUSEINPUT mi;
    [FieldOffset(0)] public KEYBDINPUT ki;
  }

  [StructLayout(LayoutKind.Sequential)]
  private struct INPUT {
    public uint type;
    public INPUT_UNION U;
  }

  public static uint SendInputKey(byte bVk, bool keyUp) {
    var extended = bVk == 0xA3 || bVk == 0xA5 || bVk == 0x5B || bVk == 0x5C;
    var input = new INPUT {
      type = 1,
      U = new INPUT_UNION {
        ki = new KEYBDINPUT {
          wVk = bVk,
          wScan = 0,
          dwFlags = (uint)((keyUp ? KEYEVENTF_KEYUP : 0) | (extended ? KEYEVENTF_EXTENDEDKEY : 0)),
          time = 0,
          dwExtraInfo = UIntPtr.Zero
        }
      }
    };
    return SendInput(1, new[] { input }, Marshal.SizeOf(typeof(INPUT)));
  }

  public const int KEYEVENTF_EXTENDEDKEY = 0x0001;
  public const int KEYEVENTF_KEYUP = 0x0002;
}
"@

function Get-KeyScanCode($Vk) {
  switch ([int]$Vk) {
    0xA0 { return 0x2A }
    0xA1 { return 0x36 }
    0xA2 { return 0x1D }
    0xA3 { return 0x1D }
    0xA4 { return 0x38 }
    0xA5 { return 0x38 }
    0x5B { return 0x5B }
    0x5C { return 0x5C }
    default { return 0 }
  }
}

function Test-KeyExtended($Vk) {
  return @(
    0xA3, 0xA5, 0x5B, 0x5C
  ) -contains [int]$Vk
}

function Send-KeyEdge($Vk, $KeyUp, [ValidateSet("keybd_event", "SendInput")] [string]$Method) {
  if ($Method -eq "SendInput") {
    if ([OpenLessInput]::SendInputKey([byte]$Vk, [bool]$KeyUp) -ne 1) {
      throw "SendInput failed for vk=$Vk keyUp=$KeyUp (Win32=$([Runtime.InteropServices.Marshal]::GetLastWin32Error()))."
    }
    return
  }

  $flags = 0
  if (Test-KeyExtended $Vk) {
    $flags = $flags -bor [OpenLessInput]::KEYEVENTF_EXTENDEDKEY
  }
  if ($KeyUp) {
    $flags = $flags -bor [OpenLessInput]::KEYEVENTF_KEYUP
  }
  [OpenLessInput]::keybd_event(
    [byte]$Vk,
    [byte](Get-KeyScanCode $Vk),
    $flags,
    [UIntPtr]::Zero
  )
}

function Release-AllModifiers() {
  foreach ($vk in @(0xA0, 0xA1, 0xA2, 0xA3, 0xA4, 0xA5, 0x5B, 0x5C)) {
    Send-KeyEdge $vk $true "keybd_event"
  }
}

function Get-LogCount($Path, $Pattern) {
  if (-not (Test-Path $Path)) {
    return 0
  }
  return ([regex]::Matches((Get-Content -Raw $Path), $Pattern)).Count
}

function Focus-Window($Process) {
  if ($null -eq $Process -or $Process.MainWindowHandle -eq 0) {
    return $false
  }
  [OpenLessInput]::ShowWindow($Process.MainWindowHandle, 9) | Out-Null
  [OpenLessInput]::SetForegroundWindow($Process.MainWindowHandle) | Out-Null
  Start-Sleep -Milliseconds 500
  return [OpenLessInput]::GetForegroundWindow() -eq $Process.MainWindowHandle
}

Assert-DisposableSmokeAccount
Invoke-OpenLessSmoke $ExePath {
  param($smoke)
  $logPath = $smoke.Log
  $desktop = Start-SmokeDesktop $smoke $TimeoutSeconds
  $notepad = Start-SmokeProcess $smoke 'notepad.exe'
  Wait-SmokeWindow $notepad 15
  if (-not (Focus-Window $notepad)) {
    throw "Notepad window could not be focused."
  }

  try {
    $methods = @("keybd_event", "SendInput")
    foreach ($method in $methods) {
      $pressedBefore = Get-LogCount $logPath "\[hotkey\] Windows trigger pressed"
      $releasedBefore = Get-LogCount $logPath "\[hotkey\] Windows trigger released"
      $capturesBefore = Get-LogCount $logPath "phase=capture_open"
      Write-Host "Testing injected $method does not trigger ($Iterations down/up cycles)..."

      for ($iteration = 1; $iteration -le $Iterations; $iteration++) {
        Send-KeyEdge $VirtualKey $false $method
        Start-Sleep -Milliseconds 35
        Send-KeyEdge $VirtualKey $true $method
        Start-Sleep -Milliseconds 35
      }

      Start-Sleep -Milliseconds 500
      if ((Get-LogCount $logPath "\[hotkey\] Windows trigger pressed") -ne $pressedBefore) {
        throw "$method unexpectedly triggered Windows hotkey pressed events for injected input."
      }
      if ((Get-LogCount $logPath "\[hotkey\] Windows trigger released") -ne $releasedBefore) {
        throw "$method unexpectedly triggered Windows hotkey released events for injected input."
      }
      if ((Get-LogCount $logPath "phase=capture_open") -ne $capturesBefore) {
        throw "$method unexpectedly triggered a capture attempt for injected input."
      }
      Write-Host "[ok] $method injected input did not trigger hotkey events."
    }

    $sentinel = "openless-hook-probe-$([guid]::NewGuid().ToString('N'))"
    $sequence = Set-SmokeClipboard $sentinel
    if (-not (Focus-Window $notepad)) {
      throw "Notepad window could not be focused for Ctrl+V passthrough probe."
    }
    Send-KeyEdge 0xA3 $false "SendInput"
    Start-Sleep -Milliseconds 25
    Send-KeyEdge 0x56 $false "SendInput"
    Start-Sleep -Milliseconds 25
    Send-KeyEdge 0x56 $true "SendInput"
    Start-Sleep -Milliseconds 25
    Send-KeyEdge 0xA3 $true "SendInput"
    Start-Sleep -Milliseconds 250

    Set-SmokeClipboard "openless-hook-cleared" $sequence | Out-Null
    Send-KeyEdge 0xA2 $false "SendInput"
    Start-Sleep -Milliseconds 25
    Send-KeyEdge 0x41 $false "SendInput"
    Start-Sleep -Milliseconds 25
    Send-KeyEdge 0x41 $true "SendInput"
    Start-Sleep -Milliseconds 25
    Send-KeyEdge 0xA2 $true "SendInput"
    Start-Sleep -Milliseconds 150

    Send-KeyEdge 0xA2 $false "SendInput"
    Start-Sleep -Milliseconds 25
    Send-KeyEdge 0x43 $false "SendInput"
    Start-Sleep -Milliseconds 25
    Send-KeyEdge 0x43 $true "SendInput"
    Start-Sleep -Milliseconds 25
    Send-KeyEdge 0xA2 $true "SendInput"

    $deadline = (Get-Date).AddSeconds(3)
    $pasted = ""
    while ((Get-Date) -lt $deadline) {
      try {
        $pasted = Get-Clipboard -Raw -ErrorAction SilentlyContinue
      } catch {
        $pasted = ""
      }
      if ($pasted -eq $sentinel) {
        break
      }
      Start-Sleep -Milliseconds 100
    }
    if ($pasted -ne $sentinel) {
      throw "Injected RightControl+V was swallowed or altered."
    }
    Write-Host "[ok] Injected RightControl+V passed through unswallowed."

    Write-Host "[ok] Windows low-level hook ignored injected keybd_event/SendInput for vk=$VirtualKey and did not swallow Ctrl+V. Physical state machine is verified by unit tests."
    if ($desktop.HasExited) { throw "OpenLess exited during the hook probe." }
  } finally {
    Release-AllModifiers
  }
}
Write-Host "Windows OS hotkey hook smoke passed."
