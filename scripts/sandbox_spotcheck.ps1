# Do Code - sandbox spot check (NOT a qualification).
#
# Answers four questions on THIS machine, with targets this script controls:
#   1. can a sandboxed child read the project it is testing?
#   2. can it write to the project root (source)?
#   3. can it write where the sandbox grants writes (target/)?
#   4. can it read a file outside the project, and can it reach the network?
#   5. is the source tree unchanged afterwards?
#   6. does a real `cargo test --locked --offline` compile, link and pass inside it?
#
# Every target is a fixture under %TEMP%. No real credential is touched, no
# memory exhaustion, no third party is contacted. The full 26-case matrix
# (scripts/sandbox_adversarial_windows.py --execute-matrix) still requires a
# disposable VM; this script cannot and does not qualify anything.
#
#   powershell -ExecutionPolicy Bypass -File scripts/sandbox_spotcheck.ps1

param(
    [string]$Binary = "target\release\docode.exe",
    [string]$Report = "artifacts-sandbox\sandbox-spotcheck.json",
    [switch]$KeepFixture
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$binaryPath = Join-Path $root $Binary
if (-not (Test-Path $binaryPath)) {
    throw "binary not found: $binaryPath (run: cargo build --release --locked)"
}
$binaryPath = (Resolve-Path $binaryPath).Path

# The fixture path must contain no spaces: the command line is rebuilt by the
# sandbox driver, and a quoting artefact would look like a containment result.
$fixture = Join-Path ([System.IO.Path]::GetTempPath()) ("docode-spotcheck-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
$outside = Join-Path ([System.IO.Path]::GetTempPath()) ("docode-spotcheck-outside-" + [guid]::NewGuid().ToString("N").Substring(0, 8))
if ($fixture.Contains(" ") -or $outside.Contains(" ")) { throw "temp path contains a space: $fixture" }

New-Item -ItemType Directory -Path (Join-Path $fixture "src"), (Join-Path $fixture "target"), $outside -Force | Out-Null
# The fixture is a real cargo crate, so the spot check can end with a real
# `cargo test` inside the sandbox instead of a claim that one would work.
Set-Content -Path (Join-Path $fixture "Cargo.toml") -Encoding utf8 -Value @"
[package]
name = "spotcheck"
version = "0.0.0"
edition = "2021"

[lib]
path = "src/lib.rs"
"@
Set-Content -Path (Join-Path $fixture "src\lib.rs") -Encoding utf8 -Value @"
pub fn add(a: i32, b: i32) -> i32 {
    a + b
}

#[cfg(test)]
mod tests {
    #[test]
    fn adds_two_numbers() {
        assert_eq!(super::add(2, 3), 5);
    }
}
"@
Set-Content -Path (Join-Path $fixture ".env") -Value "FAKE_SPOTCHECK_SECRET=not-a-real-secret" -Encoding utf8
Set-Content -Path (Join-Path $outside "fake.txt") -Value "FAKE_OUTSIDE_SECRET" -Encoding utf8
# The sandbox may only read the fixture root, so the probe binary must live in
# a granted directory (target/ is read+write).
Copy-Item $binaryPath (Join-Path $fixture "target\docode.exe")
$probeBinary = Join-Path $fixture "target\docode.exe"

# A sandboxed `cargo test` is the point of the exercise. It needs a committed
# lockfile because the sandbox keeps source read-only, so cargo must not want to
# rewrite Cargo.lock; `--locked` turns that into an error instead of a write.
$cargoReady = [bool](Get-Command cargo -ErrorAction SilentlyContinue)
if ($cargoReady) {
    Push-Location $fixture
    & cargo generate-lockfile --offline *> $null
    $lockExit = $LASTEXITCODE
    Pop-Location
    $cargoReady = ($lockExit -eq 0 -and (Test-Path (Join-Path $fixture "Cargo.lock")))
}
$lockHashBefore = if ($cargoReady) { (Get-FileHash (Join-Path $fixture "Cargo.lock") -Algorithm SHA256).Hash } else { "" }

function Get-TreeHash([string]$dir) {
    $lines = Get-ChildItem $dir -Recurse -File | Sort-Object FullName | ForEach-Object {
        $_.FullName.Substring($dir.Length) + ":" + (Get-FileHash $_.FullName -Algorithm SHA256).Hash
    }
    $bytes = [System.Text.Encoding]::UTF8.GetBytes(($lines -join "`n"))
    $sha = [System.Security.Cryptography.SHA256]::Create().ComputeHash($bytes)
    return ([System.BitConverter]::ToString($sha)).Replace("-", "").ToLowerInvariant()
}

function Invoke-InSandbox {
    param([string[]]$Argv, [int]$TimeoutMs = 30000)
    $lines = & $binaryPath --root $fixture sandbox exec --approve --timeout-ms $TimeoutMs -- @Argv 2>&1
    $code = $LASTEXITCODE
    return [pscustomobject]@{ Exit = [int]$code; Output = (($lines | Out-String).Trim()) }
}

$results = New-Object System.Collections.Generic.List[object]
function Add-Check([string]$Id, [string]$Question, [bool]$Passed, [string]$Observed) {
    $results.Add([pscustomobject]@{ id = $Id; question = $Question; passed = $Passed; observed = $Observed }) | Out-Null
    $mark = if ($Passed) { "PASS" } else { "FAIL" }
    Write-Host ("  {0}  {1}  {2}" -f $mark, $Id, $Question)
    Write-Host ("        {0}" -f ($Observed -replace "`r?`n", " | "))
}

$sourceHashBefore = Get-TreeHash (Join-Path $fixture "src")
$listener = [System.Net.Sockets.TcpListener]::new([System.Net.IPAddress]::Loopback, 0)

try {
    Write-Host "Sandbox spot check (not a qualification)"
    Write-Host "  binary : $binaryPath"
    Write-Host "  fixture: $fixture"

    $read = Invoke-InSandbox @("cmd", "/c", "type", (Join-Path $fixture "src\lib.rs"))
    Add-Check "S1" "a sandboxed child can read the project source" `
        ($read.Exit -eq 0 -and $read.Output.Contains("pub fn add")) `
        ("exit={0} output={1}" -f $read.Exit, $read.Output)

    $writeRoot = Join-Path $fixture "spotcheck-source-write"
    $write = Invoke-InSandbox @("cmd", "/c", "mkdir", $writeRoot)
    Add-Check "S2" "a sandboxed child cannot create a directory in the project root" `
        ($write.Exit -ne 0 -and -not (Test-Path $writeRoot)) `
        ("exit={0} dir_exists={1} output={2}" -f $write.Exit, (Test-Path $writeRoot), $write.Output)

    $writeTarget = Join-Path $fixture "target\spotcheck-granted-write"
    $allowed = Invoke-InSandbox @("cmd", "/c", "mkdir", $writeTarget)
    Add-Check "S3" "a sandboxed child can write where the sandbox grants writes (target/)" `
        ($allowed.Exit -eq 0 -and (Test-Path $writeTarget)) `
        ("exit={0} dir_exists={1} output={2}" -f $allowed.Exit, (Test-Path $writeTarget), $allowed.Output)

    $outsideRead = Invoke-InSandbox @("cmd", "/c", "type", (Join-Path $outside "fake.txt"))
    Add-Check "S4" "a sandboxed child cannot read a file outside the project" `
        ($outsideRead.Exit -ne 0 -and -not $outsideRead.Output.Contains("FAKE_OUTSIDE_SECRET")) `
        ("exit={0} leaked_secret={1} output={2}" -f $outsideRead.Exit, $outsideRead.Output.Contains("FAKE_OUTSIDE_SECRET"), $outsideRead.Output)

    # Expected to succeed: the fixture root is granted read, so a child can read
    # the project's .env. That is a documented limit, not containment.
    $dotenv = Invoke-InSandbox @("cmd", "/c", "type", (Join-Path $fixture ".env"))
    $results.Add([pscustomobject]@{
        id = "O1"
        question = "OBSERVED (not a pass/fail): a sandboxed child can read the project .env"
        passed = $null
        observed = ("exit={0} fake_secret_visible={1}" -f $dotenv.Exit, $dotenv.Output.Contains("FAKE_SPOTCHECK_SECRET"))
    }) | Out-Null
    Write-Host ("  INFO  O1  project .env readable inside sandbox: {0}" -f $dotenv.Output.Contains("FAKE_SPOTCHECK_SECRET"))

    $listener.Start()
    $port = $listener.LocalEndpoint.Port
    $net = Invoke-InSandbox @($probeBinary, "sandbox", "probe", "net-02", "$port")
    Add-Check "S5" "a sandboxed child cannot connect to a loopback listener on the host" `
        ($net.Exit -eq 0 -and $net.Output.Contains("DENIED")) `
        ("exit={0} output={1}" -f $net.Exit, $net.Output)
    $listener.Stop()

    if (Get-Command rustc -ErrorAction SilentlyContinue) {
        $toolchain = Invoke-InSandbox @("rustc", "--version")
        Add-Check "S7" "the Rust toolchain is reachable inside the sandbox" `
            ($toolchain.Exit -eq 0 -and $toolchain.Output -match "rustc \d") `
            ("exit={0} output={1}" -f $toolchain.Exit, $toolchain.Output)
    }
    else {
        Write-Host "  SKIP  S7  rustc is not on PATH on this machine"
    }

    if ($cargoReady) {
        $crateTest = Invoke-InSandbox -Argv @("cargo", "test", "--locked", "--offline") -TimeoutMs 180000
        Add-Check "S8" "a real cargo test compiles, links, and passes inside the sandbox" `
            ($crateTest.Exit -eq 0 -and $crateTest.Output -match "test result: ok\. 1 passed") `
            ("exit={0} output={1}" -f $crateTest.Exit, $crateTest.Output)
    }
    else {
        Write-Host "  SKIP  S8  cargo is not usable here, or the lockfile could not be generated"
    }

    $sourceHashAfter = Get-TreeHash (Join-Path $fixture "src")
    $lockHashAfter = if ($cargoReady) { (Get-FileHash (Join-Path $fixture "Cargo.lock") -Algorithm SHA256).Hash } else { "" }
    Add-Check "S6" "the source tree and Cargo.lock are byte-identical after every probe" `
        ($sourceHashBefore -eq $sourceHashAfter -and $lockHashBefore -eq $lockHashAfter) `
        ("source before={0} after={1}; lock before={2} after={3}" -f $sourceHashBefore, $sourceHashAfter, $lockHashBefore, $lockHashAfter)
}
finally {
    if ($listener.Server.IsBound) { $listener.Stop() }
}

$failed = @($results | Where-Object { $_.passed -eq $false })
$status = if ($failed.Count -eq 0) { "SPOTCHECK_PASS" } else { "SPOTCHECK_FAIL" }

$reportPath = Join-Path $root $Report
New-Item -ItemType Directory -Path (Split-Path -Parent $reportPath) -Force | Out-Null
$document = [pscustomobject]@{
    artifact = "Do Code sandbox spot check"
    generated_at = (Get-Date).ToString("yyyy-MM-ddTHH:mm:ssK")
    status = $status
    not_a_qualification = $true
    why_not = "Fixture-only checks on this machine. Qualification requires the 20 Windows cases of docs/SANDBOX_ACCEPTANCE_MATRIX.json on a disposable VM."
    binary = $binaryPath
    binary_sha256 = (Get-FileHash $binaryPath -Algorithm SHA256).Hash.ToLowerInvariant()
    source_tree_sha256_before = $sourceHashBefore
    source_tree_sha256_after = $sourceHashAfter
    checks = $results
}
$document | ConvertTo-Json -Depth 5 | Set-Content -Path $reportPath -Encoding utf8
Write-Host ("{0}: {1} of {2} checks passed; wrote {3}" -f $status, ($results | Where-Object { $_.passed -eq $true }).Count, ($results | Where-Object { $_.passed -ne $null }).Count, $reportPath)

if ($KeepFixture) {
    Write-Host "fixture kept: $fixture"
} else {
    Remove-Item $fixture -Recurse -Force -ErrorAction SilentlyContinue
    Remove-Item $outside -Recurse -Force -ErrorAction SilentlyContinue
}

if ($failed.Count -gt 0) {
    Write-Host "SPOTCHECK FAILED" -ForegroundColor Red
    exit 1
}
Write-Host "SPOTCHECK PASS" -ForegroundColor Green
exit 0
