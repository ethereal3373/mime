# Plan: Word and Excel (and the rest of Microsoft Office)

Written on 2026-12-08, after the request "make the app able to work also on
Microsoft Office apps, most importantly Word and Excel".

On this PC: Microsoft 365 (Office 16) with Word, Excel and PowerPoint.
None of them is on Mime's block list, so a person can already allow them.
The question is what Mime can actually **do** in them in the background.

## What probably happens today

This comes from reading Mime's code, not from a test yet.

| Action | Today in Word and Excel | Why |
|---|---|---|
| **Screenshots** | Probably works | Mime uses `PrintWindow` with the flag for apps drawn with DirectX, which Office is. Not proven. |
| **Clicks** | Unknown | Mime posts mouse messages to the control under the point. Word's page is a control called `_WwG`, Excel's grid is `EXCEL7`, the ribbon is `NetUIHWND`. Nobody has checked whether they react while they are in the background. |
| **Typing** | **Refused** | `type_text` only writes into standard text fields (their class names contain "edit"). Word's page and Excel's grid are not standard text fields, so Mime says "not possible". This is the main gap. |
| **Ctrl shortcuts** (Ctrl+S, Ctrl+Z) | Unknown | They work in Notepad with the "shared key state" trick. Office might check the keys differently. |
| **Moving to the agent screen** | Often refused | Word and Excel usually run maximized, and Mime can't move maximized windows. |

## Two ways to add typing (to be decided after step 1)

| | **A. Keyboard messages** | **B. Office's own automation interface** |
|---|---|---|
| **How** | Send each character to the page or grid as a keyboard message, the way Mime already sends keys | Ask Word or Excel directly: "insert this text at the cursor", "put 42 in cell B2", "save" |
| **Good** | Same idea as the rest of Mime: it acts in the window, like a person would. No new library. | Fully in the background and exact. Excel cells and formulas become easy and reliable. |
| **Bad** | Office may ignore keys that arrive without focus, or handle them in odd ways | A new kind of tool, and it needs a small library (comtypes). The interface is very powerful: it can run macros, open any file and start programs. Mime would offer only a few narrow actions, never the interface itself. |
| **Allowed windows** | The same check as today | Mime must make sure it only talks to the document of a window the person allowed |

Step 1 shows whether A is good enough. If it is, A wins because it changes
the least. If it isn't, B with a few narrow actions.

## Decision (step 2, 2026-12-08)

After the spike ([office-spike.md](office-spike.md)), the user chose
**Office's automation interface** for typing in Word.

- **Word, typing only:** one narrow action, "type this text where Word's
  cursor is". Mime reaches Word through the page control of the allowed
  window itself (Windows can hand over the document object of one exact
  window), so it can only ever reach that document. No other part of the
  interface is used.
- **No new library:** Mime talks to the interface with about a hundred
  lines of its own code, so it keeps zero outside dependencies.
- **Excel:** typing uses window messages (way A): characters to the grid,
  Enter to the cell editor. The spike showed this works.
- **Everything else** (clicks, scrolling, ribbon buttons, screenshots,
  moving) works the way it does today.

## Safety comes first

Office can do things that Notepad can't. These are handled **before**
anything new is switched on:

- **The macro editor:** Office's macro editor (Visual Basic for
  Applications) is a window of the same program, so a rule that allows
  `excel.exe` would also allow it. Macros can start other programs. Mime
  will always refuse the macro editor and the "Run macro" dialog, whatever
  the rules say.
- **Links:** in Excel, one click follows a link, and a link can point to a
  program. Mime will refuse the "this link may be unsafe, open it?" warning,
  so the agent can never say yes to it.
- **Opening other files:** Office's own File page (not the normal Windows
  Open dialog, which Mime already refuses) lists recent files. Step 1
  checks what the agent could reach there, and the plan adapts.
- **Web content inside Office:** add-ins, the Copilot and Help panes are
  web views. They stay "look only", like browsers.

## Steps (one at a time, each committed and pushed on its own)

**Status (2026-12-09):** steps 1–4 are done. Left: 5 (maximized windows, the
link warning in Excel) and 6 (release).

1. **Measure (spike).** Open a test document in Word and a test workbook in
   Excel, from the `scratch` folder (never your own files). Try each action
   on them, on the agent screen, with the usual automated check that your
   cursor and front window don't change. Also write down the window classes
   of the macro editor, the macro dialog and the link warning. Opening the
   two test windows brings them to the front once, like the Notepad test
   window. The result goes to `docs/office-spike.md`.
2. **Decide** A or B, with you, using the numbers from step 1.
3. **Safety:** refuse the macro editor, the macro dialog and the link
   warning, with tests.
4. **Typing in Word and Excel**, the chosen way, with tests.
5. **The rest the spike showed missing**, for example maximized windows or
   ribbon clicks.
6. **Docs and release:** README's "What works" table, tips for Word and
   Excel in the skill, a full test run, and a new version.

PowerPoint comes after Word and Excel, the same way.
