# Security

Mime lets an AI agent use windows on your PC, so security problems
matter. Thank you for reporting them.

## Reporting a problem

**Please don't open a public issue for a security problem.** Use GitHub's
private report instead: the repository's **Security** tab → **Report a
vulnerability**. Only the maintainer sees it.

Please include:
- what an attacker could do, and what they need for it (for example "a
  folder opened in Claude Code" or "text shown in an allowed window")
- the steps to reproduce it
- the output of `mime check` if it helps. It contains no window
  contents.

Don't include screenshots of your desktop or any personal data.

You'll get an answer as soon as possible. Fixes are published together with
a note in [docs/security-review.md](docs/security-review.md), once the
problem is closed.

## What Mime protects against, and what not

Mime is built so that an agent can use **only the windows you
allowed**, **only in the background**, and **never the programs that could
start other programs** (terminals, File Explorer, Claude Code itself,
password managers…). It refuses to work as administrator, and it has no network connections of its
own, unless the user turns on "Updates" in the settings (off by default): then it asks
`github.com` once a day for the address of the newest release. It sends nothing else, keeps
only three numbers of the answer, and never downloads or installs anything.

**The settings window:** only the user can allow more or resume after a stop. The window's
buttons ignore clicks that programs send, the agent has no tool for it, and a folder or
program chosen in Windows' dialog only counts after a real click on "Allow". A stop is
remembered as long as that Claude Code runs, so ending Mime doesn't undo it.

**Programs the agent builds:** Mime can start programs on an invisible desktop, but
only in project folders you listed, and programs from elsewhere only if you listed
them. Terminals and the like are never started, not even if listed. Such a program
runs with your rights and can read and write your files, like any program you start:
**the invisible desktop keeps it out of your way, it is not a sandbox.** It can't
control your windows, or lock your mouse (programs marked `"chromium": true` have
fewer of these limits, because Chrome doesn't start with them). Pictures of windows never
go to the disk, with one exception: a program that draws with OpenGL and has Mime's helper
hands its own picture over in a temporary file, which Mime deletes as soon as it has read
it ([details](docs/opengl-pictures.md)).

It can't protect against:
- **Programs that already run as you** (for example malware). They can do
  anything you can.
- **An agent that you allowed to run any command or edit any file** in
  Claude Code. It can already do more than Mime can.
- **Terminal commands that change Mime's files.** The settings and the note about a stop are
  ordinary files of yours. The install adds Claude Code rules against editing them, but a
  terminal command could still do it. Mime warns about rules it hasn't seen before.
- **A window that Claude opens another way.** The check before terminal commands is a
  reminder for a willing agent, not a wall.

The full review, with what was found and fixed:
[docs/security-review.md](docs/security-review.md).

## Supported versions

Only the newest **release** gets security fixes (see the Releases page).
Installs and updates always use a tagged release, never unreleased commits
on `main`.
