"""
explorer_test.py - Stage 1 feasibility test with File Explorer.

Same question as for Notepad: can we read, click, type, drag, scroll and
capture in an Explorer window WITHOUT your mouse/keyboard and WITHOUT
bringing it to the front? Every action runs inside the Guard (guard.py).

SAFETY:
  - Works ONLY on an Explorer window that shows our own test folder
    second-screen\\scratch\\explorer-test (or its "subfolder"), with ONE tab.
    Before every action it checks this again and stops if not.
  - Files are only created, renamed and selected inside that test folder.
  - RESULT 2026-12-05: the lasso drag (posted button-down + moves) pulled
    Explorer to the front -> forbidden; it only runs with --with-lasso.
  - Drag-and-drop of FILES is NOT tested: Explorer's file drag uses Windows'
    "OLE drag and drop", which follows the REAL mouse button. A fake drag
    could drop our file wherever your real cursor happens to be. Instead we
    test a "lasso" drag (drag a rectangle in empty space to select files).

Run:
    .venv\\Scripts\\python.exe spike\\explorer_test.py --setup   (creates the test folder)
    .venv\\Scripts\\python.exe spike\\explorer_test.py           (runs the tests)
"""

import ctypes
import sys
import time
from ctypes import wintypes
from pathlib import Path

import comtypes.client

from guard import Guard, user32
import notepad_test as np   # reuse UIA setup, message constants and helpers

UIA, uia = np.UIA, np.uia

TEST_DIR = Path(__file__).resolve().parent.parent / "scratch" / "explorer-test"
SUB_DIR = TEST_DIR / "subfolder"
TOP_FILES = [f"file_{n:02}.txt" for n in range(1, 7)]       # 6 files on top
SUB_FILES = [f"many_{n:03}.txt" for n in range(1, 81)]      # 80 files to scroll
RENAMED = "renamed_by_agent.txt"

WM_KEYDOWN = 0x0100
WM_KEYUP = 0x0101
WM_LBUTTONDBLCLK = 0x0203
WM_MOUSEWHEEL = 0x020A
VK_F2, SCAN_F2 = 0x71, 0x3C
VK_RETURN, SCAN_RETURN = 0x0D, 0x1C

user32.FindWindowExW.argtypes = [wintypes.HWND, wintypes.HWND, wintypes.LPCWSTR, wintypes.LPCWSTR]
user32.FindWindowExW.restype = wintypes.HWND
user32.ScreenToClient.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.POINT)]
user32.SendMessageTimeoutW.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM,
                                       wintypes.LPARAM, wintypes.UINT, wintypes.UINT,
                                       ctypes.POINTER(ctypes.c_size_t)]
user32.IsWindow.argtypes = [wintypes.HWND]

# "Shell.Application" is Windows' own scripting interface for Explorer windows.
# We use it only to READ which folder a window shows and which files are
# selected - it is not mouse or keyboard input.
shell = comtypes.client.CreateObject("Shell.Application", dynamic=True)


# --- Test folder ----------------------------------------------------------------
def setup_folder():
    """Create the test folder with 6 files and a subfolder with 80 files."""
    SUB_DIR.mkdir(parents=True, exist_ok=True)
    for name in TOP_FILES:
        (TEST_DIR / name).write_text(f"test file {name}\n", encoding="utf-8")
    for name in SUB_FILES:
        (SUB_DIR / name).write_text(f"test file {name}\n", encoding="utf-8")
    renamed = TEST_DIR / RENAMED
    if renamed.exists():
        renamed.unlink()
    print(f"Test folder ready: {TEST_DIR}")


# --- Finding the allowed window -------------------------------------------------
def shell_windows():
    """Yield (hwnd, folder path, shell window object) for every Explorer tab."""
    windows = shell.Windows()
    for i in range(windows.Count):
        window = windows.Item(i)
        if window is None:
            continue
        try:
            yield int(window.HWND), str(window.Document.Folder.Self.Path), window
        except Exception:   # not a folder window (e.g. something else)
            continue


