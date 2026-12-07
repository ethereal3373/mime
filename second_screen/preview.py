"""
preview.py - a small window that shows the AGENT's screen, live (Stage 4).

What you see: the virtual monitor, scaled down to fit the window, refreshed
5 times per second while the agent works, and once per second when it has
done nothing for a while (each picture costs about 10 ms of CPU, so this
saves most of the work while you just leave the preview open). The picture goes straight from the screen into the
window (StretchBlt) and is never saved anywhere.

It is careful with your work:
  - it opens WITHOUT taking the keyboard focus from your app;
  - clicking it doesn't take the focus either (WS_EX_NOACTIVATE), so later
    you can press its stop button while you keep typing elsewhere;
  - while it is minimized it stops refreshing: 0 % CPU.

On top of the picture:
  - a yellow ring where the agent last acted (click, typing, scroll, keys),
    with what it did, for a few seconds;
  - a strip with Running/STOPPED and a red STOP button (same as Ctrl+Alt+F12).

Try it on its own:
    .venv\\Scripts\\python.exe -m second_screen.preview
"""

import ctypes
import threading
import time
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


BAR_HEIGHT = 40                  # the strip at the bottom: status text + stop button
BUTTON_WIDTH = 190
CURSOR_SECONDS = 4.0             # how long the agent's cursor stays visible after an action
ACTIVE_SECONDS = 10.0            # after an action: refresh fast for this long
SLOW_INTERVAL_MS = 1000          # otherwise: one picture per second
RED, GREY, WHITE, YELLOW = 0x003030D0, 0x00505050, 0x00FFFFFF, 0x0000D7FF   # 0x00BBGGRR
WM_LBUTTONDOWN, WM_MOUSEACTIVATE, MA_NOACTIVATE = 0x0201, 0x0021, 3
PS_SOLID, NULL_BRUSH = 0, 5
DT_LEFT, DT_END_ELLIPSIS = 0x0, 0x8000

gdi32.CreatePen.argtypes = [ctypes.c_int, ctypes.c_int, wintypes.COLORREF]
gdi32.CreatePen.restype = wintypes.HANDLE
gdi32.GetStockObject.argtypes = [ctypes.c_int]
gdi32.GetStockObject.restype = wintypes.HANDLE
gdi32.Ellipse.argtypes = [wintypes.HDC, ctypes.c_int, ctypes.c_int, ctypes.c_int, ctypes.c_int]
gdi32.CreateFontW.argtypes = [ctypes.c_int] * 5 + [wintypes.DWORD] * 8 + [wintypes.LPCWSTR]
gdi32.CreateFontW.restype = wintypes.HANDLE


