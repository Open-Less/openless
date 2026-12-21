param(
  [string]$MirrorRoot = "$env:TEMP\openless-windows-gnu",
  [string]$ArtifactsRoot = "",
  [switch]$KeepMirror
)

$ErrorActionPreference = "Stop"

$windowsRoot = (Resolve-Path (Join-Path $PSScriptRoot "..")).Path
$repoRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\..\..")).Path
$buildRoot = $windowsRoot
$activeRepoRoot = $repoRoot
$usedMirror = $false
if ([string]::IsNullOrWhiteSpace($ArtifactsRoot)) {
  $ArtifactsRoot = Join-Path $repoRoot ".artifacts\windows-gnu"
}

if ($repoRoot -match "\s") {
  Write-Host "[info] Repo path contains spaces: $repoRoot"
  Write-Host "[info] Mirroring to no-space scratch build root: $MirrorRoot"
  New-Item -ItemType Directory -Force -Path $MirrorRoot | Out-Null
  Push-Location $repoRoot
  try {
    $inputs = @(& git -c core.quotePath=false ls-files --cached --others --exclude-standard -- .)
    if ($LASTEXITCODE -ne 0) { throw "Cannot enumerate platform mirror inputs" }
    $inputs = @($inputs | Where-Object {
      if ([string]::IsNullOrWhiteSpace($_)) { return $false }
      $src = Join-Path $repoRoot $_
      Test-Path -LiteralPath $src -PathType Leaf
    } | Sort-Object -Unique)
    $inputSet = [Collections.Generic.HashSet[string]]::new([string[]]$inputs, [StringComparer]::OrdinalIgnoreCase)
    $mirrorBase = [IO.Path]::GetFullPath($MirrorRoot).TrimEnd('\', '/')
    $mirrorPrefix = $mirrorBase + [IO.Path]::DirectorySeparatorChar
    $manifestPath = Join-Path $MirrorRoot ".openless-mirror-manifest.txt"
    function Resolve-MirrorInput([string]$relative) {
      $destination = [IO.Path]::GetFullPath((Join-Path $mirrorBase $relative))
      if (-not $destination.StartsWith($mirrorPrefix, [StringComparison]::OrdinalIgnoreCase)) {
        throw "Mirror input escapes mirror root: $relative"
      }
      $normalized = $relative -replace '\\', '/'
      if ($normalized -match '(^|/)node_modules(/|$)|^(?:(?:apps/desktop(?:/linux)?|platforms/(?:ios-host|android/rust|harmony/rust|linux/(?:host|runtime))|openless-all(?:/(?:app|desktop(?:/linux)?))?)/)?(?:target|dist|\.artifacts)(?:/|$)|^(?:openless-all/)?(?:ios/CoreHost|harmony/rust)/target(?:/|$)|^apps/ios/\.build(?:/|$)|^artifacts(?:/|$)|^platforms/windows/ime/(?:x64|Win32|Release|obj)(?:/|$)') {
        throw "Mirror input points to a protected cache: $relative"
      }
      $ancestor = $destination
      while ($ancestor -ne $mirrorBase) {
        if (Test-Path -LiteralPath $ancestor) {
          if ((Get-Item -LiteralPath $ancestor -Force).Attributes -band [IO.FileAttributes]::ReparsePoint) {
            throw "Mirror input traverses a reparse point: $relative"
          }
        }
        $ancestor = Split-Path $ancestor -Parent
      }
      return $destination
    }
    if (Test-Path -LiteralPath $manifestPath -PathType Leaf) {
      foreach ($previous in [IO.File]::ReadAllLines($manifestPath, [Text.Encoding]::UTF8)) {
        if ([string]::IsNullOrWhiteSpace($previous) -or $inputSet.Contains($previous)) { continue }
        $stale = Resolve-MirrorInput $previous
        if (Test-Path -LiteralPath $stale -PathType Leaf) {
          Remove-Item -LiteralPath $stale -Force
        }
        $parent = Split-Path $stale -Parent
        while ($parent -ne $mirrorBase -and (Test-Path -LiteralPath $parent -PathType Container)) {
          if (@(Get-ChildItem -LiteralPath $parent -Force).Count -ne 0) { break }
          Remove-Item -LiteralPath $parent -Force
          $parent = Split-Path $parent -Parent
        }
      }
    }
    foreach ($relative in $inputs) {
      $destination = Resolve-MirrorInput $relative
      New-Item -ItemType Directory -Force -Path (Split-Path $destination -Parent) | Out-Null
      Copy-Item -LiteralPath (Join-Path $repoRoot $relative) -Destination $destination -Force
    }
    [IO.File]::WriteAllLines($manifestPath, [string[]]$inputs, [Text.UTF8Encoding]::new($false))
  } finally {
    Pop-Location
  }
  $activeRepoRoot = (Resolve-Path $MirrorRoot).Path
  $buildRoot = (Resolve-Path (Join-Path $activeRepoRoot "platforms\windows")).Path
  $usedMirror = $true
}

$env:PATH = "$env:USERPROFILE\.cargo\bin;$env:USERPROFILE\scoop\persist\rustup\.cargo\bin;$env:USERPROFILE\scoop\apps\rustup\current\.cargo\bin;$env:USERPROFILE\scoop\apps\mingw\current\bin;$env:PATH"
$env:RUSTUP_TOOLCHAIN = "stable-x86_64-pc-windows-gnu"
$env:CARGO_BUILD_TARGET = "x86_64-pc-windows-gnu"

$cli = (Resolve-Path (Join-Path $activeRepoRoot "scripts\cicd\cli.mjs")).Path
$target = Join-Path $activeRepoRoot "apps\desktop\target"
$releaseRoot = Join-Path $target "x86_64-pc-windows-gnu\release"

Push-Location $buildRoot
try {
  & node $cli windows --mode release --toolchain gnu
  if ($LASTEXITCODE -ne 0) { throw "Windows GNU build failed with exit $LASTEXITCODE" }
  $artifactDevRoot = Join-Path $ArtifactsRoot "dev"
  New-Item -ItemType Directory -Force -Path $artifactDevRoot | Out-Null
  Copy-Item -LiteralPath (Join-Path $releaseRoot "openless.exe") -Destination $artifactDevRoot -Force
  Copy-Item -LiteralPath (Join-Path $target "native-licenses") -Destination $artifactDevRoot -Recurse -Force
} finally {
  Pop-Location
}

$artifactReleaseRoot = Join-Path $ArtifactsRoot "release"
New-Item -ItemType Directory -Force -Path $artifactReleaseRoot | Out-Null
Remove-Item -LiteralPath (Join-Path $artifactReleaseRoot "openless.exe") -Force -ErrorAction SilentlyContinue

if (Test-Path (Join-Path $releaseRoot "bundle")) {
  Copy-Item -LiteralPath (Join-Path $releaseRoot "bundle") -Destination $artifactReleaseRoot -Recurse -Force
}

if ($usedMirror -and (-not $KeepMirror)) {
  $resolvedMirror = (Resolve-Path $MirrorRoot).Path
  $resolvedTemp = (Resolve-Path $env:TEMP).Path
  if ($resolvedMirror.StartsWith($resolvedTemp, [System.StringComparison]::OrdinalIgnoreCase) -and
      ((Split-Path $resolvedMirror -Leaf) -eq "openless-windows-gnu")) {
    Write-Host "[info] Removing scratch build root: $resolvedMirror"
    Remove-Item -LiteralPath $resolvedMirror -Recurse -Force
  } else {
    Write-Warning "Refusing to remove unexpected mirror path: $resolvedMirror"
  }
}

Write-Host ""
Write-Host "Windows GNU artifacts:"
Write-Host "$ArtifactsRoot\dev\openless.exe"
Write-Host "$artifactReleaseRoot\bundle\msi"
Write-Host "$artifactReleaseRoot\bundle\nsis"
