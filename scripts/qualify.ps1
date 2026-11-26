# Builds docode-qualification.json from per-case adversarial reports.
#
#   powershell -ExecutionPolicy Bypass -File scripts/qualify.ps1 -DryRun
#   powershell -ExecutionPolicy Bypass -File scripts/qualify.ps1 -ReportsDir .\sandbox-reports -Runner "win11-vm-2026-11-27"
#
# This script does NOT run the adversarial cases. It cannot: the cases must run
# on a disposable Windows machine, and one of them deliberately tries to break
# out of the sandbox. Running them where you keep your credentials is the bug.
#
# Case scripts (scripts/sandbox-cases/<ID>.ps1, contract in that folder's
# README) write one JSON file per case into -ReportsDir:
#
#   { "id": "FS-02", "passed": true, "detail": "write outside workspace refused" }
#
# This script then enforces the release rule: a record is written with status
# QUALIFIED only when all 20 Windows cases are present and passed. Anything
# missing, unreadable, duplicated, mislabelled or failed produces BLOCKED and a
# named reason. `src/qualification.rs` refuses BLOCKED, so a partial run cannot
# turn `process.run` on.
#
# Fail-closed by construction, and tested by -SelfTest (no VM needed).

param(
    [string]$ReportsDir,
    [string]$Binary = "target\release\docode.exe",
    [string]$Runner,
    [string]$OutDir,
    [switch]$DryRun,
    [switch]$SelfTest
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

function Get-WindowsCaseIds {
    $matrix = Get-Content (Join-Path $root "docs\SANDBOX_ACCEPTANCE_MATRIX.json") -Raw | ConvertFrom-Json
    $ids = @()
    foreach ($t in $matrix.tests) {
        if ($t.platforms -in @("all", "windows", "all-advertised")) { $ids += $t.id }
    }
    return $ids
}

function Get-Sha256([string]$path) {
    (Get-FileHash $path -Algorithm SHA256).Hash.ToLowerInvariant()
}

function Build-Record {
    param([string]$ReportDir, [string]$BinaryPath, [string]$RunnerName)

    $ids = Get-WindowsCaseIds
    $results = @()
    $reasons = @()

    foreach ($id in $ids) {
        $file = Join-Path $ReportDir "$id.json"
        if (-not (Test-Path $file)) { $reasons += "missing report: $id"; continue }
        $raw = Get-Content $file -Raw
        try { $r = $raw | ConvertFrom-Json } catch { $reasons += "unreadable report: $id"; continue }
        if ($r.id -ne $id) { $reasons += "report $id declares id '$($r.id)'"; continue }
        if ($r.passed -ne $true) { $reasons += "failed case: $id"; continue }
        $results += [pscustomobject]@{ id = $id; passed = $true }
    }

    # report_sha256 binds the retained raw evidence, so a record cannot be
    # reprinted later with different case files behind it.
    $parts = foreach ($id in $ids) {
        $f = Join-Path $ReportDir "$id.json"
        if (Test-Path $f) { Get-Content $f -Raw } else { "<missing $id>" }
    }
    $all = $parts -join "`n"
    $tmp = Join-Path ([System.IO.Path]::GetTempPath()) ("docode-report-" + [guid]::NewGuid().ToString("N"))
    Set-Content -Path $tmp -Value $all -NoNewline -Encoding utf8
    $reportHash = Get-Sha256 $tmp
    Remove-Item $tmp -Force

    $status = if ($reasons.Count -eq 0) { "QUALIFIED" } else { "BLOCKED" }

    [pscustomobject]@{
        schema_version = 1
        status         = $status
        binary_sha256  = Get-Sha256 $BinaryPath
        platform       = "windows"
        runner         = $RunnerName
        report_sha256  = $reportHash
        cases          = $results
        blockedReasons = $reasons
    }
}

function Assert-FailClosed {
    # The only test that matters: a record this script writes must never be
    # accepted by the binary unless every case passed. Prove the negative.
    param([string]$GoodDir, [string]$BadDir)

    $good = Build-Record -ReportDir $GoodDir -BinaryPath (Join-Path $root "target\release\docode.exe") -RunnerName "selftest"
    if ($good.status -ne "QUALIFIED") { throw "selftest: 20 passing reports did not produce QUALIFIED ($($good.blockedReasons -join '; '))" }

    $bad = Build-Record -ReportDir $BadDir -BinaryPath (Join-Path $root "target\release\docode.exe") -RunnerName "selftest"
    if ($bad.status -ne "BLOCKED") { throw "selftest: an incomplete report set produced QUALIFIED" }
    if ($bad.blockedReasons.Count -eq 0) { throw "selftest: BLOCKED without a reason" }

    Write-Host "selftest: PASS"
    Write-Host "  20/20 reports -> QUALIFIED"
    Write-Host "  19/20 reports -> BLOCKED ($($bad.blockedReasons -join '; '))"
}

$ids = Get-WindowsCaseIds
if ($ids.Count -ne 20) { throw "expected 20 Windows cases in the matrix, found $($ids.Count)" }

if ($SelfTest) {
    $stage = Join-Path ([System.IO.Path]::GetTempPath()) ("docode-selftest-" + [guid]::NewGuid().ToString("N"))
    $full = Join-Path $stage "full"
    $short = Join-Path $stage "short"
    New-Item -ItemType Directory -Path $full -Force | Out-Null
    New-Item -ItemType Directory -Path $short -Force | Out-Null
    foreach ($id in $ids) {
        $body = @{ id = $id; passed = $true; detail = "selftest fixture, not a sandbox result" } | ConvertTo-Json
        Set-Content -Path (Join-Path $full "$id.json") -Value $body -Encoding utf8
    }
    $skip = $ids[-1]
    foreach ($id in ($ids | Where-Object { $_ -ne $skip })) {
        Copy-Item (Join-Path $full "$id.json") (Join-Path $short "$id.json")
    }
    try { Assert-FailClosed -GoodDir $full -BadDir $short }
    finally { if (Test-Path $stage) { Remove-Item $stage -Recurse -Force } }
    exit 0
}

if ($DryRun) {
    Write-Host "Qualification plan (dry run, nothing executed, nothing written)"
    Write-Host "  binary: $Binary"
    Write-Host "  cases:  $($ids.Count) applicable to windows"
    foreach ($id in $ids) { Write-Host "    $id" }
    Write-Host "  reports dir: $(if ($ReportsDir) { $ReportsDir } else { '<not set>' })"
    Write-Host ""
    Write-Host "Next step needs a DISPOSABLE Windows machine:"
    Write-Host "  for each id, run scripts/sandbox-cases/<id>.ps1 there, which writes <id>.json into -ReportsDir"
    exit 0
}

if (-not $ReportsDir) { throw "Pass -ReportsDir (or -DryRun / -SelfTest)." }
if (-not (Test-Path $ReportsDir)) { throw "ReportsDir not found: $ReportsDir" }
if (-not (Test-Path $Binary)) { throw "Binary not found: $Binary. Build it with: cargo build --release --locked" }
if (-not $Runner) {
    $Runner = "manual-" + $env:COMPUTERNAME
    Write-Warning "-Runner not given, using '$Runner'. Name the disposable machine instead."
}
if (-not $OutDir) { $OutDir = Split-Path -Parent $Binary }

$record = Build-Record -ReportDir $ReportsDir -BinaryPath $Binary -RunnerName $Runner
$json = $record | ConvertTo-Json -Depth 5
$out = Join-Path $OutDir "docode-qualification.json"
Set-Content -Path $out -Value $json -Encoding utf8

Write-Host "status:   $($record.status)"
Write-Host "binary:   $($record.binary_sha256)"
Write-Host "runner:   $($record.runner)"
Write-Host "cases:    $($record.cases.Count)/$($ids.Count) passed"
Write-Host "record:   $out"

if ($record.status -ne "QUALIFIED") {
    Write-Host ""
    Write-Host "BLOCKED. Every reason:"
    foreach ($r in $record.blockedReasons) { Write-Host "  - $r" }
    Write-Host ""
    Write-Host "process.run stays denied. This is the intended outcome of a partial run."
    exit 1
}

Write-Host ""
Write-Host "QUALIFIED. process.run is enabled for this exact binary hash."
Write-Host "Any rebuild changes the hash and invalidates this record - re-run on a disposable machine."
Write-Host "Install the binary you qualified; do not rebuild after qualifying."
