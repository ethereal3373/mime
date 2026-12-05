# Stage 1 – Feasibility results

Every action was wrapped in `spike/guard.py`. A **FAIL** means the guard saw
fake (injected) input or a change of the front window during the action.

## Notepad (Windows 11 Notepad 11.2609.11.0) – 2026-12-05

Target: one empty, single-tab Notepad window opened by the user, sitting
behind other windows. Script: `spike/notepad_test.py`.

| Action | Method | Works? | Rules kept? | Runs |
|---|---|---|---|---|
| Read text | UIA ValuePattern (read only) | ✅ | ✅ | every run |
| Type text | `EM_SETSEL` + `EM_REPLACESEL` | ✅ | ✅ | 4 full runs + 3 single tries |
| Type à è ì ò ù € | same | ✅ | ✅ | 3 runs |
| Clear text | `EM_SETSEL` all + `EM_REPLACESEL ""` | ✅ | ✅ | 3 tries |
| Type text | posted `WM_CHAR` | ⚠️ unreliable | ✅ | ignored 3×, worked 3× |
| Type text | **UIA `SetValue`** | ✅ | ❌ **FORBIDDEN** | 2 fake key presses + front window changed; real user keystrokes landed in Notepad |
| Click (moves caret) | posted `WM_LBUTTONDOWN/UP` | ✅ | ⚠️ | passed 2×; 1× the guard saw Notepad reported as front window once |
| Drag-select | posted down / move / up | ✅ | ✅ | 2 runs |
| Scroll | **UIA `SetScrollPercent`** | ✅ | ❌ **FORBIDDEN** | 2 fake key presses + front window changed |
| Scroll | posted `WM_VSCROLL` | not verified yet | – | runs stopped earlier |
| Capture image | `PrintWindow` (`PW_RENDERFULLCONTENT`), memory only | ✅ | ✅ | 99 % non-black, window behind others |
| Open menu | UIA ExpandCollapse | not run yet | – | may pull Notepad to the front |
| Start Notepad | `subprocess` with "show without activating" | ✅ | ❌ | Notepad ignores the request and jumps to the front |
| Save file | – | not tested yet | – | – |

### What this means

1. **UI Automation is safe for reading, but not for acting, in this app.**
   Two UIA "do something" commands secretly pressed keys and changed the front
   window. Probably the "tap Alt so Windows lets me come to the front" trick,
   used somewhere inside UIA's handling. So the tool must never trust a UIA
   action just because it's UIA: each method must pass the guard for each app.
2. **Old-style text messages (`EM_REPLACESEL`) are the reliable way to type**
   into Notepad in the background, including accented letters.
3. **Starting apps steals focus.** The tool should only start apps when the
   user agrees, or the user starts them.
4. **The guard can't always tell who changed the front window.** When the
   user switches windows during a test, the test fails (correctly strict). It
   now says whether the *target* window or *another* window came to the front.

### Still to do for Notepad
- Verify `WM_VSCROLL` scrolling.
- Repeat the click test to see if the one ⚠️ happens again.
- The menu test (`--with-menu`) – needs your OK.
- Saving a file (the "Done" goal needs it).
