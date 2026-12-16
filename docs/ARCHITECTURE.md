# How Mime works

For someone who wants to change the code, or to judge whether to trust it. It takes
ten minutes. What the single files do is at the top of each, and as a table in
[main.rs](../rust/src/main.rs).

## The problem

An AI agent should use Windows programs while a person works on the same PC. The
usual way, moving the real mouse and typing on the real keyboard, takes the PC away from
that person. Windows has no official way to do it in the background, so Mime uses
what Windows does allow, and proves after each action that nobody was disturbed.

## The way of one click

1. Claude Code starts `mime.exe serve` and sends it one line of JSON per question
   (the protocol is called MCP). `mcp.rs` reads it, and one thread answers the questions
   one after the other.
2. `server.rs` finds out which window is meant, and whether this session may act at
   all: with several Claude Code sessions, only one Mime leads, the others answer BUSY.
3. `safety.rs` decides **whether** the window may be used. This happens again for every
   single action, because the user can press stop at any moment.
4. `actions.rs` makes the window active *inside its own program*, which doesn't bring it
   to the front, and sends it the messages that a real click would cause.
5. `guard.rs` watches meanwhile: was there fake mouse or keyboard input? Did the window come
   to the front? If so, a rule was broken, and Mime stops itself.
6. The answer goes back, with the guard's result in it.

## Decisions that shape everything

| Decision | Why | What it costs |
|---|---|---|
| **Never real input.** `mime.exe` doesn't even contain the functions for it; a test looks for them. | The user's mouse and keyboard stay theirs. | Some things are impossible (Alt shortcuts, Chrome), and Mime says so instead of trying another way. |
| **The user allows windows, not the agent.** There is no tool for it, and Mime's own windows ignore clicks made by programs. | Text on a screen could talk an agent into allowing itself more. | The user has to do it once. |
| **Programs that can start others are never allowed**, not even by the user. | A terminal makes every other limit worthless. | A list of names is never complete. It stops accidents, not an attacker. |
| **What Claude builds runs on an invisible Windows desktop**, without the right to lock the mouse. | Its windows can't appear on the user's screen at all. | It is not a sandbox: the program can read the user's files like any other. |
| **No service, no driver of its own, no background program.** Mime runs only while Claude Code does. | Nothing to uninstall, nothing runs unseen, 0 % CPU while waiting. | Each session has its own process; hence "one leads". |
| **Nothing about windows is written down.** Pictures stay in memory; the history has no texts and ends with the session. | What is on a screen is private. | Less to look at when something goes wrong. |

## Threads

| Thread | Does |
|---|---|
| main | reads Claude Code's messages; also answers while an action runs |
| worker | does the actions, one at a time: the tricks with window focus need that |
| hotkeys | sleeps until Windows says that one of the three keys was pressed |
| preview, settings | each window has its own; gone while it is closed |
| one per hidden program | sleeps until it ends; another keeps the last part of what it prints |

What they share is in `Safety` (what is allowed now, stopped or not) and `Programs`.
A second process, the watchdog, starts when a window is moved to another screen: if
Mime is killed, it brings the window back.

## Where Mime can be wrong

- **Windows functions are called directly**, and Rust can't check those calls. They are
  marked `unsafe`, and each has a comment that says why it is right.
- **A window can change between the check and the click.** Mime looks as late as possible,
  but Windows offers no way to do both at once.
- **Other programs can ignore or misread messages.** So Mime tells Claude to look at a
  picture after acting, instead of claiming success.

What was found and fixed in this area: [security-review.md](security-review.md).
