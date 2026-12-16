# Runs the local quality gate: formatting, lints, and the test suite.
#
# Pirsa has no GitHub CI, so this is the canonical pre-commit check.
# Decision (recorded in spec/08-build-test-release.md §5): no hosted CI for this solo,
# Windows-only GPUI project; dependency auditing is opt-in via -Audit.
#
# Tip: run `cargo check --workspace --all-targets` rather than `cargo check -p
# pirsa-gpui --lib` when you also run nextest. Nextest enables gpui-kit's
# `test-support` feature; checking without it flips feature unification and
# rebuilds the whole GPUI stack.
[CmdletBinding()]
param(
    # Verify against the declared MSRV toolchain (rust-version in Cargo.toml).
    [switch]$Msrv,
    # Run cargo audit when available (warns and skips when not installed).
    [switch]$Audit,
    # The MSRV toolchain to use with -Msrv.
    [string]$MsrvToolchain = '1.100.1'
)

Set-StrictMode -Version Latest
$ErrorActionPreference = 'Stop'

$root = Split-Path -Parent $PSScriptRoot
Push-Location $root

try {
    Write-Host '== cargo fmt ==' -ForegroundColor Cyan
    cargo fmt --all --check
    if ($LASTEXITCODE -ne 0) {
        throw "Formatting is not clean; run: cargo fmt --all"
    }

    Write-Host '== cargo clippy ==' -ForegroundColor Cyan
    cargo clippy --workspace --all-targets --locked -- -D warnings
    if ($LASTEXITCODE -ne 0) {
        throw 'Clippy reported warnings.'
    }

    Write-Host '== cargo nextest ==' -ForegroundColor Cyan
    cargo nextest run --workspace --locked
    if ($LASTEXITCODE -ne 0) {
        throw 'Tests failed.'
    }

    if ($Audit) {
        Write-Host '== cargo audit ==' -ForegroundColor Cyan
        if (Get-Command cargo-audit -ErrorAction SilentlyContinue) {
            cargo audit
            if ($LASTEXITCODE -ne 0) {
                throw 'cargo audit reported vulnerabilities or errors.'
            }
        }
        else {
            Write-Warning 'cargo-audit is not installed; run: cargo install cargo-audit --locked'
        }
    }

    if ($Msrv) {
        Write-Host "== MSRV: cargo +$MsrvToolchain check ==" -ForegroundColor Cyan
        $installed = (rustup toolchain list) -join "`n"

        if ($installed -notmatch [regex]::Escape($MsrvToolchain)) {
            Write-Warning "Toolchain $MsrvToolchain is not installed; run: rustup toolchain install $MsrvToolchain"
        }
        else {
            cargo "+$MsrvToolchain" check --workspace --all-targets --locked
            if ($LASTEXITCODE -ne 0) {
                throw "The workspace does not build with Rust $MsrvToolchain."
            }
        }
    }

    Write-Host 'All checks passed.' -ForegroundColor Green
}
finally {
    Pop-Location
}