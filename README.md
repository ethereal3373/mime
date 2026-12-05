# Second Screen

Give an AI agent (first target: Claude Code) its own space on Windows: it operates
allowed apps on a virtual second monitor using **background input only**, while you
keep using your own mouse and keyboard.

Status: **Stage 0 (research) done**. See [docs/stage-0-research.md](docs/stage-0-research.md).

## Stages

0. Research existing tools ✅
1. Feasibility spike (Notepad, File Explorer, a Chromium browser)
2. MCP server: list_windows, screenshot_window, click, type_text, scroll
3. Virtual monitor: move allowed windows there and back, restore on crash
4. Preview window with overlay cursor and stop button
5. Packaging: setup, uninstall, list of apps that work
