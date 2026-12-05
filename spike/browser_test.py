"""
browser_test.py - Stage 1 feasibility test with Google Chrome (Chromium).

Same question as for Notepad and Explorer: can we read, click, type, scroll
and drag in a browser WITHOUT your mouse/keyboard and WITHOUT bringing it to
the front? Research says Chromium is the hardest: it is known to pull itself
to the front when it receives mouse clicks.

SAFETY:
  - Uses a SEPARATE Chrome instance with its own empty profile
    (scratch\\chrome-profile). Your normal Chrome, tabs and logins are never
    touched. The page is a local file (spike\\browser_test_page.html), no
    internet needed.
  - Only acts on a Chrome window whose title starts with "SST|" and that has
    exactly ONE tab. Checked again before every action.
  - Tests run from safest to riskiest and STOP at the first Guard FAIL.
    Skip a test in a later run with --skip "name,name".

The page writes its state into its title, e.g.
    SST|clicks=1|canvas=0|text=hello|slider=80|scroll=1200
so the script can check results by reading the window title.

Run:
    .venv\\Scripts\\python.exe spike\\browser_test.py --launch   (start the test browser)
    .venv\\Scripts\\python.exe spike\\browser_test.py            (run the tests)
"""

import ctypes
import subprocess
import sys
import time
from ctypes import wintypes
from pathlib import Path

from guard import Guard, user32, window_title
import notepad_test as np   # reuse UIA setup, message constants and helpers

UIA, uia = np.UIA, np.uia

PROJECT = Path(__file__).resolve().parent.parent
PAGE = Path(__file__).resolve().parent / "browser_test_page.html"
PROFILE = PROJECT / "scratch" / "chrome-profile"
CHROME = Path(r"C:\Program Files\Google\Chrome\Application\chrome.exe")

WM_MOUSEWHEEL = 0x020A
SW_SHOWMINNOACTIVE = 7   # start minimized, don't activate
SW_SHOWNOACTIVATE = 4    # show normally, don't activate

user32.ShowWindow.argtypes = [wintypes.HWND, ctypes.c_int]
user32.ScreenToClient.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.POINT)]
user32.EnumChildWindows.argtypes = [wintypes.HWND, ctypes.c_void_p, wintypes.LPARAM]
user32.IsWindow.argtypes = [wintypes.HWND]


# --- Finding the allowed window -------------------------------------------------
def find_test_windows():
    """Chrome windows whose title starts with 'SST|' (our test page)."""
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def check(hwnd, _):
        name = ctypes.create_unicode_buffer(64)
        user32.GetClassNameW(hwnd, name, 64)
        if (name.value == "Chrome_WidgetWin_1" and user32.IsWindowVisible(hwnd)
                and window_title(hwnd).startswith("SST|")):
            found.append(hwnd)
        return True

    user32.EnumWindows(check, 0)
    return found


def page_state(hwnd):
    """Turn the title 'SST|clicks=1|text=hi - Google Chrome' into a dict."""
    title = window_title(hwnd).rsplit(" - ", 1)[0]
    parts = title.split("|")[1:]
    return dict(part.split("=", 1) for part in parts if "=" in part)


