param([Parameter(Mandatory)][string]$PackageDir, [Parameter(Mandatory)][string]$InstallDir,
    [Parameter(Mandatory)][string]$ReportDir)
$ErrorActionPreference = 'Stop'
$InstallDir = [IO.Path]::GetFullPath($InstallDir).TrimEnd('\')
$registryPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenLessIcedProbe'
$desktopLink = Join-Path ([Environment]::GetFolderPath('Desktop')) 'OpenLess Iced Probe.lnk'
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'OpenLess Iced Probe'
$results = [Collections.Generic.List[object]]::new()
$previousReport = $env:OPENLESS_PROBE_REPORT
function Check([bool]$ok, [string]$name) {
    if (!$ok) { throw $name }
    $results.Add(@{name=$name; status='passed'})
}
try {
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$PackageDir/install.ps1" -InstallDir $InstallDir
    if ($LASTEXITCODE) { throw 'Windows PowerShell 5.1 install failed' }
    $exe = Join-Path $InstallDir 'openless-iced-probe.exe'
    Check ((Get-FileHash $exe).Hash -eq (Get-FileHash "$PackageDir/openless-iced-probe.exe").Hash) 'installed exe matches package'
    $shell = New-Object -ComObject Shell.Application
    function Link-Target([string]$path) {
        return $shell.NameSpace((Split-Path -Parent $path)).ParseName((Split-Path -Leaf $path)).GetLink.Path
    }
    Check ((Link-Target $desktopLink) -eq $exe) 'desktop shortcut targets installed demo'
    Check ((Link-Target (Join-Path $menu 'OpenLess Iced Probe.lnk')) -eq $exe) 'Start menu shortcut targets installed demo'
    $entry = Get-ItemProperty -LiteralPath $registryPath
    Check ($entry.InstallLocation -eq $InstallDir -and $entry.ProbeOwner -eq 'OpenLess.Iced.Windows.Probe') 'per-user uninstall entry belongs to demo'
    Set-Content (Join-Path $InstallDir 'keep-me.txt') 'user file sentinel'
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$PackageDir/install.ps1" -InstallDir $InstallDir
    if ($LASTEXITCODE) { throw 'Reinstall failed' }
    Check (Test-Path (Join-Path $InstallDir 'keep-me.txt')) 'reinstall preserves additional user files'
    $env:OPENLESS_PROBE_REPORT = Join-Path $ReportDir 'installed-startup.jsonl'
    Start-Process -FilePath $desktopLink
    $limit = [DateTime]::UtcNow.AddSeconds(20)
    $ready = $false
    do {
        Start-Sleep -Milliseconds 100
        if (Test-Path $env:OPENLESS_PROBE_REPORT) {
            $ready = @(Get-Content $env:OPENLESS_PROBE_REPORT | ForEach-Object {
                try { $_ | ConvertFrom-Json } catch { }
            } | Where-Object event -eq 'ready').Count -gt 0
        }
    } while (!$ready -and [DateTime]::UtcNow -lt $limit)
    Check $ready 'desktop shortcut launches Iced from Unicode installation path'
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$InstallDir/uninstall.ps1"
    if ($LASTEXITCODE) { throw 'Uninstall failed' }
    Check (!(Test-Path $exe) -and !(Test-Path $registryPath) -and !(Test-Path $desktopLink) -and !(Test-Path $menu)) 'uninstall removes owned application, registry and shortcuts'
    Check ((Get-Content (Join-Path $InstallDir 'keep-me.txt') -Raw).Trim() -eq 'user file sentinel') 'uninstall preserves additional user files'
    Check (!(Get-Process -Name openless-iced-probe -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe })) 'uninstall stops the installed demo process'
} catch {
    $results.Add(@{name='installation'; status='failed'; error=$_.Exception.Message})
    throw
} finally {
    if (Test-Path (Join-Path $InstallDir '.openless-iced-probe.json')) {
        & powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$PackageDir/uninstall.ps1" -InstallDir $InstallDir
    }
    $results | ConvertTo-Json -Depth 5 | Set-Content (Join-Path $ReportDir 'installation-results.json')
    $env:OPENLESS_PROBE_REPORT = $previousReport
}
