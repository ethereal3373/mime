"""
notepad_test.py - Stage 1 feasibility test with Windows 11 Notepad.

Question: can we read, type, click, drag, scroll and capture in Notepad
WITHOUT using your real mouse/keyboard and WITHOUT bringing it to the front?

Every action runs inside a Guard (see guard.py), which FAILS the action if
any fake input was created or the front window changed.

SAFETY: the script only works on a Notepad window that has exactly ONE tab
and NO text when it starts (the empty window you opened for this test).
Before every action it checks the window is still that one and still
contains only our test text. If not, it stops. Your other Notepad windows
and tabs are never touched.

Run (with the project's Python):
    .venv\\Scripts\\python.exe spike\\notepad_test.py
    .venv\\Scripts\\python.exe spike\\notepad_test.py --with-menu   (see below)
You may keep typing in ANOTHER app while it runs.

WHAT WE LEARNED ON THE FIRST RUNS (2026-12-05):
  - UIA ValuePattern.SetValue and UIA ScrollPattern.SetScrollPercent on
    Notepad's text area are FORBIDDEN: each caused 2 fake key presses and a
    change of the front window. The guard caught both, and once real
    keystrokes of the user landed in Notepad. Neither is used by default
    (the UIA scroll test only runs with --with-uia-scroll, to re-check it).
  - WM_CHAR (posted "a key was typed" messages) is UNRELIABLE: ignored in
    2 tries, worked in 2 later tries. Not good enough as the main method.
  - EM_REPLACESEL ("replace the selected text with this text") works in the
    background: typing, special letters and clearing all passed the guard.
  - In short: UIA is safe for READING here; for ACTING, use window messages.
"""

import ctypes
import sys
import time
from ctypes import wintypes

import comtypes.client

from guard import Guard, user32

# --- UI Automation setup ------------------------------------------------------
# UI Automation (UIA) is Windows' accessibility system: it lets programs find
# buttons, text boxes and menus inside other apps and read or operate them.
UIA = comtypes.client.GetModule("UIAutomationCore.dll")
uia = comtypes.client.CreateObject(UIA.CUIAutomation, interface=UIA.IUIAutomation)

# --- Window messages ------------------------------------------------------------
# Every window has a "mailbox". PostMessage drops a message in and returns at
# once; SendMessage waits until the window has handled it. Either way the
# message goes ONLY to that window: your cursor and keyboard aren't involved.
user32.PostMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.SendMessageW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPARAM]
user32.SendMessageW.restype = ctypes.c_ssize_t
user32.GetClassNameW.argtypes = [wintypes.HWND, wintypes.LPWSTR, ctypes.c_int]
user32.IsWindowVisible.argtypes = [wintypes.HWND]
user32.IsIconic.argtypes = [wintypes.HWND]

WM_CHAR = 0x0102
WM_MOUSEMOVE = 0x0200
WM_LBUTTONDOWN = 0x0201
WM_LBUTTONUP = 0x0202
WM_VSCROLL = 0x0115
SB_TOP = 6
SB_BOTTOM = 7
MK_LBUTTON = 0x0001
EM_SETSEL = 0x00B1        # select characters from..to
EM_REPLACESEL = 0x00C2    # replace the selection with a text

MARK = "SECOND-SCREEN TEST"   # our test text always contains this


def make_lparam(x, y):
    """Pack two coordinates into one number, the way Windows expects."""
    return (y << 16) | (x & 0xFFFF)


# --- Finding the allowed window -------------------------------------------------
def find_notepad_windows():
    """Return the handles (hwnd) of all visible Notepad windows."""
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def check(hwnd, _):
        name = ctypes.create_unicode_buffer(256)
        user32.GetClassNameW(hwnd, name, 256)
        if name.value == "Notepad" and user32.IsWindowVisible(hwnd):
            found.append(hwnd)
        return True

    user32.EnumWindows(check, 0)
    return found


def find_by_class(root, class_name):
    """Find all elements inside 'root' with a given UIA class name."""
    condition = uia.CreatePropertyCondition(UIA.UIA_ClassNamePropertyId, class_name)
    elements = root.FindAll(UIA.TreeScope_Descendants, condition)
    return [elements.GetElement(i) for i in range(elements.Length)]


