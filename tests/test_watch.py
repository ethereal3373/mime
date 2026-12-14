"""
test_watch.py - the user watches a program on the invisible desktop in Mime's
preview window. Only the Rust version has this.

The preview opens in the bottom-right corner of your main screen for about a
minute, without taking the focus. You can use the PC normally meanwhile; just
don't click the preview.
Run:  .venv\\Scripts\\python.exe -m tests.test_watch
"""

import ctypes
import json
import shutil
import sys
import time

from mime import win32
from mime.actions import capture_pixels
from mime.check import server_running
from tests import test_programs as base
from tests import test_rust_server as rust
from tests.test_play import GAME
from tests.test_programs import PROJECT, PYTHON
from tests.test_server_preview import client_size

# F4: the program hangs, like a program with a bug.
HANGS = GAME.replace('field.focus_set()\nsay("ready")', 'root.bind("<F4>", lambda e: (say("hangs"), __import__("time").sleep(600)))\n'
                                                       'field.focus_set()\nsay("ready")')
# What the user's own copy does here: no window (it would be in your way), it
# only writes down where it runs, and ends when the file "end" appears.
COPY = """
import ctypes, json, os, sys, time
if "--mine" in sys.argv:
    user32 = ctypes.WinDLL("user32"); user32.GetThreadDesktop.restype = user32.OpenDesktopW.restype = ctypes.c_void_p
    name = ctypes.create_unicode_buffer(99)
    desktop = user32.GetThreadDesktop(ctypes.windll.kernel32.GetCurrentThreadId())
    user32.GetUserObjectInformationW(ctypes.c_void_p(desktop), 2, name, 198, None)
    with open("copies.txt", "a", encoding="utf-8") as file:
        file.write(json.dumps({"pid": os.getpid(), "desktop": name.value, "folder": os.getcwd(), "arguments": sys.argv[1:],
                               "normal": bool(user32.OpenDesktopW("Default", 0, False, 1))}) + "\\n")
    for _ in range(600):
        if os.path.exists("end"): break
        time.sleep(0.1)
    sys.exit()
"""
BLUE, RED, YELLOW = (0, 0, 255), (255, 0, 0), (255, 215, 0)


def previews(mime):
    return [h for h in win32.top_level_windows()
            if win32.class_name(h) == "MimePreview" and win32.thread_and_process(h)[1] == mime.process.pid]


def press_preview_key(mime):
    """What Windows does on Ctrl+Alt+F10: WM_HOTKEY id 3 to the hotkey thread."""
    for thread in rust.threads_of([mime.process.pid]):
        win32.user32.PostThreadMessageW(thread, win32.WM_HOTKEY, 3, 0)
    time.sleep(1.0)


def count(hwnd, wanted):
    """How many points of the preview have (nearly) this colour."""
    pixels, width, height = capture_pixels(hwnd)
    return sum(all(abs(pixels[(y * width + x) * 4 + 2 - i] - wanted[i]) < 12 for i in range(3))
               for y in range(0, height, 2) for x in range(0, width, 2))


def click_at(hwnd, x, y):
    win32.post_message(hwnd, win32.WM_LBUTTONDOWN, 1, win32.make_lparam(x, y))


def save_preview(hwnd, name="preview"):
    """With --picture: keep how the preview looks in scratch/ (only Mime's own window)."""
    if "--picture" in sys.argv:
        from mime.actions import encode_png
        pixels, width, height = capture_pixels(hwnd)
        (rust.ROOT / "scratch" / f"{name}.png").write_bytes(encode_png(pixels, width, height))


