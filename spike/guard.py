"""
guard.py - the "proof" checker for Second Screen.

Hard rule of the project: the tool must NEVER move your cursor, press
keys for you, or steal the foreground window. This file is how we PROVE it.

Wrap any agent action like this:

    with Guard("click Save in Notepad") as g:
        do_the_action()
    print(g.report())

While the action runs, the Guard watches three things:

  1. Fake ("injected") mouse and keyboard events.
     Windows marks every mouse/keyboard event that a program creates
     (with SendInput, mouse_event, keybd_event...) with an "injected" flag.
     Your real hands never produce that flag. So if we count even ONE
     injected event during an action, the tool cheated: FAIL.
     We only count the flag - we never look at WHICH key was pressed.

  2. Foreground window changes.
     Windows tells us every time the foreground window changes, even if it
     changes and comes back very quickly. Any change during an action: FAIL.
     (So during tests, don't switch windows yourself.)

  3. Cursor position and keyboard focus, before vs after.
     If these changed but nothing was injected, it was probably YOU
     (you are allowed to keep using your mouse!), so this is only a WARNING.

Only uses the Python standard library (ctypes talks directly to Windows).

Run it on its own for a self-test:
    python spike\\guard.py               -> quiet test, should PASS
    python spike\\guard.py --alarm-test  -> proves the alarm works, should FAIL
"""

import ctypes
import sys
import threading
import time
from ctypes import wintypes

# --- Talking to Windows ------------------------------------------------------
# ctypes lets Python call functions inside Windows DLLs (user32.dll etc.).
user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)

# Ask Windows for real pixel coordinates, even on monitors with scaling
# (125%, 150%...). Without this, cursor positions could be "fake" scaled values.
# -4 means "per-monitor DPI aware, version 2". If it fails we just carry on.
try:
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
except (AttributeError, OSError):
    pass

# Some Windows types that ctypes.wintypes doesn't define for us.
LRESULT = ctypes.c_ssize_t      # a number the size of a pointer
ULONG_PTR = ctypes.c_size_t     # an unsigned number the size of a pointer

# Numbers taken from the Windows documentation.
WH_KEYBOARD_LL = 13             # "low-level keyboard hook"
WH_MOUSE_LL = 14                # "low-level mouse hook"
LLKHF_INJECTED = 0x10           # keyboard event was created by a program
LLMHF_INJECTED = 0x01           # mouse event was created by a program
EVENT_SYSTEM_FOREGROUND = 0x0003  # "the foreground window changed"
WINEVENT_OUTOFCONTEXT = 0x0000  # deliver those events to our own thread
WM_QUIT = 0x0012                # message that ends a message loop


# --- Structures: Python versions of the "records" Windows hands us ----------
class MSLLHOOKSTRUCT(ctypes.Structure):
    """What Windows tells a mouse hook about one mouse event."""
    _fields_ = [
        ("pt", wintypes.POINT),
        ("mouseData", wintypes.DWORD),
        ("flags", wintypes.DWORD),       # <- the "injected" flag lives here
        ("time", wintypes.DWORD),
        ("dwExtraInfo", ULONG_PTR),
    ]


class KBDLLHOOKSTRUCT(ctypes.Structure):
    """What Windows tells a keyboard hook about one key event."""
    _fields_ = [
        ("vkCode", wintypes.DWORD),      # which key - we NEVER read this
        ("scanCode", wintypes.DWORD),
        ("flags", wintypes.DWORD),       # <- the "injected" flag lives here
        ("time", wintypes.DWORD),
        ("dwExtraInfo", ULONG_PTR),
    ]


class GUITHREADINFO(ctypes.Structure):
    """Which window is active / has keyboard focus right now."""
    _fields_ = [
        ("cbSize", wintypes.DWORD),
        ("flags", wintypes.DWORD),
        ("hwndActive", wintypes.HWND),
        ("hwndFocus", wintypes.HWND),
        ("hwndCapture", wintypes.HWND),
        ("hwndMenuOwner", wintypes.HWND),
        ("hwndMoveSize", wintypes.HWND),
        ("hwndCaret", wintypes.HWND),
        ("rcCaret", wintypes.RECT),
    ]