class NotepadTarget:
    """The ONE Notepad window we are allowed to touch."""

    def __init__(self, hwnd):
        self.hwnd = hwnd
        self.root = uia.ElementFromHandle(hwnd)
        self.doc = find_by_class(self.root, "RichEditD2DPT")[0]   # the text area
        self.doc_hwnd = self.doc.CurrentNativeWindowHandle         # its own window
        self.value = self.doc.GetCurrentPattern(UIA.UIA_ValuePatternId).QueryInterface(
            UIA.IUIAutomationValuePattern)   # used ONLY for reading (never SetValue!)
        self.text = self.doc.GetCurrentPattern(UIA.UIA_TextPatternId).QueryInterface(
            UIA.IUIAutomationTextPattern)
        self.scroll = self.doc.GetCurrentPattern(UIA.UIA_ScrollPatternId).QueryInterface(
            UIA.IUIAutomationScrollPattern)

    def tab_count(self):
        return len(find_by_class(self.root, "ListViewItem"))

    def read(self):
        return self.value.CurrentValue or ""

    def check_still_ours(self):
        """Stop everything if this is no longer our empty/test-only window."""
        if user32.IsIconic(self.hwnd):
            raise SystemExit("STOP: the test window is minimized (minimized windows can't be used).")
        if self.tab_count() != 1:
            raise SystemExit("STOP: the test window no longer has exactly one tab.")
        content = self.read()
        if content and MARK not in content:
            raise SystemExit("STOP: the test window contains text that isn't ours.")


def pick_target():
    """Choose the window: exactly one Notepad window with 1 tab and no text."""
    candidates = []
    for hwnd in find_notepad_windows():
        try:
            target = NotepadTarget(hwnd)
        except (IndexError, OSError):
            continue
        if target.tab_count() == 1 and target.read() == "":
            candidates.append(target)
    if len(candidates) != 1:
        raise SystemExit(
            f"STOP: need exactly ONE empty single-tab Notepad window, found {len(candidates)}.\n"
            "Open one with File > New window (Ctrl+Shift+N) and leave it empty."
        )
    return candidates[0]


# --- Small helpers ----------------------------------------------------------------
def select(t, start, end):
    """Select characters start..end (end = -1 means 'to the end')."""
    user32.SendMessageW(t.doc_hwnd, EM_SETSEL, start, end)


def replace_selection(t, text):
    """Replace the selected text with 'text' (EM_REPLACESEL).
    Windows copies the text over to Notepad for us, because it knows this
    standard message. wParam=1 means 'the user may undo this with Ctrl+Z'."""
    buffer = ctypes.create_unicode_buffer(text)
    user32.SendMessageW(t.doc_hwnd, EM_REPLACESEL, 1, ctypes.addressof(buffer))


def append_text(t, text):
    """Put the caret at the end, then insert 'text' there."""
    end = len(t.read())
    select(t, end, end)
    replace_selection(t, text)


def post_click(t, x, y):
    """Post a left click at (x, y) inside the text area (its own coordinates)."""
    user32.PostMessageW(t.doc_hwnd, WM_LBUTTONDOWN, MK_LBUTTON, make_lparam(x, y))
    user32.PostMessageW(t.doc_hwnd, WM_LBUTTONUP, 0, make_lparam(x, y))


def caret_at_start(t):
    """True if the caret/selection starts at the very beginning of the text."""
    selection = t.text.GetSelection()
    if not selection.Length:
        return False
    start_of_doc = t.text.DocumentRange
    return selection.GetElement(0).CompareEndpoints(
        UIA.TextPatternRangeEndpoint_Start, start_of_doc, UIA.TextPatternRangeEndpoint_Start) == 0


# --- The individual tests ----------------------------------------------------------
# Each test does ONE thing and returns (worked: bool, note: str).

def test_read(t):
    content = t.read()
    return content == "", f"read {len(content)} characters via UIA Value (read only)"


def test_type(t):
    replace_selection(t, MARK + " line 1")
    time.sleep(0.3)
    return t.read() == MARK + " line 1", "EM_REPLACESEL"


def test_type_special(t):
    append_text(t, "\rline 2: àèìòù €")
    time.sleep(0.3)
    return t.read().endswith("line 2: àèìòù €"), "EM_SETSEL to end + EM_REPLACESEL, accents and €"


