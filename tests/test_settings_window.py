"""
test_settings_window.py - the settings window behind the preview's "Settings" button.

  1. in the REAL mime.exe, clicks sent by a program do nothing on "Settings",
     "Open on my screen" or inside the settings window;
  2. in the tests' own build (which accepts them) everything works: the list,
     Remove, the preview choice, and what Claude may do changes at once;
     adding: a folder, a program, an open window (moved to Claude's screen and
     back when the app is removed);
  3. a file that something else changed is left alone, and the window says so;
  4. the window never comes to the front, and Claude can't use it.

Opens Mime's preview and settings on the screen for some seconds, without the
focus. The PC can be used meanwhile. With --picture: keeps how the window looks
in scratch/ (only Mime's own window, with made-up entries).
Run:  .venv\\Scripts\\python.exe -m tests.test_settings_window
"""

import json
import os
import shutil
import sys
import time

from mime import win32
from mime.actions import capture_pixels, encode_png
from mime.check import server_running
from mime.preview import BAR_HEIGHT
from tests import test_programs as base
from tests import test_rust_server as rust
from tests.test_programs import PROJECT, PYTHON
from tests.test_watch import client_size, click_at, press_preview_key, previews

HEADING, HINT, TEXT, ENTRY, BUTTONS = 44, 28, 70, 48, 42     # heights in rust/src/settings_window.rs
NOTES = {"program": "notepad.exe", "title_contains": "mime-notes.txt"}
WORD = {"program": "winword.exe"}


def settings_windows(mime):
    pids = rust.process_tree(mime.process.pid)
    return [h for h in win32.top_level_windows() if win32.class_name(h) == "MimeSettings" and win32.thread_and_process(h)[1] in pids]


