# Plan: a settings window, and "Resume" after a stop

Written on 2026-12-12 for version 1.2.0. Steps 1 to 5 are done, and the guides of step 6 (2026-12-13).

**The goal:** nobody has to edit `config.json` by hand or restart Claude Code to allow
an app or a project folder, and work can go on after the stop key. Only the user can
press anything in this window, never the agent.

## What it looks like

The preview (Ctrl+Alt+F10) gets a **Settings** button. It opens this window:

```
+-- Mime settings ------------------------------------------+
| Apps Claude may use                                       |
|   notepad.exe      only titles with "notes.txt"  [Remove] |
|   winword.exe      every window                  [Remove] |
|   [+ Allow an open window...]                             |
|                                                           |
| Project folders (Claude's programs run hidden)            |
|   C:\Users\me\my-game                            [Remove] |
|   [+ Add a folder...]                                     |
|                                                           |
| Programs those projects need                              |
|   C:\Tools\Godot\Godot.exe                       [Remove] |
|   [+ Add a program...]                                    |
|                                                           |
| Preview opens:  (o) when used  ( ) at start  ( ) by key   |
| Running                                          [Resume] |
+-----------------------------------------------------------+
```

- **Changes count at once**, without a restart.
- **No typing.** An app is picked from the windows that are open now: every window of
  that program, or only windows with the same title. Folders and programs are picked
  in the normal Windows dialog.
- Programs that can never be allowed (terminals, File Explorer...) are not offered.

## What I checked before writing this

| Question | Answer |
|---|---|
| Can Mime tell the user's click from a faked one? | **Yes, for click messages.** Windows can say where a click came from (`GetCurrentInputMessageSource`). The user's real clicks came back as "hardware", and click messages sent by another program as "unknown". Clicks faked another way (with `SendInput`) should come back as "injected"; that is from Microsoft's documentation, not tested, because Mime never fakes input on the user's screen. |
| Can settings change while Mime runs? | Not today: they are read once, at the start. Step 2 changes that. |
| Can a stop be undone? | Not today: nothing clears it while Mime runs. |
| Does a stop last until Claude Code restarts, as the guides say? | **Not always.** The stop is only kept in Mime's memory. Since 1.1.0, Claude Code starts Mime again by itself if Mime was ended, and a new Mime isn't stopped. Step 5 fixes that. |

## Safety rules for this window

1. **Only real clicks count.** Every button ignores a click that Windows doesn't mark as
   coming from hardware. The preview's "Open on my screen" button gets the same check.
   STOP keeps working with any click: stopping is always allowed.
2. **The agent can't touch it.** The window goes on the "never" list, like the preview.
   No tool opens it, changes a setting or resumes.
3. **A dialog's answer isn't enough.** Another program could fill in the Windows folder
   dialog. So Mime shows the chosen folder or program, and it only counts after a real
   click on **Allow** in Mime's own window.
4. **The file is not watched.** A change made in `config.json` by something else still
   counts only when Mime starts or takes over from another session, with the same
   warning for new rules as today.
5. **Removing counts at once.** A hidden program from a removed folder is ended.
6. **The file can't be left half written.** Mime writes a new file and then swaps it in.
   Entries it doesn't know stay as they are.

**What it can't protect against:** Claude's terminal commands could still change
`config.json`, as today. The warning about new rules is there for that.

**Focus:** the window itself doesn't take the keyboard. The Windows dialogs for folders
and programs do, because the user just asked for them.

**Who can't use it:** on-screen keyboards and some assistive tools make "injected"
clicks, which the window would ignore. Editing the file by hand keeps working.

## Steps

Each step is tested, committed and pushed, then we stop for an OK.

| Step | What | Is the PC free? |
|---|---|---|
| **1. Try the risky parts** | A small test window: does a real click count and a faked one not? Does the Windows dialog work from inside the Claude app, and does Mime's own focus check stay quiet? | Yes, plus a few clicks from the user |
| **2. Settings that can change** | Rules and folders can change while Mime runs, and are saved safely. No window yet. | Yes |
| **3. The window: see and remove** | The lists, Remove, and the preview choice. | Yes |
| **4. The window: add** | Allow an open window, add a folder, add a program. | Yes, plus a short try by the user |
| **5. Resume** | The Resume button. And a stop stays, even if Mime is ended and started again. | Yes |
| **6. Finish** | Guides, the full hands-off test run, idle measurement, and 1.2.0 after a separate OK. | Hands-off for the test run only |

## Results of step 1

Tried with a small window that isn't part of Mime (`settings_spike.rs`, removed again once
the real window was there).
It ran from inside the Claude desktop app, as Mime does.

| What | Result |
|---|---|
| The window opens | Chrome was in front and stayed in front |
| 9 click messages from another program, sent in 3 ways | All ignored |
| The user's real clicks on all 3 buttons | All counted; the first two left Chrome in front |
| Windows' folder dialog | Works, and gives the folder's full path |
| Mime's own focus check while the dialog opened | Stayed quiet; it only noted that another program came to the front |
| "Allow" after choosing | Accepted, with a real click |

**One thing to solve in step 4:** after the folder dialog closed, the test window was in
front instead of Chrome, although it never takes the focus itself. The settings window
has to give the front back to the program that had it before.

## Results of step 2

The new file is `rust/src/settings.rs`. Nothing in Mime uses it yet except its tests:
the window comes in step 3, and there is no tool for it.

- Rule 4 became stricter: if `config.json` was changed by something else since Mime read
  it, the window saves **nothing** and says so. Otherwise a rule somebody else added
  could slip in together with the user's own change.
- A server that waited for another session reads the file again when it takes over.
  Before, it would have kept the old settings.

**To solve in step 3:** a window of a removed app may still be on Claude's screen; it has
to go back. And apps allowed with Ctrl+Alt+F11 should be in the list too, or "Remove"
would not seem to work for them.

## Results of step 3

The window is `rust/src/settings_window.rs`. The preview's bar has the Settings button at
its left end. Both points from step 2 are solved: windows of a removed app go back to
where they were, and apps allowed with Ctrl+Alt+F11 are in the list.

**Testing buttons that ignore faked clicks:** the tests have a build of their own
(`fake-clicks-for-tests` in Cargo.toml) that accepts them. It is made in another folder, it
calls itself "ONLY FOR TESTS", and `tools/release.py` refuses to publish it. The real
`mime.exe` has no switch for this. The tests also press the real one's buttons with faked
clicks, to prove that nothing happens.

**For the hands-off run:** a real app's window that comes back from Claude's screen when the
app is removed. (Tested so far with a window on the invisible desktop.)

## Results of step 4

`rust/src/pick.rs` lists the open windows and asks with Windows' dialogs. The front goes back
to the program that had it. A rule names the full path, or only the file name if the path
carries a version number that changes with updates.

## Results of step 5

Resume works after the user's own stop only. The stop is written to `config.stopped.json`,
next to the settings, with the process number and start time of the Claude Code it happened
in. It counts as long as that Claude Code runs.

## Left for the end

- **The user's short try with a real mouse:** the Settings button, both Windows dialogs (and
  the front going back), Allow, and Resume.
- **Hands-off:** the full test run, and a real app's window coming back after Remove.
- **At the release:** remove the "Coming next" note at the top of the README.

## Decisions for the user

Both were accepted as suggested (2026-12-12).

1. **When may Resume be used?** Suggested: only after the user's own stop (key or button).
   If Mime stopped itself because an action broke a rule, it stays stopped until
   Claude Code restarts. The same if the stop key doesn't work.
2. **How does the window open?** Suggested: only with the button in the preview. A
   further shortcut key could clash with other programs.
