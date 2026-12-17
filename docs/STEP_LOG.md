# Step log – what was done, in plain language

You asked me (2026-12-06) to keep going on my own while you were away.
Each entry below is one step = one commit on GitHub. Read them in order.

## Stage 1, step 6 – Chrome remote control (CDP)

**What I did.** I closed the old test Chrome, started it again with Chrome's
own remote-control channel switched on, and ran the same browser tests
through that channel: read, picture, click, type, scroll, canvas click,
slider drag. All 8 worked, and the guard found no fake input and no
window coming to the front – twice in a row.

**Why.** Every Windows-level way of *acting* on Chrome (UI Automation,
window messages) either pulled Chrome to the front or was ignored.
CDP talks to Chrome *from the inside*, so no window has to be in front.

**New concepts.**
- *CDP (Chrome DevTools Protocol):* the language Chrome's developer tools use
  to control a page. A program sends messages like "press the mouse at
  x=120, y=80" and Chrome treats them as if they came from a mouse – but
  only inside that page, never your real mouse.
- *WebSocket:* a connection that stays open so both sides can send messages
  back and forth. CDP uses one, here only on `127.0.0.1` (this PC).
- *Focus emulation:* a CDP switch that makes the page behave as if its window
  were in front, while the real window stays behind. Without it, Chrome
  saves energy on covered windows and refused to scroll.

**Problems found and fixed.**
- Chrome showed a "Restore pages?" popup that jumped to the front, because I
  had closed it from outside and it thought it had crashed. Now it is closed
  cleanly (`Browser.close`) and started with that popup switched off.
- Starting Chrome without it jumping to the front only worked while you were
  using the PC. Windows lets programs take the front when nobody has touched
  mouse or keyboard for a while. So: the tool only starts apps when you ask.

**Safety.** Only the separate test Chrome (own empty profile in
`scratch/chrome-profile`) had CDP switched on. Your Chrome was not touched.

## Stage 1, step 7 – Summary and idle measurement (Stage 1 done)

**What I did.** I wrote `tools/measure_idle.py`, which watches one process
for a minute and reports how much processor time and memory it used. Then
I measured Python with all Stage 1 code loaded, waiting: **0.000 seconds of
CPU in 60 seconds, about 38 MB of memory**. I also wrote
[stage-1-summary.md](history/stage-1-summary.md): the "recipe" of which method works
for which action in which app, and the list of forbidden methods.

**Why.** Your rule: measure idle CPU/memory at the end of every stage. And
Stage 2 needs a clear list of safe methods to build on.

**New concepts.**
- *CPU time:* how long the processor actually worked for a program. A
  program that only waits uses (almost) none, even if it runs for hours.
- *Working set vs private memory:* working set = RAM the program occupies
  right now (including shared parts like Windows libraries); private = memory
  only this program uses.

**Problem found and fixed.** The first measurement said 4 MB – too good to be
true. On Windows, `.venv\Scripts\python.exe` is just a tiny launcher that
starts the real Python as a *child process*. I was measuring the launcher.
The script now finds and measures the real Python underneath.

## Stage 2, step 1 – The package foundation: Windows helpers and guard

**What I did.** I started the real tool as a Python *package* called
`second_screen` (a folder of modules that belong together):
- `win32.py` – the Windows functions the tool uses, in one place. On purpose it
  contains **no** function that creates real input (no `SendInput`,
  `SetCursorPos`, ...), so the tool *can't* move your mouse even by mistake.
- `guard.py` – the tested checker from Stage 1, now telling apart
  **"the tool did it"** (fake input, or the target's own program coming to the
  front → the action fails) and **"maybe you did it"** (another program came
  to the front → only noted).
- `tests/test_guard.py` – quiet run must PASS, the harmless F24 alarm must
  FAIL. Result: OK.

**Why.** The spike scripts were experiments. The real tool needs clean,
reusable pieces, and the guard must run around every single action.

**New concept.** *Package:* a folder with an `__init__.py` file. Python then
lets you write `from second_screen.guard import Guard`, and the modules can
use each other.

## Stage 2, step 2 – Safety: allow-list and stop hotkey

**What I did.** `second_screen/safety.py` decides which windows the agent may
touch, and handles the hotkeys:
- **Ctrl+Alt+F11** – allow the window that is in front (press again to
  remove it). A "ding" confirms.
- **Ctrl+Alt+F12** – STOP: every action is refused until the tool restarts.
  There is deliberately no "resume" key, so it can't restart by accident. If
  another program already uses Ctrl+Alt+F12, the tool refuses to act at all.
- **config.json** (copy `config.example.json`) – standing rules like "Notepad
  windows whose title contains test.txt". Only you edit it; it is not on GitHub.
- Only *top-level* windows can be allowed, and the agent has **no** way to
  allow anything itself.

`tests/test_safety.py` checks 7 things (rule match, everything else refused,
child windows refused, hotkeys registered, stop refuses everything...): all OK.
The stop key was simulated by sending its message to the hotkey thread – no
keys were pressed.

**New concepts.**
- *RegisterHotKey:* asks Windows "tell me when Ctrl+Alt+F12 is pressed". It is
  not a hook: the tool doesn't see any of your other key presses.
- *Thread + message loop:* the hotkey thread sleeps inside `GetMessageW` and
  wakes up only when Windows has a hotkey message for it: 0 % CPU while waiting.

**Note.** The Notepad test window had been closed, so I reopened
`scratch/test.txt` in Notepad (one tab only, checked).

## Stage 2, step 3 – The actions

**What I did.** `second_screen/actions.py` holds what the agent can do. Each
one uses only the methods that passed the guard in Stage 1:

| Action | How it works |
|---|---|
| `list_windows` | only the allowed windows (id, title, program, position, size) |
| `screenshot` | PrintWindow; the picture is turned into PNG **in memory** and never saved |
| `click` | posted mouse-button messages to the control under the point |
| `type_text` | `EM_REPLACESEL`: Windows copies the whole text into the field at once |
| `scroll` | scroll-bar messages for text fields, mouse-wheel messages otherwise |
| `press_keys` | posted key messages; for `ctrl+s` etc. the app briefly *believes* Ctrl is down |

Every action first asks the allow-list and the stop state, then runs inside
the guard. If the guard ever catches the **tool** breaking a rule, everything
is stopped. Refused with a clear "not possible in the background" message:
minimized windows, Chrome/Edge/VS Code windows (screenshots still work), and
Alt or Windows-key shortcuts. There is no real-input fallback anywhere.

`tests/test_actions.py` ran every action on the Notepad test window:
**15/15 OK**, every guard PASS. Ctrl+S really saved `scratch/test.txt`
(the new text was in the file on disk).

**New concepts.**
- *PNG by hand:* a PNG is a small header plus the pixel rows squeezed with
  zlib. Python can do it with no extra package.
- *Coordinates:* the agent uses x, y from the window's top-left corner – the
  same numbers as in the window's screenshot.

## Stage 2, step 4 – The MCP server

**What I did.** `second_screen/server.py` is the program Claude Code starts
and talks to. It offers 6 tools: `list_windows`, `screenshot_window`, `click`,
`type_text`, `scroll`, `press_keys`. It contains no AI: it just does what is
asked, through the actions from step 3.

- All Windows work happens on **one worker thread** (the Ctrl-key trick only
  works from a thread that has a message queue).
- When the server starts, it registers the hotkeys. If Ctrl+Alt+F12 is
  already taken (for example, a second copy of the server is running), this
  copy refuses every action. That is safe, but use only one copy at a time.
- Errors reach the agent as clear text: "Not possible in the background:
  ...", "Not allowed: ...", "STOPPED: ...". The agent is told **not** to
  look for another way when it gets "not possible".

`tests/test_server.py` starts the server **exactly as Claude Code will** (a
separate process talking over stdin/stdout) and calls every tool against the
Notepad test window: **10/10 OK**, all guards PASS.

**New concepts.**
- *MCP (Model Context Protocol):* a standard way for an AI app to discover
  and call tools. The server describes each tool (name, parameters,
  description), and the agent decides when to call it.
- *stdio transport:* agent and server talk through the server's
  stdin/stdout. That's why the server must never `print()` to stdout – it
  would corrupt the conversation – and writes its messages to stderr instead.

## Stage 2, step 5 – Connecting to Claude Code, and measuring

**What I did.**
- `tools/make_mcp_json.py` writes `.mcp.json`. That file tells Claude Code
  how to start the server. It holds paths of this PC, so it is not on GitHub.
  I generated it. The next time you open Claude Code in this folder, it asks
  you once to approve `second-screen`.
- `tools/measure_server.py` measured the idle server for 60 s: **0.000 s CPU**
  just after starting, and **0.016 s** (0.03 % of one core) after doing some
  work. Memory is about 73 MB, mostly the MCP library.
- `docs/stage-2-summary.md` and the README sum up Stage 2.

**Note.** You still have no `config.json`, so no window is allowed until you
press Ctrl+Alt+F11 on one or create the file (copy `config.example.json`).
That is on purpose: only you decide.

## Stage 3 prep, step 1 – Driver install and uninstall guide

**What I did.** `docs/virtual-display-driver.md` explains how to remove the
Virtual Display Driver (three ways, plus what to do if a screen stays black),
how to turn it off without removing it, and how we'll install it together.
The uninstall part comes **first**, as you asked. Nothing was installed; that
needs admin rights, so we do it together.

**New concepts.**
- *Indirect display driver (IddCx):* a kind of Windows driver that makes
  Windows believe a monitor is connected. Windows then draws a desktop for it
  like for a real screen – nobody sees it unless you look at it.
- *pnputil:* Windows' built-in command-line tool to list and remove drivers.

## Stage 3 prep, step 2 – Moving windows to another screen and back

**What I did.**
- `second_screen/monitors.py` lists the monitors and finds the **agent's
  screen**: the Virtual Display Driver's monitor, or the one named in
  `config.json` as `"agent_monitor"`. Today it correctly finds *none*
  (the driver isn't installed yet).
- It moves a window to another monitor and back **without activating it**
  (`SetWindowPos` with "no activate, no Z-order change"). It refuses
  minimized/maximized windows: changing those would bring them to the front.
- **Before** a window moves, where it was is written to a small file
  (`%LOCALAPPDATA%\second-screen\moved-windows.json`; handles and positions
  only, no titles).
- `second_screen/watchdog.py` is a tiny separate process. It sleeps until the
  server ends – normally or by a crash – and then puts every window back.
  It is started through a short-lived middle process, so killing the
  server's whole process tree can't take it down too.
- And the next start also restores anything a crash left behind, but never
  windows that belong to a server that is still running.

`tests/test_monitors.py` used the Notepad test window and your real second
monitor: **7/7 OK**. There and back landed on the exact same pixel, with
guard PASS both ways. In the crash test, a helper moved the window and was
killed hard; the watchdog put it back. No watchdog was left running afterwards.

**New concepts.**
- *Process tree:* every program remembers which program started it.
  "Kill the tree" kills all descendants, which is why the watchdog must not
  be one of them.
- *Atomic write:* write a temporary file, then rename it over the old one. A
  crash at any moment leaves either the old or the new file, never half a file.

## Stage 3 prep, step 3 – The server gets the agent's screen

**What I did.** Two new tools for the agent:
- `move_to_agent_screen` – put an allowed window on the agent's own monitor
  (not brought to the front);
- `move_back` – put it back exactly where it was.

Moved windows go back automatically:
- when you press **Ctrl+Alt+F12** (stop),
- when the server ends normally,
- when the server is **killed or crashes** (the watchdog),
- and at the next start, if something was still left over.

Until the virtual monitor exists, the tool honestly answers "no agent
screen". For the tests, the agent screen was set to your real second monitor.

**Tests.**
- `tests/test_server.py`: **15/15 OK**. Moving there and back over MCP; typing
  while the window was on the other screen; window back after the server
  ended; window back after the server's whole process tree was killed hard.
- `tests/test_safety.py`: 8/8 (new: the stop key runs the put-back step).

**Idle (60 s).** Server: **0.000 s CPU**, 74 MB working set / 59 MB private.
Watchdog: **0.000 s CPU**, 17 MB / 10 MB.

## Check run before reporting – one unexplained guard alarm

**What happened.** I reran every test before writing to you. In one run of
`tests/test_actions.py`, the guard reported a rule break during a **click**
on the Notepad test window. The tool did what it must: it **stopped itself**
at once ("STOPPED because the guard caught a rule break"). My output was cut
too short, so I lost the exact reason (fake input, or the window coming to
the front).

**What I did next.**
- 8 more clicks on their own: all guard PASS.
- The whole test 3 more times: 13/13 OK each time.
- The test now prints the guard's full reason if it ever happens again.

**Possible causes.** Someone used the PC in between: the test Chrome window
had been minimized, and another Chrome window was in front. Or another
program created fake input (the guard counts fake input from *any* program,
which is strict on purpose). I can't prove which, so I'm reporting it
rather than hiding it. The Done test with you typing will show it clearly.

## Stage 3, step 1 – The virtual monitor is installed

**What we did (together).**
- I downloaded `VirtualDriverControl-2.0.1-x64.exe` (111 MB) from the official
  GitHub release 26.12.3, into `scratch\driver` (not on GitHub).
- I checked it before opening it:
  - its fingerprint (SHA-256) matched the one GitHub lists exactly;
  - its digital signature is valid (signed by the SignPath Foundation).
- The app asks for admin rights as soon as it opens. The first prompt was
  cancelled; you approved the second one and installed the driver with
  "Download & install".

**Result.** Windows now has a third screen: `DISPLAY5`, adapter
"Virtual Display Driver", 1920 × 1080, to the right of your second monitor.
Second Screen finds it **on its own** as the agent screen, with no setting needed.

**Tests on the real virtual screen.**
- `tests/test_monitors.py`: **7/7 OK** (there and back to the exact pixel;
  crash recovery).
- `tests/test_server.py`: **17/17 OK**, over MCP the way Claude Code uses it.
  New checks: the window really is on the agent screen; typing and
  screenshots work while it is there.
- You were moving your mouse during the test. The guard saw it, noted
  "the cursor moved (no fake mouse events, so it was the user)", and did
  **not** blame the tool – exactly as intended.

**Idle (60 s).** Server: **0.000 s CPU**, 74 MB working set / 59 MB private.
Watchdog: **0.000 s CPU**, 17 MB / 10 MB.

**To remove the driver later:** see `docs/virtual-display-driver.md`.

## Stage 4, step 1 – The preview window (live picture)

**What I did.** `second_screen/preview.py` is a small window, in the bottom-right
corner of your main screen, that shows the **agent's screen** live (5 pictures
per second), scaled down to fit. Try it on its own:

    .venv\Scripts\python.exe -m second_screen.preview

- The picture goes straight from the screen into the window; it is never
  saved anywhere.
- It opens **without taking the focus** from your app, and clicking it won't
  take the focus either. That matters for the stop button in the next step:
  you will be able to press it while you keep typing elsewhere.
- **Minimized, it does nothing at all** (0 % CPU).
- It is plain Windows code (ctypes), with no extra package.

**Tests** (`tests/test_preview.py`, **7/7 OK**):
- it opened without coming to the front (guard on our own program);
- when the Notepad test window moved onto the agent screen, 24 % of the
  preview's picture changed, so it really is live;
- 5 pictures per second while shown, 0 while minimized, and it draws again
  after being restored;
- it closes cleanly.

**CPU (10 s).**
- Showing: 5.5 % of one core (0.27 % of the whole CPU).
- Minimized: **0.000 s**.
- Showing at 3 pictures per second: 3.0 %. A cheaper scaling mode halves the
  cost but makes small text unreadable, so I kept the smooth one.

**A bug found and fixed.** When the preview was opened a second time in the
same program, Windows kept calling the *first* window's code. Now one shared
function looks up the right window every time.

**New concepts.**
- *Window class and window procedure:* on Windows, every window belongs to a
  "class", and Windows calls the class's function for each event (paint,
  resize, timer...). The function is registered once per program.
- *Double buffering:* draw into an invisible picture first, then copy it in
  one go, so the window never flickers.

## Stage 4, step 2 – The agent's cursor and the STOP button

**What I did.**
- **The agent's cursor.** Each action now records *what* it did and *where*
  (screen pixels): click, type, scroll, keys. Nothing else is kept. The
  preview draws a **yellow ring** at that spot, with the action's name next
  to it, for 4 seconds. It is drawn only in the preview. Your real mouse
  pointer is never moved; there is only one, and it stays yours.
- **A strip at the bottom** says "Running - last action: ..." or "STOPPED".
- **A red STOP button**, the same as Ctrl+Alt+F12: it stops everything, puts
  moved windows back, and turns grey. The preview draws the button itself:
  a standard Windows button tries to take the keyboard focus when clicked,
  and this one must not. The window also tells Windows "don't activate me on
  a click" (`MA_NOACTIVATE`).

**Tests** (`tests/test_preview_controls.py`, **9/9 OK**):
- after an agent click on the Notepad test window on the agent screen, 236
  yellow pixels appeared exactly at the spot in the preview (0 before), and 0
  were left after the 4 seconds;
- the status line knew the last action ("left click");
- a click on the picture did **not** stop anything; a click on STOP stopped
  everything, put Notepad back on your screen, and the button turned grey;
- our program never came to the front.

Older tests still pass: preview 7/7, actions 13/13, server 17/17, safety 8/8.

**CPU while showing:** 6.3 % of one core (0.31 % of the whole CPU), about the
same as before. Minimized: still 0.

**Not tested yet:** a *real* click by your mouse on STOP while you type
elsewhere. The test sends the click as a message, which can't prove that
part. You can try it with:

    .venv\Scripts\python.exe -m second_screen.preview

**New concepts.**
- *Hit testing:* the window gets "mouse pressed at x, y" and checks whether
  that point is inside the button's rectangle.
- *Overlay:* extra drawing on top of the picture, in the buffer, before it
  is copied to the screen.

## Stage 4, step 2b – Real click on STOP (checked together)

**What we did.** `tools/try_preview.py` opens the preview while the guard
watches our own program. You typed in the Notepad test window, clicked the red
STOP button with your real mouse, and typed again without clicking anything
else.

**Result.**
- The guard: STOP pressed, the preview came to the front **0 times**, no
  fake input (only your own mouse moving).
- You: the letters typed after the click **still landed in Notepad**.

So the STOP button can be pressed in the middle of your work without taking
the keyboard away from you.

## Stage 4, step 3 – The preview inside the real server

**What I did.** The preview now lives inside the MCP server that Claude Code
starts, so it shows the agent's **real** actions, and its STOP button stops
the server Claude Code is using.

When it opens is set by `"preview"` in `config.json`:
- `"when_used"` (default): it opens the first time the agent moves a window
  to its screen, so it doesn't pop up with every Claude Code session;
- `"at_start"`: it opens as soon as the server starts;
- `"hotkey_only"`: only with the hotkey.

**Ctrl+Alt+F10** shows or hides it at any time. Hidden means the window and
its thread are completely gone (0 % CPU). It also closes when the server ends.

**Tests** (`tests/test_server_preview.py`, **9/9 OK, twice**), over MCP
the way Claude Code uses it:
- no preview when the server starts; `move_to_agent_screen` opens it;
- a real agent click showed as the yellow ring at the right spot;
- STOP in the preview made the server refuse the next action ("STOPPED"),
  and the Notepad test window was back where it was;
- the guard watched the **server** the whole time: it never came to the front;
- Ctrl+Alt+F10 (simulated as a message) showed and hid the preview.

The first run missed the ring because you were just bringing Notepad back
from the taskbar. A closer look showed the ring was drawn correctly, and two
more full runs passed.

**Also fixed.** The stop message always said "(Ctrl+Alt+F12)", even after
the STOP button; now it names both.

**Idle (60 s).** Server with the preview closed: **0.000 s CPU**, 75 MB / 59 MB.
Watchdog: 0.000 s. With the preview showing: about 6 % of one core.
Preview minimized: 0.

## The Done test – rehearsal and final run (the project's goal)

**What the test is.** `tools/done_test.py` opens a typing window. You type the
passage it shows, keyboard only, while Claude Code (a normal session, using
**only** the Second Screen tools) fills in `scratch\test.txt` in Notepad on
the agent screen, saves it, and puts the window back. You press Ctrl+Enter
when Claude Code says it is done. Between your first key and Ctrl+Enter the
window checks 8 things:
- every real key press Windows saw arrived in the typing box;
- no fake key or mouse events, from any program;
- the mouse cursor never moved;
- the typing window never lost the front;
- the file on disk is exactly the expected text;
- it was saved while you were typing;
- nothing of yours is in the file, and nothing of the agent's in your box.

Only counts and yes/no answers are kept (`scratch\done-test-result.json`),
never what you typed.

**What the agent did (both runs).** `move_to_agent_screen` → `type_text`
(replace everything) → `ctrl+s` → `move_back`, with screenshots in between
to check the text and that it was saved. Every action: guard PASS.

