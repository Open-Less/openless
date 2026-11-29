param([Parameter(Mandatory)][string]$Exe, [Parameter(Mandatory)][string]$ReportDir)
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Windows.Forms, System.Drawing
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class ProbeNative {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool IsWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32.dll")] public static extern IntPtr GetWindowLongPtrW(IntPtr window, int index);
    [DllImport("user32.dll")] public static extern IntPtr SetWindowLongPtrW(IntPtr window, int index, IntPtr value);
    [DllImport("user32.dll")] public static extern bool GetWindowRect(IntPtr window, out Rect rect);
    [DllImport("user32.dll")] public static extern bool SetCursorPos(int x, int y);
    [DllImport("user32.dll")] public static extern void mouse_event(uint flags, uint x, uint y, uint data, UIntPtr extra);
    [DllImport("user32.dll")] public static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32.dll")] public static extern bool PostMessage(IntPtr window, uint msg, IntPtr w, IntPtr l);
    [DllImport("user32.dll")] public static extern bool RegisterHotKey(IntPtr window, int id, uint modifiers, uint key);
    [DllImport("user32.dll")] public static extern bool UnregisterHotKey(IntPtr window, int id);
    public struct Rect { public int Left, Top, Right, Bottom; }
    public static void Hotkey(byte key) {
        keybd_event(0x11,0,0,UIntPtr.Zero); keybd_event(0x12,0,0,UIntPtr.Zero);
        keybd_event(key,0,0,UIntPtr.Zero); keybd_event(key,0,2,UIntPtr.Zero);
        keybd_event(0x12,0,2,UIntPtr.Zero); keybd_event(0x11,0,2,UIntPtr.Zero);
    }
    public static void Click(int x, int y) {
        SetCursorPos(x,y); mouse_event(2,0,0,0,UIntPtr.Zero); mouse_event(4,0,0,0,UIntPtr.Zero);
    }
}
'@

New-Item -ItemType Directory -Path $ReportDir -Force | Out-Null
$env:OPENLESS_PROBE_REPORT = Join-Path $ReportDir 'events.jsonl'
$results = [Collections.Generic.List[object]]::new()
$process = $null
$fixture = [Windows.Forms.Form]::new()
$other = [Windows.Forms.Form]::new()
$first = [Windows.Forms.TextBox]::new()
$second = [Windows.Forms.TextBox]::new()

function Pump { [Windows.Forms.Application]::DoEvents(); Start-Sleep -Milliseconds 20 }
function Assert-That([bool]$ok, [string]$message) { if (!$ok) { throw $message } }
function Events {
    if (Test-Path $env:OPENLESS_PROBE_REPORT) {
        Get-Content $env:OPENLESS_PROBE_REPORT -Encoding utf8 | ForEach-Object {
            try { $_ | ConvertFrom-Json } catch { }
        }
    }
}
function Count-Event([string]$name) { return @((Events) | Where-Object event -eq $name).Count }
function Window-From-Event([string]$name) {
    $last = @((Events) | Where-Object event -eq $name)[-1]
    if ($last) { return [IntPtr]([long]$last.detail) }
    return [IntPtr]::Zero
}
function Wait-For([scriptblock]$condition, [string]$label, [int]$seconds = 15, [scriptblock]$invariant = {}) {
    $limit = [DateTime]::UtcNow.AddSeconds($seconds)
    do {
        Pump
        & $invariant
        if (& $condition) { return }
        if ($process -and $process.HasExited) { throw "Probe exited: $($process.ExitCode)" }
    } while ([DateTime]::UtcNow -lt $limit)
    throw "Timed out: $label"
}
function Focus-First {
    $fixture.Show(); $fixture.Activate()
    [void][ProbeNative]::SetForegroundWindow($fixture.Handle)
    [void]$first.Focus()
    Wait-For { ([ProbeNative]::GetForegroundWindow() -eq $fixture.Handle) -and $first.Focused } 'external input focus'
}
function Pass([string]$name) { $results.Add(@{name=$name; status='passed'}) }
function Screenshot([string]$name) {
    $bounds = [Windows.Forms.SystemInformation]::VirtualScreen
    $bitmap = [Drawing.Bitmap]::new($bounds.Width, $bounds.Height)
    $graphics = [Drawing.Graphics]::FromImage($bitmap)
    try {
        $graphics.CopyFromScreen($bounds.Left, $bounds.Top, 0, 0, $bitmap.Size)
        $bitmap.Save((Join-Path $ReportDir $name), [Drawing.Imaging.ImageFormat]::Png)
    } finally { $graphics.Dispose(); $bitmap.Dispose() }
}

