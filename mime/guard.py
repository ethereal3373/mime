"""
guard.py - proves that an action did not touch the user's cursor, keyboard
or front window. (Tested version from spike/guard.py, moved into the package.)

    with Guard(target_hwnd) as guard:
        do_the_action()
    if guard.tool_violations: ...   # the tool broke the rules -> stop

While the action runs, it watches:
  1. "injected" mouse/keyboard events - created by a program, never by
     hands. Any during an action = the TOOL broke the rules.
     (Only the flag is checked; which key was pressed is never read.)
  2. front-window changes, and which program the new front window belongs
     to. The target's own program coming to the front = the TOOL did it.
     Another program coming to the front = maybe the USER.
  3. cursor position and keyboard focus before/after (informational).
"""

import ctypes
import threading
import time
from ctypes import wintypes

from .win32 import user32, kernel32, ULONG_PTR, LRESULT, WM_QUIT, thread_and_process, process_name

WH_KEYBOARD_LL, WH_MOUSE_LL = 13, 14
LLKHF_INJECTED, LLMHF_INJECTED = 0x10, 0x01
EVENT_SYSTEM_FOREGROUND = 0x0003


class _MSLLHOOKSTRUCT(ctypes.Structure):
    _fields_ = [("pt", wintypes.POINT), ("mouseData", wintypes.DWORD), ("flags", wintypes.DWORD),
                ("time", wintypes.DWORD), ("dwExtraInfo", ULONG_PTR)]


class _KBDLLHOOKSTRUCT(ctypes.Structure):
    _fields_ = [("vkCode", wintypes.DWORD), ("scanCode", wintypes.DWORD), ("flags", wintypes.DWORD),
                ("time", wintypes.DWORD), ("dwExtraInfo", ULONG_PTR)]


class _GUITHREADINFO(ctypes.Structure):
    _fields_ = [("cbSize", wintypes.DWORD), ("flags", wintypes.DWORD),
                ("hwndActive", wintypes.HWND), ("hwndFocus", wintypes.HWND),
                ("hwndCapture", wintypes.HWND), ("hwndMenuOwner", wintypes.HWND),
                ("hwndMoveSize", wintypes.HWND), ("hwndCaret", wintypes.HWND),
                ("rcCaret", wintypes.RECT)]


_HOOKPROC = ctypes.WINFUNCTYPE(LRESULT, ctypes.c_int, wintypes.WPARAM, wintypes.LPARAM)
_WINEVENTPROC = ctypes.WINFUNCTYPE(None, wintypes.HANDLE, wintypes.DWORD, wintypes.HWND,
                                   wintypes.LONG, wintypes.LONG, wintypes.DWORD, wintypes.DWORD)
user32.SetWindowsHookExW.argtypes = [ctypes.c_int, _HOOKPROC, wintypes.HINSTANCE, wintypes.DWORD]
user32.SetWindowsHookExW.restype = wintypes.HHOOK
user32.CallNextHookEx.argtypes = [wintypes.HHOOK, ctypes.c_int, wintypes.WPARAM, wintypes.LPARAM]
user32.CallNextHookEx.restype = LRESULT
user32.UnhookWindowsHookEx.argtypes = [wintypes.HHOOK]
user32.SetWinEventHook.argtypes = [wintypes.DWORD, wintypes.DWORD, wintypes.HMODULE, _WINEVENTPROC,
                                   wintypes.DWORD, wintypes.DWORD, wintypes.DWORD]
user32.SetWinEventHook.restype = wintypes.HANDLE
user32.UnhookWinEvent.argtypes = [wintypes.HANDLE]
user32.GetGUIThreadInfo.argtypes = [wintypes.DWORD, ctypes.POINTER(_GUITHREADINFO)]
kernel32.GetModuleHandleW.argtypes = [wintypes.LPCWSTR]
kernel32.GetModuleHandleW.restype = wintypes.HMODULE


def snapshot():
    """Cursor position, front window and keyboard focus right now."""
    point = wintypes.POINT()
    user32.GetCursorPos(ctypes.byref(point))
    info = _GUITHREADINFO()
    info.cbSize = ctypes.sizeof(info)
    user32.GetGUIThreadInfo(0, ctypes.byref(info))
    return {"cursor": (point.x, point.y),
            "foreground": user32.GetForegroundWindow() or 0,
            "focus": info.hwndFocus or 0}


