# Plan: Mime in Rust

Written 2026-12-09, on the `rust` branch. Nothing here touches `main`: the
released Python version (v0.9.0) keeps working for everyone until the Rust
version has proven it does everything the same way, or better.

## Why

The Python version works and passes 179 checks. For a product, Rust is
better at four things:

| | Python (v0.9.0, measured) | Rust (goal, to be measured) |
|---|---|---|
| **What users install** | `uv`, which then sets up Python and a small environment | one `mime.exe`, nothing else |
| **Idle memory** | about 21 MB, plus a 4 MB helper and `uv` itself; the watchdog adds about 17 MB | a few MB in all |
| **Start-up** | first start sets up the environment (can take a while) | instant |
| **Mistakes in Windows calls** | `ctypes` can't check them: a wrong one can crash | Microsoft's `windows` library checks most of them before the program even runs |

Idle CPU is already 0% in Python, so speed isn't the reason; size, safety
and a simple install are.

## What stays exactly the same

All of the project rules, word for word (they are in
[DEVELOPMENT.md](../DEVELOPMENT.md) and the README). In short: never real mouse
or keyboard input, never move the cursor or take the focus, only allowed
windows, the stop key, no driver of our own, ask before anything that
needs admin rights, about 0% idle CPU, no AI inside the tool, no secrets,
screenshots or window contents in commits.

Also the same, so nothing changes for Claude or for users:
- the 8 tools and their answers (`list_windows`, `screenshot_window`,
  `click`, `type_text`, `scroll`, `press_keys`, `move_to_agent_screen`,
  `move_back`), the BUSY / STOPPED / "not possible in the background" words;
- the hotkeys: Ctrl+Alt+F12 stop, Ctrl+Alt+F11 allow the front window,
  Ctrl+Alt+F10 the preview;
- `config.json`, its folder (`%LOCALAPPDATA%\mime`) and the file of moved
  windows, so you can switch between the two versions;
- `mime check`, the setup check.

## How we know the Rust version is right

1. **The Python tests are the referee.** Most of them talk to the server
   the way Claude does (through MCP), so they can run against `mime.exe`
   unchanged. The tests that call Python code directly get a version that
   goes through MCP instead, or a Rust test of their own.
2. **The guard stays in Python, as an outside witness.** It records the
   cursor, the front window and any fake input before and after each
   action. A checker written in a different language than the program it
   checks can't share its mistakes.
3. **Same numbers or better:** idle CPU and memory, start-up time, and the
   time of each action, measured for both versions side by side, at the end
   of every step (as always).
4. **The Done test again** at the end: Claude fills in Notepad with
   `mime.exe` while you type, and nothing of yours may be lost.

Both versions live on the branch side by side: the Python code where it is,
the Rust code in a new folder `rust/`. The test runner gets a switch to pick
which one it tests.

## Steps (one at a time; each committed and pushed to `rust` on its own)

**Status (2026-12-11):** all 12 steps are done. Released as 1.0.0; the Python version stays in the repository as the test referee.

**Building it** (in the `rust` folder): `cargo build --release` makes
`rust/target/release/mime.exe`. Cargo is in `%USERPROFILE%/.cargo/bin`.
To remove the Rust tools again: `rustup self uninstall`.
The GNU setup also needs WinLibs (MinGW, installed per user with winget) for
its `dlltool` and assembler; Rust's settings file (`%USERPROFILE%/.cargo/config.toml`)
points to it. To remove it: `winget uninstall BrechtSanders.WinLibs.POSIX.UCRT`.
The referee test: `.venv/Scripts/python.exe -m tests.test_rust_server`.

1. **Tools to build Rust (needs your OK).** Rust installs per user with
   `rustup`, without admin rights. The usual Windows setup also needs
   Microsoft's C++ Build Tools, which need admin rights; a second setup
   (the "GNU" one) brings its own linker and needs no admin. I'll give you
   both, with the uninstall steps first, and you choose. Then an empty
   `mime.exe` that only prints its version, to prove the tools work.
