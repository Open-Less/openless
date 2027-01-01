param(
  [string]$ArtifactsRoot = "",
  [switch]$SkipRustInstall,
  [switch]$SkipNpmCi,
  [switch]$CleanArtifacts
)

$ErrorActionPreference = "Stop"

$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
$packagingRoot = (Resolve-Path (Join-Path $repoRoot "packaging\desktop")).Path
$desktopRoot = (Resolve-Path (Join-Path $repoRoot "apps\desktop")).Path
$targetRoot = Join-Path $desktopRoot "target"
$releaseRoot = Join-Path $targetRoot "release"
$cli = (Resolve-Path (Join-Path $repoRoot "scripts\cicd\cli.mjs")).Path
if ([string]::IsNullOrWhiteSpace($ArtifactsRoot)) {
  $ArtifactsRoot = Join-Path $repoRoot ".artifacts\windows-msvc"
}

function Add-PathEntry($PathEntry) {
  if ([string]::IsNullOrWhiteSpace($PathEntry) -or -not (Test-Path $PathEntry)) {
    return
  }
  $entries = $env:PATH -split ";"
  if ($entries -notcontains $PathEntry) {
    $env:PATH = "$PathEntry;$env:PATH"
  }
}

function Test-Command($Name) {
  return $null -ne (Get-Command $Name -ErrorAction SilentlyContinue)
}

function Install-RustMsvcToolchain {
  $cargoBin = Join-Path $env:USERPROFILE ".cargo\bin"
  Add-PathEntry $cargoBin

  $hasRustup = Test-Command "rustup"
  $hasCargo = Test-Command "cargo"
  $hasRustc = Test-Command "rustc"
  $hasToolchain = $false
  if ($hasRustup) {
    $toolchains = & cmd.exe /d /c "rustup toolchain list 2>nul"
    $hasToolchain = $LASTEXITCODE -eq 0 -and $toolchains -match "stable-x86_64-pc-windows-msvc"
  }

  if ($hasRustup -and $hasCargo -and $hasRustc -and $hasToolchain) {
    Write-Host "[ok] Rust MSVC toolchain already installed"
    return
  }

  if ($SkipRustInstall) {
    throw "Rust MSVC toolchain is missing. Re-run without -SkipRustInstall to install it automatically."
  }

  Write-Host "[info] Installing Rust stable-x86_64-pc-windows-msvc"
  [Net.ServicePointManager]::SecurityProtocol = [Net.SecurityProtocolType]::Tls12
  $rustupInit = Join-Path $env:TEMP "rustup-init-x86_64-pc-windows-msvc.exe"
  Invoke-WebRequest -Uri "https://win.rustup.rs/x86_64" -OutFile $rustupInit
  & $rustupInit -y --default-toolchain stable-x86_64-pc-windows-msvc

  Add-PathEntry $cargoBin
  & rustup toolchain install stable-x86_64-pc-windows-msvc
  & rustup default stable-x86_64-pc-windows-msvc

  if (-not (Test-Command "cargo") -or -not (Test-Command "rustc")) {
    throw "Rust installation finished, but cargo/rustc is still not available in PATH."
  }
}

