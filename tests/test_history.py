"""
test_history.py - the page "History" in the settings window: what Claude did.

  1. every kind of action is there, with its program and window; the same one
     again is one line; what wasn't done says why;
  2. what Claude typed is never there, nor in any file of Mime's;
  3. Claude has no tool for it; "Clear" empties it; it is gone when Mime ends;
  4. new lines appear while the page is open, and what the user reads stays in place.

Opens Mime's preview and settings on the screen for some seconds, without the
focus. The PC can be used meanwhile. With --picture: keeps how the page looks
in scratch/ (only Mime's own window, with the test's own entries).
Run:  .venv\\Scripts\\python.exe -m tests.test_history
"""

import json
import os
import re
import shutil
import sys
import time

from tests.support import win32
from tests.support.server import server_running
from tests import test_programs as base
from tests.support import server as rust
from tests.test_programs import PROJECT, PYTHON
from tests.test_settings_window import PLACES, buttons, picture, press, press_settings

SHOWN = rust.ROOT / "scratch" / "test-history.json"     # the tests' own build writes the lines of the page here
SECRET = "Xq7-sesame-Zk9"                               # typed as if it were a password


def lines(wanted=lambda found: True):
    """[when, program, title, what, problem] of each line, the newest first; waits until they are as wanted."""
    found = []
    for _ in range(40):
        try:
            found = json.loads(SHOWN.read_text(encoding="utf-8"))
            if wanted(found):
                break
        except (OSError, ValueError):                   # (being written right now)
            pass
        time.sleep(0.1)
    return found


