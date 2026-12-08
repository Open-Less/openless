$ErrorActionPreference = 'Stop'
$reportDir = Join-Path $PSScriptRoot ('reports/' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
New-Item -ItemType Directory -Path $reportDir -Force | Out-Null
$env:OPENLESS_PROBE_REPORT = Join-Path $reportDir 'events.jsonl'
try {
    $process = Start-Process (Join-Path $PSScriptRoot 'openless-iced-probe.exe') -PassThru
    $process.WaitForExit()
    "Report: $env:OPENLESS_PROBE_REPORT"
} finally {
    Remove-Item Env:OPENLESS_PROBE_REPORT -ErrorAction SilentlyContinue
}
