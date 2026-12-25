# Do Code — all verification gates
# Run from the repo root in PowerShell.
$env:Path = "$env:USERPROFILE\.cargo\bin;C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64;" + $env:Path

$failed = $false

Write-Host "== fmt ==" -ForegroundColor Cyan
cargo fmt --all -- --check
if ($LASTEXITCODE -ne 0) { $failed = $true; Write-Host "FMT FAILED" -ForegroundColor Red }

Write-Host "== check ==" -ForegroundColor Cyan
cargo check --all-targets --locked
if ($LASTEXITCODE -ne 0) { $failed = $true; Write-Host "CHECK FAILED" -ForegroundColor Red }

Write-Host "== clippy ==" -ForegroundColor Cyan
cargo clippy --all-targets --locked -- -D warnings
if ($LASTEXITCODE -ne 0) { $failed = $true; Write-Host "CLIPPY FAILED" -ForegroundColor Red }

Write-Host "== clippy on the oldest supported Rust ==" -ForegroundColor Cyan
# CI runs the toolchain in rust-toolchain.toml, the current stable, and the
# `rust-version` from Cargo.toml. A lint only 1.88 knows about (uninlined_format_args)
# passed here on 1.99 and failed there, so the MSRV is checked locally too.
$msrv = (Select-String -Path (Join-Path $PSScriptRoot "Cargo.toml") -Pattern '^rust-version = "([0-9.]+)"').Matches[0].Groups[1].Value
# Cargo.toml says 1.88; the installed toolchain is named 1.88.0-<triple>.
$msrvToolchain = rustup toolchain list | Select-String -Pattern "^$([regex]::Escape($msrv))[.-]" | Select-Object -First 1
if ($msrvToolchain) {
    $msrvName = ($msrvToolchain.Line -split '\s+')[0]
    cargo "+$msrvName" clippy --all-targets --locked -- -D warnings
    if ($LASTEXITCODE -ne 0) { $failed = $true; Write-Host "MSRV CLIPPY FAILED" -ForegroundColor Red }
} else {
    Write-Host "NOT CHECKED: Rust $msrv is not installed; run: rustup toolchain install $msrv --component clippy" -ForegroundColor Yellow
}

Write-Host "== test (all targets; matches CI) ==" -ForegroundColor Cyan
cargo test --all-targets --locked
if ($LASTEXITCODE -ne 0) { $failed = $true; Write-Host "TEST FAILED" -ForegroundColor Red }

Write-Host "== source inventory (checks the tracked set, not the working tree) ==" -ForegroundColor Cyan
# CI validates a clean checkout. Reading `git ls-files` here makes the local
# check fail for the same reasons CI would, instead of passing on a tree that
# contains ignored files such as .env.local.
python (Join-Path $PSScriptRoot "scripts\update_source_inventory.py") --check
if ($LASTEXITCODE -ne 0) { $failed = $true; Write-Host "INVENTORY FAILED - run scripts\update_source_inventory.py" -ForegroundColor Red }

Write-Host "== golden-task benchmark (scripted provider, loopback only, no model) ==" -ForegroundColor Cyan
# Nothing ran this before 2026-12-02: it had silently gone red when the
# false-success gate (ADR-001) started refusing proposals without test evidence.
$benchBinary = Join-Path $PSScriptRoot "target\debug\docode.exe"
if (-not (Test-Path $benchBinary)) { cargo build --locked | Out-Null }
python (Join-Path $PSScriptRoot "scripts\benchmark.py") --binary $benchBinary --report (Join-Path $PSScriptRoot "test-results\golden-tasks-local.json")
if ($LASTEXITCODE -ne 0) { $failed = $true; Write-Host "BENCHMARK FAILED" -ForegroundColor Red }

Write-Host "== acceptance (claims must name passing tests) ==" -ForegroundColor Cyan
& (Join-Path $PSScriptRoot "scripts\acceptance.ps1")
if ($LASTEXITCODE -ne 0) { $failed = $true; Write-Host "ACCEPTANCE FAILED" -ForegroundColor Red }

Write-Host "== zero telemetry (source scan) ==" -ForegroundColor Cyan
python (Join-Path $PSScriptRoot "scripts\verify_zero_telemetry.py")
if ($LASTEXITCODE -ne 0) { $failed = $true; Write-Host "ZERO-TELEMETRY SCAN FAILED" -ForegroundColor Red }

Write-Host "== qualification writer (fail-closed self-test) ==" -ForegroundColor Cyan
python (Join-Path $PSScriptRoot "scripts\sandbox_adversarial_windows.py") --self-test
if ($LASTEXITCODE -ne 0) { $failed = $true; Write-Host "QUALIFICATION SELF-TEST FAILED" -ForegroundColor Red }

if ($failed) {
    Write-Host "=== CHECK FAILED ===" -ForegroundColor Red
    exit 1
}
Write-Host "=== ALL GATES PASS ===" -ForegroundColor Green