def files_with(text):
    """Mime's files that contain this text (its folder, and what it may write beside the tests' config)."""
    found = []
    for folder in {rust.CONFIG.parent, SHOWN.parent}:
        for file in folder.rglob("*"):
            if file.is_file() and time.time() - file.stat().st_mtime < 600 and file.stat().st_size < 20_000_000:
                data = file.read_bytes()
                if text.encode() in data or text.encode("utf-16-le") in data:
                    found.append(file.name)
    return found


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
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {str(detail)[:900]}"), flush=True)

    shutil.rmtree(PROJECT, ignore_errors=True)
    PROJECT.mkdir(parents=True)
    (PROJECT / "window.py").write_text(base.WINDOW, encoding="utf-8")
    SHOWN.unlink(missing_ok=True)
    os.environ.update(MIME_TEST_BUTTONS=str(PLACES), MIME_TEST_HISTORY=str(SHOWN))
    watch, servers = base.Watch(), []
    process, target = rust.open_test_window()
    title, window = win32.window_text(target), int(target)
    config = {"allow": [{"program": "test_window.exe"}], "preview": "hotkey_only", "project_folders": [str(PROJECT)],
              "project_programs": [PYTHON]}

    def server():
        rust.write_config(config)
        servers.append(rust.Running("Rust for tests"))
        servers[-1].call("list_windows")                # (it leads)
        return servers[-1]

    try:
        mime = server()
        # --- Claude does something ------------------------------------------------------------------
        mime.call("screenshot_window", window_id=window)
        answers = [mime.call("click", window_id=window, x=60, y=60) for _ in range(3)]
        check("(clicks work in the test window)", not any(error for error, *_ in answers), answers)
        answer = mime.call("type_text", window_id=window, text=SECRET, x=60, y=60)
        check("(so does typing)", not answer[0], answer)
        mime.call("press_keys", window_id=window, keys="ctrl+a")
        mime.call("press_keys", window_id=window, keys="x")
        mime.call("press_keys", window_id=window, keys=SECRET)          # no key at all: an error
        mime.call("screenshot_window", window_id=1)                     # no such window
        data = mime.call("start_program", program=PYTHON, folder=str(PROJECT), arguments=["window.py", "Mime test"])[2]
        hidden = data["windows"][0]["window_id"]
        mime.call("screenshot_window", window_id=hidden)
        mime.call("stop_program", program_id=data["program_id"])

        # --- the page ---------------------------------------------------------------------------------
        hwnd = press_settings(mime)[0]
        preview = next(h for h in win32.top_level_windows() if win32.class_name(h) == "MimePreview")
        error, text, _ = mime.call("click", window_id=int(preview), x=5, y=5)
        press(hwnd, "History")
        found = lines(lambda found: len(found) >= 11)
        picture(hwnd, "history")
        kinds = [(program, name, what) for _, program, name, what, _ in reversed(found)]
        folder = f"{PROJECT.name} (hidden)"
        wanted = [("test_window", title, "looked at it"), ("test_window", title, "3 clicks"), ("test_window", title, "typed text"),
                  ("test_window", title, "pressed Ctrl+A"), ("test_window", title, "pressed a key")]
        check("looking, clicks, typing and keys are there, in order", kinds[:5] == wanted, kinds)
        check("  ...three clicks are one line", sum("click" in what for _, name, what in kinds if name == title) == 1, kinds)
        check("what isn't a key at all: refused, without its text", kinds[5][2].startswith("pressed a key: "), kinds)
        check("a window that isn't open", kinds[6][0] == "A window that isn't open" and ": " in kinds[6][2], kinds)
        python = os.path.basename(PYTHON).removesuffix(".exe")
        check("a hidden program: started, looked at, stopped", kinds[7] == (python, folder, "started")
              and kinds[8][0] == python and kinds[8][1].endswith(" (hidden)") and kinds[9] == (python, folder, "stopped"), kinds)
        check("what was refused says so", len(kinds) == 11 and kinds[10][2] == "click: not allowed" and found[0][4] and error, kinds)
        check("every line has its time", all(re.fullmatch(r"\d\d:\d\d", when) for when, *_ in found), found)

        # --- private ------------------------------------------------------------------------------------
        check("what Claude typed is nowhere in it", "sesame" not in json.dumps(found), "")
        check("  ...and in none of Mime's files", files_with(SECRET) == [], files_with(SECRET))
        tools = [tool["name"] for tool in mime.request("tools/list", {})["result"]["tools"]]
        check("Claude has no tool for the history", len(tools) == 16 and not any("history" in name for name in tools), tools)
        check("  ...and can't use its window", mime.call("screenshot_window", window_id=int(hwnd))[0])

        # --- it goes on while it is open ---------------------------------------------------------------------
        lines(lambda found: len(found) == 12)
        mime.call("scroll", window_id=window, x=60, y=60, direction="down")
        found = lines(lambda found: found[0][3] == "scrolled")
        check("a new action appears at the top by itself", found[0][3].startswith("scrolled"), found[0])
        for _ in range(12):
            mime.call("click", window_id=window, x=60, y=60)
            mime.call("screenshot_window", window_id=window)
        before = len(lines(lambda found: len(found) >= 37))
        time.sleep(1.2)
        win32.post_message(hwnd, 0x0115, 7, 0)          # WM_VSCROLL, SB_BOTTOM
        time.sleep(0.5)
        place = win32.user32.GetScrollPos(hwnd, 1)
        mime.call("click", window_id=window, x=60, y=60)
        after = len(lines(lambda found: len(found) > before))
        time.sleep(0.5)
        moved = win32.user32.GetScrollPos(hwnd, 1) - place
        check("scrolled down, what the user reads stays in place", place > 0 and after == before + 1 and 32 <= moved <= 96,
              (place, moved, before, after))
        win32.post_message(hwnd, win32.WM_MOUSEWHEEL, 120 * 100 << 16, 0)   # all the way up again
        time.sleep(0.5)

        # --- clear and back -------------------------------------------------------------------------------------
        press(hwnd, "Clear")
        check("'Clear' empties it", lines(lambda found: found == []) == [], lines())
        picture(hwnd, "history-empty")
        mime.call("click", window_id=window, x=60, y=60, double=True)
        found = lines(lambda found: len(found) == 1)
        check("  ...and it goes on from there", [line[3] for line in found] == ["double click"], found)
        press(hwnd, "Back")
        names = [text for text, *_ in buttons()]
        check("'Back' shows the settings again", "History" in names and "Add a folder..." in names and "Clear" not in names, names)

        # --- stop -------------------------------------------------------------------------------------------------
        press(hwnd, "History")
        mime.press_stop_key()
        time.sleep(0.5)
        mime.call("click", window_id=window, x=60, y=60)
        found = lines(lambda found: len(found) == 3)
        picture(hwnd, "history-stopped")
        check("the user's stop is in it too", found[1][1:4] == ["You pressed stop", "", ""], found)
        check("  ...and what was refused after it", found[0][3] == "click: Mime was stopped", found)
        fronts = {win32.process_name(pid).lower() for pid in watch.fronts if base.alive(pid)}
        check("the whole time: Mime never came to the front", "mime.exe" not in fronts, fronts)

        # --- gone with Mime ---------------------------------------------------------------------------------------
        mime.end()
        mime = server()
        SHOWN.unlink(missing_ok=True)
        press(press_settings(mime)[0], "History")
        check("after a restart it is empty", lines(lambda found: found == []) == [] and SHOWN.exists(), lines())
        check("  ...and still no file has what was typed", files_with(SECRET) == [], files_with(SECRET))
    finally:
        for running in servers:
            if running.process.poll() is None:
                running.process.kill()
        process.kill()
        time.sleep(0.5)
        watch.done.set()
        shutil.rmtree(PROJECT, ignore_errors=True)
        SHOWN.unlink(missing_ok=True)
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