def my_desktop():
    """The desktop this test runs on: the user's, or with tools/hidden_test.py an invisible one."""
    user32, name = win32.user32, ctypes.create_unicode_buffer(99)
    user32.GetThreadDesktop.restype = ctypes.c_void_p
    user32.GetUserObjectInformationW(ctypes.c_void_p(user32.GetThreadDesktop(ctypes.windll.kernel32.GetCurrentThreadId())), 2, name, 198, None)
    return name.value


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
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {str(detail)[:500]}"), flush=True)

    shutil.rmtree(PROJECT, ignore_errors=True)
    PROJECT.mkdir(parents=True)
    (PROJECT / "game.py").write_text(COPY + HANGS, encoding="utf-8")
    before, watch = base.permission.read(), base.Watch()
    base.config(preview="when_used")
    mime = rust.Running("Rust for tests")                 # its buttons accept click messages
    mimes = [mime]
    try:
        def start(**more):
            error, text, data = mime.call("start_program", program=PYTHON, folder=str(PROJECT), arguments=["game.py"], **more)
            assert not error, text
            return data["program_id"], data["windows"][0]["window_id"], data

        number, window, data = start()
        check("starting a program doesn't open the preview; Claude is told which key does",
              previews(mime) == [] and "Ctrl+Alt+F10" in data.get("tell_the_user", ""), data)
        press_preview_key(mime)
        shown = previews(mime)
        check("Ctrl+Alt+F10 opens it", len(shown) == 1)
        hwnd = shown[0]
        title = win32.window_text(hwnd)
        check("  ...it shows the hidden program", title == "Mime - python.exe on the invisible desktop" and count(hwnd, BLUE) > 2000,
              (title, count(hwnd, BLUE)))
        mime.call("click", window_id=window, x=200, y=150)
        time.sleep(0.5)
        check("  ...live: a click turns the field red", count(hwnd, RED) > 2000 and count(hwnd, BLUE) == 0, (count(hwnd, RED), count(hwnd, BLUE)))
        save_preview(hwnd, "preview-ring")
        check("  ...with the yellow ring where Claude clicked", 20 < count(hwnd, YELLOW) < 400, count(hwnd, YELLOW))
        _, _, data = start()
        check("with the preview open, Claude isn't told about the key again", "tell_the_user" not in data, data)
        time.sleep(1)
        check("a second program: the preview shows the newest one", count(hwnd, BLUE) > 2000 and count(hwnd, RED) == 0)
        mime.call("press_keys", window_id=window, keys="a")
        time.sleep(1)
        check("  ...and goes back to the one Claude uses", count(hwnd, RED) > 2000 and count(hwnd, BLUE) == 0)
        mime.call("stop_program", program_id=number)
        time.sleep(1)
        check("  ...and to the other one when that ends", count(hwnd, BLUE) > 2000)
        error, text, _ = mime.call("click", window_id=int(hwnd), x=100, y=100)
        check("Claude can't click in the preview", error and "not allowed" in text.lower(), text)
        mime.call("stop_program", program_id=data["program_id"])
        time.sleep(1.2)
        title = win32.window_text(hwnd)
        check("no program left: the agent's screen again", "invisible desktop" not in title and count(hwnd, BLUE) == 0, title)

        # --- "Open on my screen" --------------------------------------------------------------
        def press_open(hwnd):
            click_at(hwnd, *rust.preview_button(hwnd, "Open"))

        def copies():
            file = PROJECT / "copies.txt"
            return [json.loads(line) for line in file.read_text(encoding="utf-8").splitlines()] if file.exists() else []

        press_open(hwnd)
        time.sleep(1)
        check("without a hidden program there is no button to open one", copies() == [])
        mine = ["game.py", "--mine", "two words"]
        number, window, data = start(play_arguments=mine)
        time.sleep(1)
        press_open(hwnd)
        press_open(hwnd)                                    # an impatient second click
        rust.wait_until(copies, 10)
        time.sleep(1.5)
        mine_now = copies()
        check("'Open on my screen' starts a copy on the user's own desktop", len(mine_now) >= 1 and mine_now[0]["desktop"] == my_desktop()
              and mine_now[0]["normal"], mine_now)
        check("  ...only one, also after two clicks", len(mine_now) == 1, mine_now)
        check("  ...in the project's folder, with the arguments meant for the user", mine_now[0]["folder"].lower() == str(PROJECT).lower()
              and mine_now[0]["arguments"] == mine[1:], mine_now)
        listed = mime.call("list_programs")[2]["programs"]
        check("  ...the hidden one goes on, and Claude doesn't get the copy", listed[-1]["status"] == "running" and len(listed) == 3, listed)
        save_preview(hwnd)
        mime.call("stop_program", program_id=number)
        check("stopping the hidden one leaves the user's copy open", base.alive(mine_now[0]["pid"]))

        # --- a program that hangs --------------------------------------------------------------
        _, window, _ = start()
        mime.next_id += 1
        mime.process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": mime.next_id, "method": "tools/call", "params": {
            "name": "press_keys", "arguments": {"window_id": window, "keys": "f4"}}}) + "\n")
        mime.process.stdin.flush()
        mime.process.stdout.readline()
        shown_before = capture_pixels(hwnd)[0]
        time.sleep(3)
        check("a program that hangs: its last picture stays in the preview", "minimized" not in win32.window_text(hwnd)
              and sum(a != b for a, b in zip(shown_before[::401], capture_pixels(hwnd)[0][::401])) < len(shown_before) / 401 / 10)
        mime.next_id += 1                                   # Claude asks for a picture and waits for it
        mime.process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": mime.next_id, "method": "tools/call", "params": {
            "name": "screenshot_window", "arguments": {"window_id": window}}}) + "\n")
        mime.process.stdin.flush()
        time.sleep(1)
        started = time.time()
        click_at(hwnd, *rust.preview_button(hwnd, "Stop"))
        mime.process.stdout.readline()
        rust.wait_until(lambda: mime.call("list_programs")[2]["programs"][-1]["status"] == "ended", 5)
        listed = mime.call("list_programs")[2]
        check("a program that hangs: the preview's STOP button still ends it, at once", listed["note"].startswith("STOPPED")
              and listed["programs"][-1]["status"] == "ended" and time.time() - started < 5, (time.time() - started, listed["note"], [p["status"] for p in listed["programs"]]))
        time.sleep(0.5)
        save_preview(hwnd, "preview-stopped") if "invisible" in win32.window_text(hwnd) else None
        check("  ...and the preview still works", "invisible desktop" not in win32.window_text(hwnd) and win32.user32.IsWindowVisible(hwnd))
        check("  ...and the stop button leaves the user's copy open", base.alive(mine_now[0]["pid"]))
        mime.end()
        check("when Claude Code closes, the preview is gone", not win32.user32.IsWindow(hwnd))
        check("  ...and the user's copy still runs", base.alive(mine_now[0]["pid"]))

        # --- a program built on Chrome: the hidden one ends first (Python plays its part here) ----
        base.config(preview="at_start", project_programs=[{"program": PYTHON, "chromium": True}])
        mime = rust.Running("Rust for tests")
        mimes.append(mime)
        start(play_arguments=mine)
        time.sleep(1.5)
        shown = previews(mime)
        check("preview at_start: it is open and shows the program", shown and "invisible desktop" in win32.window_text(shown[0]))
        press_open(shown[0])
        rust.wait_until(lambda: len(copies()) == 2, 10)
        ended = mime.call("list_programs")[2]["programs"][-1]
        check("'Open on my screen' for a program built on Chrome: the hidden one ends first, and Claude sees why",
              len(copies()) == 2 and ended["status"] == "ended" and "opened it on their own screen" in ended["ended_by"], (copies(), ended))
        mime.end()

        # --- the real mime.exe: only a real mouse may open something for the user -------------------
        base.config(preview="at_start")
        mime = rust.Running("Rust")
        mimes.append(mime)
        start(play_arguments=mine)
        time.sleep(1.5)
        hwnd = previews(mime)[0]
        press_open(hwnd)
        time.sleep(2)
        check("the real mime.exe: a faked click on 'Open on my screen' does nothing", len(copies()) == 2, copies())
        click_at(hwnd, *rust.preview_button(hwnd, "Stop"))
        time.sleep(1)
        check("  ...but STOP takes any click", mime.call("list_programs")[2]["note"].startswith("STOPPED"))
        mime.end()
    finally:
        (PROJECT / "end").write_text("")                  # the copies end
        for server in mimes:
            if server.process.poll() is None:
                server.process.kill()
        time.sleep(1)
        watch.done.set()
    names = {win32.process_name(pid).lower() for pid in watch.fronts}
    check("the whole time: the preview was never in front", mime.process.pid not in watch.fronts and "mime.exe" not in names and "python.exe" not in names, names)
    check("at the end the permissions are exactly as at the start", base.permission.read() == before)
    shutil.rmtree(PROJECT, ignore_errors=True)
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
