"""
test_shortcuts.py - the user's own shortcut keys (Settings, "Shortcut keys").

No key is ever pressed here. Whether Mime has a key is asked from Windows: a
second program can't get a key that Mime holds. "Pressing" one is the message
Windows would send.

  1. chosen with the mouse, the new keys count at once, are saved, named in
     every text, and still there after a restart; the old ones are free again;
  2. keys of other programs aren't offered, and if one is taken in the last
     moment, or the file can't be saved, the old keys stay;
  3. if another program has the stop key, Mime does nothing, but the user can
     choose another one and go on at once; if it has the preview's key, the
     preview opens by itself;
  4. a wrong entry in the file: the normal keys count.

Opens Mime's preview and settings on the screen for some seconds, without the
focus. The PC can be used meanwhile. With --picture: keeps how the pages look
in scratch/ (only Mime's own window).
Run:  .venv\\Scripts\\python.exe -m tests.test_shortcuts
"""

import json
import os
import subprocess
import sys
import time

from tests.support import win32
from tests.support.server import server_running
from tests.support import server as rust
from tests.test_settings_window import PLACES, buttons, picture, press, press_settings
from tests.test_updates import ROWS
from tests.test_watch import previews

ALT, CTRL, SHIFT, NOREPEAT = 1, 2, 4, 0x4000
HELD = [CTRL | ALT, CTRL | SHIFT, CTRL | ALT | SHIFT]          # in the order of the page


def take(number, held, f_key):
    """Take a shortcut for this test, as another program would. False: somebody has it."""
    return bool(win32.user32.RegisterHotKey(None, number, held | NOREPEAT, 0x6F + f_key))


def give_back(number):
    win32.user32.UnregisterHotKey(None, number)


def is_free(held, f_key):
    free = take(900, held, f_key)
    give_back(900)
    return free


def press_shortcut(mime, what):
    """What Windows does when the user presses it: 1 = stop, 2 = allow, 3 = preview."""
    for thread in rust.threads_of(rust.process_tree(mime.process.pid)):
        win32.user32.PostThreadMessageW(thread, win32.WM_HOTKEY, what, 0)
    time.sleep(0.5)


def choose(hwnd, held, f_key):
    """Press the button of this shortcut on the page."""
    before = sum(is_free(other, f_key) for other in HELD[:HELD.index(held)])
    press(hwnd, f"F{f_key}", before)


def rows():
    time.sleep(0.3)
    return {row[1]: row[2] for row in json.loads(ROWS.read_text(encoding="utf-8")) if row[0] == "Shortcut keys"}


