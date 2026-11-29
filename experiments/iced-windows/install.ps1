param([string]$InstallDir = (Join-Path $env:LOCALAPPDATA 'Programs\OpenLess-Iced-Probe'))
$ErrorActionPreference = 'Stop'
$product = 'OpenLess.Iced.Windows.Probe'
$InstallDir = [IO.Path]::GetFullPath($InstallDir).TrimEnd('\')
$sourceDir = [IO.Path]::GetFullPath($PSScriptRoot).TrimEnd('\')
$markerPath = Join-Path $InstallDir '.openless-iced-probe.json'
$exe = Join-Path $InstallDir 'openless-iced-probe.exe'
$registryPath = 'HKCU:\Software\Microsoft\Windows\CurrentVersion\Uninstall\OpenLessIcedProbe'
$files = @('openless-iced-probe.exe','README.md','TEST-MATRIX.md','run.ps1',
    'install.ps1','uninstall.ps1','install.cmd','uninstall.cmd','source-sha.txt','exe-sha256.txt')

if ($sourceDir -eq $InstallDir) { throw 'Run install.cmd from the extracted download, outside the installation directory.' }
foreach ($file in $files) {
    if (!(Test-Path -LiteralPath (Join-Path $sourceDir $file) -PathType Leaf)) { throw "Missing package file: $file" }
}
$expectedHash = (Get-Content (Join-Path $sourceDir 'exe-sha256.txt') -Raw).Trim()
if ((Get-FileHash (Join-Path $sourceDir 'openless-iced-probe.exe') -Algorithm SHA256).Hash -ne $expectedHash) {
    throw 'Executable SHA256 does not match the package. Download and extract it again.'
}
if (Test-Path -LiteralPath $InstallDir) {
    if ((Get-Item -LiteralPath $InstallDir).Attributes -band [IO.FileAttributes]::ReparsePoint) { throw 'Installation directory must not be a link.' }
    if (Test-Path -LiteralPath $markerPath) {
        $marker = Get-Content -LiteralPath $markerPath -Raw | ConvertFrom-Json
        if ($marker.product -ne $product -or $marker.directory -ne $InstallDir) { throw 'Installation marker does not match this demo.' }
    } elseif (@(Get-ChildItem -LiteralPath $InstallDir -Force).Count) {
        throw 'Installation directory contains files from another source.'
    }
}
$previous = Get-ItemProperty -LiteralPath $registryPath -ErrorAction SilentlyContinue
if ($previous -and ($previous.ProbeOwner -ne $product -or $previous.InstallLocation -ne $InstallDir)) {
    throw 'Another installation owns the demo uninstall entry. Uninstall it first.'
}
if (Get-Process -Name openless-iced-probe -ErrorAction SilentlyContinue | Where-Object { $_.Path -eq $exe }) {
    throw 'Close the installed demo before installing again.'
}
New-Item -ItemType Directory -Path $InstallDir -Force | Out-Null
foreach ($file in $files) {
    $destination = Join-Path $InstallDir $file
    if ((Test-Path -LiteralPath $destination) -and ((Get-Item -LiteralPath $destination).Attributes -band [IO.FileAttributes]::ReparsePoint)) {
        throw "Refusing to overwrite a linked file: $file"
    }
    Copy-Item -LiteralPath (Join-Path $sourceDir $file) -Destination $destination -Force
}
@{product=$product; directory=$InstallDir; source=(Get-Content (Join-Path $sourceDir 'source-sha.txt') -Raw).Trim()} |
    ConvertTo-Json | Set-Content -LiteralPath $markerPath -Encoding UTF8

# WScript.Shell uses the system ANSI code page and rejects some Unicode paths.
$shell = New-Object -ComObject Shell.Application
function New-ProbeShortcut([string]$path, [string]$target, [string]$arguments = '') {
    if (!(Test-Path -LiteralPath $path)) { New-Item -ItemType File -Path $path | Out-Null }
    $folder = $shell.NameSpace((Split-Path -Parent $path))
    $shortcut = $folder.ParseName((Split-Path -Leaf $path)).GetLink
    $shortcut.Path = $target
    $shortcut.Arguments = $arguments
    $shortcut.WorkingDirectory = $InstallDir
    [void]$shortcut.SetIconLocation($exe, 0)
    $shortcut.Save($path)
}
$menu = Join-Path ([Environment]::GetFolderPath('Programs')) 'OpenLess Iced Probe'
New-Item -ItemType Directory -Path $menu -Force | Out-Null
foreach ($path in @((Join-Path $menu 'OpenLess Iced Probe.lnk'),
                    (Join-Path ([Environment]::GetFolderPath('Desktop')) 'OpenLess Iced Probe.lnk'))) {
    New-ProbeShortcut $path $exe
}
$powershell = Join-Path $env:SystemRoot 'System32\WindowsPowerShell\v1.0\powershell.exe'
$uninstallArgs = '-NoProfile -ExecutionPolicy Bypass -File "' + (Join-Path $InstallDir 'uninstall.ps1') + '"'
New-ProbeShortcut (Join-Path $menu 'Uninstall OpenLess Iced Probe.lnk') $powershell $uninstallArgs
New-Item -Path $registryPath -Force | Out-Null
@{DisplayName='OpenLess Iced Probe'; DisplayVersion='0.1.0'; Publisher='OpenLess';
    InstallLocation=$InstallDir; DisplayIcon=$exe; ProbeOwner=$product;
    UninstallString=('"' + $powershell + '" ' + $uninstallArgs)}.GetEnumerator() | ForEach-Object {
    New-ItemProperty -Path $registryPath -Name $_.Key -Value $_.Value -PropertyType String -Force | Out-Null
}
New-ItemProperty -Path $registryPath -Name NoModify -Value 1 -PropertyType DWord -Force | Out-Null
New-ItemProperty -Path $registryPath -Name NoRepair -Value 1 -PropertyType DWord -Force | Out-Null
Write-Host "Installed: $InstallDir"
Write-Host 'Start the demo from its desktop or Start menu shortcut.'
Write-Host 'Uninstall from Windows Settings > Apps, the Start menu, or uninstall.cmd.'
