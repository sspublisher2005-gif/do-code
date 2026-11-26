# Install docode from the unsigned release zip.
#
#   powershell -ExecutionPolicy Bypass -File scripts/install.ps1 `
#       -Zip .\dist\docode-0.7.0-rs.1-windows-x64.zip `
#       -Sha256 <hash from the release notes>
#
#   powershell -ExecutionPolicy Bypass -File scripts/install.ps1 -Uninstall
#
# This build is UNSIGNED. SmartScreen will warn on first run; the hash check
# below is what you compare against the release note. The installer never
# edits your PATH: it prints the line to add, so nothing changes behind your
# back. No admin rights are required.

param(
    [string]$Zip,
    [string]$Sha256,
    [string]$Dir = "$env:LOCALAPPDATA\Programs\docode",
    [switch]$Uninstall
)

$ErrorActionPreference = "Stop"

if ($Uninstall) {
    if (Test-Path $Dir) {
        Remove-Item $Dir -Recurse -Force
        Write-Host "Removed $Dir"
    } else {
        Write-Host "Nothing to remove at $Dir"
    }
    Write-Host "If you added it to PATH, remove that entry manually."
    exit 0
}

if (-not $Zip) { throw "Pass -Zip <path to the release zip> (or -Uninstall)." }
if (-not (Test-Path $Zip)) { throw "Zip not found: $Zip" }

$actual = (Get-FileHash $Zip -Algorithm SHA256).Hash
if ($Sha256) {
    if ($Sha256.Trim().ToUpperInvariant() -ne $actual) {
        throw "Checksum mismatch. expected $($Sha256.Trim().ToUpperInvariant()), got $actual. Nothing was installed."
    }
    Write-Host "Checksum verified."
} else {
    Write-Warning "No -Sha256 given, so the download was NOT authenticated. Its hash is $actual"
    Write-Warning "Compare it with the release note before trusting this binary."
}

$stage = Join-Path ([System.IO.Path]::GetTempPath()) ("docode-install-" + [guid]::NewGuid().ToString("N"))
Expand-Archive -Path $Zip -DestinationPath $stage -Force
try {
    $exe = Join-Path $stage "docode.exe"
    if (-not (Test-Path $exe)) { throw "The zip does not contain docode.exe." }

    $sums = Join-Path $stage "SHA256SUMS.txt"
    if (Test-Path $sums) {
        $expected = ((Get-Content $sums -TotalCount 1) -split "\s+")[0].ToUpperInvariant()
        $got = (Get-FileHash $exe -Algorithm SHA256).Hash
        if ($expected -ne $got) {
            throw "docode.exe inside the zip does not match SHA256SUMS.txt. Nothing was installed."
        }
    }

    New-Item -ItemType Directory -Path $Dir -Force | Out-Null
    Copy-Item $exe (Join-Path $Dir "docode.exe") -Force
    $record = Join-Path $stage "docode-qualification.json"
    if (Test-Path $record) {
        Copy-Item $record (Join-Path $Dir "docode-qualification.json") -Force
    }

    $installed = Join-Path $Dir "docode.exe"
    $installedHash = (Get-FileHash $installed -Algorithm SHA256).Hash
    if ($installedHash -ne (Get-FileHash $exe -Algorithm SHA256).Hash) {
        throw "Installed binary does not match the verified one."
    }

    Write-Host ""
    Write-Host "Installed: $installed"
    Write-Host "sha256:    $installedHash"
    Write-Host ""
    & $installed --version
    Write-Host ""
    Write-Host "Add it to this session only:"
    Write-Host "  `$env:Path = `"$Dir;`$env:Path`""
    Write-Host ""
    Write-Host "Start a session:"
    Write-Host "  docode session --live --approve-context-sharing"
    Write-Host ""
    Write-Host "Unsigned build: SmartScreen may warn. If the sandbox record is absent,"
    Write-Host "docode runs proposals only and says so - it will not claim a test passed."
}
finally {
    if (Test-Path $stage) { Remove-Item $stage -Recurse -Force }
}
