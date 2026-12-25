#!/usr/bin/env python3
"""Zero-telemetry source scan for Do Code.

This is a bounded source check, not a binary proof. It verifies that:
  1. no telemetry/analytics SDK crate appears in Cargo.toml dependencies;
  2. network-capable primitives in non-test Rust source exist only in the
     provider adapter (provider.rs) and the sandbox egress probe (probe.rs);
  3. every hardcoded http(s) URL in non-test source is a documented provider
     API default, a loopback Ollama URL, or a documentation comment.

Exit 0 when all checks pass, 1 when any finding appears.
"""
from __future__ import annotations

import re
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parents[1]

TELEMETRY_CRATES = (
    "sentry",
    "segment",
    "mixpanel",
    "posthog",
    "amplitude",
    "opentelemetry",
    "datadog",
    "newrelic",
    "new_relic",
    "logrocket",
    "bugsnag",
    "rollbar",
    "appinsights",
    "applicationinsights",
    "google-analytics",
    "analytics",
)

NETWORK_FILES = {"provider.rs", "probe.rs"}
NETWORK_PATTERNS = (
    "use reqwest",
    "reqwest::",
    "TcpStream::connect",
    "TcpListener::bind",
    "UdpSocket",
    "hyper::",
    "ureq::",
)

ALLOWED_HOSTS = {
    "api.openai.com",
    "api.anthropic.com",
    "generativelanguage.googleapis.com",
    "127.0.0.1:11434",
}
DOC_ONLY_HOSTS = {"agentclientprotocol.com"}

URL_RE = re.compile(r"https?://[^\s\"'`)>\]]+")


def non_test_source(path: Path) -> str:
    lines = path.read_text(encoding="utf-8").splitlines()
    out: list[str] = []
    for line in lines:
        if line.strip().startswith("#[cfg(test)]"):
            break
        out.append(line)
    return "\n".join(out)


def dependency_names(cargo_toml: str) -> list[str]:
    names: list[str] = []
    in_deps = False
    for raw in cargo_toml.splitlines():
        line = raw.strip()
        if line.startswith("["):
            in_deps = line in ("[dependencies]", "[dev-dependencies]", "[build-dependencies]")
            continue
        if not in_deps or not line or line.startswith("#") or "=" not in line:
            continue
        names.append(line.split("=", 1)[0].strip().strip('"').lower())
    return names


def main() -> int:
    problems: list[str] = []

    cargo = (ROOT / "Cargo.toml").read_text(encoding="utf-8")
    for name in dependency_names(cargo):
        if any(token in name for token in TELEMETRY_CRATES):
            problems.append(f"Cargo.toml declares telemetry-like dependency '{name}'")

    scanned = 0
    urls_seen: list[str] = []
    for path in sorted((ROOT / "src").glob("*.rs")):
        scanned += 1
        source = non_test_source(path)
        for pattern in NETWORK_PATTERNS:
            if pattern in source and path.name not in NETWORK_FILES:
                problems.append(
                    f"{path.name}: network primitive '{pattern}' outside {sorted(NETWORK_FILES)}"
                )
        for line in source.splitlines():
            for match in URL_RE.findall(line):
                url = match.rstrip(".,;:")
                host = url.split("://", 1)[1].split("/", 1)[0]
                urls_seen.append(url)
                if host in ALLOWED_HOSTS:
                    continue
                if host in DOC_ONLY_HOSTS and line.strip().startswith("//"):
                    continue
                problems.append(f"{path.name}: non-allowlisted URL host '{host}'")

    if problems:
        for problem in problems:
            print(f"FAIL: {problem}")
        return 1
    print(
        f"PASS zero-telemetry scan: {scanned} Rust source files, "
        f"{len(urls_seen)} allowlisted URL default(s), network code only in "
        f"{sorted(NETWORK_FILES)}, no telemetry crates in Cargo.toml"
    )
    return 0


if __name__ == "__main__":
    sys.exit(main())
