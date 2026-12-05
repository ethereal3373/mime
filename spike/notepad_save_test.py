"""
notepad_save_test.py - can we SAVE a file in Notepad in the background?

Setup (done by you, once):
  In the test Notepad window choose File > Open and open
  second-screen\\scratch\\test.txt (an empty file). The window must then have
  exactly ONE tab, called test.txt, with no text.

What the script does (3 rounds):
  1. Replaces the window's text with a new test line (EM_REPLACESEL, proven safe).
  2. Saves with the method that works (see results below), inside the Guard.
  3. Reads test.txt FROM DISK and checks it matches the text EXACTLY.

RESULTS OF THE FIRST RUN (2026-12-05), trying 4 methods in a row:
  - WM_APPCOMMAND save ......... nothing happened (guard PASS)
  - posted Ctrl+S to text area . not saved, and the S was TYPED as a letter
  - posted Ctrl+S to input sites not saved (guard PASS)
  - S + shared Ctrl state ...... SAVED (guard PASS) - but the file contained
                                 the stray "s" typed by the try before.
  So only "S + shared Ctrl state" is used now; the others stay below as a
  record but are not run.

Why saving is hard: Notepad's "Save" lives behind Ctrl+S and the File menu.
  - The File menu through UI Automation pulls Notepad to the front (proven).
  - Ctrl+S as posted messages: the "S" arrives, but Windows doesn't think
    Ctrl is held down, because posted messages don't change the key state.
So we try a few tricks, from least to most invasive.

Run:  .venv\\Scripts\\python.exe spike\\notepad_save_test.py
"""

import ctypes
import sys
import time
from ctypes import wintypes
from pathlib import Path

from guard import Guard, user32, kernel32
import notepad_test as np   # reuse the window-finding and typing helpers

TEST_FILE = Path(__file__).resolve().parent.parent / "scratch" / "test.txt"

WM_KEYDOWN = 0x0100
WM_KEYUP = 0x0101
WM_APPCOMMAND = 0x0319
APPCOMMAND_SAVE = 32
VK_CONTROL = 0x11
VK_S = 0x53
SCAN_CONTROL = 0x1D     # "scan code": the physical key number on the keyboard
SCAN_S = 0x1F

user32.AttachThreadInput.argtypes = [wintypes.DWORD, wintypes.DWORD, wintypes.BOOL]
user32.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
user32.EnumChildWindows.argtypes = [wintypes.HWND, ctypes.c_void_p, wintypes.LPARAM]


def key_lparam(scan, up):
    """The extra info Windows attaches to a key message (repeat count, scan code...)."""
    value = 1 | (scan << 16)
    if up:
        value |= (1 << 30) | (1 << 31)
    return value


def post_ctrl_s(hwnd):
    """Post 'Ctrl down, S down, S up, Ctrl up' into one window's mailbox."""
    user32.PostMessageW(hwnd, WM_KEYDOWN, VK_CONTROL, key_lparam(SCAN_CONTROL, False))
    user32.PostMessageW(hwnd, WM_KEYDOWN, VK_S, key_lparam(SCAN_S, False))
    user32.PostMessageW(hwnd, WM_KEYUP, VK_S, key_lparam(SCAN_S, True))
    user32.PostMessageW(hwnd, WM_KEYUP, VK_CONTROL, key_lparam(SCAN_CONTROL, True))


def child_windows(parent, class_name):
    """All child windows of 'parent' with a given class name."""
    found = []

    @ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
    def check(hwnd, _):
        name = ctypes.create_unicode_buffer(256)
        user32.GetClassNameW(hwnd, name, 256)
        if name.value == class_name:
            found.append(hwnd)
        return True

    user32.EnumChildWindows(parent, check, 0)
    return found


def file_has_mark():
    return np.MARK in TEST_FILE.read_text(encoding="utf-8", errors="replace")


# --- The save methods, least invasive first -------------------------------------
def save_appcommand(t):
    """WM_APPCOMMAND 'save' - the message a keyboard's special Save key sends."""
    user32.PostMessageW(t.hwnd, WM_APPCOMMAND, t.hwnd, APPCOMMAND_SAVE << 16)


