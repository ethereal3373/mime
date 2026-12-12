# Spike: programs Claude builds, on an invisible desktop

The goal: when Claude Code builds a game or an app, its window must not open on
your screens, Claude must be able to see and use it, and your mouse and
keyboard must have no effect on it.

The idea: Windows can hold a second "desktop" that is never shown
(`CreateDesktop`). A program started there has its windows there. This page is
step 1 of 6: trying to break the idea before building anything. No Mime code
was changed. The scripts are in `spike/hidden_desktop/`.

**State: the idea holds, with one gap to close.** A hidden game can lock your
mouse (part 2 below). That can be prevented for the program Mime starts, but not
yet for every program that one starts.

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

## Part 2, hands-off: can a hidden game disturb you?

`disturb_test.py` watched the mouse's place, the mouse lock, the window in front
and the screen size every 2 ms, while nobody touched the PC:

| What the hidden program did | Effect on your desktop |
|---|---|
| Lock the mouse in a box (`ClipCursor`) | **it worked: the mouse was pulled into the box and held** |
| Move the mouse (`SetCursorPos`) | refused |
| Change the screen resolution | refused, even without the job's limits |
| Take the front | no |
| Godot, fullscreen | nothing changed |
| Godot, locking the mouse | **the mouse was locked** |

A lock can also outlast the program: one was still on after its program had
ended. That rules out starting games there without protection.

### Preventing the lock

`ClipCursor` needs the right to change the "window station", which all desktops
share. A program can be started with a handle to it that lacks this right.
Windows then refuses the lock ("access denied"), and Godot simply carries on:
it ran at 144 fps, could be photographed, and the mouse stayed free.

`cage_test.py` (safe while you work) shows what is covered:

| The program trying to lock the mouse was started by | Lock |
|---|---|
| Mime | refused |
| `cmd` | refused |
| a program that shares its handles | refused |
| **a program that doesn't (Python's `subprocess`, as it normally works)** | **works** |

### Closing the gap: what was tried

- **A window station of its own:** the lock is refused for every program, and
  keys and clicks work, but pictures are blank, so Claude couldn't see the game.
- **Starting the game without the "sign-in session" badge**, which is what gives
  programs this right: everything it starts would lack it too. But Windows ends
  such programs at startup (0xC0000142), because the shared window station gives
  the bare user account almost no rights. It might work if Mime added a limited
  permission for your account to that window station, until you sign out. **Not
  tried: it changes Windows' own permissions, so it needs your OK.**
- **A guard:** check the lock every few milliseconds while a game runs, and
  release it. Simple, but the mouse can still jump once, and it must not release
  the lock of a game you are playing yourself.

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
3. **Mouse look in games that lock the mouse.** Once Godot had locked the mouse,
   none of 20 mouse moves sent to it arrived (all 20 did without the lock): it
   then listens only to raw input. Such a game needs a test switch that leaves
   the mouse unlocked. Claude can add one to a game it is building.
4. **Chrome doesn't start in a job with the extra limits** (no resolution
   change, no desktop switch), because of its own sandbox. It works in a plain
   job. Programs built on Chrome (Electron) probably need the same; not tried.

## Not tested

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
.venv\Scripts\python.exe spike\hidden_desktop\cage_test.py
```

`disturb_test.py` is hands-off only. It changed after its run: it now also tries the
protected start, and that version hasn't been run.