# "Callback" types: Python functions that WINDOWS will call when something happens.
HOOKPROC = ctypes.WINFUNCTYPE(LRESULT, ctypes.c_int, wintypes.WPARAM, wintypes.LPARAM)
WINEVENTPROC = ctypes.WINFUNCTYPE(
    None, wintypes.HANDLE, wintypes.DWORD, wintypes.HWND,
    wintypes.LONG, wintypes.LONG, wintypes.DWORD, wintypes.DWORD,
)

# Tell ctypes the exact argument types, so 64-bit values aren't cut in half.
user32.SetWindowsHookExW.argtypes = [ctypes.c_int, HOOKPROC, wintypes.HINSTANCE, wintypes.DWORD]
user32.SetWindowsHookExW.restype = wintypes.HHOOK
user32.CallNextHookEx.argtypes = [wintypes.HHOOK, ctypes.c_int, wintypes.WPARAM, wintypes.LPARAM]
user32.CallNextHookEx.restype = LRESULT
user32.UnhookWindowsHookEx.argtypes = [wintypes.HHOOK]
user32.SetWinEventHook.argtypes = [
    wintypes.DWORD, wintypes.DWORD, wintypes.HMODULE, WINEVENTPROC,
    wintypes.DWORD, wintypes.DWORD, wintypes.DWORD,
]
user32.SetWinEventHook.restype = wintypes.HANDLE
user32.UnhookWinEvent.argtypes = [wintypes.HANDLE]
user32.GetForegroundWindow.restype = wintypes.HWND
user32.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.GetGUIThreadInfo.argtypes = [wintypes.DWORD, ctypes.POINTER(GUITHREADINFO)]
user32.PostThreadMessageW.argtypes = [wintypes.DWORD, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.GetMessageW.argtypes = [ctypes.POINTER(wintypes.MSG), wintypes.HWND, wintypes.UINT, wintypes.UINT]
kernel32.GetModuleHandleW.argtypes = [wintypes.LPCWSTR]
kernel32.GetModuleHandleW.restype = wintypes.HMODULE
kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
kernel32.OpenProcess.restype = wintypes.HANDLE
kernel32.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD,
                                                 wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
kernel32.CloseHandle.argtypes = [wintypes.HANDLE]


# --- Part 1: a "photo" of the current state ---------------------------------
def window_title(hwnd):
    """Return a window's title bar text (kept in memory only, never saved)."""
    buffer = ctypes.create_unicode_buffer(256)
    user32.GetWindowTextW(hwnd, buffer, 256)
    return buffer.value


def process_id(hwnd):
    """Return the id of the program (process) that owns a window."""
    pid = wintypes.DWORD()
    user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    return pid.value


def process_name(pid):
    """Return the program file name (like 'chrome.exe') of a process id.
    Only the file name - nothing about what the program shows."""
    PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
    handle = kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
    if not handle:
        return "?"
    try:
        size = wintypes.DWORD(260)
        buffer = ctypes.create_unicode_buffer(260)
        if kernel32.QueryFullProcessImageNameW(handle, 0, buffer, ctypes.byref(size)):
            return buffer.value.rsplit("\\", 1)[-1]
        return "?"
    finally:
        kernel32.CloseHandle(handle)


def snapshot():
    """Record cursor position, foreground window and keyboard focus right now."""
    point = wintypes.POINT()
    user32.GetCursorPos(ctypes.byref(point))

    info = GUITHREADINFO()
    info.cbSize = ctypes.sizeof(GUITHREADINFO)
    # Thread id 0 means "whatever thread owns the foreground window".
    user32.GetGUIThreadInfo(0, ctypes.byref(info))

    foreground = user32.GetForegroundWindow()
    return {
        "cursor": (point.x, point.y),
        "foreground": foreground or 0,
        "foreground_title": window_title(foreground),
        "focus": info.hwndFocus or 0,
    }


# --- Part 2: a background watcher ---------------------------------------------
class _Watcher(threading.Thread):
    """
    A helper thread that installs the hooks and counts events.

    Windows only delivers hook events to a thread that is running a
    "message loop" (a loop that keeps asking Windows "anything for me?").
    That's why this needs its own thread.
    """

    def __init__(self):
        super().__init__(daemon=True)  # daemon: never keeps Python alive on exit
        self.injected_mouse = 0
        self.injected_keys = 0
        self.foreground_changes = []   # list of (time, window handle, process id)
        self.ready = threading.Event()
        self.error = None
        self.thread_id = None
        # Keep references to the callbacks, otherwise Python could delete
        # them while Windows still wants to call them (that would crash).
        self._mouse_proc = HOOKPROC(self._on_mouse)
        self._key_proc = HOOKPROC(self._on_key)
        self._fg_proc = WINEVENTPROC(self._on_foreground)

    # These three are called BY WINDOWS. They must be quick: Windows waits
    # for them before your real mouse/keyboard event continues.
    def _on_mouse(self, n_code, w_param, l_param):
        if n_code >= 0:
            event = ctypes.cast(l_param, ctypes.POINTER(MSLLHOOKSTRUCT)).contents
            if event.flags & LLMHF_INJECTED:
                self.injected_mouse += 1
        # Always pass the event on, so your mouse keeps working normally.
        return user32.CallNextHookEx(None, n_code, w_param, l_param)

    def _on_key(self, n_code, w_param, l_param):
        if n_code >= 0:
            event = ctypes.cast(l_param, ctypes.POINTER(KBDLLHOOKSTRUCT)).contents
            if event.flags & LLKHF_INJECTED:
                self.injected_keys += 1   # we count it; we never read the key
        return user32.CallNextHookEx(None, n_code, w_param, l_param)

    def _on_foreground(self, hook, event, hwnd, id_object, id_child, thread, event_time):
        # Remember WHICH program the new front window belongs to (its process
        # id), right now - a popup may already be gone when we check later.
        self.foreground_changes.append((time.time(), hwnd or 0, process_id(hwnd)))

    def run(self):
        self.thread_id = kernel32.GetCurrentThreadId()
        module = kernel32.GetModuleHandleW(None)
        mouse_hook = user32.SetWindowsHookExW(WH_MOUSE_LL, self._mouse_proc, module, 0)
        key_hook = user32.SetWindowsHookExW(WH_KEYBOARD_LL, self._key_proc, module, 0)
        fg_hook = user32.SetWinEventHook(
            EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND,
            None, self._fg_proc, 0, 0, WINEVENT_OUTOFCONTEXT,
        )
        if not (mouse_hook and key_hook and fg_hook):
            self.error = f"could not install hooks (Windows error {ctypes.get_last_error()})"
        self.ready.set()

        # The message loop. GetMessageW waits (using ~0% CPU) until Windows has
        # something for us; it returns 0 when it receives WM_QUIT.
        msg = wintypes.MSG()
        while user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            user32.TranslateMessage(ctypes.byref(msg))
            user32.DispatchMessageW(ctypes.byref(msg))

        # Clean up: always remove the hooks again.
        if mouse_hook:
            user32.UnhookWindowsHookEx(mouse_hook)
        if key_hook:
            user32.UnhookWindowsHookEx(key_hook)
        if fg_hook:
            user32.UnhookWinEvent(fg_hook)

    def stop(self):
        user32.PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0)
        self.join(timeout=2)


