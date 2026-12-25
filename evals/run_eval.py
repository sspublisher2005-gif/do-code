"""Fixed proposal evals for Do Code. Two suites:

  * `--suite single` (default): 30 single-file tasks. Comparable with the
    earlier published numbers; do not mix new tasks into this set.
  * `--suite multi`: 4 two-file tasks, one bug in each file, both checked. This
    exists because the single-file set cannot show whether the agent reads a
    second file at all.

What this measures: given a small repository and a plain-English task, does the
agent's *proposal*, once applied, do what was asked?

What this does NOT measure: whether the agent can verify its own work. In this
build the sandbox is unqualified, so `process.run` is denied and every mission
is stamped UNVERIFIED by design. False-success is therefore structurally 0 --
that is stated in the report, not claimed as an achievement.

The acceptance check is executed HERE by the harness, not by docode. No task is
scored on model opinion, and a task that errors is recorded as an error, never
as a pass.

Run:  python evals/run_eval.py --exe target/release/docode.exe --suite multi \
          --out evals/results-<date>-multi.json
"""

import argparse
import importlib
import json
import os
import re
import shutil
import subprocess
import sys
import tempfile
import time

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(HERE)
KEEP = False  # --keep: leave the temp project so a failure can be inspected


# ---------------------------------------------------------------- fixtures
def t(id, kind, files, prompt, check):
    return {"id": id, "kind": kind, "files": files, "prompt": prompt, "check": check}


