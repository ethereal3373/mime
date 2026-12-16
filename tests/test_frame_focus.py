"""
test_frame_focus.py - moving or resizing Mime's windows by their frame doesn't
take the keyboard away from the program you work in.

Windows itself activates a window whose title bar is pressed, also one that
refuses the focus in every other way. A program in the background isn't allowed
to come to the front, but a real click gives that right, so here a small test
window in front passes it on to Mime (AllowSetForegroundWindow): otherwise this
test would pass for the wrong reason. The presses are posted messages: no real
mouse or keyboard input.

HANDS OFF: its own test window comes to the front for some seconds. Afterwards
the window that was in front is in front again.
Run:  .venv\\Scripts\\python.exe -m tests.test_frame_focus [another mime.exe]
"""

import ctypes
import os
import sys
import time
import tkinter
from ctypes import wintypes as w
from pathlib import Path

from tests.support import win32
from tests.support.server import server_running
from tests.support import server as rust
from tests.test_settings_window import press_settings
from tests.test_watch import previews

user32 = ctypes.WinDLL("user32")                 # (our own copy: mime.win32 has its own types)
user32.GetForegroundWindow.restype = w.HWND
user32.GetAncestor.restype = w.HWND
NCLBUTTONDOWN, LBUTTONUP, CANCELMODE = 0x00A1, 0x0202, 0x001F
TITLE_BAR, RIGHT_EDGE, CORNER = 2, 11, 17


class GuiThread(ctypes.Structure):
    _fields_ = [("cbSize", w.DWORD), ("flags", w.DWORD), ("active", w.HWND), ("focus", w.HWND), ("capture", w.HWND),
                ("menu", w.HWND), ("moving", w.HWND), ("caret", w.HWND), ("place", w.RECT)]


def is_active(hwnd):
    """Does this window think that it is the active one?"""
    info = GuiThread(cbSize=ctypes.sizeof(GuiThread))
    user32.GetGUIThreadInfo(win32.thread_and_process(hwnd)[0], ctypes.byref(info))
    return info.active == hwnd


def cursor():
    point = w.POINT()
    user32.GetCursorPos(ctypes.byref(point))
    return point.x, point.y


def wait(window, seconds):
    end = time.time() + seconds
    while time.time() < end:
        window.update()
        time.sleep(0.01)


def main():
    if server_running():
        print("SKIP a Mime is running already. Close Claude Code first.")
        return 2
    results = []

    def check(name, ok, detail=""):
        results.append(ok)
        print(("OK   " if ok else "FAIL ") + name + (f"  - {detail}" if not ok or detail else ""), flush=True)

    before = user32.GetForegroundWindow()
    if len(sys.argv) > 1:
        rust.SERVERS["frame"] = [str(Path(sys.argv[1]).resolve()), "serve"]
    else:
        rust.build_for_tests()
        rust.SERVERS["frame"] = [str(rust.TEST_EXE), "serve"]
    os.environ["MIME_TEST_BUTTONS"] = str(rust.ROOT / "scratch" / "test-settings-buttons.json")
    rust.write_config({"preview": "hotkey_only", "allow": []})
    mime = rust.Running("frame")
    mine = tkinter.Tk()
    mine.title("Mime frame test: in front")
    mine.geometry("320x120+200+200")
    try:
        mime.call("list_windows")
        settings = press_settings(mime)
        windows = {"preview": previews(mime)[0]} | ({"settings": settings[0]} if settings else {})
        mine.update()
        front = user32.GetAncestor(mine.winfo_id(), 2)

        def come_to_front():
            user32.SetForegroundWindow(w.HWND(front))
            wait(mine, 0.4)
            return user32.GetForegroundWindow() == front

        tries = 0
        while not come_to_front() and tries < 40:    # (Windows allows it once nobody has typed for a while)
            tries += 1
            wait(mine, 0.5)
        if user32.GetForegroundWindow() != front:
            print("SKIP the test window may not come to the front (is somebody using the PC?)")
            return 2
        where = cursor()
        for name, hwnd in windows.items():
            for part, hit in (("title bar", TITLE_BAR), ("right edge", RIGHT_EDGE), ("corner", CORNER)):
                allowed = come_to_front() and bool(user32.AllowSetForegroundWindow(mime.process.pid))
                left, top, right, bottom = win32.window_rect(hwnd)
                x, y = {"title bar": ((left + right) // 2, top + 15), "right edge": (right - 4, (top + bottom) // 2),
                        "corner": (right - 4, bottom - 4)}[part]
                seen = []
                for message in (NCLBUTTONDOWN, LBUTTONUP, CANCELMODE):
                    win32.post_message(hwnd, message, hit if message == NCLBUTTONDOWN else 0,
                                       win32.make_lparam(x, y) if message == NCLBUTTONDOWN else 0)
                    wait(mine, 0.4)
                    seen.append((user32.GetForegroundWindow() == front, not is_active(hwnd)))
                check(f"{name}, {part}: your program stays in front and keeps the keyboard",
                      allowed and all(a and b for a, b in seen), f"(still in front, not active) {seen}, right passed on: {allowed}")
        if len(sys.argv) < 2:                    # (another mime.exe ignores the posted click on Settings)
            check("the settings window was there too", "settings" in windows)
        check("the mouse pointer didn't move", cursor() == where, f"{where} -> {cursor()}")

        # The taskbar and Alt+Tab: there the user does want the window
        allowed = come_to_front() and bool(user32.AllowSetForegroundWindow(mime.process.pid))
        user32.SetForegroundWindow(w.HWND(windows["preview"]))
        wait(mine, 0.5)
        check("chosen on the taskbar, it does come to the front", user32.GetForegroundWindow() == windows["preview"])
        come_to_front()
    finally:
        mime.process.kill()
        if before:
            user32.SetForegroundWindow(w.HWND(before))
        mine.destroy()
    print(f"\n{sum(results)} of {len(results)} checks passed")
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
