[CmdletBinding()]
# Runs the reproducible Criterion baseline for the search hot paths.
# -Quick uses reduced sampling for a smoke check; it is not a baseline.
param(
    [switch]$Quick
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
Push-Location $root

try {
    Write-Host '== Environment ==' -ForegroundColor Cyan
    rustc --version
    cargo --version
    [System.Environment]::OSVersion.VersionString
    if ($Quick) {
        Write-Host 'Mode: quick (reduced sampling; not a baseline)' -ForegroundColor Yellow
    }
    else {
        Write-Host 'Mode: baseline (Criterion defaults)' -ForegroundColor Green
    }

    $benchArgs = @(
        '-p', 'pirsa-core', '--bench', 'rank_apps',
        '-p', 'pirsa-search', '--bench', 'text_index',
        '-p', 'pirsa-index', '--bench', 'snapshot_search'
    )
    if ($Quick) {
        $benchArgs += @('--', '--sample-size', '20', '--warm-up-time', '1', '--measurement-time', '2')
    }

    Write-Host '== Criterion: rank_apps / text_index / snapshot_search ==' -ForegroundColor Cyan
    cargo bench @benchArgs
    if ($LASTEXITCODE -ne 0) {
        throw "cargo bench failed with exit code $LASTEXITCODE"
    }

    Write-Host 'Baseline estimates: target\criterion\*\new\estimates.json' -ForegroundColor Green
}
finally {
    Pop-Location
}