def main():
    if not rust.RUST_EXE.exists():
        print("OK   skipped: rust/target/release/mime.exe is not built (cargo build --release in rust/)")
        return 0
    if server_running():
        print("FAIL another Mime server is running (e.g. Claude Code's own): stop it first")
        return 1
    if not rust.build_for_tests():
        print("FAIL the tests' own build of mime.exe can't be made")
        return 1
    results = []

    def check(name, ok, detail=""):
        results.append(bool(ok))
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {str(detail)[:700]}"), flush=True)

    os.environ.update(MIME_TEST_BUTTONS=str(PLACES), MIME_TEST_ROWS=str(ROWS))
    servers, taken = [], []
    now = lambda: json.loads(rust.CONFIG.read_text(encoding="utf-8"))

    def server(config=None, who="Rust for tests"):
        if config is not None:
            rust.write_config(config)
        servers.append(rust.Running(who))
        return servers[-1]

    def setup_check():
        report = subprocess.run([str(rust.RUST_EXE), "check", "--json"], capture_output=True, text=True, encoding="utf-8",
                                env={**os.environ, "MIME_CONFIG": str(rust.CONFIG)}).stdout
        return str([part for part in json.loads(report)["checks"] if part["check"] in ("Config", "Hotkeys")])

    try:
        plain = {"preview": "hotkey_only", "allow": [], "own_note": "stays"}
        if not all(is_free(CTRL | ALT, key) for key in (10, 11, 12)):
            print("FAIL another program uses Ctrl+Alt+F10, F11 or F12")
            return 1

        # --- choosing --------------------------------------------------------------------------------
        mime = server(plain)
        note = mime.call("list_windows")[2]["note"]
        check("normally: Ctrl+Alt+F12, F11 and F10", not any(is_free(CTRL | ALT, key) for key in (10, 11, 12))
              and "Ctrl+Alt+F11 on that window" in note and "Ctrl+Alt+F10 opens" in note, note)
        hwnd = press_settings(mime)[0]
        check("the settings show all three", list(rows()) == ["Ctrl+Alt+F12", "Ctrl+Alt+F11", "Ctrl+Alt+F10"], rows())
        picture(hwnd, "shortcuts")
        taken.append(take(801, CTRL | SHIFT, 8))
        press(hwnd, "Change", 0)
        picture(hwnd, "shortcuts-choose")
        offered = [text for text, *_ in buttons()]
        check("what other programs (and Mime) use isn't offered", taken[0] and offered.count("F8") == 1 + is_free(CTRL | ALT, 8)
              and offered.count("F12") == sum(is_free(held, 12) for held in HELD), offered)
        choose(hwnd, CTRL | SHIFT, 7)
        check("a click on F7 under 'Ctrl + Shift +': saved", now()["shortcuts"] == {"stop": "ctrl+shift+f7", "allow": "ctrl+alt+f11",
                                                                                   "preview": "ctrl+alt+f10"}, now())
        check("  ...other entries stay", {key: now()[key] for key in plain} == plain, now())
        check("  ...Mime has the new keys, and the old ones are free", not is_free(CTRL | SHIFT, 7) and is_free(CTRL | ALT, 12))
        check("  ...and the settings show them", list(rows())[0] == "Ctrl+Shift+F7", rows())
        press(hwnd, "Change", 2)
        choose(hwnd, CTRL | ALT | SHIFT, 5)
        note = mime.call("list_windows")[2]["note"]
        check("another one for the preview: Claude names it", "Ctrl+Alt+Shift+F5 opens Mime's preview" in note, note)
        picture(previews(mime)[0], "shortcuts-preview")
        press_shortcut(mime, 3)
        gone = previews(mime) == []
        press_shortcut(mime, 3)
        check("  ...and it works", gone and len(previews(mime)) == 1, previews(mime))
        press_shortcut(mime, 1)
        error, text, _ = mime.call("click", window_id=1, x=1, y=1)
        check("the new stop keys stop Claude, and the answer names them", error and "stop key Ctrl+Shift+F7" in text
              and "Ctrl+Alt+Shift+F5 opens" in text, text)
        press(hwnd, "Resume")

        # --- when it can't be changed ---------------------------------------------------------------------
        press(hwnd, "Change", 0)
        taken.append(take(802, CTRL | SHIFT, 9))
        before = now()
        places = [place for place in buttons() if place[0] == "F9"]
        press(hwnd, "F9", len([held for held in HELD[:1] if is_free(held, 9)]))
        check("taken by another program in the last moment: the old keys stay", len(places) >= 2 and taken[1] and now() == before
              and not is_free(CTRL | SHIFT, 7), now())
        sneaked = {**now(), "own_note": "changed elsewhere"}
        rust.write_config(sneaked)
        press(hwnd, "Change", 0)
        choose(hwnd, CTRL | SHIFT, 6)
        check("the file can't be saved: the old keys stay too", now() == sneaked and is_free(CTRL | SHIFT, 6)
              and not is_free(CTRL | SHIFT, 7), now())

        # --- after a restart, and the setup check --------------------------------------------------------------
        mime.end()
        check("when Mime ends, all its keys are free", is_free(CTRL | SHIFT, 7) and is_free(CTRL | ALT | SHIFT, 5) and is_free(CTRL | ALT, 11))
        said = setup_check()
        check("the setup check names the user's keys", "Ctrl+Shift+F7, Ctrl+Alt+F11 and Ctrl+Alt+Shift+F5 are free" in said, said)
        mime = server(who="Rust")
        mime.call("list_windows")
        check("after a restart the keys are still the user's (the real mime.exe)", not is_free(CTRL | SHIFT, 7)
              and not is_free(CTRL | ALT | SHIFT, 5) and is_free(CTRL | ALT, 12))
        mime.end()

        # --- another program has the stop key --------------------------------------------------------------------
        taken.append(take(803, CTRL | ALT, 12))
        mime = server(plain)
        error, text, _ = mime.call("click", window_id=1, x=1, y=1)
        check("another program has the stop key: Mime does nothing, and says what helps", error and "STOPPED: another program on this PC uses" in text
              and "choose another one in Mime's settings" in text, text)
        check("  ...the setup check too", "FAIL" in setup_check() or "Held by Mime" in setup_check(), setup_check())
        hwnd = press_settings(mime)[0]
        picture(hwnd, "shortcuts-taken")
        check("  ...the settings say so", "another program uses these keys" in rows().get("Ctrl+Alt+F12", ""), rows())
        press(hwnd, "Choose another...")
        choose(hwnd, CTRL | ALT | SHIFT, 12)
        note = mime.call("list_windows")[2]["note"]
        check("  ...another one is chosen: Claude can go on at once", "STOPPED" not in note and not is_free(CTRL | ALT | SHIFT, 12), note)
        press_shortcut(mime, 1)
        check("  ...and it stops Claude", mime.call("list_windows")[2]["note"].startswith("STOPPED by the user"))
        mime.end()
        give_back(803)

        # --- another program has the preview's key -----------------------------------------------------------------
        taken.append(take(804, CTRL | ALT, 10))
        mime = server(plain)
        mime.call("list_windows")
        time.sleep(0.5)
        check("another program has the preview's key: the preview opens by itself", len(previews(mime)) == 1)
        mime.end()
        give_back(804)

        # --- wrong entries --------------------------------------------------------------------------------------------
        mime = server({**plain, "shortcuts": {"stop": "ctrl+c", "allow": "ctrl+alt+q", "preview": 5}}, who="Rust")
        mime.call("list_windows")
        check("wrong entries in the file: the normal keys count", not any(is_free(CTRL | ALT, key) for key in (10, 11, 12)))
        mime.end()
        check("  ...and the setup check says what is wrong", "needs two of ctrl, alt and shift" in setup_check(), setup_check())
        check("(this test really held its keys)", all(taken), taken)
    finally:
        for running in servers:
            if running.process.poll() is None:
                running.process.kill()
        for number in (801, 802, 803, 804):
            give_back(number)
        ROWS.unlink(missing_ok=True)
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