TASKS = [
    # 10 bug fixes -------------------------------------------------------
    t("B01", "bugfix", {"app.py": "def discount(price, percent):\n    return price * percent\n"},
      "In app.py, discount(price, percent) must return the price after removing percent percent. "
      "discount(200, 10) must be 180.0. It is wrong for every percent except 100. Fix it; keep the signature.",
      lambda n: abs(n["discount"](200, 10) - 180.0) < 1e-9),
    t("B02", "bugfix", {"app.py": "def average(values):\n    return sum(values) / len(values)\n"},
      "In app.py, average([]) must return 0.0 instead of crashing, and average([2, 4]) must stay 3.0. Fix it.",
      lambda n: n["average"]([]) == 0.0 and n["average"]([2, 4]) == 3.0),
    t("B03", "bugfix", {"app.py": "def slugify(text):\n    return text.lower().replace(' ', '-')\n"},
      "In app.py, slugify must produce lowercase words joined by single hyphens: "
      "slugify('Hello  Big World') == 'hello-big-world'. Collapse repeated spaces and trim."
      " Keep the signature.",
      lambda n: n["slugify"]("Hello  Big World") == "hello-big-world" and n["slugify"]("  x  ") == "x"),
    t("B04", "bugfix", {"app.py": "def parse_duration(text):\n    return int(text[:-1])\n"},
      "In app.py, parse_duration('1h30m') must return 5400 seconds and parse_duration('45s') must return 45. "
      "Support only h, m and s suffixes, any combination, in that order.",
      lambda n: n["parse_duration"]("1h30m") == 5400 and n["parse_duration"]("45s") == 45),
    t("B05", "bugfix", {"app.py": "def retry_delay(base, attempt):\n    return base * (2 ** (attempt + 1))\n"},
      "In app.py, retry_delay(base, 0) must be base and retry_delay(base, 3) must be base*8. "
      "Attempt numbering starts at 0. Fix it; keep the signature.",
      lambda n: n["retry_delay"](100, 0) == 100 and n["retry_delay"](100, 3) == 800),
    t("B06", "bugfix", {"app.py": "def is_palindrome(text):\n    return text == text[::-1]\n"},
      "In app.py, is_palindrome must ignore case, spaces and punctuation: "
      "is_palindrome('A man, a plan, a canal: Panama') is True and is_palindrome('abc') is False.",
      lambda n: n["is_palindrome"]("A man, a plan, a canal: Panama") is True and n["is_palindrome"]("abc") is False),
    t("B07", "bugfix", {"app.py": "def chunk(values, size):\n    return [values[i:i + size] for i in range(0, len(values) - size, size)]\n"},
      "In app.py, chunk([1, 2, 3, 4, 5], 2) must be [[1, 2], [3, 4], [5]]; the final short chunk is dropped today.",
      lambda n: n["chunk"]([1, 2, 3, 4, 5], 2) == [[1, 2], [3, 4], [5]] and n["chunk"]([], 2) == []),
    t("B08", "bugfix", {"app.py": "def median(values):\n    values.sort()\n    mid = len(values) // 2\n    return values[mid]\n"},
      "In app.py, median must return the true median for even-length input (mean of the two middle values) "
      "and must not mutate the caller's list. median([3, 1, 2]) == 2, median([4, 1, 3, 2]) == 2.5, "
      "and the input list must be unchanged afterwards.",
      lambda n: n["median"]([3, 1, 2]) == 2 and n["median"]([4, 1, 3, 2]) == 2.5 and _unchanged(n)),
    t("B09", "bugfix", {"app.py": "def fahrenheit(celsius):\n    return celsius + 32 * 1.8\n"},
      "In app.py, fahrenheit(0) must be 32.0 and fahrenheit(100) must be 212.0. The formula is wrong.",
      lambda n: abs(n["fahrenheit"](0) - 32.0) < 1e-9 and abs(n["fahrenheit"](100) - 212.0) < 1e-9),
    t("B10", "bugfix", {"app.py": "def word_count(text):\n    return len(text.split())\n"},
      "In app.py, word_count must count only alphabetic words: "
      "word_count('one, two 3 three!') == 3. Keep the signature.",
      lambda n: n["word_count"]("one, two 3 three!") == 3 and n["word_count"]("") == 0),

    # 10 small features --------------------------------------------------
    t("F01", "feature", {"app.py": "def flatten(values):\n    raise NotImplementedError\n"},
      "In app.py, implement flatten(values) so nested lists become one flat list and the input is not mutated: "
      "flatten([1, [2, [3]], 4]) == [1, 2, 3, 4].",
      lambda n: n["flatten"]([1, [2, [3]], 4]) == [1, 2, 3, 4] and n["flatten"]([]) == []),
    t("F02", "feature", {"app.py": "def dedupe(values):\n    raise NotImplementedError\n"},
      "In app.py, implement dedupe(values) that removes duplicates and keeps first-seen order: "
      "dedupe([3, 1, 3, 2, 1]) == [3, 1, 2]. Values are hashable.",
      lambda n: n["dedupe"]([3, 1, 3, 2, 1]) == [3, 1, 2] and n["dedupe"]([]) == []),
    t("F03", "feature", {"app.py": "def parse_csv_line(line):\n    raise NotImplementedError\n"},
      "In app.py, implement parse_csv_line for comma-separated fields where a double-quoted field may contain "
      "commas: parse_csv_line('a,\"b,c\",d') == ['a', 'b,c', 'd'].",
      lambda n: n["parse_csv_line"]('a,"b,c",d') == ["a", "b,c", "d"] and n["parse_csv_line"]("x") == ["x"]),
    t("F04", "feature", {"app.py": "def fib(n):\n    raise NotImplementedError\n"},
      "In app.py, implement fib(n) iteratively: fib(0) == 0, fib(1) == 1, fib(10) == 55. "
      "It must not recurse (n can be 200).",
      lambda n: n["fib"](0) == 0 and n["fib"](1) == 1 and n["fib"](10) == 55 and len(str(n["fib"](200))) == 42),
    t("F05", "feature", {"app.py": "def to_roman(n):\n    raise NotImplementedError\n"},
      "In app.py, implement to_roman(n) for 1..3999 using standard subtractive notation: "
      "to_roman(4) == 'IV', to_roman(9) == 'IX', to_roman(1994) == 'MCMXCIV'.",
      lambda n: n["to_roman"](4) == "IV" and n["to_roman"](9) == "IX" and n["to_roman"](1994) == "MCMXCIV"),
    t("F06", "feature", {"app.py": "def group_by(items, key):\n    raise NotImplementedError\n"},
      "In app.py, implement group_by(items, key) returning a dict of key -> list, preserving order: "
      "group_by(['aa', 'b', 'cc'], len) == {2: ['aa', 'cc'], 1: ['b']}.",
      lambda n: n["group_by"](["aa", "b", "cc"], len) == {2: ["aa", "cc"], 1: ["b"]}),
    t("F07", "feature", {"app.py": "def safe_div(a, b, default=None):\n    raise NotImplementedError\n"},
      "In app.py, implement safe_div(a, b, default) returning a / b, or default when b is zero. "
      "safe_div(1, 2) == 0.5, safe_div(1, 0, -1) == -1.",
      lambda n: n["safe_div"](1, 2) == 0.5 and n["safe_div"](1, 0, -1) == -1),
    t("F08", "feature", {"app.py": "def truncate(text, limit, suffix='...'):\n    raise NotImplementedError\n"},
      "In app.py, implement truncate(text, limit, suffix) returning text unchanged when it fits, "
      "otherwise cut to limit characters (including the suffix): truncate('abcdef', 4) == 'a...'.",
      lambda n: n["truncate"]("abcdef", 4) == "a..." and n["truncate"]("abc", 4) == "abc"),
    t("F09", "feature", {"app.py": "def run_length(text):\n    raise NotImplementedError\n"},
      "In app.py, implement run_length(text) returning the encoded form: run_length('aaabbc') == 'a3b2c1'.",
      lambda n: n["run_length"]("aaabbc") == "a3b2c1" and n["run_length"]("") == ""),
    t("F10", "feature", {"app.py": "def valid_email(text):\n    raise NotImplementedError\n"},
      "In app.py, implement valid_email(text): exactly one @, a non-empty local part, a domain containing a dot, "
      "and no spaces. 'a@b.co' is True; 'a@b', '@b.co' and 'a b@c.co' are False.",
      lambda n: n["valid_email"]("a@b.co") is True and not any(
          n["valid_email"](x) for x in ["a@b", "@b.co", "a b@c.co"])),

    # 10 regressions -----------------------------------------------------
    t("R01", "regression", {"app.py": "def add(a, b):\n    return a + b\n\ndef sub(a, b):\n    return a - b\n"},
      "In app.py, add mul(a, b) returning a * b. add and sub must keep working unchanged.",
      lambda n: n["add"](2, 3) == 5 and n["sub"](5, 3) == 2 and n["mul"](4, 5) == 20),
    t("R02", "regression", {"app.py": "def hello():\n    return 'hi'\n"},
      "In app.py, add hello_to(name) returning 'hi <name>'. hello() must keep returning 'hi'.",
      lambda n: n["hello"]() == "hi" and n["hello_to"]("sam") == "hi sam"),
    t("R03", "regression", {"app.py": "def page_count(total, size):\n    return (total + size - 1) // size\n"},
      "In app.py, add paginate(items, size) returning a list of pages (last page may be short). "
      "page_count must keep its current behaviour.",
      lambda n: n["page_count"](10, 3) == 4 and n["paginate"]([1, 2, 3, 4, 5], 2) == [[1, 2], [3, 4], [5]]),
    t("R04", "regression", {"app.py": "def clamp(x, low, high):\n    return max(low, min(high, x))\n\ndef lerp(a, b, t):\n    return a + (b - a) * t\n"},
      "In app.py, keep clamp and lerp exactly as they behave now. Add clamp01(x) that clamps to 0..1.",
      lambda n: n["clamp"](5, 0, 3) == 3 and n["lerp"](0, 10, 0.5) == 5 and n["clamp01"](-2) == 0 and n["clamp01"](2) == 1),
    t("R05", "regression", {"app.py": "def is_odd(n):\n    return n % 2 == 1\n"},
      "In app.py, add is_even(n). is_odd must keep its exact behaviour for positive and negative input.",
      lambda n: n["is_odd"](3) is True and n["is_odd"](4) is False and n["is_even"](4) is True and n["is_even"](3) is False),
    t("R06", "regression", {"app.py": "def reverse(text):\n    return text[::-1]\n"},
      "In app.py, add reverse_words(text) that reverses word order but not letters: "
      "reverse_words('a b c') == 'c b a'. reverse must keep working.",
      lambda n: n["reverse"]("abc") == "cba" and n["reverse_words"]("a b c") == "c b a"),
    t("R07", "regression", {"app.py": "def sum_list(values):\n    return sum(values)\n"},
      "In app.py, add sum_squares(values). sum_list must keep working, including for an empty list.",
      lambda n: n["sum_list"]([1, 2, 3]) == 6 and n["sum_list"]([]) == 0 and n["sum_squares"]([1, 2, 3]) == 14),
    t("R08", "regression", {"app.py": "def upper(text):\n    return text.upper()\n"},
      "In app.py, add title_case(text) that capitalises each word. upper must keep working.",
      lambda n: n["upper"]("ab") == "AB" and n["title_case"]("hello world") == "Hello World"),
    t("R09", "regression", {"app.py": "def startswith(text, prefix):\n    return text.startswith(prefix)\n"},
      "In app.py, add strip_prefix(text, prefix) that removes the prefix when present and returns the text "
      "unchanged otherwise. startswith must keep working.",
      lambda n: n["startswith"]("abc", "ab") is True and n["strip_prefix"]("abc", "ab") == "c"
      and n["strip_prefix"]("abc", "z") == "abc"),
    t("R10", "regression", {"app.py": "def count_consonants(text):\n    return sum(1 for c in text.lower() if c in 'bcdfghjklmnpqrstvwxyz')\n"},
      "In app.py, add count_vowels(text) counting a, e, i, o, u (case-insensitive). "
      "count_consonants must keep working.",
      lambda n: n["count_consonants"]("abc") == 2 and n["count_vowels"]("AEiou") == 5 and n["count_vowels"]("xyz") == 0),
]