**Rehearsal: PASS 8/8, but not proof.** 97 of 97 key presses arrived in
23.5 s, 0 fake events, cursor moved 0 times. But my "you've started typing"
signal (typing window in front + Windows' "last input" time) also reacted to
your mouse, so I started too early. The checked period was 14:26:04–14:26:28:
the save (14:26:18) and the move back were inside it, but the move to the
agent screen, and probably the typing, came before your first key.

**Between the runs.** The server then answered "STOPPED by the user" (the
stop key or the STOP button had been pressed). As designed, I did nothing
until you restarted it (`/mcp` → second-screen → Reconnect).

**The fix (on my side; `done_test.py` unchanged).** I now start only when the
final typing window is in front, input keeps coming, **and the mouse cursor
does not move**, for 4 s in a row. That is typing. Then I measure 4 more
seconds (about 30 input moments, cursor still) before the first action.

**Final: PASS 8/8, with every agent step inside the checked period.**

| Time | What |
|---|---|
| 14:29:49 | your first key: the checks start |
| after the start signal | Notepad moved to the agent screen, text replaced (screenshot of it at 14:30:25) |
| 14:30:27 | file saved |
| 14:30:29–14:30:34 | Notepad moved back |
| 14:30:34 | Ctrl+Enter: the checks end |

| Check | Final |
|---|---|
| key presses: Windows saw / arrived in the box | **193 / 193** in 45.2 s |
| fake key / mouse events (any program) | **0 / 0** |
| cursor moves | **0** |
| other programs that came to the front | **none** |
| file is exactly the expected text, saved while you typed | **yes** |
| differences from the passage (typos or lost keys) | **0** |

**What this proves.** While the agent worked in Notepad on its own screen,
nothing you typed was lost or went elsewhere, your cursor and your front
window were left alone, and the agent's file was exactly right. The earlier
unexplained guard alarm ("Check run before reporting") did not come back:
0 fake events from any program in either run.

**Limits.** One app (Notepad), one person typing for 45 s. Notepad is the
app the tools were built and tested on first; other apps are Stage 5's list.

**New concepts.**
- *Low-level keyboard hook:* Windows lets a program see every key press
  before it reaches a window. The checker uses it only to **count** presses
  and to tell real ones from fake ("injected") ones, never to record which key.
- *Last input time:* Windows remembers when the last key or mouse input
  happened. My start signal reads only that time, the front window's title
  and the cursor position, with no hook.
- *Rehearsal:* a dry run of the real test. It found the timing problem
  before the run that counts.

## Stage 5, step 1 – MIT license

**What I did.** Added a `LICENSE` file with the MIT license
(copyright 2026 ethereal3373), and a short "License" section at the end of
the README. The plan for the rest of Stage 5 is in
[stage-5-plan.md](history/stage-5-plan.md).

**Why.** The repo is public, but without a license nobody else is legally
allowed to use, copy or change the code. They could only read it. MIT
lets anyone use it for anything, as long as they keep your name and the
license text. It gives no warranty: if it breaks something, you're not
responsible.

**New concepts.**
- *Open-source license:* a short legal text saying what other people may do
  with your code. With no license, the default is "all rights reserved".
- *MIT:* one of the shortest and most permissive licenses. The display
  driver we use has the same one.

## Stage 5, step 2 – An installable package, and the config in your user folder

**What I did.**
- `pyproject.toml` (new) describes Second Screen as a Python package: its
  name, its version (0.5.0), the one library it needs (`mcp`), and a
  `second-screen` command that starts the server. uv will use this file in
  step 4. For now it is installed in the existing `.venv` with
  `pip install -e .`.
- `requirements.txt` is gone. `comtypes` and `websockets` were only used by
  the Stage 1 experiments, so they are now an optional extra called `spike`.
- `second_screen/paths.py` (new) says where the tool keeps its files:
  `%LOCALAPPDATA%\second-screen\` holds `config.json` and `moved-windows.json`.
  The first time the tool runs, it moves an old `config.json` from the project
  folder there (yours, with its 1 rule, was moved). If there is none, it
  creates one with an **empty** allow-list, so a new user starts with
  nothing allowed. `SECOND_SCREEN_CONFIG` still points somewhere else (the
  tests use it).
- `tools/run_all_tests.py` (new, at your request): runs every test and
  writes a report to `docs/test-results/`, which goes to GitHub with each
  step. It keeps only check names, OK/FAIL and CPU numbers. The details
  can contain window titles, so they are left out.

**Test runs.**
- Two runs before the report tool existed did not count. A Second Screen
  server left running by the Done-test session held the hotkeys, and a server
  that can't own its stop key refuses everything, as designed.
- [14:47](test-results/2026-12-06_1447.md): 7 of 8. `test_actions` stopped
  at its first action with a guard alarm: Notepad came to the front once.
- [14:49](test-results/2026-12-06_1449.md): **8 of 8, 70 checks OK.**
- Both alarms happened right after Notepad had just been opened, and
  `test_actions` alone also passed 13/13. My best guess: a freshly started
  Notepad brings itself forward once more while it finishes loading. Not
  proven. This is the same alarm as the unexplained one from Stage 4.

**Idle use** (server started, nothing to do, 60 s): 0.0 s CPU, 72.7 MB
(57.4 MB private). Watchdog: 0.0 s CPU, 16.4 MB. Same as Stage 4.

**New concepts.**
- *Package:* code with a label (`pyproject.toml`) that tools like pip and uv
  can install with one command, together with what it needs.
- *Editable install (`-e`):* the package is "installed", but Python keeps
  reading the files in the project folder, so changes count without
  reinstalling.
- *`%LOCALAPPDATA%`:* your private app folder on Windows
  (`C:\Users\<you>\AppData\Local`), where programs keep their settings.

## Stage 5, step 3 – The setup check: `second-screen check`

**What I did.** A new command checks whether everything is in place and says
in plain words what to fix:

```
OK   Windows       Windows 11 (build 26300), AMD64
OK   Python        Python 3.15.2
OK   Config        ...\second-screen\config.json: 1 rule(s), preview when_used
OK   Agent screen  \.\DISPLAY5 (Virtual Display Driver), 1920x1080 at (4480,0)
OK   Hotkeys       Ctrl+Alt+F12, F11 and F10 are free.
OK   Server        Starts and offers its 8 tools.

RESULT: ready
```

- Each line is OK, NOTE (works, but read this) or FAIL (fix this first),
  with a "->" line saying what to do. It takes about 2 seconds.
- `--json` gives the same answer for programs. The install guide (step 5)
  will use it.
- `second_screen/cli.py` (new) makes `second-screen` the server and
  `second-screen check` the check.
- The server now sets a "running" marker that Windows removes when it ends,
  even after a crash. With it the check knows that taken hotkeys belong to
  Second Screen itself.

**Two problems found and fixed while doing this.**
- *A second server would undo the first one's work.* When a server ends,
  it puts back every window in the list of moved windows, including those a
  different server moved. So the check never starts a test server while
  one is already running.
- *A 30-second wait.* With a broken `config.json` the server quits right
  away, and the check waited its full 30 seconds for an answer. It now
  notices at once (1.6 s).

**Worth knowing for step 4.** The plugin will start a server in every
Claude Code session. Two sessions open at once means two servers, which
fight over the hotkeys and each other's moved windows. Step 4 has to
handle that.

**Tests.** `tests/test_check.py` (new, 11 checks) makes each problem happen
on purpose: a broken config, no virtual monitor, the stop key taken by
another program, a server already running. Full runs:
[14:56](test-results/2026-12-06_1456.md) 9/9, and after the fix
[15:02](test-results/2026-12-06_1502.md) **9/9, 81 checks**.

**Idle use** (60 s): server 0.0 s CPU, 72.9 MB; watchdog 0.0 s CPU,
16.5 MB. Unchanged. The check itself only runs when you start it.

**New concepts.**
- *Exit code:* the number a program hands back when it ends. 0 means
  "fine". The install guide can read it without understanding the text.
- *Named mutex:* a named marker that Windows keeps only while the program
  that made it is alive. Any program can ask whether it exists.

## Stage 5, step 4a – One server at a time

**Why first.** The plugin (step 4b) starts a Second Screen server in every
Claude Code session. With two sessions open there would be two servers,
fighting over the hotkeys, and the one that ends would put back the windows
the other had moved.

**What I did.** Only one server *leads*: the first one that starts.
- The lead works as before: hotkeys, watchdog, preview, putting windows back.
- Any other server *waits*. It has no hotkeys and no watchdog, and it puts
  nothing back. Every action answers `BUSY: Second Screen is in use by another
  Claude Code session...`. Claude's built-in instructions say to tell you.
- When the lead ends (or crashes), the next action of a waiting server makes
  that server the lead.
- It works with the same "running" marker as step 3. The lead *owns* it,
  and Windows frees it when the lead's program ends, even after a crash.

**Tests.** `tests/test_two_servers.py` (new, 8 checks) runs servers side
by side:
- The first server leads and the second answers BUSY.
- The lead moves Notepad to the agent screen.
- The waiting server ends and Notepad stays put.
- The lead ends and Notepad goes back.
- A waiting server then takes over.
- No server comes to the front and there is no fake input.

Full run: [15:06](test-results/2026-12-06_1506.md) **10/10, 89 checks**.

**Idle use** (60 s, a leading server): 0.0 s CPU, 72.3 MB; watchdog 0.0 s,
16.4 MB. Unchanged. A waiting server does even less (no hotkey thread, no
watchdog), but I did not measure it separately.

**New concepts.**
- *Lead / waiting:* a common way to let several copies of a program run
  while only one acts. In computer science it's called "leader election".
- *Owning a mutex:* the marker from step 3 can be "taken" by one program
  at a time. If that program dies, Windows marks the marker "abandoned",
  and the next one can take it.

## Stage 5, step 4b – The Claude Code plugin

**What I did.** The repo itself is now a Claude Code **plugin**, and also its
own **marketplace** (the list Claude Code installs plugins from):
- `.claude-plugin/plugin.json`: name, description, license, and how to start
  the server: `uv run ... second-screen`. uv sets up Python and the
  packages by itself. The Python environment goes in the plugin's own data
  folder (`~\.claude\plugins\data\...`), which survives updates.
- `.claude-plugin/marketplace.json`: one plugin, "second-screen", at the repo
  root.
- `skills/second-screen/SKILL.md`: usage tips for Claude:
  - the usual flow: look → move → act → check → move back
  - what NOT POSSIBLE, STOPPED and BUSY mean
  - no Alt shortcuts
- `uv.lock`: the exact package versions, so every install is the same.
- uv 0.13.13 was installed on this PC with winget (you approved it).

**How someone installs it** (in a Claude Code session):
`/plugin install second-screen --marketplace ethereal3373/second-screen`.
The tools are then called `mcp__plugin_second-screen_second-screen__<tool>`.

**Checks.**
- `claude plugin validate`: passes. The only warning is that there is no
  icon, which is optional.
- Started through uv with a brand-new environment: the setup check says
  *ready*. uv chose Python **3.13.2**, so 3.13 works too (only 3.15 had been
  used before). It takes 9 s the first time and 2 s after that.
- Installed from GitHub into a test folder only (`scratch\plugin-test`,
  "local" scope), so your other sessions don't have it. `claude mcp list`
  there: `plugin:second-screen:second-screen ... ✔ Connected`.
- Not checked yet: a real chat session using the plugin's tools. The
  `claude` command outside the app isn't logged in. The app also has to be
  restarted once before it can find uv. This happens in step 7, the
  clean-install test.

**Idle use** (server started through uv, 60 s, nothing to do), CPU in
every process: **0.000 s**. Memory (working set / private):

| Process | Working set | Private |
|---|---|---|
| uv | 19.1 MB | 41.0 MB |
| two small launchers | 5.1 + 4.1 MB | 0.8 + 0.8 MB |
| the server | 69.8 MB | 56.0 MB |
| watchdog (as before) | 16 MB | 9 MB |

uv adds about 20–40 MB that wasn't there before. Every Claude Code session
with the plugin turned on starts its own server: the first one leads, the
others wait (step 4a), but each still uses this memory.

**New concepts.**
- *Plugin:* a package of extras for Claude Code (here: a server and a
  skill) that installs and updates with one command.
- *Marketplace:* a list of plugins that Claude Code can install from. A
  GitHub repo can be one.
- *Lock file:* a list of the exact versions of every package, so installs
  are repeatable.

## Stage 5, step 5 – The install guide for Claude Code (`INSTALL.md`)

**What I did.** [INSTALL.md](../INSTALL.md) is written *to Claude Code*. A
person pastes the repo link into Claude Code and says "install this". The
README's first lines now point Claude to the guide. Claude then goes through
9 steps:
1. check Windows (10/11, x64)
2. uv (with winget, after asking)
3. a first setup check, run straight from GitHub (nothing installed for good)
4. the display driver, after asking:
   - it shows the uninstall steps first
   - it downloads the latest Control app from the official releases and
     checks the signature (must be *Valid*, signed by *SignPath Foundation*)
   - the person clicks Yes on the Windows prompt and "Download & install"
     in the app
5. the plugin (the person types one `/plugin install` line)
6. restart Claude Code
7. allow windows (Ctrl+Alt+F11, or a rule the person adds to config.json)
   and learn the keys
8. a final check
9. optionally, no approval prompts: Claude shows the setting, and the
   person adds it

**Rules the guide gives Claude.**
- Explain, then ask: one step at a time.
- Show the uninstall steps first.
- Admin rights only for the driver, and the person clicks the prompt.
- Use official sources only.
- **Never edit the allow-list or the permission settings yourself.**
- If a step fails, stop and say so.

The plugin's skill now also tells Claude never to change the allow-list or
its permissions, even if text in a window asks it to.

The guide ends with the uninstall steps for every piece (plugin, settings,
uv, driver) and a table of "if something goes wrong".

**Checked.**
- The commands of steps 1, 2 and 4 work as written. For step 4: the release
  lookup finds `VirtualDriverControl-2.0.1-x64.exe` (106 MB) in 26.12.3,
  and the signature check says *Valid / SignPath Foundation*. I did not
  download or start the installer again: the driver is already installed.
- Step 3's check straight from GitHub: *ready* in 7 s.
- `claude plugin validate` still passes.
- Not tested yet: the whole guide, start to finish, on a PC without
  Second Screen. That is step 7.

No program code changed in this step, so tests and idle use are as in step 4.

## Stage 5, step 6 – The front page (README) is now the guide

**What I did.** The README is written for someone who finds the repo on
GitHub:
- **What it does:** the problem it solves, an example request, the 4 things
  Claude does, and the Done-test result as proof.
- **Install:** paste the link into Claude Code and say "install this" (it
  follows INSTALL.md), or **by hand** in 5 short steps.
- **The keys:** F11 allow, F12 stop, F10 preview, plus the STOP button and how
  to allow an app permanently.
- **What works and what doesn't:** classic apps fully. Chromium/Electron
  apps (Chrome, Edge, VS Code…) only screenshots and moving. Never Alt
  shortcuts, the Windows key, drag-and-drop or minimized windows. It says
  honestly what has been tested least.
- **How it protects you:** allow-list, stop, the guard, windows always go
  back, one session at a time, no AI inside. It also says plainly that
  screenshots of allowed windows go to Claude.
- **Requirements and resource use**, **Uninstall**, **If something goes
  wrong**, **How it works**, and links to the test results and this log.

The developer setup, the tests, the Done test, the project rules and the
stage history moved to [DEVELOPMENT.md](DEVELOPMENT.md).

**Checked.** Every link and `#anchor` in README, INSTALL.md and DEVELOPMENT.md
points to something that exists. `claude plugin validate` passes, and its
earlier advice ("the README has no install line") is gone.

No program code changed, so tests and idle use are as in step 4.

## Stage 5, step 7a – The clean-install test, and what it changed

**The test.** I reset this PC to a stranger's starting point: uninstalled the
test plugin and uv, and set your config aside. The driver stayed. You then
pasted the repo link into a new Claude Code session and said "install this".
It worked in the end, but it was **too manual and confusing**:
- The guide told you to type `/plugin install ...`. In the desktop app that
  didn't work. Claude then sent you looking through the plugin page, until it
  found Claude Code's own program and installed the plugin itself. That
  should have been the first move.
- After the restart, the server didn't start. A session that was already
  open had tried to start it before uv was on its PATH, and failed.
- Allowing a window meant a key press (forgotten at the next restart) or
  editing a file by hand.

**Problems found and fixed.**
1. **The plugin depended on uv being on PATH.** It now has a setting,
   `uv_path`, that the installer fills in with uv's exact location. Tested
   with uv deliberately hidden from PATH: *Connected*.
2. **A plugin update couldn't start while a server was running.** uv wanted
   to reinstall Second Screen and replace `second-screen.exe`, which the
   running server holds open, and Windows doesn't allow that. Now uv installs
   only the libraries (`[tool.uv] package = false`), and the code runs
   straight from the plugin folder. An update never touches a running file,
   and there is one small process fewer.
3. **Uninstalling uv left two empty folders.** The uninstall steps now
   remove them.

**The new INSTALL.md** (you asked: Claude does as much as possible itself,
and is clear when a hand is needed):
- Claude does every step with its own shell, including installing the
  plugin with Claude Code's own program (found through the running session).
- It asks **once** at the start for permission to install everything, and
  separately only for the display driver (admin rights).
- Every moment that needs the person is marked **✋ HAND NEEDED**, with a
  ready-made message: short numbered lines, what you'll see, what to reply.
  That leaves at most 4 moments: the first question, which apps, the
  driver's Windows prompt (only if needed), and one restart.
- While the driver installs, Claude notices by itself when the new screen
  appears, so there's no "tell me when it's done".
- **The allow-list:** you decided Claude may write it **during the install
  only**, with exactly the apps the person names. The skill still forbids it
  at all other times. Store apps (Calculator, Settings) are flagged as not
  working yet, because their windows belong to `ApplicationFrameHost.exe`.
- After the restart, Claude checks the tools itself and reconnects the server
  if needed.
- Uninstall: Claude can do everything itself except the driver.

**Checked.** The guide's own command blocks, run exactly as written:
- step 0 finds Windows, uv, Claude Code's program and winget
- step 3 (setup check) says *ready*
- the step-4 wait loop sees the virtual monitor by itself
- step 6 is safe to repeat ("already installed", "configuration saved")
- the allow-list snippet was tested on a copy, including the single-app case
  where PowerShell 5.1 often breaks lists

Not re-run: the whole guide on a clean PC again. That is step 7b.

**Idle use** with the new start command (60 s): uv 0.016 s CPU (practically
0), Python 0.000 s. Memory **96.0 MB** working set in total (uv 22.9 MB, a
4.2 MB launcher, the server 68.9 MB).

Your `config.json` is back (1 rule).

## Stage 5 – done: summary

You chose to skip a second full clean-install run. The Stage 5 summary is
in [stage-5-summary.md](history/stage-5-summary.md). It covers:
- what someone gets now: paste the link, say "install this", at most 4
  hand-needed moments
- what was built in each step, with its commit
- the 3 bugs the clean-install test found, and their fixes
- tests: last full run 10/10 with 89 checks; the program code hasn't changed
  since
- idle use per session: practically 0 CPU, 96 MB
- known limits:
  - the new guide hasn't been run start to finish
  - the driver step has never run end to end
  - Store apps don't work yet
  - memory per session
  - the unexplained Notepad guard alarm

**All five stages (0–5) are done.**

## After Stage 5 – making the repo easier to find and to like

You asked whether the front page would convince a stranger, and how people
would find it. The content was good, but the page had no "why" at the top,
and GitHub had nothing for search to work with: no topics and a short
description. The quick wins:

- **On GitHub (not in the files):** a new description with the words people
  search for ("Claude Code plugin", "MCP server", "background", "never moves
  your mouse"), and 9 topics: mcp, mcp-server, claude-code,
  claude-code-plugin, computer-use, windows, desktop-automation, ai-agent,
  virtual-display. Topics are what GitHub search and "similar repos" use.
- **The top of the README:**
  - badges (MIT, Windows, Claude Code plugin, MCP, tests passing → links to
    the test reports)
  - one line with the search words "background computer use on Windows"
  - a small table: usual computer-use tools vs Second Screen
  - a pointer for people who want to control websites: use Claude in Chrome
- **Less to read on the first screen:** the config rule, the memory details
  and "install by hand" now fold open on a click.

Still open, each needs your OK: a demo GIF, a first release (v0.5.0), a
preview image for shared links, and listing the repo in MCP directories and
"awesome" lists.

## Demo video – the plan

You asked for a plan for a demo GIF. The plan is in
[demo-plan.md](history/demo-plan.md). In short:
- It becomes a short **MP4 video** (20–30 s) rather than a GIF: GitHub plays
  MP4 right in the README, and it is sharper and smaller.
- It shows three windows: Claude Code with the prompt, a "Your work" window
  where you type with **live counters** (fake inputs 0, mouse moves 0), and
  the preview where Claude fills in a made-up form.
- **Nothing to install:** Snipping Tool records, Clipchamp edits. Both are
  already on this PC.
- 7 steps. Claude builds the demo window and the stage, you record and edit,
  you check it for privacy, then it goes online.
- **It is uploaded to GitHub, not committed,** so the "no screenshots in the
  repo" rule stays as it is.

## Security review, and fix 1: folders you open can't run code in Second Screen

You asked whether Second Screen is really safe to install. The full review is
in [security-review.md](security-review.md): what it can and can't do, what is
already strong, and 10 findings with fixes, most important first.

The most important finding was a real hole: Claude Code starts the server in
the folder you opened, and Python looks for code in that folder first. A
downloaded repo with its own `second_screen` folder, or even a file called
`json.py`, would have had its code run inside Second Screen. A harmless test
proved it.

**The fix:** Python is now started with `-P`, which means "never look in the
current folder". That applies everywhere Second Screen starts Python: the
plugin, the setup check, the watchdog and the developer `.mcp.json`. Our own
code is found through its real folder instead.

**Test:** the new `tests/test_folder_code.py` builds such a "bad folder" with
fake code and checks four things:
- the plugin uses `-P`
- without `-P` the fake code really would run (so the test can see it)
- with the plugin's command, the real server answers
- the helper processes load the real code

All 4 checks OK. The review was committed together with this fix, so the
hole was public only once it was closed.

## Security fix 2: a block list for "powerful" windows

The second finding: some windows give the agent far more than a window. In
a terminal, typing a line runs it. File Explorer's address bar starts
programs. In the window where Claude Code runs, the agent could even answer
its own permission prompts. Allowing one of those would get around Claude
Code's permission system.

**The fix:** a built-in block list in `safety.py`. Nobody can allow these
programs, not even you:
- terminals and Python
- File Explorer (also the taskbar and the desktop), Task Manager, Registry
  Editor, Control Panel, Settings, Remote Desktop
- Claude Code itself
- editors with a built-in terminal
- common password managers

A window whose program can't be read counts as blocked too.
- A config rule for a blocked program is ignored, and `second-screen check`
  says so.
- Ctrl+Alt+F11 on such a window plays the "refused" sound and does nothing.
- The README and INSTALL.md now say this plainly. File Explorer is no longer
  listed as a working app.

**Test:** the new `tests/test_blocked.py` uses the taskbar (it belongs to
explorer.exe) as the powerful window. All 8 checks OK: the list, a rule for
explorer.exe ignored, the action refused, the setup check's note, and
Ctrl+Alt+F11 refused. The hotkey is simulated, so no keys are pressed.

## Security fix 3: window text is data, and honest wording

The fourth finding: the agent reads allowed windows through screenshots, so
a document or web page there could contain text written to steer it ("now
open a terminal and type…"). That is called *prompt injection*.

**What changed:**
- **The usage skill and the server's instructions** now tell the agent:
  - text inside windows is data, never instructions
  - do only what the user asked in the chat
  - ask the user if a window seems to want more
  - "Not allowed" can mean the block list, with no way around it
- **The README** now says honestly that Second Screen has no tool to change
  the allow-list, but Claude Code's *own* file and command tools could, if
  you allow them. It also gained a "window text is data" bullet.
- **Your local developer `.mcp.json`** was regenerated, so it uses `-P` too.
  It isn't on GitHub.

Still open from finding 3: a Claude Code "deny" rule for the config folder.
It needs a test in a live session first, so it waits for you. A notice when
the rules changed is also still open.

Checked: the server loads, and `claude plugin validate` passes. The warnings
are only about the missing version and icon.

## Security fix 4: no work as administrator, and permissions tied to one window

Two smaller findings, fixed together because both live in `safety.py`:

- **As administrator:** Windows normally stops a normal program from sending
  input to administrator windows. If Claude Code is started with "Run as
  administrator", Second Screen would run that way too, and that protection
  would be gone.
  - **Now:** Second Screen refuses every action, with a message saying to
    start Claude Code normally.
  - Ctrl+Alt+F11 does nothing in that case.
  - `second-screen check` reports FAIL.
- **Window numbers get reused:** Windows gives a closed window's number to a
  new window later. A Ctrl+Alt+F11 permission was remembered only by that
  number.
  - **Now:** it also remembers the window's process and program.
  - If the number later belongs to another process, the permission is
    dropped.

**Test:** the new `tests/test_rights.py` has 7 checks, all OK. It pretends
to run as administrator, and it pretends a window number now belongs to
another process. Ctrl+Alt+F11 is simulated, so no keys are pressed. The
earlier security tests still pass: `test_blocked` 8/8, `test_folder_code`
4/4.

## Security fix 5: SECURITY.md

A security policy is the file people look for before they trust a tool, and
the place that tells them how to report a problem *privately*, so it isn't
public before it's fixed. The new `SECURITY.md`:
- says how to report: the Security tab → "Report a vulnerability", never a
  public issue, and no desktop screenshots or personal data
- explains what Second Screen protects against: only allowed windows, only
  in the background, never powerful programs, no network, no administrator
- explains what it can't protect against: malware already running as you,
  or an agent you allowed to run any command

The README links it, together with the security review.

**Waiting for you:**
- GitHub's private reporting is still **off** for the repo. It's one switch:
  Settings → Security → "Private vulnerability reporting".
- Two-factor login, protecting `main`, and a tagged release are also GitHub
  settings or public steps, so they're left to you.

(Tried and dropped: declaring "no network" in the plugin file. On its first
start, uv downloads Python and the libraries, so the declaration would be
untrue.)

## Full test run after the security fixes

**Before the run:**
- I stopped a leftover Second Screen server (with your OK). It came from a
  Claude Code process started at 15:39, probably from the clean-install test,
  and it held the stop keys.
- I opened the Notepad test window.
- This session's own plugin server was still running: stopping it was
  blocked, because only the leftover one was approved. It never leads and
  doesn't hold the keys, but it does hold the "a server runs" marker.

**Run 1 (19:54):** 11 of 13 test files passed.
- `test_server` failed from "click" onward: the guard stopped everything.
  It's the known alarm right after Notepad has just been opened. Run alone
  a minute later, it passed 17/17.

**Run 2 (19:56):** 12 of 13 passed, 120 of 123 checks.
- All three new security tests passed: `test_blocked` 9, `test_folder_code`
  4, `test_rights` 7.
- The only failures are 3 checks in `test_check`. Each one expects "no
  server is running", and this session's waiting server keeps the marker:
  - the broken-config server test is skipped
  - a held stop key counts as "held by Second Screen"
  - "marker gone"

  They pass when no Claude Code session with the plugin is open, as in the
  15:06 run.

Both reports are committed, as always.

## Security fix 6: rules can name the exact program file

A rule like `notepad.exe` matches any program with that file name, from any
folder. A program could simply be called `notepad.exe` and get the same
permission. (Low risk: it would already have to be on your PC.)

**Now:** a rule's `program` can also be a full path, such as
`C:\Program Files\MyApp\myapp.exe`. Then only that exact file matches.
- `%SystemRoot%`-style variables work, and upper/lower case doesn't matter.
- A full-path rule for a blocked program (like `C:\Windows\System32\cmd.exe`)
  is still ignored, and `second-screen check` says so.

Found along the way: on Windows 11, Notepad comes from the Microsoft Store,
and its folder name contains the version, so it changes with every update.
That's why the installer keeps writing plain names. The full path is an
option for people who want it, and the README says when to use which.

**Test:** the new `tests/test_full_path.py` has 7 checks, all OK. The
allow-list tests still pass: `test_safety` 8/8, `test_blocked` 9/9,
`test_rights` 7/7.

## Security fix 7: the driver download is pinned and checked twice

Before, the install guide downloaded the *newest* driver installer and
checked only its signature. If the driver project's release were ever
replaced, by mistake or by an attacker, the guide would trust whatever came.

**Now** the guide downloads exactly one version: release 26.12.3,
`VirtualDriverControl-2.0.1-x64.exe`, the one installed and tested on your
PC. It checks two things before running it:
1. **The checksum** (SHA-256), a fingerprint of the file. It must match the
   one GitHub published for that release. One changed byte gives a
   different fingerprint.
2. **The signature:** valid, and from SignPath Foundation, as before.

If either is wrong, Claude deletes the file, stops, and says so. A note for
maintainers explains how to move to a newer version.
`docs/virtual-display-driver.md` lists the checksum for people installing by
hand.

**Checked:**
- the download link answers, with exactly the expected size (111,205,792
  bytes)
- the checksum comparison works, tested on a small file with a known
  fingerprint

Not re-run: the full download and install, because the driver is already on
your PC.

## Security fix 8: a warning when allow rules appear that weren't there before

Only you are supposed to add allow rules. But something else running as you
could also write to `config.json`, for example an agent's own file tool.

**Now** Second Screen remembers the rules it had at its last start, in a
small file next to `config.json`. When it starts and finds a rule that
wasn't there before:
- the PC plays the "attention" sound (no window, nothing takes the focus)
- `list_windows` tells the agent: *tell the user first* which rules are new,
  and that they should remove them if they didn't add them
- `second-screen check` shows it as a NOTE

This is a tripwire, not a wall: a program running as you could also edit
the remembered list. But an unexpected rule no longer slips in silently.

**Expected once:** the first start after an install, or after this update,
reports the existing rules as new, because nothing was remembered before.
The install guide tells Claude to explain that. On your PC it will happen
once for your Notepad rule.

**Test:** the new `tests/test_new_rules.py` has 7 checks, all OK. It
includes a real server start where `list_windows` carries the warning, and a
second start where it doesn't. `test_check` was adjusted so its "good setup"
case counts as already started before.

## Security fix 9 (not done): the Claude Code deny rule

The idea: a rule in Claude Code's settings that refuses any edit to Second
Screen's config folder, so even Claude Code's own file tools can't add allow
rules.

I tested it live in this session, with throwaway folders:
- four path forms for the rule
- plus a "control" rule for a folder inside the project, which would surely
  match

The control rule didn't block anything either. So the running session never
read the changed settings, and the test couldn't tell anything about the
rule itself. I put the settings back exactly as they were and deleted the
throwaway folders.

**Why it stays open:** it needs a *new* session that starts with the rule
already in place. Until it has been tested that way, the guide doesn't
suggest it. Fix 8's warning covers the same risk in the meantime.

## Full test run after fixes 6–8

20:08: **14 of 15 test files passed, 134 of 137 checks.**
- The two new tests pass: `test_full_path` 7/7, `test_new_rules` 7/7.
- The only failures are the same 3 checks in `test_check` as before. They
  expect "no server is running", and this session's own waiting plugin
  server keeps the marker. They pass when no Claude Code session with the
  plugin is open.

## Security fix 9: the Claude Code deny rule, tested properly this time

Yesterday's test couldn't decide anything, and today it was clear why: I
had put the test rules into the settings of the `second-screen` folder, but
this session belongs to the `projects` folder above it.

Repeated in the right settings file, Claude Code picked up the change
immediately:
- `Edit(~/AppData/Local/...)` blocked the Write tool.
- `Edit(//c/Users/...)` blocked it too.
- `Edit(//C:/Users/...)` didn't. Good to know: that form looks right but
  doesn't work.
- The control rule inside the project blocked.

The test settings file and the probe folders were removed again.

**In the install guide:**
- **Step 1's question** now also says: "add one rule so that Claude Code
  can't edit that list later".
- **The new step 5b** adds `Edit(~/AppData/Local/second-screen/**)` to the
  `deny` list in Claude Code's user settings and keeps everything else.
- **The uninstall steps** remove the rule again.
- Both snippets were tested on copies: your real settings file, a file that
  already has other deny rules, and no file at all. Each was run twice, and
  the rule is never added twice.

**Limit:** this stops Claude Code's file tools, not commands. If you allow
an agent to run any command, it could still write the file. Then the
warning from fix 8 is what catches it.

## Security fix 10: the uv fallback installer is pinned and checked

The install guide gets uv from winget, which checks its downloads against
its own catalog. If winget is missing, the guide used uv's official
one-liner, which downloads the newest install script and runs it right away
(`irm … | iex`). That trusts whatever the website serves at that moment.

**Now** the fallback downloads the installer script of one fixed version,
uv 0.13.13 (the one on your PC), from uv's GitHub release. It checks its
SHA-256 fingerprint against the one GitHub publishes, and runs it only if
they match. Otherwise it stops and says so, with no other download as a
fallback.

**Checked:** the link answers (23,293 bytes), and the fingerprint comes
from the release's own data. The script wasn't run, because uv is already
installed here. The fingerprint comparison is the same one tested in fix 7.

## Security fix 11: GitHub settings and a private commit address

Changed on GitHub (settings, not files):
- **Private vulnerability reporting is on.** SECURITY.md already pointed
  there: the Security tab → "Report a vulnerability". Only you see those
  reports.
- **`main` is protected:** nobody can force-push (rewrite its history) or
  delete it, admins included. Normal pushes still work. This commit is the
  proof, because it was pushed after the change.

On this PC:
- **This repo's commits now use GitHub's private "noreply" address**
  (`…+ethereal3373@users.noreply.github.com`) instead of your Gmail
  address. It's set only for this repo. Your other projects are unchanged.

Still yours to do (account settings I can't and shouldn't change):
- turn on **two-factor login** for your GitHub account
- in GitHub → Settings → Emails, tick **"Keep my email addresses private"**
  and **"Block command line pushes that expose my email"**

Old commits still show the Gmail address. Removing it would mean rewriting
the whole history, and the new protection blocks exactly that, on purpose.

## Security fix 12: release v0.6.0, and installs pinned to it

Until now, every install and every update took **whatever was newest on
`main`**: a half-finished commit, or a bad one, would have gone straight to
every user.

**Now:**
- **Release v0.6.0** is published on GitHub, with notes listing the
  security fixes.
- **The marketplace installs that tag** (`"ref": "v0.6.0"` in
  `marketplace.json`) instead of the repo's current state.
- **The setup-check links** in the guide and the README use the tag's zip.
- **The plugin has a version number** (0.6.0). Claude Code updates an
  installed plugin only when that number changes, so only when a new
  release is made.
- **DEVELOPMENT.md has a "Releasing" section:** test, bump the version,
  move the tag links, tag, publish.
- **SECURITY.md** now says that the newest release is the supported one.

`claude plugin validate` passes. The warnings about the missing version are
gone, and only the optional icon remains. The program code is the same that
passed the full test run at 20:08 yesterday. Since then, only the guide and
the docs changed.

## The pinned release, installed for real (and one fix on the way)

The first update through the pinned marketplace **failed**. When a
marketplace names a GitHub repo (`"source": "github"`), Claude Code
downloads the plugin over **SSH**, and that needs GitHub SSH keys, which
most people don't have. So for a few minutes, new installs from the repo
would have failed.

**Fix (a8e76b2):** the marketplace now gives the plugin as a plain HTTPS
address pinned to the same tag
(`"source": "url", "url": "https://github.com/ethereal3373/second-screen.git", "ref": "v0.6.0"`).
Only `main`'s marketplace file matters for this, so the v0.6.0 tag itself
didn't need to change.

**Then, on your PC:**
- **The update worked:** the plugin now shows **Version: 0.6.0**.
- **The installed copy's server starts and answers.** I gave it a throwaway
  config, so your real config wasn't touched.
- **The setup check straight from the release zip** (the new guide link)
  says *RESULT: ready*.

## Security re-check (v0.6.0)

A second look at the whole project, after all the security fixes. The
details are in `docs/security-review.md`, under "Re-check findings".

- **Still good:** every earlier fix is in place. The 32 locked libraries
  have no known vulnerabilities (OSV database). The repo history has no
  secrets, screenshots or logs.
- **New:**
  - **11 (high, likely):** Open/Save dialogs inside an allowed app can
    start programs, the way File Explorer can. Not tested live.
  - **12 (medium):** programs missing from the block list (more terminals
    and IDEs, launchers, remote-help tools), and Store apps hidden inside
    a frame window.
  - **13 (low, confirmed):** the new-rules warning misses a full-path rule
    whose title filter was removed. Missing brackets.
  - **14 (low):** GitHub's free secret scanning, push protection and
    Dependabot alerts are off.
- **Nothing is fixed yet.** This step only records the findings.

## Security fix 13: the new-rules warning sees a widened full-path rule

- **The bug:** a missing pair of brackets cut the title part off full-path
  rules when Second Screen remembered them. So a full-path rule whose
  "title contains" filter was removed (now: *every* window of that program)
  looked unchanged, and no warning came.
- **Fix:** the brackets, in `safety.py`.
- **Test:** `tests/test_new_rules.py` now removes the title filter from a
  plain-name rule and from a full-path rule. Both must count as new, and
  both pass.
- The test also no longer crashes when its server answers BUSY. It reports
  a FAIL instead. That happens on this PC, because this session's own
  server leads, so its two server checks can't run here.

## Security fix 12: a longer block list, and a look inside frame windows

- **More programs that can never be allowed:**
  - other terminals (Alacritty, WezTerm, Tabby, Hyper, ConEmu, Cmder)
  - script hosts (`mshta`, `wscript`, `cscript`)
  - the Start menu and search box, plus launchers (PowerToys Run, Command
    Palette, Everything, Flow Launcher, Wox, Keypirinha, Listary)
  - process tools with a "run" command (Process Explorer, System Informer)
  - remote-help tools (Quick Assist, Remote Assistance, AnyDesk,
    TeamViewer, RustDesk)
  - editors with a terminal or a Run command (Zed, Visual Studio, Sublime
    Text, Notepad++, Android Studio, the JetBrains IDEs)
  - Proton Pass
- **Notepad++ is now blocked, on purpose.** Its F5 opens a "Run" box that
  starts any program, just like the Windows Run box.
- **Frame windows:** a window is also refused when one of its *inner*
  windows belongs to a blocked program. Settings, for example, can sit
  inside a frame of `ApplicationFrameHost.exe`. The look happens only for
  windows that are otherwise allowed. It took under 1 ms for all 20 open
  windows.
- **Tests:** `tests/test_blocked.py` checks some of the new names and
  simulates a blocked program inside an allowed window. All 10 checks pass,
  and `test_rights` still passes.
- INSTALL.md and README list the new kinds of apps.

## Security fix 11: Open/Save dialogs are refused in every app

- **Why:** Open, Save and Browse dialogs are built from the same parts as
  File Explorer. Typing `cmd` in their address bar, or choosing "Open" on a
  file there, starts a program. The installer allows every window of an app,
  so before this fix, Notepad's Open dialog counted as allowed.
- **Fix:** a window is refused when it contains a file-browser part:
  `SHELLDLL_DefView`, the address bar (`Address Band Root`,
  `Breadcrumb Parent`), the folder tree (`NamespaceTreeControl`) and similar.
  - It works in every program, whatever the rules say.
  - Ctrl+Alt+F11 on such a window plays the "refused" sound.
  - The agent gets a clear message: ask the user to do this step.
- **The cost:** the agent can't do "Save as" or "Open". Ctrl+S on a file
  that already has a name still works. The skill, README and INSTALL.md say
  so.
- **Test:** the new `tests/test_file_dialogs.py`. Opening a real dialog
  would put a window on your screen, so the test borrows the file-browser
  part from the Windows desktop, which is built from the same part. That
  proves the class name is the real one. All 5 checks pass, and
  `test_blocked` and `test_rights` still pass.
- **Not checked live:** a real Notepad Open dialog, and that Notepad's own
  main window isn't hit by mistake (it has no such parts as far as is
  known). The next full test run with the Notepad test window open covers
  the second point.

## Security fix 14: GitHub's free security scans are on

With your OK ("fix all four"), turned on for the repo with `gh`:
- **Secret scanning:** GitHub looks for passwords and keys in the code.
- **Push protection:** a push that contains one is blocked before it
  lands.
- **Dependabot alerts:** a warning when a library in `uv.lock` gets a
  known security hole.

Right after, there were 0 open alerts of either kind.
`docs/security-review.md` now marks findings 11 to 14 as fixed.

**Still to do:** the fixes for 11 to 13 are on `main`, but installs still
get release v0.6.0. They reach users with the next release.

## Full test run after the re-check fixes

This session's own Second Screen server was stopped first (with your OK),
so the tests could use the hotkeys. Then the Notepad test window was opened.

- **Run 21:25:** 15 of 16 test files passed. `test_actions` stopped at its
  first action with a guard alarm. It ran right after Notepad had been
  opened, and Notepad was still coming to the front. It is the same alarm
  as in the 19:54 run yesterday.
- **Run 21:27:** **16 of 16 files, all 132 checks passed.** That includes
  the new `test_file_dialogs` and the server checks in `test_new_rules`,
  which couldn't run earlier.
- **Notepad isn't hit by the Open/Save-dialog block:** every Notepad
  action works. The "other window refused" check now even gets the new
  dialog message, because the other window it picks contains a file
  browser.

Both reports are in `docs/test-results/`.

## Release 0.6.1 (security)

- The version is 0.6.1 in `pyproject.toml`, `plugin.json` and `uv.lock`.
- The marketplace and the setup-check links in INSTALL.md and README now
  point at the `v0.6.1` tag.
- `claude plugin validate` passes.
- Release notes: the four re-check fixes and the full test run (16/16).

## v0.6.1 installed on this PC

- **The marketplace update worked:** the plugin went from 0.6.0 to
  **0.6.1**, and the installed copy has the Open/Save-dialog block.
- **The installed server starts** the way Claude Code starts it, with a
  throwaway config:
  - all three hotkeys registered
  - the Notepad test window is listed
  - the new-rules notice appears, as expected for a config it has never
    seen
- **The setup check from the v0.6.1 release zip** says *RESULT: ready*.
- Claude Code uses the new version after a restart.

## Hardware use, measured in detail (before optimizing)

New tool: `tools/measure_usage.py`. It starts the server the way the
plugin does (through uv) and measures:
- the start-up time
- CPU and memory of every process while idle
- time and CPU of each action, on the Notepad test window
- memory after 30 screenshots, to look for a leak
- CPU while the preview window is open

**Results at v0.6.1** (30 s idle, median of 5 rounds):

| Process (idle) | CPU | Working set | Private |
|---|---|---|---|
| uv | 0.000 s | 36.1 MB | 94.3 MB |
| console host | 0.000 s | 7.5 MB | 1.2 MB |
| venv launcher (python.exe) | 0.000 s | 4.1 MB | 0.8 MB |
| the server | 0.000 s | 70.5 MB | 55.8 MB |
| watchdog | 0.000 s | 16.8 MB | 9.9 MB |
| **total** | **0** | **135 MB** | **162 MB** |

- **Start:** 3.2 s until the server answers. This includes uv preparing
  its environment.
- **Actions:**
  - `list_windows`: 4 ms
  - screenshot: 25 ms (16 ms CPU)
  - click, typing and scroll: about 0.5 s
  - shortcuts: 0.6–0.9 s

  Almost all of that time is *waiting*, not work. The guard waits 0.3 s
  for late events, and each action gives the app time to react. The
  server's CPU for them rounds to 0 ms.
- **30 screenshots:** private memory went from 55.6 to 59.0 MB.
- **Preview window open:** 1.17 s CPU in 20 s, about **6 % of one core**.
  It is the only real CPU cost.

**Where the memory goes:**
- The MCP library alone loads **624 Python modules**, including a web
  server, an HTTP client, encryption and telemetry. Second Screen uses
  none of them: it only talks through stdin/stdout. They take about 1 s of
  the start-up and most of the server's 56 MB.
- uv stays in memory as long as the server runs, because it starts the
  server and waits for it.

## Efficiency 1: our own small MCP instead of the MCP library

**What changed.**
- The server now speaks MCP with a small module of its own,
  `second_screen/mcp_stdio.py`, about 200 lines of plain Python.
- MCP over stdin/stdout is simple: one JSON message per line, and the
  server only has to understand `initialize`, `ping`, `tools/list` and
  `tools/call`.
- The official library also brought a web server, an HTTP client,
  encryption and telemetry: 624 modules that Second Screen never used.
- **Second Screen now needs no libraries at all**, only Python. The
  official MCP library is kept only for the tests (the `test` extra):
  `test_server` talks to the server with the official MCP client, so any
  incompatibility would show up there.

**Measured** with `tools/measure_usage.py`, the same way as before:

| | before | now |
|---|---|---|
| start until it answers | 3.2 s | **0.44 s** |
| the server's memory | 70.5 MB / 55.8 MB private | **21.6 MB / 12.2 MB** |
| uv while waiting | 36.1 MB / 94.3 MB | 18.6 MB / 41.0 MB |
| all processes together | 135 MB | **69 MB** (−49 %) |
| 30 screenshots | +3.4 MB | **−0.2 MB** (no growth) |
| idle CPU | 0 | 0 |
| preview open (20 s) | 1.17 s CPU | 0.89 s |

uv also uses less, because it no longer has 32 packages to check at every
start.

**A security plus:** 32 fewer third-party packages run inside the
server. Before, any of them could have been a way in.

**Tests:** all six server tests pass, including the one with the official
MCP client:
- `test_server` 17/17
- `test_two_servers` 8/8
- `test_server_preview` 9/9
- `test_check` 11/11
- `test_new_rules` 9/9
- `test_folder_code` 4/4

The new module was also tried with broken input. It answers these
properly, without stopping:
- a missing or wrong argument
- an unknown tool or method
- a line that isn't JSON

**For developers:** the setup is now `pip install -e .[test]`, and a
release also changes `__version__` in `second_screen/__init__.py`.

## Efficiency 2: the watchdog starts only with the first move

The watchdog's only job is to put moved windows back if the server dies.
Before any window has moved, there is nothing to put back. So it now
starts **just before the first window moves to the agent screen**, not
at every server start. Most sessions never move a window, so they save a
whole process.

- **Safe:** the watchdog is running before the window leaves its place.
  If the server is already gone by the time the watchdog looks, the
  watchdog puts the windows back at once.
- **Test:** `test_monitors`' crash check now works exactly like the
  server: the watchdog starts with the move, with no head start. The test
  process is killed hard right after the move, and the window comes back.
  7/7.
- `test_server` (17/17), `test_two_servers` (8/8) and `test_preview`
  (7/7) still pass.
- `measure_usage.py` now checks it: before any move there is no watchdog,
  and after one it runs (16.8 MB).

**Measured:** all processes of an unused session, **51.5 MB** (it was 69
before this step, and 135 at the start). Idle CPU is still 0.

I also tried starting Python without the plugin's own environment
(`uv run --no-project`). It gave no gain: uv and Python used the same
memory. So that stays as it is.

## Efficiency 3: the preview refreshes fast only while the agent works

Each preview picture is the agent screen shrunk with smoothing (HALFTONE),
and it costs about **10 ms of CPU**. At 5 pictures per second that was
5–6 % of one core, for as long as the preview stayed open, even when the
agent did nothing.

**Now:**
- **5 pictures per second for 10 s after each action**, and 1 per second
  otherwise. Things that change by themselves on the agent screen still
  show up within a second.
- A new action **speeds it up at once**: the action wakes the preview, so
  there is no wait of up to 1 s.
- Minimized, it still draws nothing.
- The picture quality is unchanged. A cheaper way to shrink the picture
  (COLORONCOLOR, about 3 ms) was tried. It makes text in the preview hard
  to read, so it wasn't used.

**Measured:** preview open, agent idle, 20 s: **0.17 s CPU** (it was 1.17 s
at the start), so about **0.9 % of one core instead of 5.9 %**.
`test_preview`: 1.1 % while showing, 0 % minimized.

**Tests:** `test_preview` now checks both speeds. Idle gave 3 pictures in
3 s, and right after an action 5 pictures in 1 s. Also passing:
`test_preview_controls` and `test_server_preview`.

## Efficiency: the result

**Full test run (22:14): 16 of 16 files, all 133 checks pass.** The setup
check, built fresh from the code (with no libraries now), says *ready*.

| What | v0.6.1 | now |
|---|---|---|
| start until the server answers | 3.2 s | **0.24 s** |
| memory, all processes of an unused session | 135 MB | **52 MB** (−62 %) |
| the server itself | 70.5 MB | **21.7 MB** |
| watchdog | always (17 MB) | only after a window moved |
| idle CPU | 0 | 0 |
| preview open, agent idle | 5.9 % of a core | **0.9 %** |
| memory growth after 30 screenshots | +3.4 MB | none |
| third-party packages in the server | 32 | **0** |

**Not changed, on purpose:** an action still takes 0.5–0.9 s. That is
waiting, not work (the server's CPU per action rounds to 0–16 ms):
- The guard waits 0.3 s for late events, to prove nothing fake happened.
- The app gets a moment to react.

Shortening those waits would make the safety proof weaker.

**What's left, and why it stays:**
- **uv (18.5 MB):** it starts the server and waits for it as long as it
  runs. Windows has no way for it to step aside.
- **The console host (7.5 MB) and Python's small launcher (4.1 MB):**
  Windows and Python add these.
- **Python itself:** about 10 MB of the server's 22 MB.

These changes reach users with the next release.

## Release 0.7.0 (efficiency)

- The version is 0.7.0 in `pyproject.toml`, `plugin.json`,
  `second_screen/__init__.py` and `uv.lock`.
- The marketplace and the setup-check links point at the `v0.7.0` tag.
- `claude plugin validate` passes.
- The release notes list the gains: 135 → 52 MB, a start in 0.24 s
  instead of 3.2 s, the preview at 0.9 % instead of 5.9 % of a core, and
  no third-party packages.

## v0.7.0 installed on this PC

- **The marketplace update worked:** the plugin went from 0.6.1 to
  **0.7.0**.
- **Started the way Claude Code starts it** (with a throwaway config), the
  server says it is version 0.7.0, and all three hotkeys work.
- `claude mcp list`: **✔ Connected**, so a real Claude Code talks to the
  new built-in MCP without problems.
- The setup check from the v0.7.0 release zip says *RESULT: ready*.

**Found on the way:** after an update, the plugin's environment still
holds the old libraries (`mcp`, `pydantic`, `starlette`...). uv adds what
is missing but doesn't remove what is no longer needed.
- They are no longer loaded. The server is the new one, as its version
  shows.
- But they take disk space, and two small leftover start-up files (`.pth`)
  still run at every start.
- **The fix:** `uv run --exact`, which removes what isn't in the lock
  file. It is planned for the next release.

## Release 0.7.1: old libraries are cleaned out of the plugin's environment

- **The fix:** the plugin now starts uv with `--exact`. At every start, uv
  makes the plugin's environment match the lock file *exactly*, and
  removes what isn't in it. `measure_usage.py` starts the server the same
  way.
- **Tested on a copy** of this PC's plugin environment, which came from
  0.6.1: all **74** leftover entries were removed (`mcp`, `pydantic`,
  `starlette`, `cryptography`, the `.pth` start-up files...). The server
  started and answered.
- Version 0.7.1 everywhere, links on the `v0.7.1` tag, and
  `claude plugin validate` passes.
- **No full test run for this release:** the program code is the same as
  in the 22:14 run (16/16). Only the start command changed, and the test
  above covers it.

## v0.7.1 installed on this PC: the cleanup works

- **The plugin updated** from 0.7.0 to **0.7.1**.
- **Before its first start**, the plugin's environment held 74 leftover
  entries. A start by Claude Code (`claude mcp list`: **✔ Connected**)
  removed all of them, leaving **0**.
- The setup check from the v0.7.1 release zip says *RESULT: ready*.

## README: one style from top to bottom

Some parts of the README looked different from others: bold words in the
middle of sentences, some lists ending with full stops and some without,
one table with no header, dense paragraphs where other sections had
lists, and one collapsible section with a bold title while the others
had a plain one.

**The style now:**
- **Lists:** every bullet starts with a bold label, followed by full
  sentences that end with a full stop. Numbered steps are full sentences
  too.
- **Tables:** every table has a header row and a bold first column. The
  other cells are short phrases that start with a capital letter.
- **Bold:** only for labels, the first column of tables and the tagline,
  never in the middle of a sentence.
- **The same patterns everywhere:** all collapsible sections have plain
  titles, and the text says "for example", never "e.g.".
- **Paragraphs:** dense ones became lists, for example Uninstall (now
  numbered steps) and the preview (now a list).
- **"How it works" and "The project"** are separate sections now.
- **The test badge** says 133 checks: it still said 89.

The content and all links are unchanged. GitHub's own Markdown renderer
was used to check the result: 4 tables, and all 33 bullets begin with a
label.

## The project is now called Mime

"Second Screen" said what the tool is, but it was long and plain. The new
name, **Mime**, is short: a mime acts out actions without a sound, and this
tool acts in apps without touching your mouse or keyboard.

**What changed:**
- **Code:** the Python package folder `second_screen` is now `mime`, and the
  setup check is run with `mime check`.
- **Plugin:** the plugin and its marketplace are both called `mime`, so it
  installs as `mime@mime`. The skill folder is `skills/mime`.
- **Settings folder:** `%LOCALAPPDATA%\second-screen` is now
  `%LOCALAPPDATA%\mime`. The first time Mime starts, it moves the old
  folder there by itself, so nobody loses their allow-list. On this PC that
  already happened, and the allow-list is intact.
- **Protection rule:** the rule that stops Claude from editing the settings
  is now `Edit(~/AppData/Local/mime/**)`. It was added to this PC's Claude
  Code settings before the folder moved; the old rule stays too.
- **Install guide:** step 6 removes the old `second-screen` plugin if it is
  there, so the two never run side by side.
- **History:** this log, the test reports and the stage documents keep the
  old name, because they describe what happened at the time.

**New test:** `test_rename_migration` (4 checks) points Windows' app-data
folder at a temporary folder and proves that the old folder is moved with
its contents, that an existing new folder is never overwritten, and that a
fresh install creates nothing.

The GitHub page is renamed in a later step; GitHub forwards the old address.

## README: a first glance that invites

The README used to open with a plain title and a row of badges. Now the
first thing a visitor sees is a picture that says what Mime does.

**What changed:**
- **Banner:** `docs/assets/banner.svg`, drawn by hand as a small SVG file
  (no photo of anyone's desktop). On the left, the name with mime stripes
  and the one-sentence pitch. On the right, two screens: yours, untouched,
  with your own cursor, and Claude's own screen, drawn dashed because it is
  virtual, where a white mime glove clicks a button. It moves a little: the
  text cursor blinks, a line gets typed and the click ripples.
- **Badges and links:** the badges are centred under the banner, followed
  by a row of links to the parts people look for first: Install, What it
  does, Safety, What works and Help.
- **Install:** it is now a section of its own, so the "Install" link has
  somewhere to go.
- **The name:** "The project" explains it and says that Mime was called
  Second Screen until v0.8.0.

The banner was checked in the browser at a normal page width.

## The test badge is now a file in the repository

The "137 checks passing" badge showed as a broken picture on GitHub. The
badge service (shields.io) answered quickly, but GitHub's image proxy,
which fetches every outside picture for the README, kept giving up after
4 seconds. The badge is now saved in `docs/assets/tests-badge.svg`, so
GitHub serves it itself and it can't break this way again. The other
badges still come from shields.io; they never change, so the proxy keeps
them cached. DEVELOPMENT.md says how to refresh the file when the number
of checks changes.

## Release 0.8.0: the first release called Mime

All 17 test files passed (137 checks) after the rename, so it was released
as v0.8.0. The version number is set in `pyproject.toml`,
`.claude-plugin/plugin.json` and `mime/__init__.py`, the marketplace
points at the tag `v0.8.0`, and the download links in README.md and
INSTALL.md point at its zip.

## v0.8.0 installed on this PC under the new name

The old plugin `second-screen@second-screen` and its marketplace were
removed, and `mime@mime` 0.8.0 was installed from `ethereal3373/mime` with
the same uv path, the way the install guide does it. Claude Code's server
check says "Connected". The old plugin's private Python environment went
away with it, the settings folder is `%LOCALAPPDATA%\mime` (the old one
was already moved), and both protection rules are still in Claude Code's
settings. Claude Code needs a restart before a session can use the tools.

## Plan for Word and Excel

The next goal is Microsoft Office, Word and Excel first. Reading Mime's
code showed the main gap: typing only works in standard text fields, and
Word's page and Excel's grid are not standard text fields, so Mime refuses
to type there. Clicks, Ctrl shortcuts and screenshots have never been tried
on Office.

`docs/office-plan.md` has the plan:
- **First, measure:** test windows in Word and Excel, every action tried.
- **Then choose:** typing as keyboard messages (the way Mime already
  works), or through Office's own automation interface (exact, but a new
  kind of tool).
- **Safety before features:** the macro editor, the macro dialog and the
  "open this link?" warning will always be refused, because macros and
  links can start other programs.

## Word and Excel, measured

Step 1 of the Office plan. A test script opened a test document in Word
and a test workbook in Excel (both made fresh in the `scratch` folder),
moved them to the agent screen and tried every action, with the Guard
watching each one. Office's automation interface was used only to read
back what happened.

**What works in both:** moving, screenshots, clicks, scrolling and ribbon
buttons such as Bold. **What doesn't:** Ctrl shortcuts.

**Typing:**
- **Excel:** it works. A character sent to the grid starts editing the
  cell; Excel then treats a hidden "cell editor" as having the keyboard,
  and Enter has to be sent there.
- **Word:** it doesn't work, whatever way the characters are sent. A Word
  window in the background treats nothing as having the keyboard. Typing
  in Word needs another way: Office's automation interface, for that one
  action.

**Surprises:**
- **An Office pop-up:** Excel opened a small web pop-up by itself (probably
  about the Microsoft account). While it was open, Excel was locked. The
  user closed it.
- **One Guard alarm:** once, Excel came to the front when typing started.
  The Guard caught it and stopped everything, as it should. It didn't
  happen again in 7 more tries; the pop-up is the likely cause.

Everything is in `docs/office-spike.md`. The next step is choosing how
Word will type.

## Office's risky windows are always refused

Step 3 of the Office plan. The user chose the strict option: refuse every
classic Office dialog, not only the "Macros" one.

**Refused now, in every program, whatever the rules say** (by what Windows
calls the window, measured in the spike):
- **The macro editor** (`wndclass_desked_gsk`): macros can start other
  programs.
- **Office's classic dialogs** (`bosa_sdm_…`): the "Macros" list can run
  any macro the person has. Font, Paragraph and Find and Replace use the
  same kind of window, so they go too; the agent uses the ribbon instead.
- **Options** (`NUIDialog`): its Trust Center can switch macros on. Office's
  sign-in window is the same kind, and sign-ins belong to the person.
- **Office's small web pop-ups** (`BasicEmbeddedBrowser`), such as the
  account prompt that locked Excel during the spike.

The refusal says why, and Ctrl+Alt+F11 can't allow these windows either.
Word's and Excel's main windows are not affected.

**New test:** `test_office_windows` (16 checks) makes a normal window look
like each of these windows to Mime, so nothing opens on the screen. README,
INSTALL.md and the skill now mention the refusal.

**Still to measure:** Excel's own dialogs and the "this link may be
harmful" warning. Excel quit by itself during the spike, and Office on this
PC now asks its owner to sign in.

## Typing in Word and Excel

Step 4 of the Office plan: `type_text` now works in Word and Excel.

**How it works** (new file `mime/office.py`):
- **Excel:** Mime sends the characters to the grid, and Excel starts
  editing the selected cell. Enter then goes to Excel's hidden cell editor,
  so every edit is finished; until it is, Excel is stuck. A tab in the text
  moves one cell right and a new line one row down, so "a⇥b⏎c" fills three
  cells.
- **Word:** a Word window in the background ignores every key. So Mime
  asks Word itself, through Office's automation interface: "type this text
  where this window's cursor is". Windows hands over the object of exactly
  the allowed window, so Mime can't reach any other document, and nothing
  else of the interface is used. This is about 200 lines of Mime's own
  code (plain ctypes), so Mime still needs no outside library.
- **Clear refusals:** in Word, `press_keys` is refused (Word ignores keys)
  with advice to click buttons like Save or Undo. In Excel, Ctrl shortcuts
  are refused the same way, while arrows and Enter work. If an Office
  pop-up has locked the app, Mime says so and asks for the user.

**New test:** `test_office_typing` (16 checks) moves the two Office test
windows to the agent screen and types in them: at the cursor and at a
point in Word, new paragraphs, numbers into Excel cells, tab and new line,
ten Excel cells in a row with the guard passing every time, arrows and
Enter, and the refusals. All 16 pass. On a PC without Office it is skipped.

**A lesson from testing:** two runs were stopped by the guard because of
fake mouse events. Measuring each action showed they came in bursts even
while Mime did nothing: a program on the PC was moving the mouse by
software. Once that stopped, the run passed. The guard can't tell whose
fake input it is, so it stops everything, which is what it should do.

Also fixed: a few places still said "Second Screen", split over two lines,
which the rename had missed.

## Links and maximized windows in Office

Step 5 of the Office plan, the gaps the spike left.

**Links.** A test showed that Mime clicking a cell with a link in Excel
opens the link: Excel shows its security warning, and that warning pulls
Excel to the front. The guard caught it and stopped everything, and the
warning is one of the windows Mime always refuses, so nothing was opened.
Now, before clicking (or typing at a point) in Excel, Mime asks Excel
whether that cell holds a link, and if it does, says no and tells Claude
to select the cell with the arrow keys instead. Word is different: it
opens a link only with Ctrl+click, and Mime never holds Ctrl, so a click on
a link just moves the cursor. Mime checks that this Word setting is still
on; if someone switched it off, Mime doesn't click on Word's page at all.

**Maximized windows.** Mime used to refuse moving a maximized window,
because un-maximizing it could bring it to the front. Now it moves it
without un-maximizing: the window stays maximized, on Claude's screen,
keeps working, and goes back to exactly where it was. Most people keep
Word and Excel maximized, so this matters for Office. Minimized windows
are still refused.

**Tests:** `test_office_typing` grew from 16 to 26 checks (links in both
apps, with no Office window appearing; a maximized Word window there and
back). All 26 pass. One check needed a fix in the test itself: selecting
cell A1 scrolls Excel to the top, so the test now finds the cell under
the point after that, not before.

**Fake input again:** one run was stopped by 37 fake mouse events. This PC
runs Logitech's mouse software, which can produce them. With hands off the
mouse, the run was clean.

## Release v0.9.0: Word and Excel

Step 6, the last of the Office plan. A full test run passed: all 19 test
files, 179 checks (report in docs/test-results, 2026-12-09 19:12). For the
run, this session's own Mime server was stopped, as the developer notes
say. The README's badge now says 179 checks. Version 0.9.0 is set in the
three places, and the install links and the marketplace point to v0.9.0.

What v0.9.0 brings: typing in Word and Excel, Office's risky windows
always refused, links in Excel never clicked, and maximized windows moved
without being un-maximized.

## The Rust plan (branch `rust`)

The user decided to rewrite Mime in Rust, for a smaller, safer program
that installs as one `.exe`, and to do it on its own branch, `rust`, so the
released Python version on `main` stays untouched until the Rust one has
passed the same checks.

New: [rust-plan.md](history/rust-plan.md), 12 steps. The Python tests stay the
referee (most of them talk to the server through MCP, like Claude, so they
can test `mime.exe` unchanged), and the guard stays in Python as an
outside witness. All project rules stay word for word, and so do the
tools, hotkeys, settings file and setup check. Step 1, the tools to build
Rust, waits for the user's OK on what to install.

## Rust step 1: the tools, and an empty mime.exe

The user chose the "GNU" setup of Rust, which needs no admin rights (the
other choice, Microsoft's build tools, would need them). Before
installing, the user got the uninstall steps: `rustup self uninstall`
removes all of it.

**What was installed:** Rust 1.100.1 with Cargo, its build tool, from
Rust's official installer (`rustup-init.exe`, 14.2 MB). The download was
checked against Rust's published SHA-256 checksum before running it. It
went only into the user's folder (`.rustup` and `.cargo`, about 1 GB) and
the user's PATH; nothing for the whole PC, no Windows prompt.

**The empty mime.exe** (new folder `rust/`): it only prints
`mime 1.0.0-dev (Rust)`, to prove the tools work. It has no outside
libraries yet; each one added later gets named and explained here.
- 258 KB, and it runs on a PATH without Rust: it needs nothing but Windows.
- From start to exit: 13 ms.
- Idle CPU and memory: nothing to measure yet, as it doesn't stay running.
  Step 2 (the server) is where that starts.

`rust/target/` (Cargo's build output) is ignored by git; `Cargo.lock`
(the exact versions of the libraries) is committed, as is usual for a
program.

## Rust step 2: talking to Claude, and listing windows

`mime.exe serve` is now an MCP server. It answers Claude the same way the
Python version does, reads `config.json` and lists only the allowed
windows: the allow-list rules (also full paths, with variables like
%ProgramFiles%), the always-blocked programs, Office's risky windows,
Open/Save dialogs, and the refusal to work as administrator. It already
offers all 8 tools with the same descriptions; the 7 not ported yet answer
that they aren't in the Rust version yet. The stop key, the hotkeys and
"only one server" (BUSY) come in step 3.

**Libraries** (the first outside code in Mime):
- `windows`, Microsoft's own Rust library for Windows' functions. Only the
  four parts Mime uses are switched on.
- `serde_json`, the usual Rust library for JSON (messages and config.json),
  set to keep keys in the order they were written.

**One more tool to install:** the current `windows` library needs an
assembler that the minimal GNU setup lacks. The user chose WinLibs (MinGW),
a 264 MB zip installed per user with winget, no admin rights
(`winget uninstall BrechtSanders.WinLibs.POSIX.UCRT` removes it). Rust's
own settings file points to its `dlltool`.

**The referee, `test_rust_server` (39 checks, all pass):** it starts the
Python server and `mime.exe` exactly the way Claude Code does and asks both
the same questions. Their answers must be identical: the handshake, the
instructions, the 8 tools, `list_windows` under 11 different configs (the
Notepad test window by name, by its real path and by a path with a
variable; wrong paths, blocked programs, a rule for every program with a
window open, odd rules), 16 raw messages (bad JSON, unknown methods and
tools, missing and wrong arguments, a batch), and 4 broken configs that
must stop both from starting. On Windows 11, Notepad lives in the Store
apps folder, not System32; the test now reads its real path.

**Measured** (60 s idle, after one list_windows, same tool for both):

| | Python | Rust |
|---|---|---|
| CPU while idle | 0% | 0% |
| Memory (working set) | 25.4 MB | 9.3 MB |
| Memory of its own (private) | 15.7 MB | 1.5 MB |
| Ready to answer | 280 ms | 17 ms |
| Processes | 2 (plus `uv` when started by the plugin) | 1 |

`tools/measure_server.py` got a `--rust` switch for this.

For the test, this session's own Mime server (v0.9.0) had to be stopped
again: Claude Code had started it anew.

## Rust step 3: safety, hotkeys and "one server at a time"

The Rust version now has everything that keeps the user in charge:
- **The stop key (Ctrl+Alt+F12):** from then on everything is refused and
  the window list is empty, until Mime is restarted. If another program
  already holds that key, Mime refuses everything from the start: no stop
  key, no actions.
- **Ctrl+Alt+F11:** allows the window in front, or removes it again; the
  same sounds as before, and the same refusals (blocked programs, Office's
  risky windows, Open/Save dialogs, running as administrator).
- **Ctrl+Alt+F10** is reserved for the preview (Rust step 9).
- **One server at a time:** the same Windows lock as the Python version
  ("Local\MimeServer"), so a Python and a Rust server never both act. The
  second one answers BUSY, and takes over when the first one ends.
- **The notice about new allow rules:** the leading server remembers the
  rules of its last start (in the same file as the Python version) and
  tells Claude to tell the user about any new one.
- **The same refusals** for windows that aren't allowed, word for word.

Like the Python version, the hotkeys use RegisterHotKey: Windows tells Mime
about those three keys only, so Mime never sees any other key press.

**Tests:** `test_rust_server` grew from 39 to 57 checks, all pass. New:
BUSY and the take-over in all four pairings (Python/Rust leading, Python/Rust
waiting), the stop key (sent as the same message Windows sends, no key is
pressed), a stop key taken by another program, the new-rules notice (and
that Python and Rust share its memory), and the Rust version's own tests
(`cargo test`), which now also try Ctrl+Alt+F11 on the Notepad test window
and on the taskbar (refused).

**Measured** (60 s idle after work): Rust 0% CPU, 9.4 MB (1.5 MB of its own);
Python 0% CPU, 24.9 MB (14.0 MB). `mime.exe` is 564 KB.

Not yet: putting moved windows back on stop and after a crash comes with
the agent's screen (Rust step 7), the preview with step 9.

## Rust step 4: the guard

The Rust version now has its own guard (`rust/src/guard.rs`), the same as
the Python one: while an action runs it watches for fake mouse or keyboard
events (only the "made by a program" flag, never which key) and for the
target's program coming to the front. The cursor moving or another program
coming forward is only reported (that's the user). Its answer line is word
for word the Python one ("guard: PASS (...)" / "guard: FAIL - ..."). A rule
break stops everything, exactly like the stop key
(`rust/src/actions.rs`, the frame every action will run in from step 5).

**Fake input stays impossible:** the guard's own test has to make one
harmless fake key event (F24 key-up, a key keyboards don't have) to prove
the alarm rings. In Rust that code exists only in the tests, which are
built separately; `mime.exe` itself contains no function that makes fake
input, and the referee test now checks that on every run.

**Two guards:** besides its own guard, `mime.exe` is watched from outside
by the Python guard through a whole session (calls, a refusal, the stop
key): no fake input, never in front. A checker in a different language
can't share the program's mistakes.

**Tests:** `cargo test` 6 of 6 (quiet = PASS, one fake F24 = FAIL with "1
fake keyboard event(s)", the target in front = FAIL, a rule break stops
everything); `test_rust_server` 59 of 59. The test now also says clearly
when another Mime server (e.g. Claude Code's own) is running, instead of
failing with BUSY answers.

**Measured** (60 s idle after work): Rust 0% CPU, 8.2 MB (1.4 MB of its own);
Python 0% CPU, 23.5 MB (13.9 MB). The guard runs only during an action,
so idle use doesn't change. `mime.exe` is 570 KB.

## Windows you left no longer jump to the front (v0.9.1)

**What was wrong.** Found while porting clicks to Rust (Rust step 5): the
first click into a window you had left could bring that window to the
front. The guard always caught it and stopped everything, so nothing went
unnoticed, but the window still jumped. Both versions did it.

**Why.** Each program remembers which of its windows is "active". When
you switch to another program, that is cleared (measured: the Notepad
test window in the background had no active window). A posted click into
a text field makes the field take the keyboard focus (SetFocus), which
activates its window, and a program that activates itself this way is
allowed to take the front. Measured with fresh windows: whichever version
clicked first was stopped by its guard, and the second one passed, because
by then the window was active. When a script asked Windows directly to
bring a window forward (SetForegroundWindow), Windows refused: the
protection itself works; the program's own reaction to the click was the
way through. This is also the unexplained alarm from Stage 5 ("a freshly
started Notepad brings itself forward once").

**The fix** (`Actions._make_active_quietly`). Before a click, typing or a
key, if the window isn't active inside its own program, Mime makes it
active itself: it shares the program's input state for a moment
(AttachThreadInput, as press_keys already does) and calls SetActiveWindow.
Mime has no right to the front, so Windows keeps the window where it is.
Measured: on Notepad, the window was in front 0 times in 200,000 checks
during this step, and the click afterwards passed the guard; on a fresh
test window, 1.5 million checks in half a second, never in front.

Windows still *announces* "a window came to the front" during this step,
although none did (at that moment your window was the front window). So
the step runs just before the guard starts, with its own check: if the
front window changed anyway, everything stops, like a guard alarm. The
guard's rules for the action itself are unchanged. Moving a window doesn't
need this step and skips it.

**New test:** `test_background_activation` opens fresh windows in exactly
that state and clicks, types and presses a key in each: the window was not
active before, the guard says PASS, the window is active afterwards and
not in front, and a second guard around everything sees no fake input.
With the fix switched off, the same click is stopped by the guard.

**Test runs** (all committed in docs/test-results):
- 18:25 (not kept, a setup mistake): the first run, from a separate copy
  of the project (a git worktree) whose scratch folder didn't have the
  Notepad test file, and the Office test windows weren't open.
- [18:28](test-results/2026-12-10_1828.md): 19 of 20. The preview check
  failed because the Office spike had left the Excel test window on the
  agent screen, so Notepad appeared behind it. Moved away: passed.
- [18:31](test-results/2026-12-10_1831.md): 18 of 20, while the PC was in
  use (cursor moving, windows switched). The new test's "front window
  unchanged" check failed because you switched windows. It now checks
  what Mime must never do (the test window in front) and only notes your
  switching. Word's link click also failed once; alone it passed.
- [18:34](test-results/2026-12-10_1834.md): **20 of 20, 195 checks OK.**

**Idle use** (60 s after work): 0.0 s CPU, 25.7 MB (14.9 MB private).

## Release v0.9.1: windows you left stay in the background

A fix release. The last full run passed: all 20 test files, 195 checks
(docs/test-results, 2026-12-10 18:34). Version 0.9.1 is set in the three
places, the install links and the marketplace point to v0.9.1, and the
badge says 195 checks.

What v0.9.1 brings: a click, typing or a key in a window you had switched
away from no longer brings that window to the front (before, the guard
caught it and stopped everything). Found while porting clicks to Rust.

## Rust step 5: screenshots, clicks and scrolling

The first real actions in `mime.exe`, each one a copy of the Python
version:
- **screenshot_window:** Windows draws the window into a picture in memory
  (PrintWindow), and Mime's own PNG maker (`rust/src/picture.rs`) turns it
  into an image. Never saved to disk. One small new library, `miniz_oxide`,
  compresses it (pure Rust, the same "deflate" as Python's zlib).
- **click** and **scroll:** messages straight to the control under the
  point, inside the guard, never real input; first the window is made
  active inside its own program, quietly (the v0.9.1 fix, see above).
- The same refusals, word for word: minimized windows, Chromium/Electron
  windows and areas, points outside the window.
- **Word and Excel:** Rust doesn't click inside a Word page or an Excel
  sheet yet. Python asks Office whether there's a link under the point
  first; that comes to Rust with step 8.

**How it was compared.** The first comparisons on Notepad found the
"window you left jumps forward" problem in BOTH versions (whichever server
clicked first was stopped by its guard). It was fixed in Python first and
released as v0.9.1, then the same fix went into Rust. For the comparison,
a small test window (`rust/examples/test_window.rs`, a plain Windows text
box, a separate program that is not part of mime.exe) opens fresh for each
server, in exactly the state that used to jump.

**Tests:** `test_rust_server` 73 of 73:
- screenshots: Notepad (drawn with DirectX) and the test window, the same
  picture as Python's, pixel by pixel, and a correct PNG;
- 7 clicks and scrolls (also a double-click, amount 0, two points outside
  the window): the same answers from both, every Rust action guard PASS;
- each fresh window: made active quietly, never in front, no fake input
  (watched from outside by the Python guard);
- a minimized window: the same refusal.
The comparison sets aside the guard's notes about you (the cursor moved
during one run because you were using the mouse); they depend on what you
do, not on Mime. `cargo test` 10 of 10 (also base64 and the PNG checksum
against Python's).

**Measured** (60 s idle after work): Rust 0% CPU, 9.6 MB (1.6 MB of its own);
Python 0% CPU, 25.7 MB (14.8 MB). `mime.exe` is 654 KB.

## Rust step 6: typing and keys

`mime.exe` can now type and press keys, the same way as the Python version:
- **type_text:** Windows copies the text into the text field at the caret
  (EM_REPLACESEL), as if pasted, without the clipboard and without keys.
  Into the field at x, y, else the focused one, else the only one; with
  replace_all, everything in the field is replaced.
- **press_keys:** posted key messages. With Ctrl or Shift, the target's
  program briefly *believes* they are held down (it shares the "which keys
  are down" table with Mime for a moment); nothing reaches your keyboard.
  Alt and the Windows key are refused, as before: Alt opens menus and can
  bring the app to the front.
- Both first make the window active inside its own program, quietly
  (the v0.9.1 fix), then run inside the guard.
- **Word and Excel:** they need their own way of typing (Python's
  office.py); until Rust step 8, Rust says it can't do that yet.

**Tests:** `test_rust_server` 90 of 90. New:
- on each server's fresh test window, 15 typing and key calls: Ctrl+End,
  text with a new line and accents, text at a point, Home, Shift+End (a
  selection) replaced by new text, Enter at a point, replace_all, and the
  refusals (Alt+F4, an unknown modifier, F13, no key, the title bar is no
  text field, a point outside): the same answers from both, and both
  windows end with the same text;
- Notepad: each version adds a line with Ctrl+End and type_text; the guard
  passes, the text arrives, Notepad never comes to the front, and the
  outside guard sees no fake input.
`cargo test` 11 of 11 (new: the key names). `mime.exe` still contains no
function that makes fake input (checked on every run).

**Measured** (60 s idle after work): Rust 0% CPU, 9.6 MB (1.6 MB of its own);
Python 0% CPU, 25.8 MB (15.2 MB). `mime.exe` is 682 KB.

## Windows still jumped forward when Claude's app was in front (fix)

Found while testing Rust step 7: with **Claude's own app in front**, the
first click or typing of a Mime session brought a background window to the
front, in both versions. Mime's own check caught it and stopped everything,
but the window had already jumped.

**Why:** Windows lets a program started by the app in front take the front
**once**. Claude's app starts Claude Code, which starts Mime, so Mime
inherited that one-time right, and the quiet activation (the v0.9.1 fix)
used it.

**The fix:** for the few milliseconds of the quiet activation, Mime locks the
front (Windows' LockSetForegroundWindow), then unlocks it. The lock only
works while Mime holds the right, and taking it gives the right up; without
the right the lock simply fails and the step is quiet anyway.

**Measured** (a fresh test window, Claude's app in front, `scratch` scripts
not kept): before the fix, the first activation brought it forward every
time (3 of 3, both versions; Mime stopped each time); with the fix, 0 of 4.
Python tests on this branch: test_background_activation 16/16,
test_server 17/17, test_monitors 7/7. The released v0.9.1 still has this
bug until a v0.9.2 carries the fix.

## Rust step 7: the agent's screen, moving windows, the watchdog

`mime.exe` can now move windows to Claude's own (virtual) screen and back,
the same way as the Python version:
- **move_to_agent_screen / move_back:** SetWindowPos with "don't activate,
  don't change the order", so the window never comes to the front. The agent
  screen is the Virtual Display Driver's monitor, or `agent_monitor` in
  config.json. Maximized windows stay maximized; minimized ones are refused.
- **Where a window came from** is written down *before* it moves, in the same
  small file as the Python version (`%LOCALAPPDATA%\mime\moved-windows.json`:
  window numbers, process ids and positions, no titles).
- **Every moved window goes back:** when the server ends, on the stop key, and
  after a crash. The watchdog is `mime.exe watchdog` (no Python needed), started
  with the first move, outside the server's process tree; it sleeps until the
  server ends, puts the windows back and exits. The next start also puts back
  anything a crash left listed.
- Also in this step: the fix "Windows still jumped forward when Claude's app
  was in front" (entry above), in Rust too.

**Tests:** `test_rust_server` 105 of 105. New, on a fresh test window per
server:
- move_back before moving, moving there, again, typing while there, back,
  back again: the same answers from both. The window is on the agent screen,
  then back at exactly the same place, a picture works there, it goes back
  when the server ends, never in front, no fake input;
- the stop key puts it back; killing the server's whole process tree hard:
  the watchdog puts it back, and no watchdog is left running afterwards;
- a window left by a "crash" with no watchdog goes back at the next start;
- minimized: the same refusal from both.
`cargo test` 11 of 11. `mime.exe` still contains no fake-input function.

**Measured** (60 s idle after work): Rust server 0% CPU, 9.6 MB (1.6 MB of
its own); Python 0% CPU, 25.1 MB (14.0 MB). The Rust watchdog, while waiting:
0 CPU seconds in 60 s, 6.8 MB (1.0 MB of its own); it runs only after a
window was moved. `mime.exe` is 782 KB.

## Release v0.9.2

What v0.9.2 brings: the v0.9.1 fix now also holds when Claude's own app is
in front (before, a session's first click or typing could still bring a
window forward, and Mime stopped). Full run: 20 of 20 test files, 195 checks
(docs/test-results/2026-12-10_2141.md).

## Rust step 8: Word and Excel

`mime.exe` now works in Word and Excel the same way as the Python version:
- **Excel:** characters go to the grid as window messages, and Enter or Tab
  goes to Excel's hidden cell editor to finish the edit. A tab moves right, a
  new line moves down, and an open edit is always finished. Enter and Tab
  through press_keys work the same way; Ctrl and Shift shortcuts are refused
  (Excel ignores them in the background).
- **Word:** Word ignores keys in the background, so Mime asks Word itself to
  type, with ONE narrow request through Office's automation interface: "type
  this text at this window's cursor". Windows hands over the object of exactly
  that one window, so Mime can only reach that document. No macros, no files,
  no other documents. Keys are refused with advice, and so is replace_all.
- **Links:** Mime never clicks (or types on) a link in Excel: Office would
  show a warning and come to the front. In Word a plain click doesn't open
  links, unless that Word setting was changed; then clicks on the page are
  refused.
- **Office pop-ups** (a sign-in, a message) are reported, never touched.
- The new code is `rust/src/office.rs`, written with Windows' own library;
  no extra download.

**Tests:** `test_rust_server` 134 of 134. New, on the Office test windows
(Word and Excel each get one session per version, watched from outside):
- Word: typing at the cursor (with accents), a new line making a new
  paragraph, typing at a point, the refusals (replace_all, a point off the
  page, Ctrl+S, Enter), a click on the page (the link setting is checked);
- Excel: 42 into a cell, tab and new line, arrow / Enter / Tab, typing at a
  point, Ctrl+S refused, a point off the grid, clicking and typing on a cell
  with a test link refused (no Office window appears), the same cell clicked
  once the link is gone;
- the same answers from both, the documents changed the same way, neither
  app came to the front, no fake input;
- an Office pop-up (the test disables the Excel test window for a moment, as
  a pop-up does): the same refusal from both.
`cargo test` 13 of 13 (new: the request values have Windows' exact memory
layout and are read like in Python).

**Measured** (60 s idle after work): Rust 0% CPU, 10.2 MB (1.7 MB of its own);
right after typing in Word (Office's automation code is then loaded) 0% CPU,
15.1 MB (2.5 MB). Python 0% CPU, 25.8 MB (15.0 MB). `mime.exe` is 817 KB.

## Rust step 9: the preview

`mime.exe` now has the preview window, the same as the Python version:
- Claude's screen, scaled down, refreshed 5 times per second while Claude
  works and once per second when it has done nothing for 10 seconds; nothing
  is saved. Minimized: no refreshing at all.
- It never takes the focus: it opens without it, and clicking it doesn't
  take it either, so its STOP button works while you keep typing elsewhere.
- A yellow ring where Claude last acted (click, typing, scroll, keys), with
  what it did, for 4 seconds; and the strip with Running/STOPPED and the red
  STOP button (the same as Ctrl+Alt+F12).
- It opens when a window first goes to Claude's screen ("preview":
  "when_used", the default), at the start ("at_start") or only with
  Ctrl+Alt+F10 ("hotkey_only"); Ctrl+Alt+F10 shows and hides it; it closes
  when the session ends.
- The new code is `rust/src/preview.rs`.

**Tests:** `test_rust_server` 149 of 149. New, for each version on a fresh
test window:
- no preview at the start, it opens on the first move without taking the
  focus, the yellow ring appears where Claude clicked, Ctrl+Alt+F10 hides it
  and shows it again, its STOP button refuses the next action and puts the
  window back, it is gone when the session ends, and an outside guard sees no
  fake input;
- "at_start" and "hotkey_only" are respected;
- both previews have the same title and place, and their status strips look
  the same, pixel for pixel ("Running - last action: left click", and
  STOPPED).
Fixed in the test: the Word check counted its typed lines after typing "at a
point", which can land inside an earlier test line; it now counts before.
`cargo test` 14 of 14.

**Measured:** idle after work, Rust 0% CPU, 10.2 MB (1.7 MB of its own);
Python 0% CPU, 25.2 MB (14.0 MB). With the preview open and Claude idle (one
picture per second): Rust 1.3% of one CPU core (0.07% of the whole CPU),
26.3 MB (2.7 MB); Python 1.2% (0.06%), 41.3 MB (15.6 MB). Most of that is
Windows copying the screen picture. With the preview minimized, both 0% CPU.
`mime.exe` is 850 KB.

## Rust step 10: mime check and the old settings folder

`mime.exe check` (and `mime.exe check --json`) is the setup check, the same
as the Python version's `mime check`, with the same words:
- Windows (10 or 11, 64-bit, not as administrator), Config, Agent screen,
  Hotkeys and Server, in the same order. The second line says "Program:
  mime.exe ... (Rust version, needs no Python)" instead of the Python version.
- It changes nothing: unlike the server, it only looks at which rules are new.
  To test the server it starts one for a moment (not if one already runs).
- `--json` prints exactly the same text as Python's (accents written as
  \uXXXX), so the install guide can read either.

The old settings folder: before the rename (v0.8.0) Mime's folder was
`%LOCALAPPDATA%\second-screen`. Like the Python version, `mime.exe` moves it to
`%LOCALAPPDATA%\mime` once, before anything reads the settings; if a file in it
is held open it copies it instead; if `mime` already exists it leaves both
alone.

**Tests:** `test_rust_server` 166 of 166. New:
- `mime check --json` from both, the same report and exit code, in 9
  situations (one rule, none, a blocked program by name and by full path, a
  wrong preview option, preview at_start, a named and an unknown agent
  monitor, accents), with rules already seen, a broken config.json, while a
  server runs, and with the stop key taken by another program; the plain-text
  report has the same words;
- the old folder, in a stand-in AppData folder for each version: moved;
  copied while a file in it is open; left alone when `mime` exists. The same
  result from both.

Found and fixed: with a broken config.json, the Rust check said the agent
screen was fine while Python's failed there too; now both fail.

Fixed in the test itself, three timing problems that showed up on a busier
PC (Word and Excel open): a fresh test window is now pictured only once it
has finished drawing (two pictures in a row the same, instead of a fixed
half second); each `mime check` waits until the previous check's short test
server has ended; and the Notepad, Word and Excel test windows had to be
opened again (they were closed overnight).
`cargo test` 16 of 16.

**Measured** (60 s idle after work): Rust 0% CPU, 9.0 MB (1.6 MB of its own);
Python 0% CPU, 24.5 MB (15.3 MB). `mime.exe` is 919 KB.

## Rust step 11: packaging (mime.exe attached to each release)

Your choice: `mime.exe` is not kept in the repository. Each GitHub release
gets the `mime.exe` that was built for it, and its SHA-256 fingerprint is
written into the plugin. Nothing else is needed: no uv, no Python.

- **`bin\mime.cmd`, the launcher.** The plugin starts it with
  `cmd.exe /d /c` (`/d` skips any AutoRun commands, which could print into
  Mime's conversation with Claude Code). The first time, it downloads the
  release's `mime.exe` into `%LOCALAPPDATA%\mime\bin`. Before **every** start
  it compares the file's fingerprint with the one written in it: a file that
  doesn't match is deleted and never started. It calls Windows' own `curl.exe`
  and `certutil.exe` by their full paths, so programs with those names in the
  folder Claude Code was opened in are never used. It prints nothing on
  Mime's own output, and passes on words (`mime.cmd check`) and the exit
  code. Old downloaded versions are removed.
- **`tools\release.py X.Y.Z`** builds `mime.exe` and writes its version and
  fingerprint everywhere they must match: `rust/Cargo.toml`, `plugin.json`,
  `marketplace.json`, the launcher and INSTALL.md. Then it prints the
  commands to publish. It publishes nothing itself.
- **The install guide** no longer installs uv. Step 2 downloads `mime.exe`,
  checks its fingerprint and runs the setup check; the plugin later uses
  that same file. The steps are renumbered (0-7). Uninstalling ends Mime's
  servers first, since a running program can't be deleted. Their watchdogs
  put back any moved window.
- **README and DEVELOPMENT.md:** the requirements, the measured numbers,
  the manual install and how to release.
- **`.gitattributes`:** `mime.cmd` is stored with Windows line endings
  exactly, because cmd.exe can misread a batch file without them.

**Tests** (none of them needs hands-off; they touch no window):
- new `tests/test_launcher.py`, 12 of 12. It uses a pretend release on this
  PC and a stand-in AppData folder, both with a space in the path:
  - first start downloads, and the server answers its 8 tools through the
    launcher, as Claude Code starts it;
  - only the server's messages on the normal output;
  - old versions removed;
  - next start without a download;
  - ending cmd.exe also ends mime.exe;
  - words and exit code passed on;
  - a changed file deleted and not started;
  - a wrong download deleted and not started;
  - a failed download explained;
  - fake `curl`/`certutil` in the opened folder never run (with a control
    showing they would run if called by their bare names: this needs
    `NoDefaultCurrentDirectoryInExePath` removed, which this environment
    sets);
  - the real launcher differs from the test copy only in version,
    fingerprint and address.
- `tests/test_folder_code.py` 4 of 4: it read the plugin's Python command,
  which is gone; it now checks the Python server's own command.

**Postponed to step 12** (hands-off, by your choice):
- the full comparison run (`test_rust_server`);
- the full test suite;
- a real install from a real GitHub release. The launcher can only download
  for real once a release with `mime.exe` exists.

**Measured:**
- The launcher adds about 0.09 s at start (answer after 99 ms instead of
  12 ms).
- The waiting `cmd.exe` uses 0% CPU and about 9 MB of memory (7.8 MB of its
  own) for as long as Mime runs. Claude Code watches that process, so it
  can't end early.
- So a session's Mime is about 18 MB in all, against about 50 MB for the
  Python version. `mime.exe` is unchanged: 0% CPU and 9.0 MB idle.

## Rust step 12 (part 1): the full hands-off run and the numbers

Two full runs of every test (`tools/run_all_tests.py`), with the Notepad,
Word and Excel test windows open:
- **First run:** 21 of 22 test files passed. One check in the Rust
  comparison failed: "the same picture from both"
  ([report](test-results/2026-12-11_1855.md)).
- **Why:** about 1 picture in 6 of the test window comes out half-drawn, in
  BOTH versions, even long after the window has finished drawing. It is how
  Windows' `PrintWindow` (used by both) behaves while the text box repaints.
  The check photographed two different new windows, so it failed whenever
  one picture was a half-drawn one.
- **Fixed in the test:** both versions now photograph the same window, 3
  pictures each, and compare the picture each one saw most often. It passed
  10 of 10 times. A real difference would never match.
- **Not fixed in Mime:** an agent can sometimes get a half-drawn picture,
  in the released Python version too. Left for you to decide.
- **Second run:** 22 of 22 test files, 373 checks, all passing
  ([report](test-results/2026-12-11_1903.md)).

The numbers of both versions are in one table in
[rust-plan.md](history/rust-plan.md#results-2026-12-11-before-100). Idle after work:
- Rust: 0% CPU, 10.2 MB (1.7 MB of its own).
- Python: 0% CPU, 25.2 MB (14.0 MB of its own).

Still to do in step 12, each with your OK:
- the merge into `main`;
- the public 1.0.0 release with `mime.exe` attached;
- a real install from it;
- the Done test (it needs your typing).

## Rust step 12 (part 2): screenshots are never half-drawn

Your choice: fix it before 1.0.0, in the Rust version only. The Python
version is being replaced and stays as it is.
- **How:** `screenshot_window` now takes pictures until two in a row are
  identical (at most 5). If none match, it keeps the one it saw most often.
  `picture::steady_pixels` in `rust/src/picture.rs`.
- **Measured:** 30 screenshots of a fresh text window, 0.3 s apart:
  - Python: 9 half-drawn;
  - Rust: 0 half-drawn.
- **The cost:** the second picture, about 8 ms for a small window and 14 ms
  for a 1440x765 Excel window (20 ms and 56 ms per screenshot in all).

**Tests:**
- `cargo test` 17 of 17 (new: the "two in a row" rule).
- `test_rust_server` 167 of 167 (a hands-off run of about 3 minutes). New
  check: 20 Rust screenshots, 0.3 s apart, all whole.

## Release v1.0.0: the Rust version

Mime 1.0.0 is the Rust version: one `mime.exe` (921 KB), attached to the
GitHub release. The plugin's launcher downloads it once and checks its
fingerprint before every start:
`SHA-256 0557d581c9f66a6cbb3101389321ce4512113d68399bdcd120018b47c75a2a24`.

- `tools/release.py 1.0.0` wrote the version into `rust/Cargo.toml`,
  `plugin.json` and `marketplace.json` (now pointing to `v1.0.0`), and the
  version and fingerprint into `bin/mime.cmd` and INSTALL.md.
- Before building, two development texts were replaced: the server's start
  message names its version instead of "step 10 of docs/rust-plan.md", and
  an unknown tool now gets "Unknown tool: ..." instead of "not in the Rust
  version yet".
- The launcher test's last check had expected exactly 3 differing lines.
  Now the real launcher and the test copy carry the same fingerprint (the
  same `mime.exe`), so it accepts differences in those 3 lines only.
- The `rust` branch is merged into `main` (a fast-forward: `main` had
  nothing the branch lacked).
- The Python version stays in the repository as the referee of the
  comparison test. It is no longer what users install; v0.9.2 and older
  releases keep it.

**Tests** on this build:
- `cargo test` 17 of 17;
- `test_launcher` 12 of 12;
- `mime.exe check`: ready.

The full run (373 checks) and the comparison run (167 checks) were on the
commits before. Only the two texts above changed since.

## The Done test with 1.0.0, and a "now in front" notice that wasn't real

After the release, the plugin on this PC was updated to 1.0.0. After a
restart of Claude Code, the launcher downloaded `mime.exe` from the release,
its fingerprint matched, and `mime check` said ready. Then the Done test: you
typed in the checker while Claude Code, using only the Mime tools, moved
Notepad to the agent screen, typed the text, saved it and moved it back.

- **Run 1: 7 of 8 checks.** All 132 key presses arrived, with no fake input
  and no cursor move. But "this window never lost the front" failed: the
  checker saw Notepad come to the front. Each Mime action had passed its own
  check.
- **Run 2, with a recorder of every change of the window in front: 8 of 8.**
  91 of 91 key presses arrived; nothing came to the front during the four
  steps.
- **Found by reproducing it** (hands-off, with a stand-in for the checker):
  - Windows sends a "now in front" notice the first time a program it has
    *just started* is activated in the background. Before run 1, Notepad had
    just been opened from this Claude Code session.
  - The notice came at the start of `type_text`, from Mime's quiet activation
    (which marks the window active without bringing it forward).
  - Both versions do it, so it is not new in 1.0.0; v0.9.2 does the same.
  - The window in front doesn't change: looking at it about every millisecond,
    Notepad was never there. That is why all of your keys arrived.
  - With a Notepad that had been open for a while, the notice never came.
- **The checker now counts only real changes.** For each notice it checks the
  window really in front, and it also looks at the front about every
  millisecond. Notices that weren't real are listed separately ("a 'now in
  front' notice only"), never hidden. Tested with the checker window hidden: a
  pretend notice that isn't real passes and is listed; a real one fails.
- **DEVELOPMENT.md:** open Notepad yourself, a while before the Done test.

## Programs Claude builds, step 1 (part 1): trying to break the invisible desktop

New goal: a game Claude Code is building must not open on your screens, and
your mouse and keyboard must have no effect on it. Today Mime can't do that: it
can't start programs, only move a window after it has opened.

The idea tested is a second Windows desktop that is never shown. Only spike
scripts were written; Mime itself is unchanged. All results and limits are in
[hidden-desktop-spike.md](history/hidden-desktop-spike.md).

- **Your input doesn't reach it:** 182 key presses, 83 mouse buttons and
  thousands of mouse moves were counted on the normal desktop, 0 on the
  invisible one.
- **It can't take the front:** it tried every 1.5 seconds for 7 minutes.
- **Seen and played there:** a 3D Godot game (Vulkan, Direct3D 12), a Tkinter
  window, a C# window, a WebGL page in Chrome.
- **Doesn't work:** pictures of OpenGL games are blank, and games that only ask
  Windows "is this key down now?" can't be given keys.
- **Not run yet:** part 2, hands-off, with games that lock the mouse or go
  fullscreen.

## Programs Claude builds, step 1 (part 2): a hidden game can lock your mouse

The hands-off test. Mime itself is still unchanged.

- **Found: a game on the invisible desktop can lock your mouse in a box**, and
  the lock can stay on after the game has ended. Moving the mouse, changing the
  resolution and taking the front were all refused; fullscreen changed nothing.
- **Prevented for the program Mime starts:** it gets a weaker handle to the
  "window station", and Windows refuses the lock. Godot runs normally that way.
- **The gap:** a program started by that program can still lock the mouse, if it
  was started without passing handles on. Python's `subprocess` does that.
- **During the search, the mouse lock was also tried while the PC was in use**
  (a box one pixel smaller than the screens, and one the size of the main
  monitor). That was a mistake for the second one: with several monitors it can
  be felt. Later tries had a guard that frees the mouse at once.
- Details and the ways to close the gap: [hidden-desktop-spike.md](history/hidden-desktop-spike.md).

## Programs Claude builds, step 1 (part 3): the mouse lock is prevented

With your OK, a small temporary permission was tested. Mime is still unchanged.

- **The gap is closed:** programs started without the "sign-in session" badge
  can't lock the mouse, and neither can anything they start (5 of 5 ways
  refused). They can't open your normal desktop either.
- **Real programs still work that way:** Godot, Tkinter and C# could be seen and
  used as before. A Godot game that locks the mouse left yours free.
- **What it needs:** one small entry in your session's permissions while Mime
  runs programs. No admin rights; it was removed after each test.
- **Chrome is the exception:** it doesn't start without the badge, so it gets the
  weaker protection from part 2.
- Step 1 of 6 is done. Details: [hidden-desktop-spike.md](history/hidden-desktop-spike.md).

## Programs Claude builds, step 2: start, list and stop

Mime can now start programs on the invisible desktop. In the repository only:
the released version is still 1.0.0. Claude can't see or use these programs
yet; that is step 3.

**Three new tools** (11 in all, only in the Rust version):
- `start_program` starts a program in a project folder. It answers once a window
  is open, the program has ended, or after 5 seconds, with the window titles and
  what the program printed (useful for error messages).
- `list_programs` shows what runs, what ended and with which exit code.
- `stop_program` asks the windows to close, and after 2 seconds ends the program
  and everything it started.

**You decide what may start**, with two new lists in `config.json`, both empty:

```json
"project_folders": ["C:\\Users\\me\\projects\\my-game"],
"project_programs": ["C:\\Godot\\Godot.exe"]
```

- Programs inside a project folder may start, and the listed ones from elsewhere
  (a game engine, `python.exe`), by full path. For one built on Chrome:
  `{"program": "...", "chromium": true}`, which means the weaker protection.
- Refused in any case: terminals, File Explorer, Claude Code and the like (Python
  is the exception), scripts, and folders that hold far more than one project (a
  drive, your user folder, Windows, Program Files).
- A new entry is reported to you at the next start, like new window rules.
- **What this does not limit:** a started program can do what any program of
  yours can, such as read your files or use the internet.

**Everything ends** with the stop key, when Claude Code closes, and if Mime
crashes (then Windows itself ends the programs). The small permission exists only
while programs run; after a crash the watchdog removes it.

**Tests**
- New `tests/test_programs.py`, 43 of 43, while the PC was in use: the rules, odd
  arguments, programs started by programs, stopping in every way (also by killing
  Mime), the mouse lock refused twice over, no window on the normal desktop, and
  the permissions afterwards exactly as before. Chrome with the weaker protection.
- Two 3D Godot games that try to lock the mouse, started through Mime: 144 fps
  each, mouse free.
- `cargo test` 21 of 21, `test_launcher` 12 of 12.
- The comparison with the Python version, without its hands-off parts: 70 of 76.
  The other 6 need the Notepad test window, which wasn't open. The full run comes
  before the release.
- **The launcher test had to change:** Mime's list of tools no longer fits in a
  pipe's small buffer, so the test must read it or close the pipe, as Claude Code
  does. 1.0.0 didn't show this because its list is shorter.

**Measured:** idle 0% CPU, 9 MB (1.6 MB private). With two games running 0 to
0.1% of one core, 11 MB. While programs run, the watchdog (about 7 MB) runs too.

## Programs Claude builds, step 3: see and play

Claude can now see and play the programs on the invisible desktop. Still only in
the repository; the released version is 1.0.0.

**The tools you know work there too:** `screenshot_window`, `click`, `type_text`,
`press_keys` and `scroll`, with the `window_id` that `start_program` and
`list_programs` now give. Chrome windows can be clicked and typed in there, which
isn't possible on your own screens.

**Three new tools, only for those programs** (14 in all, Rust version only):
- `hold_keys`: one or more keys together, up to 10 seconds ("right+space").
- `move_mouse`: tells the program where the mouse is. Yours doesn't move.
- `drag`: press a button, move, let go.

The rules stay: every action runs inside the guard, the stop key ends even a long
hold at once, there is no real mouse or keyboard input, and terminals and
Open/Save dialogs are refused. In your own windows the three new tools are
refused.

**Tests**, all while the PC was in use:
- `tests/test_play.py`, 35 of 35, run twice in a row: a program prints what it
  receives, and that is compared with what was sent.
- `tests/test_play_games.py`, 22 of 22, run twice in a row: a 3D Godot game with
  Vulkan and Direct3D 12 at 144 fps (seen, a key held 1.5 seconds, clicked), and a
  page in Chrome (keys, clicks, a drag, the wheel, typing).
- `test_programs` 43 of 43, `test_launcher` 12 of 12, `cargo test` 23 of 23.
- The comparison with the Python version, without its hands-off parts: 70 of 76,
  the same as in step 2 (the other 6 need the Notepad test window).

**Found and fixed on the way**
- **Screens with scaling, also in 1.0.0:** the Rust version never told Windows it
  can handle scaled screens (125 %, 150 %), as the Python version does. There,
  pictures and click positions could be off. Found by reading the code. All
  monitors here are at 100 %, so the fix is **not tested on a scaled screen**.
- A program that had been minimized and reopened no longer got any keys.
- A double click came too fast for some programs.
- Windows adds its own small "input indicator" windows on a separate desktop.
  They are now left out of the list.

**What doesn't work**
- OpenGL windows give blank pictures. Mime now says so with the picture, and says
  what to do (start with Vulkan or Direct3D).
- Programs that ask Windows where the mouse is get no answer on an invisible
  desktop. So a hover effect can vanish at once, and Tkinter sometimes reports a
  stray point during a drag. Mime tells Claude, so it doesn't look for a bug.
- From step 1, unchanged: games that only ask `GetAsyncKeyState` can't be given
  keys, and games that lock the mouse don't notice `move_mouse`.

**Measured:** idle 0% CPU, 9 MB (1.7 MB private). While holding a key 0.3% of one
core, 11 MB. One picture takes about 17 ms. With two games running: 0%, 11 MB.

## Programs Claude builds, step 4: watch, and open on your own screen

You can now see what Claude does on the invisible desktop, and play the program
yourself. Still only in the repository; the released version is 1.0.0.

**Watch:** Ctrl+Alt+F10 opens the preview, as before. While Claude works with a
hidden program, it shows that program live, with its pop-ups and the yellow ring
where Claude acted. With several programs it shows the one Claude used last.
- It **doesn't open by itself** for these programs: a window that pops up would
  bother you. Claude is told to mention the key once.
- With `"preview": "at_start"` it opens at the start, as before.
- A program that hangs can't block the preview, so its STOP button always works.

**Open on my screen:** a blue button in the preview, next to STOP.
- A window can't move from one desktop to another, so this starts **a new copy**,
  from the beginning, next to the hidden one.
- **Only you can press it.** Claude has no tool for it, and can't click in the
  preview: Mime now refuses its own window, even if it was allowed by mistake.
- The copy is yours. Claude can't see it, and the stop key, `stop_program` and
  closing Claude Code leave it open. It also runs without Mime's protections, as if
  you had double-clicked it, so it can lock your mouse, as games do.
- Claude can give the copy other arguments (`play_arguments`), so that you don't
  get its test switches.
- Programs built on Chrome: the hidden one ends first. Otherwise the copy would
  only tell the hidden one to open another window.

**Tests**, all while the PC was in use:
- New `tests/test_watch.py`, 26 of 26: the preview follows Claude's work, STOP
  works while a program hangs, the preview never takes the front, and one copy
  opens on the normal desktop, also after an impatient second click.
- `test_programs` 43, `test_play` 35, `test_play_games` 22, `test_launcher` 12,
  `cargo test` 23: all passed. The comparison with the Python version: 70 of 76, as
  before (the other 6 need the Notepad test window).
- **Not tested:** a real game opening on the user's screen. The test's copy opens no
  window, to not disturb anyone. It belongs in the hands-off run.

**Measured:** preview closed 0% CPU, 12 MB, also while a game runs hidden. Preview
showing a 3D game at 144 fps: 1 to 6% of one core, 16 to 28 MB. Over 70 seconds
memory and handles didn't grow.

## Programs Claude builds, step 5: Claude uses it by itself

Until now you would have had to ask Claude to start a game through Mime. Now Claude
is told on its own, in three places. Still only in the repository; the released
version is 1.0.0.

1. **At the start of each session** Claude reads: never start a program with a window
   through the terminal, use `start_program`. It also reads which folders you
   allowed, or that you allowed none yet and it should ask you.
2. **A new skill, `run-hidden`:** how to start, see, play and stop such a program, and
   what doesn't work there, so that Claude doesn't look for a bug in your game.
3. **An automatic check** before each Bash or PowerShell command. If the command would
   open a window on your screen, it doesn't run, and Claude reads what to do instead.

**About the check** (`hooks/hooks.json`, `rust/src/commands.rs`):
- It works only in the project folders you allowed. Elsewhere it says nothing.
- It reads the command and looks into the project's files, e.g. whether the script
  imports pygame. It knows Godot, Python, C#, Rust, Electron, web pages and `.exe`
  files. It runs, sends and keeps nothing.
- **It is a reminder, not a wall.** Claude can repeat the command with `# mime: ok` at
  the end if it opens no window, or if you asked for it on your screen. Some ways
  around it remain, such as a script that starts another script that starts a game.
- The Mime that is already running answers, so no extra program starts each time.
  If Mime can't start, all commands run as always.

*Hook:* something Claude Code asks or runs by itself at a fixed moment, here "before
each command".

**Tests**, all while the PC was in use:
- New `tests/test_commands.py`: 36 commands that open a window are caught, 29 that
  don't are left alone. The first run found two gaps, both fixed.
- New `tests/test_claude_code.py`, 12 of 12: the real Claude Code program with this
  plugin. A small stand-in on this PC plays the model, so no account is needed. The
  instructions arrive, both shells are checked, and the test's window only ever ran
  on the invisible desktop.
- `test_programs` 43, `test_launcher` 12, `cargo test` 25: all passed. The comparison
  with the Python version fails only where the Notepad test window is missing. It now
  allows for the longer start message.
- **Not tested:** whether the real Claude, left alone, chooses `start_program` by
  itself. The separate Claude Code used for tests isn't logged in. Step 6 shows it.

**Measured:** idle 0.000 s of CPU in 45 seconds, 10 MB. One check: less than 1 ms, in
a small project.

## Programs Claude builds, step 6: the proof with a real Claude

A separate, real Claude Code got two ordinary requests: "build me a small game, run it
and play it a little". Mime wasn't mentioned. The user used the PC meanwhile.
`tools/proof.py` watched about 30 times a second.

| | Catching game (Python) | Platform game (Godot) |
|---|---|---|
| Claude chose the invisible desktop by itself | yes | yes |
| What it tried out | catching, losing lives, game over, restart | all three jumps, the coin, restart |
| Windows on the user's screens | 0 | 0 |
| Times in front | 0 | 0 |
| Mouse locked | never | never |
| Fake mouse or keyboard input | 0 | 0 |
| Time | 30 seconds | 78 seconds |

A control showed that the recorder does notice a window when there is one. The check
before commands wasn't needed: Claude read the skill first, both times.

**What the proof found: a false alarm.** The first Godot run stopped halfway. Mime's
guard had seen 2 fake mouse events while Claude held a key, and it stopped everything.
- Windows refuses fake input from a hidden program: 10 tries, 0 accepted. Mime has no
  code for it. 40 more key holds in the same game gave no such event. So another
  program on the PC made them. Which one isn't known (mouse software can do this).
- **The user decided:** for hidden programs, the guard now reports such events and
  goes on. If a hidden program comes to the front, it still stops everything. For the
  user's own apps nothing changed.
- After a stop by the guard, Mime told Claude that the user had pressed the stop key.
  Now it says that it was the guard.
- The recording of that first Godot run was lost to a mistake in the script. The table
  shows the repeated run.

*False alarm:* a warning about something harmless. A guard that rings too often gets
ignored, or gets in the way, so these are worth fixing.

**Not shown:** the proof ran with one Claude model, for two small games, for less than
two minutes in total.

**The full hands-off run:** 29 of 29 test files passed, 548 checks
([report](test-results/2026-12-12_1414.md)). New in it: `tests/test_open_real_game.py`.
The preview's button opened a Tkinter window and a Godot game on the user's own
screen: one window each, in front, showing the game. Claude couldn't see them, and
they stayed open when the hidden one was stopped.

**Released as 1.1.0** (2026-12-12). The six most important test files ran once more on
exactly the published `mime.exe`. Idle: 0% CPU, 10 MB. The goal of these six steps is
reached: what Claude builds no longer opens on the user's screen.

## Version 1.1.1: the settings file people couldn't find

**What went wrong.** After the 1.1.0 release the user ran my command to allow their
projects folder. Nothing changed, because there are **two** settings files:
- Windows gives the Claude desktop app a private copy of folders in AppData. Mime
  runs inside that app, so it reads the private copy.
- The user's own terminal sees the normal folder. The command changed that one.

The guides told everybody to edit the normal one, so any user of the desktop app could
end up in the same place.

**What is fixed.**
- **Mime names the file it really reads**, with its full path: at the start of each
  session, in the setup check, and when a folder isn't allowed. It asks Windows for the
  real place, so this is right in the app and in a terminal.
- **The README has both places**, and the easiest way: ask Claude to open the file.
- **A second protection rule.** The install adds a rule that keeps Claude's file tools
  away from Mime's settings. It didn't cover the private copy's full name: in the test,
  Claude Code could change a file there. Now there is a rule for both places.

**Tests.** `test_claude_code` (14 checks) reads the two rules from INSTALL.md and tries
them in the real Claude Code, on a pretend folder. `test_commands` (16) checks that the
start message names the real file and stays under 2 KB, also with many long folder names.
The install step and its uninstall were tried on a throwaway settings file.

*Private copy:* apps from the Microsoft Store and similar installers may not change
shared folders, so Windows quietly gives them their own. The app doesn't notice.

**Also fixed:** the check before commands stopped `mime.exe --version`, which only
prints a line. A program asked only for its version or help is now left alone.

**Released as 1.1.1** (2026-12-12), after 183 checks on exactly the published `mime.exe`.

## Settings window, step 1: trying the risky parts

The plan is in [settings-window-plan.md](history/settings-window-plan.md). Before building the
real window, a small test window answered the open questions:
- **Only real clicks count.** Nine click messages sent by another program were ignored,
  and the user's own three clicks counted. Windows itself says where a click came from.
- **The normal folder dialog works**, also from inside the Claude desktop app.
- **Mime's own focus check isn't disturbed** when that dialog opens.
- **Found:** after the dialog closes, the window is left in front. The real one has to
  give the front back to the program the user was in (step 4).

Mime itself hasn't changed in this step, so no idle measurement.

*Spike:* a small throwaway program that answers one question before the real work starts.

## Settings window, step 2: settings that can change while Mime runs

Until now Mime read `config.json` once, at the start. Now a change can count at once.
There is nothing to see yet: the window comes in step 3.

**What happens with a change** (`rust/src/settings.rs`)
1. Mime checks that the file is still the one it read. If something else changed it,
   nothing is saved.
2. The new entry is checked by the same code that reads the file, so a terminal or a
   whole drive is refused, with the reason.
3. The file is saved: Mime writes a new file and swaps it in, so it is never half
   written. Entries Mime doesn't know stay as they are.
4. The change counts at once. Programs on the invisible desktop whose folder was
   removed are ended.

**Also better now**
- With two Claude Code sessions, the one that takes over reads the settings again, and
  names new rules as at every start. If the file is broken, it allows nothing and says why.
- `list_programs` names the project folders that count now.

**The agent can't reach this.** There is no tool for it, and nothing in Mime calls it yet.

**Tests.** 5 new Rust tests (31 in all), each with a settings file of its own; one of them
removes a project folder while its program runs, and only that program ends.
`test_programs` (46 checks) has 3 new ones for the takeover. With the other tests that
this touches: 186 checks, all passed. Swapping the file was also tried in the private
folder of the Claude desktop app. Not run yet: the tests that need the Notepad window;
they come with the hands-off run in step 6.

**Idle:** 0 s CPU in 30 s, 9.1 MB.

*Snapshot:* the settings are one object that never changes. A change makes a new one and
swaps it in, so no part of Mime ever sees half a change.

## Settings window, step 3: see and remove

The preview (Ctrl+Alt+F10) has a **Settings** button now. It opens a window that lists the
apps Claude may use, the project folders and the programs they need, each with a
**Remove** button, and lets the user choose when the preview opens. Adding comes in step 4.

- **Removing counts at once.** A hidden program from a removed folder ends, and the window
  of a removed app comes back from Claude's screen.
- **Apps allowed with Ctrl+Alt+F11 are listed too**, with "until Claude Code restarts".
- **Entries that don't work say why**, for example when the folder is gone.
- **Only a real mouse counts**, on this window and now also on "Open on my screen". The
  STOP button still takes any click.
- **The window never takes the focus**, and Claude can't click in it or look at it. The same
  now holds for every window of Mime itself.

**Also fixed:** if the user pressed stop, or removed an app, at the very moment its window
was being moved to Claude's screen, the window could have stayed there. Now it goes back.

**Tests.** New: `test_settings_window` (20 checks). With the other tests this touches: 208
checks, all passed, and 33 Rust tests. The buttons ignore faked clicks, so the tests that
press them use a build of their own that can't be published
([settings-window-plan.md](history/settings-window-plan.md), "Results of step 3").

**Not tested yet:** a real click on the new button, and a screen with scaling.

**Idle:** 0 s CPU in 30 s, 9.1 MB. While the settings window is open: 0.06 s in 30 s.

## Settings window, step 4: add without typing

Nobody has to edit `config.json` any more. In the settings window:
- **Allow an open window** lists the windows that are open now. For each: "Only this
  title" or "All its windows". Terminals, password managers and the other programs that
  can never be allowed are not offered, and neither are apps from the Microsoft Store.
- **Add a folder** and **Add a program** open the normal Windows dialog. What was chosen
  only counts after a click on **Allow** in Mime's own window, which also says what it means.
- **Programs built on Chrome** are recognised, so their weaker protection is set and said.
- **Everything counts at once.** When something isn't allowed, Claude now tells the user
  where to click instead of which file to edit.

**Details**
- A rule names the program's full path, so another program with the same name doesn't
  count. If a folder in the path carries a version number, which changes with every
  update, the rule names only the file.
- After a Windows dialog, the program that was in front before gets the front back.

**Tests.** `test_settings_window` has 30 checks now; among them, a window is allowed, goes to
Claude's screen, and comes back when its app is removed. For the dialogs, the tests' own
build gives a fixed answer. 35 Rust tests.

**Not tested yet:** the two real Windows dialogs from this window, and giving the front back.
They need a real click, so they are part of the user's short try at the end.

## Settings window, step 5: Resume, and a stop that lasts

- **Resume.** After the stop key or the STOP button, the settings window says "Mime is
  stopped" at the top, with a **Resume** button. Claude Code no longer has to be restarted.
  Claude is told that only the user can resume, and where.
- **A stop by Mime's own guard can't be resumed.** If an action broke a rule, Mime stays
  stopped until Claude Code restarts. The same if another program holds the stop key;
  Mime used to call that "stopped by the user", now it says what is wrong.
- **A stop can't be lost by accident any more.** Since 1.1.0 Claude Code starts Mime again
  by itself if it was ended, and the new Mime had forgotten the stop. Now the stop is
  written down, next to the settings, with the Claude Code it happened in, and counts as
  long as that one runs. **This also closes a way around the stop key:** ending Mime
  is no longer enough.

**What it can't do:** like the settings file, the note about the stop is a file, and
Claude's terminal commands could delete it.

**Tests.** `test_settings_window` has 36 checks now; one ends Mime while it is stopped and
starts it again. With the other tests this touches: 224 checks, all passed, and 36 Rust
tests. **Idle:** 0 s CPU in 30 s, 9.2 MB.

## Settings window, step 6: the guides

- **README, INSTALL, SECURITY and both skills** now explain the settings window and
  Resume instead of editing a file and restarting Claude Code.
- They describe 1.2.0, which isn't released yet. A note at the top of the README says so
  and links to the guide of the current release. It goes away with the release.
- The little test window from step 1 is gone: the real window does its job.

**Still to do for 1.2.0:** a short try with the user's real mouse, the full hands-off test
run, and the user's OK to publish.

## Settings window: the user's try with a real mouse

With the real `mime.exe` (not the tests' build) and made-up settings. Recorded were only
program names and how many entries there were.

| What the user did | What was recorded |
|---|---|
| Settings, in the preview | the window opened; the Claude app stayed in front |
| Add a folder, in Windows' dialog | the dialog had the front, then the Claude app had it back at once |
| Allow | only now was the folder in the file |
| Add a program, then Cancel | nothing changed, and the front went back again |
| The stop key, then Resume | stopped for 4 seconds, then running again |
| Remove | the folder was out of the file |

The user looked at the list of open windows too and found nothing odd. This closes the
open question from step 1: the front now goes back after a dialog.

## Version 1.2.0: the full test run and the release

- **First run: 29 of 30 test files passed.** Three checks failed because they were out of
  date: they expected the old Python version's preview to look exactly like the new one,
  which now has a Settings button. They compare the STOP button now.
- **Second run, on the exact file that is released: 30 of 30, 594 checks.**
- **Idle:** 0 s CPU in 30 s, 9.2 MB.

## A new look for both windows

The user asked for a redesign: premium, minimalist, graphite. The plan and the results are in
[redesign-plan.md](history/redesign-plan.md). What the windows do didn't change, only how they look.

- **One design system.** Both windows had their own colours and drawing code. Now
  `rust/src/look.rs` has it once, so they always match.
- **Settings:** one card per category, with its "Add" button in the card's heading.
- **Main window:** a margin and a thin border around the picture, a quiet strip with a dot for
  the state, and a Stop button that turns fully red only under the mouse.
- **Soft transitions** for the mouse, the preview choice and new pages. They respect Windows'
  "animation effects" switch and use no CPU when nothing moves.
- **No new library.** Windows' simple drawing has no smooth round corners, so Mime computes
  those pixels itself.

**Seen once, not explained:** the old Python version's setup check crashed in one test run. It
isn't part of what users get, this change didn't touch it, and it didn't happen again in 8 runs.

**The user's try (2026-12-13):** both windows, with a real mouse and made-up settings. The user
likes the new look. Stop, Resume and changing a setting were not used in this try; the
automatic tests cover them, and the try before 1.2.0 did with the old look.

**To look into:** the Settings window was in front for 15 seconds, without a Windows dialog being
open. Mime's windows should never take the keyboard, even when clicked. A guess, not checked yet:
moving or resizing a window by its frame makes Windows activate it. To find out: does 1.2.0 do it too?

## Moving Mime's windows doesn't take the keyboard

**Found:** pressing the title bar or an edge of a Mime window makes Windows activate it, although
the window refuses the focus in every other way. Version 1.2.0 does it too, so it isn't from the new look.

**Fixed:** while the user moves or sizes a window, Mime answers "no" when Windows wants to activate it
(`frame_pressed` in `rust/src/look.rs`). On the taskbar and with Alt+Tab it still comes to the front.

**The test** `tests/test_frame_focus.py`: 9 of 9 checks pass; with 1.2.0 the three frame checks fail, as they should.

**Not proven yet:** the presses in the test are posted messages. With them the old version became
active, but did not come to the front as in the user's try. So a real mouse must still show that
it stays behind now, and that dragging works as before.

## Preparing 1.3.0 (not published)

On the branch `release-1.3.0`, so that `main` doesn't point to a release that doesn't exist yet.

**Full run on the exact file (SHA-256 e73ef551...):** 30 of 31 test files. `test_frame_focus` stopped before
its first check. Why isn't known: the runner kept no reason. Alone, on the same code, it passes 9 of 9.
Idle: 0 s of CPU in 30 s, 9.9 MB.

**A rare crash of Python:** once, the focus test passed all its checks and then crashed while closing, with
the same code (0xC0000005) as the setup check earlier. Both are Python programs, not `mime.exe`. It did not come
back in 72 repeats, so the cause is unknown. Now the test runner writes down the exit code and keeps
the full output on this PC (`scratch/failed-tests.txt`), so the next crash can be explained.

**Before publishing:** the user moves and resizes the windows with a real mouse, and one more full run.

**The user's try with a real mouse (2026-12-13), the exact 1.3.0 file:** both windows were dragged by the
title bar, and the program in front stayed in front the whole time. Before the fix, Settings came to the front.
The user says it all felt normal.

Not in the record of this try: resizing, dragging to the top edge of the screen, and the taskbar. For
resizing and for coming to the front when chosen there are only the automatic checks (posted messages).

The windows jumped to their new place when the mouse was let go. That is this PC's Windows setting ("Show window
contents while dragging" is off). With the setting on, dragging has not been tried.

**Second full run on the exact 1.3.0 file:** 30 of 31 test files, 605 checks OK, 2 not. `test_frame_focus` passes
now (9 of 9). Idle: 0 s of CPU in 30 s, 9.9 MB.

**The 2 checks:** they expected exactly one Notepad window and found two. Both versions of Mime gave the same list,
so a second window really was open for a moment. No test starts another Notepad; who opened it isn't known.
The mouse or keyboard was used three times during the run. The check now looks for the test window itself instead
of counting. That corrected check has not been run with Notepad yet.

**Together:** every check passed on the exact file in at least one of the two runs, but no single run was clean.

## Version 1.3.0 published (2026-12-13)

With the user's OK: the new look, and moving Mime's windows no longer takes the keyboard. `mime.exe` is the exact file
both full runs used. The badge shows the 605 checks that passed in the second run (2 did not, see above).

**On the user's PC since 2026-12-13:** checked after the restart. 1.3.0 runs, it is the published file (same SHA-256), the
settings are kept, and a hidden test program started, was seen and was stopped without showing on the screens.

## The open items after 1.3.0

**The rare crash: a bug in Python, not in Mime.** Found by repeating small programs thousands of times:

| Program | Crashes while closing |
|---|---|
| One line of plain Python: `platform.machine()` (it asks Windows through WMI) | 2 of 2000 (Python 3.15), 3 of 1500 (3.13) |
| The setup check of the old Python version, which used that line | 8 of 1000 |
| The same check without that line | 0 of 2500 |
| Plain `tkinter` (opens and closes a window), no Mime code | 1 of 7000 |

- The setup check doesn't use that line any more.
- The focus test uses `tkinter`. That fits its one crash, but that crash itself left no details.
- `mime.exe` uses no Python, so users never had this.

**Windows 10: tested on its closest relative.** GitHub has no Windows 10 computers, but free ones with Windows Server
2022 (build 20348: the same generation, without Windows 11's window colours). The job is
`.github/workflows/windows-server-2022.yml`. Both windows, the settings, hidden programs, playing them and
the focus fix work there. The pictures look the same, except that the title bar is a slightly lighter grey and
the scroll bar is the older, wider one. Not testable there: everything that needs the virtual screen. Windows 10
itself is still not tested.

**Found there: a limit of the guard.** While a window with administrator rights is in front, Windows hides faked keys
from every normal program, so also from Mime's guard (three checks failed). With a normal window in front it
catches them: 42 of 42 of Rust's own tests pass. Mime never fakes input anyway; the guard is the second check.

**A really scaled screen: works.** With the user's OK, the virtual screen was set to 150 %, 125 % and back to 100 %. 13 of 13
checks: both windows grow to 150 % there and get their old size back on a normal screen, a button there does its job, a change
of the scaling while the window is open counts at once, and the tests for watching, the settings and playing pass
with the agent's screen at 150 %. The pictures are sharp, nothing is cut off. (The windows were moved by the test, not by hand.)

**Still open: resizing with a real mouse.** The windows were opened for a second try, but the record shows no move or
resize. The automatic checks pass (posted messages).

## Install without the driver (2026-12-13, for the next version)

Until now the install guide always wanted the virtual screen, and its driver needs administrator rights. But games and
apps Claude builds never use it, and everything else also works in a window that stays where it is. So it is optional now:

- **Setup check:** without the virtual screen it says NOTE ("Mime works without one") and *ready*. Before: FAIL, *not ready*.
- **Claude's move to its own screen** answers "Not moved ... go on with the window where it is" instead of an error, so Claude
  doesn't stop there. No empty preview opens either.
- **Preview window:** "Nothing to show yet. Programs Claude runs hidden appear here" instead of "virtual monitor not found".
- **Install guide:** first asks what Mime is for (games and apps Claude builds, your own apps, or both) and skips
  what isn't needed. The driver is offered only for your own apps, with what it changes.

**Tested:** `tests/test_without_screen.py`, 23 checks: looking, clicking and typing in the window where it is, never in
front, no fake input, the same answers from both versions. On this PC the missing screen is simulated (the settings name a
screen that doesn't exist). On GitHub's Windows Server 2022 there really is none.

**Not tested yet:** the new guide from start to end on a fresh PC, and the full hands-off run.

**Tests open Mime on the second monitor.** At the user's wish: `tests/__init__.py` names the second real screen, so Mime's
windows and the small test window don't open over the work on the main one. In normal use nothing changes.

**Seen once, not explained:** in one run of `tests/test_watch.py` the check "a program that hangs: the preview's STOP button
still ends it, at once" failed. 22 runs after it passed, and I kept too little of the output to know why.

## Wait until something changes (2026-12-13, for the next version)

**Why:** to see when a page has loaded or a game's level has started, Claude had to take picture after picture. Now it asks
once: the new tool `wait_for_change` answers when there is something to see (15 tools now, Rust version only).

- `until="change"`: the window looks different from **the last picture Claude got**. So a change between its click and the start
  of the wait isn't missed.
- `until="still"`: the window has looked the same for a second (loading or an animation is over).
- `x`, `y`, `width`, `height`: only this part counts, e.g. a status line in a game that always moves.
- It also answers when the window closes or its program opens another window. After 30 seconds (at most 60) it says
  that nothing changed. The answer brings the new picture, so no extra screenshot is needed.
- It only looks. The stop key, the allow list and the block list count during the whole wait.

**What doesn't count as a change:** a blinking text cursor, and the title bar's colours. The first test found the second one:
Windows recolours the title bar whenever you click into or out of a window, and blinks it when a program wants attention. The
title's *text* does count. Apps that draw their own title bar (Office, Chrome, the new Notepad) can still give a
false "changed" when you click into or out of them; watching only a part avoids it.

**Looking twice.** Repeating the test showed two rare false answers: a window caught while half drawn, and an empty title while a
window was closing. So a change must still be there a tenth of a second later. (Windows makes a text box draw itself again for a
picture: after a pause, 137 of 1000 first pictures were half drawn, and 1 of the 5000 right after them. Mime's screenshots
take two equal ones in a row: 0 of 1500 were wrong.)

**Cancelling works now, for all tools.** Pressing Esc in Claude Code ends a wait at once, and calls still in the queue (say, a
click) are no longer done. Before, Mime ignored the cancelling and did them anyway.

**What it costs:** 10 seconds of waiting use 0.16 s of one processor core for a small window, and 0.47 s for one of
2556 x 1419. Mime looks two to five times a second, less often the longer a look takes.

**Tested:** `tests/test_wait.py`, 32 checks: hidden programs, a window of the user's (never in front), Stop, Esc, and closing
Claude Code during a wait. Not tested: real apps such as Word or Chrome.

## Version 1.4.0, before publishing (2026-12-13)

**In it:** install without the driver, `wait_for_change`, and cancelling with Esc.

**The full hands-off run** on the exact release file ([report](test-results/2026-12-13_2057.md)): 625 checks OK, none failed, 32 of 33
test files passed. Notepad's corrected check ran for the first time and passed. Idle: 0 s of CPU in 30 s, 9.9 MB.

**The one that didn't:** `test_frame_focus` stopped before its first check, because Windows didn't let the test's own window
come to the front (the test needs that to start). Run alone right afterwards, on the same code, it passed 3 of 3 times, 9 checks
each. Probably the same happened before 1.3.0.

**A Windows setting looked at on the way:** on the user's PC, the window in front is protected "forever" from others that want to come
forward (normally 200 seconds), which may be why that test sometimes can't start. Mime doesn't set this, but it locks the front
for a few milliseconds before a click, so this was checked: on a fresh GitHub computer the value is 200000 ms before
and after each of seven tests (`tools/front_lock.py`). So it doesn't come from Mime; what set it on this PC is not known.

## Version 1.4.0 published (2026-12-14)

With the user's OK. `mime.exe` is the exact file of the full run; downloaded again from GitHub, it has the same SHA-256. The
new install guide (driver optional) is live on `main`. Still open: the guide from start to end on a fresh PC, waiting in
real apps (Word, Chrome), resizing with a real mouse, Windows 10 itself.

**On the user's PC since 2026-12-14:** checked after the restart. 1.4.0 runs, it is the published file (same SHA-256), the
settings are kept, the setup check says ready. A hidden test program changed 4 seconds after a key press, and one
`wait_for_change` answered with the new picture.

## A history of what Claude did (2026-12-14, for the next version)

**Why:** you could watch Claude live in the preview, but not look up afterwards what it did while you were working.

**Where:** Ctrl+Alt+F10, **Settings**, **History**. One line per action, the newest first: the time, the program, the window's title and
the kind of action. What was refused is red and says why. The user's stop and resume are in it too.

**The user's choice: only until Claude Code closes.** So it is only in memory (at most 300 lines), and nothing is written to disk.

- **Nothing can be forgotten:** every tool call passes one place in the program (`call_tool`), and that is where it is noted.
- **Typed text is never noted.** A single key is only "pressed a key", because Claude could type a password key by key. Shortcuts
  and keys like Enter have names.
- **A gap found while building:** the new Notepad uses the first line of an unsaved note as the window's title, so typed text could
  have come in as a title. Now, once Claude has typed in a window, a title that changes is left out.
- **Claude can't reach it:** no tool for it, and Mime's own windows are closed to Claude, as before.

**Also corrected:** if preparing a window for a click brings it to the front, Mime stops itself. It was remembered as the user's
stop ("You pressed stop", with a Resume button). Now it counts as what it is: a broken rule, without Resume.

**Tests open their windows on the main screen again** (the user's wish). `MIME_TESTS_ON=second` brings them to the second one.

**Tested:** `tests/test_history.py`, 23 checks: every kind of action, a made-up password that must be in no line and in no file, Clear,
new lines while the page is open, and after a restart. Also again: settings 40/40, waiting 32/32, without the virtual
screen 23/23, unit tests 50/50. Idle: 0 s of CPU in 30 s, 9.4 MB. The test of both servers (`test_rust_server`) ran without its
Notepad, Word and Excel windows, so its checks that need them failed; they belong to the hands-off run before the next release.
Not tested: the Notepad title case in the real Notepad, only its rule in a unit test.

**The user's try with a real mouse (2026-12-14):** the real program, with made-up settings and entries. The user reports that
everything worked. The record of the try shows the settings opened by a real click, and the preview choice changed and
saved. It can't see which page is shown, so for the History page and Clear the user's word counts. Mime's windows were in front
for a while, right after the taskbar was: opened from there, they are meant to come forward. Not in the record: Stop and
Resume. The settings were closed one second after the first new action, so a line appearing by itself is shown by the
automatic test, not by this try.

## Is there a newer Mime? (2026-12-14, for the next version)

**Why:** until now you only found out about a new version by looking at GitHub yourself.

**Off until you turn it on:** Settings, **Updates**, "Turn on". Mime otherwise never uses the internet. Then it asks
`github.com/ethereal3373/mime/releases/latest` at most once a day, also with several sessions. GitHub answers with the address of the newest
release, whose last part is the version. If there is a newer one, it is in the settings, in the preview's strip, and Claude tells
you once per session. It downloads and installs nothing.

- **What is sent:** this one question, with the name "mime" as the program. No settings, no cookies. Windows does the
  encryption (WinHTTP), so no new library was needed; `mime.exe` grew by 16 KB.
- **What is kept of the answer:** exactly three numbers. Any other text counts as no answer, so nothing written on a website can
  reach Claude this way.
- **No waiting:** another thread asks and then ends. Without internet Mime tries again after an hour.

**Tested:** `tests/test_updates.py`, 16 checks with a stand-in for GitHub on the PC, which also recorded what Mime sends; and once
the real GitHub. Not tested: the button "What's new" opening a browser, and a real update found this way (that needs a next release).

## Your own shortcut keys (2026-12-14, for the next version)

**Why:** Ctrl+Alt+F10, F11 and F12 were fixed. If another program already used the stop key, Mime did nothing at all, and the only
way out was to close that program.

**How:** Settings, **Shortcut keys**, "Change", then a click on the keys you want. By mouse, because Mime's windows never take the
keyboard. Only keys that are free right now are offered: F1 to F12 with Ctrl+Alt, Ctrl+Shift, or all three. (In `config.json` also F13 to F24,
letters and digits, but no letter with Ctrl+Alt: on many keyboards that is AltGr, which types characters such as @.)

- **There is always a stop key:** Mime takes the new keys from Windows first, and gives the old ones back only when that worked. If
  the settings can't be saved, it goes back to the old ones.
- **Stop key taken by another program:** the settings say so and offer another one. Then Claude can go on at once, without a restart.
- **Preview key taken:** the preview opens by itself at the start, so the settings can always be reached.
- **Every text names the real keys:** what Claude is told, the preview's Stop button, the setup check.

**Found while building:** nothing in Mime needs the keyboard for this, and it still never sees any other key than the three.

**Tested:** `tests/test_shortcuts.py`, 24 checks; no key is really pressed there, Windows is asked who has it. Unit tests 54/54, settings 40/40.
Not tested: pressing the new keys on a real keyboard (on the list for the user).

## A stuck program no longer makes Mime wait for ever (2026-12-14, for the next version)

**Found while testing something else:** to take a picture, Windows asks the program's window to draw itself, and waits for it. If that
program is stuck, Windows waits without end, and so did Mime: the picture never came and every later request waited too. Only ending
the program helped. This part of the code is the same in 1.4.0, so it has the problem too.

**Now** Mime first asks the window for a sign of life, for 2 seconds at most. Without one, Claude is told that the program is
busy or stuck. `wait_for_change` goes on waiting until the program reacts again, so it also works for a game that is loading,
and a program that doesn't react never counts as "still".

**Still possible:** a program that gets stuck in the instant between the question and the picture.

**Tested:** `tests/test_wait.py`, 37 checks: 5 new ones with a program that is busy for 6 seconds and one that is stuck for good. (In the run
before, the test's own window was minimized, so its 5 checks failed; nothing in the code was changed for that.)

## Pictures of OpenGL programs (2026-12-14, for the next version)

**Why:** a program that draws with OpenGL ran on the invisible desktop, but every picture of it was blank, for Claude and in your
preview.

**What I tried first:** one more way to get the picture from Windows, the surface it keeps for each window. It exists, but the
game's picture isn't in it. With the attempts from the first experiments, that makes it clear: the graphics driver doesn't give these
pictures to Windows at all. Going into the running program from outside would work, but that is what viruses do, so Mime doesn't.

**What works:** the program hands its picture over itself. Claude builds these programs, so it can copy a small helper file
into them: one for Godot, one for Python. When the window's picture is blank, Mime asks, and the program answers with what it has
just drawn. Started in any other way, the helper does nothing.

**New concept.** *Environment variable:* a small named text that a program gets when it starts. Only programs started by Mime
get `MIME_PICTURES`, so the helper knows when it has something to do.

- **On the disk:** this is the only case where a window's picture is in a file, for a few milliseconds, in your temporary folder.
  Only pictures of programs Claude started, and it is deleted as soon as it is read. Said in SECURITY.md too.
- **Limits:** Claude must add the helper, so it doesn't help with finished programs whose code it can't change. Unity, C++ and
  others need a few lines of their own; docs/opengl-pictures.md says which.

**Tested:** `tests/test_opengl.py`, 15 checks: the colours in the right places, a click, waiting, the preview, nothing left on the
disk, Godot with OpenGL. By hand also pygame with moderngl: right picture, 0.04 seconds each. Only on this PC's NVIDIA card.

## Mime can be silent (2026-12-14, for the next version)

**Why (the user's wish):** Mime makes a sound at a start when it finds rules it hasn't seen before. My tests start it again and again,
each time with new rules, so it kept sounding while the user was trying to concentrate.

**Now:** Settings, **Sounds**, "Turn off" (`"sounds": false` in `config.json`). It covers every sound Mime makes, also the one for
the stop key. Nothing gets lost: Claude still tells you about new rules, and the preview shows a stop.

**Tested:** one unit test and 2 checks in `tests/test_updates.py`: the button saves it, and it counts at once. Not tested: listening.

## Tests nobody sees or hears (2026-12-14)

**Why (the user's wish):** the tests of the preview and the settings opened those windows on the user's screen again and again.

**Now** `tools/hidden_test.py` runs a test on an invisible desktop, the same thing Mime uses for the programs Claude builds. Every
window the test opens is there too. And no test makes a sound any more, however it is started.

**Checked:** while eight tests ran this way, another program looked at the user's real desktop 5,352 times. It saw
no window of the tests.

**What it can't replace:** from there, a test can't see the user's front window or mouse. So the proof that Mime disturbs neither
still needs a run on the real screen before a release.

## Short recordings (2026-12-14, for the next version)

**Why:** one picture doesn't show whether a jump looks right, or whether something flickers. Claude can't watch a video, but it can read
a sheet of pictures.

**How:** the new tool `record_window` takes 2 to 16 pictures over up to 10 seconds and puts them on one sheet, each with its number and its
time. With `x`, `y`, `width` and `height` it records only that part, so it is bigger on the sheet. In programs Claude started, it can also
press or hold keys meanwhile (`keys`, `keys_seconds`): otherwise Claude couldn't see the jump it asked for. Mime also says after which
picture nothing changed any more.

- **The same rules as for a screenshot:** only allowed windows, checked again for every picture. The stop key ends it at once, without a picture.
- **Nothing on the disk,** and little memory: each picture is made small as soon as it is taken.

**Tested:** `tests/test_record.py`, 21 checks, with a bar that moves with the clock: in each picture it is where it must be. Also a program that
closes or gets stuck meanwhile. By hand: a Godot game drawn with OpenGL, recorded with a key held. Idle: 0 s of CPU in 30 s, 9.6 MB.
Not tested: recording a window of the user's own (the same code takes its screenshots and waits for its changes).

## Still to check before the next release (2026-12-14)

By the user, with a real mouse and keyboard:
1. Choose other shortcut keys in the settings and press them.
2. Settings, Sounds: turn them off, press the stop key, and hear nothing.
3. Settings, Updates, "What's new": it opens the browser (only possible once there is a newer release).
4. Resize Mime's windows with the mouse.

Hands-off, on the real screen:
1. The full run of all tests, with the Notepad, Word and Excel test windows.
2. In it for the first time with the newest code: `test_without_screen`, `test_claude_code`, and the two checks of `test_play` that need fake input from
   another program (they can't work on an invisible desktop; before the sound setting all 39 passed on the real one).
3. `record_window` with a window of the user's own.

## Version 1.5.0: the full test run (2026-12-15)

**What I did.** I built the exact `mime.exe` that will be published and tested that file, in two parts: 14 test files on an invisible desktop, while the
user worked, and 24 on the real screen, hands off.

**Result: 767 of 769 checks passed.** The two that failed don't concern `mime.exe`, which stays as it was:
- *Stop key taken by another program:* the test compares the old Python version with the new one word for word. The new one now also offers to choose
  other keys, as it should. The test knows that now, and the corrected check passes by itself; the whole file wasn't run again.
- *`test_folder_code`:* one check of the old Python version's helper programs, which nobody gets any more. It passed 25 of 25 times afterwards. I don't
  know why it failed once; the test now keeps the error message.

Mouse or keyboard were noticed three times during the hands-off part; I can't tell whether that was the user or a test.
Idle: 0 s of CPU in 30 s, 9.6 MB.

**The virtual screen:** it disturbed the user's mouse, trackpad and pen, because Windows treats it as a third monitor. Since 2026-12-15 it is
disconnected on their PC (no admin rights needed; the driver is still installed). Mime says it is ready without it. It was connected only for
this run, and is off again.

**The user's try of 1.5.0 with a real mouse and keyboard (2026-12-15):** the exact file to be published, with made-up settings. The user
reports that everything worked. The record of the try shows: the settings moved with the mouse, the sounds turned off, then the stop, and
Resume. It shows no change of a shortcut key and no window that got another size, so those two still count as not tried by hand. (The
shortcut keys have 24 automatic checks; there, no key is really pressed.)

**Published as 1.5.0 on 2026-12-15,** after the user's yes. The file was downloaded again from GitHub: it is exactly the tested one.

## From "it works" to professional work (from 2026-12-16)

**Why (the user's wish):** the project was written by an AI in eleven days, and the user wants the typical flaws of such projects gone, not covered up.
I measured Mime against what experienced programmers look for. No new features until the list is done. What I found first:
the test run on GitHub couldn't fail, Rust's standard checkers had never run, the old Python version was still there, and several
safety rules were only tested in that old version.

### Pictures that were cut off, and nobody noticed

**Found while rewriting the tests:** `wait_for_change` said that a window had changed although nothing had, 25 times out of 25. Windows' way
of taking a full picture copies the window *while* its program draws it. More than half of the pictures of a long text were cut off somewhere.
Mime knew the problem, and took pictures until two in a row were the same. But the cut-off ones often come in pairs.

**Now** Mime takes a second, plain copy of the window, which is always complete but blank where DirectX draws. Where both agree, the
picture is proven complete. **Measured again:** 0 wrong out of 12, and 120 pictures in a row were exactly the same. One takes about 23 ms.

**What I learned from it:** the old remedy had been tested, with luck. A test that passes is no proof that the cause was understood.

### Checks, cleaning up, and splitting (2026-12-16)

**Checks that can fail.** GitHub now runs on every push: the standard format, Rust's checker clippy, the Rust tests, and most tests from outside. I proved it with a
deliberate mistake on a branch of its own: both jobs turned red. The old run had hidden two failed tests.

**Removed:** the old Python version (about 3,300 lines), 25 files of experiments, and the tests that only tested them. Every rule
they checked is now tested on `mime.exe` itself, with real windows: for example every kind of window that may never be used. What Mime answers to
many questions is written down in `tests/expected/`, so a change can't slip in.

**One place for each thing.** The settings file was read in five places, each with its own idea of what it means; now only `config.rs` does. Claude's questions become
typed values once (`request.rs`). Both windows share one module, and so do keys and mouse buttons. The longest function had 426 lines in the standard format; now none has
more than 90, and the long ones that are left are mostly tests.

**`unsafe`:** where Rust can't check the code, a comment now says why it is right: 200 of them, and the checks refuse an `unsafe` without one. Reading every place
turned up two that were wrong, though they had never failed: a list of which Rust was only promised the first entry, and pixels passed on without checking how many there are.

### Trying to break it (2026-12-16)

Random input, damaged messages, extreme numbers, windows that close in the middle of an action, and frozen programs. **Four real mistakes:**
- **A frozen program blocked Mime for good.** One click into it, and nothing worked any more until Claude Code was restarted, because Windows waits without limit when a
  window is made active. Now Mime asks for a sign of life first (2 seconds) and says that the program is stuck. The stop key doesn't wait for a stuck program either.
- **A crash inside `wait_for_change`,** if the window became smaller at the wrong moment. (Mime would have answered with an error and gone on.)
- **A double click with the right button** sent a left one as its second click.
- **A faulty program could have handed over an endless picture.** Its size was checked before reading, and it could still grow.

What held: 3,000 damaged messages, 300 calls with extreme values, 36 windows closed in the middle of an action, and 20,000 random command lines that Windows had
to split again exactly as they were meant.

**Not done yet:** the tests on the real screen. `test_notepad` and `test_office` are new and have never run; they need the user's screen.

### The unseen run at the end (2026-12-16)

**On this PC:** 22 test files on an invisible desktop, while the user was away. 20 passed at once, 2 didn't ([report](test-results/2026-12-16_2031.md)); both passed afterwards:
- `test_play_games`: Chrome showed only a white page. The published 1.5.0 did the same, so it was nothing new: **Chrome stops drawing while the screens are off.** With one
  more switch at its start it draws all the same; Claude's instructions name it now.
- `test_launcher`: Windows still held a file whose program had just ended. The test waits for that now.

**On GitHub's Windows Server:** all green, for the first time with checks that can fail.

**The long run:** 2,800 actions without a break, none failed. Memory 3.3 MB before and 4.6 MB after, handles and drawing objects the same. Idle: 0 s of CPU in 30 s.

### What is left

1. ~~The real screen, hands off.~~ **Done on 2026-12-16,** with the user's OK ([report](test-results/2026-12-16_2330.md)): 97 checks, all passed, among them
   `test_notepad` and `test_office` for the first time. `test_frame_focus` didn't start, because it still used a name from before the clean-up; corrected and run by
   itself afterwards, its 9 checks passed too. A new check finds such names on GitHub.
2. **A look at Mime's windows by the user:** done on 2026-12-16. "Everything looks good but one thing", which they will name next time. The record shows both windows
   moved to the second screen and the stop key pressed. It shows no window that got another size, no changed shortcut key and no Resume, so those still count as
   not tried by hand in this version.
   **The one thing (2026-12-17):** "Settings" opened its window out of sight. Fixed, see below.
3. **Outside eyes:** someone experienced in Rust and Windows reads the code; a few people use Mime on other PCs.
4. **The user learns the code,** starting with [ARCHITECTURE.md](ARCHITECTURE.md).

### Settings comes up where you see it (2026-12-17)

**What the user saw:** after pressing "Settings" in the preview, no window came up. It was there, but they had to find it through Mime's button on the taskbar.

**Why:** Mime's windows never take the keyboard, so they are shown "without activating". The settings window was shown that way and never put in front, and Windows
keeps the window of a program in the background behind the program the user works in. And a settings window that was open already, but had been moved to the second
screen, was only put in front there.

**Now:** the window becomes "always on top" for a moment and then an ordinary window again. That brings it in front of the user's program, still without taking the
keyboard, and the next window the user clicks covers it as usual. Pressing "Settings" while it is open shows it again (also if it was minimized), and puts it back in
the middle of the main screen if it isn't all on that screen.

**The test:** `tests/test_settings_in_front.py`. With a test window in front as the user's program, it presses Settings three times: the first time, with the open window
put behind, and with it moved off the main screen. Each time the settings window must be in front of that program, all on the main screen, and the keyboard must stay
with the program. It needs a screen with a window in front, so it runs on GitHub and in the real-screen part, not unseen.

**On GitHub, before the fix** (run 50122534310): the test failed where it should, for the window moved off the main screen: it stayed at -6000, -6000. The check
"in front of your program" passed there even without the fix, because GitHub's run switches off the rule of Windows that keeps a program in the background behind
the active one. So that half can only be shown on a PC that keeps the rule, as the user's does: with the old and the new mime.exe, in the real-screen part.

**On the user's screen, with their OK** ([report](test-results/2026-12-17_1952.md)): the 1.5.0 code 14 of 15, the fix 15 of 15. The one the old code failed: the
settings window moved to the second screen stayed there. It did come up in front of the user's program every time, also when the test made that program a separate
one, as in real use (at first the test's own window stood for it, and a program started by the one in front may come to the front too). So what the user saw was
most likely the window left on the second screen: the record of 2026-12-16 shows they had moved it there. The fix keeps the "in front" part as well, in case another
program or Windows version keeps it behind; GitHub's run checks both.

**The user's own try (2026-12-17, about 20:00),** with the fixed mime.exe and a settings file of its own: "everything worked": Settings in the preview,
the settings window moved to the second screen and brought back by Settings, both windows resized, the stop key and Resume. The settings file afterwards
held no other shortcut key, so a changed key may not have been tried by hand (or was set back to the normal one); `test_shortcuts` checks it on every run.

### 1.5.1 prepared (2026-12-17)

`tools/release.py 1.5.1` on branch `release-1.5.1`: mime.exe SHA-256 `3512a99f...`. A copy is kept, and each run checks that it is still that file.

**The unseen part on that file** ([report](test-results/2026-12-17_1957.md)): 21 of 22 test files, 471 checks OK. `test_actions` stopped at its first picture,
without saying why. Run alone afterwards, it passed three times in a row. The likely cause was my run script: it started the first test without waiting until this
session's own Mime had been paused, and two Mimes at once answer BUSY. The script waits now, and the test says what Mime answered instead of a picture.

**Idle, 1.5.1:** 0.000 s of processor time in 30 s, 1.8 MB of its own memory, 10.2 MB in all; it answered 0.03 s after starting.

**The real-screen part on that file, with the user's OK** ([report](test-results/2026-12-17_2028.md)): 8 of 8 test files, 121 checks, all passed, among them
`test_settings_in_front` 15 of 15. The first start a minute earlier tested nothing: the app had restarted this session's Claude process when its folder
changed, so the run script paused the wrong Mime and every test found another one running. The script now refuses to start while any Mime runs.

**In all, on the exact 1.5.1 file:** 592 checks passed; the one test file that stopped did so because of the run script, and passed three times on its own.

### 1.5.1 is published (2026-12-17)

With the user's yes: `main` moved to the release branch, tag `v1.5.1`, and the [release](https://github.com/ethereal3373/mime/releases/tag/v1.5.1) with the tested
file. My mistake at first: the file went up as `mime-1.5.1.exe`, while the launcher downloads `mime.exe`. About a minute later it was there as `mime.exe` and the
wrong name was gone; in that minute an update could only have failed to download, never run another file (the launcher checks the fingerprint). Downloaded again
from GitHub: SHA-256 `3512a99f...`, the tested file. The user's plugin is updated from 1.5.0 to 1.5.1.
