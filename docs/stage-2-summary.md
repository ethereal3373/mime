# Stage 2 summary – the MCP server

## What exists

| File | What it does |
|---|---|
| `second_screen/win32.py` | Windows functions (no SendInput / SetCursorPos on purpose) |
| `second_screen/guard.py` | records cursor + front window + fake input around each action |
| `second_screen/safety.py` | allow-list (config.json + Ctrl+Alt+F11), stop key Ctrl+Alt+F12 |
| `second_screen/actions.py` | the background actions (Stage 1 recipes only) |
| `second_screen/server.py` | MCP server over stdio, 6 tools, one Win32 worker thread |
| `tools/make_mcp_json.py` | writes `.mcp.json` for Claude Code (git-ignored) |
| `tools/measure_server.py` | idle CPU/memory of the server |

## Tools the agent gets

| Tool | Works on | Refused ("not possible in the background") |
|---|---|---|
| `list_windows` | allowed windows only | – |
| `screenshot_window` | any allowed window, even covered (PrintWindow, PNG in memory) | minimized windows |
| `click` | native controls (posted button messages) | Chromium/Electron, minimized |
| `type_text` | text fields (EM_REPLACESEL) | non-text controls, Chromium/Electron |
| `scroll` | text fields (scroll bar), lists (wheel) | Chromium/Electron |
| `press_keys` | keys and Ctrl/Shift shortcuts (shared key state) | Alt and Windows-key shortcuts |

## Tests (all against the Notepad test window, guard checked every time)

| Test | Result |
|---|---|
| `tests/test_guard.py` | OK (quiet run passes, one fake key is caught) |
| `tests/test_safety.py` | 7/7 OK |
| `tests/test_actions.py` | 15/15 OK |
| `tests/test_server.py` (real MCP over stdio) | 10/10 OK |

## Idle measurement (60 s, `tools/measure_server.py`)

| State | CPU used | CPU % (one core) | Memory (working set / private) |
|---|---|---|---|
| just started | 0.000 s | 0.000 % | 72.6 MB / 57.7 MB |
| after list + screenshot | 0.016 s | 0.026 % | 73.9 MB / 58.9 MB |

The memory is mostly the MCP library and pydantic (Stage 1 without them: 38 MB).

## Known limits

- Chromium/Electron windows: screenshots only. (CDP works for a browser the tool
  starts itself; not wired into the server yet.)
- Only one server copy at a time: a second copy can't get Ctrl+Alt+F12 and then
  refuses every action (safe by design).
- The "zero lost keystrokes while you type" proof needs you typing: it is the
  final Done test.

## Added during Stage 3 prep

- Tools `move_to_agent_screen` and `move_back` (8 tools in total).
- `second_screen/monitors.py` and `second_screen/watchdog.py`: windows go back on
  stop, on exit, after a crash (watchdog), and at the next start.
- Idle with watchdog (60 s): server 0.000 s CPU, 74.3 / 58.7 MB; watchdog 0.000 s CPU,
  17.0 / 10.0 MB.
- Tests: `test_server.py` 15/15, `test_monitors.py` 7/7, `test_safety.py` 8/8.