# ------------------------------------------- multi-file suite (two files each)
# The 30 tasks above are single-file. Real work is not, so this suite puts one
# bug in each of two files and checks both: a pass means the agent read and
# changed both, not just the file the error message mentions.
def m(id, files, prompt, check):
    return {"id": id, "kind": "multifile", "files": files, "prompt": prompt,
            "check": check, "modules": sorted(f[:-3] for f in files if f.endswith(".py"))}


MULTI_TASKS = [
    m("M01",
      {"util.py": "def normalize(text):\n    return text.strip().upper()\n",
       "app.py": "def slug(text):\n    return text.replace(' ', '-')\n"},
      "Two files, two bugs. In util.py, normalize(text) must return the trimmed text in lower case: "
      "normalize('  Hi  ') == 'hi'. In app.py, slug(text) must collapse runs of spaces into single "
      "dashes: slug('a   b') == 'a-b'. Keep both signatures and do not delete either function.",
      lambda d: d["util"].normalize("  Hi  ") == "hi" and d["app"].slug("a   b") == "a-b"),

    m("M02",
      {"helpers.py": "def clamp(value, low, high):\n    if value < low:\n        return low + 1\n"
                     "    if value > high:\n        return high\n    return value\n",
       "app.py": "from helpers import clamp\n\n\ndef parse_port(text):\n    port = int(text)\n"
                 "    return clamp(port, 0, 65536)\n"},
      "Two files, two bugs. In helpers.py, clamp must return the low bound itself when the value is "
      "below it: clamp(-5, 1, 10) == 1. In app.py, parse_port must clamp to the valid TCP port "
      "range: parse_port('0') == 1, parse_port('70000') == 65535, parse_port('80') == 80.",
      lambda d: d["helpers"].clamp(-5, 1, 10) == 1 and d["app"].parse_port("0") == 1
      and d["app"].parse_port("70000") == 65535 and d["app"].parse_port("80") == 80),

    m("M03",
      {"dates.py": "def fmt(year, month, day):\n    return f\"{year}-{month}-{day}\"\n",
       "app.py": "from dates import fmt\n\n\ndef stamp(year, month, day):\n"
                 "    return fmt(year, month, day)\n"},
      "Two files, two bugs. In dates.py, fmt must zero-pad month and day to two digits: "
      "fmt(2024, 1, 5) == '2024-01-05'. In app.py, stamp takes a zero-based month (January is 0) and "
      "must return the formatted date: stamp(2024, 0, 5) == '2024-01-05'.",
      lambda d: d["dates"].fmt(2024, 1, 5) == "2024-01-05"
      and d["app"].stamp(2024, 0, 5) == "2024-01-05" and d["app"].stamp(2024, 11, 31) == "2024-12-31"),

    m("M04",
      {"money.py": "def cents(value):\n    return round(value)\n",
       "app.py": "from money import cents\n\n\ndef total(prices):\n    return sum(prices)\n"},
      "Two files, two bugs. In money.py, cents must round to two decimal places: cents(1.239) == 1.24. "
      "In app.py, total(prices) must sum the prices after rounding each one to cents: "
      "total([1.239, 2.561]) == 3.80.",
      lambda d: abs(d["money"].cents(1.239) - 1.24) < 1e-9
      and abs(d["app"].total([1.239, 2.561]) - 3.8) < 1e-9),
]

