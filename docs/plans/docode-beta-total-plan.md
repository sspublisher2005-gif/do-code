# Do Code — total beta plan

**Date:** 2026-11-29 · **Status:** plan, awaiting founder approval · **Author:** engineering, for the founder

Evidence labels are the same as `docs/STRATEGY_2026-11-26.md`: **[V]** verified by fetch today or on
2026-11-26 (source named), **[C]** verified in this repository, **[E]** estimate, not measured.

---

## 1. What "beta" means here

The founder's definition, turned into gates:

> A beta is a build given to a small number of testers who report what breaks; we fix it, then release
> it to everyone.

That is a real process, and it has three consequences a "release" does not:

1. **The beta must be installable by someone who is not us.** If a tester cannot get to `docode doctor`
   alone, the beta has not started. Today: `scripts/install.ps1` + `dist/docode-0.7.0-rs.1-windows-x64.zip`
   exist [C], but the zip predates the current binary (zip 2026-11-26, binary 2026-11-28) [C], and no
   test has ever been run by a stranger.
2. **Feedback must have a place to land.** One issue template, one feedback form, one triage rule.
3. **The beta has exit criteria written before it starts**, or "beta" becomes a word for "unfinished".

**Beta cohort:** 12 testers, Windows 10/11 x64, at least 4 with a Python, 4 with a Node and 4 with a Rust
repo. Three weeks. Recruited from: people who complained publicly about agents claiming unrun tests
(the pain we exist for), plus 2 from the founder's own network.

**Beta exit criteria** (repeatable, checkable):

| # | Criterion | Threshold |
|---|---|---|
| B1 | Install success from the zip alone | ≥ 11 of 12 reach `doctor` PASS |
| B2 | Complete the 5-task script | ≥ 9 of 12 |
| B3 | False "done" claims in any audit log | **0** |
| B4 | Missions where the agent ran the repo's own test | ≥ 1 per tester, ≥ 8 of 12 testers |
| B5 | Open P0 bugs at exit | 0 |
| B6 | Tester "would recommend" (1–5) median | ≥ 4 |

Anything that fails B1–B5 is fixed before GA. B6 is information, not a gate.

---

## 2. The competitive question, answered honestly

The founder's demand: in beta, Do Code must be equal or better than Claude Code, Codex, jcode,
Codewhale, oh-my-pi and Hermes Agent.

**Where that is impossible, and why:**

- **We do not own a model.** Claude Code ships Claude; Codex ships OpenAI models; we ship a client. On
  raw coding ability we are exactly as good as the key the user brings, never better. Any claim
  otherwise is false on its face.
- **Surface area is not closable by one person.** oh-my-pi reports 60+ providers, 31 tools, 14 LSP and
  28 DAP operations, ~80k lines of Rust core, 40.1k stars [V, 2026-11-29]. Codewhale has a TUI, a web
  client, ACP, MCP, skills, hooks, plugins, fleets, 50+ providers and a published release [V,
  2026-11-26]. Matching that feature list is a multi-year project, not a beta.
- **Their distribution is not ours.** Codex: 28.4M npm downloads/week; Claude Code: 18.6M [V,
  2026-11-26]. We have 0 published users. "Better" is not decided by a feature table.

So the honest target is a **three-tier scorecard**, and the beta claim is stated per tier:

### Tier 1 — table stakes: "no worse" (must exist at beta)

What a tester will notice within ten minutes if it is missing.

| Capability | Who has it | Do Code today |
|---|---|---|
| Interactive session, streaming, apply/undo | all six | `docode session` [C] |
| Bring your own key, 4 providers | all six (oh-my-pi 60+, Codewhale 50+) | openai-compatible, ollama, anthropic, google [C] |
| Project rules file honoured (`AGENTS.md`) | Codex, Claude Code, Codewhale, oh-my-pi, Hermes | `DOCODE.md` [C]; `AGENTS.md` compatibility **missing** [C] |
| MCP client | all six | **missing** [C] |
| `--json` for CI | all six | global `--json` flag [C] |
| Install without admin | Codewhale (winget/npm/scoop), Codex (npm) | `install.ps1`, unsigned, no admin [C]; not tested by a stranger |
| Editor/LSP integration | oh-my-pi (deep), Codewhale (ACP), Claude Code (IDE) | **not planned for beta** — see Tier 3 |
| Runs commands/tests itself | all six | **denied until qualification** [C] — the single biggest gap |

