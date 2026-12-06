"""
test_guard.py - checks the package's Guard still works.

  1. quiet:  do nothing        -> must PASS
  2. alarm:  ONE harmless fake key release (F24, a key normal keyboards
             don't have, never pressed) -> must FAIL with 1 fake key event.
             This is the only place in the project that creates fake input,
             and only to prove the alarm rings.

Run:  .venv\\Scripts\\python.exe -m tests.test_guard
"""

import ctypes
import sys
import time
from ctypes import wintypes

from second_screen.guard import Guard
from second_screen.win32 import user32, ULONG_PTR


def send_harmless_f24_release():
    class KEYBDINPUT(ctypes.Structure):
        _fields_ = [("wVk", wintypes.WORD), ("wScan", wintypes.WORD), ("dwFlags", wintypes.DWORD),
                    ("time", wintypes.DWORD), ("dwExtraInfo", ULONG_PTR)]

    class MOUSEINPUT(ctypes.Structure):   # only so the union has the right size
        _fields_ = [("dx", wintypes.LONG), ("dy", wintypes.LONG), ("mouseData", wintypes.DWORD),
                    ("dwFlags", wintypes.DWORD), ("time", wintypes.DWORD), ("dwExtraInfo", ULONG_PTR)]

    class _U(ctypes.Union):
        _fields_ = [("ki", KEYBDINPUT), ("mi", MOUSEINPUT)]

    class INPUT(ctypes.Structure):
        _fields_ = [("type", wintypes.DWORD), ("u", _U)]

    fake = INPUT(type=1)
    fake.u.ki = KEYBDINPUT(0x87, 0, 0x0002, 0, 0)   # VK_F24, KEYEVENTF_KEYUP
    if user32.SendInput(1, ctypes.byref(fake), ctypes.sizeof(INPUT)) != 1:
        raise OSError("SendInput failed")


def main():
    target = user32.GetDesktopWindow()   # any window will do as the "target" here
    with Guard(target) as quiet:
        time.sleep(1)
    with Guard(target) as alarm:
        send_harmless_f24_release()
    ok = not quiet.tool_violations and alarm.tool_violations == ["1 fake keyboard event(s)"]
    print("quiet:", quiet.summary())
    print("alarm:", alarm.summary())
    print("RESULT:", "OK" if ok else "BROKEN")
    return 0 if ok else 1


if __name__ == "__main__":
    sys.exit(main())