try {
    Assert-That ([Environment]::UserInteractive) 'Runner has no interactive Windows desktop'
    $fixture.Text = 'External editor fixture'
    $fixture.StartPosition = 'Manual'; $fixture.Location = [Drawing.Point]::new(30,30)
    $fixture.Size = [Drawing.Size]::new(520,300)
    $first.Multiline = $true; $first.Location = [Drawing.Point]::new(16,16); $first.Size = [Drawing.Size]::new(460,80)
    $second.Location = [Drawing.Point]::new(16,120); $second.Size = [Drawing.Size]::new(460,40)
    $fixture.Controls.Add($first); $fixture.Controls.Add($second)
    $other.Text = 'Other external window'; $other.Size = [Drawing.Size]::new(300,200)
    $process = Start-Process -FilePath $Exe -PassThru -RedirectStandardError (Join-Path $ReportDir 'stderr.log')
    Wait-For { (Count-Event 'ready') -gt 0 -and (Count-Event 'main_ready') -gt 0 -and (Count-Event 'hotkeys_ready') -gt 0 } 'Iced overlay and hotkeys ready' 30
    Pass 'Iced startup and four native global hotkeys'
    $process.Refresh()
    @{ working_set_bytes=$process.WorkingSet64; private_bytes=$process.PrivateMemorySize64; context='one runner sample, no Tauri comparison' } |
        ConvertTo-Json | Set-Content (Join-Path $ReportDir 'memory-sample.json')

    Focus-First
    $expected = '你好，OpenLess Iced! 🦀'
    [Windows.Forms.Clipboard]::SetText('probe-clipboard-sentinel')
    [ProbeNative]::Hotkey(0x77)
    $keepFocus = { Assert-That (([ProbeNative]::GetForegroundWindow() -eq $fixture.Handle) -and $first.Focused) 'Overlay stole editor focus' }
    Wait-For { (Count-Event 'recording') -eq 1 } 'real F8 registration' 15 $keepFocus
    $overlay = Window-From-Event 'ready'
    Assert-That ($overlay -ne [IntPtr]::Zero) 'Overlay HWND missing'
    $style = [ProbeNative]::GetWindowLongPtrW($overlay, -20).ToInt64()
    Assert-That (($style -band 0x08000080) -eq 0x08000080 -and ($style -band 0x40000) -eq 0) 'Wrong nonactivating/tool-window styles'
    [void][ProbeNative]::SetWindowLongPtrW($overlay, -20, [IntPtr]($style -band (-bnot 0x08000080)))
    $protected = [ProbeNative]::GetWindowLongPtrW($overlay, -20).ToInt64()
    Assert-That (($protected -band 0x08000080) -eq 0x08000080) 'Style guard did not survive rewrite'
    $rect = [ProbeNative+Rect]::new()
    [void][ProbeNative]::GetWindowRect($overlay, [ref]$rect)
    [ProbeNative]::Click(($rect.Right-20), ($rect.Top+20))
    Pump
    & $keepFocus
    Screenshot 'overlay-editor.png'
    Wait-For { $first.Text -eq $expected } 'Unicode consumed by external editor' 15 $keepFocus
    Assert-That ([Windows.Forms.Clipboard]::GetText() -eq 'probe-clipboard-sentinel') 'Clipboard changed during insertion'
    Pass 'overlay show, click and style rewrite preserve input focus; Chinese and emoji consumed; clipboard preserved'

    $first.Clear(); $recordings = Count-Event 'recording'
    [ProbeNative]::Hotkey(0x77)
    Wait-For { (Count-Event 'recording') -gt $recordings } 'cancel run starts'
    [ProbeNative]::Hotkey(0x78)
    Wait-For { (Count-Event 'cancelled') -gt 0 } 'F9 cancels'
    $until = [DateTime]::UtcNow.AddSeconds(5)
    while ([DateTime]::UtcNow -lt $until) { Pump }
    Assert-That ($first.Text -eq '') 'Cancelled result was inserted'
    Pass 'cancel invalidates delayed writeback'

    Focus-First
    $recordings = Count-Event 'recording'; $blocked = Count-Event 'blocked'
    [ProbeNative]::Hotkey(0x77)
    Wait-For { (Count-Event 'recording') -gt $recordings } 'same-window test starts'
    [void]$second.Focus()
    Wait-For { (Count-Event 'blocked') -gt $blocked } 'same-window input switch blocks writeback'
    Assert-That ($first.Text -eq '' -and $second.Text -eq '') 'Result went into a different field'
    Pass 'switching input fields within one window blocks writeback'

    Focus-First
    $recordings = Count-Event 'recording'; $blocked = Count-Event 'blocked'
    [ProbeNative]::Hotkey(0x77)
    Wait-For { (Count-Event 'recording') -gt $recordings } 'cross-window test starts'
    $other.Show(); $other.Activate(); [void][ProbeNative]::SetForegroundWindow($other.Handle)
    Wait-For { [ProbeNative]::GetForegroundWindow() -eq $other.Handle } 'other window focused'
    Wait-For { (Count-Event 'blocked') -gt $blocked } 'cross-window switch blocks writeback'
    Assert-That ($first.Text -eq '') 'Background target was written'
    Assert-That ([ProbeNative]::GetForegroundWindow() -eq $other.Handle) 'App restored focus unexpectedly'
    Pass 'switching windows keeps result in history without restoring focus'

    $other.Hide(); Focus-First
    $first.Text = 'before OLD after'; $first.Select(7,3)
    [ProbeNative]::Hotkey(0x7A)
    Wait-For { $first.Text -eq 'before Mock rewritten selection / 模拟改写结果 after' } 'selection replacement'
    Pass 'real selected text is replaced by mock rewrite via F11'

    $first.Clear()
    for ($i=1; $i -le 2; $i++) {
        [ProbeNative]::Hotkey(0x77)
        $n = $i
        Wait-For { $first.Text -eq ($expected * $n) } 'repeated dictation'
    }
    Pass 'repeated overlay show/hide and ordered sequential writeback'

    [ProbeNative]::Hotkey(0x79)
    Wait-For { (Count-Event 'ask_ready') -gt 0 } 'interactive Ask opens'
    $ask = Window-From-Event 'ask_ready'
    Wait-For { [ProbeNative]::GetForegroundWindow() -eq $ask } 'Ask takes focus intentionally'
    [Windows.Forms.SendKeys]::SendWait('hello iced{ENTER}')
    Wait-For { @((Events) | Where-Object { $_.event -eq 'ask' -and $_.detail -eq 'Mock: hello iced' }).Count -gt 0 } 'Iced input and submit'
    Screenshot 'ask-window.png'
    [void][ProbeNative]::PostMessage($ask, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
    Wait-For { ![ProbeNative]::IsWindow($ask) } 'Ask disposal'
    $asks = Count-Event 'ask_ready'
    Focus-First; [ProbeNative]::Hotkey(0x79)
    Wait-For { (Count-Event 'ask_ready') -gt $asks } 'Ask reopens'
    Pass 'interactive Ask accepts typing, submits mock reply, closes and reopens'

    $main = Window-From-Event 'main_ready'
    Assert-That ($main -ne [IntPtr]::Zero) 'Main HWND missing'
    [void][ProbeNative]::PostMessage($main, 0x10, [IntPtr]::Zero, [IntPtr]::Zero)
    Wait-For { $process.HasExited } 'closing main exits all windows'
    foreach ($key in 0x77,0x78,0x79,0x7A) {
        $registered = [ProbeNative]::RegisterHotKey([IntPtr]::Zero, 100, 0x4003, $key)
        try { Assert-That $registered "Hotkey $key was not released on exit" }
        finally { if ($registered) { [void][ProbeNative]::UnregisterHotKey([IntPtr]::Zero,100) } }
    }
    Pass 'main close disposes all windows and releases native hotkeys'
} catch {
    $results.Add(@{name='smoke'; status='failed'; error=$_.Exception.Message})
    try { Screenshot 'failure.png' } catch { }
    throw
} finally {
    if ($process -and !$process.HasExited) { Stop-Process -Id $process.Id -Force; $process.WaitForExit() }
    $fixture.Dispose(); $other.Dispose()
    $results | ConvertTo-Json -Depth 5 | Set-Content (Join-Path $ReportDir 'smoke-results.json')
    Remove-Item Env:OPENLESS_PROBE_REPORT -ErrorAction SilentlyContinue
}
