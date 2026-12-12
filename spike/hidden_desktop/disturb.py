"""disturb.py - spike: does what a rude fullscreen game does to the mouse and screen.

    disturb.py <result.json>

Runs ONLY on the invisible desktop, started by disturb_test.py (hands off).
No fake input: only the calls games use to lock the mouse or change the screen.
"""
import ctypes
import json
import sys
import time
from ctypes import wintypes as W

user32 = ctypes.WinDLL("user32", use_last_error=True)


class DEVMODE(ctypes.Structure):
    _fields_ = [("name", W.WCHAR * 32), ("v", W.WORD), ("dv", W.WORD), ("size", W.WORD), ("extra", W.WORD),
                ("fields", W.DWORD), ("other", ctypes.c_byte * 16), ("c", ctypes.c_short * 5), ("form", W.WCHAR * 32),
                ("log", W.WORD), ("bits", W.DWORD), ("width", W.DWORD), ("height", W.DWORD), ("flags", W.DWORD),
                ("hz", W.DWORD), ("rest", W.DWORD * 8)]


answers = {}
box = W.RECT(100, 100, 300, 300)
answers["lock the mouse in a box"] = bool(user32.ClipCursor(ctypes.byref(box)))
time.sleep(1)
answers["move the mouse"] = bool(user32.SetCursorPos(200, 200))
time.sleep(1)
answers["hide the mouse"] = user32.ShowCursor(False)
time.sleep(1)
mode = DEVMODE(size=ctypes.sizeof(DEVMODE), fields=0x180000, width=1280, height=720)
answers["change the resolution (0 = done)"] = user32.ChangeDisplaySettingsW(ctypes.byref(mode), 4)      # 4: temporary
time.sleep(2)
user32.ChangeDisplaySettingsW(None, 0)
user32.ClipCursor(None)
with open(sys.argv[1], "w", encoding="utf-8") as file:
    json.dump(answers, file)
