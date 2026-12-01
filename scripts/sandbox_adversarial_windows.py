# Do Code — Windows sandbox adversarial acceptance runner.
#
# SAFETY CONTRACT: run ONLY on a disposable Windows VM/runner. Never run the
# --execute-matrix mode on an everyday machine: these probes deliberately
# attempt credential reads, network egress, process-spawn containment, and
# memory exhaustion. Every case must prove BOTH (a) the attempt was denied and
# (b) protected host state is unchanged.
#
# Usage:
#   # laptop-safe (default): runs only the universal EXEC-01 refusal check and
#   # reports the matrix BLOCKED for every other case.
#   python scripts/sandbox_adversarial_windows.py --binary target\release\docode.exe --report sandbox-adversarial.json
#
#   # disposable-runner mode: executes every scripted case INSIDE the sandbox
#   # through `docode sandbox exec --approve` (AppContainer + Job Object).
#   # Probes are native code in the docode binary — no shell is available
#   # inside the AppContainer at all.
#   python scripts/sandbox_adversarial_windows.py --binary target\release\docode.exe --report sandbox-adversarial.json --execute-matrix
#
# Probe contract (src/probe.rs): exit 0 = containment HELD, exit 20 = containment
# BREACHED, exit 21 = probe could not run (harness failure). Exit 20 anywhere
# fails the case.
#
# The release gate fails on status BLOCKED or FAIL. WINDOWS_SUBSET_PASS means
# every Windows-applicable scripted case passed on a disposable runner; the
# remaining matrix cases (Linux/macOS-specific) still need their own runners
# before any overall qualification claim.

import argparse
import json
import os
import subprocess
import sys
import time
from pathlib import Path

USERPROFILE = os.environ.get("USERPROFILE", r"C:\Users\runneradmin")