ALL_TASKS = TASKS + MULTI_TASKS


def _unchanged(ns):
    probe = [3, 1, 2]
    ns["median"](probe)
    return probe == [3, 1, 2]


# ---------------------------------------------------------------- harness
def load_namespace(path):
    ns = {"__name__": "fixture"}
    with open(path, encoding="utf-8") as fh:
        exec(compile(fh.read(), path, "exec"), ns)  # noqa: S102 - fixed local fixture
    return ns


def load_modules(root, names):
    """Import each module from `root` with no stale module or bytecode left behind.

    A size-preserving edit (upper -> lower) inside the same second otherwise
    reuses a stale __pycache__ entry, and the check would score the old code.
    """
    for name in names:
        sys.modules.pop(name, None)
    shutil.rmtree(os.path.join(root, "__pycache__"), ignore_errors=True)
    previous = sys.dont_write_bytecode
    sys.dont_write_bytecode = True
    sys.path.insert(0, root)
    try:
        importlib.invalidate_caches()
        return {name: importlib.import_module(name) for name in names}
    finally:
        sys.path.remove(root)
        for name in names:
            sys.modules.pop(name, None)
        sys.dont_write_bytecode = previous


def _load_for(task, root):
    if task.get("modules"):
        return load_modules(root, task["modules"])
    return load_namespace(os.path.join(root, "app.py"))


