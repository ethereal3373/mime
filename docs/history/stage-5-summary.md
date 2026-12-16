# Stage 5 – Summary: packaging, so other people can use it

Done on 2026-12-06. The plan ([stage-5-plan.md](stage-5-plan.md)) was adapted to
two notes: the front page should be the full guide, and a person should be
able to paste the repo link into Claude Code and have it install everything.
Every step in plain language: [STEP_LOG.md](../STEP_LOG.md).

## What someone gets now

1. They paste `https://github.com/ethereal3373/second-screen` into Claude Code
   and say **"install this"**.
2. Claude Code follows [INSTALL.md](../../INSTALL.md) and does the work itself:
   - checks the PC
   - installs uv
   - runs the setup check
   - installs the display driver (if needed)
   - installs the plugin
   - saves the apps the person named
3. The person is needed at most **4 times**, each marked ✋ HAND NEEDED with a
   ready-made message:
   - one question at the start
   - which apps Claude may use
   - the Windows admin prompt for the driver (only if it is missing)
   - one restart
4. After the restart, every Claude Code session has the 8 Second Screen tools
   and a usage skill.

## What was built

| Step | What | Commit |
|---|---|---|
| 1 | MIT license | e7208f8 |
| 2 | Installable package (`pyproject.toml`). The config moved to `%LOCALAPPDATA%\second-screen`, and a new install starts with an empty allow-list. Test reports are now committed. | fb2758f |
| 3 | `second-screen check` (and `--json`): Windows, Python, config, agent screen, hotkeys, server, each with what to fix | 2f25289 |
| 4a | One server leads, others answer BUSY and take over when it ends (needed because every session starts one) | cfebcd7 |
| 4b | The repo is a Claude Code plugin and its own marketplace. It has a usage skill, and the server is started through uv with its Python environment in the plugin's data folder. | d94c879 |
| 5 | INSTALL.md, the guide Claude Code follows | 369abbf |
| 6 | The README as the front-page guide. Dev setup and history moved to [DEVELOPMENT.md](../DEVELOPMENT.md). | 6994d64 |
| 7 | Clean-install test → fixes (see below) and INSTALL.md rewritten | 7593071, 187e16c, a598f03, 242051d |

## The clean-install test and what it fixed

This PC was reset to a stranger's starting point: no plugin, no uv, no config
(the driver stayed). The user then installed from the repo link alone. It
worked, but it was too manual, and it showed three real bugs:

- **The plugin needed uv on PATH.** Claude Code windows opened before uv was
  installed couldn't start the server. **Fix:** a plugin setting `uv_path`,
  filled in by the installer. Tested with uv hidden from PATH: *Connected*.
- **A plugin update failed while a server was running.** uv tried to replace
  `second-screen.exe`, which the running server holds open, and Windows
  doesn't allow that. **Fix:** uv installs only the libraries
  (`[tool.uv] package = false`), and the code runs from the plugin folder.
- **Uninstalling uv left two empty folders.** The uninstall steps now remove
  them.

INSTALL.md was then rewritten around the person's feedback: Claude does
everything itself, and ✋ marks the few moments that need a hand. Each of its
command blocks was run as written.

## Tests

- **Last full run** of the program code: [15:06](../test-results/2026-12-06_1506.md),
  **10 of 10 test files, 89 checks**. That includes the new `test_check`
  (11 checks) and `test_two_servers` (8 checks). The program code
  (`second_screen/`) hasn't changed since. Later commits touched only the
  plugin, the packaging and the docs.
- **The Done test** (the project's goal) passed before Stage 5: 193 of 193
  key presses arrived, with no fake input, and the cursor and front window
  untouched.
- **Plugin checks:**
  - `claude plugin validate` passes (only warning: no icon).
  - Installed from GitHub, the server shows *Connected*.
  - The setup check straight from GitHub says *ready* in 7 s.
  - It also runs on Python 3.13, not only 3.15.

## Idle CPU and memory (end of Stage 5)

The server as the plugin starts it (uv → Python), idle for 60 s:

| Process | CPU in 60 s | Working set | Private |
|---|---|---|---|
| uv | 0.016 s | 22.9 MB | 41.0 MB |
| Python launcher | 0.000 s | 4.2 MB | 0.8 MB |
| the server | 0.000 s | 68.9 MB | 55.8 MB |
| **total per session** | **≈ 0** | **96.0 MB** | 97.5 MB |
| watchdog (the leading server only) | 0.000 s | 16.6 MB | 9.7 MB |

Compared with Stage 4: the server itself is unchanged (≈ 70 MB). uv adds
about 23 MB of working set. Every Claude Code session with the plugin runs
its own server: only one acts, but each one uses this memory.

## Known limits and open points

- **The rewritten INSTALL.md hasn't been run start to finish on a clean PC.**
  Its command blocks were tested one by one. The user chose to skip a second
  full run.
- **The driver step has never run end to end through the guide.** The
  driver was already installed. The release lookup, the signature check and
  the wait-for-the-screen loop were tested. Downloading and installing it
  were not.
- **App support:**
  - Classic apps work. Notepad is tested the most.
  - Paint is untested.
  - Store apps (Calculator, Settings) don't work yet: their windows belong
    to `ApplicationFrameHost.exe`.
  - Chromium/Electron apps (Chrome, Edge, VS Code…) get screenshots and
    moving only.
- **Memory:** about 96 MB per Claude Code session, even when Second Screen
  isn't used. A lighter waiting server would be a possible improvement.
- **Guard alarm:** twice, the guard stopped the first action right after
  Notepad had just been opened. The guess is that a freshly started Notepad
  brings itself forward once more, but that isn't proven. The guard did its
  job each time.
- **Developer setup:** on this PC, a session opened in the repo folder has
  both the plugin and the developer server (`.mcp.json`). Only one acts, but
  one of them can be turned off.
- **No plugin icon.** It's optional, and `*.png` files are git-ignored by the
  "no screenshots" rule.
