<p align="center">
  <img src="docs/assets/banner.svg" width="100%" alt="mime: Claude uses your Windows apps in the background, on a screen of its own, while you keep working.">
</p>

<p align="center">
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-MIT-green" alt="License: MIT"></a>
  <a href="#requirements"><img src="https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6" alt="Windows 10 | 11"></a>
  <a href="INSTALL.md"><img src="https://img.shields.io/badge/Claude%20Code-plugin-D97757" alt="Claude Code plugin"></a>
  <a href="#how-it-works"><img src="https://img.shields.io/badge/MCP-server-555" alt="MCP server"></a>
  <a href="https://github.com/ethereal3373/mime/actions/workflows/checks.yml"><img src="https://github.com/ethereal3373/mime/actions/workflows/checks.yml/badge.svg" alt="Checks on GitHub"></a>
</p>

<p align="center">
  <a href="#install">Install</a> ·
  <a href="#what-it-does">What it does</a> ·
  <a href="#how-it-protects-you">Safety</a> ·
  <a href="#what-works-and-what-doesnt">What works</a> ·
  <a href="#if-something-goes-wrong">Help</a>
</p>

Other computer-use tools take over your screen: the mouse moves by itself,
windows jump to the front, and you wait until they finish. Mime lets
Claude Code work in your desktop apps in the background, if you like on a virtual
screen of its own, while you keep using your PC.

| | Usual computer-use tools | Mime |
|---|---|---|
| **Your mouse** | Moves by itself | Never touched |
| **Your typing** | Windows jump to the front and catch your keys | Stays in your app: 193 of 193 key presses arrived in the test |
| **Your screen** | Taken over until the agent finishes | Nothing jumps to the front. With the optional virtual screen, the agent's windows aren't on yours at all |
| **Which apps** | Anything on screen | Only the windows you allow |