class ExplorerTarget:
    """The ONE Explorer window we are allowed to touch."""

    def __init__(self, hwnd):
        self.hwnd = hwnd

    def shell_window(self):
        for hwnd, path, window in shell_windows():
            if hwnd == self.hwnd:
                return path, window
        raise SystemExit("STOP: the test Explorer window is gone.")

    def path(self):
        return Path(self.shell_window()[0])

    def selected_names(self):
        items = self.shell_window()[1].Document.SelectedItems()
        return [items.Item(i).Name for i in range(items.Count)]

    def view_hwnd(self):
        """The window that shows the files (DirectUIHWND inside SHELLDLL_DefView)."""
        # The exact nesting differs between Windows versions, so search widely.
        found = []

        @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
        def check(hwnd, _):
            name = ctypes.create_unicode_buffer(64)
            user32.GetClassNameW(hwnd, name, 64)
            if name.value == "SHELLDLL_DefView" and user32.IsWindowVisible(hwnd):
                found.append(hwnd)
            return True

        user32.EnumChildWindows(self.hwnd, check, 0)
        if not found:
            raise SystemExit("STOP: could not find the file list inside the Explorer window.")
        view = user32.FindWindowExW(found[0], None, "DirectUIHWND", None)
        return view

    def items(self):
        """UIA list items in the file view: {name: element}."""
        view = uia.ElementFromHandle(self.view_hwnd())
        condition = uia.CreatePropertyCondition(UIA.UIA_ControlTypePropertyId,
                                                UIA.UIA_ListItemControlTypeId)
        elements = view.FindAll(UIA.TreeScope_Descendants, condition)
        return {elements.GetElement(i).CurrentName: elements.GetElement(i)
                for i in range(elements.Length)}

    def check_still_ours(self):
        if not user32.IsWindow(self.hwnd):
            raise SystemExit("STOP: the test Explorer window was closed.")
        if user32.IsIconic(self.hwnd):
            raise SystemExit("STOP: the test Explorer window is minimized.")
        tabs = [path for hwnd, path, _ in shell_windows() if hwnd == self.hwnd]
        if len(tabs) != 1:
            raise SystemExit("STOP: the test Explorer window must have exactly ONE tab.")
        if Path(tabs[0]) not in (TEST_DIR, SUB_DIR):
            raise SystemExit("STOP: the test Explorer window left the test folder.")


def pick_target():
    matches = [hwnd for hwnd, path, _ in shell_windows() if Path(path) == TEST_DIR]
    if len(matches) != 1:
        raise SystemExit(f"STOP: need exactly ONE Explorer window showing {TEST_DIR}, "
                         f"found {len(matches)}.")
    target = ExplorerTarget(matches[0])
    target.check_still_ours()
    return target


