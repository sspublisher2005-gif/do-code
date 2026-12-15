# Package the Windows release as an unsigned zip.
#
#   powershell -ExecutionPolicy Bypass -File scripts/package.ps1
#
# Produces dist/docode-<version>-windows-x64.zip plus a SHA256SUMS.txt next to
# it. The zip is UNSIGNED: Windows SmartScreen will warn on first run. That is
# stated in the release notes, not hidden.
#
# If a qualification record exists next to the binary it is included, because
# that record is what turns the trusted `process.run` path on. Without it the
# build can still run commands only under an explicit --allow-untested-sandbox
# opt-in, and only a passing run of exactly the argv declared under
# `[tests].command` is recorded: as LOCAL_UNSANDBOXED, which does satisfy the
# completion gate. Any other command is feedback and writes nothing.

param(
    [string]$OutDir = "dist"
)

$ErrorActionPreference = "Stop"
$root = Split-Path -Parent $PSScriptRoot
Set-Location $root

$exe = Join-Path $root "target\release\docode.exe"
if (-not (Test-Path $exe)) {
    throw "target\release\docode.exe not found. Run: cargo build --release --locked"
}

$version = (& $exe --version).Trim().Split(" ")[-1]
if (-not $version) { throw "could not read the version from $exe" }

$stage = Join-Path $root "target\package"
if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
New-Item -ItemType Directory -Path $stage | Out-Null

Copy-Item $exe (Join-Path $stage "docode.exe")
foreach ($file in @("README.md", "LICENSE", "CHANGELOG.md")) {
    $path = Join-Path $root $file
    if (Test-Path $path) { Copy-Item $path (Join-Path $stage $file) }
}

# A qualification record must sit next to the binary at run time; include it
# only when it is present, and never invent one.
$record = Join-Path $root "target\release\docode-qualification.json"
$recordState = "absent (process.run needs --allow-untested-sandbox; a passing [tests].command run is LOCAL_UNSANDBOXED evidence)"
if (Test-Path $record) {
    Copy-Item $record (Join-Path $stage "docode-qualification.json")
    $recordState = "included, sha256 " + (Get-FileHash $record -Algorithm SHA256).Hash
}

$exeHash = (Get-FileHash (Join-Path $stage "docode.exe") -Algorithm SHA256).Hash
"$exeHash  docode.exe" | Set-Content (Join-Path $stage "SHA256SUMS.txt") -Encoding ASCII

New-Item -ItemType Directory -Path (Join-Path $root $OutDir) -Force | Out-Null
$zip = Join-Path $root "$OutDir\docode-$version-windows-x64.zip"
if (Test-Path $zip) { Remove-Item $zip -Force }
Compress-Archive -Path (Join-Path $stage "*") -DestinationPath $zip -CompressionLevel Optimal

$zipHash = (Get-FileHash $zip -Algorithm SHA256).Hash
"$zipHash  $(Split-Path -Leaf $zip)" | Set-Content (Join-Path $root "$OutDir\SHA256SUMS.txt") -Encoding ASCII

Write-Host "zip:      $zip"
Write-Host "size:     $((Get-Item $zip).Length) bytes"
Write-Host "sha256:   $zipHash"
Write-Host "binary:   $exeHash"
Write-Host "record:   $recordState"
Write-Host ""
Write-Host "Install with:"
Write-Host "  powershell -ExecutionPolicy Bypass -File scripts/install.ps1 -Zip `"$zip`" -Sha256 $zipHash"
