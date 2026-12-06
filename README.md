# Second Screen

Give an AI agent (first target: Claude Code) its own space on Windows: it operates
allowed apps on a virtual second monitor using **background input only**, while you
keep using your own mouse and keyboard.

Status: **Stage 3 (virtual monitor) working** – the Virtual Display Driver is installed
and allowed windows can be moved onto the agent's screen and back.
Driver install/uninstall: [docs/virtual-display-driver.md](docs/virtual-display-driver.md).

- Research: [docs/stage-0-research.md](docs/stage-0-research.md)
- What works in the background: [docs/stage-1-summary.md](docs/stage-1-summary.md)
- The MCP server: [docs/stage-2-summary.md](docs/stage-2-summary.md)
- Plain-language log of each step: [docs/STEP_LOG.md](docs/STEP_LOG.md)

## Setup (Windows, Python 3.13+)

```powershell
cd C:\Users\geral\OneDrive\Desktop\projects\second-screen
python -m venv .venv
.venv\Scripts\python.exe -m pip install -r requirements.txt
copy config.example.json config.json
.venv\Scripts\python.exe tools\make_mcp_json.py
```

Then open Claude Code in this folder and approve the `second-screen` server.

## Safety

- The agent only sees and uses windows **you** allowed: press **Ctrl+Alt+F11** on a
  window (again to remove it), or add a rule to `config.json`.
- **Ctrl+Alt+F12** stops everything until the server restarts.
- No real mouse or keyboard input is ever used. What can't be done in the
  background returns a "not possible in the background" error.
- Every action is checked by a guard that records the cursor and the front window
  before and after; if the tool ever breaks a rule, it stops itself.

## Stages

0. Research existing tools ✅
1. Feasibility spike (Notepad, File Explorer, a Chromium browser) ✅
2. MCP server: list_windows, screenshot_window, click, type_text, scroll, press_keys ✅
3. Virtual monitor: move allowed windows there and back, restore on crash ✅
4. Preview window with overlay cursor and stop button
5. Packaging: setup, uninstall, list of apps that work
