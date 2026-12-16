# Developing Mime

For people who want to change the code or run the tests. To *use* Mime, see the
[README](../README.md). How it works inside: [ARCHITECTURE.md](ARCHITECTURE.md).

## What you need

- Windows 10 or 11, and [Rust](https://rustup.rs). `rustup component add clippy rustfmt`
  installs the two checkers.
- For the tests: Python 3.13 or newer. `mime.exe` itself needs neither.

```powershell
git clone https://github.com/ethereal3373/mime
cd mime
cargo build --release --manifest-path rust/Cargo.toml
python -m venv .venv
.venv\Scripts\python.exe -m pip install -r tests/requirements.txt
rust\target\release\mime.exe check
```

## Layout

| Where | What |
|---|---|
| `rust/src/` | `mime.exe`. The table at the top of [main.rs](../rust/src/main.rs) says what each file does |
| `rust/examples/` | small programs that the tests use as targets |
| `tests/` | the tests from outside; what they share is in `tests/support/`, answers written down in `tests/expected/` |
| `tools/` | running tests, measuring, releasing |
| `skills/`, `hooks/`, `bin/`, `.claude-plugin/` | the Claude Code plugin |
| `docs/` | [the diary](STEP_LOG.md), [the security review](security-review.md), [old plans](history/README.md) |

## Before a change goes in

GitHub runs all of this on every push ([checks.yml](../.github/workflows/checks.yml)). To know it
before:

```powershell
cargo fmt --manifest-path rust/Cargo.toml
cargo clippy --all-targets --all-features --manifest-path rust/Cargo.toml -- -D warnings
cargo test --release --manifest-path rust/Cargo.toml
```

## The tests

**Rust's own** (`cargo test`) check single parts. **The ones in `tests/`** treat `mime.exe` as a
finished program: they start it like Claude Code does, use real windows, and look from outside at
what happened. Nothing in them uses Mime's own code, so a mistake in Mime can't hide itself.

Only one Mime can act at a time: close Claude Code first, or turn the plugin off.

**While you work**, without seeing or hearing anything, on an invisible desktop:

```powershell
.venv\Scripts\python.exe tools\hidden_test.py test_actions test_allow_rules
```

**On the real screen**, for what only shows there (Notepad, Word and Excel, your front window
and mouse). Keep your hands off mouse and keyboard meanwhile:

```powershell
.venv\Scripts\python.exe tools\test_windows.py open
.venv\Scripts\python.exe tools\run_all_tests.py --part real-screen --note "why this run"
.venv\Scripts\python.exe tools\test_windows.py close
```

`--part unseen` runs all the others. Both write a report to [test-results/](test-results/README.md), with the names
of the checks and OK or FAIL, never what was in a window. Some tests need more, and say so if it is
missing: `MIME_TEST_GODOT` (the path of Godot's `.exe`), `MIME_TEST_CLAUDE` (of `claude.exe`).

**Answers written down:** `tests/expected/` holds what Mime answers to many questions. If one changes, the
test fails. If you meant it, run the test with `--accept`, and read what git shows as changed.

**Trying to break it:** `test_nonsense` sends thousands of damaged messages, closes windows in the middle of an action and
freezes programs. With `--long` it also works for half an hour without a break and checks that nothing grows. Inside,
[nonsense.rs](../rust/src/nonsense.rs) throws random input at everything that reads something from outside. If you add such a
thing, add it there.

**What Mime costs while it waits:** `.venv\Scripts\python.exe tools\measure.py 60`.

## The Done test (the project's goal)

Claude Code fills in and saves `scratch\test.txt` in Notepad on the agent
screen, using only the Mime tools, while you type in a checker
window. The checker proves nothing of yours was lost or disturbed. It counts
key presses but never records them.

```powershell
.venv\Scripts\python.exe tools\done_test.py --run final
```

Type with the keyboard only until Claude Code says it is done, then press
Ctrl+Enter. It passed on 2026-12-06 (Python version: 193 of 193 key presses
arrived) and on 2026-12-11 (1.0.0, installed from the release: 91 of 91), with
no fake input and the cursor and front window untouched. Details are in the
[step log](STEP_LOG.md).

Open Notepad yourself, a while before the test. Windows sends a "now in front"
notice the first time a program it has just started is activated in the
background, even though the front doesn't change. The checker counts only real
changes, and lists such notices separately.

## Releasing

Users install a **tagged release**, not the newest commit on `main`: the
marketplace (`.claude-plugin/marketplace.json`) points to a tag. So a commit
on `main` reaches nobody until it is released.

From 1.0.0 on, users get `mime.exe` attached to the release, not from the
repository. The plugin starts it through `bin\mime.cmd`, which downloads it
once into `%LOCALAPPDATA%\mime\bin` and checks its SHA-256 fingerprint
before **every** start; INSTALL.md checks the same before the setup check.
That fingerprint is written into both files, so the file attached to the
release must be exactly the one that was fingerprinted. To release X.Y.Z:

1. Run all tests (`tools\run_all_tests.py`) and commit the report.
2. `python tools\release.py X.Y.Z`. It writes the version into
   `rust/Cargo.toml`, `plugin.json` and `marketplace.json` (the tag),
   builds `mime.exe`, and writes its version and fingerprint into
   `bin\mime.cmd` and INSTALL.md.
3. Commit, tag and push, then create the GitHub release with **that**
   `mime.exe` attached. The tool prints the commands.

Never rebuild between steps 2 and 3: a new build has a different
fingerprint, and every launcher would refuse it.
`tests\test_launcher.py` tests the launcher with a pretend release on this PC.

Claude Code updates an installed plugin only when its version changes.

## Project rules

- No real mouse or keyboard input, ever. If something can't be done in the
  background, it is a "not possible in the background" error, never a
  fallback.
- Never move the user's cursor or take the focus. The guard proves this for
  every action.
- Only windows the user allowed. A stop hotkey.
- No AI inside the tool: it only exposes actions.
- Idle: about 0 % CPU and little memory, measured at every stage.
- Never commit secrets, screenshots of the desktop, or logs with window
  contents.