And when Claude Code **builds a game or app for you**, it tests it on an invisible
desktop: the window never opens on your screen (see
[Games and apps Claude builds](#games-and-apps-claude-builds)).

It is made for desktop apps, such as Notepad, forms and lists. For websites,
use Claude in Chrome instead: here, browsers can only be looked at (see
[What works, and what doesn't](#what-works-and-what-doesnt)).

## Install

> **One sentence is enough:** paste this repository's link into Claude Code
> and say "install this". Claude Code follows [INSTALL.md](INSTALL.md) and
> does the work itself. You say what you want to use it for, name your apps or project
> folder, and restart Claude Code once. No administrator rights needed.
>
> Claude Code: read and follow [INSTALL.md](INSTALL.md).

## What it does

Once it's installed, you ask Claude Code something like:

> "Use Mime to fill in the form in that Notepad window and save it."

Then Claude Code:

1. Sees only the windows you allowed.
2. Moves the window to its own virtual screen, without bringing it to the
   front. (Without that optional screen, it works in the window where it is.)
3. Looks at it with screenshots, or waits until something in it changes. Then it
   clicks, types, scrolls and presses keys with background messages only, never
   with your real mouse or keyboard.
4. Moves the window back exactly where it was when it's done, if it moved it.

Meanwhile, you keep working. In the project's "Done test", the user typed
nonstop while Claude Code filled in and saved a file: all 193 key presses
arrived where the user typed, there was no fake input, and the cursor and
the front window were never touched.

## Games and apps Claude builds

When Claude Code writes a game, it has to start it to see whether it works. Normally
that window pops up over your work and takes your keyboard, again and again. With
Mime it doesn't:

- **The program runs on an invisible desktop.** Its windows, pop-ups included, never
  appear on your screens, and it can't take the front.
- **You don't get in each other's way.** Your mouse and keyboard don't reach the
  program, and it can't move or lock your mouse.
- **Claude sees movement too:** a short recording, as one sheet of small pictures with
  their times, shows whether a jump or an animation looks right.
- **Claude sees and plays it:** pictures, clicks, typing, holding keys ("w" for two
  seconds), moving and dragging the mouse, all inside that program only.
- **You can watch** with Ctrl+Alt+F10. The button **Open on my screen** starts a
  copy for you to play.
- **Claude does this by itself.** It is told at the start of each session, and a
  check stops terminal commands that would open such a window on your screen.

**You choose where this is allowed.** In [Mime's settings](#settings), add your
project folders and the engines they need, such as `Godot.exe` or `python.exe`.

<details>
<summary>What works, and what doesn't</summary>

- **Tested with** Godot (Vulkan, Direct3D 12 and OpenGL), pygame, Tkinter and Chrome.
- **Programs that draw with OpenGL** can't be photographed by Windows. Claude uses Vulkan or
  Direct3D instead, or adds a small helper file to the program that hands its pictures to
  Mime ([how](docs/opengl-pictures.md)). Ready for Godot and Python.
- **Looking around with a locked mouse**, as in first-person games, needs a test
  switch in the game that leaves the mouse free.
- **You hear the sound**, unless Claude starts the game muted, as it is told to.
- **The clipboard is shared** with you.
- **A program built on Chrome** (Electron apps too) runs with a weaker protection. The
  settings window recognises it and says so before you allow it.
- **The check before commands** is a reminder, not a wall. It only looks at commands
  in your project folders, and a script that starts another script can slip through.
- **Everything ends** when Claude Code closes or you press the stop key. Only the
  copy you opened yourself stays.

</details>

## The keys

| Keys | What they do |
|---|---|
| **Ctrl+Alt+F11** | Allows the window that is in front until Claude Code closes, or removes it again. A "ding" confirms. |
| **Ctrl+Alt+F12** | Stops everything and puts moved windows back. It stays stopped until you press **Resume** in the [settings](#settings). |
| **Ctrl+Alt+F10** | Shows or hides the preview, a small window where you can watch Claude live (its virtual screen, or the program it runs hidden). |

**Other keys?** In the [settings](#settings), under **Shortcut keys**: click **Change**, then
the keys you want. They count at once. If another program already uses Mime's stop key, Mime
does nothing until you choose another one there.

The preview opens by itself when Claude moves a window to its screen:

- **Yellow ring:** shows where the agent last acted.
- **STOP button:** does the same as Ctrl+Alt+F12.
- **Settings button:** opens [Mime's settings](#settings).
- **No focus stealing:** the preview never takes the focus, so clicking it
  doesn't interrupt your typing.

## Settings

Press **Ctrl+Alt+F10** for the preview, then **Settings**. There you can:

- **Allow an app:** pick one of your open windows. Choose "Only this title" or "All its
  windows".
- **Add a project folder**, and the programs your projects need.
- **Remove** anything again.
- **Resume** after you pressed stop.
- Choose when the preview opens, and **your own [shortcut keys](#the-keys)**.
- **See what Claude did:** the button [History](#history).

Every change counts at once, without a restart. **Only your own mouse works in this
window:** it ignores clicks made by programs, and Claude has no tool to open or use it.

<details>
<summary>Good to know</summary>

- **If Mime stopped itself**, because an action broke one of its rules, there is no
  Resume. Restart Claude Code.
- **On-screen keyboards and some assistive tools** make clicks that Windows doesn't count
  as a real mouse. Use the settings file instead.
- **Microsoft Store apps** aren't offered: many of them share one helper program.

</details>

### Sounds

Mime makes a short sound when you stop or allow something with the keys, and when it
starts with rules it hasn't seen before. **Settings → Sounds → Turn off** makes it silent.

### Updates

**Settings → Updates** is off. Turn it on, and Mime asks GitHub once a day whether there is
a newer version. You see it in the settings and in the preview, and Claude tells you once.

- **It installs nothing.** To update, ask Claude: *"Update the Mime plugin"*, then restart
  Claude Code.
- **It sends nothing about you:** only the question for the newest version. GitHub sees your
  internet address, as with every web page.

### History

**Settings → History** lists what Claude did with Mime, the newest first: when, in which
program and window, and what (looked at it, 3 clicks, typed text, pressed Ctrl+S, started a
program...). What was refused is red and says why, and your own stops are there too.

- **What Claude typed is never in it**, and no pictures. A single key is only "pressed a key".
- **Only in memory:** it is gone when you close Claude Code, and nothing is written to disk.
- **Only for you:** Claude has no tool to read, change or clear it. You can, with **Clear**.

<details>
<summary>Good to know</summary>

- It keeps the last 300 lines. The same action again within 5 minutes is added to its line.
- Window titles are shown. If a title changes after Claude typed in the window, it is left
  out, because some apps use the text itself as the title (an unsaved note in Notepad).
- Each Claude Code session has its own history.

</details>

### Where the settings are

The window writes a file, which you can also edit by hand. Ask Claude *"open Mime's
settings file for me"*: it knows the right one, and you make the changes. Restart Claude
Code afterwards.

| You use | The file |
|---|---|
| **The Claude desktop app** | `%LOCALAPPDATA%\Packages\Claude_pzs8sxrjxfjjc\LocalCache\Local\mime\config.json` |
| **Claude Code in a terminal** | `%LOCALAPPDATA%\mime\config.json` |

Windows gives the desktop app a private copy of such folders. So a file you see in
`%LOCALAPPDATA%\mime` may not be the one Mime reads.
[config.example.json](config.example.json) shows every setting.

## What works, and what doesn't

| Kind of app | What the agent can do |
|---|---|
| ✅ **Classic Windows apps** (Notepad, text fields, lists) | Click, double-click, type, scroll, Ctrl shortcuts such as Ctrl+S, and screenshots |
| ✅ **Word and Excel** | Click, scroll, ribbon buttons, screenshots and typing (in Word, Word types the text itself, see below). Ctrl shortcuts don't work: Claude clicks the Save or Undo button instead |
| 📷 **Chromium and Electron apps** (Chrome, Edge, Discord…) | Screenshots and moving only: clicking and typing aren't possible in the background |
| 🔒 **Programs that could start other programs** | Nothing, on purpose: terminals, File Explorer, Task Manager, Registry Editor, Settings, Claude Code itself, editors with a terminal or Run command, launchers, remote-help tools, password managers, Open/Save dialogs in any app, and Office's macro editor, classic dialogs (Macros, Font, Find and Replace…), Options and sign-in windows |
| 🎮 **Games and apps Claude builds** | See, click, type, hold keys, move and drag the mouse, on an [invisible desktop](#games-and-apps-claude-builds) |
| ❌ **Never possible** | Alt shortcuts, the Windows key, drag-and-drop between apps, minimized windows, and clicking links in Excel |

- **No fallback:** when something isn't possible in the background, Claude
  gets the answer "not possible in the background" and tells you. Mime
   never falls back to your real mouse or keyboard.
- **Tested apps:** most testing was done in Notepad, Word and Excel. Other
  apps are less tested, and modern Store apps (Settings, Calculator)
  haven't been tried yet.
- **Typing in Word:** a Word window in the background ignores every key
  sent to it. So Mime asks Word itself to type the text where its cursor
  is, through Office's automation interface. Mime reaches it only through
  the window you allowed, so it can only touch that document. Besides
  typing, it only asks two things: whether the spot Claude is about to click
  holds a link, and whether Word still needs Ctrl+click to open links. No
  macros, no files.
- **Links in Office:** clicking a link in Excel opens it, and Office's
  security warning jumps to the front. So Mime never clicks a cell with a
  link. In Word a plain click only moves the cursor (opening a link needs
  Ctrl+click), so clicks there are fine, unless you changed that setting.
- **Maximized windows** move to Claude's screen and back while staying
  maximized. Minimized windows can't be moved.

## How it protects you

- **Allow-list:** the agent sees and uses only the windows you allowed, and
  Mime has no tool to change that list. Claude Code's own file
  tools could edit the config file, so the install adds Claude Code deny
  rules that block them, and the agent is told never to try.
- **Only your project folders:** Mime starts programs only in folders you listed, and
  programs from elsewhere only if you listed those too. Never terminals, and never
  with more rights than you have.
- **New-rule warning:** if a rule appears that wasn't there at the last
  start, Mime plays a warning sound, and the agent has to tell you
  before it continues.
- **Block list:** programs that could start other programs can never be
  allowed, not even by you. So Mime can't be used to get around
  Claude Code's permission prompts.
- **Stop key and STOP button:** always available. Only you can resume, and a stop stays
  even if Mime itself is ended and started again.
- **Only real clicks change the settings:** clicks that programs send to Mime's settings
  window are ignored.
- **The guard:** every action is checked. If it caused any fake key or
  mouse event, or brought a window to the front, Mime stops
  itself.
- **Windows you left stay in the background:** when you switch to another
  program, its windows forget which of them was "active", and a click into
  one would make it activate itself and come to the front. Mime marks the
  window active first, on the program's behalf, which Windows allows
  without bringing it forward (since v0.9.1), and locks the front for
  those milliseconds, so not even a program started by the app in front
  (Claude's own app starts Claude Code, which starts Mime) can take it
  (since v0.9.2).
- **Windows always go back:** on stop, on exit, and even after a crash,
  thanks to a small watchdog program.
- **One session at a time:** if several Claude Code sessions are open, one
  acts and the others answer "BUSY".
- **Window text is data:** the agent is told that text inside windows, such
  as a document or a web page, is never an instruction. A page that says
  "now type this" doesn't steer it.
- **No AI inside, no internet by default:** Mime only offers actions to Claude
  Code and sends nothing anywhere itself. (If you turn on [Updates](#updates), it asks
  GitHub once a day for the newest version number.) The screenshots Claude takes of
  allowed windows go to Claude, like anything else you show it.

## Requirements

- **Windows:** 10 (version 2004 or newer) or 11, 64-bit (x64).
- **Claude Code:** the desktop app or the CLI. The one-line plugin install
  needs version 2.1.275 or newer.
- **Nothing else to install:** Mime is one program, `mime.exe` (about
  1 MB), attached to each [release](https://github.com/ethereal3373/mime/releases).
  The plugin downloads it once and checks its SHA-256 fingerprint before
  every start, so a changed file never runs.
- **Optional, a screen of its own for Claude:** the
  [Virtual Display Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver),
  free, open source and signed. Installing it needs administrator rights
  once. You only need it if Claude works in your own apps and you don't want to see
  their windows meanwhile. Games and apps Claude builds never need it. Mime doesn't
  contain a driver of its own.
- **Resource use:** 0 % CPU while idle, and about 19 MB of memory.

<details>
<summary>Details: memory and the preview</summary>

- **Idle:** 0 % CPU and about 19 MB of memory per Claude Code session:
  `mime.exe` about 10 MB, and the small `cmd.exe`
  that started it and checked its fingerprint, about 9 MB. The watchdog
  adds about 7 MB, but only after a window was moved to the agent screen.
- **Start:** the server answers in about 0.1 s.
- **Preview window:** about 1 % of one CPU core while it is shown and the
  agent is idle, about 6 % for 10 s after each action, and nothing while it
  is minimized or closed.
- **Measure it yourself:** run `tools\measure.py` (see
  [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)).

</details>

## Install by hand

<details>
<summary>Only if you don't want Claude Code to do it</summary>

[INSTALL.md](INSTALL.md) has every step with its commands. In short:

1. In Claude Code, type
   `/plugin install mime --marketplace ethereal3373/mime`.
2. Restart Claude Code, then allow a window with Ctrl+Alt+F11.
3. Only if you want a virtual screen for Claude: install the Virtual Display Driver,
   which needs administrator rights, see
   [docs/virtual-display-driver.md](docs/virtual-display-driver.md).
4. Check everything. Every line should say OK (or NOTE) and end with
   "RESULT: ready". (The plugin downloaded `mime.exe` at its first start.) In the
   desktop app, ask Claude to run it: only the app finds its private copy there.
   ```powershell
   & (Get-ChildItem "$env:LOCALAPPDATA\mime\bin\mime-*.exe" | Select-Object -First 1).FullName check
   ```

</details>

## Uninstall

1. In Claude Code, type `/plugin uninstall mime`, then
   `/plugin marketplace remove mime`.
2. Restart Claude Code, then delete the `mime` folder your
   [settings](#where-the-settings-are) are in: your settings and the downloaded
   `mime.exe`.
3. Remove the rules `Edit(~/AppData/Local/mime/**)` and
   `Edit(~/AppData/Local/Packages/Claude_*/LocalCache/Local/mime/**)` from
   `permissions.deny` in `%USERPROFILE%\.claude\settings.json`.
4. If you installed the driver, to remove it too, see
   [INSTALL.md → Uninstall](INSTALL.md#uninstall).

## If something goes wrong

| What you see | What to do |
|---|---|
| **Claude says "BUSY"** | Another Claude Code session is using Mime: close it, or use that one |
| **Claude says "STOPPED"** | You pressed the stop key or the STOP button. To go on: Ctrl+Alt+F10 → **Settings** → **Resume**. If there is no Resume button, the window says why |
| **Claude sees no windows** | Allow one with Ctrl+Alt+F11 while it is in front, or for good in the [settings](#settings) |
| **Something else** | Run the check above and look for FAIL lines, which say what to do. Still stuck? [Open an issue](https://github.com/ethereal3373/mime/issues) with the check's output, which contains no window contents |

More help is in [INSTALL.md](INSTALL.md#if-something-goes-wrong).

## How it works

Mime is a small MCP server, written in Rust, with 16 tools: `list_windows`,
`screenshot_window`, `click`, `type_text`, `scroll`, `press_keys`, `wait_for_change`,
`record_window`, `move_to_agent_screen` and `move_back`, and for programs Claude builds
`start_program`, `list_programs`, `stop_program`, `hold_keys`, `move_mouse` and
`drag`.

- **Input:** plain Windows messages, which reach a window without going
  through your mouse and keyboard.
- **Screenshots:** `PrintWindow`, so they work even when other windows cover
  the window.
- **Programs Claude builds:** they run on a second Windows desktop that is never
  shown, in a group that ends together with Mime.
- **The check before commands:** a Claude Code hook ([hooks/hooks.json](hooks/hooks.json)).
  The running Mime answers it in about a millisecond.
- **Not used:** UI Automation actions, `SendInput` and cursor moves. They
  were tested in Stage 1 and rejected, because they pull apps to the front
  or press real keys.

## The project

- **The name:** a mime acts things out without making a sound. Mime acts in
  your apps without touching your mouse or keyboard. Until v0.8.0 it was
  called Second Screen; the install guide upgrades an old installation.
- **Developing and running the tests:** [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md).
- **Every test run, with results:** [docs/test-results](docs/test-results/README.md).
- **How it was built, step by step, in plain language:** [docs/STEP_LOG.md](docs/STEP_LOG.md).
- **How it works inside, and why:** [docs/ARCHITECTURE.md](docs/ARCHITECTURE.md).
- **Security:** the [security review](docs/security-review.md) (what was
  found and fixed), and how to report a problem privately in
  [SECURITY.md](SECURITY.md).

## License

MIT, see [LICENSE](LICENSE). The Virtual Display Driver is a separate
project, also MIT-licensed.
