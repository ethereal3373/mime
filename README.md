# Second Screen

Give an AI agent (first target: Claude Code) its own space on Windows: it operates
allowed apps on a virtual second monitor using **background input only**, while you
keep using your own mouse and keyboard.

**Install:** paste this repository's link into Claude Code and say "install this".
Claude Code follows [INSTALL.md](INSTALL.md) step by step and asks before every change.
*(Claude Code: read and follow [INSTALL.md](INSTALL.md).)*

Status: **the Done test passed** (2026-12-06). Claude Code filled in and saved a file in
Notepad on the agent screen while you typed in another window: 193 of 193 key presses
arrived, no fake input, your cursor and front window untouched. Stages 0–4 are done
(you can watch the agent's screen live and stop it with one click). Next: Stage 5 (packaging).
Driver install/uninstall: [docs/virtual-display-driver.md](docs/virtual-display-driver.md).

- Research: [docs/stage-0-research.md](docs/stage-0-research.md)
- What works in the background: [docs/stage-1-summary.md](docs/stage-1-summary.md)
- The MCP server: [docs/stage-2-summary.md](docs/stage-2-summary.md)
- The preview window: [docs/stage-4-summary.md](docs/stage-4-summary.md)
- Plain-language log of each step: [docs/STEP_LOG.md](docs/STEP_LOG.md)

## Setup (Windows, Python 3.13+)

```powershell
cd C:\Users\geral\OneDrive\Desktop\projects\second-screen
python -m venv .venv
.venv\Scripts\python.exe -m pip install -e .
.venv\Scripts\python.exe tools\make_mcp_json.py
```

To check that everything is in place (Windows, Python, config, the virtual monitor,
the hotkeys and the server), run:

```powershell
.venv\Scripts\second-screen.exe check
```

Your settings live in `%LOCALAPPDATA%\second-screen\config.json`. It is created
the first time the tool starts, with an **empty** allow-list. See
`config.example.json` for an example rule.

Then open Claude Code in this folder and approve the `second-screen` server.

## The Done test (the project's goal)

Claude Code fills in and saves `scratch\test.txt` in Notepad on the agent screen, using
only the Second Screen tools, while you type in a checker window that proves nothing of
yours was lost or disturbed (it counts key presses, never records them):

```powershell
.venv\Scripts\python.exe tools\done_test.py --run final
```

Type with the keyboard only until Claude Code says it is done, then press Ctrl+Enter.
Results of the rehearsal and the final run: [docs/STEP_LOG.md](docs/STEP_LOG.md), last entry.

## Safety

- The agent only sees and uses windows **you** allowed: press **Ctrl+Alt+F11** on a
  window (again to remove it), or add a rule to `config.json`.
- **Ctrl+Alt+F12**, or the red **STOP** button in the preview, stops everything until the
  server restarts, and puts moved windows back.
- **Ctrl+Alt+F10** shows/hides the preview of the agent's screen.
- No real mouse or keyboard input is ever used. What can't be done in the
  background returns a "not possible in the background" error.
- Every action is checked by a guard that records the cursor and the front window
  before and after; if the tool ever breaks a rule, it stops itself.

## Stages

0. Research existing tools ✅
1. Feasibility spike (Notepad, File Explorer, a Chromium browser) ✅
2. MCP server: list_windows, screenshot_window, click, type_text, scroll, press_keys ✅
3. Virtual monitor: move allowed windows there and back, restore on crash ✅
4. Preview window with overlay cursor and stop button ✅
5. Packaging: setup, uninstall, list of apps that work

## License

MIT, see [LICENSE](LICENSE). The virtual display driver it uses
([Virtual-Display-Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver))
is a separate project, also MIT-licensed.
