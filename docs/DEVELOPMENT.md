# Developing Mime

For people who want to change the code or run the tests. To *use* Mime
, see the [README](../README.md).

## Setup from a clone

```powershell
git clone https://github.com/ethereal3373/mime
cd mime
python -m venv .venv
.venv\Scripts\python.exe -m pip install -e .[test]
.venv\Scripts\python.exe tools\make_mcp_json.py
```

`make_mcp_json.py` writes `.mcp.json`, which makes Claude Code start the server
from this folder when you open a session here. It isn't committed, because it
holds paths of your PC. If you also have the plugin installed, both servers
start. Only one acts at a time; the other answers BUSY. So turn one of them
off.

Check the setup:

```powershell
.venv\Scripts\mime.exe check
```

With uv instead of pip: `uv run python -m mime.cli check`. It uses
`uv.lock`. uv installs only the libraries (`[tool.uv] package = false`), and
the code runs from this folder, just as the plugin runs it from its own
folder.

Mime itself needs **no libraries at all**: it speaks MCP with its
own small module, `mime/mcp_stdio.py`. The `test` extra adds the
official MCP library, only for the tests: `tests/test_server.py` talks to the
server with the official client, so the two stay compatible
(`uv run --extra test python -m tests.test_server`).

## Layout

| Path | What it is |
|---|---|
| `mime/server.py` | the MCP server: 8 tools, one leading server at a time |
| `mime/actions.py` | the background actions (window messages, PrintWindow) |
| `mime/guard.py` | proves each action caused no fake input and no focus change |
| `mime/safety.py` | the allow-list and the hotkeys |
| `mime/monitors.py`, `watchdog.py` | moving windows to the agent screen and back, even after a crash |
| `mime/preview.py` | the preview window with the STOP button |
| `mime/check.py`, `cli.py` | `mime check` and the command line |
| `mime/paths.py` | where the config and state files live |
| `rust/src/projects.rs` | only in the Rust version: which folders and programs the user lets the agent start from |
| `rust/src/programs.rs` | `start_program`, `list_programs`, `stop_program` |
| `rust/src/play.rs` | pictures, clicks, keys and the mouse in those programs |
| `rust/src/record.rs` | `record_window`: a short recording as one sheet of pictures (only in the Rust version) |
| `rust/src/wait.rs` | `wait_for_change`: waiting until a window changes or is still (only in the Rust version) |
| `rust/src/hidden.rs` | the invisible desktop those programs run on, and their limits |
| `rust/src/settings.rs` | changing `config.json` safely while Mime runs |
| `rust/src/settings_window.rs`, `pick.rs` | the user's settings window, and what they can choose there |
| `rust/src/handed.rs` | pictures of OpenGL programs, handed over by the program itself ([how](opengl-pictures.md)) |
| `rust/src/history.rs` | what Claude did, for the user: only in memory, without what was typed |
| `rust/src/updates.rs` | is there a newer Mime? Off by default, the only use of the internet |
| `rust/src/shortcuts.rs` | which keys the three shortcuts are, and which ones they can be |
| `rust/src/look.rs` | how both windows look: colours, fonts, buttons, transitions ([redesign-plan.md](redesign-plan.md)) |
| `.claude-plugin/`, `skills/` | the Claude Code plugin, the marketplace and the usage skill |
| `tests/` | tests that drive real windows (see below) |
| `tools/` | measuring, the Done test, the test-report tool |
| `spike/` | the Stage 1 experiments (needs `pip install -e .[spike]`) |

## Tests

They use real windows on your PC, so:
- Open the Notepad test window first: `notepad scratch\test.txt` (create
  `scratch\test.txt` if it doesn't exist).
- Don't touch Notepad or the mouse while they run (about 2 minutes).
- No other Mime server may be running, or its hotkeys get in the way.
- For `test_office_typing`: the Word and Excel test windows
  (`scratch\office-test.docx` and `.xlsx`). `spike\office_test.py` makes
  and opens them. Without Microsoft Office the test is skipped.
- No program may move the mouse by software meanwhile (a remote-control
  app, another session using computer control): the guard counts that as
  fake input and stops the run.

Run them all and write a report:

```powershell
.venv\Scripts\python.exe tools\run_all_tests.py --note "why this run"
```

The report goes to [test-results/](test-results/README.md). It keeps only
check names, OK/FAIL and CPU numbers, never details, because those can
contain window titles. Every full run is committed. Single test:
`.venv\Scripts\python.exe -m tests.test_server`.

When the number of checks changes, refresh the README's test badge, which
is a file in the repository (GitHub's image proxy often times out on
shields.io badges):
`curl.exe -s "https://img.shields.io/badge/tests-<N>_checks_passing-brightgreen" -o docs/assets/tests-badge.svg`.

`.venv\Scripts\python.exe -m tests.test_programs` (programs on the invisible
desktop) can run while you use the PC. It needs only a built `mime.exe`.
The same goes for `tests.test_watch` (the preview; it opens in the corner of your
main screen for a minute), `tests.test_play` (seeing and playing them) and
`tests.test_play_games` (a Godot game and Chrome, if installed; set
`MIME_TEST_GODOT` to Godot's `.exe`), and to `tests.test_opengl` (the helper for
pictures of OpenGL programs).

**Without seeing or hearing anything of them:**
`.venv\Scripts\python.exe tools\hidden_test.py test_watch test_opengl` runs tests on an
invisible desktop, with every window they open. Not for tests that use your own windows or
monitors, and it doesn't replace a run on the real screen before a release.

Also while you use the PC: `tests.test_commands` (the check before Claude's
commands) and `tests.test_claude_code` (the plugin inside the real Claude Code, with
a stand-in for the model: no account needed; set `MIME_TEST_CLAUDE` to `claude.exe`).

Idle CPU and memory of the server: `.venv\Scripts\python.exe tools\measure_server.py --seconds 60`.
Everything at once (start-up, idle use of every process, each action, the
watchdog, the preview), started the way the plugin starts it, with the
Notepad test window open: `.venv\Scripts\python.exe tools\measure_usage.py`.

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

## History

| Stage | What | Summary |
|---|---|---|
| 0 | Research of existing tools | [stage-0-research.md](stage-0-research.md) |
| 1 | What works in the background (Notepad, Explorer, Chromium) | [stage-1-summary.md](stage-1-summary.md) |
| 2 | The MCP server | [stage-2-summary.md](stage-2-summary.md) |
| 3 | The virtual monitor: moving windows there and back | [virtual-display-driver.md](virtual-display-driver.md) |
| 4 | The preview with the agent's cursor and a STOP button | [stage-4-summary.md](stage-4-summary.md) |
| – | The Done test | [STEP_LOG.md](STEP_LOG.md) |
| 5 | Packaging: plugin, install guide, front-page README | [stage-5-summary.md](stage-5-summary.md) (plan: [stage-5-plan.md](stage-5-plan.md)) |

Every step, in plain language: [STEP_LOG.md](STEP_LOG.md).
