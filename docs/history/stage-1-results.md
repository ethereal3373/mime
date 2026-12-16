# Stage 1 – Feasibility results

Every action was wrapped in `spike/guard.py`. A **FAIL** means the guard saw
fake (injected) input or a change of the front window during the action.

## Notepad (Windows 11 Notepad 11.2609.11.0) – 2026-12-05

Target: one empty, single-tab Notepad window opened by the user, sitting
behind other windows. Script: `spike/notepad_test.py`.

| Action | Method | Works? | Rules kept? | Runs |
|---|---|---|---|---|
| Read text | UIA ValuePattern (read only) | ✅ | ✅ | every run |
| Type text | `EM_SETSEL` + `EM_REPLACESEL` | ✅ | ✅ | 5 full runs + 3 single tries |
| Type à è ì ò ù € | same | ✅ | ✅ | 3 runs |
| Clear text | `EM_SETSEL` all + `EM_REPLACESEL ""` | ✅ | ✅ | 3 tries |
| Type text | posted `WM_CHAR` | ⚠️ unreliable | ✅ | ignored 3×, worked 4× |
| Type text | **UIA `SetValue`** | ✅ | ❌ **FORBIDDEN** | 2 fake key presses + front window changed; real user keystrokes landed in Notepad |
| Click (moves caret) | posted `WM_LBUTTONDOWN/UP` | ✅ | ⚠️ | passed 3×; 1× the guard saw Notepad reported as front window once |
| Drag-select | posted down / move / up | ✅ | ✅ | 3 runs |
| Scroll | **UIA `SetScrollPercent`** | ✅ | ❌ **FORBIDDEN** | 2 fake key presses + front window changed |
| Scroll down / up | posted `WM_VSCROLL` (`SB_BOTTOM` / `SB_TOP`) | ✅ | ✅ | 1 run |
| Capture image | `PrintWindow` (`PW_RENDERFULLCONTENT`), memory only | ✅ | ✅ | 99 % non-black, window behind others |
| Open menu | **UIA ExpandCollapse** | ✅ | ❌ **FORBIDDEN** | 2 runs: Notepad's main window and menu popup came to the front |
| Start Notepad | `subprocess` with "show without activating" | ✅ | ❌ | Notepad ignores the request and jumps to the front |
| Save file | `WM_APPCOMMAND` save | ❌ nothing happens | ✅ | 1 try |
| Save file | posted Ctrl+S (to text area or input sites) | ❌ not saved; the S gets **typed** as a letter | ✅ | 1 try each |
| **Save file** | **posted S while Notepad's thread believes Ctrl is down** (`AttachThreadInput` + `SetKeyboardState`, restored right after) | ✅ | ✅ | 1 try + 3 rounds, file matched letter for letter |

### What this means

1. **UI Automation is safe for reading, but not for acting, in this app.**
   Three UIA "do something" commands (SetValue, scroll, open menu) changed
   the front window, and two of them also secretly pressed keys. Probably the "tap Alt so Windows lets me come to the front" trick,
   used somewhere inside UIA's handling. So the tool must never trust a UIA
   action just because it's UIA: each method must pass the guard for each app.
2. **Old-style text messages (`EM_REPLACESEL`) are the reliable way to type**
   into Notepad in the background, including accented letters.
3. **Starting apps steals focus.** The tool should only start apps when the
   user agrees, or the user starts them.
4. **The guard now says WHO came to the front:** the target window,
   another window of the target's program (e.g. its menu popup), or another
   program (probably the user). Any of them still counts as FAIL.

5. **Saving works in the background** if the file already exists (no "Save
   as" dialog). Trick: our program briefly shares the "which keys are down"
   table with Notepad's thread only (never with the user's window), marks
   Ctrl as down, posts S, then restores the table and lets go.
   Script: `spike/notepad_save_test.py`.

### Still to do for Notepad
- Repeat the click test later, to see if the one ⚠️ happens again.
- Saving a NEW file ("Save as" dialog) is not tested; for now the plan is
  that the user creates or opens the file first.

## File Explorer (Windows 11 build 26300) – 2026-12-05

Target: one Explorer window with one tab, showing our own test folder
`scratch/explorer-test` (6 files + `subfolder` with 80 files), sitting behind
other windows. Script: `spike/explorer_test.py`.

