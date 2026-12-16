# Stage 4 summary – the preview window

| What | How |
|---|---|
| Live picture of the agent screen | StretchBlt from the screen into the window, 5 per second, never saved |
| Agent's cursor | a yellow ring + the action's name at the last action's spot, for 4 s |
| Status | "Running - last action: ..." / "STOPPED" |
| STOP button | same as Ctrl+Alt+F12: stops everything and puts moved windows back |
| No focus stealing | `WS_EX_NOACTIVATE`, `MA_NOACTIVATE`, self-drawn button (real click checked by hand) |
| When it opens | config `"preview"`: `when_used` (default), `at_start`, `hotkey_only`; Ctrl+Alt+F10 shows/hides |

## Tests

| Test | Result |
|---|---|
| `tests/test_preview.py` | 7/7 |
| `tests/test_preview_controls.py` | 9/9 |
| `tests/test_server_preview.py` (over MCP) | 9/9, twice |
| Real mouse click on STOP while typing in Notepad (`tools/try_preview.py`) | focus stayed in Notepad; preview came to the front 0 times |

## CPU and memory

| State | CPU |
|---|---|
| Preview closed (server idle) | 0.000 s in 60 s |
| Preview minimized | 0.000 s |
| Preview showing (5 per second) | ~6 % of one core (~0.3 % of the whole CPU) |
| Preview showing at 3 per second (option) | ~3 % of one core |

Server memory: ~75 MB working set / 59 MB private.
