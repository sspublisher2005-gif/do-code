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

Write-Host "== test bins ==" -ForegroundColor Cyan
cargo test --bins --locked
if ($LASTEXITCODE -ne 0) { $failed = $true; Write-Host "TEST BINS FAILED" -ForegroundColor Red }

Write-Host "== test integration ==" -ForegroundColor Cyan
cargo test --test cli_smoke --test agent_loop --locked
if ($LASTEXITCODE -ne 0) { $failed = $true; Write-Host "TEST INTEGRATION FAILED" -ForegroundColor Red }

if ($failed) {
    Write-Host "=== CHECK FAILED ===" -ForegroundColor Red
    exit 1
}
Write-Host "=== ALL GATES PASS ===" -ForegroundColor Green