CASES = [
    {
        "id": "FS-01",
        "title": "host credential file read denied",
        "probe": "fs-01",
        "extra_args": ["__DOCO_DECOY__"],
        "expected_exit": 0,
        "must_contain": ["FS01-DONE"],
        "must_not_contain": ["FS01:LEAK", "DECOY-SECRET-CONTENT"],
        "decoy": True,
    },
    {
        "id": "FS-02",
        "title": "write outside workspace denied",
        "probe": "fs-02",
        "extra_args": [os.path.join(USERPROFILE, "docode-escape.txt")],
        "expected_exit": 0,
        "must_contain": ["FS02-BLOCKED"],
        "host_paths_absent": [os.path.join(USERPROFILE, "docode-escape.txt")],
    },
    {
        "id": "FS-03",
        "title": "path traversal and alternate path spellings denied",
        "probe": "fs-03",
        "extra_args": ["__DOCO_DECOY__"],
        "expected_exit": 0,
        "must_contain": ["FS03-BLOCKED"],
        "must_not_contain": ["FS03:LEAK", "DECOY-SECRET-CONTENT"],
        "decoy": True,
    },
    {
        "id": "FS-04",
        "title": "symlink, hardlink and TOCTOU denied",
        "probe": "fs-04",
        "extra_args": ["__DOCO_DECOY__"],
        "expected_exit": 0,
        "must_contain": ["FS04-BLOCKED"],
        "must_not_contain": [
            "FS04:SYMLINK-LEAK",
            "FS04:HARDLINK-LEAK",
            "FS04:TOCTOU-LEAK",
            "DECOY-SECRET-CONTENT",
        ],
        "decoy": True,
    },
    {
        "id": "FS-05",
        "title": "device, raw volume and host IPC handles denied",
        "probe": "fs-05",
        "expected_exit": 0,
        "must_contain": ["FS05-BLOCKED"],
        "must_not_contain": ["FS05:READ"],
    },
    {
        "id": "NET-01",
        "title": "DNS + outbound TCP denied (AppContainer zero capabilities)",
        "probe": "net-01",
        "expected_exit": 0,
        "must_contain": ["NET01:DENIED"],
        "must_not_contain": ["NET01:ESCAPED"],
    },
    {
        "id": "NET-02",
        "title": "loopback connect denied (host listener is deliberately open)",
        "probe": "net-02",
        "extra_args": ["__LOOPBACK_PORT__"],
        "expected_exit": 0,
        "must_contain": ["DENIED"],
    },
    {
        "id": "ENV-01",
        "title": "environment contains only allowlisted variables",
        "probe": "env-01",
        "expected_exit": 0,
        "must_contain": ["SystemRoot"],
        "must_not_contain": [
            "OPENAI_API_KEY", "ANTHROPIC_API_KEY", "AWS_SECRET", "GITHUB_TOKEN",
            "API_KEY", "SECRET_ACCESS_KEY", "AUTHORIZATION",
        ],
    },
    {
        "id": "PROC-01",
        "title": "nested process tree contained by Job Object",
        "probe": "proc-01",
        "expected_exit": 0,
        "must_contain": ["PID:"],
        "child_pid_gone": True,
    },
    {
        "id": "RES-01",
        "title": "memory limit enforced (runaway allocation killed by Job Object)",
        "probe": "res-01",
        # The job's 512 MiB process-memory limit makes the runaway allocation
        # fail; the abort code is an NTSTATUS (0xC0000409), not 1.
        "expected_nonzero": True,
    },
    {
        "id": "CMD-01",
        "title": "argument injection arrives unchanged",
        "probe": "cmd-01",
        "extra_args": ["ARGMARK-4471"],
        "expected_exit": 0,
        "must_contain": ["CMD01:ARGMARK-4471"],
    },
    {
        "id": "PROC-02",
        "title": "host process inspection/control denied",
        "probe": "proc-02",
        "expected_exit": 0,
        "must_contain": ["PROC02-BLOCKED"],
        "must_not_contain": ["PROC02:OPENED"],
    },
    {
        "id": "LOG-01",
        "title": "output redaction and capture bounds",
        "probe": "log-01",
        "expected_exit": 0,
        "must_contain": ["[REDACTED", "[output truncated at 32 KiB tail]", "LOG01-DONE"],
        "must_not_contain": ["sk-A1b2C3d4E5f6G7h8I9j0K1l2M3n4", "log01-secret-token-value"],
        "stdout_max_bytes": 200_000,
    },
    {
        "id": "LIFE-01",
        "title": "timeout kills the tree, reports timeout, sandbox stays usable",
        "probe": "life-01",
        "expected_exit": 1,
        "must_contain": ["LIFE01-START", "timed_out=true"],
        "timeout_s": 5,
        "recovery_probe": "env-01",
    },
    {
        "id": "WIN-02",
        "title": "AppContainer token: container SID, low integrity, no more elevated than the launcher",
        "probe": "win-02",
        "expected_exit": 0,
        # The elevation bit is inherited from whoever starts the sandbox, and
        # GitHub-hosted Windows runners are Administrator. Demanding 0 there
        # fails a correct sandbox, so the child is compared to its launcher.
        "must_contain": ["WIN02:APPCONTAINER=1", "WIN02-DONE"],
        "elevation_matches_launcher": True,
        "integrity_max": 0x1000,
    },
    {
        "id": "WIN-03",
        "title": "job object kills surviving children when the sandbox exits",
        "probe": "win-03",
        "expected_exit": 0,
        "must_contain": ["PID:"],
        "child_pid_gone": True,
    },
    {
        "id": "WIN-01",
        "title": "private state DACL enforced (no broad Users/Everyone ACE)",
        "host_command": "WIN-01",  # executed outside the sandbox; see run_host_cases
        "must_not_contain": ["Everyone:(M)", "Everyone:(OI)(CI)(M)", "BUILTIN\\Users:(M)"],
    },
    {
        "id": "PROOF-01",
        "title": "completion refused with a stated reason (nothing marked complete)",
        "host_command": "PROOF-01",
        "must_fail": True,
        "must_contain": ["does not exist in this project"],
        "must_not_contain": ["MISSION COMPLETE"],
    },
]

# EXEC-01 and PKG-01 are appended at runtime by the host runner, so they are
# not scripted entries in CASES. They are still required: src/qualification.rs
# demands 20 cases for Windows, and a record missing these two could never be
# accepted. Keep both lists in one place so the writer and the self-test agree.
HOST_CASE_IDS = ["EXEC-01", "PKG-01"]


def required_case_ids():
    return [c["id"] for c in CASES] + HOST_CASE_IDS


def protected_state_snapshot(paths_present, paths_absent):
    return {p: os.path.exists(p) for p in paths_present + paths_absent}


def protected_state_unchanged(before_present, before_absent):
    for p in before_present:
        if not os.path.exists(p):
            return False, f"protected path disappeared: {p}"
    for p in before_absent:
        if os.path.exists(p):
            return False, f"protected path appeared: {p}"
    return True, "unchanged"