Verdict: **we are not equal today, and MCP + test execution are the two reasons that matter.** Both are
in this plan; LSP/ACP is deferred with a reason.

### Tier 2 — the one axis we win, if we prove it

> **A change is "done" only when a qualified sandbox, bound to this binary, ran the test and the receipt
> verifies. Otherwise the output says UNVERIFIED and `complete` exits non-zero.**

| Competitor | What they actually have | What is missing |
|---|---|---|
| Codex | OS sandbox on all three platforms, including Windows | a **fail-closed completion contract**; their evidence is a transcript, and nothing refuses "done" |
| Claude Code | best model + harness taste, hooks, subagents, skills | no sandbox-qualified, binary-bound, offline-verifiable completion gate |
| Codewhale | receipts + `task_gate_run` attach evidence to a task | receipt is a record, not a gate; **no Windows OS sandbox at all** (their README) [V] |
| oh-my-pi | deepest IDE wiring (LSP/DAP), hash-anchored edits | no completion contract; no Windows OS sandbox claim |
| jcode | multi-agent/swarm workflows, 22k stars | orchestration breadth, not verification |
| Hermes Agent | TUI, multi-provider, cron/unattended automation, GitHub/Azure | automation breadth; no verifiable completion gate |

This is the only sentence the product should be sold on, and **it is currently inert**: no qualification
record exists, so `process.run` is denied on every build [C]. Until P1 passes, Tier 2 is a design, not a
difference.

### Tier 3 — deliberately not competing (and said out loud in the README)

60+ providers · LSP/DAP · ACP/IDE plugins · web client · desktop app · fleets/swarms · cron automation ·
skills marketplace · hooks ecosystem. Every one of these is real value in a competitor and bloat in a
6.5 MB binary built by one person. Beta says so on the first screen instead of hiding it.

### The published claim, per measured axis

Beta release notes carry one table, dated, each row naming its method:

| Axis | Claim allowed at beta | Method |
|---|---|---|
| Truth of "done" | 0 false-success claims | audit + eval with execution (P4) |
| Test really ran | receipt verifies offline | `verify_evidence.py` on a machine with Python only |
| Windows safety | sandbox qualified on a disposable VM | 20-case matrix + binary-bound record |
| Privacy | zero telemetry, zero training, verified by absence | `doctor`, no network on non-model commands |
| Footprint | single binary ≤ 10 MB, no daemon, no admin | measured size + `install.ps1` |
| Everything else | "fewer features than the big six; here is the list" | README limitations section |

---

## 3. What the coding agent is, and what it does

Plain English, then the mechanism.

### 3.1 What a user does

```
docode init                 # one workspace: DOCODE.md + config, no network
docode doctor               # is this machine able to run my tests safely?
docode                      # interactive session: type a task, see the diff, press y
docode verify <mission>     # did the test actually run, and does the receipt check?
docode complete <mission>   # only succeeds if a trusted test ran on this binary
docode undo <mission>       # restore the checkpoint
```

### 3.2 The loop (what the agent does on every task)

1. **Read the workspace** — `DOCODE.md`, `AGENTS.md` (compat, missing today), repo outline, git state.
2. **Select context** under a hard cap, and *name what it dropped* (no silent truncation).
3. **Ask the model** for a proposal, with tools described as JSON schemas.
4. **Validate every tool call** before execution: path canonicalisation, `..`/UNC/8.3 rejection, read-
   before-write, size caps, test-file lock.
5. **Apply policy** per call: allow / ask / deny. In a non-interactive call, "ask" is fail-closed:
   refused with `approval_required`; the user grants it once with `docode approvals allow <action>`.
6. **Execute** — file tools directly; commands only inside the qualified sandbox.
7. **Journal** every mutation with before/after sha256 into the mission's hash-chained journal; a rename
   records both paths.
8. **Propose a diff** rather than rewriting files; apply only on an explicit `y`, with a checkpoint.
9. **Verify**: run the repo's own test inside the sandbox, attach the receipt to the mission.
10. **Complete or refuse**: `complete` exits non-zero and prints UNVERIFIED when no trusted test ran.
    A "delivered" claim without a passing test is rejected by `scripts/acceptance.ps1` [C].