| Action | Method | Works? | Rules kept? | Runs |
|---|---|---|---|---|
| Read file list | UIA list items (read only) | ✅ | ✅ | 3 runs |
| Capture image | `PrintWindow`, memory only | ✅ | ✅ | 3 runs |
| Click (select a file) | posted `WM_LBUTTONDOWN/UP` at the item's UIA position | ✅ | ✅ | 3 runs |
| Type (rename a file) | posted F2 → rename box (`Edit`) → `EM_REPLACESEL` → posted Enter | ✅ | ✅ | 2 runs, checked on disk |
| Double-click (open folder) | posted down/up/`WM_LBUTTONDBLCLK`/up | ✅ | ✅ | 2 runs |
| Scroll down / up | posted `WM_MOUSEWHEEL` to the file view | ✅ | ✅ | 2 runs |
| Navigate | `Shell.Application` `Navigate2` (Windows' scripting interface) | ✅ | ✅ | 2 runs |
| **Lasso drag (select)** | posted down + moves + up | ✅ | ❌ **FORBIDDEN** | pulled Explorer to the front |
| Drag a file into a folder | – | **not tested on purpose** | – | OLE drag-and-drop follows the REAL mouse button; a fake drag could drop the file under the user's real cursor |
| Open the window | `explorer.exe <folder>` | ✅ | ❌ | jumps to the front (opening always does) |

### Notes
- The rename box can take up to about a second to appear; the script waits for it.
- The project lives in a OneDrive folder, where Explorer can be a few seconds
  late in showing file changes made on disk. The script waits for the list.
- Same pattern as Notepad: simple messages (click, key, wheel, text) are safe;
  anything that starts a *drag* is not.

## Google Chrome 158 (Chromium) – 2026-12-05

Target: a SEPARATE Chrome instance with its own empty profile
(`scratch/chrome-profile`), one tab, showing the local page
`spike/browser_test_page.html`. The page writes its state into its title, so
results are read from the window title. Script: `spike/browser_test.py`.

| Action | Method | Works? | Rules kept? | Runs |
|---|---|---|---|---|
| Start the browser | `chrome.exe` started minimized-without-activating, then `ShowWindow(SW_SHOWNOACTIVATE)` | ✅ | ✅ | 1 run – starting an app without stealing focus IS possible here |
| Read the page | UIA (read only) + window title | ✅ | ✅ | 4 runs |
| Capture image | `PrintWindow`, memory only | ✅ | ✅ | 4 runs, 100 % non-black |
| Press a button | **UIA Invoke** | ✅ | ❌ **FORBIDDEN** | Chrome came to the front |
| Type into a text box | **UIA SetValue** | ✅ (`hello àè €`) | ❌ **FORBIDDEN** | Chrome came to the front |
| Slider | UIA RangeValue | not run | – | same UIA action route as above, skipped |
| Scroll | posted `WM_MOUSEWHEEL` to the main window | ❌ ignored | ✅ | 1 run |
| Click a canvas | **posted click** to the main window | ✅ | ❌ **FORBIDDEN** | Chrome came to the front (as the research predicted) |
| Drag the slider | posted drag | not run | – | run stopped at the canvas click; it starts with the same button-down message |

### Notes
- Chrome 158 has no separate page window (`Chrome_RenderWidgetHostHWND`)
  anymore; the main window handles the page's mouse input.
- Chrome's "Translate this page?" popup shows up as extra UIA "tab items";
  only items with class `Tab` are real browser tabs.

### What this means
In the background, Chrome can only be **read and captured**. Every way of
*acting* we tried either pulls Chrome to the front or is ignored.
The promising route for browsers is the **Chrome DevTools Protocol (CDP)**:
the browser's own remote-control channel, which Playwright and AgentMouse's
"Browser Bridge" use. It sends clicks and keys *inside* the browser, so no
window needs to come to the front. To stay safe it would only ever be used
on the separate test-profile Chrome, never on the user's own Chrome, and
through a private pipe (`--remote-debugging-pipe`) instead of a network
port, so other programs on the PC can't use it.

## Chrome through CDP (Chrome DevTools Protocol) – 2026-12-06

Same test page, same separate test Chrome, but started with its remote-control
channel switched on (`--remote-debugging-port=0`: a random port on 127.0.0.1,
this PC only, test profile only). Commands go *into* Chrome over a local
WebSocket, not through Windows' mouse/keyboard. Script: `spike/browser_cdp_test.py`.

| Action | CDP method | Works? | Rules kept? | Runs |
|---|---|---|---|---|
| Read page state | `Runtime.evaluate` | ✅ | ✅ | 3 runs |
| Capture image | `Page.captureScreenshot` (memory only) | ✅ | ✅ | 3 runs – even while the window is covered |
| Click a button | `Input.dispatchMouseEvent` press/release | ✅ | ✅ | 3 runs |
| Type (incl. àè €) | click into the box + `Input.insertText` | ✅ | ✅ | 3 runs |
| Type key by key | `Input.dispatchKeyEvent` | ✅ | ✅ | 3 runs |
| Scroll down / up | `mouseWheel` **with focus emulation on** | ✅ | ✅ | 2 runs (without focus emulation the covered page counts as "hidden" and the wheel command never finishes) |
| Click a canvas | `Input.dispatchMouseEvent` | ✅ | ✅ | 3 runs |
| Drag a slider | press / move ×8 / release | ✅ | ✅ | 3 runs |
| Start the test Chrome | minimized + not activated | ✅ | ⚠️ | passed once while the user was active; failed 4× while the user was away – see below |

### Notes
- **Starting apps:** Windows blocks programs from grabbing the front window
  while the user is actively using the PC, but allows it after a while
  without mouse/keyboard activity. Chrome asks for the front on start-up, so
  whether it gets it depends on the user's activity. Conclusion: the tool
  must only start apps when the user asks for it.
- Closing the test Chrome from outside (`WM_CLOSE`) made Chrome think it had
  crashed; its "Restore pages?" popup then jumped to the front on the next
  start. Fixed by closing it with CDP `Browser.close` and starting it with
  `--hide-crash-restore-bubble`.
- The guard now also names the *program file* (e.g. `chrome.exe`) of every
  window that comes to the front, to tell "the tool did it" from "the user did it".

### Conclusion for browsers
With CDP, the browser goes from "read only" to **fully usable in the
background** – but only for a browser *started by the tool* with CDP on (the
separate test profile), never the user's own Chrome.