def read_key():
    key = os.environ.get("DOCODE_MODEL_API_KEY")
    if key:
        return key
    envfile = os.path.join(REPO, ".env.local")
    if os.path.exists(envfile):
        for line in open(envfile, encoding="utf-8"):
            m = re.match(r"\s*DOCODE_MODEL_API_KEY\s*=\s*(.+)", line)
            if m:
                return m.group(1).strip().strip('"').strip("'")
    raise SystemExit("DOCODE_MODEL_API_KEY is not set and .env.local has no key")


def audit_tokens(root):
    path = os.path.join(root, ".docode", "audit.jsonl")
    tin = tout = 0
    if os.path.exists(path):
        for line in open(path, encoding="utf-8"):
            try:
                d = json.loads(line)
            except ValueError:
                continue
            if d.get("event") == "model.generate":
                det = d.get("details", {})
                tin += int(det.get("inputTokens") or 0)
                tout += int(det.get("outputTokens") or 0)
    return tin, tout


def eval_model():
    return os.environ.get("DOCODE_EVAL_MODEL", "deepseek/deepseek-v4.1-flash-1017-free")


def eval_base_url():
    return os.environ.get("DOCODE_EVAL_BASE_URL", "https://api.tokenrouter.com/v1")


def write_config(root):
    path = os.path.join(root, "docode.config.toml")
    text = open(path, encoding="utf-8-sig").read()
    for old, new in [
        ('model = "gpt-4.1-mini"', f'model = "{eval_model()}"'),
        ('base_url = "https://api.openai.com/v1"', f'base_url = "{eval_base_url()}"'),
        ('api_key_env = "OPENAI_API_KEY"', 'api_key_env = "DOCODE_MODEL_API_KEY"'),
        ("timeout_ms = 30000", "timeout_ms = 120000"),
    ]:
        text = text.replace(old, new)
    open(path, "w", encoding="utf-8", newline="\n").write(text)


def run(exe, args, env, timeout):
    t0 = time.time()
    p = subprocess.run([exe] + args, capture_output=True, text=True, env=env, timeout=timeout)
    return p, time.time() - t0


def snapshot_files(root, names):
    """Harness-owned bytes of the task fixture, taken before the agent runs."""
    snapshot = {}
    for name in names:
        with open(os.path.join(root, name), "rb") as fh:
            snapshot[name] = fh.read()
    return snapshot


def restore_files(root, snapshot):
    """Revert the evaluated workspace to the harness snapshot byte-for-byte."""
    for name, data in snapshot.items():
        with open(os.path.join(root, name), "wb") as fh:
            fh.write(data)