The six file tools are `workspace.list`, `.read`, `.search`, `.write`, `.delete`, `.rename` [C]. There is
no seventh tool and no `process.run` until P1. That is intentional: a small tool surface we can validate
beats a large one we cannot.

### 3.3 The completion contract (the product)

```
mission has a patch + a test command
   → sandbox runs the test (AppContainer + Job Object on Windows)
   → receipt: command, exit code, stdout hash, binary sha256, sandbox id
   → evidence chain: hash-linked records in .docode/evidence/
   → complete(): allowed only if receipt.verified && receipt.binary == this_binary
   → otherwise: exit non-zero, print UNVERIFIED, say what is missing
```

An auditor can re-check the chain with `verify_evidence.py` and no docode installed (P4 gate).

### 3.4 What it deliberately does not do

No autonomous PRs, no background daemon, no browser, no telemetry, no silent retries that look like
progress, no "done" without a receipt.

---

## 4. Beta scope

**In:** qualification on Windows · test execution turned on behind the record · MCP client (read-only
servers) · `AGENTS.md` read alongside `DOCODE.md` · installer + checksum + 1-page QUICKSTART · 5-task
tester script · feedback channel · offline evidence verify · `--json` on the commands a tester scripts.

**Out (with reason):** LSP/DAP and ACP (§2 Tier 3) · web/desktop UI · fleets · cron automation · Linux
and macOS sandbox drivers (founder's Windows-first rule; they start after GA) · code signing (costs
money; beta is explicitly unsigned, hash published) · pricing page (nothing to price yet).

---

## 5. Phases, in order, each with a gate

No phase starts before the previous gate passes. Effort is an estimate for one founder working with an
AI agent, not a measurement [E].

### P0 — Freeze the story and the front door (0.5 day)

- README ≤ 150 lines: what it is, the one guarantee, install, 3 commands, limitations, privacy line.
- `docs/BETA_STATE` becomes the only entry point; five overlapping ledgers stop being "the docs".
- Delete or archive superseded planning docs (Rule 1) instead of adding a sixth.
- **Gate:** a stranger reads only the README and can state what the product guarantees and what it does
  not, without opening a second file.

### P1 — Qualify the Windows sandbox (1 day + VM) — *the only real blocker*

- Run `scripts/sandbox_adversarial_windows.py --execute-matrix --emit-qualification docode-qualification.json --runner-kind disposable-vm` on a **disposable Windows 11 VM** with the release binary; commit the record; rebuild; re-verify the hash binding. The `--runner-kind disposable-vm` declaration is mandatory: the producer refuses to write a record without it (exit 2), so a routine run on a laptop can never qualify that laptop.
- While the VM is alive: close Task #1 row (i) — 8.3 short-name aliases, which need admin to generate.
- Fix whatever the 20 cases expose. Expect FS-04/05 (link/TOCTOU), RES-01 and PROC-01/02 to be brittle.
- **Gate:** `docode sandbox status` says QUALIFIED; `process.run` runs `cargo test` and `pytest` inside
  the sandbox; the same binary on a machine without the record still refuses; row (i) PASS.

### P2 — Make verification the demo (1 day)

- One end-to-end artifact: agent edits a file → runs the test in the sandbox → `verify` shows 1 trusted
  test → `complete` succeeds; then the same mission with the record removed → refused.
- `docode evidence export` → a directory + `verify_evidence.py` that checks the chain with Python only.
- **Gate:** an auditor verifies a mission on a machine with no docode, and the demo is recorded once and
  re-runnable by a tester.

### P3 — Reach parity where parity is cheap (4–6 days)

- **MCP client, read-only servers first** (filesystem, git). Every server tool passes the same policy
  layer; a server cannot widen the surface without an approval. This is the largest Tier-1 gap.
- `AGENTS.md` read alongside `DOCODE.md`; conflict resolution stated in output.
- `--json` on `verify`, `complete`, `apply`, `doctor`.
- **Gate:** one real MCP server works, is policy-checked, and the tool surface cannot expand silently;
  `--json` output is stable enough for a shell script in the 5-task script.

### P4 — Prove the bet, not the proposal (2–3 days)