function Find-VsDevCmd {
  $candidates = @()

  $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
  if (Test-Path $vswhere) {
    $installPath = & $vswhere -latest -products * -requires Microsoft.VisualStudio.Component.VC.Tools.x86.x64 -property installationPath 2>$null
    if (-not [string]::IsNullOrWhiteSpace($installPath)) {
      $candidates += (Join-Path $installPath "Common7\Tools\VsDevCmd.bat")
    }
  }

  $candidates += @(
    (Join-Path $env:ProgramFiles "Microsoft Visual Studio\2022\Community\Common7\Tools\VsDevCmd.bat"),
    (Join-Path $env:ProgramFiles "Microsoft Visual Studio\2022\Professional\Common7\Tools\VsDevCmd.bat"),
    (Join-Path $env:ProgramFiles "Microsoft Visual Studio\2022\Enterprise\Common7\Tools\VsDevCmd.bat"),
    (Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\2022\BuildTools\Common7\Tools\VsDevCmd.bat")
  )

  foreach ($candidate in $candidates) {
    if (Test-Path $candidate) {
      return (Resolve-Path $candidate).Path
    }
  }

  throw "VsDevCmd.bat not found. Install Visual Studio 2022 Build Tools with the Desktop development with C++ workload."
}

function Get-PackageVersion {
  $versionState = Get-Content -LiteralPath (Join-Path $repoRoot "version.json") -Raw | ConvertFrom-Json
  return $versionState.version
}

function Reset-ArtifactsRoot {
  if (-not $CleanArtifacts) {
    New-Item -ItemType Directory -Force -Path $ArtifactsRoot | Out-Null
    return
  }

  $resolvedRepoRoot = (Resolve-Path $repoRoot).Path
  if (Test-Path $ArtifactsRoot) {
    $resolvedArtifactsRoot = (Resolve-Path $ArtifactsRoot).Path
    if (-not $resolvedArtifactsRoot.StartsWith($resolvedRepoRoot.TrimEnd('\', '/') + [IO.Path]::DirectorySeparatorChar, [System.StringComparison]::OrdinalIgnoreCase)) {
      throw "-CleanArtifacts refuses to delete output outside the repo root: $resolvedArtifactsRoot"
    }
    Remove-Item -LiteralPath $resolvedArtifactsRoot -Recurse -Force
  }
  New-Item -ItemType Directory -Force -Path $ArtifactsRoot | Out-Null
}

function Copy-WindowsArtifacts {
  $version = Get-PackageVersion
  $installers = @(Get-ChildItem -Path (Join-Path $releaseRoot "bundle\*\OpenLess_*") -File |
    Where-Object { $_.Extension -in '.exe', '.msi' -and $_.Name.Contains("_${version}_") })
  if (-not $installers.Count) { throw "No installer for OpenLess $version" }
  Reset-ArtifactsRoot
  foreach ($installer in $installers) {
    Copy-Item -LiteralPath $installer.FullName -Destination $ArtifactsRoot -Force
  }
  $portableName = "OpenLess_${version}_x64_portable"
  $stage = Join-Path $ArtifactsRoot (".openless-" + [guid]::NewGuid().ToString("N"))
  $portable = Join-Path $stage $portableName
  try {
    New-Item -ItemType Directory -Path $portable -Force | Out-Null
    Copy-Item -LiteralPath (Join-Path $releaseRoot "openless.exe") -Destination $portable
    Copy-Item -LiteralPath (Join-Path $targetRoot "native-licenses") -Destination (Join-Path $portable "licenses") -Recurse
    foreach ($arch in 'x64', 'x86') {
      $ime = Join-Path $portable "windows-ime\$arch"
      New-Item -ItemType Directory -Path $ime -Force | Out-Null
      Copy-Item -LiteralPath (Join-Path $targetRoot "windows-ime-msvc\$arch\Release\OpenLessIme.dll") -Destination $ime
    }
    $zip = Join-Path $ArtifactsRoot "$portableName.zip"
    Compress-Archive -LiteralPath $portable -DestinationPath $zip -CompressionLevel Optimal -Force
    Get-FileHash -Algorithm SHA256 -LiteralPath $zip | Format-List
  } finally {
    if (Test-Path -LiteralPath $stage) { Remove-Item -LiteralPath $stage -Recurse -Force }
  }
}

Push-Location $packagingRoot
try {
  Write-Host "[info] Packaging root: $packagingRoot"
  Install-RustMsvcToolchain

  $vsDevCmd = Find-VsDevCmd
  Write-Host "[ok] VsDevCmd.bat -> $vsDevCmd"

  if (-not (Test-Command "node") -or -not (Test-Command "npm.cmd")) {
    throw "Node.js/npm.cmd not found. Install Node.js before packaging."
  }

  if ($SkipNpmCi) {
    if (-not (Test-Path (Join-Path $packagingRoot "node_modules"))) {
      throw "-SkipNpmCi was set, but node_modules does not exist."
    }
    Write-Host "[info] Skipping npm.cmd ci"
  } else {
    npm.cmd ci
    if ($LASTEXITCODE -ne 0) { throw "npm ci failed with exit $LASTEXITCODE" }
  }

  $buildCommand = "call `"$vsDevCmd`" -arch=x64 -host_arch=x64 && node `"$cli`" windows --mode release"
  & cmd.exe /d /c $buildCommand
  if ($LASTEXITCODE -ne 0) { throw "Windows packaging failed with exit $LASTEXITCODE" }
  Copy-WindowsArtifacts
} finally {
  Pop-Location
}