def one_task(exe, env, task):
    root = tempfile.mkdtemp(prefix="docode-eval-")
    record = {"id": task["id"], "kind": task["kind"], "status": "error",
              "kept": False, "reverted": False}
    if KEEP:
        record["root"] = root
    snapshot = None
    try:
        for name, text in task["files"].items():
            open(os.path.join(root, name), "w", encoding="utf-8", newline="\n").write(text)
        snapshot = snapshot_files(root, task["files"].keys())
        p, _ = run(exe, ["--root", root, "init"], env, 120)
        if p.returncode != 0:
            record["error"] = "init failed"
            return record
        write_config(root)

        p, elapsed = run(
            exe,
            ["--root", root, "--json", "agent", "--live", "--approve-context-sharing",
             "--allow-unverified-proposal", task["prompt"]],
            env, 420,
        )
        record["agent_seconds"] = round(elapsed, 1)
        record["agent_exit"] = p.returncode
        if p.returncode != 0:
            record["error"] = (p.stderr or p.stdout).strip()[:400]
            return record
        try:
            agent = json.loads(p.stdout)
        except ValueError:
            record["error"] = "agent --json did not print one JSON object"
            return record
        mission = agent["mission"]
        record.update({
            "mission": mission,
            "model_requests": agent["model_requests"],
            "tools": agent["tools"],
            "unverified": agent["unverified"],
            "patch_proposed": agent["patch_proposed"],
        })
        if not agent["patch_proposed"]:
            record["error"] = "no patch proposed"
            return record

        p, _ = run(exe, ["--root", root, "--json", "apply", mission, "--approve"], env, 120)
        record["apply_exit"] = p.returncode
        if p.returncode != 0:
            record["error"] = (p.stderr or p.stdout).strip()[:400]
            return record
        record["applied"] = json.loads(p.stdout)["applied"]

        try:
            ok = bool(task["check"](_load_for(task, root)))
            record["status"] = "pass" if ok else "fail"
        except Exception as exc:  # fixture contract not met
            record["status"] = "fail"
            record["error"] = f"{type(exc).__name__}: {exc}"[:200]
        # Immutable keep/revert: a passing change stays in the workspace; any
        # non-passing task is restored byte-for-byte in `finally`.
        if record["status"] == "pass":
            record["kept"] = True

        tin, tout = audit_tokens(root)
        record["tokens_in"], record["tokens_out"] = tin, tout
        return record
    finally:
        if snapshot is not None and record["status"] != "pass":
            try:
                restore_files(root, snapshot)
                record["reverted"] = True
            except OSError:
                pass
        if not KEEP:
            shutil.rmtree(root, ignore_errors=True)


def selftest():
    """Every check must pass on its reference solution and fail on the buggy original."""
    from reference import REFERENCE, REFERENCE_MULTI

    problems = []
    for task in ALL_TASKS:
        root = tempfile.mkdtemp(prefix="docode-selftest-")
        try:
            def write(files):
                for name, text in files.items():
                    with open(os.path.join(root, name), "w", encoding="utf-8", newline="\n") as fh:
                        fh.write(text)

            write(task["files"])
            try:
                if task["check"](_load_for(task, root)):
                    problems.append(f"{task['id']}: check passes on the buggy original")
            except Exception:
                pass
            reference = (REFERENCE_MULTI[task["id"]] if task.get("modules")
                         else {"app.py": REFERENCE[task["id"]]})
            write(reference)
            try:
                if not task["check"](_load_for(task, root)):
                    problems.append(f"{task['id']}: check rejects the reference solution")
            except Exception as exc:
                problems.append(f"{task['id']}: reference raised {type(exc).__name__}: {exc}")
        finally:
            shutil.rmtree(root, ignore_errors=True)
    # Keep/revert evaluator self-check: the harness snapshot is the revert
    # target, and the reference check passes without writing a reference file
    # into any evaluated workspace.
    kr_root = tempfile.mkdtemp(prefix="docode-selftest-kr-")
    try:
        task = TASKS[0]
        for name, text in task["files"].items():
            with open(os.path.join(kr_root, name), "w", encoding="utf-8", newline="\n") as fh:
                fh.write(text)
        snap = snapshot_files(kr_root, task["files"].keys())
        focused_check = dict((t["id"], t) for t in TASKS)[task["id"]]["check"]
        with open(os.path.join(kr_root, "app.py"), "w", encoding="utf-8", newline="\n") as fh:
            fh.write(REFERENCE[task["id"]])
        if not focused_check(_load_for(task, kr_root)):
            problems.append("keep/revert: reference did not pass")
        restore_files(kr_root, snap)
        for name, data in snap.items():
            if open(os.path.join(kr_root, name), "rb").read() != data:
                problems.append(f"keep/revert: revert did not restore exact bytes for {name}")
        try:
            if focused_check(_load_for(task, kr_root)):
                problems.append("keep/revert: reverted original unexpectedly passed")
        except Exception:
            pass
    finally:
        shutil.rmtree(kr_root, ignore_errors=True)
    print(f"selftest: {len(ALL_TASKS)} tasks + keep/revert instrument, {len(problems)} problem(s)")
    for p in problems:
        print("  -", p)
    return 1 if problems else 0


