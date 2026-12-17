"""
test_settings_in_front.py - "Settings" in the preview brings the settings window up
where you can see it: in front of the program you work in, on the main screen,
without taking the keyboard from that program. Also when the settings window is
open already, but behind your windows or on another screen.

(Before 1.5.1 it opened behind the window in front, and an open one stayed on
the screen it had been moved to, so you didn't see it come up.)

A small test window stands for your program. It belongs to a program of its own,
started after Mime: Windows lets a program started by the one in front come to the
front too, so a window of this test itself would hide the problem. (In real use,
Claude Code starts Mime, not the program you work in.) The presses are posted
messages: no real mouse or keyboard input.

HANDS OFF for some seconds: the test window comes to the front. Afterwards the
window that was in front is in front again.
Run:  .venv\\Scripts\\python.exe -m tests.test_settings_in_front [a test build of mime.exe]
"""

import ctypes
import os
import subprocess
import sys
import time
from ctypes import wintypes as w
from pathlib import Path

from tests.support import win32
from tests.support import server as rust
from tests.support.monitors import list_monitors
from tests.support.server import server_running
from tests.test_settings_window import press_settings, settings_windows
from tests.test_watch import click_at, previews

user32 = ctypes.WinDLL("user32")                 # (our own copy, with our own types)
user32.GetForegroundWindow.restype = w.HWND
user32.GetAncestor.restype = w.HWND
user32.SetWindowPos.argtypes = [w.HWND, w.HWND, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int, w.UINT]
HWND_BOTTOM = w.HWND(1)
NOSIZE, NOMOVE, NOACTIVATE = 0x0001, 0x0002, 0x0010


def cursor():
    point = w.POINT()
    user32.GetCursorPos(ctypes.byref(point))
    return point.x, point.y


YOUR_PROGRAM = "Mime settings test: your program"


def start_your_program():
    """(the process, its window). Found by its title: the venv's python.exe starts the
    real Python as a program of its own, so the window isn't of `process`."""
    code = (f"import tkinter; t = tkinter.Tk(); t.title({YOUR_PROGRAM!r}); "
            "t.geometry('420x300+260+220'); t.mainloop()")
    process = subprocess.Popen([sys.executable, "-c", code])
    for _ in range(100):
        found = [h for h in win32.top_level_windows() if win32.window_text(h) == YOUR_PROGRAM]
        if found:
            return process, found[0]
        time.sleep(0.1)
    return process, None


def main_work_area():
    """(left, top, right, bottom) of the main screen without the taskbar."""
    return next(m["work"] for m in list_monitors() if m["primary"])


def is_on_main_screen(hwnd):
    left, top, right, bottom = win32.window_rect(hwnd)
    area = main_work_area()
    return area[0] <= left and area[1] <= top and right <= area[2] and bottom <= area[3]


def is_above(upper, lower):
    """Is `upper` in front of `lower`? (Windows lists the windows front to back.)"""
    order = win32.top_level_windows()
    return upper in order and lower in order and order.index(upper) < order.index(lower)


def somewhere_else():
    """A place off the main screen: another screen if there is one, else outside all screens."""
    other = [m for m in list_monitors() if not m["primary"]]
    if other:
        left, top, *_ = other[0]["work"]
        return left + 40, top + 40, "on another screen"
    return -6000, -6000, "outside all screens"


def main():
    if server_running():
        print("SKIP a Mime is running already. Close Claude Code first.")
        return 2
    results = []

    def check(name, ok, detail=""):
        results.append(ok)
        print(("OK   " if ok else "FAIL ") + name + (f"  - {detail}" if not ok or detail else ""), flush=True)

    before = user32.GetForegroundWindow()
    if len(sys.argv) > 1 and not sys.argv[1].startswith("--"):
        rust.PROGRAMS["in front"] = Path(sys.argv[1]).resolve()
    else:
        rust.build_for_tests()
        rust.PROGRAMS["in front"] = rust.TEST_EXE
    os.environ["MIME_TEST_BUTTONS"] = str(rust.ROOT / "scratch" / "test-settings-buttons.json")
    rust.write_config({"preview": "hotkey_only", "allow": []})
    mime = rust.Running("in front")
    yours, front = start_your_program()
    try:
        mime.call("list_windows")
        if not front:
            print("SKIP the test window didn't open")
            return 2

        def come_to_front():
            user32.SetForegroundWindow(w.HWND(front))
            time.sleep(0.4)
            return user32.GetForegroundWindow() == front

        tries = 0
        while not come_to_front() and tries < 40:    # (Windows allows it once nobody has typed for a while)
            tries += 1
            time.sleep(0.5)
        if user32.GetForegroundWindow() != front:
            print("SKIP the test window may not come to the front (is somebody using the PC?)")
            return 2
        where = cursor()

        def look(when):
            found = settings_windows(mime)
            check(f"{when}: the settings window is there", len(found) == 1, f"{len(found)} found")
            if not found:
                return None
            hwnd = found[0]
            check(f"{when}: it is in front of your program", is_above(hwnd, front))
            check(f"{when}: it is all on the main screen", is_on_main_screen(hwnd),
                  f"{win32.window_rect(hwnd)} in {main_work_area()}")
            check(f"{when}: your program still has the keyboard", user32.GetForegroundWindow() == front)
            return hwnd

        def press_again():
            come_to_front()
            preview = previews(mime)[0]
            click_at(preview, *rust.preview_button(preview, "Settings"))
            time.sleep(1.0)

        # 1. The first time: the preview comes up (its shortcut), then Settings in it
        press_settings(mime)
        time.sleep(0.5)
        hwnd = look("opened")
        if hwnd:
            # 2. Open already, but behind your windows
            come_to_front()
            user32.SetWindowPos(hwnd, HWND_BOTTOM, 0, 0, 0, 0, NOSIZE | NOMOVE | NOACTIVATE)
            time.sleep(0.3)
            check("(the test put it behind your program)", not is_above(hwnd, front))
            press_again()
            look("behind your program, pressed again")

            # 3. Open already, but moved away from the main screen
            x, y, where_to = somewhere_else()
            user32.SetWindowPos(hwnd, HWND_BOTTOM, x, y, 0, 0, NOSIZE | NOACTIVATE)
            time.sleep(0.3)
            check(f"(the test moved it {where_to})", not is_on_main_screen(hwnd), str(win32.window_rect(hwnd)))
            press_again()
            look(f"{where_to}, pressed again")
        check("the mouse pointer didn't move", cursor() == where, f"{where} -> {cursor()}")
    finally:
        mime.process.kill()
        if before:
            user32.SetForegroundWindow(w.HWND(before))
        for hwnd in [h for h in win32.top_level_windows() if win32.window_text(h) == YOUR_PROGRAM]:
            win32.post_message(hwnd, 0x0010, 0, 0)   # WM_CLOSE: the real Python ends with its window
        try:
            yours.wait(5)
        except subprocess.TimeoutExpired:
            yours.kill()
    print(f"\n{sum(results)} of {len(results)} checks passed")
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
