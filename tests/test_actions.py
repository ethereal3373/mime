"""
test_actions.py - runs every action against the Notepad test window
(scratch/test.txt) and checks the result AND the guard each time.

Also checks the refusals: windows that are not allowed, Alt shortcuts,
Chromium windows (only if the test Chrome with the test page is open),
and the stop state.

Nothing is saved except scratch/test.txt itself (by the Ctrl+S test).
The screenshot stays in memory.

Run:  .venv\\Scripts\\python.exe -m tests.test_actions
"""

import json
import struct
import sys
import time
from pathlib import Path

from second_screen import win32
from second_screen.actions import Actions, NotPossible, Violation
from second_screen.safety import Safety, NotAllowed, Stopped

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-config.json"
TEST_FILE = ROOT / "scratch" / "test.txt"


def main():
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(json.dumps({"allow": [
        {"program": "notepad.exe", "title_contains": "test.txt"},
        {"program": "chrome.exe", "title_contains": "SST|"},     # the test page only
    ]}), encoding="utf-8")
    safety = Safety(CONFIG)
    actions = Actions(safety)
    results = []

    def record(name, ok, detail=""):
        results.append((name, ok, detail))

    def passed(message):
        return "guard: PASS" in message

    windows = actions.list_windows()
    notepads = [w for w in windows if w["program"].lower() == "notepad.exe"]
    record("list_windows shows the Notepad test window", len(notepads) == 1,
           f"{len(windows)} allowed window(s)")
    if not notepads:
        print("Notepad test window (scratch/test.txt) is not open - cannot continue.")
        return 1
    np = notepads[0]["window_id"]

    # screenshot -> a real PNG of the right size, kept in memory
    png, width, height = actions.screenshot(np)
    w, h = struct.unpack(">II", png[16:24])
    record("screenshot is a PNG of the window size",
           png.startswith(b"\x89PNG") and (w, h) == (width, height), f"{width}x{height}, {len(png)} bytes")

    # type_text (into the focused / only text field)
    marker = f"[actions test {time.strftime('%H:%M:%S')}]"
    message = actions.press_keys(np, "ctrl+end")
    record("press_keys ctrl+end", passed(message), message)
    message = actions.type_text(np, "\n" + marker)
    field = next(c for c in win32.child_windows(np) if "edit" in win32.class_name(c).lower())
    record("type_text adds the text", passed(message) and marker in win32.control_text(field), message)

    # click and scroll inside the text area
    cx, cy = notepads[0]["width"] // 2, notepads[0]["height"] // 2
    message = actions.click(np, cx, cy)
    record("click in the text area", passed(message), message)
    message = actions.scroll(np, cx, cy, "up", 2)
    record("scroll up", passed(message), message)
    message = actions.scroll(np, cx, cy, "down", 2)
    record("scroll down", passed(message), message)

    # ctrl+s -> the file on disk now contains the marker
    message = actions.press_keys(np, "ctrl+s")
    time.sleep(1.0)
    on_disk = TEST_FILE.read_text(encoding="utf-8", errors="replace")
    record("press_keys ctrl+s saves the file", passed(message) and marker in on_disk, message)

    # --- refusals ---
    def refused(name, error_type, call):
        try:
            call()
            record(name, False, "was NOT refused")
        except error_type as error:
            record(name, True, str(error)[:80])

    refused("Alt shortcut refused", NotPossible, lambda: actions.press_keys(np, "alt+f4"))
    refused("other window refused", NotAllowed,
            lambda: actions.click(win32.user32.GetDesktopWindow(), 1, 1))
    refused("point outside the window refused", ValueError, lambda: actions.click(np, -5, 10))
    chrome = [w for w in windows if w["program"].lower() == "chrome.exe" and not w["minimized"]]
    if chrome:
        refused("Chromium click refused (not possible in background)", NotPossible,
                lambda: actions.click(chrome[0]["window_id"], 50, 200))
        png, _, _ = actions.screenshot(chrome[0]["window_id"])
        record("Chromium screenshot still works", png.startswith(b"\x89PNG"))
    else:
        print("(test Chrome not open or minimized - Chromium checks skipped)")

    safety.stopped.set()
    refused("after STOP every action is refused", Stopped, lambda: actions.screenshot(np))
    record("after STOP list_windows is empty", actions.list_windows() == [])

    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    return 0 if all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    try:
        sys.exit(main())
    except Violation as error:          # print the WHOLE reason, never cut it off
        print(f"FAIL guard violation: {error}")
        sys.exit(1)