def press_settings(mime):
    press_preview_key(mime)
    hwnd = previews(mime)[0]
    click_at(hwnd, 40, client_size(hwnd)[1] - BAR_HEIGHT // 2)
    time.sleep(1)
    return settings_windows(mime)


def scaled(hwnd, length):
    return length * win32.user32.GetDpiForWindow(hwnd) // 96


def remove(hwnd, top):
    """Press the Remove button of the entry that starts `top` pixels from the top."""
    click_at(hwnd, client_size(hwnd)[0] - scaled(hwnd, 18 + 42), scaled(hwnd, top + 22))
    time.sleep(0.7)


def press_left(hwnd, top):
    """Press the first button of the row that starts `top` pixels from the top."""
    click_at(hwnd, scaled(hwnd, 18 + 30), scaled(hwnd, top + 20))
    time.sleep(0.7)


def press_right(hwnd, top, from_right):
    """Press a button of the entry at `top`, `from_right` pixels from the right end."""
    click_at(hwnd, client_size(hwnd)[0] - scaled(hwnd, 18 + from_right), scaled(hwnd, top + 22))
    time.sleep(0.7)


def picture(hwnd, name):
    if "--picture" in sys.argv:
        pixels, width, height = capture_pixels(hwnd)
        (rust.ROOT / "scratch" / f"{name}.png").write_bytes(encode_png(pixels, width, height))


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
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {str(detail)[:600]}"), flush=True)

    shutil.rmtree(PROJECT, ignore_errors=True)
    PROJECT.mkdir(parents=True)
    (PROJECT / "window.py").write_text(base.WINDOW, encoding="utf-8")
    gone = str(PROJECT / "gone")
    wanted = {"allow": [NOTES, WORD], "preview": "hotkey_only", "own_note": "stays", "project_folders": [str(PROJECT), gone],
              "project_programs": [PYTHON]}
    now = lambda: json.loads(rust.CONFIG.read_text(encoding="utf-8"))
    watch, servers, process = base.Watch(), [], None
    # For the test build only: no dialog, and only the test's own window is offered.
    os.environ.update(MIME_TEST_FOLDER=str(PROJECT), MIME_TEST_PROGRAM=os.path.expandvars(r"%SystemRoot%\System32\cmd.exe"),
                      MIME_TEST_TITLES="Mime test window")

    def server(who):
        rust.write_config(wanted)
        rust.forget_seen_rules()
        servers.append(rust.Running(who))
        servers[-1].call("list_windows")  # (it leads)
        return servers[-1]

    try:
        # --- the real program -------------------------------------------------------------------
        mime = server("Rust")
        check("the real mime.exe: a faked click on 'Settings' does nothing", press_settings(mime) == [])
        mime.end()

        # --- the window ---------------------------------------------------------------------------
        mime = server("Rust for tests")
        note = mime.call("list_windows")[2]["note"]
        check("(at first, the rules are new)", "TELL THE USER" in note and "winword.exe" in note, note)
        opened = press_settings(mime)
        check("'Settings' in the preview opens the settings window", len(opened) == 1 and win32.window_text(opened[0]) == "Mime settings", opened)
        hwnd = opened[0]
        picture(hwnd, "settings")
        error, text, _ = mime.call("click", window_id=int(hwnd), x=100, y=100)
        check("  ...Claude can't click in it", error and "not allowed" in text.lower(), text)
        error, text, _ = mime.call("screenshot_window", window_id=int(hwnd))
        check("  ...or look at it", error and "not allowed" in text.lower(), text)
        click_at(previews(mime)[0], 40, client_size(previews(mime)[0])[1] - BAR_HEIGHT // 2)
        time.sleep(0.5)
        check("  ...pressed again: still one window", settings_windows(mime) == [hwnd], settings_windows(mime))

        # --- removing -------------------------------------------------------------------------------
        remove(hwnd, HEADING + ENTRY)               # the second app: Word
        check("Remove takes an app out of the file", now()["allow"] == [NOTES], now())
        note = mime.call("list_windows")[2]["note"]
        check("  ...and it counts at once, also for what Claude tells the user", "winword.exe" not in note and "notepad.exe" in note, note)
        check("  ...other entries stay as they were", {**now(), "allow": wanted["allow"]} == wanted, now())

        error, text, data = mime.call("start_program", program=PYTHON, folder=str(PROJECT), arguments=["window.py", "Mime test"])
        check("(a hidden program runs)", not error and data["status"] == "running", text)
        folders = HEADING + ENTRY + BUTTONS + HEADING       # one app is left above them
        remove(hwnd, folders + ENTRY)
        check("a folder that is gone can be removed too", now()["project_folders"] == [str(PROJECT)], now())
        remove(hwnd, folders)
        about = mime.call("list_programs")[2]
        check("Remove on a project folder ends its hidden program", about["programs"][0]["status"] == "ended"
              and "removed it from Mime's settings" in about["programs"][0]["ended_by"], about)
        check("  ...and nothing can be started there any more", "No project folder is allowed" in about["note"]
              and mime.call("start_program", program=PYTHON, folder=str(PROJECT), arguments=["window.py", "Mime test"])[0], about["note"])

        # --- when the preview opens -------------------------------------------------------------------
        choice = HEADING + ENTRY + BUTTONS + HEADING + HINT + BUTTONS + HEADING + ENTRY + BUTTONS + HEADING
        click_at(hwnd, scaled(hwnd, 60), scaled(hwnd, choice + 18))
        time.sleep(0.5)
        check("the preview choice is saved", now()["preview"] == "when_used", now())
        picture(hwnd, "settings-after")

        # --- adding a folder and a program (the test build answers for Windows' dialog) --------------------
        add_folder, add_program = HEADING + ENTRY + BUTTONS + HEADING + HINT, HEADING + ENTRY + BUTTONS + HEADING + ENTRY + BUTTONS + HEADING + ENTRY
        press_left(hwnd, add_folder)
        picture(hwnd, "settings-confirm")
        check("a chosen folder isn't allowed yet", now()["project_folders"] == [], now())
        press_left(hwnd, HEADING + HINT + TEXT)      # Allow
        check("  ...only after 'Allow'", now()["project_folders"] == [str(PROJECT)], now())
        error, text, data = mime.call("start_program", program=PYTHON, folder=str(PROJECT), arguments=["window.py", "Mime test"])
        check("  ...then Claude can start programs there at once", not error and data["status"] == "running", text)
        press_left(hwnd, add_program)
        picture(hwnd, "settings-refused-program")
        press_left(hwnd, HEADING + HINT + TEXT)      # (there is no Allow: this is Back)
        check("a program that can never be allowed gets no 'Allow'", now()["project_programs"] == [PYTHON], now())

        # --- allowing an open window --------------------------------------------------------------------------
        process, target = rust.open_test_window()
        title = win32.window_text(target)
        press_left(hwnd, HEADING + ENTRY)            # "+ Allow an open window..."
        picture(hwnd, "settings-windows")
        press_right(hwnd, HEADING, 112 + 8 + 56)     # "Only this title"
        rule = now()["allow"][-1]
        check("an open window can be allowed", len(now()["allow"]) == 2 and rule["title_contains"] == title
              and rule["program"].endswith("test_window.exe") and ":" in rule["program"], now())
        listed = [window["window_id"] for window in mime.call("list_windows")[2]["windows"]]
        check("  ...and Claude can use it at once", listed == [int(target)], listed)
        place = win32.window_rect(target)
        error, text, _ = mime.call("move_to_agent_screen", window_id=int(target))
        check("  ...also on its own screen", not error and win32.window_rect(target) != place, text)
        remove(hwnd, HEADING + ENTRY)
        check("removed again: the window comes back to its place", win32.window_rect(target) == place, (win32.window_rect(target), place))
        check("  ...and Claude can't use it any more", mime.call("list_windows")[2]["windows"] == []
              and mime.call("screenshot_window", window_id=int(target))[0])
        press_left(hwnd, HEADING + ENTRY)
        process.kill()
        press_left(hwnd, HEADING + ENTRY)            # Back, below the one window
        check("'Back' changes nothing", now()["allow"] == [NOTES], now())
        remove(hwnd, folders)
        time.sleep(0.5)

        # --- something else changes the file --------------------------------------------------------------
        sneaked = {**now(), "allow": [NOTES, {"program": "mspaint.exe"}]}
        rust.write_config(sneaked)
        remove(hwnd, HEADING)
        check("a file changed by something else is left alone", now() == sneaked, now())
        picture(hwnd, "settings-refused")
        note = mime.call("list_windows")[2]["note"]
        check("  ...and what was added there doesn't count", "mspaint" not in note, note)
        fronts = {win32.process_name(pid).lower() for pid in watch.fronts if base.alive(pid)}
        check("the whole time: Mime never came to the front", "mime.exe" not in fronts, fronts)

        # --- stop and resume -----------------------------------------------------------------------------------
        resume = HEADING + TEXT
        mime.end()
        rust.write_config(wanted)
        mime = server("Rust for tests")
        hwnd = press_settings(mime)[0]
        mime.call("start_program", program=PYTHON, folder=str(PROJECT), arguments=["window.py", "Mime test"])
        mime.press_stop_key()
        time.sleep(1.5)
        about = mime.call("list_programs")[2]
        check("the stop key ends everything, and Claude is told only the user can resume", about["programs"][0]["status"] == "ended"
              and about["note"].startswith("STOPPED by the user") and "Resume" in about["note"], about)
        picture(hwnd, "settings-stopped")
        mime.process.kill()                          # as if somebody ended Mime to get rid of the stop
        mime.process.wait(10)
        time.sleep(0.5)
        servers.append(rust.Running("Rust", keep_stop=True))
        mime = servers[-1]
        check("Mime is ended and started again: still stopped", mime.call("list_windows")[2]["note"].startswith("STOPPED by the user"))
        press_preview_key(mime)
        preview = previews(mime)[0]
        click_at(preview, 40, client_size(preview)[1] - BAR_HEIGHT // 2)
        time.sleep(0.7)
        check("  ...and the real mime.exe doesn't even open the settings for a faked click", settings_windows(mime) == [])
        mime.process.kill()
        mime.process.wait(10)
        time.sleep(0.5)
        servers.append(rust.Running("Rust for tests", keep_stop=True))
        mime = servers[-1]
        mime.call("list_windows")
        hwnd = press_settings(mime)[0]
        press_left(hwnd, resume)
        picture(hwnd, "settings-resumed")
        note = mime.call("list_windows")[2]["note"]
        check("'Resume' lets Claude go on", "STOPPED" not in note, note)
        error, text, data = mime.call("start_program", program=PYTHON, folder=str(PROJECT), arguments=["window.py", "Mime test"])
        check("  ...really: it can start programs again", not error and data["status"] == "running", text)
        mime.press_stop_key()
        check("  ...and the stop key works a second time", mime.call("list_programs")[2]["note"].startswith("STOPPED by the user"))

        # --- a long list ------------------------------------------------------------------------------------
        mime.end()
        wanted["allow"] = [{"program": f"program{number}.exe"} for number in range(20)]
        mime = server("Rust for tests")
        hwnd = press_settings(mime)[0]
        win32.post_message(hwnd, 0x0115, 7, 0)       # WM_VSCROLL, SB_BOTTOM: as if dragged to the end
        time.sleep(0.5)
        click_at(hwnd, scaled(hwnd, 60), client_size(hwnd)[1] - scaled(hwnd, 46 + 18 + 40 - 18))
        time.sleep(0.5)
        check("a long list scrolls, and the buttons still fit the lines", now()["preview"] == "when_used"
              and len(now()["allow"]) == 20, now())
        win32.post_message(hwnd, win32.WM_MOUSEWHEEL, 120 * 100 << 16, 0)   # all the way up again
        time.sleep(0.5)
        remove(hwnd, HEADING + 2 * ENTRY)
        check("  ...also back at the top", [rule["program"] for rule in now()["allow"]]
              == [f"program{number}.exe" for number in range(20) if number != 2], now()["allow"])
        mime.end()
        time.sleep(0.5)
        check("when Claude Code closes, the window is gone", not win32.user32.IsWindow(hwnd))
    finally:
        for running in servers:
            if running.process.poll() is None:
                running.process.kill()
        if process:
            process.kill()
        time.sleep(0.5)
        watch.done.set()
    shutil.rmtree(PROJECT, ignore_errors=True)
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