def save_ctrl_s_text_area(t):
    """Posted Ctrl+S to the text area."""
    post_ctrl_s(t.doc_hwnd)


def save_ctrl_s_input_sites(t):
    """Posted Ctrl+S to each 'InputSite' window (where the modern UI reads keys)."""
    for hwnd in child_windows(t.hwnd, "InputSiteWindowClass"):
        post_ctrl_s(hwnd)


def save_ctrl_s_shared_key_state(t):
    """
    Posted S to the text area while Notepad's thread *believes* Ctrl is down.

    AttachThreadInput lets our thread share the "which keys are down" table
    with Notepad's thread (NOT with the window you are typing in). We mark
    Ctrl as down in that shared table, post the S, wait, then put everything
    back exactly as it was and detach again.
    """
    notepad_thread = user32.GetWindowThreadProcessId(t.hwnd, None)
    our_thread = kernel32.GetCurrentThreadId()
    if not user32.AttachThreadInput(our_thread, notepad_thread, True):
        raise OSError("AttachThreadInput failed")
    try:
        saved = (ctypes.c_ubyte * 256)()
        user32.GetKeyboardState(saved)
        changed = (ctypes.c_ubyte * 256)(*saved)
        changed[VK_CONTROL] = 0x80          # 0x80 = "this key is down"
        user32.SetKeyboardState(changed)
        user32.PostMessageW(t.doc_hwnd, WM_KEYDOWN, VK_S, key_lparam(SCAN_S, False))
        user32.PostMessageW(t.doc_hwnd, WM_KEYUP, VK_S, key_lparam(SCAN_S, True))
        time.sleep(0.6)                     # let Notepad handle it while Ctrl "is down"
        user32.SetKeyboardState(saved)
    finally:
        user32.AttachThreadInput(our_thread, notepad_thread, False)





def pick_save_target():
    """The single Notepad window with one tab, test.txt, holding only our text."""
    for hwnd in np.find_notepad_windows():
        target = np.NotepadTarget(hwnd)
        tabs = np.find_by_class(target.root, "ListViewItem")
        content = target.read()
        if (len(tabs) == 1 and "test.txt" in (tabs[0].CurrentName or "")
                and (content == "" or np.MARK in content)):
            return target
    raise SystemExit("STOP: need one Notepad window with only test.txt open "
                     "(empty or holding our test text).")


def main():
    on_disk = TEST_FILE.read_text(encoding="utf-8", errors="replace")
    if on_disk and np.MARK not in on_disk:
        raise SystemExit(f"STOP: {TEST_FILE.name} contains text that isn't ours.")
    target = pick_save_target()
    print(f"Target: Notepad window {target.hwnd} with test.txt open.")
    print("Starting in 5 seconds - please don't switch windows while it runs.")
    time.sleep(5)

    rows = []
    for round_number in range(1, 4):
        expected = f"{np.MARK} round {round_number}: àèìòù € saved in the background"
        target.check_still_ours()
        with Guard(f"round {round_number}", target_hwnd=target.hwnd) as guard:
            np.select(target, 0, -1)                 # select everything...
            np.replace_selection(target, expected)   # ...and replace it
            time.sleep(0.3)
            save_ctrl_s_shared_key_state(target)
            time.sleep(1.0)                          # give Notepad time to write
        on_disk = TEST_FILE.read_text(encoding="utf-8", errors="replace")
        exact = on_disk == expected
        rows.append((f"round {round_number}", "EXACT" if exact else "WRONG",
                     "PASS" if guard.passed else "FAIL: " + "; ".join(guard.problems),
                     "" if exact else f"file has {len(on_disk)} chars, expected {len(expected)}"))
        if not guard.passed:
            break

    print()
    print(f"{'round':<10} {'file':<7} {'guard':<10} note")
    print("-" * 70)
    for name, result, verdict, note in rows:
        print(f"{name:<10} {result:<7} {verdict:<10} {note}")


if __name__ == "__main__":
    sys.exit(main())
