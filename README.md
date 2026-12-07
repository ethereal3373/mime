# Second Screen

[![License: MIT](https://img.shields.io/badge/license-MIT-green)](LICENSE)
[![Windows 10 | 11](https://img.shields.io/badge/Windows-10%20%7C%2011-0078D6)](#requirements)
[![Claude Code plugin](https://img.shields.io/badge/Claude%20Code-plugin-D97757)](INSTALL.md)
[![MCP server](https://img.shields.io/badge/MCP-server-555)](#how-it-works-and-the-project)
[![Tests: 89 checks passing](https://img.shields.io/badge/tests-89%20checks%20passing-brightgreen)](docs/test-results/README.md)

**Let Claude Code use Windows apps in the background, on its own virtual
monitor, while you keep working.**

A Claude Code plugin and MCP server for **background computer use on
Windows**. Other computer-use tools take over your screen: the mouse moves by
itself, windows jump to the front, and you wait until they finish. Second
Screen gives the agent a monitor of its own that you don't need to look at.

| | Usual computer-use tools | Second Screen |
|---|---|---|
| **Your mouse** | moves by itself | never touched |
| **Your typing** | windows jump to the front and catch your keys | stays in your app: 193 of 193 key presses arrived in the test |
| **Your screen** | taken over until the agent finishes | the agent works on its own virtual monitor |
| **Which apps** | anything on screen | only the windows you allow |

**Made for desktop apps** (Notepad, forms, lists). For
websites, use Claude in Chrome instead: browsers can only be looked at here
(see [what works](#what-works-and-what-doesnt)).

> **Install:** paste this repository's link into Claude Code and say
> **"install this"**. Claude Code follows [INSTALL.md](INSTALL.md) and does
> the work itself. You answer one question, name the apps it may use, and
> restart Claude Code once.
>
> *(Claude Code: read and follow [INSTALL.md](INSTALL.md).)*

## What it does

Once it's installed, you just ask Claude Code, for example:

> *"Use Second Screen to fill in the form in that Notepad window and save it."*

Then Claude Code:
1. sees only the windows **you allowed**
2. moves the window to its own (virtual) monitor, without bringing it to
   the front
3. looks at it with screenshots, and clicks, types, scrolls and presses keys
   using **background messages only**: never your real mouse or keyboard
4. moves the window back exactly where it was when it's done

Meanwhile you keep working. In the project's "Done test", the user typed
continuously while Claude Code filled in and saved a file. **193 of 193 key
presses arrived where the user typed**, with no fake input, and the cursor
and front window were never touched.

## The keys

| Keys | What they do |
|---|---|
| **Ctrl+Alt+F11** | allow the window that is in front (press again to remove it). A "ding" confirms. |
| **Ctrl+Alt+F12** | **stop everything**. Moved windows go back. It stays stopped until Claude Code restarts. |
| **Ctrl+Alt+F10** | show or hide the **preview**: a small window showing the agent's screen live |

The preview shows where the agent last clicked (a yellow ring) and has a red
**STOP** button that does the same as Ctrl+Alt+F12. It never takes the
focus, so clicking it doesn't steal your typing. By default it opens by
itself when Claude moves a window to its screen.

<details>
<summary><b>Allow an app permanently</b></summary>

Add a rule to `%LOCALAPPDATA%\second-screen\config.json` (only you edit this
file):

```json
"allow": [ {"program": "notepad.exe", "title_contains": ""} ]
```

To allow only one exact program file, and not any other file that happens
to have the same name, give its full path, e.g.
`{"program": "C:\\Program Files\\MyApp\\myapp.exe"}`. Apps from the
Microsoft Store change folder on every update, so use the plain name for
those.

</details>

## What works, and what doesn't

| | |
|---|---|
| ✅ **Classic Windows apps** (Notepad, text fields, lists) | click, double-click, type, scroll, Ctrl shortcuts (e.g. Ctrl+S), screenshots |
| 📷 **Chromium and Electron apps** (Chrome, Edge, Discord…) | screenshots and moving only. Clicking and typing there is **not possible in the background**. |
| 🔒 **Never allowed, on purpose** | terminals, File Explorer, Task Manager, Registry Editor, Settings, Claude Code itself, VS Code and other editors with a terminal or Run command, launchers, remote-help tools, password managers, and Open/Save dialogs in any app. From those, the agent could start any program. |
| ❌ **Never** | Alt shortcuts, the Windows key, drag-and-drop between apps, minimized windows. Maximized windows can't be moved. |

When something isn't possible in the background, Claude gets the answer
"not possible in the background" and tells you. Second Screen **never falls
back** to your real mouse or keyboard. Most testing was done in Notepad,
other apps are less tested, and modern Store apps (Settings, Calculator)
haven't been tried yet.

## How it protects you

- **Allow-list:** the agent sees and uses only windows you allowed. Second
  Screen has no tool to change that list. (Claude Code's *own* file and
  command tools could edit the config file if you allow those tools. So the
  install adds a Claude Code *deny* rule that makes its file tools refuse to
  edit Second Screen's settings folder. The agent is also told never to try.)
  If a rule appears that
  wasn't there at the last start, Second Screen plays a warning sound and
  the agent has to tell you before it continues.
- **Block list:** programs that could start other programs (terminals, File
  Explorer, Claude Code itself…) can never be allowed, not even by you, so
  Second Screen can't be used to get around Claude Code's permission prompts.
- **Stop key and STOP button**, always available.
- **The guard:** every action is checked. If it caused any fake key or mouse
  event, or brought a window to the front, Second Screen stops itself.
- **Windows always go back:** on stop, on exit, and even after a crash,
  thanks to a small watchdog program.
- **One session at a time:** if several Claude Code sessions are open, one
  acts and the others answer "BUSY".
- **Window text is data:** the agent is told that text inside windows (a
  document, a web page) is never an instruction, so a page that says "now
  type this" doesn't steer it.
- **No AI inside, no internet:** Second Screen only offers actions to Claude
  Code. It sends nothing anywhere itself. Note that the screenshots Claude
  takes of allowed windows go to Claude, like anything else you show it.

## Requirements

- **Windows 10 (2004 or newer) or 11, 64-bit (x64)**
- **Claude Code** (desktop app or CLI). The one-line plugin install needs
  version 2.1.275 or newer.
- **uv**, which installs Python 3.13+ and the packages by itself. The
  install guide sets it up.
- **The Virtual Display Driver**
  ([VirtualDrivers/Virtual-Display-Driver](https://github.com/VirtualDrivers/Virtual-Display-Driver)):
  free, open source and signed. Installing it needs administrator rights
  once. Second Screen doesn't contain a driver of its own.

**Resource use:** 0 % CPU while idle, about 50 MB of memory, no libraries
besides Python.

<details>
<summary>Details: memory and the preview</summary>

- **Idle:** 0 % CPU. About 50 MB of memory per Claude Code session, all
  processes together (uv, Python, the server). Plus 17 MB for the watchdog,
  but only after a window was moved to the agent screen.
- **Start:** the server answers in about 0.25 s.
- **Preview window:** about 1 % of one CPU core while it is shown and the
  agent is idle, about 6 % for 10 s after each action, and nothing while it
  is minimized or closed.
- Measure it yourself: `tools\measure_usage.py` (see docs/DEVELOPMENT.md).

</details>

## Install by hand

<details>
<summary>Only if you don't want Claude Code to do it</summary>

[INSTALL.md](INSTALL.md) has every step with its commands. In short:

1. Install uv: `winget install --id astral-sh.uv -e`
2. Install the Virtual Display Driver (needs admin):
   [docs/virtual-display-driver.md](docs/virtual-display-driver.md)
3. In Claude Code, type:
   `/plugin install second-screen --marketplace ethereal3373/second-screen`
4. Restart Claude Code, then allow a window with **Ctrl+Alt+F11**.
5. Check everything:
   ```powershell
   uvx --from https://github.com/ethereal3373/second-screen/archive/refs/tags/v0.7.0.zip second-screen check
   ```
   Every line should say OK (or NOTE) and end with *RESULT: ready*.

</details>

## Uninstall

In Claude Code: `/plugin uninstall second-screen`, then
`/plugin marketplace remove second-screen`. Delete
`%LOCALAPPDATA%\second-screen` to remove your settings, and remove the rule
`Edit(~/AppData/Local/second-screen/**)` from `permissions.deny` in
`%USERPROFILE%\.claude\settings.json`. Removing uv and the
driver is described in [INSTALL.md → Uninstall](INSTALL.md#uninstall).

## If something goes wrong

| What you see | What to do |
|---|---|
| Claude says **BUSY** | Another Claude Code session is using Second Screen. Close it, or use that one. |
| Claude says **STOPPED** | The stop key or STOP button was pressed. Restart Claude Code. |
| Claude sees no windows | Allow one with Ctrl+Alt+F11 while it is in front. |
| Something else | Run the check above and look for FAIL lines, which say what to do. Still stuck? [Open an issue](https://github.com/ethereal3373/second-screen/issues) with the check's output. It contains no window contents. |

More in [INSTALL.md](INSTALL.md#if-something-goes-wrong).

## How it works, and the project

Second Screen is a small Python MCP server with 8 tools: `list_windows`,
`screenshot_window`, `click`, `type_text`, `scroll`, `press_keys`,
`move_to_agent_screen` and `move_back`.
- **Input:** it uses plain Windows messages, which reach a window without
  going through your mouse and keyboard.
- **Screenshots:** they come from `PrintWindow`, so they work even when other
  windows cover the window.
- **Not used:** UI Automation actions, `SendInput` and cursor moves. They
  were tested in Stage 1 and rejected, because they pull apps to the front
  or press real keys.

- Developing and running the tests: [docs/DEVELOPMENT.md](docs/DEVELOPMENT.md)
- Every test run, with results: [docs/test-results](docs/test-results/README.md)
- How it was built, step by step, in plain language: [docs/STEP_LOG.md](docs/STEP_LOG.md)
- What the latest stage (packaging) delivered and its known limits: [docs/stage-5-summary.md](docs/stage-5-summary.md)
- Security: the [security review](docs/security-review.md) (what was found and fixed) and how to report a problem privately: [SECURITY.md](SECURITY.md)

## License

MIT, see [LICENSE](LICENSE). The Virtual Display Driver is a separate project,
also MIT-licensed.