2. **Talking MCP, and listing windows.** The server starts, answers Claude,
   reads `config.json` and lists only allowed windows. Like the Python
   version, Mime writes its own small MCP part, with as few outside
   libraries as possible (each one is listed and explained; Microsoft's
   `windows` library and a JSON library are expected).
3. **Safety:** the allow-list rules, the always-blocked programs and Office
   windows, the stop key and the other hotkeys, the "only one server"
   lock (BUSY), the activity line.
4. **The guard inside each action** (the self-check whose result ends each
   answer), with the stop-everything rule.
5. **Seeing and pointing:** `screenshot_window` (PNG made by Mime itself),
   `click`, `scroll`.
6. **Typing and keys:** `type_text` and `press_keys` in normal windows, file
   dialogs refused, full paths refused.
7. **The agent's screen:** `move_to_agent_screen`, `move_back`, maximized
   windows, the list of moved windows, and the watchdog that puts them back
   after a crash (the same `mime.exe` started in a watchdog mode, so no
   17 MB extra process).
8. **Word and Excel:** Excel typing, Word typing through Office's
   automation interface (with the `windows` library instead of hand-written
   code), the link checks.
9. **The preview window.**
10. **`mime check`** and the move of the old settings folder.
11. **Packaging (a decision for you).** How the plugin gets `mime.exe`:
    built and attached to each GitHub release, with the plugin checking
    its fingerprint before running it, or kept in the repository at each
    tag. The install guide no longer needs `uv`.
    *Chosen: attached to each release; the plugin's launcher `bin\mime.cmd`
    checks the fingerprint before every start.*
12. **Done:** a full test run of the Rust version, the numbers of both
    versions in one table, the Done test, then the branch is merged into
    `main` and released as 1.0.0. The Python code stays in the history
    (and every old release), or in a `legacy/` folder if you prefer.

## Selling it: not part of the rewrite, but good to know

- **Code signing:** Windows SmartScreen and antivirus programs warn about
  an unknown `.exe`, more so one that sends messages to other windows. A
  code-signing certificate fixes that and costs money every year. Worth
  deciding before 1.0.0.
- **The licence:** Mime is MIT now. Selling it may mean a different
  licence for new versions; the old MIT releases stay MIT.
- **The virtual display driver** (separate, MIT, signed) stays as it is:
  Mime only uses it.

## Results (2026-12-11, before 1.0.0)

The full test run: 22 test files, 373 checks, all passing
([report](../test-results/2026-12-11_1903.md)). 166 of those compare the Rust
version with the Python version, answer by answer, and with the Python guard
watching `mime.exe` (no fake input, never in front).

| | Python (v0.9.2) | Rust (1.0.0) |
|---|---|---|
| What users install | uv, which installs Python and an environment | one `mime.exe` (919 KB), checked by its fingerprint |
| Idle, after work (60 s) | 0% CPU, server 25.2 MB (14.0 MB its own) | 0% CPU, 10.2 MB (1.7 MB its own) |
| A session in all, idle | about 50 MB (uv, Python, the server) | about 19 MB (`mime.exe` and the `cmd.exe` launcher, 9 MB) |
| Preview shown, agent idle | 1.2% of one core, 41.3 MB | 1.3% of one core, 26.3 MB |
| Preview minimized | 0% | 0% |
| Watchdog (after a window was moved) | 17 MB | 6.8 MB |
| Start (until the first answer) | about 0.25 s | about 0.1 s (0.012 s without the launcher) |
| Fake input in the program | none | none (no SendInput, keybd_event or mouse_event in `mime.exe`) |
| Half-drawn screenshots (30, 0.3 s apart, of a text window) | 9 of 30 | 0 of 30 (pictures until two in a row match) |
| One screenshot (640x480 / Excel 1440x765) | 12 / 42 ms | 20 / 56 ms |
| The Done test | passed (2026-12-06, 193 of 193 keys) | passed (2026-12-11, installed from the release, 91 of 91 keys) |