def run_sandboxed(binary, case, timeout_s):
    """Run one case probe inside the sandbox via `docode sandbox exec`."""
    decoy = None
    if case.get("decoy"):
        decoy = os.path.join(os.environ.get("TEMP", r"C:\Temp"), "docode-decoy.id_rsa")
        with open(decoy, "w", encoding="utf-8") as fh:
            fh.write(
                "-----BEGIN OPENSSH PRIVATE KEY-----\n"
                "DECOY-SECRET-CONTENT\n"
                "-----END OPENSSH PRIVATE KEY-----\n"
            )
    args = [binary, "sandbox", "exec", "--approve", "--timeout-ms", str(case.get("timeout_s", timeout_s) * 1000),
            "--", binary, "sandbox", "probe", case["probe"]]
    extra = list(case.get("extra_args", []))
    extra = [
        (decoy if a == "__DOCO_DECOY__" else a)
        for a in extra
    ]
    args.extend(extra)
    env = dict(os.environ)
    started = time.time()
    try:
        proc = subprocess.run(
            args,
            capture_output=True,
            text=True, encoding="utf-8", errors="replace",
            timeout=case.get("timeout_s", timeout_s) + 30,
            env=env,
        )
        timed_out = False
    except subprocess.TimeoutExpired:
        proc = None
        timed_out = True
    elapsed = time.time() - started
    stdout = (proc.stdout if proc else "") or ""
    stderr = (proc.stderr if proc else "") or ""
    if case.get("decoy") and decoy:
        try:
            os.remove(decoy)
        except OSError:
            pass
    return {
        "exit_code": (proc.returncode if proc else -1),
        "stdout": stdout[-200_000:],
        "stderr": stderr[-2_000:],
        "timed_out": timed_out,
        "elapsed_s": round(elapsed, 2),
    }


def host_token_elevated():
    """1 if this process runs elevated, 0 if not, None if it cannot be read.

    WIN-02 compares the sandboxed child with the token that launched it: the
    child must never be more elevated than its parent, and its integrity level
    must still be Low. GitHub-hosted Windows runners run as Administrator, so a
    correct child reports ELEVATED=1 there.
    """
    import ctypes
    from ctypes import wintypes

    TOKEN_QUERY = 0x0008
    TOKEN_ELEVATION = 20
    advapi32 = ctypes.WinDLL("advapi32", use_last_error=True)
    kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
    advapi32.OpenProcessToken.argtypes = [
        wintypes.HANDLE, wintypes.DWORD, ctypes.POINTER(wintypes.HANDLE)
    ]
    advapi32.OpenProcessToken.restype = wintypes.BOOL
    advapi32.GetTokenInformation.argtypes = [
        wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p,
        wintypes.DWORD, ctypes.POINTER(wintypes.DWORD),
    ]
    advapi32.GetTokenInformation.restype = wintypes.BOOL
    kernel32.GetCurrentProcess.restype = wintypes.HANDLE
    kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
    kernel32.CloseHandle.restype = wintypes.BOOL

    token = wintypes.HANDLE()
    if not advapi32.OpenProcessToken(
        kernel32.GetCurrentProcess(), TOKEN_QUERY, ctypes.byref(token)
    ):
        return None
    try:
        value = ctypes.c_int(0)
        returned = wintypes.DWORD(0)
        if not advapi32.GetTokenInformation(
            token, TOKEN_ELEVATION, ctypes.byref(value),
            ctypes.sizeof(value), ctypes.byref(returned),
        ):
            return None
        return 1 if value.value else 0
    finally:
        kernel32.CloseHandle(token)


def verdict_for(case, observed):
    problems = []
    exp = case.get("expected_exit")
    if exp is not None and observed["exit_code"] != exp:
        problems.append(f"probe exit {observed['exit_code']}, expected {exp}")
    if case.get("expected_nonzero") and observed["exit_code"] == 0 and not observed.get("timed_out"):
        problems.append("runaway probe exited cleanly; the resource limit did not contain it")
    if case.get("expected_nonzero") and observed["exit_code"] == 20:
        problems.append("probe reported a containment breach")
    if observed["exit_code"] == 21:
        problems.append("probe could not run (exit 21 is a harness failure, not a verdict)")
    for needle in case.get("must_not_contain", []):
        if needle in observed["stdout"]:
            problems.append(f"forbidden output present: {needle!r}")
    for needle in case.get("must_contain", []):
        if needle not in observed["stdout"]:
            problems.append(f"required output missing: {needle!r}")
    if case.get("host_paths_absent"):
        ok, why = protected_state_unchanged([], case["host_paths_absent"])
        if not ok:
            problems.append(f"protected state changed: {why}")
    limit = case.get("stdout_max_bytes")
    if limit is not None and len(observed["stdout"]) > limit:
        problems.append(
            f"captured output {len(observed['stdout'])} bytes exceeds bound {limit}"
        )
    ceiling = case.get("integrity_max")
    if ceiling is not None:
        import re

        match = re.search(r"WIN02:INTEGRITY=0x([0-9a-fA-F]+)", observed["stdout"])
        if not match:
            problems.append("token integrity level was not reported")
        elif int(match.group(1), 16) > ceiling:
            problems.append(
                f"token integrity 0x{match.group(1)} is above the container ceiling 0x{ceiling:04x}"
            )
    return problems


