# Quickstart - five minutes to a reviewed patch

Assumes `docode` is on PATH (`docs/INSTALL.md`).

## 1. Point it at your project

```
cd C:\path\to\your\repo
docode init
```

Creates `docode.config.toml` (provider + model) and `DOCODE.md` (project notes the agent reads as
untrusted context).

## 2. Set the model key

The key is read from the environment variable named in `docode.config.toml`
(`model.api_key_env`). `docode doctor` prints the exact name.

```
$env:DOCODE_MODEL_API_KEY = "<your key>"
docode doctor
```

`doctor` must show `PASS  Provider key`. Everything except live model calls works without it.

## 3. Check the machine

```
docode doctor
```

Read every line. `WARN` is information, not failure. The line that matters most:

```
WARN  Sandbox: ... NOT qualified ... no untrusted command execution is available
```

On a build you compiled yourself this is expected. It means the agent cannot run your tests, so
every patch it proposes will be labelled `UNVERIFIED`. See `docs/KNOWN_LIMITS.md`.

## 4. Start a session

```
docode session --live --approve-context-sharing
```

Both flags are consent gates. Without them the session starts and sends nothing.

```
docode> add input validation to src/handlers/upload.rs and keep the existing tests passing
```

What happens:

1. the agent reads files and may search the repo;
2. it prints a diff, prefixed `PATCH PROPOSAL` and labelled `UNVERIFIED` when no test ran;
3. it asks `apply this patch? [y/N]`;
4. only `y` writes, and it prints a checkpoint id plus the exact `docode undo ...` command.

`/help` lists the commands, `/quit` leaves.

## 5. Undo if you do not like it

```
docode undo <mission-id> <checkpoint-id> --approve
```

Restores the previous content byte-for-byte.

## 6. One-shot instead of a session

```
docode agent "fix the failing test in src/lexer.rs" --live --approve-context-sharing
docode agent "..." --live --approve-context-sharing --json
```

`--json` prints one machine-readable object.

## 7. When it refuses to say done

`docode complete <mission-id>` exits 0 only when a trusted command actually ran and passed. On an
unqualified build it refuses, and that is correct: a model saying "done" is not evidence.

## Reading the labels

| Label | Meaning |
|---|---|
| `UNVERIFIED` | a patch exists, nothing was executed |
| `VERIFIED` | a real command ran, exited 0, and the receipt verifies |
| `FAILED` | a command ran and failed; the output is attached |

Never trust a summary over the receipt. `docode evidence <mission-id>` prints what was actually
recorded.
