# Security

Second Screen lets an AI agent use windows on your PC, so security problems
matter. Thank you for reporting them.

## Reporting a problem

**Please don't open a public issue for a security problem.** Use GitHub's
private report instead: the repository's **Security** tab → **Report a
vulnerability**. Only the maintainer sees it.

Please include:
- what an attacker could do, and what they need for it (for example "a
  folder opened in Claude Code" or "text shown in an allowed window")
- the steps to reproduce it
- the output of `second-screen check` if it helps. It contains no window
  contents.

Don't include screenshots of your desktop or any personal data.

You'll get an answer as soon as possible. Fixes are published together with
a note in [docs/security-review.md](docs/security-review.md), once the
problem is closed.

## What Second Screen protects against, and what not

Second Screen is built so that an agent can use **only the windows you
allowed**, **only in the background**, and **never the programs that could
start other programs** (terminals, File Explorer, Claude Code itself,
password managers…). It has no network connections of its own, and it
refuses to work as administrator.

It can't protect against:
- **Programs that already run as you** (for example malware). They can do
  anything you can.
- **An agent that you allowed to run any command or edit any file** in
  Claude Code. It can already do more than Second Screen can.

The full review, with what was found and fixed:
[docs/security-review.md](docs/security-review.md).

## Supported versions

Only the newest **release** gets security fixes (see the Releases page).
Installs and updates always use a tagged release, never unreleased commits
on `main`.
