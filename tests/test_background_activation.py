"""
test_background_activation.py - a window the user has left must NOT come to
the front when Mime clicks or types into it.

Each program remembers which of its windows is "active"; when the user
switches to another program, that is cleared. A click into a text field
makes the field take the keyboard focus, which activates its window, and a
program activating itself is allowed to take the front. Up to v0.9.0 the
guard caught that (and stopped everything), but the window still jumped.
Since v0.9.1 Mime first makes the window active inside its own program,
quietly, on the program's behalf (Actions._make_active_quietly).

The test opens fresh windows in exactly that state (a classic Windows text
box, made by this test on a helper thread, shown without activating) and
checks, for a click, typing and a key:
  - the window was NOT active inside its program before;
  - the action's guard says PASS;
  - the test window is not in front afterwards, and no fake input at all (a
    second guard watches around everything, the preparation included); you
    moving the cursor or switching windows is only noted, like the guard does;
  - the window is active inside its program afterwards.

The test's own windows belong to python.exe, which Mime never allows: so
for this test only, the allow check accepts exactly these windows. All the
other checks (minimized, Chromium...) and the guard run as always.

Run:  .venv\\Scripts\\python.exe -m tests.test_background_activation
"""

import ctypes
import json
import sys
import threading
import time
from ctypes import wintypes
from pathlib import Path

from tests.support import win32
from mime.actions import Actions
from tests.support.guard import Guard, _GUITHREADINFO
from mime.safety import Safety
from mime.win32 import user32, kernel32

WS_OVERLAPPEDWINDOW, WS_CHILD, WS_VISIBLE, WS_VSCROLL = 0x00CF0000, 0x40000000, 0x10000000, 0x00200000
ES_MULTILINE, ES_AUTOVSCROLL = 0x0004, 0x0040
SW_SHOWNOACTIVATE = 4
CONFIG = Path(__file__).resolve().parent.parent / "scratch" / "test-background-config.json"

user32.CreateWindowExW.argtypes = [wintypes.DWORD, wintypes.LPCWSTR, wintypes.LPCWSTR, wintypes.DWORD,
                                   ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                                   wintypes.HWND, wintypes.HMENU, wintypes.HINSTANCE, wintypes.LPVOID]
user32.CreateWindowExW.restype = wintypes.HWND
user32.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
user32.DestroyWindow.argtypes = [wintypes.HWND]


class FreshWindow(threading.Thread):
    """A window with a text box on its own thread (= like its own program):
    never active inside that thread, shown without coming to the front."""

    def __init__(self, title):
        super().__init__(daemon=True)
        self.title, self.window, self.field = title, None, None
        self.ready = threading.Event()

    def run(self):
        self.thread_id = kernel32.GetCurrentThreadId()
        # The built-in "#32770" class (dialog) needs no window procedure of ours.
        self.window = user32.CreateWindowExW(0, "#32770", self.title, WS_OVERLAPPEDWINDOW,
                                             240, 240, 520, 360, None, None, None, None)
        self.field = user32.CreateWindowExW(0, "EDIT", "Line one\r\nLine two",
                                            WS_CHILD | WS_VISIBLE | WS_VSCROLL | ES_MULTILINE | ES_AUTOVSCROLL,
                                            0, 0, 500, 300, self.window, None, None, None)
        user32.ShowWindow(self.window, SW_SHOWNOACTIVATE)
        self.ready.set()
        message = wintypes.MSG()
        while user32.GetMessageW(ctypes.byref(message), None, 0, 0) > 0:
            user32.TranslateMessage(ctypes.byref(message))
            user32.DispatchMessageW(ctypes.byref(message))
        user32.DestroyWindow(self.window)

    def close(self):
        user32.PostThreadMessageW(self.thread_id, win32.WM_QUIT, 0, 0)
        self.join(timeout=2)


def active_inside_its_program(hwnd):
    info = _GUITHREADINFO()
    info.cbSize = ctypes.sizeof(info)
    thread, _ = win32.thread_and_process(hwnd)
    return bool(user32.GetGUIThreadInfo(thread, ctypes.byref(info))) and info.hwndActive == hwnd


def cursor():
    point = wintypes.POINT()
    user32.GetCursorPos(ctypes.byref(point))
    return point.x, point.y


def main():
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(json.dumps({"allow": []}), encoding="utf-8")
    safety = Safety(CONFIG)
    actions = Actions(safety)
    results = []

    def record(name, ok, detail=""):
        results.append((name, ok, detail))

    tries = [("click", lambda a, h: a.click(h, 200, 150)),
             ("type_text", lambda a, h: a.type_text(h, " typed by Mime")),
             ("press_keys", lambda a, h: a.press_keys(h, "end"))]
    front, mouse = user32.GetForegroundWindow(), cursor()
    for name, action in tries:
        window = FreshWindow(f"Mime background test ({name})")
        window.start()
        window.ready.wait(2)
        time.sleep(0.3)
        hwnd = window.window
        safety.check = lambda h, allowed=hwnd: None if h == allowed else (_ for _ in ()).throw(
            RuntimeError("only the test window"))
        try:
            before = active_inside_its_program(hwnd)
            with Guard(hwnd) as outside:            # around everything, the preparation included
                try:
                    message = action(actions, hwnd)
                except Exception as error:           # e.g. Violation: the window jumped
                    message = f"{type(error).__name__}: {error}"
            record(f"{name}: the window was NOT active inside its program before", not before)
            record(f"{name}: guard PASS", "guard: PASS" in message, message[:160])
            record(f"{name}: active inside its program afterwards", active_inside_its_program(hwnd))
            now_front = user32.GetForegroundWindow()
            record(f"{name}: the test window is not in front afterwards", now_front != hwnd)
            if now_front != front:      # another window, not the test's: the user switched
                print(f"note: the front window changed during '{name}' - not to the test window, so by you")
                front = now_front
            if cursor() != mouse:        # no fake mouse events (checked below), so it was the user
                print(f"note: the cursor moved during '{name}' - by you (the guards saw no fake mouse events)")
                mouse = cursor()
            record(f"{name}: no fake input around the whole action", not outside.watcher.injected_mouse
                   and not outside.watcher.injected_keys, outside.summary())
        finally:
            window.close()
    record("not stopped at the end", not safety.stopped.is_set())

    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail and not ok else ""))
    failed = sum(1 for _, ok, _ in results if not ok)
    print(f"\nRESULT: {len(results) - failed}/{len(results)} OK")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
