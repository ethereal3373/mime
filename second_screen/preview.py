"""
preview.py - a small window that shows the AGENT's screen, live (Stage 4).

What you see: the virtual monitor, scaled down to fit the window, refreshed
a few times per second. The picture goes straight from the screen into the
window (StretchBlt) and is never saved anywhere.

It is careful with your work:
  - it opens WITHOUT taking the keyboard focus from your app;
  - clicking it doesn't take the focus either (WS_EX_NOACTIVATE), so later
    you can press its stop button while you keep typing elsewhere;
  - while it is minimized it stops refreshing: 0 % CPU.

Try it on its own:
    .venv\\Scripts\\python.exe -m second_screen.preview
"""

import ctypes
import threading
from ctypes import wintypes

from . import win32
from .monitors import agent_monitor
from .win32 import user32, gdi32, kernel32, LRESULT

WNDPROC = ctypes.WINFUNCTYPE(LRESULT, wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM)

WM_DESTROY, WM_SIZE, WM_PAINT, WM_CLOSE = 0x0002, 0x0005, 0x000F, 0x0010
WM_ERASEBKGND, WM_TIMER, WM_DISPLAYCHANGE = 0x0014, 0x0113, 0x007E
SIZE_MINIMIZED = 1
WS_OVERLAPPEDWINDOW = 0x00CF0000
WS_EX_NOACTIVATE, WS_EX_APPWINDOW = 0x08000000, 0x00040000
SW_SHOWNOACTIVATE = 4
SRCCOPY, HALFTONE = 0x00CC0020, 4
DT_CENTER, DT_VCENTER, DT_SINGLELINE = 0x1, 0x4, 0x20
IDC_ARROW = 32512
TIMER_ID = 1
BACKGROUND = 0x00202020          # dark grey (0x00BBGGRR)


class WNDCLASSW(ctypes.Structure):
    _fields_ = [("style", wintypes.UINT), ("lpfnWndProc", WNDPROC), ("cbClsExtra", ctypes.c_int),
                ("cbWndExtra", ctypes.c_int), ("hInstance", wintypes.HINSTANCE),
                ("hIcon", wintypes.HICON), ("hCursor", wintypes.HANDLE),
                ("hbrBackground", wintypes.HBRUSH), ("lpszMenuName", wintypes.LPCWSTR),
                ("lpszClassName", wintypes.LPCWSTR)]


class PAINTSTRUCT(ctypes.Structure):
    _fields_ = [("hdc", wintypes.HDC), ("fErase", wintypes.BOOL), ("rcPaint", wintypes.RECT),
                ("fRestore", wintypes.BOOL), ("fIncUpdate", wintypes.BOOL),
                ("rgbReserved", ctypes.c_byte * 32)]


user32.DefWindowProcW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.DefWindowProcW.restype = LRESULT
user32.RegisterClassW.argtypes = [ctypes.POINTER(WNDCLASSW)]
user32.CreateWindowExW.argtypes = [wintypes.DWORD, wintypes.LPCWSTR, wintypes.LPCWSTR, wintypes.DWORD,
                                   ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                                   wintypes.HWND, wintypes.HMENU, wintypes.HINSTANCE, wintypes.LPVOID]
user32.CreateWindowExW.restype = wintypes.HWND
user32.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
user32.BeginPaint.argtypes = [wintypes.HWND, ctypes.POINTER(PAINTSTRUCT)]
user32.BeginPaint.restype = wintypes.HDC
user32.EndPaint.argtypes = [wintypes.HWND, ctypes.POINTER(PAINTSTRUCT)]
user32.InvalidateRect.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.RECT), wintypes.BOOL]
user32.SetTimer.argtypes = [wintypes.HWND, ctypes.c_size_t, wintypes.UINT, wintypes.LPVOID]
user32.KillTimer.argtypes = [wintypes.HWND, ctypes.c_size_t]
user32.FillRect.argtypes = [wintypes.HDC, ctypes.POINTER(wintypes.RECT), wintypes.HBRUSH]
user32.DrawTextW.argtypes = [wintypes.HDC, wintypes.LPCWSTR, ctypes.c_int,
                             ctypes.POINTER(wintypes.RECT), wintypes.UINT]