class Preview:
    """The preview window. run() blocks (message loop); start() runs it in a thread.

    safety   - if given, the window shows Running/STOPPED and has a STOP button
    activity - if given, the agent's last action is drawn as a yellow ring
    """

    def __init__(self, config_path=None, fps=5, size=(640, 420), safety=None, activity=None):
        self.config_path = config_path
        self.safety = safety
        self.activity = activity
        self.interval_ms = max(50, 1000 // fps)        # while the agent works
        self.timer_ms = None                            # the timer's interval right now
        self.size = size
        self.hwnd = None
        self.frames = 0                     # pictures drawn so far (for tests)
        self.paused = False                 # True while minimized
        self.button = (0, 0, 0, 0)          # where the stop button is (client pixels)
        self.ready = threading.Event()
        self.monitor = agent_monitor(config_path)
        self._brushes = {color: gdi32.CreateSolidBrush(color) for color in (BACKGROUND, RED, GREY)}
        self._pen = gdi32.CreatePen(PS_SOLID, 3, YELLOW)
        self._font = gdi32.CreateFontW(-15, 0, 0, 0, 600, 0, 0, 0, 1, 0, 0, 5, 0, "Segoe UI")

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
        self._set_timer()
        if self.activity:
            self.activity.listeners.append(self.wake)
        self.ready.set()
        msg = wintypes.MSG()
        while user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            user32.TranslateMessage(ctypes.byref(msg))
            user32.DispatchMessageW(ctypes.byref(msg))

    def close(self):
        if self.hwnd:
            win32.post_message(self.hwnd, WM_CLOSE)

    def wake(self):
        """The agent just acted: refresh now and fast (called from the actions' thread)."""
        hwnd = self.hwnd
        if hwnd and user32.IsWindow(hwnd):
            user32.PostMessageW(hwnd, WM_TIMER, TIMER_ID, 0)

    def _wanted_interval(self):
        latest = self.activity.latest if self.activity else None
        active = latest and time.monotonic() - latest[3] < ACTIVE_SECONDS
        return self.interval_ms if active else max(self.interval_ms, SLOW_INTERVAL_MS)

    def _set_timer(self):
        """(Re)start the refresh timer if its interval should change."""
        wanted = self._wanted_interval()
        if wanted != self.timer_ms:
            user32.SetTimer(self.hwnd, TIMER_ID, wanted, None)   # same id: replaces the old timer
            self.timer_ms = wanted

    def _title(self):
        if self.monitor:
            return f"Second Screen - agent screen ({self.monitor['device'].lstrip(chr(92) + '.')})"
        return "Second Screen - no agent screen"

    # --- messages from Windows -------------------------------------------------------------
    def _on_message(self, hwnd, message, wparam, lparam):
        if message == WM_TIMER:
            if self.paused:
                return 0                                     # minimized: a late wake-up does nothing
            user32.InvalidateRect(hwnd, None, False)         # "please repaint"
            self._set_timer()                                # fast while the agent works, else slow
            return 0
        if message == WM_PAINT:
            self._paint(hwnd)
            return 0
        if message == WM_ERASEBKGND:
            return 1                                         # we paint everything: no flicker
        if message == WM_MOUSEACTIVATE:
            return MA_NOACTIVATE                             # a click must not take the focus
        if message == WM_LBUTTONDOWN:
            x, y = lparam & 0xFFFF, (lparam >> 16) & 0xFFFF
            left, top, right, bottom = self.button
            if self.safety and left <= x < right and top <= y < bottom and not self.safety.stopped.is_set():
                self.safety.stop("with the preview's STOP button")
                user32.InvalidateRect(hwnd, None, False)
            return 0
        if message == WM_SIZE:
            minimized = wparam == SIZE_MINIMIZED
            if minimized and not self.paused:
                user32.KillTimer(hwnd, TIMER_ID)             # nothing to show: no work at all
                self.timer_ms = None
            elif not minimized and self.paused:
                self.paused = False
                self._set_timer()
            self.paused = minimized
            return 0
        if message == WM_DISPLAYCHANGE:                      # monitors changed: look again
            self.monitor = agent_monitor(self.config_path)
            return 0
        if message == WM_DESTROY:
            user32.KillTimer(hwnd, TIMER_ID)
            if self.activity and self.wake in self.activity.listeners:
                self.activity.listeners.remove(self.wake)
            _previews.pop(hwnd, None)
            for handle in (*self._brushes.values(), self._pen, self._font):
                gdi32.DeleteObject(handle)                   # give the drawing tools back
            user32.PostQuitMessage(0)
            return 0
        return user32.DefWindowProcW(hwnd, message, wparam, lparam)

    # --- drawing --------------------------------------------------------------------------------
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
        old_bitmap = gdi32.SelectObject(buffer_dc, bitmap)
        old_font = gdi32.SelectObject(buffer_dc, self._font)
        user32.FillRect(buffer_dc, ctypes.byref(client), self._brushes[BACKGROUND])
        gdi32.SetBkMode(buffer_dc, 1)                        # transparent text background
        bar = BAR_HEIGHT if self.safety else 0
        picture = wintypes.RECT(0, 0, width, max(1, height - bar))
        m = self.monitor
        if m:
            scale = min(picture.right / m["width"], picture.bottom / m["height"])
            w, h = int(m["width"] * scale), int(m["height"] * scale)
            x, y = (picture.right - w) // 2, (picture.bottom - h) // 2
            screen_dc = user32.GetDC(None)                   # the whole desktop, all monitors
            gdi32.SetStretchBltMode(buffer_dc, HALFTONE)     # smooth when shrinking
            gdi32.SetBrushOrgEx(buffer_dc, 0, 0, None)
            gdi32.StretchBlt(buffer_dc, x, y, w, h, screen_dc, m["x"], m["y"], m["width"], m["height"],
                             SRCCOPY)
            user32.ReleaseDC(None, screen_dc)
            self._draw_agent_cursor(buffer_dc, m, scale, x, y)
            self.frames += 1
        else:
            gdi32.SetTextColor(buffer_dc, 0x00DDDDDD)
            user32.DrawTextW(buffer_dc, "No agent screen (virtual monitor not found)", -1,
                             ctypes.byref(picture), DT_CENTER | DT_VCENTER | DT_SINGLELINE)
        if bar:
            self._draw_bar(buffer_dc, width, height)
        gdi32.BitBlt(window_dc, 0, 0, width, height, buffer_dc, 0, 0, SRCCOPY)
        gdi32.SelectObject(buffer_dc, old_font)
        gdi32.SelectObject(buffer_dc, old_bitmap)
        gdi32.DeleteObject(bitmap)
        gdi32.DeleteDC(buffer_dc)
        user32.EndPaint(hwnd, ctypes.byref(paint))

    def agent_point(self):
        """(what, screen x, screen y, seconds ago) of the last action, if recent."""
        latest = self.activity.latest if self.activity else None
        if not latest:
            return None
        what, x, y, when = latest
        age = time.monotonic() - when
        return (what, x, y, age) if age <= CURSOR_SECONDS else None

    def _draw_agent_cursor(self, dc, m, scale, offset_x, offset_y):
        point = self.agent_point()
        if not point:
            return
        what, sx, sy, _ = point
        if not (m["x"] <= sx < m["x"] + m["width"] and m["y"] <= sy < m["y"] + m["height"]):
            return                                           # not on the agent screen
        x = offset_x + int((sx - m["x"]) * scale)
        y = offset_y + int((sy - m["y"]) * scale)
        old_pen = gdi32.SelectObject(dc, self._pen)
        old_brush = gdi32.SelectObject(dc, gdi32.GetStockObject(NULL_BRUSH))
        gdi32.Ellipse(dc, x - 11, y - 11, x + 12, y + 12)    # a yellow ring...
        gdi32.Ellipse(dc, x - 2, y - 2, x + 3, y + 3)        # ...with a dot in the middle
        gdi32.SelectObject(dc, old_brush)
        gdi32.SelectObject(dc, old_pen)
        gdi32.SetTextColor(dc, YELLOW)
        label = wintypes.RECT(x + 16, y - 10, x + 216, y + 12)
        user32.DrawTextW(dc, what, -1, ctypes.byref(label), DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS)

    def _draw_bar(self, dc, width, height):
        stopped = self.safety.stopped.is_set()
        top = height - BAR_HEIGHT
        self.button = (width - BUTTON_WIDTH - 6, top + 5, width - 6, height - 5)
        button = wintypes.RECT(*self.button)
        user32.FillRect(dc, ctypes.byref(button), self._brushes[GREY if stopped else RED])
        gdi32.SetTextColor(dc, WHITE)
        user32.DrawTextW(dc, "STOPPED" if stopped else "STOP  (Ctrl+Alt+F12)", -1, ctypes.byref(button),
                         DT_CENTER | DT_VCENTER | DT_SINGLELINE)
        if stopped:
            status = "STOPPED - the agent can do nothing until the tool restarts"
        else:
            point = self.agent_point()
            status = f"Running - last action: {point[0]}" if point else "Running - agent idle"
        text = wintypes.RECT(10, top, button.left - 10, height)
        user32.DrawTextW(dc, status, -1, ctypes.byref(text), DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS)


class PreviewControl:
    """Shows and hides the preview inside the server. Hidden = the window and
    its thread are gone completely (0 % CPU)."""

    def __init__(self, **preview_args):
        self.preview_args = preview_args
        self.preview = None
        self.lock = threading.Lock()

    @property
    def is_open(self):
        preview = self.preview
        return bool(preview and preview.hwnd and user32.IsWindow(preview.hwnd))

    def show(self):
        with self.lock:
            if not self.is_open:
                self.preview = Preview(**self.preview_args)
                self.preview.start()

    def hide(self):
        with self.lock:
            if self.is_open:
                self.preview.close()

    def toggle(self):
        if self.is_open:
            self.hide()
        else:
            self.show()


if __name__ == "__main__":
    from .safety import Safety
    Preview(safety=Safety()).run()
