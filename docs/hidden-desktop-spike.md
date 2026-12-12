# Spike: programs Claude builds, on an invisible desktop

The goal: when Claude Code builds a game or an app, its window must not open on
your screens, Claude must be able to see and use it, and your mouse and
keyboard must have no effect on it.

The idea: Windows can hold a second "desktop" that is never shown
(`CreateDesktop`). A program started there has its windows there. This page is
step 1 of 6: trying to break the idea before building anything. No Mime code
was changed. The scripts are in `spike/hidden_desktop/`.

**State: part 1 done (the tests you can work through). Part 2, hands-off, has
not been run:** games that lock the mouse, and fullscreen games that may change
the screen's resolution (`disturb_test.py`, about a minute).

## Does your input reach it, and can it take the front?

A pretend game (`probe.py`) tried every usual way of reading input. One copy ran
on the invisible desktop, one on the normal desktop as a control, at the same
time, while the PC was used normally. It only counts input; it never records
which key or where. Two runs, 50 seconds and 7 minutes, added up:

| Way of reading input | Normal desktop | Invisible desktop |
|---|---|---|
| Key presses, by asking Windows (`GetAsyncKeyState`) | 182 | **0** |
| Mouse buttons, by asking Windows | 83 | **0** |
| Mouse moves seen | 11,720 | **0** (the mouse's place can't even be read) |
| Raw input, mouse and keyboard | 13,277 | **0** |
| Keyboard hook | 532 | **0** |
| Mouse hook (first run only) | 4,070 | **0** |

The invisible copy also tried to take the front every 1.5 seconds. No Python
program ever came to the front (the 27 changes seen were all other programs).
In the very first trial, before these scripts, one front change was counted
without its program's name; four repeats had none.

## Which programs work there?

| Program | Runs | Pictures | A held key | A click |
|---|---|---|---|---|
| Godot 4.7, 3D, Vulkan or Direct3D 12 | 144 fps | yes | yes | yes |
| Godot 4.7, OpenGL | 144 fps | **blank** | yes | yes |
| Python (Tkinter) | yes | yes | yes | yes, with the key-table trick |
| C# (Windows Forms), reading messages | yes | yes | yes | yes |
| C#, asking `GetAsyncKeyState` | yes | yes | **no** | not tried |
| Chrome with a WebGL page | yes, without the extra limits | yes | yes | yes |

- **The key-table trick** is what Mime already does for Ctrl shortcuts: for a
  moment, only that program is told the key or button is down.
- **Programs started by programs** (through `cmd`), and their pop-ups, open on
  the invisible desktop too. Pop-ups can be seen and closed.
- **Closing works:** everything runs in a Windows job object. Closing it ended
  every program in it, every time (0 left).

## What doesn't work

1. **OpenGL games: blank pictures.** `PrintWindow` (all its modes), copying the
   window's pixels, a resize, a minimise and restore, and the "layered window"
   trick all failed. Windows Graphics Capture can't see windows on an invisible
   desktop at all ("invalid parameter"). Ways around it: start the game with
   Vulkan or Direct3D (Godot has a switch), let the game save its own pictures,
   or use the agent screen for it.
2. **Games that only ask `GetAsyncKeyState`** can't be given a key, because only
   real input changes that, and Mime never uses real input.
3. **Chrome doesn't start in a job with the extra limits** (no resolution
   change, no desktop switch), because of its own sandbox. It works in a plain
   job. Programs built on Chrome (Electron) probably need the same; not tried.

## Not tested

- Part 2: locking the mouse, and fullscreen.
- Unity, Unreal, pygame: not installed here. Direct3D 11 games.
- Controllers and sound. From how Windows works, I expect neither to be kept
  apart by a desktop: a controller would also steer the invisible game, and its
  sound would be heard. The same goes for the clipboard, which all desktops
  share.
- A program that asks an already open one to do the work, for example opening a
  web page: it would probably appear in your own browser, on your screen.

## Run it again

```powershell
.venv\Scripts\python.exe spike\hidden_desktop\input_test.py 50
.venv\Scripts\python.exe spike\hidden_desktop\programs_test.py
.venv\Scripts\python.exe spike\hidden_desktop\godot_test.py <path to Godot.exe>
```

`disturb_test.py` is hands-off only.
