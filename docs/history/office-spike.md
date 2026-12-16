# Office spike: what works in Word and Excel today

Step 1 of [office-plan.md](office-plan.md), measured on 2026-12-08 with
Microsoft 365 (Office 16, Italian), Windows 11 build 26300.

**How:** `spike/office_test.py` makes two test files in `scratch/` (never
the user's files), opens them, moves both windows to the agent screen and
tries each action with Mime's own code. Every action ran inside the Guard,
which checks that there is no fake input and that the app doesn't come to
the front. To check the result, the script **reads** the documents through
Office's automation interface: it only looks, it never types or clicks
with it. Small extra probes (not in the repo) narrowed down the typing
results.

## Results

| Action | Word | Excel |
|---|---|---|
| **Moving to the agent screen** | ✅ Works | ✅ Works |
| **Screenshots** | ✅ Real content | ✅ Real content |
| **Clicks** | ✅ The text cursor moves to the point | ✅ The cell under the point is selected |
| **Scrolling** | ✅ Works | ✅ Works |
| **Ribbon buttons** (Bold) | ✅ Works | ✅ Works |
| **Typing** | ❌ Nothing arrives, in any of 4 ways | ✅ Works with character messages, then Enter |
| **Ctrl shortcuts** (Ctrl+Z, Ctrl+S) | ❌ Ignored | ❌ Ignored (Ctrl+S) |

Except for one alarm, described below, the Guard passed on every action.
The notes it made were about the user working at the same time (their own
cursor, Chrome or Claude in front), and it correctly told those apart.

## What was learned

- **Word ignores keyboard messages completely.** Characters were sent to
  the page (`_WwG`), its frame (`_WwB`, `_WwF`) and the main window
  (`OpusApp`), as plain characters, as key-down/character/key-up, as
  "IME" characters, and after telling the page it had the keyboard. None
  arrived. Word in the background treats **no** control as having the
  keyboard, so there is nothing to send keys to. Clicks are fine.
- **Excel types through a hidden cell editor.** A character sent to the
  grid (`EXCEL7`) starts editing the cell. Excel then treats a hidden
  editor control (`EXCEL6`) as having the keyboard, and **Enter must go
  there** to finish the edit. Sent to the grid instead, Enter is lost and
  the cell stays in editing mode.
- **While a cell is being edited, Excel refuses all automation calls.** A
  tool that mixes both ways must always finish the edit first.
- **Excel turns key-down messages into characters by itself:** sending a
  key-down and a character typed everything twice ("4422"). Plain
  character messages are the right way.
- **Ctrl shortcuts don't work in either app**, but the same commands are
  ribbon or title-bar buttons (Save, Undo), and those can be clicked.
- **Office's own pop-ups are a problem.** During a run, Excel opened a
  small web pop-up by itself (class `BasicEmbeddedBrowser`, probably about
  the Microsoft account: Excel showed a ⚠ next to the account picture).
  While it was open, Excel's main window was disabled and refused
  everything. The person had to close it. Mime must notice this and say
  so, never click it (it can be a sign-in).
- **One Guard alarm:** once, at the start of typing in Excel, the Guard saw
  Excel come to the front and stopped everything, as designed. It did not
  happen again in 7 more typing attempts. Most likely the pop-up above came
  back (it belongs to Excel, so it counts as Excel coming forward), but this
  is not proven. The build step repeats the typing test many times.
- **Both test windows opened as normal windows,** so moving worked. People
  often keep Word and Excel maximized; step 5 made those movable (below).
- **Files in OneDrive folders** are known to Office by their web address,
  not their path on disk. Anything that matches documents must use the
  file name (or the window), not the path.

**Window classes seen:** Word `OpusApp` › `_WwF` › `_WwB` › `_WwG` (page),
ribbon `NetUIHWND`; Excel `XLMAIN` › `XLDESK` › `EXCEL7` (grid), `EXCEL6`
(cell editor), ribbon `NetUIHWND`; Office pop-up `BasicEmbeddedBrowser`.

## What this means for the plan

- **Excel can use way A** (messages, like the rest of Mime): typing needs
  a small change, "character messages to the grid, Enter to the cell
  editor". No new library is needed.
- **Word can't use way A for typing.** The options:
  - **B, Office's automation interface, for Word's text only:** one narrow
    action, "type this text where Word's cursor is", aimed at the document
    of the allowed window. Clicks, scrolling and buttons stay as they are.
    It needs a way to talk to Office's interface: the comtypes library, or
    about a hundred lines of Mime's own code.
  - **C, the clipboard:** put the text on the clipboard and click Word's
    Paste button. No new library, but it replaces whatever the person had
    copied, and they could paste in between. Not recommended.
- **Shortcuts:** the skill should tell the agent to click buttons (Save,
  Undo) instead of pressing Ctrl keys in Office.
- **Pop-ups:** Mime should report "Office is showing a pop-up, the person
  must close it" when an allowed Office window is disabled.

## Office's risky windows (step 3, first part)

`spike/office_dialogs.py` opened each risky window on the test windows
with Office's own command (the same as clicking its ribbon button), wrote
down what Windows calls it, and closed it again. None of them came to the
front.

| Window | Word | Excel |
|---|---|---|
| **Macro editor** | class `wndclass_desked_gsk`, a window of its own (no owner) | the same class |
| **"Macros" list** (runs any macro the person has) | class `bosa_sdm_msword`, title "Macro", owned by Word's window | not measured |
| **Options** (its Trust Center can switch macros on) | class `NUIDialog`, title "Opzioni di Word", owned by Word's window | not measured |
| **"This link may be harmful" warning** | not measured | not measured |

Excel couldn't be finished: right after its macro editor was opened and
closed, Excel quit by itself. At the same time Word's title changed to
"Prodotto senza licenza" (unlicensed product), and Word showed a sign-in
window, "Accedi per configurare Office", which is also a `NUIDialog`.
Office on this PC wants its owner to sign in, and that explains the
pop-ups seen earlier. Mime must never touch a sign-in window.

**What the classes tell us:**
- **`wndclass_desked_gsk`** is only used by the macro editor, in every
  Office app. Refusing it costs nothing.
- **`NUIDialog`** is used by Options (with the Trust Center) and by the
  sign-in window. Both must be refused.
- **`bosa_sdm_…`** is Office's classic dialog. The "Macros" list uses it,
  but so do many harmless ones, such as Word's Font, Paragraph, and Find
  and Replace dialogs. The only way to tell them apart is the title, which
  changes with Office's language.

## Step 5: links and maximized windows (2026-12-09)

- **A link in Excel:** a background click on a cell with a link (to
  Notepad, for the test) made Excel show its security warning (class
  `NUIDialog`, "Informazioni sulla sicurezza per Microsoft Excel"), and the
  warning brought Excel to the front: the guard caught it and stopped
  everything. Notepad never opened; the warning was refused already, so
  Claude could not have said yes. Now Mime asks Excel (`RangeFromPoint`,
  then the cell's `Hyperlinks` and `HYPERLINK(` formulas) before every click
  or typing at a point, and refuses a cell with a link.
- **A link in Word:** Word opens links only on Ctrl+click by default
  (`Options.CtrlClickHyperlinkToOpen`), and Mime never holds Ctrl. A plain
  click on a link only moved the cursor, with the guard passing. If that
  setting is off, Mime refuses every click on Word's page. Finding a link
  under one exact point is not reliable in Word: Word lists the links near
  a spot (the whole paragraph), and a link's hidden address counts as text.
- **Maximized windows:** moved with `SetWindowPos` alone, never
  un-maximized, they stay maximized, keep working (screenshots, typing)
  and never come to the front. The size is the new screen's work area plus
  the few pixels a maximized window hangs over the edges. Maximizing and
  restoring with `SetWindowPlacement` didn't bring the window forward
  either, but Mime never does that to your windows (the test does, to its
  own test window).