# --- Part 3: the Guard you actually use ---------------------------------------
class Guard:
    """Use with 'with Guard("name"):' around one agent action."""

    # After the action we wait a moment, so late events still get counted.
    SETTLE_SECONDS = 0.3

    def __init__(self, action_name, target_hwnd=None):
        self.action_name = action_name
        # The window the action is aimed at (optional). If THIS window comes
        # to the front, we know for sure the action caused it.
        self.target_hwnd = target_hwnd
        self.target_pid = process_id(target_hwnd) if target_hwnd else None
        self.before = None
        self.after = None
        self.watcher = None

    def __enter__(self):
        self.watcher = _Watcher()
        self.watcher.start()
        self.watcher.ready.wait(timeout=2)
        if self.watcher.error:
            raise RuntimeError(self.watcher.error)
        self.before = snapshot()
        return self

    def __exit__(self, exc_type, exc_value, traceback):
        time.sleep(self.SETTLE_SECONDS)
        self.after = snapshot()
        self.watcher.stop()
        return False  # don't hide errors raised by the action itself

    @property
    def problems(self):
        """Things that break the hard rules -> the action FAILS."""
        w = self.watcher
        found = []
        if w.injected_mouse:
            found.append(f"{w.injected_mouse} injected mouse event(s)")
        if w.injected_keys:
            found.append(f"{w.injected_keys} injected keyboard event(s)")
        if w.foreground_changes:
            to_target = sum(1 for _, hwnd, _ in w.foreground_changes
                            if self.target_hwnd and hwnd == self.target_hwnd)
            to_target_app = sum(1 for _, hwnd, pid in w.foreground_changes
                                if self.target_pid and pid == self.target_pid
                                and hwnd != self.target_hwnd)
            others = len(w.foreground_changes) - to_target - to_target_app
            names = sorted({process_name(pid) for _, _, pid in w.foreground_changes})
            found.append(
                f"foreground window changed {len(w.foreground_changes)} time(s): "
                f"{to_target} to the target window, {to_target_app} to another window "
                f"of the target's program, {others} to other programs (maybe you) "
                f"[programs: {', '.join(names)}]"
            )
        if self.before["foreground"] != self.after["foreground"]:
            found.append("a different window is in front than before")
        return found

    @property
    def warnings(self):
        """Changes with no injected input behind them -> probably you."""
        found = []
        if self.before["cursor"] != self.after["cursor"]:
            found.append(
                f"cursor moved {self.before['cursor']} -> {self.after['cursor']} "
                "(no injected events, so probably your own hand)"
            )
        if self.before["focus"] != self.after["focus"]:
            found.append("keyboard focus moved inside the front window (probably you)")
        return found

    @property
    def passed(self):
        return not self.problems

    def report(self):
        verdict = "PASS" if self.passed else "FAIL"
        lines = [f"[{verdict}] {self.action_name}"]
        lines += [f"    problem: {p}" for p in self.problems]
        lines += [f"    warning: {w}" for w in self.warnings]
        return "\n".join(lines)