def test_type_wm_char(t):
    # Expected to fail in the background (see notes at the top); kept to record it.
    before = t.read()
    end = len(before)
    select(t, end, end)
    for ch in " wmchar":
        user32.PostMessageW(t.doc_hwnd, WM_CHAR, ord(ch), 1)
    time.sleep(0.4)
    return t.read() == before + " wmchar", "PostMessage WM_CHAR (key-typed messages)"


def test_click(t):
    # Move the caret to the end, then click at the start of line 1: if the
    # click worked, the caret is now at the start of the text.
    end = len(t.read())
    select(t, end, end)
    post_click(t, 2, 5)
    time.sleep(0.4)
    return caret_at_start(t), "PostMessage left click at (2,5) moved the caret"


def test_drag_select(t):
    # Press at x=5, move to x=150 with the button held, release: selects text.
    select(t, 0, 0)
    user32.PostMessageW(t.doc_hwnd, WM_LBUTTONDOWN, MK_LBUTTON, make_lparam(5, 5))
    for x in range(20, 151, 26):
        user32.PostMessageW(t.doc_hwnd, WM_MOUSEMOVE, MK_LBUTTON, make_lparam(x, 5))
    user32.PostMessageW(t.doc_hwnd, WM_LBUTTONUP, 0, make_lparam(150, 5))
    time.sleep(0.4)
    selection = t.text.GetSelection()
    selected = selection.GetElement(0).GetText(-1) if selection.Length else ""
    return len(selected) > 3, f"PostMessage drag selected {len(selected)} characters"


def add_filler(t):
    """Make the text long enough to scroll (still our test text)."""
    if "filler 79" not in t.read():
        append_text(t, "".join(f"\rfiller {n}" for n in range(80)))
        time.sleep(0.4)


def test_scroll_uia(t):
    # FORBIDDEN by default (see notes at the top). Only with --with-uia-scroll.
    add_filler(t)
    NO_SCROLL = -1   # "leave the horizontal position alone"
    t.scroll.SetScrollPercent(NO_SCROLL, 100)
    time.sleep(0.3)
    percent = t.scroll.CurrentVerticalScrollPercent
    return percent > 50, f"UIA ScrollPattern -> vertical {percent:.0f}%"


def test_scroll_down_message(t):
    # Scroll to the bottom with a posted scroll-bar message.
    add_filler(t)
    user32.PostMessageW(t.doc_hwnd, WM_VSCROLL, SB_BOTTOM, 0)
    time.sleep(0.3)
    percent = t.scroll.CurrentVerticalScrollPercent
    return percent > 50, f"PostMessage WM_VSCROLL(SB_BOTTOM) -> vertical {percent:.0f}%"


def test_scroll_message(t):
    # Scroll back to the top with a posted scroll-bar message.
    user32.PostMessageW(t.doc_hwnd, WM_VSCROLL, SB_TOP, 0)
    time.sleep(0.3)
    percent = t.scroll.CurrentVerticalScrollPercent
    return percent < 5, f"PostMessage WM_VSCROLL(SB_TOP) -> vertical {percent:.0f}%"


def test_open_menu(t):
    # 'Press' the View menu through UIA, check it opened, then close it.
    condition = uia.CreatePropertyCondition(UIA.UIA_AutomationIdPropertyId, "View")
    menu = t.root.FindFirst(UIA.TreeScope_Descendants, condition)
    pattern = menu.GetCurrentPattern(UIA.UIA_ExpandCollapsePatternId).QueryInterface(
        UIA.IUIAutomationExpandCollapsePattern)
    pattern.Expand()
    time.sleep(0.7)
    opened = pattern.CurrentExpandCollapseState == UIA.ExpandCollapseState_Expanded
    pattern.Collapse()
    time.sleep(0.3)
    return opened, "UIA ExpandCollapse on the View menu (then closed again)"


