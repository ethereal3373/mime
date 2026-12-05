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
