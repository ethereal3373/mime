"""
win32.py - the small set of Windows functions the tool needs, in one place.

Everything here talks to Windows through ctypes (part of Python itself).
Nothing here sends real mouse or keyboard input: there is deliberately no
SendInput, mouse_event, keybd_event or SetCursorPos in this file.
"""

import ctypes
from ctypes import wintypes

user32 = ctypes.WinDLL("user32", use_last_error=True)
kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
gdi32 = ctypes.WinDLL("gdi32", use_last_error=True)

# Real pixel coordinates even on monitors with scaling (125 %, 150 %...).
# -4 = "per-monitor DPI aware, version 2". Must run before any window code.
try:
    user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
except (AttributeError, OSError):
    pass

LRESULT = ctypes.c_ssize_t
ULONG_PTR = ctypes.c_size_t

# --- Message numbers (from the Windows documentation) ----------------------
WM_SETTEXT = 0x000C
WM_GETTEXT = 0x000D
WM_GETTEXTLENGTH = 0x000E
WM_KEYDOWN = 0x0100
WM_KEYUP = 0x0101
WM_CHAR = 0x0102
WM_VSCROLL = 0x0115
WM_HSCROLL = 0x0114
WM_MOUSEMOVE = 0x0200
WM_LBUTTONDOWN = 0x0201
WM_LBUTTONUP = 0x0202
WM_LBUTTONDBLCLK = 0x0203
WM_RBUTTONDOWN = 0x0204
WM_RBUTTONUP = 0x0205
WM_MOUSEWHEEL = 0x020A
WM_HOTKEY = 0x0312
WM_QUIT = 0x0012
EM_SETSEL = 0x00B1
EM_REPLACESEL = 0x00C2
MK_LBUTTON = 0x0001
MK_RBUTTON = 0x0002
SB_LINEUP, SB_LINEDOWN = 0, 1
WHEEL_DELTA = 120

# --- Function signatures (so 64-bit values aren't cut in half) -------------
WNDENUMPROC = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)

user32.EnumWindows.argtypes = [WNDENUMPROC, wintypes.LPARAM]
user32.EnumChildWindows.argtypes = [wintypes.HWND, WNDENUMPROC, wintypes.LPARAM]
user32.GetWindowTextW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.IsWindow.argtypes = [wintypes.HWND]
user32.IsWindowVisible.argtypes = [wintypes.HWND]
user32.IsIconic.argtypes = [wintypes.HWND]
user32.GetWindowRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
user32.GetClientRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT)]
user32.ScreenToClient.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.POINT)]
user32.ChildWindowFromPointEx.argtypes = [wintypes.HWND, wintypes.POINT, wintypes.UINT]
user32.ChildWindowFromPointEx.restype = wintypes.HWND
user32.GetAncestor.argtypes = [wintypes.HWND, wintypes.UINT]
user32.GetAncestor.restype = wintypes.HWND
user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
user32.GetForegroundWindow.restype = wintypes.HWND
user32.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.SendMessageTimeoutW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM,
                                       wintypes.LPARAM, wintypes.UINT, wintypes.UINT,
                                       ctypes.POINTER(ULONG_PTR)]
user32.SendMessageTimeoutW.restype = LRESULT
user32.GetDC.argtypes = [wintypes.HWND]
user32.GetDC.restype = wintypes.HDC
user32.ReleaseDC.argtypes = [wintypes.HWND, wintypes.HDC]
user32.PrintWindow.argtypes = [wintypes.HWND, wintypes.HDC, wintypes.UINT]
user32.AttachThreadInput.argtypes = [wintypes.DWORD, wintypes.DWORD, wintypes.BOOL]
user32.SetActiveWindow.argtypes = [wintypes.HWND]
user32.SetActiveWindow.restype = wintypes.HWND
user32.LockSetForegroundWindow.argtypes = [wintypes.UINT]
user32.GetKeyboardState.argtypes = [ctypes.POINTER(ctypes.c_ubyte)]
user32.SetKeyboardState.argtypes = [ctypes.POINTER(ctypes.c_ubyte)]
user32.MapVirtualKeyW.argtypes = [wintypes.UINT, wintypes.UINT]
user32.MapVirtualKeyW.restype = wintypes.UINT
user32.RegisterHotKey.argtypes = [wintypes.HWND, ctypes.c_int, wintypes.UINT, wintypes.UINT]
user32.UnregisterHotKey.argtypes = [wintypes.HWND, ctypes.c_int]
user32.GetMessageW.argtypes = [ctypes.POINTER(wintypes.MSG), wintypes.HWND, wintypes.UINT, wintypes.UINT]
user32.PeekMessageW.argtypes = [ctypes.POINTER(wintypes.MSG), wintypes.HWND, wintypes.UINT,
                                wintypes.UINT, wintypes.UINT]
