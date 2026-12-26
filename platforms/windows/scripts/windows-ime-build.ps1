param(
  [ValidateSet("Debug", "Release")]
  [string]$Configuration = "Release",
  [ValidateSet("x64", "Win32")]
  [string]$Platform = "x64",
  [string]$OutputDirectory = "",
  [string]$IntermediateDirectory = ""
)

$ErrorActionPreference = "Stop"

function Find-MSBuild {
  $cmd = Get-Command MSBuild.exe -ErrorAction SilentlyContinue
  if ($cmd) {
    return $cmd.Source
  }

  $vswhere = Join-Path ${env:ProgramFiles(x86)} "Microsoft Visual Studio\Installer\vswhere.exe"
  if (Test-Path $vswhere) {
    $found = & $vswhere -latest -products * -requires Microsoft.Component.MSBuild -find "MSBuild\Current\Bin\MSBuild.exe" 2>$null |
      Select-Object -First 1
    if ($found -and (Test-Path $found)) {
      return $found
    }
  }

  $candidates = @(
    "${env:ProgramFiles}\Microsoft Visual Studio\2022\Community\MSBuild\Current\Bin\MSBuild.exe",
    "${env:ProgramFiles}\Microsoft Visual Studio\2022\BuildTools\MSBuild\Current\Bin\MSBuild.exe"
  )
  foreach ($candidate in $candidates) {
    if (Test-Path $candidate) {
      return $candidate
    }
  }

  throw "MSBuild.exe not found. Install Visual Studio Build Tools or run from Developer PowerShell."
}

function Get-FullPathWithTrailingSlash($Path) {
  $fullPath = [System.IO.Path]::GetFullPath($Path)
  if (-not $fullPath.EndsWith("\")) {
    return "$fullPath\"
  }
  return $fullPath
}

$windowsRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$imeProject = Join-Path $windowsRoot "ime\OpenLessIme.vcxproj"
$setupProject = Join-Path $windowsRoot "ime\OpenLessImeSetup.vcxproj"
$defaultPlatformFolder = if ($Platform -eq "Win32") { "Win32" } else { $Platform }
$defaultOutputDirectory = Join-Path $windowsRoot "ime\$defaultPlatformFolder\$Configuration"
$defaultIntermediateDirectory = Join-Path $windowsRoot "ime\obj\$defaultPlatformFolder\$Configuration"
$msbuild = Find-MSBuild

if (-not (Test-Path $imeProject)) {
  throw "Project not found: $imeProject"
}

Write-Host "[build] $Configuration $Platform"
$outputDirectory = if ([string]::IsNullOrWhiteSpace($OutputDirectory)) { $defaultOutputDirectory } else { $OutputDirectory }
$outputDirectoryPath = Get-FullPathWithTrailingSlash $outputDirectory
New-Item -ItemType Directory -Force -Path $outputDirectoryPath | Out-Null

$intermediateDirectory = if ([string]::IsNullOrWhiteSpace($IntermediateDirectory)) { $defaultIntermediateDirectory } else { $IntermediateDirectory }
$intermediateDirectoryPath = Get-FullPathWithTrailingSlash $intermediateDirectory
New-Item -ItemType Directory -Force -Path $intermediateDirectoryPath | Out-Null

& $msbuild $imeProject "/p:Configuration=$Configuration" "/p:Platform=$Platform" "/p:OutDir=$outputDirectoryPath" "/p:IntDir=$intermediateDirectoryPath"
if ($LASTEXITCODE -ne 0) {
  throw "OpenLessIme build failed with exit code $LASTEXITCODE"
}

$dll = Join-Path $outputDirectoryPath "OpenLessIme.dll"
if (-not (Test-Path $dll)) {
  throw "OpenLessIme.dll was not produced: $dll"
}
Write-Host "[ok] $dll"

if ($Platform -eq "x64") {
  if (-not (Test-Path $setupProject)) {
    throw "Project not found: $setupProject"
  }
  # Isolate IntDir so registry.obj/tlog/pdb never collide with the DLL project.
  $setupIntermediatePath = Get-FullPathWithTrailingSlash (Join-Path $intermediateDirectoryPath "OpenLessImeSetup")
  New-Item -ItemType Directory -Force -Path $setupIntermediatePath | Out-Null
  & $msbuild $setupProject "/p:Configuration=$Configuration" "/p:Platform=x64" "/p:OutDir=$outputDirectoryPath" "/p:IntDir=$setupIntermediatePath"
  if ($LASTEXITCODE -ne 0) {
    throw "OpenLessImeSetup build failed with exit code $LASTEXITCODE"
  }
  $setupExe = Join-Path $outputDirectoryPath "OpenLessImeSetup.exe"
  if (-not (Test-Path $setupExe)) {
    throw "OpenLessImeSetup.exe was not produced: $setupExe"
  }
  Write-Host "[ok] $setupExe"
}