class BrowserTarget:
    def __init__(self, hwnd):
        self.hwnd = hwnd
        self.root = uia.ElementFromHandle(hwnd)

    def tab_count(self):
        """Number of real browser tabs (UIA class 'Tab'). Other 'tab items',
        like 'inglese / italiano' in Chrome's translate popup, don't count."""
        condition = uia.CreateAndCondition(
            uia.CreatePropertyCondition(UIA.UIA_ControlTypePropertyId, UIA.UIA_TabItemControlTypeId),
            uia.CreatePropertyCondition(UIA.UIA_ClassNamePropertyId, "Tab"))
        return self.root.FindAll(UIA.TreeScope_Descendants, condition).Length

    def check_still_ours(self):
        if not user32.IsWindow(self.hwnd):
            raise SystemExit("STOP: the test browser window was closed.")
        if user32.IsIconic(self.hwnd):
            raise SystemExit("STOP: the test browser window is minimized.")
        if not window_title(self.hwnd).startswith("SST|"):
            raise SystemExit("STOP: the test browser window left the test page.")
        if self.tab_count() != 1:
            raise SystemExit("STOP: the test browser window must have exactly ONE tab.")

    def element(self, name):
        """Find a page element by its accessible name, e.g. 'Click me'."""
        condition = uia.CreatePropertyCondition(UIA.UIA_NamePropertyId, name)
        for _ in range(30):   # Chrome builds its accessibility tree on demand
            found = self.root.FindFirst(UIA.TreeScope_Descendants, condition)
            if found:
                return found
            time.sleep(0.1)
        raise LookupError(f"'{name}' not found on the page")

    def render_hwnd(self):
        """The child window that shows the web page itself."""
        found = []

        @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
        def check(hwnd, _):
            name = ctypes.create_unicode_buffer(64)
            user32.GetClassNameW(hwnd, name, 64)
            if name.value == "Chrome_RenderWidgetHostHWND":
                found.append(hwnd)
            return True

        user32.EnumChildWindows(self.hwnd, check, 0)
        # Older Chrome versions had this separate page window. Chrome 158 has
        # none: the main window receives the page's mouse input itself.
        return found[0] if found else self.hwnd

    def center_in_page(self, element):
        """Centre of an element in the page window's own coordinates."""
        rect = element.CurrentBoundingRectangle
        point = wintypes.POINT((rect.left + rect.right) // 2, (rect.top + rect.bottom) // 2)
        user32.ScreenToClient(self.render_hwnd(), ctypes.byref(point))
        return point.x, point.y


def pick_target():
    windows = find_test_windows()
    if len(windows) != 1:
        raise SystemExit(f"STOP: need exactly ONE test browser window, found {len(windows)}. "
                         "Start it with --launch.")
    target = BrowserTarget(windows[0])
    target.check_still_ours()
    return target


# --- Starting the test browser ---------------------------------------------------------
def launch():
    """Start a separate Chrome, minimized and without activating it, then show
    it again without activating it. Both steps are watched by the Guard."""
    if find_test_windows():
        raise SystemExit("A test browser window is already open.")
    PROFILE.mkdir(parents=True, exist_ok=True)
    startup = subprocess.STARTUPINFO()
    startup.dwFlags = subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = SW_SHOWMINNOACTIVE
    command = [str(CHROME), f"--user-data-dir={PROFILE}", "--no-first-run",
               "--no-default-browser-check", "--force-renderer-accessibility",
               "--new-window", PAGE.as_uri()]
    with Guard("start Chrome minimized") as guard:
        subprocess.Popen(command, startupinfo=startup)
        for _ in range(100):
            if find_test_windows():
                break
            time.sleep(0.1)
        time.sleep(1.0)
    print(guard.report())
    windows = find_test_windows()
    if not windows:
        raise SystemExit("The test browser window did not appear.")
    hwnd = windows[0]
    if user32.IsIconic(hwnd):
        with Guard("show it without activating", target_hwnd=hwnd) as guard:
            user32.ShowWindow(hwnd, SW_SHOWNOACTIVATE)
            time.sleep(1.0)
        print(guard.report())
    print(f"Test browser window: {hwnd}, minimized now: {bool(user32.IsIconic(hwnd))}")


# --- The tests (safest first) -------------------------------------------------------------
def test_read(t):
    button = t.element("Click me")
    state = page_state(t.hwnd)
    return bool(button) and "clicks" in state, f"UIA found the button; title state {state}"


def test_capture(t):
    return np.test_capture(t)   # only needs t.hwnd


def test_uia_invoke(t):
    before = int(page_state(t.hwnd)["clicks"])
    t.element("Click me").GetCurrentPattern(UIA.UIA_InvokePatternId).QueryInterface(
        UIA.IUIAutomationInvokePattern).Invoke()
    time.sleep(0.6)
    after = int(page_state(t.hwnd)["clicks"])
    return after == before + 1, f"UIA Invoke on the button: clicks {before} -> {after}"


def test_uia_set_text(t):
    t.element("Test text").GetCurrentPattern(UIA.UIA_ValuePatternId).QueryInterface(
        UIA.IUIAutomationValuePattern).SetValue("hello àè €")
    time.sleep(0.6)
    text = page_state(t.hwnd).get("text")
    return text == "hello àè €", f"UIA SetValue on the text box -> text={text!r}"


def test_uia_slider(t):
    t.element("Test slider").GetCurrentPattern(UIA.UIA_RangeValuePatternId).QueryInterface(
        UIA.IUIAutomationRangeValuePattern).SetValue(80)
    time.sleep(0.6)
    value = page_state(t.hwnd).get("slider")
    return value == "80", f"UIA RangeValue SetValue(80) -> slider={value}"


def post_wheel(t, notches):
    page = t.render_hwnd()
    rect = wintypes.RECT()
    user32.GetWindowRect(page, ctypes.byref(rect))
    cx, cy = (rect.left + rect.right) // 2, (rect.top + rect.bottom) // 2  # screen coords
    delta = 120 if notches > 0 else -120
    for _ in range(abs(notches)):
        user32.PostMessageW(page, WM_MOUSEWHEEL, (delta & 0xFFFF) << 16, np.make_lparam(cx, cy))
        time.sleep(0.05)
    time.sleep(0.8)


def test_scroll_down(t):
    post_wheel(t, -10)
    scroll = int(page_state(t.hwnd).get("scroll", 0))
    return scroll > 300, f"posted WM_MOUSEWHEEL down -> scrollY={scroll}"


def test_scroll_up(t):
    post_wheel(t, 20)
    scroll = int(page_state(t.hwnd).get("scroll", 0))
    return scroll == 0, f"posted WM_MOUSEWHEEL up -> scrollY={scroll}"


def test_posted_click_canvas(t):
    # A canvas has no buttons inside for UIA to press: only a coordinate click works.
    x, y = t.center_in_page(t.element("Test canvas"))
    page = t.render_hwnd()
    before = int(page_state(t.hwnd)["canvas"])
    user32.PostMessageW(page, np.WM_LBUTTONDOWN, np.MK_LBUTTON, np.make_lparam(x, y))
    user32.PostMessageW(page, np.WM_LBUTTONUP, 0, np.make_lparam(x, y))
    time.sleep(0.6)
    after = int(page_state(t.hwnd)["canvas"])
    return after == before + 1, f"posted click on the canvas: canvas {before} -> {after}"


def test_posted_drag_slider(t):
    slider = t.element("Test slider")
    rect = slider.CurrentBoundingRectangle
    page = t.render_hwnd()
    start = wintypes.POINT((rect.left + rect.right) // 2, (rect.top + rect.bottom) // 2)
    end = wintypes.POINT(rect.left + 5, start.y)   # drag to the far left -> value ~0
    user32.ScreenToClient(page, ctypes.byref(start))
    user32.ScreenToClient(page, ctypes.byref(end))
    user32.PostMessageW(page, np.WM_LBUTTONDOWN, np.MK_LBUTTON, np.make_lparam(start.x, start.y))
    for i in range(1, 9):
        x = start.x + (end.x - start.x) * i // 8
        user32.PostMessageW(page, np.WM_MOUSEMOVE, np.MK_LBUTTON, np.make_lparam(x, start.y))
        time.sleep(0.03)
    user32.PostMessageW(page, np.WM_LBUTTONUP, 0, np.make_lparam(end.x, end.y))
    time.sleep(0.6)
    value = int(page_state(t.hwnd).get("slider", 50))
    return value < 20, f"posted drag on the slider -> slider={value}"


TESTS = [
    ("read page", test_read),
    ("capture image", test_capture),
    ("click (UIA Invoke)", test_uia_invoke),
    ("type (UIA SetValue)", test_uia_set_text),
    ("slider (UIA)", test_uia_slider),
    ("scroll down (wheel)", test_scroll_down),
    ("scroll up (wheel)", test_scroll_up),
    ("click canvas (posted)", test_posted_click_canvas),
    ("drag slider (posted)", test_posted_drag_slider),
]


def main():
    if "--launch" in sys.argv:
        launch()
        return
    skip = set()
    if "--skip" in sys.argv:
        skip = {name.strip() for name in sys.argv[sys.argv.index("--skip") + 1].split(",")}

    target = pick_target()
    print(f"Target: test browser window {target.hwnd}.")
    waited = 0
    while user32.GetForegroundWindow() == target.hwnd:
        if waited >= 60:
            raise SystemExit("STOP: the test browser stayed in front, not testing.")
        time.sleep(1)
        waited += 1
    print("Starting in 5 seconds - please don't switch windows or type while it runs.")
    time.sleep(5)

    rows = []
    try:
        for name, test in TESTS:
            if name in skip:
                rows.append((name, "-", "skipped", ""))
                continue
            target.check_still_ours()
            try:
                with Guard(name, target_hwnd=target.hwnd) as guard:
                    worked, note = test(target)
            except Exception as error:
                rows.append((name, "ERROR", "-", f"{type(error).__name__}: {error}"))
                continue
            rows.append((name, "yes" if worked else "NO",
                         "PASS" if guard.passed else "FAIL: " + "; ".join(guard.problems), note))
            if not guard.passed:
                print(f"STOP: '{name}' broke the hard rules, not running more tests.")
                break
    finally:
        print()
        print(f"{'action':<22} {'worked':<7} {'guard':<40} note")
        print("-" * 120)
        for name, worked, verdict, note in rows:
            print(f"{name:<22} {worked:<7} {verdict:<40} {note}")


if __name__ == "__main__":
    sys.exit(main())