def test_capture(t):
    # Take a picture of the window with PrintWindow, into memory only (never
    # saved), and check it isn't just black.
    gdi32 = ctypes.WinDLL("gdi32")
    rect = wintypes.RECT()
    user32.GetWindowRect(t.hwnd, ctypes.byref(rect))
    width, height = rect.right - rect.left, rect.bottom - rect.top
    screen_dc = user32.GetDC(None)
    memory_dc = gdi32.CreateCompatibleDC(screen_dc)
    bitmap = gdi32.CreateCompatibleBitmap(screen_dc, width, height)
    gdi32.SelectObject(memory_dc, bitmap)
    PW_RENDERFULLCONTENT = 2   # needed for modern (DirectX-drawn) apps
    printed = user32.PrintWindow(t.hwnd, memory_dc, PW_RENDERFULLCONTENT)

    # Copy the pixels into a Python buffer (4 bytes per pixel: blue, green, red, unused).
    class BITMAPINFOHEADER(ctypes.Structure):
        _fields_ = [("biSize", wintypes.DWORD), ("biWidth", wintypes.LONG),
                    ("biHeight", wintypes.LONG), ("biPlanes", wintypes.WORD),
                    ("biBitCount", wintypes.WORD), ("biCompression", wintypes.DWORD),
                    ("biSizeImage", wintypes.DWORD), ("biXPelsPerMeter", wintypes.LONG),
                    ("biYPelsPerMeter", wintypes.LONG), ("biClrUsed", wintypes.DWORD),
                    ("biClrImportant", wintypes.DWORD)]
    header = BITMAPINFOHEADER(ctypes.sizeof(BITMAPINFOHEADER), width, -height, 1, 32, 0, 0, 0, 0, 0, 0)
    pixels = ctypes.create_string_buffer(width * height * 4)
    gdi32.GetDIBits(memory_dc, bitmap, 0, height, pixels, ctypes.byref(header), 0)

    gdi32.DeleteObject(bitmap)
    gdi32.DeleteDC(memory_dc)
    user32.ReleaseDC(None, screen_dc)

    raw = pixels.raw
    step = 4 * 97   # look at every 97th pixel, that's enough
    non_black = sum(1 for i in range(0, len(raw), step) if raw[i] or raw[i + 1] or raw[i + 2])
    share = non_black / max(len(raw) // step, 1)
    return bool(printed) and share > 0.2, f"PrintWindow {width}x{height}, {share:.0%} non-black"


def test_clear(t):
    select(t, 0, -1)
    replace_selection(t, "")
    time.sleep(0.3)
    return t.read() == "", "EM_SETSEL all + EM_REPLACESEL with empty text"


TESTS = [
    ("read text", test_read),
    ("type", test_type),
    ("type àèìòù €", test_type_special),
    ("type (WM_CHAR)", test_type_wm_char),
    ("click", test_click),
    ("drag-select", test_drag_select),
    ("scroll down", test_scroll_down_message),
    ("scroll up", test_scroll_message),
    ("capture image", test_capture),
]
MENU_TEST = ("open menu (UIA)", test_open_menu)   # may pull Notepad to the front!
UIA_SCROLL_TEST = ("scroll (UIA)", test_scroll_uia)   # known to break the rules


# --- Main --------------------------------------------------------------------------
def main():
    tests = list(TESTS)
    if "--with-uia-scroll" in sys.argv:
        tests.append(UIA_SCROLL_TEST)
    if "--with-menu" in sys.argv:
        tests.append(MENU_TEST)
    tests.append(("clear text", test_clear))   # always last: leave the window empty

    target = pick_target()
    print(f"Target: empty Notepad window, handle {target.hwnd}.")
    print("Starting in 5 seconds - you can start typing in ANOTHER app now.")
    time.sleep(5)

    rows = []
    try:
        for name, test in tests:
            target.check_still_ours()
            try:
                with Guard(name, target_hwnd=target.hwnd) as guard:
                    worked, note = test(target)
            except Exception as error:   # record the error and carry on
                rows.append((name, "ERROR", "-", f"{type(error).__name__}: {error}"))
                continue
            rows.append((name, "yes" if worked else "NO",
                         "PASS" if guard.passed else "FAIL: " + "; ".join(guard.problems), note))
            if not guard.passed and name != "clear text":
                print(f"STOP: '{name}' broke the hard rules. Clearing the window and stopping.")
                target.check_still_ours()
                test_clear(target)
                break
    finally:
        print_table(rows)


def print_table(rows):
    """Print the results, even if the run stopped early."""
    print()
    print(f"{'action':<18} {'worked':<7} {'guard':<40} note")
    print("-" * 110)
    for name, worked, verdict, note in rows:
        print(f"{name:<18} {worked:<7} {verdict:<40} {note}")


if __name__ == "__main__":
    sys.exit(main())
