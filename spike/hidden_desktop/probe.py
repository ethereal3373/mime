"""probe.py - spike: a pretend game that tries every way games read input.

    probe.py <seconds> <result.json> [--window] [--grab] [--no-mouse-hook]

It only COUNTS input (how many, never which key or where). --window: show a
window (used on the invisible desktop only). --grab: also try to take the
front, the way a pushy program would.
"""
import ctypes
import json
import sys
import time
from ctypes import wintypes as W

user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32")
PROC = ctypes.WINFUNCTYPE(ctypes.c_ssize_t, ctypes.c_int, W.WPARAM, W.LPARAM)
user32.CreateWindowExW.restype = W.HWND
user32.CreateWindowExW.argtypes = [W.DWORD, W.LPCWSTR, W.LPCWSTR, W.DWORD] + [ctypes.c_int] * 4 + [W.HWND, W.HANDLE, W.HANDLE, W.LPVOID]
user32.SetWindowsHookExW.restype = W.HANDLE
user32.SetWindowsHookExW.argtypes = [ctypes.c_int, PROC, W.HANDLE, W.DWORD]
user32.CallNextHookEx.restype = ctypes.c_ssize_t
user32.CallNextHookEx.argtypes = [W.HANDLE, ctypes.c_int, W.WPARAM, W.LPARAM]
user32.UnhookWindowsHookEx.argtypes = [W.HANDLE]
user32.GetAsyncKeyState.restype = ctypes.c_short
user32.GetForegroundWindow.restype = W.HWND
user32.SetForegroundWindow.argtypes = user32.BringWindowToTop.argtypes = [W.HWND]
kernel32.GetModuleHandleW.restype = W.HANDLE


class RAWINPUTDEVICE(ctypes.Structure):
    _fields_ = [("page", W.USHORT), ("usage", W.USHORT), ("flags", W.DWORD), ("target", W.HWND)]


def main():
    seconds, result_file = float(sys.argv[1]), sys.argv[2]
    counts = dict.fromkeys(("polled_key_presses", "polled_mouse_buttons", "cursor_moves_seen", "raw_input",
                            "key_hook", "mouse_hook", "messages_key", "messages_mouse"), 0)
    visible = "--window" in sys.argv
    window = user32.CreateWindowExW(0, "STATIC", "Mime probe", 0x10CF0000 if visible else 0, 60, 60, 500, 300,
                                    None if visible else W.HWND(-3), None, None, None)     # -3: never shown

    def hook(name):
        def seen(code, wparam, lparam):
            if code >= 0:
                counts[name] += 1
            return user32.CallNextHookEx(None, code, wparam, lparam)
        return PROC(seen)
    callbacks = [hook("key_hook"), hook("mouse_hook")]
    module = kernel32.GetModuleHandleW(None)
    hooks = [user32.SetWindowsHookExW(13, callbacks[0], module, 0)]
    if "--no-mouse-hook" not in sys.argv:               # (left out for long runs: it can slow the mouse a little)
        hooks.append(user32.SetWindowsHookExW(14, callbacks[1], module, 0))
    devices = (RAWINPUTDEVICE * 2)((1, 6, 0x100, window), (1, 2, 0x100, window))      # even when not in front
    raw_ok = bool(user32.RegisterRawInputDevices(devices, 2, ctypes.sizeof(RAWINPUTDEVICE)))
    down, place, message, grabs = set(), None, W.MSG(), []
    end, next_grab = time.time() + seconds, time.time() + 2
    while time.time() < end:
        while user32.PeekMessageW(ctypes.byref(message), None, 0, 0, 1):
            kind = message.message
            if kind == 0x00FF:
                counts["raw_input"] += 1
            elif 0x100 <= kind <= 0x108:
                counts["messages_key"] += 1
            elif 0x200 <= kind <= 0x20E:
                counts["messages_mouse"] += 1
            user32.DispatchMessageW(ctypes.byref(message))
        for key in range(1, 255):
            if user32.GetAsyncKeyState(key) & 0x8000:
                if key not in down:
                    down.add(key)
                    if key in (1, 2, 4, 5, 6):
                        counts["polled_mouse_buttons"] += 1
                    elif key not in (16, 17, 18):            # Shift/Ctrl/Alt are also reported as left/right
                        counts["polled_key_presses"] += 1
            else:
                down.discard(key)
        point = W.POINT()
        if user32.GetCursorPos(ctypes.byref(point)):
            now = (point.x, point.y)
            counts["cursor_moves_seen"] += place is not None and now != place
            place = now
        if "--grab" in sys.argv and time.time() > next_grab:
            next_grab += 1.5
            user32.ShowWindow(W.HWND(window), 5)
            grabs.append(bool(user32.SetForegroundWindow(window)) | bool(user32.BringWindowToTop(window)) << 1)
            user32.SwitchToThisWindow(W.HWND(window), True)
            user32.FlashWindow(W.HWND(window), True)
        time.sleep(0.002)
    for handle in hooks:
        user32.UnhookWindowsHookEx(handle)
    with open(result_file, "w", encoding="utf-8") as file:
        json.dump({**counts, "hooks_installed": [bool(h) for h in hooks], "raw_registered": raw_ok,
                   "cursor_readable": place is not None, "grab_answers": grabs}, file)


main()