user32.LoadCursorW.argtypes = [wintypes.HINSTANCE, wintypes.LPVOID]
user32.LoadCursorW.restype = wintypes.HANDLE
user32.TranslateMessage.argtypes = [ctypes.POINTER(wintypes.MSG)]
user32.DispatchMessageW.argtypes = [ctypes.POINTER(wintypes.MSG)]
user32.DestroyWindow.argtypes = [wintypes.HWND]
user32.SystemParametersInfoW.argtypes = [wintypes.UINT, wintypes.UINT, wintypes.LPVOID, wintypes.UINT]
gdi32.StretchBlt.argtypes = [wintypes.HDC, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                             wintypes.HDC, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                             wintypes.DWORD]
gdi32.BitBlt.argtypes = [wintypes.HDC, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int,
                         wintypes.HDC, ctypes.c_int, ctypes.c_int, wintypes.DWORD]
gdi32.SetStretchBltMode.argtypes = [wintypes.HDC, ctypes.c_int]
gdi32.SetBrushOrgEx.argtypes = [wintypes.HDC, ctypes.c_int, ctypes.c_int, wintypes.LPVOID]
gdi32.CreateSolidBrush.argtypes = [wintypes.COLORREF]
gdi32.CreateSolidBrush.restype = wintypes.HBRUSH
gdi32.SetTextColor.argtypes = [wintypes.HDC, wintypes.COLORREF]
gdi32.SetBkMode.argtypes = [wintypes.HDC, ctypes.c_int]


# Windows calls ONE function for every window of our class. It looks up which
# Preview object owns the window. (A function per object would go stale: the
# class is registered only once per program.)
_previews = {}


@WNDPROC
def _window_procedure(hwnd, message, wparam, lparam):
    preview = _previews.get(hwnd)
    if preview is None:
        return user32.DefWindowProcW(hwnd, message, wparam, lparam)
    return preview._on_message(hwnd, message, wparam, lparam)


_class_registered = False