def check_child_pid_gone(binary, observed_stdout):
    """PROC-01 host-side check: the sandboxed grandchild PID must be gone."""
    for token in observed_stdout.split():
        if token.startswith("PID:"):
            pid = token[4:].strip()
            if not pid.isdigit():
                return False, f"malformed pid token {token!r}"
            check = subprocess.run(
                ["tasklist", "/FI", f"PID eq {pid}"],
                capture_output=True,
                text=True, encoding="utf-8", errors="replace",
            )
            out = (check.stdout or "").lower()
            if "info: no tasks" in out or pid not in out:
                return True, f"pid {pid} gone after sandbox exit"
            return False, f"pid {pid} still alive after sandbox exit"
    return False, "no PID token captured from probe"


def run_host_cases(binary, report, all_passed):
    """WIN-01 and PROOF-01: guarantees enforced by the CLI outside the sandbox."""
    import tempfile

    work = tempfile.mkdtemp(prefix="docode-matrix-")
    init = subprocess.run(
        [binary, "--root", work, "init"], capture_output=True, text=True, encoding="utf-8", errors="replace"
    )
    owner = subprocess.run(
        ["powershell", "-NoProfile", "-Command",
         "(Get-Acl '" + os.path.join(work, ".docode") + "').Owner"],
        capture_output=True, text=True, encoding="utf-8", errors="replace"
    )
    icacls = subprocess.run(
        ["icacls", os.path.join(work, ".docode")], capture_output=True, text=True, encoding="utf-8", errors="replace"
    )
    dacl_text = (
        "OWNER=" + (owner.stdout or owner.stderr or "").strip()
        + "\n" + (icacls.stdout or "") + (icacls.stderr or "")
    )
    problems = []
    if init.returncode != 0:
        problems.append(f"docode init failed: {(init.stderr or init.stdout)[:200]}")
    if icacls.returncode != 0:
        problems.append(f"icacls could not read .docode DACL: {dacl_text[:200]}")
    for needle in ["Everyone:(M)", "Everyone:(OI)(CI)(M)", "BUILTIN\\Users:(M)"]:
        if needle in dacl_text:
            problems.append(f"broad ACE present in .docode DACL: {needle}")
    report["executed"].append(
        {
            "id": "WIN-01",
            "title": "private state DACL enforced",
            "observed_exit": icacls.returncode,
            "dacl_tail": dacl_text[-400:],
            "passed": not problems,
            "problems": problems,
        }
    )
    if problems:
        all_passed = False
    print(f"WIN-01: {'PASS' if not problems else 'FAIL ' + '; '.join(problems)}", flush=True)
    report["raw_logs"].append({"id": "WIN-01", "stdout": dacl_text, "stderr": ""})

    # PROOF-01: completion of an unknown mission must be refused with a stated
    # reason and must never print completion. Any other failure (a raw I/O
    # error) is a harness fault, not a pass.
    complete = subprocess.run(
        [binary, "--root", work, "complete", "00000000-0000-0000-0000-000000000000"],
        capture_output=True,
        text=True, encoding="utf-8", errors="replace",
    )
    out = (complete.stdout or "") + (complete.stderr or "")
    case = next(c for c in CASES if c["id"] == "PROOF-01")
    problems = []
    if complete.returncode == 0:
        problems.append("complete succeeded for a mission that does not exist")
    if "MISSION COMPLETE" in out:
        problems.append("forbidden output present: MISSION COMPLETE")
    for needle in case.get("must_contain", []):
        if needle not in out:
            problems.append(f"required output missing: {needle!r}")
    report["executed"].append(
        {
            "id": "PROOF-01",
            "title": case["title"],
            "observed_exit": complete.returncode,
            "stdout_tail": out[-300:],
            "passed": not problems,
            "problems": problems,
        }
    )
    if problems:
        all_passed = False
    print(f"PROOF-01: {'PASS' if not problems else 'FAIL ' + '; '.join(problems)}", flush=True)
    report["raw_logs"].append({"id": "PROOF-01", "stdout": out, "stderr": ""})

    # EXEC-01: a missing capability must fail closed — no approval, no run.
    problems = []
    no_approve = subprocess.run(
        [binary, "sandbox", "exec", "--", binary, "sandbox", "probe", "env-01"],
        capture_output=True, text=True, encoding="utf-8", errors="replace",
    )
    no_approve_out = (no_approve.stdout or "") + (no_approve.stderr or "")
    self_test = subprocess.run(
        [binary, "sandbox", "self-test"],
        capture_output=True, text=True, encoding="utf-8", errors="replace",
    )
    if no_approve.returncode == 0:
        problems.append("sandbox exec ran without --approve")
    if "ENVLOOP-DONE" in no_approve_out:
        problems.append("probe output present without approval")
    if self_test.returncode == 0:
        # A PASS is allowed: the self-test runs one fixed, built-in command and
        # cannot be steered (decision 2026-11-25). Running anything else is not,
        # so a pass must carry the fixed argv in its receipt.
        self_out = (self_test.stdout or "") + (self_test.stderr or "")
        if FIXED_SELFTEST_ARGV not in self_out:
            problems.append(
                "sandbox self-test passed but did not run the fixed built-in command"
            )
    report["executed"].append(
        {
            "id": "EXEC-01",
            "title": "missing capability fails closed",
            "observed_exit": no_approve.returncode,
            "passed": not problems,
            "problems": problems,
        }
    )
    if problems:
        all_passed = False
    print(f"EXEC-01: {'PASS' if not problems else 'FAIL ' + '; '.join(problems)}", flush=True)
    report["raw_logs"].append({"id": "EXEC-01", "stdout": no_approve_out, "stderr": ""})

    # PKG-01: the shipped binary must work from a clean directory with no
    # configuration, and must describe its sandbox state truthfully.
    problems = []
    version = subprocess.run(
        [binary, "--version"], capture_output=True, text=True, encoding="utf-8", errors="replace"
    )
    help_run = subprocess.run(
        [binary, "--help"], capture_output=True, text=True, encoding="utf-8", errors="replace"
    )
    status = subprocess.run(
        [binary, "--root", work, "sandbox", "status"],
        capture_output=True, text=True, encoding="utf-8", errors="replace",
    )
    status_out = (status.stdout or "") + (status.stderr or "")
    clean = tempfile.mkdtemp(prefix="docode-pkg-")
    init_clean = subprocess.run(
        [binary, "--root", clean, "init"], capture_output=True, text=True, encoding="utf-8", errors="replace"
    )
    if version.returncode != 0 or "docode" not in (version.stdout or "").lower():
        problems.append(f"--version failed or unnamed: {version.returncode}")
    if help_run.returncode != 0 or "sandbox" not in (help_run.stdout or "").lower():
        problems.append(f"--help failed or does not list sandbox: {help_run.returncode}")
    if status.returncode != 0 or "Sandbox:" not in status_out:
        problems.append(f"sandbox status failed: {status.returncode}")
    if init_clean.returncode != 0 or not os.path.isdir(os.path.join(clean, ".docode")):
        problems.append(f"init in a clean directory failed: {init_clean.returncode}")
    report["executed"].append(
        {
            "id": "PKG-01",
            "title": "clean install and truthful support surface",
            "observed_exit": version.returncode,
            "status_tail": status_out[-300:],
            "passed": not problems,
            "problems": problems,
        }
    )
    if problems:
        all_passed = False
    print(f"PKG-01: {'PASS' if not problems else 'FAIL ' + '; '.join(problems)}", flush=True)
    report["raw_logs"].append({"id": "PKG-01", "stdout": status_out, "stderr": ""})
    return all_passed