user32.PostThreadMessageW.argtypes = [wintypes.DWORD, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.MessageBeep.argtypes = [wintypes.UINT]
user32.MonitorFromWindow.argtypes = [wintypes.HWND, wintypes.DWORD]
user32.MonitorFromWindow.restype = wintypes.HANDLE
gdi32.CreateCompatibleDC.argtypes = [wintypes.HDC]
gdi32.CreateCompatibleDC.restype = wintypes.HDC
gdi32.CreateCompatibleBitmap.argtypes = [wintypes.HDC, ctypes.c_int, ctypes.c_int]
gdi32.CreateCompatibleBitmap.restype = wintypes.HBITMAP
gdi32.SelectObject.argtypes = [wintypes.HDC, wintypes.HGDIOBJ]
gdi32.SelectObject.restype = wintypes.HGDIOBJ
gdi32.DeleteObject.argtypes = [wintypes.HGDIOBJ]
gdi32.DeleteDC.argtypes = [wintypes.HDC]
gdi32.GetDIBits.argtypes = [wintypes.HDC, wintypes.HBITMAP, wintypes.UINT, wintypes.UINT,
                            ctypes.c_void_p, ctypes.c_void_p, wintypes.UINT]
kernel32.GetCurrentThreadId.restype = wintypes.DWORD
kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
kernel32.OpenProcess.restype = wintypes.HANDLE
kernel32.QueryFullProcessImageNameW.argtypes = [wintypes.HANDLE, wintypes.DWORD,
                                                 wintypes.LPWSTR, ctypes.POINTER(wintypes.DWORD)]
kernel32.CloseHandle.argtypes = [wintypes.HANDLE]


# --- Small helpers -------------------------------------------------------------
def make_lparam(x, y):
    """Pack two 16-bit coordinates into one number (low = x, high = y)."""
    return ((y & 0xFFFF) << 16) | (x & 0xFFFF)


def window_text(hwnd):
    """A window's title (or a control's text), read with GetWindowTextW."""
    buffer = ctypes.create_unicode_buffer(512)
    user32.GetWindowTextW(hwnd, buffer, 512)
    return buffer.value


def class_name(hwnd):
    buffer = ctypes.create_unicode_buffer(256)
    user32.GetClassNameW(hwnd, buffer, 256)
    return buffer.value


def thread_and_process(hwnd):
    """(thread id, process id) that own a window."""
    pid = wintypes.DWORD()
    thread = user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
    return thread, pid.value


def process_path(pid):
    """Full program path of a process, e.g. 'C:\\Windows\\System32\\notepad.exe' ('?' if unknown)."""
    handle = kernel32.OpenProcess(0x1000, False, pid)   # QUERY_LIMITED_INFORMATION
    if not handle:
        return "?"
    try:
        size = wintypes.DWORD(1024)
        buffer = ctypes.create_unicode_buffer(1024)
        if kernel32.QueryFullProcessImageNameW(handle, 0, buffer, ctypes.byref(size)):
            return buffer.value
        return "?"
    finally:
        kernel32.CloseHandle(handle)


def process_name(pid):
    """Program file name of a process, e.g. 'notepad.exe' ('?' if unknown)."""
    return process_path(pid).rsplit("\\", 1)[-1]


def window_rect(hwnd):
    """(left, top, right, bottom) of a window, in screen pixels."""
    rect = wintypes.RECT()
    user32.GetWindowRect(hwnd, ctypes.byref(rect))
    return rect.left, rect.top, rect.right, rect.bottom


def top_level_windows():
    """Handles of all visible top-level windows, front to back."""
    found = []

    @WNDENUMPROC
    def collect(hwnd, _):
        if user32.IsWindowVisible(hwnd):
            found.append(hwnd)
        return True

    user32.EnumWindows(collect, 0)
    return found


def child_windows(parent):
    """Handles of ALL child windows inside 'parent' (any depth)."""
    found = []

    @WNDENUMPROC
    def collect(hwnd, _):
        found.append(hwnd)
        return True

    user32.EnumChildWindows(parent, collect, 0)
    return found


def deepest_child_at(top, screen_x, screen_y):
    """The innermost visible child window of 'top' under a screen point.

    Unlike WindowFromPoint this ignores whatever OTHER window may cover the
    point on screen: it only looks inside 'top'. Returns (hwnd, client_x,
    client_y), the coordinates being relative to that child window."""
    CWP_SKIPINVISIBLE, CWP_SKIPTRANSPARENT = 0x0001, 0x0004
    current = top
    while True:
        point = wintypes.POINT(screen_x, screen_y)
        user32.ScreenToClient(current, ctypes.byref(point))
        child = user32.ChildWindowFromPointEx(current, point,
                                              CWP_SKIPINVISIBLE | CWP_SKIPTRANSPARENT)
        if not child or child == current:
            return current, point.x, point.y
        current = child


def send_message(hwnd, message, wparam=0, lparam=0, timeout_ms=2000):
    """SendMessage with a time limit, so a frozen app can't freeze us.
    Returns the window's answer, or None if it didn't answer in time."""
    result = ULONG_PTR()
    SMTO_ABORTIFHUNG = 0x0002
    ok = user32.SendMessageTimeoutW(hwnd, message, wparam, lparam,
                                    SMTO_ABORTIFHUNG, timeout_ms, ctypes.byref(result))
    return result.value if ok else None


def post_message(hwnd, message, wparam=0, lparam=0):
    """PostMessage; raises PermissionError if Windows refuses (e.g. the app
    runs as administrator and we don't - Windows then blocks our messages)."""
    if not user32.PostMessageW(hwnd, message, wparam, lparam):
        error = ctypes.get_last_error()
        if error == 5:   # ERROR_ACCESS_DENIED
            raise PermissionError("Windows blocked the message (the app probably runs as administrator)")
        raise OSError(f"PostMessage failed (Windows error {error})")


def control_text(hwnd):
    """Read a control's whole text with WM_GETTEXT (works across programs)."""
    length = send_message(hwnd, WM_GETTEXTLENGTH)
    if length is None:
        return None
    buffer = ctypes.create_unicode_buffer(length + 1)
    send_message(hwnd, WM_GETTEXT, length + 1, ctypes.addressof(buffer))
    return buffer.value
