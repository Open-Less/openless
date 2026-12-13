#requires -Version 7.2
[CmdletBinding()]
param(
    [Parameter(Mandatory)][string]$Binary,
    [Parameter(Mandatory)][string]$OutputDirectory
)

$ErrorActionPreference = 'Stop'
if (!$IsWindows -or ![Environment]::Is64BitProcess) { throw 'Packaging requires a Windows x64 runner.' }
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
$manifest = Get-Content -Raw -LiteralPath (Join-Path $windowsRoot '../app/crates/openless-gpui/Cargo.toml')
$version = [regex]::Match($manifest, '(?m)^version\s*=\s*"([^"]+)"').Groups[1].Value
if ($version -notmatch '^(\d+\.\d+\.\d+)(?:[-+][A-Za-z0-9.+_-]+)?$') { throw 'Invalid desktop version.' }
$wixVersion = $Matches[1]
$sevenZip = (Get-Command 7z.exe -CommandType Application -ErrorAction Stop | Select-Object -First 1).Source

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
$payload = Join-Path $work 'payload'
$wixRoots = @($env:WIX) + @(Get-ChildItem -LiteralPath ${env:ProgramFiles(x86)} -Directory -Filter 'WiX Toolset v3*' |
    Sort-Object Name -Descending | ForEach-Object FullName)
$wix = $wixRoots | Where-Object { $_ } | ForEach-Object {
    (Join-Path $_ 'bin')
    $_
} | Where-Object {
    (Test-Path -LiteralPath (Join-Path $_ 'candle.exe') -PathType Leaf) -and
    (Test-Path -LiteralPath (Join-Path $_ 'heat.exe') -PathType Leaf) -and
    (Test-Path -LiteralPath (Join-Path $_ 'light.exe') -PathType Leaf)
} | Select-Object -First 1
if (!$wix) { throw 'WiX Toolset v3 with heat, candle and light is required.' }
$nsis = Join-Path ${env:ProgramFiles(x86)} 'NSIS/makensis.exe'
if (!(Test-Path -LiteralPath $nsis -PathType Leaf)) { throw 'NSIS 3 is required.' }
$msiPath = Join-Path $work "OpenLess-GPUI-Dev-$version-x64.msi"
$exePath = Join-Path $work "OpenLess-GPUI-Dev-$version-x64-setup.exe"
try {
    [IO.Directory]::CreateDirectory($payload) | Out-Null
    $licenses = Join-Path $payload 'licenses'
    [IO.Directory]::CreateDirectory($licenses) | Out-Null
    Copy-Item -LiteralPath $Binary -Destination $payload
    Copy-Item -Path (Join-Path $windowsRoot '../app/crates/micyou-dsp/LICENSE*') -Destination $licenses
    Copy-Item -LiteralPath (Join-Path $windowsRoot '../app/crates/micyou-dsp/UPSTREAM.md') -Destination $licenses
    Copy-Item -LiteralPath (Join-Path $windowsRoot '../app/crates/openless-gpui/resources/icons-LICENSE') -Destination $licenses
    $dlls = @{}
    $hashes = @{}
    foreach ($arch in 'x64','x86') {
        $platform = if ($arch -eq 'x64') { 'x64' } else { 'Win32' }
        $bin = Join-Path $work "ime/$arch"
        & (Join-Path $PSScriptRoot 'windows-ime-build.ps1') -Configuration Release -Platform $platform `
            -OutputDirectory $bin -IntermediateDirectory (Join-Path $work "obj/$arch")
        $dll = Join-Path $bin 'OpenLessIme.dll'
        $machine = if ($arch -eq 'x64') { 0x8664 } else { 0x14c }
        Assert-PeMachine $dll $machine
        $exports = & $dumpbin /nologo /exports $dll
        if ($LASTEXITCODE -ne 0 -or !($exports -match '\bDllRegisterServer\b') -or
            !($exports -match '\bDllUnregisterServer\b')) {
            throw "Missing registration exports in $dll"
        }
        $dlls[$arch] = $dll
        $hashes[$arch] = (Get-FileHash -LiteralPath $dll -Algorithm SHA256).Hash
    }
    $tag = $hashes.x64.Substring(0, 12) + $hashes.x86.Substring(0, 12)
    $imeFile = "OpenLessIme-$version-$tag.dll"
    foreach ($arch in 'x64','x86') {
        $destination = Join-Path $payload "windows-ime/$arch"
        [IO.Directory]::CreateDirectory($destination) | Out-Null
        Copy-Item -LiteralPath $dlls[$arch] -Destination (Join-Path $destination $imeFile)
    }
    $helper = Get-Content -LiteralPath (Join-Path $PSScriptRoot 'gpui-dev.ime.ps1') -Raw
    $helper = $helper.Replace('@DLL_NAME@', $imeFile).Replace('@HASH_X64@', $hashes.x64).Replace('@HASH_X86@', $hashes.x86)
    $helperPath = Join-Path $payload 'gpui-dev.ime.ps1'
    Set-Content -LiteralPath $helperPath -Value $helper -Encoding utf8BOM
    $licenseDelete = Join-Path $work 'delete-licenses.nsh'
    $deletes = foreach ($license in Get-ChildItem -LiteralPath $licenses -File) {
        if ($license.Name -notmatch '^[a-z0-9_.+-]+$') { throw "Unexpected license filename: $($license.Name)" }
        'Delete "$INSTDIR\licenses\{0}"' -f $license.Name
    }
    Set-Content -LiteralPath $licenseDelete -Value $deletes -Encoding ascii
    $expected = @{}
    foreach ($file in Get-ChildItem -LiteralPath $payload -Recurse -File) {
        $expected[[IO.Path]::GetRelativePath($payload, $file.FullName)] = (Get-FileHash -LiteralPath $file.FullName).Hash
    }
    & $nsis '/V2' "/DPAYLOAD=$payload" "/DOUTPUT=$exePath" "/DIME_FILE=$imeFile" "/DLICENSE_DELETE=$licenseDelete" (Join-Path $PSScriptRoot 'gpui-dev.nsi')
    if ($LASTEXITCODE -ne 0) { throw 'NSIS packaging failed.' }
    $tree = Join-Path $work 'files.wxs'
    & (Join-Path $wix 'heat.exe') dir $payload -nologo -sfrag -srd -sreg -scom -ag -cg Payload -dr GpuiInstallDir -var var.Payload -out $tree
    if ($LASTEXITCODE -ne 0) { throw 'WiX directory harvesting failed.' }
    & (Join-Path $wix 'candle.exe') -nologo -arch x64 "-dPayload=$payload" "-dVersion=$wixVersion" -out "$work\" $tree (Join-Path $PSScriptRoot 'gpui-dev.wxs')
    if ($LASTEXITCODE -ne 0) { throw 'WiX compiler failed.' }
    & (Join-Path $wix 'light.exe') -nologo -out $msiPath (Join-Path $work 'files.wixobj') (Join-Path $work 'gpui-dev.wixobj')
    if ($LASTEXITCODE -ne 0) { throw 'WiX linker failed.' }
    foreach ($path in $msiPath, $exePath) {
        $file = Get-Item -LiteralPath $path
        Assert-InstallerPayload $file (Join-Path $work "verify$($file.Extension)") $expected
    }
    [IO.Directory]::CreateDirectory($output) | Out-Null
    Copy-Item -LiteralPath $msiPath,$exePath -Destination $output
} finally {
    if (Test-Path -LiteralPath $work) { Remove-Item -LiteralPath $work -Recurse -Force }
}
