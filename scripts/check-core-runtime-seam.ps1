[CmdletBinding()]
param()

$ErrorActionPreference = "Stop"
$appRoot = (Resolve-Path (Join-Path $PSScriptRoot "..\")).Path
$sourceRoot = Join-Path $appRoot "crates/core/src"

$files = @(Get-ChildItem -LiteralPath $sourceRoot -Filter "*.rs" -Recurse -File)
$textByPath = @{}
foreach ($file in $files) {
    $textByPath[$file.FullName] = [System.IO.File]::ReadAllText($file.FullName)
}

function Get-CoreRelativePath([string] $fullName) {
    return [System.IO.Path]::GetRelativePath($appRoot, $fullName).Replace("\", "/")
}

# Resolve Rust module declarations from their owning file. A top-level mod
# in foo.rs lives under foo/, while lib.rs and mod.rs own their directory.
# Only follow declared test modules, never exempt a directory by name.
$testOnly = [System.Collections.Generic.HashSet[string]]::new()
$pending = [System.Collections.Generic.Queue[string]]::new()
function Add-TestModule([string] $directory, [string] $name) {
    foreach ($child in @("$name.rs", "$name/mod.rs")) {
        $path = Join-Path $directory $child
        if ($textByPath.ContainsKey($path) -and $testOnly.Add($path)) {
            $pending.Enqueue($path)
        }
    }
}

$moduleDirs = @{}
# Only strip the rustfmt-delimited item itself. Production code may follow
# a test module, or a cfg(test) field inside a production struct.
$testBlock = '(?ms)^#\[cfg\(test\)\]\s*(?:pub(?:\(crate\))?\s+)?(?:mod\s+(?<module>\w+)|(?:async\s+)?fn\s+\w+[^;{]*)\s*\{[ \t]*\r?\n(?<body>.*?)^\}'
$production = @{}
foreach ($file in $files) {
    $dir = $file.DirectoryName
    if ($file.BaseName -ne 'mod' -and $file.FullName -ne (Join-Path $sourceRoot 'lib.rs')) {
        $dir = Join-Path $dir $file.BaseName
    }
    $moduleDirs[$file.FullName] = $dir
    $text = $textByPath[$file.FullName]
    foreach ($decl in [regex]::Matches($text, '(?m)^#\[cfg\(test\)\]\s*mod\s+(\w+)\s*;')) {
        Add-TestModule $dir $decl.Groups[1].Value
    }
    foreach ($block in [regex]::Matches($text, $testBlock)) {
        if (!$block.Groups['module'].Success) { continue }
        $childDir = Join-Path $dir $block.Groups['module'].Value
        foreach ($decl in [regex]::Matches($block.Groups['body'].Value, '(?m)^    mod\s+(\w+)\s*;')) {
            Add-TestModule $childDir $decl.Groups[1].Value
        }
    }
    $production[$file.FullName] = [regex]::Replace($text, $testBlock, '')
}
while ($pending.Count) {
    $path = $pending.Dequeue()
    foreach ($decl in [regex]::Matches($textByPath[$path], '(?m)^mod\s+(\w+)\s*;')) {
        Add-TestModule $moduleDirs[$path] $decl.Groups[1].Value
    }
}

$violations = [System.Collections.Generic.List[string]]::new()
foreach ($file in $files) {
    $text = $textByPath[$file.FullName]
    $relative = Get-CoreRelativePath $file.FullName

    if ($text -match "tokio::runtime::Runtime::new\s*\(") {
        $violations.Add("${relative}: private Tokio Runtime::new is forbidden")
    }

    if ($relative -ne "crates/core/src/config.rs" -and
        $text -match "tokio::runtime::Handle::(?:current|try_current)\s*\(") {
        $violations.Add("${relative}: runtime Handle lookup must stay inside the host TaskSpawner")
    }

    # Production code must submit background work to the injected TaskSpawner.
    # The test modules may use #[tokio::test]/tokio::spawn to orchestrate tests.
    if ($testOnly.Contains($file.FullName)) { continue }
    if ($production[$file.FullName] -match "tokio::spawn\s*\(") {
        $violations.Add("${relative}: production tokio::spawn bypasses TaskSpawner")
    }
}

if ($violations.Count -gt 0) {
    foreach ($violation in $violations) {
        Write-Host "::error::$violation"
    }
    Write-Host "Core runtime seam gate failed: $($violations.Count) violation(s)."
    exit 1
}

Write-Output "Core runtime seam gate passed (no private runtime; production tasks use the injected TaskSpawner)."
