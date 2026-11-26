# Install Do Code (`docode`)

Windows x64 only. One file, no runtime, no admin rights, no telemetry.

## 1. Get the binary

**Option A - build it (needs Rust 1.88+ and the MSVC toolchain):**

```
cargo build --release --locked
powershell -ExecutionPolicy Bypass -File scripts\package.ps1
```

`package.ps1` prints the zip path, its size and its SHA-256. It also prints the exact
`install.ps1` command to copy.

**Option B - use a release zip you were given.** There is no public release yet; nothing is
published.

## 2. Install

```
powershell -ExecutionPolicy Bypass -File scripts\install.ps1 `
  -Zip .\dist\docode-0.7.0-rs.1-windows-x64.zip `
  -Sha256 <the hash printed by package.ps1>
```

What the installer does, and does not do:

- verifies the archive hash and **refuses to write anything** on a mismatch;
- re-verifies `docode.exe` against `SHA256SUMS.txt` inside the zip;
- copies to `%LOCALAPPDATA%\Programs\docode`;
- **does not** edit your PATH - it prints the one line to add;
- **does not** need admin rights;
- `-Uninstall` removes the directory and tells you to clean up PATH yourself.

Add it for the current shell only:

```
$env:Path = "$env:LOCALAPPDATA\Programs\docode;$env:Path"
docode --version
```

## 3. Unsigned build

The binary is not code-signed. Windows SmartScreen will warn on first run, and some antivirus
products flag small unsigned Rust binaries. The mitigation is the SHA-256 check in step 2, not a
dialog dismissal. Compare the hash with the one printed where you got the zip.

## 4. Next

`docs/QUICKSTART.md` - five minutes to the first applied patch.

## 5. Sandbox record (only if you have one)

`process.run` is enabled only when `docode-qualification.json` sits next to `docode.exe` and its
`binary_sha256` matches that exact binary. Builds you produce yourself never have one, so they run
in proposal mode and say so.

If you have a record from a disposable-machine run, copy it next to the installed binary:

```
Copy-Item .\docode-qualification.json "$env:LOCALAPPDATA\Programs\docode\"
docode doctor   # Sandbox line must stop saying NOT qualified
```

Do not edit the JSON by hand. The hash inside it is checked against the binary, and a wrong record
either fails closed or, worse, makes you ship a false claim.