# --- Self-test ------------------------------------------------------------------
def _send_harmless_fake_key():
    """
    ALARM TEST ONLY: create ONE fake keyboard event: "release the F24 key".
    F24 doesn't exist on normal keyboards and was never pressed, so no app
    reacts to it - but Windows still marks it as injected, so the Guard MUST
    catch it. The real tool will never do this.
    (We first tried "move the mouse by 0 pixels", but Windows silently
    drops that event, so the hook never saw it.)
    """
    class MOUSEINPUT(ctypes.Structure):  # only here so the union has the right size
        _fields_ = [("dx", wintypes.LONG), ("dy", wintypes.LONG),
                    ("mouseData", wintypes.DWORD), ("dwFlags", wintypes.DWORD),
                    ("time", wintypes.DWORD), ("dwExtraInfo", ULONG_PTR)]

    class KEYBDINPUT(ctypes.Structure):
        _fields_ = [("wVk", wintypes.WORD), ("wScan", wintypes.WORD),
                    ("dwFlags", wintypes.DWORD), ("time", wintypes.DWORD),
                    ("dwExtraInfo", ULONG_PTR)]

    class _UNION(ctypes.Union):
        _fields_ = [("mi", MOUSEINPUT), ("ki", KEYBDINPUT)]

    class INPUT(ctypes.Structure):
        _fields_ = [("type", wintypes.DWORD), ("u", _UNION)]

    VK_F24 = 0x87
    KEYEVENTF_KEYUP = 0x0002
    fake = INPUT(type=1)  # 1 = keyboard
    fake.u.ki = KEYBDINPUT(VK_F24, 0, KEYEVENTF_KEYUP, 0, 0)
    sent = user32.SendInput(1, ctypes.byref(fake), ctypes.sizeof(INPUT))
    if sent != 1:
        raise OSError(f"SendInput failed (Windows error {ctypes.get_last_error()})")


if __name__ == "__main__":
    if "--alarm-test" in sys.argv:
        print("Alarm test: sending ONE harmless fake key release (F24)...")
        with Guard("alarm test (should FAIL)") as g:
            _send_harmless_fake_key()
    else:
        print("Quiet test: doing nothing for 5 seconds.")
        print("Feel free to move your mouse and type - that is NOT the tool's fault.")
        with Guard("quiet test (should PASS)") as g:
            time.sleep(5)
    print(g.report())
