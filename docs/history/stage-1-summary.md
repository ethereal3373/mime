# Stage 1 – Summary: what works in the background

Details and every single run: [stage-1-results.md](stage-1-results.md).
"Works" below always means: the action had its effect AND the guard saw no
fake input and no change of the front window.

## The recipe (what Stage 2 will use)

| Action | Notepad | File Explorer | Chrome (test instance with CDP) |
|---|---|---|---|
| **Read** | UIA, read only ✅ | UIA, read only ✅ | CDP `Runtime.evaluate` ✅ (UIA read also ✅) |
| **Capture image** | `PrintWindow` ✅ | `PrintWindow` ✅ | CDP `Page.captureScreenshot` ✅ (`PrintWindow` also ✅) |
| **Click** | posted button messages ✅ (1 unclear run) | posted button messages ✅ | CDP mouse events ✅ |
| **Type** | `EM_SETSEL` + `EM_REPLACESEL` ✅ | F2 + `EM_REPLACESEL` in the rename box ✅ | CDP `Input.insertText` / key events ✅ |
| **Scroll** | posted `WM_VSCROLL` ✅ | posted `WM_MOUSEWHEEL` ✅ | CDP `mouseWheel` + focus emulation ✅ |
| **Drag** | posted drag-select ✅ | ❌ lasso pulls it to the front | CDP press/move/release ✅ |
| **Keyboard shortcut** (Ctrl+S) | S + shared Ctrl state ✅ | not tested | not tested |
| **Double-click** | not tested | posted double-click ✅ | not tested |

## Forbidden methods (they pulled the app to the front and/or pressed keys)

| Method | Where it failed |
|---|---|
| UIA `SetValue` | Notepad (plus 2 fake keys; real keystrokes of the user landed in Notepad), Chrome |
| UIA scroll (`SetScrollPercent`) | Notepad (plus 2 fake keys) |
| UIA menu open (`Expand`) | Notepad |
| UIA `Invoke` (press a button) | Chrome |
| posted click | Chrome |
| posted lasso drag | Explorer |

**Lesson:** UI Automation is safe for *reading* everywhere, but its *actions*
can't be trusted. Simple window messages are safe in classic apps, and
Chromium needs CDP. No method is trusted blindly: **every action in the
real tool will run inside the guard**, and a failure is reported, never
retried with real input.

## Not possible in the background (so far)

- **Dragging files** between folders or apps (OLE drag-and-drop): it follows
  the *real* mouse button. Not tested on purpose: a fake drag could drop a
  file under the user's real cursor.
- **Chrome without CDP:** read and capture only. The user's own Chrome
  stays like that (CDP is only used on a browser started by the tool).
- **Starting apps** without them jumping to the front: it depends on whether
  the user is active (Windows only blocks it then). The tool only starts
  apps when asked to.
- **"Save as" for a brand-new file:** not tested; the file should exist first.
- Minimized windows can't be captured or used (confirmed in Stage 0 research).

## Not done yet in Stage 1

- **Typing continuously in another app while the tool works.** The guard
  proves the tool creates no fake input and doesn't change the front
  window. The real "zero lost keystrokes" test needs you typing, so it is
  kept for the final "Done" test.

## Idle CPU and memory (end of Stage 1)

Measured with `tools/measure_idle.py`: a Python process with all Stage 1
code loaded (UI Automation, guard, CDP library), waiting for 60 seconds.

| Scenario | CPU used in 60 s | CPU % | Memory (working set / private) |
|---|---|---|---|
| libraries loaded, idle | 0.000 s | 0.0 % | 38.2 MB / 25.3 MB |
| + guard hooks listening | 0.000 s | 0.0 % | 38.3 MB / 25.5 MB |

Caveat: measured while nobody used the PC. With the guard's hooks active,
every real key press or mouse move briefly runs a tiny piece of Python;
Stage 2 will measure that with the server running.