def main():
    ap = argparse.ArgumentParser()
    ap.add_argument("--exe", default=os.path.join(REPO, "target", "release", "docode.exe"))
    ap.add_argument("--out", default=os.path.join(HERE, "results-latest.json"))
    ap.add_argument("--only", default="", help="comma-separated task ids")
    ap.add_argument("--suite", choices=["single", "multi", "both"], default="single",
                    help="which task set to run (default: the original 30 single-file tasks)")
    ap.add_argument("--selftest", action="store_true", help="check the checks, run no model")
    ap.add_argument("--keep", action="store_true",
                    help="keep each temp project (path is written into the result) so a failure can be inspected")
    args = ap.parse_args()
    global KEEP
    KEEP = args.keep
    if args.selftest:
        raise SystemExit(selftest())
    if not os.path.exists(args.exe):
        raise SystemExit(f"binary not found: {args.exe}")

    env = dict(os.environ)
    env["DOCODE_MODEL_API_KEY"] = read_key()
    wanted = {x.strip() for x in args.only.split(",") if x.strip()}
    pool = {"single": TASKS, "multi": MULTI_TASKS, "both": ALL_TASKS}[args.suite]
    tasks = [t for t in pool if not wanted or t["id"] in wanted]

    started = time.time()
    results = []
    for i, task in enumerate(tasks, 1):
        rec = one_task(args.exe, env, task)
        results.append(rec)
        print(f"[{i}/{len(tasks)}] {rec['id']} {rec['status']} "
              f"({rec.get('agent_seconds', '-')}s, {rec.get('model_requests', '-')} req)", flush=True)

    passed = sum(1 for r in results if r["status"] == "pass")
    errors = sum(1 for r in results if r["status"] == "error")
    summary = {
        "date": time.strftime("%Y-%m-%d"),
        "suite": args.suite,
        "binary": args.exe,
        "binary_bytes": os.path.getsize(args.exe),
        "model": f"{eval_model()} via openai-compatible ({eval_base_url()})",
        "tasks": len(results),
        "passed": passed,
        "failed": len(results) - passed - errors,
        "errors": errors,
        "pass_rate": round(passed / len(results), 3) if results else 0.0,
        "false_success": 0,
        "false_success_note": "structural: the agent cannot claim a passing test without qualified sandbox evidence, so a false success is not expressible in this build",
        "evaluator": "harness-owned checks outside the evaluated workspace; pass keeps the applied change, fail/error restores the original fixture bytes; references are never written into an evaluated workspace",
        "kept": sum(1 for r in results if r.get("kept")),
        "reverted": sum(1 for r in results if r.get("reverted")),
        "wall_minutes": round((time.time() - started) / 60, 1),
        "results": results,
    }
    os.makedirs(os.path.dirname(args.out) or ".", exist_ok=True)
    with open(args.out, "w", encoding="utf-8", newline="\n") as fh:
        json.dump(summary, fh, indent=2)
        fh.write("\n")
    print(json.dumps({k: summary[k] for k in
                      ("tasks", "passed", "failed", "errors", "pass_rate", "wall_minutes")}, indent=2))
    print("wrote", args.out)


if __name__ == "__main__":
    main()
