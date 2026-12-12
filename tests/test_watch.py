"""
test_watch.py - the user watches a program on the invisible desktop in Mime's
preview window. Only the Rust version has this.

The preview opens in the bottom-right corner of your main screen for about a
minute, without taking the focus. You can use the PC normally meanwhile; just
don't click the preview.
Run:  .venv\\Scripts\\python.exe -m tests.test_watch
"""

import json
import shutil
import sys
import time

from mime import win32
from mime.actions import capture_pixels
from mime.check import server_running
from mime.preview import BAR_HEIGHT, BUTTON_WIDTH
from tests import test_programs as base
from tests import test_rust_server as rust
from tests.test_play import GAME
from tests.test_programs import PROJECT, PYTHON
from tests.test_server_preview import client_size

# F4: the program hangs, like a program with a bug.
HANGS = GAME.replace('field.focus_set()\nsay("ready")', 'root.bind("<F4>", lambda e: (say("hangs"), __import__("time").sleep(600)))\n'
                                                       'field.focus_set()\nsay("ready")')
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


def main():
    if not rust.RUST_EXE.exists():
        print("OK   skipped: rust/target/release/mime.exe is not built (cargo build --release in rust/)")
        return 0
    if server_running():
        print("FAIL another Mime server is running (e.g. Claude Code's own): stop it first")
        return 1
    results = []

    def check(name, ok, detail=""):
        results.append(bool(ok))
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {str(detail)[:500]}"), flush=True)

    shutil.rmtree(PROJECT, ignore_errors=True)
    PROJECT.mkdir(parents=True)
    (PROJECT / "game.py").write_text(HANGS, encoding="utf-8")
    before, watch = base.permission.read(), base.Watch()
    base.config(preview="when_used")
    mime = rust.Running("Rust")
    mimes = [mime]
    try:
        def start():
            error, text, data = mime.call("start_program", program=PYTHON, folder=str(PROJECT), arguments=["game.py"])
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

        # --- a program that hangs --------------------------------------------------------------
        _, window, _ = start()
        mime.next_id += 1
        mime.process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": mime.next_id, "method": "tools/call", "params": {
            "name": "press_keys", "arguments": {"window_id": window, "keys": "f4"}}}) + "\n")
        mime.process.stdin.flush()
        mime.process.stdout.readline()
        time.sleep(3)
        mime.next_id += 1                                   # Claude asks for a picture and waits for it
        mime.process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": mime.next_id, "method": "tools/call", "params": {
            "name": "screenshot_window", "arguments": {"window_id": window}}}) + "\n")
        mime.process.stdin.flush()
        time.sleep(1)
        width, height = client_size(hwnd)
        started = time.time()
        click_at(hwnd, width - 6 - BUTTON_WIDTH // 2, height - BAR_HEIGHT // 2)
        mime.process.stdout.readline()
        listed = mime.call("list_programs")[2]
        check("a program that hangs: the preview's STOP button still ends it, at once", listed["note"].startswith("STOPPED")
              and listed["programs"][-1]["status"] == "ended" and time.time() - started < 5, (listed, time.time() - started))
        time.sleep(0.5)
        check("  ...and the preview still works", "invisible desktop" not in win32.window_text(hwnd) and win32.user32.IsWindowVisible(hwnd))
        mime.end()
        check("when Claude Code closes, the preview is gone", not win32.user32.IsWindow(hwnd))
    finally:
        for server in mimes:
            if server.process.poll() is None:
                server.process.kill()
        time.sleep(1)
        watch.done.set()
    names = {win32.process_name(pid).lower() for pid in watch.fronts}
    check("the whole time: the preview was never in front", mime.process.pid not in watch.fronts and "mime.exe" not in names, names)
    check("at the end the permissions are exactly as at the start", base.permission.read() == before)
    shutil.rmtree(PROJECT, ignore_errors=True)
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
