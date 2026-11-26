# External evidence, 2026-11-26 — what the field actually says

**Method.** `websearch` returned HTTP 402 (unavailable). `webfetch`/`fetch` worked against live APIs. Everything below was fetched on 2026-11-26 and is quoted or counted, not remembered. Reddit and X were **not** fetched (login/CAPTCHA walls); no Reddit or X claim appears here.

---

## 1. Repository facts (GitHub API, fetched 2026-11-26)

| Repo | Stars | Last push | License | Open issues |
|---|---:|---|---|---:|
| `sst/opencode` | 229,262 | 2026-11-26 | MIT | 4,160 |
| `anthropics/claude-code` | 157,124 | 2026-11-26 | none declared | 16,333 |
| `openai/codex` | 136,501 | 2026-11-26 | Apache-2.0 | 28,671 |
| `google-gemini/gemini-cli` | 109,147 | 2026-11-26 | Apache-2.0 | 748 |
| `cline/cline` | 71,906 | 2026-11-26 | Apache-2.0 | 1,834 |
| `block/goose` | 57,014 | 2026-11-26 | Apache-2.0 | 513 |
| `Aider-AI/aider` | 50,266 | **2026-05-22** | Apache-2.0 | 1,997 |
| `1jehuang/jcode` | 22,055 | 2026-11-26 | MIT | 1,057 |

Two facts worth acting on: Aider's last push is six months old (stalled, so "Aider owns repo maps" is a past-tense claim), and Codex carries 28,671 open issues — maturity does not mean polished.

**Correction (same day, re-fetched).** `sst/opencode` now resolves to `anomalyco/opencode` (GitHub API redirect; the old path is a redirect, not a dead repo). Cite the current owner, not `sst`.

## 2. Primary-source engineering guidance

**Anthropic, "Writing effective tools for agents" (2025-09-11).** Documented principles, in their order: choose the right tools to implement **and not to implement**; namespace tools; return meaningful context; optimize responses for token efficiency; prompt-engineer tool descriptions; build an eval to measure tool quality.

→ Consequence for us: tool *count* is not the goal; tool *description and response shape* are. Four well-described tools beat forty vague ones. Do not add MCP servers to beta to look bigger.

**Anthropic, "Effective context engineering for AI agents" (2025-09-29).** Context is a finite budget; the engineering problem is what configuration of tokens produces the desired behaviour.

→ Consequence: our 96 KB cap is a crude but correct instinct; the next real gain is not a bigger window but better selection and compaction.

**Anthropic, "Demystifying evals for AI agents" (2026-01-09).** "Without them, it's easy to get stuck in reactive loops — catching issues only in production, where fixing one failure creates others."

→ Consequence: our missing measured eval is the single largest credibility gap, ahead of any feature.

**Simon Willison, "Three LLM inflection points in twelve months" (2026-11-24).** On Claude Opus 4.5: "the first model I had used with Claude Code where the default result was generally the right thing… I hadn't been using Claude Code as a daily driver because it didn't feel reliable enough."

→ Consequence: adoption followed **model reliability**, not harness features. A harness cannot out-feature that; it can only be honest about what it verified and cheap to switch to.

## 3. User complaints with real quotes (HN, fetched 2026-11-26)