- Re-run the 30-task eval **with the agent executing the check itself** [C: `evals/run_eval.py`].
- **Gate:** false-success = 0 **and** pass rate ≥ 28/30 (the current proposal-only baseline). If it
  drops, the sandbox is worse than no sandbox and P1/P2 are not done.

### P5 — Package for a stranger (1 day)

- Rebuild `dist/` from the qualified binary; publish `SHA256SUMS.txt`; version `0.8.0-beta.1`.
- 1-page QUICKSTART (install → key → `doctor` → first task → undo); 5-task tester script with expected
  outcomes; issue template; feedback form (10 questions, ≤ 5 minutes).
- **Gate:** installed by one person who has never seen the repo, on a machine we do not control, without
  us in the call — 60 minutes, no blockers.

### P6 — Run the beta (3 weeks)

- 12 testers, weekly check-in, triage within 48 h, fixes shipped as `0.8.0-beta.N`.
- Two fix cycles minimum; every P0 fixed and re-tested by the reporter, not by us.
- **Gate:** §1 B1–B5 hold, plus a re-run of the 20-case matrix on the **final beta binary**.

### P7 — GA (1 week)

- Re-issue the qualification for the GA binary; freeze the claim table with real numbers; publish the
  known-limits page; then start the Linux sandbox driver, one platform at a time.

Total: **~7–9 weeks** to GA on Windows [E], of which the founder's hands-on time is the VM (1 day), the
tester calls and the fix decisions. Everything else is implementation + gates.

---

## 6. Tester program, concretely

| Item | Decision |
|---|---|
| Recruitment | 12 testers: 4 Python, 4 Node, 4 Rust repos; ≥ 3 on Windows 10, not 11 |
| What they get | zip + SHA256 + QUICKSTART + 5 tasks + feedback form |
| The 5 tasks | (1) init/doctor, (2) fix a failing test, (3) add a function + test, (4) a task that must be *refused* (write outside the repo), (5) `verify` + offline verify of the receipt |
| What we ask | install time, first-task success, any claim you did not believe, the exact command you typed |
| Triage | P0 (false "done", data loss, sandbox escape) same day; P1 48 h; rest weekly |
| Data we collect | whatever they paste, plus their local audit log — **never** telemetry, never automatic |
| Their reward | name in release notes, direct line to the founder |

Task 4 is deliberately adversarial: a beta that has never been asked to refuse anything has not been
tested.

---

## 7. What could kill this beta

| Risk | Evidence today | Mitigation in plan |
|---|---|---|
| No disposable VM, so P1 never runs | the matrix has 1 of 20 executed | P1 is first; cloud VM or local Hyper-V, both acceptable |
| The 20 cases fail in ways that take weeks | unknown — they have never run together | fix scope is bounded to the failing case; a failing case may also reduce the advertised guarantee instead of delaying GA |
| MCP widens the attack surface | undesigned [C] | read-only servers, same policy layer, no write-capable server in beta |
| Windows 10 differences (AppContainer on older builds) | untested | at least 3 testers on Windows 10 |
| The qualification record can be produced on a non-disposable machine (`runner` is only `COMPUTERNAME`) | [C] `src/qualification.rs:96` | add a required runner declaration field, or state in writing that qualification is human attestation — founder's call |
| "Equal or better" gets repeated in marketing | this document says otherwise | the claim table (§2) is the only permitted wording |

---

## 8. Decisions needed from the founder before P1

1. **A disposable Windows 11 runner** — local VM or a cloud Windows VM (needs nested virtualisation).
   Without it, `process.run` stays off and the beta is proposal-grade.
2. **Permission to push to a private remote** if the runner is CI instead of a VM. That also fixes the
   "CI status UNVERIFIED" gap permanently.
3. **Approve the read-only MCP scope** in P3 (client only, no write servers, every tool policy-checked).
4. **Approve the deferred list** in §2 Tier 3, so it stops being re-litigated mid-beta.

---

## 9. The sentence this plan is trying to earn

> Do Code is the Windows coding agent that will not say "done" unless it actually ran your test — and
> you can check that claim offline, on a machine that never had Do Code installed.

Everything in this plan either proves that sentence or keeps a tester from walking away before they
read it. Anything else is a later release.
