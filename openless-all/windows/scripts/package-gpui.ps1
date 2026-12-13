#requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Binary,
    [Parameter(Mandatory)][string]$OutputDirectory
)

$ErrorActionPreference = 'Stop'
if (-not $IsWindows) { throw 'Packaging requires a Windows x64 runner.' }
if (![IO.Path]::IsPathFullyQualified($Binary) -or ![IO.Path]::IsPathFullyQualified($OutputDirectory)) {
    throw 'Binary and OutputDirectory must be absolute paths.'
}
$Binary = (Get-Item -LiteralPath $Binary).FullName
if ([IO.Path]::GetFileName($Binary) -ine 'openless.exe') { throw 'Expected openless.exe.' }
$output = [IO.Path]::TrimEndingDirectorySeparator([IO.Path]::GetFullPath($OutputDirectory))
if (Test-Path -LiteralPath $output) {
    if (!(Test-Path -LiteralPath $output -PathType Container) -or (Get-ChildItem -Force -LiteralPath $output)) {
        throw 'Use a new or empty output directory.'
    }
}
$windowsRoot = Split-Path $PSScriptRoot -Parent
$source = Join-Path $windowsRoot 'src-tauri'
$cli = (Get-Item -LiteralPath (Join-Path $windowsRoot '../app/node_modules/@tauri-apps/cli/tauri.js')).FullName
$versionModule = (Get-Item -LiteralPath (Join-Path $windowsRoot '../../scripts/cicd/lib/version.mjs')).FullName
$config = Get-Content -Raw -LiteralPath (Join-Path $source 'tauri.conf.json') | ConvertFrom-Json -AsHashtable
$version = $config.version
$parseVersion = @'
import { pathToFileURL } from 'node:url';
const { parseVersion } = await import(pathToFileURL(process.argv[1]));
console.log(parseVersion(process.argv[2]).wixVersion);
'@
$wixVersion = & node --input-type=module -e $parseVersion $versionModule $version
if ($LASTEXITCODE -ne 0 -or $wixVersion -notmatch '^\d+\.\d+\.\d+\.\d+$') { throw 'Invalid WiX version.' }
$sevenZip = (Get-Command 7z.exe -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source
$signUpdates = ![string]::IsNullOrWhiteSpace($env:TAURI_SIGNING_PRIVATE_KEY)

function Assert-PeMachine([string]$Path, [int]$Machine) {
    $reader = [IO.BinaryReader]::new([IO.File]::OpenRead($Path))
    try {
        if ($reader.ReadUInt16() -ne 0x5a4d) { throw "Invalid executable header: $Path" }
        $reader.BaseStream.Position = 0x3c
        $reader.BaseStream.Position = $reader.ReadUInt32()
        if ($reader.ReadUInt32() -ne 0x4550 -or $reader.ReadUInt16() -ne $Machine) {
            throw "Unexpected PE architecture: $Path"
        }
    } finally { $reader.Dispose() }
}

function Get-SingleFile([string]$Directory, [string]$Pattern) {
    $files = @(Get-ChildItem -LiteralPath $Directory -File -Filter $Pattern)
    if ($files.Count -ne 1 -or $files[0].Length -eq 0) { throw "Expected one nonempty $Pattern in $Directory" }
    return $files[0]
}

function Assert-InstallerPayload([IO.FileInfo]$Installer, [string]$Destination, [hashtable]$Expected) {
    [IO.Directory]::CreateDirectory($Destination) | Out-Null
    if ($Installer.Extension -eq '.msi') {
        # Administrative extraction avoids registering the IME on the build machine.
        $arguments = '/a "{0}" /qn /norestart TARGETDIR="{1}"' -f $Installer.FullName, $Destination
        $process = Start-Process msiexec.exe -ArgumentList $arguments -Wait -PassThru
        if ($process.ExitCode -ne 0) { throw "MSI extraction failed ($($process.ExitCode))." }
    } else {
        & $sevenZip x -y -bd "-o$Destination" $Installer.FullName | Out-Host
        if ($LASTEXITCODE -ne 0) { throw 'NSIS extraction failed.' }
    }
    $files = @(Get-ChildItem -LiteralPath $Destination -Force -File -Recurse)
    $main = @($files | Where-Object Name -eq 'openless.exe')
    if ($main.Count -ne 1) { throw "Expected one installed openless.exe in $Installer" }
    foreach ($file in $files) {
        if ($file.Name -match 'webview2|msedge|openless-native-capsule' -or
            ($file.Extension -eq '.exe' -and $file.Name -notin 'openless.exe','uninstall.exe','Uninstall OpenLess.exe')) {
            throw "Unexpected bundled executable or runtime: $($file.Name)"
        }
    }
    foreach ($relative in $Expected.Keys) {
        $directory = [IO.Path]::Combine($main[0].DirectoryName, [IO.Path]::GetDirectoryName($relative))
        $file = Get-SingleFile $directory (Split-Path $relative -Leaf)
        if ((Get-FileHash -LiteralPath $file.FullName).Hash -ne $Expected[$relative]) {
            throw "Payload hash mismatch for $relative in $Installer"
        }
    }
}

Assert-PeMachine $Binary 0x8664
$dumpbin = (Get-Command dumpbin.exe -CommandType Application -ErrorAction SilentlyContinue | Select-Object -First 1).Source
if (!$dumpbin) {
    $vswhere = Join-Path ${env:ProgramFiles(x86)} 'Microsoft Visual Studio/Installer/vswhere.exe'
    $dumpbin = & $vswhere -latest -products '*' -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 `
        -find 'VC\Tools\MSVC\*\bin\Hostx64\x64\dumpbin.exe' | Select-Object -First 1
}
if (!$dumpbin) { throw 'Install Visual Studio MSVC x64 tools to inspect the input binary.' }
$imports = & $dumpbin /nologo /imports $Binary
if ($LASTEXITCODE -ne 0) { throw 'Cannot inspect the input PE imports.' }
if ($imports -match 'WebView2Loader|msedgewebview2|Microsoft\.Web\.WebView2') {
    throw 'The supplied binary imports WebView2.'
}
$work = Join-Path ([IO.Path]::GetTempPath()) "openless-gpui-$([guid]::NewGuid().ToString('N'))"
$project = Join-Path $work 'src-tauri'
$target = Join-Path $work 'target'
$release = Join-Path $target 'x86_64-pc-windows-msvc/release'
$previous = @{}
function Set-PackageEnvironment([string]$Name, [string]$Value) {
    if (!$previous.ContainsKey($Name)) { $previous[$Name] = [Environment]::GetEnvironmentVariable($Name) }
    [Environment]::SetEnvironmentVariable($Name, $Value)
}

[IO.Directory]::CreateDirectory($work) | Out-Null
try {
    [IO.Directory]::CreateDirectory($project) | Out-Null
    [IO.Directory]::CreateDirectory($release) | Out-Null
    Set-PackageEnvironment 'CARGO_TARGET_DIR' $target
    Copy-Item -LiteralPath $Binary -Destination $release
    $expected = @{ 'openless.exe' = (Get-FileHash -LiteralPath $Binary).Hash }

    # Keep the original publisher, package name and default binary for installer identity.
    $manifest = Get-Content -LiteralPath (Join-Path $source 'Cargo.toml') -Raw
    $package = [regex]::Match($manifest, '(?ms)^\[package\].*?(?=^\[)').Value
    if ($package -notmatch '(?m)^default-run\s*=\s*"openless"') { throw 'Unexpected Windows binary identity.' }
    $package += "`n[workspace]`n[[bin]]`nname = `"openless`"`npath = `"main.rs`"`n"
    Set-Content -LiteralPath (Join-Path $project 'Cargo.toml') -Value $package -Encoding utf8NoBOM
    New-Item -ItemType File -Path (Join-Path $project 'main.rs') | Out-Null
    $config.build = @{}
    [void]$config.Remove('app')
    [void]$config.bundle.Remove('externalBin')
    $config.bundle.createUpdaterArtifacts = $signUpdates
    $windows = $config.bundle.windows
    $windows.webviewInstallMode = @{ type = 'skip' }
    [void]$windows.Remove('minimumWebview2Version')
    $windows.wix.version = $wixVersion
    Copy-Item -LiteralPath (Join-Path $source 'icons') -Destination $project -Recurse
    $resources = @{}
    $staging = Join-Path $project 'resources'
    [IO.Directory]::CreateDirectory($staging) | Out-Null
    foreach ($entry in $config.bundle.resources.GetEnumerator()) {
        $resource = (Get-Item -LiteralPath (Join-Path $source $entry.Key)).FullName
        if ($resource -match '\.(exe|dll)$') { throw "Unexpected desktop resource: $resource" }
        $filename = [IO.Path]::GetFileName($resource)
        [IO.File]::Copy($resource, (Join-Path $staging $filename), $false)
        $resources["resources/$filename"] = $entry.Value
        $expected[$entry.Value] = (Get-FileHash -LiteralPath $resource).Hash
    }
    $config.bundle.resources = $resources

    $hook = (Get-Item -LiteralPath (Join-Path $source $windows.nsis.installerHooks)).FullName
    Copy-Item -LiteralPath $hook -Destination $project
    $windows.nsis.installerHooks = [IO.Path]::GetFileName($hook)
    $hookText = Get-Content -Raw -LiteralPath $hook
    $fragment = Get-Item -LiteralPath (Join-Path $source $windows.wix.fragmentPaths[0])
    $xml = (Get-Content -Raw -LiteralPath $fragment.FullName).Replace('{{version}}', $version)
    foreach ($arch in 'x64','x86') {
        $platform = if ($arch -eq 'x64') { 'x64' } else { 'Win32' }
        $machine = if ($arch -eq 'x64') { 0x8664 } else { 0x14c }
        $bin = Join-Path $work "ime/$arch"
        & (Join-Path $PSScriptRoot 'windows-ime-build.ps1') -Configuration Release -Platform $platform `
            -OutputDirectory $bin -IntermediateDirectory (Join-Path $work "obj/$arch")
        $dll = Join-Path $bin 'OpenLessIme.dll'
        Assert-PeMachine $dll $machine
        $expected["windows-ime/$arch/OpenLessIme-*.dll"] = (Get-FileHash -LiteralPath $dll).Hash
        $pattern = 'OPENLESS_IME_STAGE_AND_REPLACE\s+"{0}"\s+"(\w+)"' -f $arch
        $key = [regex]::Match($hookText, $pattern).Groups[1].Value
        if (!$key -or !$xml.Contains('$(env.' + $key + ')')) { throw "Inconsistent IME hooks for $arch" }
        Set-PackageEnvironment $key $dll
        $xml = $xml.Replace('$(env.' + $key + ')', [Security.SecurityElement]::Escape($dll))
    }
    Set-Content -LiteralPath (Join-Path $project $fragment.Name) -Value $xml -Encoding utf8NoBOM
    $windows.wix.fragmentPaths = @($fragment.Name)
    $config | ConvertTo-Json -Depth 64 | Set-Content -LiteralPath (Join-Path $project 'tauri.conf.json') -Encoding utf8NoBOM

    Push-Location -LiteralPath $work
    try {
        $bundleArgs = @('bundle','--ci','--target','x86_64-pc-windows-msvc','--bundles','nsis,msi')
        $helpText = & node $cli bundle --help
        if ($LASTEXITCODE -ne 0) { throw 'Unable to inspect Tauri CLI bundle options.' }
        if ($helpText -match '--no-binary-patching') { $bundleArgs += '--no-binary-patching' }
        & node $cli @bundleArgs
        if ($LASTEXITCODE -ne 0) { throw "Tauri bundle failed ($LASTEXITCODE)." }
    } finally { Pop-Location }

    $nsis = Get-SingleFile (Join-Path $release 'bundle/nsis') '*.exe'
    $msi = Get-SingleFile (Join-Path $release 'bundle/msi') '*.msi'
    $artifacts = @($nsis, $msi)
    foreach ($installer in $nsis, $msi) {
        Assert-InstallerPayload $installer (Join-Path $work "verify$($installer.Extension)") $expected
        if ($signUpdates) {
            $artifacts += Get-SingleFile $installer.DirectoryName "$($installer.Name).sig"
        }
    }
    [IO.Directory]::CreateDirectory($output) | Out-Null
    $published = @()
    try {
        foreach ($artifact in $artifacts) {
            $path = Join-Path $output $artifact.Name
            [IO.File]::Copy($artifact.FullName, $path, $false)
            $published += $path
            $hash = Get-FileHash -LiteralPath $path
            if ($hash.Hash -ne (Get-FileHash -LiteralPath $artifact.FullName).Hash) { throw "Copy failed: $path" }
            $hash
        }
    } catch {
        foreach ($path in $published) { Remove-Item -LiteralPath $path -Force }
        throw
    }
} finally {
    foreach ($name in $previous.Keys) { [Environment]::SetEnvironmentVariable($name, $previous[$name]) }
    Remove-Item -LiteralPath $work -Recurse -Force
}
