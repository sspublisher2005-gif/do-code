# Do Code - Task #1 acceptance report.
# A requirement counts as DELIVERED only when a real test runs and passes.
# A DELIVERED row with no test, a missing test, or a failing test exits 1,
# so a claim cannot be read as done without executed evidence. Rows still
# unbuilt print as OPEN and never block: unfinished work is reported, not hidden.
param([string]$RegistryFile = "")
$ErrorActionPreference = "Continue"
$env:Path = "$env:USERPROFILE\.cargo\bin;C:\Program Files (x86)\Microsoft Visual Studio\2022\BuildTools\VC\Tools\MSVC\14.44.35207\bin\Hostx64\x64;C:\Program Files (x86)\Windows Kits\10\bin\10.0.26100.0\x64;" + $env:Path

$root = Split-Path -Parent $PSScriptRoot
$registryPath = if ($RegistryFile) { $RegistryFile } else { Join-Path $root "docs/TASK1_ACCEPTANCE.json" }
if (-not (Test-Path $registryPath)) {
    Write-Host "FAIL: docs/TASK1_ACCEPTANCE.json is missing" -ForegroundColor Red
    exit 1
}
$registry = $null
try {
    $registry = Get-Content $registryPath -Raw | ConvertFrom-Json
} catch {
    Write-Host "FAIL: registry is not valid JSON: $registryPath" -ForegroundColor Red
    exit 1
}
if ($null -eq $registry -or $null -eq $registry.checks -or @($registry.checks).Count -eq 0) {
    Write-Host "FAIL: registry has no checks: $registryPath" -ForegroundColor Red
    exit 1
}

Write-Host "== Task #1 acceptance ==" -ForegroundColor Cyan
$delivered = 0
$open = 0
$failedRows = 0
$defects = @()

foreach ($check in $registry.checks) {
    if ($check.status -eq "DELIVERED") {
        if ([string]::IsNullOrWhiteSpace($check.test)) {
            $defects += "$($check.id): claimed DELIVERED with no test"
            $failedRows++
            Write-Host ("{0,-3} {1,-36} {2,-6} {3}" -f $check.id, $check.requirement, "FAIL", "no test named") -ForegroundColor Red
            continue
        }
        Push-Location $root
        $output = & cargo test --bin docode --locked -- --exact --test-threads=1 $check.test 2>&1
        $code = $LASTEXITCODE
        Pop-Location
        # cargo test exits 0 when nothing matches the filter, so a typo in a
        # test name would read as a pass. Demand one executed test.
        $ran = ($output | Out-String) -match "test result: ok\. 1 passed"
        if ($code -eq 0 -and $ran) {
            $delivered++
            Write-Host ("{0,-3} {1,-36} {2,-6} {3}" -f $check.id, $check.requirement, "PASS", $check.test)
        } else {
            $defects += "$($check.id): $($check.test) missing, not executed, or failing"
            $failedRows++
            Write-Host ("{0,-3} {1,-36} {2,-6} {3}" -f $check.id, $check.requirement, "FAIL", $check.test) -ForegroundColor Red
            Write-Host ($output | Select-Object -Last 4) -ForegroundColor DarkGray
        }
    } else {
        $open++
        Write-Host ("{0,-3} {1,-36} {2,-6} {3}" -f $check.id, $check.requirement, "OPEN", $check.note) -ForegroundColor Yellow
    }
}

$total = $delivered + $open + $failedRows
Write-Host ""
Write-Host ("TASK #1 ACCEPTANCE: {0}/{1} delivered, {2} open" -f $delivered, $total, $open)
if ($defects.Count -gt 0) {
    foreach ($defect in $defects) { Write-Host "DEFECT: $defect" -ForegroundColor Red }
    Write-Host "=== ACCEPTANCE FAILED: a claim has no executed evidence ===" -ForegroundColor Red
    exit 1
}
Write-Host "=== ACCEPTANCE CONSISTENT: every DELIVERED claim is backed by a passing test ===" -ForegroundColor Green