# --- Helpers -------------------------------------------------------------------------
def element_center_in_view(target, element):
    """Centre of a UIA element, in the file view's own (client) coordinates."""
    rect = element.CurrentBoundingRectangle
    point = wintypes.POINT((rect.left + rect.right) // 2, (rect.top + rect.bottom) // 2)
    user32.ScreenToClient(target.view_hwnd(), ctypes.byref(point))
    return point.x, point.y


def find_item(target, file_name, wait_seconds=5):
    """Find a file's list item (Explorer may hide the '.txt' extension).
    Waits a little: in a OneDrive folder Explorer can be slow to refresh."""
    for _ in range(wait_seconds * 10):
        items = target.items()
        for name in (file_name, Path(file_name).stem):
            if name in items:
                return items[name]
        time.sleep(0.1)
    raise LookupError(f"{file_name} is not visible in the file list")


def key_lparam(scan, up):
    value = 1 | (scan << 16)
    return value | (1 << 30) | (1 << 31) if up else value


def post_key(hwnd, vk, scan):
    user32.PostMessageW(hwnd, WM_KEYDOWN, vk, key_lparam(scan, False))
    user32.PostMessageW(hwnd, WM_KEYUP, vk, key_lparam(scan, True))


def visible_edit_boxes(parent):
    """All visible 'Edit' child windows (the rename box is one)."""
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def check(hwnd, _):
        name = ctypes.create_unicode_buffer(64)
        user32.GetClassNameW(hwnd, name, 64)
        if name.value == "Edit" and user32.IsWindowVisible(hwnd):
            found.append(hwnd)
        return True

    user32.EnumChildWindows(parent, check, 0)
    return found


# --- The tests -------------------------------------------------------------------------
def test_read(t):
    find_item(t, "file_06.txt")   # wait until Explorer shows the list
    shown = set(t.items())
    expected = {n for f in TOP_FILES for n in (f, Path(f).stem)} | {"subfolder"}
    seen = shown & expected
    return len(seen) == len(TOP_FILES) + 1, f"UIA list shows {len(seen)}/{len(TOP_FILES) + 1} test items"


def test_capture(t):
    return np.test_capture(t)   # the Notepad capture test only needs t.hwnd


def test_click_select(t):
    x, y = element_center_in_view(t, find_item(t, "file_03.txt"))
    view = t.view_hwnd()
    user32.PostMessageW(view, np.WM_LBUTTONDOWN, np.MK_LBUTTON, np.make_lparam(x, y))
    user32.PostMessageW(view, np.WM_LBUTTONUP, 0, np.make_lparam(x, y))
    time.sleep(0.6)
    selected = t.selected_names()
    ok = len(selected) == 1 and selected[0] in ("file_03.txt", "file_03")
    return ok, f"posted click on file_03 -> selected {selected}"


def test_rename_typing(t):
    # F2 on the selected file opens a rename box; we put the new name in it
    # with EM_SETSEL + EM_REPLACESEL and confirm with a posted Enter.
    view = t.view_hwnd()
    before = set(visible_edit_boxes(t.hwnd))
    post_key(view, VK_F2, SCAN_F2)
    boxes = []
    for _ in range(20):          # wait up to 2 seconds for the rename box
        time.sleep(0.1)
        boxes = [b for b in visible_edit_boxes(t.hwnd) if b not in before]
        if boxes:
            break
    if not boxes:
        return False, "F2 did not open a rename box"
    box = boxes[0]
    user32.SendMessageW(box, np.EM_SETSEL, 0, -1)
    buffer = ctypes.create_unicode_buffer(RENAMED)
    user32.SendMessageW(box, np.EM_REPLACESEL, 1, ctypes.addressof(buffer))
    user32.PostMessageW(box, WM_KEYDOWN, VK_RETURN, key_lparam(SCAN_RETURN, False))
    user32.PostMessageW(box, WM_KEYUP, VK_RETURN, key_lparam(SCAN_RETURN, True))
    time.sleep(1.0)
    renamed = (TEST_DIR / RENAMED).exists() and not (TEST_DIR / "file_03.txt").exists()
    return renamed, "posted F2, EM_REPLACESEL new name, posted Enter -> checked on disk"


def undo_rename():
    """Put file_03.txt back (directly on disk, it's our own test file)."""
    if (TEST_DIR / RENAMED).exists():
        (TEST_DIR / RENAMED).rename(TEST_DIR / "file_03.txt")
        time.sleep(1.0)   # let Explorer notice


def test_lasso_drag(t):
    # Start in the empty space below the last item, drag up to the middle of
    # file_02: everything the rectangle touches gets selected.
    items = [find_item(t, f) for f in TOP_FILES]
    lowest = max(items, key=lambda e: e.CurrentBoundingRectangle.bottom)
    rect = lowest.CurrentBoundingRectangle
    start = wintypes.POINT(rect.left + 10, rect.bottom + 40)
    user32.ScreenToClient(t.view_hwnd(), ctypes.byref(start))
    end_x, end_y = element_center_in_view(t, find_item(t, "file_02.txt"))
    view = t.view_hwnd()
    user32.PostMessageW(view, np.WM_LBUTTONDOWN, np.MK_LBUTTON, np.make_lparam(start.x, start.y))
    steps = 8
    for i in range(1, steps + 1):
        x = start.x + (end_x - start.x) * i // steps
        y = start.y + (end_y - start.y) * i // steps
        user32.PostMessageW(view, np.WM_MOUSEMOVE, np.MK_LBUTTON, np.make_lparam(x, y))
        time.sleep(0.03)
    user32.PostMessageW(view, np.WM_LBUTTONUP, 0, np.make_lparam(end_x, end_y))
    time.sleep(0.6)
    selected = t.selected_names()
    return len(selected) >= 2, f"posted lasso drag selected {len(selected)} item(s)"


def test_open_folder(t):
    x, y = element_center_in_view(t, find_item(t, "subfolder"))
    view = t.view_hwnd()
    lparam = np.make_lparam(x, y)
    user32.PostMessageW(view, np.WM_LBUTTONDOWN, np.MK_LBUTTON, lparam)
    user32.PostMessageW(view, np.WM_LBUTTONUP, 0, lparam)
    user32.PostMessageW(view, WM_LBUTTONDBLCLK, np.MK_LBUTTON, lparam)
    user32.PostMessageW(view, np.WM_LBUTTONUP, 0, lparam)
    time.sleep(1.5)
    return t.path() == SUB_DIR, "posted double-click on 'subfolder'"


def items_scroll_percent(t):
    view = uia.ElementFromHandle(t.view_hwnd())
    condition = uia.CreatePropertyCondition(UIA.UIA_ClassNamePropertyId, "UIItemsView")
    items_view = view.FindFirst(UIA.TreeScope_Subtree, condition)
    pattern = items_view.GetCurrentPattern(UIA.UIA_ScrollPatternId).QueryInterface(
        UIA.IUIAutomationScrollPattern)
    return pattern.CurrentVerticalScrollPercent   # reading only


def post_wheel(t, notches):
    """Post mouse-wheel messages; negative notches scroll down."""
    view = t.view_hwnd()
    rect = wintypes.RECT()
    user32.GetWindowRect(view, ctypes.byref(rect))
    cx, cy = (rect.left + rect.right) // 2, (rect.top + rect.bottom) // 2  # screen coords
    delta = 120 if notches > 0 else -120
    for _ in range(abs(notches)):
        user32.PostMessageW(view, WM_MOUSEWHEEL, (delta & 0xFFFF) << 16, np.make_lparam(cx, cy))
        time.sleep(0.05)
    time.sleep(0.6)


def test_scroll_down(t):
    if t.path() != SUB_DIR:
        return False, "skipped: not inside 'subfolder' (needs the open-folder test)"
    post_wheel(t, -15)
    percent = items_scroll_percent(t)
    return percent > 20, f"posted WM_MOUSEWHEEL down -> vertical {percent:.0f}%"


def test_scroll_up(t):
    if t.path() != SUB_DIR:
        return False, "skipped: not inside 'subfolder'"
    post_wheel(t, 30)
    percent = items_scroll_percent(t)
    return percent < 1, f"posted WM_MOUSEWHEEL up -> vertical {percent:.0f}%"


def test_go_back(t):
    # Navigate the window back to the test folder through the Shell interface.
    _, window = t.shell_window()
    window.Navigate2(str(TEST_DIR))
    time.sleep(1.5)
    return t.path() == TEST_DIR, "Shell.Application Navigate2 back to the test folder"


TESTS = [
    ("read file list", test_read),
    ("capture image", test_capture),
    ("click (select)", test_click_select),
    ("type (rename)", test_rename_typing),
    ("double-click open", test_open_folder),
    ("scroll down", test_scroll_down),
    ("scroll up", test_scroll_up),
    ("go back (Shell)", test_go_back),
]


LASSO_TEST = ("lasso drag", test_lasso_drag)   # known to pull Explorer to the front


def main():
    tests = list(TESTS)
    if "--with-lasso" in sys.argv:
        tests.insert(4, LASSO_TEST)
    if "--setup" in sys.argv:
        setup_folder()
        return
    if not TEST_DIR.exists():
        raise SystemExit("STOP: run with --setup first.")
    target = pick_target()
    print(f"Target: Explorer window {target.hwnd} showing the test folder.")
    # The test only means something if Explorer is in the BACKGROUND.
    waited = 0
    while user32.GetForegroundWindow() == target.hwnd:
        if waited == 0:
            print("Explorer is in front - click into another window to start (waiting up to 60 s).")
        if waited >= 60:
            raise SystemExit("STOP: Explorer stayed in front, not testing.")
        time.sleep(1)
        waited += 1
    print("Starting in 5 seconds - please don't switch windows while it runs.")
    time.sleep(5)

    rows = []
    try:
        for name, test in tests:
            target.check_still_ours()
            try:
                with Guard(name, target_hwnd=target.hwnd) as guard:
                    worked, note = test(target)
            except Exception as error:
                rows.append((name, "ERROR", "-", f"{type(error).__name__}: {error}"))
                continue
            rows.append((name, "yes" if worked else "NO",
                         "PASS" if guard.passed else "FAIL: " + "; ".join(guard.problems), note))
            if name == "type (rename)":
                undo_rename()
            if not guard.passed:
                print(f"STOP: '{name}' broke the hard rules, not running more tests.")
                break
    finally:
        undo_rename()
        print()
        print(f"{'action':<18} {'worked':<7} {'guard':<40} note")
        print("-" * 110)
        for name, worked, verdict, note in rows:
            print(f"{name:<18} {worked:<7} {verdict:<40} {note}")


if __name__ == "__main__":
    sys.exit(main())