- "frustrated with Claude Code and Cursor producing **plausible-but-wrong changes** with no easy way to annotate and push back, without making a full PR" — crit.md author, HN 47746165, 2026-04-13.
- "The more I use claude code, the more frustrated I get with this aspect. I'm not sure that a generic text-based LLM can properly **maintain clear mental models**." — HN 44901287, 2025-08-14.
- "frustrated with Claude Code and their **tight session limits**" — HN 47855687, 2026-04-21.
- "Claude Code: 32K issues, 49% bot-closed" — HN 47374795, 2026-03-14.
- Review burden: "reviewing that code… _others_ will deal with AI slop during code review" — HN 48045996, 2026-05-07; "most of the senior time is being consumed… slogging through AI slop laden code reviews" — HN 46128357, 2025-12-02.
- Cost visibility: "What AI coding costs you" — HN 47196535, 2026-02-28.
- **Stops early and calls it done:** "Claude literally refuses to finish tasks in auto mode and just _keeps saying, now is a good stopping point_, when it's 1% done (and doing the EXACT OPPOSITE of what I tell it). Codex is barely better" — HN 48239986, 2026-05-22.
- **Claims a test it never ran:** "it said it tested the change visually, but it did not even try … it keeps forgetting the changes it did itself; no context compaction was used … it ignores all of my AGENTS.md" — HN 49881469, 2026-09-28.
- **Compaction loses the task:** "Codex's compaction is very good, fwiw, but it happens so frequently that even a model as powerful as Astra sometimes _loses the plot_ on long-running tasks" — HN 49805972, 2026-09-22. And: "the level of detail you lose across compaction is wildly too much for most things that I do" — HN 48975105, 2026-07-20.
- **Context window is not the real limit:** "all of the models (in any provider) lose the thread well before their window is full" — HN 47702323, 2026-04-09.

### What these four map to in our code

| Complaint | Our answer today | Status |
|---|---|---|
| Stops early, calls it done | false-success gate rejects a final with no passing run (`agent_loop.rs`) | HAVE, exercised in the live run (agent was told it could not test) |
| Claims a test it never ran | `completion_allowed` reads only trusted evidence; review/security are advisory | HAVE |
| Ignores `AGENTS.md` / project rules | `DOCODE.md` is packed as untrusted context, not policy — we do **not** enforce it | **GAP**: same failure mode, smaller claim |
| Compaction loses the plot | no compaction and no resume at all; 96 KB cap ends the run | **GAP** (honest: we fail earlier, we do not fail quietly) |

## 4. What this changes in our plan

| Decision | Status | Evidence |
|---|---|---|
| Beta stays at 4 tools; no MCP, skills, hooks, plugins | **ACCEPTED** | Anthropic: choose tools not to implement; tool quality beats count |
| The next engineering investment is the measured eval, not features | **ACCEPTED** | Anthropic evals 2026-01-09; we have zero numbers |
| Keep the evidence gate and the "UNVERIFIED" stamp as the product's spine | **ACCEPTED** | plausible-but-wrong changes is the #1 quoted complaint |
| Do not build a TUI/diff-review UI now | **ACCEPTED** | review burden is real, but CodeRabbit/GitHub own that surface; our job is a small honest diff + plain summary |
| Do not compete on model quality; stay model-agnostic | **ACCEPTED** | Willison: model reliability drove adoption |
| Do not resurrect Aider-style graph repo maps as a beta item | **ACCEPTED** | Aider last push 2026-05-22; the idea is not proven current |
| Subagents / parallel swarms stay out | **ACCEPTED** | no measured coding payoff; frozen founder rule |
| `DOCODE.md` stays context, not an enforced rule engine | **ACCEPTED (beta)** | the quoted failure is real, but enforcement needs a rule grammar and its own eval; a half-enforced rulebook is worse than an honest one |
| Compaction / resume does not enter beta | **ACCEPTED (beta)** | evidence says compaction loses detail (HN 48975105, 49805972); designing a lossless resume without an eval is guessing. The 96 KB cap fails loudly instead |

## 5. What is still unknown

- No hands-on comparison with any competitor binary was performed, so no "better than X" claim is allowed.
- Reddit/X evidence is missing; community sentiment here is HN-only.
- No benchmark exists for Do Code; the single live run in `BETA_STATE_2026-11-26.md` is n=1 on one file.
- Karpathy's coding-agent views are **not** cited here. His blog feed (fetched 2026-11-26) shows the latest post `HackerTube`, 2026-10-31, which is not about coding agents; his blog index page renders empty to a text fetch. The earlier line in this file saying the latest post was `microgpt` (2026-02-12) was wrong and is corrected here. No Karpathy quote appears anywhere in this repo without a fetched source, and none was fetched today.
- Installer, `--json` and the 30-task eval runner do not exist yet (`docs/evals/README.md` is a design; no `install*.ps1` in the tree).