class _Watcher(threading.Thread):
    """Helper thread: installs the hooks and counts events (needs its own
    message loop, because Windows delivers hook events through messages)."""

    def __init__(self):
        super().__init__(daemon=True)
        self.injected_mouse = 0
        self.injected_keys = 0
        self.foreground_changes = []        # (hwnd, process id)
        self.ready = threading.Event()
        self.error = None
        self.thread_id = None
        # Keep the callbacks alive while Windows may call them.
        self._mouse_proc = _HOOKPROC(self._on_mouse)
        self._key_proc = _HOOKPROC(self._on_key)
        self._fg_proc = _WINEVENTPROC(self._on_foreground)

    def _on_mouse(self, code, wparam, lparam):
        if code >= 0 and ctypes.cast(lparam, ctypes.POINTER(_MSLLHOOKSTRUCT)).contents.flags & LLMHF_INJECTED:
            self.injected_mouse += 1
        return user32.CallNextHookEx(None, code, wparam, lparam)

    def _on_key(self, code, wparam, lparam):
        if code >= 0 and ctypes.cast(lparam, ctypes.POINTER(_KBDLLHOOKSTRUCT)).contents.flags & LLKHF_INJECTED:
            self.injected_keys += 1
        return user32.CallNextHookEx(None, code, wparam, lparam)

    def _on_foreground(self, hook, event, hwnd, id_object, id_child, thread, event_time):
        self.foreground_changes.append((hwnd or 0, thread_and_process(hwnd)[1] if hwnd else 0))

    def run(self):
        self.thread_id = kernel32.GetCurrentThreadId()
        module = kernel32.GetModuleHandleW(None)
        hooks = (user32.SetWindowsHookExW(WH_MOUSE_LL, self._mouse_proc, module, 0),
                 user32.SetWindowsHookExW(WH_KEYBOARD_LL, self._key_proc, module, 0))
        fg_hook = user32.SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND,
                                         None, self._fg_proc, 0, 0, 0)
        if not (all(hooks) and fg_hook):
            self.error = f"could not install hooks (Windows error {ctypes.get_last_error()})"
        self.ready.set()
        msg = wintypes.MSG()
        while user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            user32.TranslateMessage(ctypes.byref(msg))
            user32.DispatchMessageW(ctypes.byref(msg))
        for hook in hooks:
            if hook:
                user32.UnhookWindowsHookEx(hook)
        if fg_hook:
            user32.UnhookWinEvent(fg_hook)

    def stop(self):
        user32.PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0)
        self.join(timeout=2)


class Guard:
    """Watch one action aimed at 'target_hwnd' (see module docstring)."""

    SETTLE_SECONDS = 0.3   # wait a moment after the action for late events

    def __init__(self, target_hwnd, target_pid=None):
        """target_pid: watch a whole program instead (e.g. our own, for the preview)."""
        self.target_hwnd = target_hwnd
        self.target_pid = target_pid or thread_and_process(target_hwnd)[1]
        self.before = self.after = None
        self.watcher = None

    def __enter__(self):
        self.watcher = _Watcher()
        self.watcher.start()
        self.watcher.ready.wait(timeout=2)
        if self.watcher.error:
            raise RuntimeError(self.watcher.error)
        self.before = snapshot()
        return self

    def __exit__(self, *error):
        time.sleep(self.SETTLE_SECONDS)
        self.after = snapshot()
        self.watcher.stop()
        return False

    @property
    def tool_violations(self):
        """Rule breaks that the tool certainly caused."""
        w = self.watcher
        found = []
        if w.injected_mouse:
            found.append(f"{w.injected_mouse} fake mouse event(s)")
        if w.injected_keys:
            found.append(f"{w.injected_keys} fake keyboard event(s)")
        own = [h for h, pid in w.foreground_changes if pid == self.target_pid]
        if own:
            found.append(f"the target's program came to the front {len(own)} time(s)")
        return found

    @property
    def maybe_user(self):
        """Changes probably caused by the user (allowed, only reported)."""
        found = []
        others = {pid for h, pid in self.watcher.foreground_changes if pid != self.target_pid}
        if others:
            names = ", ".join(sorted(process_name(pid) for pid in others))
            found.append(f"another program came to the front ({names})")
        if self.before["cursor"] != self.after["cursor"]:
            found.append("the cursor moved (no fake mouse events, so it was the user)")
        return found

    def summary(self):
        if self.tool_violations:
            return "guard: FAIL - " + "; ".join(self.tool_violations)
        text = "guard: PASS (no fake input, target did not come to the front)"
        if self.maybe_user:
            text += " - note: " + "; ".join(self.maybe_user)
        return text
