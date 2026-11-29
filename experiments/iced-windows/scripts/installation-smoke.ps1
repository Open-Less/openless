param([Parameter(Mandatory)][string]$PackageDir, [Parameter(Mandatory)][string]$InstallDir,
    [Parameter(Mandatory)][string]$ReportDir)
$ErrorActionPreference = 'Stop'
$InstallDir = [IO.Path]::GetFullPath($InstallDir).TrimEnd('\')
$registryPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenLessIcedProbe'
$desktopLink = Join-Path ([Environment]::GetFolderPath('Desktop')) 'OpenLess Iced Probe.lnk'
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'OpenLess Iced Probe'
$results = [Collections.Generic.List[object]]::new()
function Check([bool]$ok, [string]$name) {
    if (!$ok) { throw $name }
    $results.Add(@{name=$name; status='passed'})
}
try {
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$PackageDir/install.ps1" -InstallDir $InstallDir
    if ($LASTEXITCODE) { throw 'Windows PowerShell 5.1 install failed' }
    $exe = Join-Path $InstallDir 'openless-iced-probe.exe'
    Check ((Get-FileHash $exe).Hash -eq (Get-FileHash "$PackageDir/openless-iced-probe.exe").Hash) 'installed exe matches package'
    $shell = New-Object -ComObject WScript.Shell
    Check ($shell.CreateShortcut($desktopLink).TargetPath -eq $exe) 'desktop shortcut targets installed demo'
    Check ($shell.CreateShortcut((Join-Path $menu 'OpenLess Iced Probe.lnk')).TargetPath -eq $exe) 'Start menu shortcut targets installed demo'
    $entry = Get-ItemProperty -LiteralPath $registryPath
    Check ($entry.InstallLocation -eq $InstallDir -and $entry.ProbeOwner -eq 'OpenLess.Iced.Windows.Probe') 'per-user uninstall entry belongs to demo'
    Set-Content (Join-Path $InstallDir 'keep-me.txt') 'user file sentinel'
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$PackageDir/install.ps1" -InstallDir $InstallDir
    if ($LASTEXITCODE) { throw 'Reinstall failed' }
    Check (Test-Path (Join-Path $InstallDir 'keep-me.txt')) 'reinstall preserves additional user files'
    & powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$InstallDir/uninstall.ps1"
    if ($LASTEXITCODE) { throw 'Uninstall failed' }
    Check (!(Test-Path $exe) -and !(Test-Path $registryPath) -and !(Test-Path $desktopLink) -and !(Test-Path $menu)) 'uninstall removes owned application, registry and shortcuts'
    Check ((Get-Content (Join-Path $InstallDir 'keep-me.txt') -Raw).Trim() -eq 'user file sentinel') 'uninstall preserves additional user files'
} catch {
    $results.Add(@{name='installation'; status='failed'; error=$_.Exception.Message})
    throw
} finally {
    if (Test-Path (Join-Path $InstallDir '.openless-iced-probe.json')) {
        & powershell.exe -NoProfile -ExecutionPolicy Bypass -File "$PackageDir/uninstall.ps1" -InstallDir $InstallDir
    }
    $results | ConvertTo-Json -Depth 5 | Set-Content (Join-Path $ReportDir 'installation-results.json')
}