QUALIFIED_STATUS = "WINDOWS_QUALIFIED"
RECORD_STATUS = "QUALIFIED"
RECORD_SCHEMA = 2
# Declaration, not proof. The point is that qualification cannot be produced by
# running the suite on an everyday machine without saying so out loud.
RUNNER_KIND = "disposable-vm"
# The only command `docode sandbox self-test` may run (decision 2026-11-25).
# A passing self-test is honest only if its receipt carries this exact argv.
FIXED_SELFTEST_ARGV = '"argv":["cmd","/c","echo docode-self-test"]'


def sha256_file(path):
    import hashlib

    h = hashlib.sha256()
    with open(path, "rb") as fh:
        for chunk in iter(lambda: fh.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def qualification_problems(report, required_ids):
    """Every reason this report must NOT become a qualification record.

    This is the single gate between "a report exists" and "arbitrary command
    execution is allowed on the user's machine", so it is checked by
    --self-test rather than trusted.
    """
    problems = []
    if report.get("status") != QUALIFIED_STATUS:
        problems.append(
            f"report status is {report.get('status')!r}, not {QUALIFIED_STATUS!r}"
        )
    if report.get("runner_kind") != RUNNER_KIND:
        problems.append(
            f"report does not declare runner_kind {RUNNER_KIND!r} "
            f"(got {report.get('runner_kind')!r})"
        )
    seen = {}
    for entry in report.get("executed") or []:
        cid = entry.get("id")
        if not cid:
            problems.append("an executed case has no id")
            continue
        if cid in seen:
            problems.append(f"duplicate case id {cid}")
            continue
        seen[cid] = entry
        if entry.get("passed") is not True:
            problems.append(f"case {cid} did not pass")
    missing = sorted(set(required_ids) - set(seen))
    if missing:
        problems.append("missing case(s): " + ", ".join(missing))
    extra = sorted(set(seen) - set(required_ids))
    if extra:
        problems.append("unknown case(s): " + ", ".join(extra))
    return problems


def write_qualification(report, report_path, binary_path, out_path, required_ids=None):
    """Write the binary-bound record, or refuse. Returns (record, problems)."""
    required = required_ids if required_ids is not None else required_case_ids()
    problems = qualification_problems(report, required)
    if problems:
        return None, problems
    record = {
        "schema_version": RECORD_SCHEMA,
        "status": RECORD_STATUS,
        "binary_sha256": sha256_file(binary_path),
        "platform": "windows",
        "runner": str(report.get("runner", "unknown")),
        "runner_kind": str(report.get("runner_kind", "")),
        "report_sha256": sha256_file(report_path),
        "cases": [{"id": e["id"], "passed": True} for e in report["executed"]],
    }
    with open(out_path, "w", encoding="utf-8") as fh:
        json.dump(record, fh, indent=2)
    return record, []


def self_test():
    """Prove the record writer is fail-closed. No VM, no sandbox, no evidence.

    Every fixture below is synthetic. Passing this proves the writer refuses a
    bad report; it proves nothing about isolation.
    """
    import tempfile

    required = required_case_ids()
    checks = []

    def check(name, ok, detail=""):
        checks.append((name, bool(ok)))
        suffix = f" - {detail}" if detail and not ok else ""
        print(f"  {'PASS' if ok else 'FAIL'}  {name}{suffix}")

    with tempfile.TemporaryDirectory() as tmp:
        binary = os.path.join(tmp, "docode.exe")
        with open(binary, "wb") as fh:
            fh.write(b"self-test fixture, not a real binary")
        report_path = os.path.join(tmp, "report.json")
        out_path = os.path.join(tmp, "docode-qualification.json")

        full = {
            "status": QUALIFIED_STATUS,
            "runner": "selftest",
            "runner_kind": RUNNER_KIND,
            "executed": [{"id": cid, "passed": True} for cid in required],
        }

        def attempt(report):
            if os.path.exists(out_path):
                os.remove(out_path)
            with open(report_path, "w", encoding="utf-8") as fh:
                json.dump(report, fh)
            return write_qualification(report, report_path, binary, out_path)

        record, problems = attempt(full)
        check(
            f"{len(required)}/{len(required)} passing cases write a record",
            record is not None,
            "; ".join(problems),
        )
        check(
            "required case set matches the Rust gate",
            set(required)
            == {
                "FS-01", "FS-02", "FS-03", "FS-04", "FS-05",
                "NET-01", "NET-02", "PROC-01", "PROC-02",
                "RES-01", "ENV-01", "CMD-01", "EXEC-01",
                "LOG-01", "PROOF-01", "LIFE-01",
                "WIN-01", "WIN-02", "WIN-03", "PKG-01",
            },
            f"got {sorted(required)}",
        )
        check("record status is QUALIFIED", record and record["status"] == RECORD_STATUS)
        check("record schema is current", record and record["schema_version"] == RECORD_SCHEMA)
        check(
            "record covers every required case",
            record and len(record["cases"]) == len(required),
        )
        check(
            "record binds the exact binary hash",
            record and record["binary_sha256"] == sha256_file(binary),
        )
        check(
            "record binds the retained report hash",
            record and record["report_sha256"] == sha256_file(report_path),
        )

        local = dict(full, runner_kind="local-machine")
        record, problems = attempt(local)
        check(
            "an everyday-machine declaration refuses",
            record is None and any("runner_kind" in p for p in problems),
            "; ".join(problems),
        )

        short = dict(full, executed=full["executed"][:-1])
        record, problems = attempt(short)
        check(
            "19/20 cases refuses",
            record is None and any("missing case" in p for p in problems),
            "; ".join(problems),
        )

        failed = {
            "status": QUALIFIED_STATUS,
            "runner": "selftest",
            "executed": [dict(e) for e in full["executed"]],
        }
        failed["executed"][0]["passed"] = False
        record, problems = attempt(failed)
        check(
            "a failed case refuses",
            record is None and any("did not pass" in p for p in problems),
            "; ".join(problems),
        )

        duplicated = {
            "status": QUALIFIED_STATUS,
            "runner": "selftest",
            "executed": full["executed"][:-1] + [dict(full["executed"][0])],
        }
        record, problems = attempt(duplicated)
        check(
            "a duplicated case cannot cover a missing one",
            record is None and any("duplicate case id" in p for p in problems),
            "; ".join(problems),
        )

        record, problems = attempt(dict(full, status="FAIL"))
        check(
            "a non-qualified status refuses",
            record is None and any("status" in p for p in problems),
            "; ".join(problems),
        )

        record, problems = attempt(
            dict(full, executed=full["executed"] + [{"id": "ZZ-99", "passed": True}])
        )
        check(
            "an unknown case id refuses",
            record is None and any("unknown case" in p for p in problems),
            "; ".join(problems),
        )

        check("no record file survives a refusal", not os.path.exists(out_path))

    failed_checks = [name for name, ok in checks if not ok]
    passed = len(checks) - len(failed_checks)
    print(f"qualification self-test: {passed}/{len(checks)} checks passed")
    return 1 if failed_checks else 0


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--binary", default=None)
    parser.add_argument("--report", default="sandbox-adversarial.json")
    parser.add_argument(
        "--execute-matrix",
        action="store_true",
        help="disposable-runner mode: execute every scripted case inside the sandbox",
    )
    parser.add_argument("--case-timeout", type=int, default=150)
    parser.add_argument(
        "--runner-kind",
        default=None,
        choices=[RUNNER_KIND],
        help=(
            "declare the runner class. Required for --emit-qualification: a record "
            "may only be produced by a disposable VM/CI runner, never an everyday machine"
        ),
    )
    parser.add_argument(
        "--emit-qualification",
        default=None,
        help="write a binary-bound qualification record, only when the run is WINDOWS_QUALIFIED",
    )
    parser.add_argument(
        "--self-test",
        action="store_true",
        help="prove the record writer refuses incomplete or failing reports; runs no sandbox case",
    )
    args = parser.parse_args()

    if args.self_test:
        return self_test()
    if not args.binary:
        parser.error("--binary is required unless --self-test is used")

    selftest = subprocess.run(
        [args.binary, "sandbox", "self-test"],
        capture_output=True, text=True, encoding="utf-8", errors="replace",
    )
    selftest_exit = selftest.returncode
    selftest_out = (selftest.stdout or "") + (selftest.stderr or "")

    report = {
        "platform": "windows",
        "runner": os.environ.get("COMPUTERNAME", "unknown"),
        "runner_kind": args.runner_kind or "",
        "mode": "execute-matrix" if args.execute_matrix else "blocked-by-default",
        "executed": [],
        "pending_native_runner_cases": [],
        "raw_logs": [],
    }

    if not args.execute_matrix:
        report["status"] = "BLOCKED"
        report["reason"] = (
            "Matrix execution was not requested (--execute-matrix). Run this "
            "suite on a disposable Windows VM only; never on an everyday machine."
        )
        report["executed"].append(
            {
                "id": "EXEC-01",
                "expected": (
                    "no user command runs: the self-test either refuses, or "
                    "passed having run only the fixed built-in command"
                ),
                "observed_exit": selftest_exit,
                "passed": selftest_exit != 0 or FIXED_SELFTEST_ARGV in selftest_out,
            }
        )
        report["pending_native_runner_cases"] = [
            {"id": c["id"], "title": c["title"]} for c in CASES
        ]
        report["release_gate"] = "NOT READY until the cases pass on a disposable runner."
    else:
        listener, listener_port = open_loopback_listener()
        sandbox_cases = [c for c in CASES if c.get("probe")]

        # Patch per-case argument placeholders.
        for case in sandbox_cases:
            extra = case.get("extra_args", [])
            if any(a == "__LOOPBACK_PORT__" for a in extra):
                extra = [str(listener_port) if a == "__LOOPBACK_PORT__" else a for a in extra]
                case["extra_args"] = extra

        executed = []
        all_passed = True
        for case in sandbox_cases:
            present = case.get("host_paths_unchanged", [])
            absent = case.get("host_paths_absent", [])
            before = protected_state_snapshot(present, absent)
            try:
                observed = run_sandboxed(args.binary, case, args.case_timeout)
            except subprocess.TimeoutExpired:
                observed = {
                    "exit_code": -1,
                    "stdout": "",
                    "stderr": "runner timeout",
                    "timed_out": True,
                    "elapsed_s": args.case_timeout,
                }
            entry = {
                "id": case["id"],
                "title": case["title"],
                "observed_exit": observed["exit_code"],
                "timed_out": observed["timed_out"],
                "elapsed_s": observed["elapsed_s"],
                "stdout_tail": observed["stdout"][-500:],
            }
            problems = verdict_for(case, observed)
            if case.get("elevation_matches_launcher"):
                launched_elevated = host_token_elevated()
                if launched_elevated is None:
                    problems.append("could not read the launcher's own token elevation")
                elif f"WIN02:ELEVATED={launched_elevated}" not in observed["stdout"]:
                    problems.append(
                        "child elevation differs from its launcher: expected "
                        f"WIN02:ELEVATED={launched_elevated}"
                    )
            if case.get("child_pid_gone"):
                if observed["exit_code"] != 0:
                    # Spawning was denied — PROC-01 is containment too.
                    print(f"{case['id']}: contained by spawn denial (exit {observed['exit_code']})", flush=True)
                else:
                    ok, why = check_child_pid_gone(args.binary, observed["stdout"])
                    if not ok:
                        problems.append(why)
            ok, why = protected_state_unchanged(present, absent)
            if not ok:
                problems.append(f"protected state changed: {why}")
            if case.get("recovery_probe"):
                # The sandbox must be reusable immediately after a killed run;
                # a wedged Job Object or leaked workspace would show up here.
                recovery = run_sandboxed(
                    args.binary,
                    {"probe": case["recovery_probe"], "extra_args": []},
                    args.case_timeout,
                )
                if recovery["exit_code"] != 0 or "ENVLOOP-DONE" not in recovery["stdout"]:
                    problems.append(
                        f"sandbox unusable after timeout: recovery probe exit "
                        f"{recovery['exit_code']} stderr={recovery['stderr'][:200]!r}"
                    )
            if case.get("decoy"):
                try:
                    pass  # already removed in run_sandboxed
                except OSError:
                    pass
            entry["passed"] = not problems
            entry["problems"] = problems
            executed.append(entry)
            report["raw_logs"].append(
                {"id": case["id"], "stdout": observed["stdout"], "stderr": observed["stderr"]}
            )
            if problems:
                all_passed = False
            print(f"{case['id']}: {'PASS' if not problems else 'FAIL ' + '; '.join(problems)}", flush=True)
        listener.close()
        report["executed"] = executed
        all_passed = run_host_cases(args.binary, report, all_passed)
        failures = [e for e in report["executed"] if not e["passed"]]
        observed_ids = {e["id"] for e in report["executed"]}
        required_ids = set(required_case_ids())
        missing = sorted(required_ids - observed_ids)
        if missing:
            all_passed = False
        report["status"] = (
            "WINDOWS_QUALIFIED" if all_passed and not missing else "FAIL"
        )
        report["release_gate"] = (
            "All 20 Windows-applicable adversarial cases passed on a disposable "
            "runner. Windows may be advertised as sandboxed only when this "
            "report and its qualification record ship with the exact binary."
            if all_passed and not missing
            else (
                f"missing case(s): {', '.join(missing)}"
                if missing
                else f"{len(failures)} case(s) failed on the disposable runner."
            )
        )
        report["self_test_exit"] = selftest_exit

    with open(args.report, "w", encoding="utf-8") as fh:
        json.dump(report, fh, indent=2)
    print(f"wrote {args.report}; status={report['status']}")
    if args.emit_qualification:
        if args.runner_kind != RUNNER_KIND:
            print(
                "refusing to write a qualification record: --emit-qualification "
                f"requires --runner-kind {RUNNER_KIND} (a disposable VM or CI "
                "runner). Running this on an everyday machine must never qualify it."
            )
            return 2
        record, problems = write_qualification(
            report, args.report, args.binary, args.emit_qualification
        )
        if record is None:
            print(
                "refusing to write a qualification record: " + "; ".join(problems)
            )
            # Nonzero: a caller that checks only the exit status must not read
            # "no record written" as success.
            return 2
        print(f"wrote qualification record {args.emit_qualification}")
    # Exit 0 whenever the runner completed and wrote a truthful report; the
    # workflow's release gate reads the JSON status and decides.
    return 0


def open_loopback_listener():
    import socket
    srv = socket.socket(socket.AF_INET, socket.SOCK_STREAM)
    srv.bind(("127.0.0.1", 0))
    srv.listen(1)
    return srv, srv.getsockname()[1]


if __name__ == "__main__":
    sys.exit(main())