class Preview:
    """The preview window. run() blocks (message loop); start() runs it in a thread."""

    def __init__(self, config_path=None, fps=5, size=(640, 400)):
        self.config_path = config_path
        self.interval_ms = max(50, 1000 // fps)
        self.size = size
        self.hwnd = None
        self.frames = 0                     # pictures drawn so far (for tests)
        self.paused = False                 # True while minimized
        self.ready = threading.Event()
        self.monitor = agent_monitor(config_path)
        self._brush = gdi32.CreateSolidBrush(BACKGROUND)

    # --- window lifetime ----------------------------------------------------------------
    def start(self):
        thread = threading.Thread(target=self.run, name="preview", daemon=True)
        thread.start()
        self.ready.wait(5)
        return thread

    def run(self):
        global _class_registered
        instance = kernel32.GetModuleHandleW(None)
        if not _class_registered:
            window_class = WNDCLASSW(lpfnWndProc=_window_procedure, hInstance=instance,
                                     hCursor=user32.LoadCursorW(None, ctypes.c_void_p(IDC_ARROW)),
                                     lpszClassName="SecondScreenPreview")
            user32.RegisterClassW(ctypes.byref(window_class))
            _class_registered = True
        # bottom-right corner of the main screen's free area
        work = wintypes.RECT()
        user32.SystemParametersInfoW(0x0030, 0, ctypes.byref(work), 0)   # SPI_GETWORKAREA
        width, height = self.size
        self.hwnd = user32.CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_APPWINDOW, "SecondScreenPreview", self._title(),
            WS_OVERLAPPEDWINDOW, work.right - width - 16, work.bottom - height - 16, width, height,
            None, None, instance, None)
        _previews[self.hwnd] = self
        user32.ShowWindow(self.hwnd, SW_SHOWNOACTIVATE)      # show, but don't take the focus
        user32.SetTimer(self.hwnd, TIMER_ID, self.interval_ms, None)
        self.ready.set()
        msg = wintypes.MSG()
        while user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            user32.TranslateMessage(ctypes.byref(msg))
            user32.DispatchMessageW(ctypes.byref(msg))

    def close(self):
        if self.hwnd:
            win32.post_message(self.hwnd, WM_CLOSE)

    def _title(self):
        if self.monitor:
            return f"Second Screen - agent screen ({self.monitor['device'].lstrip(chr(92) + '.')})"
        return "Second Screen - no agent screen"

    # --- messages from Windows -------------------------------------------------------------
    def _on_message(self, hwnd, message, wparam, lparam):
        if message == WM_TIMER:
            user32.InvalidateRect(hwnd, None, False)         # "please repaint"
            return 0
        if message == WM_PAINT:
            self._paint(hwnd)
            return 0
        if message == WM_ERASEBKGND:
            return 1                                         # we paint everything: no flicker
        if message == WM_SIZE:
            minimized = wparam == SIZE_MINIMIZED
            if minimized and not self.paused:
                user32.KillTimer(hwnd, TIMER_ID)             # nothing to show: no work at all
            elif not minimized and self.paused:
                user32.SetTimer(hwnd, TIMER_ID, self.interval_ms, None)
            self.paused = minimized
            return 0
        if message == WM_DISPLAYCHANGE:                      # monitors changed: look again
            self.monitor = agent_monitor(self.config_path)
            return 0
        if message == WM_DESTROY:
            user32.KillTimer(hwnd, TIMER_ID)
            _previews.pop(hwnd, None)
            user32.PostQuitMessage(0)
            return 0
        return user32.DefWindowProcW(hwnd, message, wparam, lparam)

    def _paint(self, hwnd):
        paint = PAINTSTRUCT()
        window_dc = user32.BeginPaint(hwnd, ctypes.byref(paint))
        client = wintypes.RECT()
        user32.GetClientRect(hwnd, ctypes.byref(client))
        width, height = client.right, client.bottom
        if width <= 0 or height <= 0:
            user32.EndPaint(hwnd, ctypes.byref(paint))
            return
        # Draw into an invisible buffer first, then copy it in one go (no flicker).
        buffer_dc = gdi32.CreateCompatibleDC(window_dc)
        bitmap = gdi32.CreateCompatibleBitmap(window_dc, width, height)
        old = gdi32.SelectObject(buffer_dc, bitmap)
        user32.FillRect(buffer_dc, ctypes.byref(client), self._brush)
        m = self.monitor
        if m:
            scale = min(width / m["width"], height / m["height"])
            w, h = int(m["width"] * scale), int(m["height"] * scale)
            x, y = (width - w) // 2, (height - h) // 2
            screen_dc = user32.GetDC(None)                   # the whole desktop, all monitors
            gdi32.SetStretchBltMode(buffer_dc, HALFTONE)     # smooth when shrinking
            gdi32.SetBrushOrgEx(buffer_dc, 0, 0, None)
            gdi32.StretchBlt(buffer_dc, x, y, w, h, screen_dc, m["x"], m["y"], m["width"], m["height"],
                             SRCCOPY)
            user32.ReleaseDC(None, screen_dc)
            self.frames += 1
        else:
            gdi32.SetBkMode(buffer_dc, 1)                    # transparent text background
            gdi32.SetTextColor(buffer_dc, 0x00DDDDDD)
            user32.DrawTextW(buffer_dc, "No agent screen (virtual monitor not found)", -1,
                             ctypes.byref(client), DT_CENTER | DT_VCENTER | DT_SINGLELINE)
        gdi32.BitBlt(window_dc, 0, 0, width, height, buffer_dc, 0, 0, SRCCOPY)
        gdi32.SelectObject(buffer_dc, old)
        gdi32.DeleteObject(bitmap)
        gdi32.DeleteDC(buffer_dc)
        user32.EndPaint(hwnd, ctypes.byref(paint))


if __name__ == "__main__":
    Preview().run()
