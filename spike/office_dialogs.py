"""
office_dialogs.py - Step 3 of docs/office-plan.md: which windows does Office
use for its risky features, so Mime can always refuse them?

  - the macro editor (Visual Basic for Applications)
  - the "Macros" list (it can run any macro the person has)
  - the Options window (its Trust Center can switch macros on)
  - the "this link may be harmful" warning

It works only on the two TEST windows from office_test.py (scratch/), which
must be open. It moves them to the agent screen, opens each window with
Office's own command (the same as clicking the ribbon button), writes down
its class, title and owner, and closes it again. Nothing is clicked inside.

Run:  .venv\\Scripts\\python.exe spike\\office_dialogs.py
"""

import ctypes
import json
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
sys.path.insert(0, str(ROOT / "spike"))

import comtypes                      # noqa: E402
import comtypes.client                # noqa: E402

from mime import win32               # noqa: E402
from mime.actions import Actions     # noqa: E402
from mime.monitors import Mover      # noqa: E402
from mime.safety import Safety       # noqa: E402
from office_test import CONFIG, STATE, find_window, classes_inside   # noqa: E402

user32 = ctypes.windll.user32
GW_OWNER, WM_CLOSE, WM_KEYDOWN, VK_ESCAPE = 4, 0x0010, 0x0100, 0x1B
found = []


def process_windows(pid):
    return {h for h in win32.top_level_windows()
            if win32.thread_and_process(h)[1] == pid and user32.IsWindowVisible(h)}


def describe(h):
    owner = user32.GetWindow(h, GW_OWNER)
    return {"class": win32.class_name(h), "title": win32.window_text(h),
            "owner_class": win32.class_name(owner) if owner else None,
            "enabled": bool(user32.IsWindowEnabled(h)), "inside": classes_inside(h)}


def try_open(app_name, label, prog_id, command, top):
    """Run 'command(app)' in its own thread (it may wait until the window
    closes), note the new windows, then close them."""
    pid = win32.thread_and_process(top)[1]
    before_windows = process_windows(pid)
    front_before = user32.GetForegroundWindow()
    error = []

    def run():
        comtypes.CoInitialize()
        try:
            app = comtypes.client.GetActiveObject(prog_id, dynamic=True)
            command(app)
        except Exception as e:                   # noqa: BLE001
            error.append(repr(e)[:150])
        finally:
            comtypes.CoUninitialize()

    thread = threading.Thread(target=run, daemon=True)
    thread.start()
    new = set()
    for _ in range(30):                          # up to 6 s for the window to appear
        time.sleep(0.2)
        new = process_windows(pid) - before_windows
        if new:
            time.sleep(1)
            new = process_windows(pid) - before_windows
            break
    front_after = user32.GetForegroundWindow()
    entry = {"app": app_name, "what": label, "windows": [describe(h) for h in new],
             "main_window_disabled": not user32.IsWindowEnabled(top),
             "came_to_front": front_after != front_before
             and win32.thread_and_process(front_after)[1] == pid,
             "error": error[0] if error else None}
    found.append(entry)
    print(json.dumps(entry, ensure_ascii=False), flush=True)
    for h in new:                                # close: WM_CLOSE, then Escape if needed
        win32.post_message(h, WM_CLOSE)
    time.sleep(1.5)
    for h in new:
        if user32.IsWindow(h) and user32.IsWindowVisible(h):
            win32.post_message(h, WM_KEYDOWN, VK_ESCAPE, 1)
    thread.join(timeout=10)
    still = [describe(h) for h in new if user32.IsWindow(h) and user32.IsWindowVisible(h)]
    if still:
        print("   NOT CLOSED:", still, flush=True)


def main():
    word = find_window("winword.exe", "office-test", timeout=2)
    excel = find_window("excel.exe", "office-test", timeout=2)
    if not (word and excel):
        print("Open the test windows first: spike\\office_test.py")
        return 1
    mover = Mover(state_file=STATE)
    actions = Actions(Safety(CONFIG), mover)
    for top in (word, excel):
        if not mover.is_moved(top):
            print(actions.move_to_agent_screen(top))
    try:
        for app_name, prog_id, top in (("Word", "Word.Application", word),
                                        ("Excel", "Excel.Application", excel)):
            try_open(app_name, "macro editor", prog_id,
                     lambda app: app.CommandBars.ExecuteMso("VisualBasic"), top)
            try_open(app_name, "Macros list", prog_id,
                     lambda app: app.CommandBars.ExecuteMso("PlayMacro"), top)
            try_open(app_name, "Options window", prog_id,
                     lambda app: app.CommandBars.ExecuteMso("ApplicationOptionsDialog"), top)

        # The link warning: a test cell links to Notepad, then the link is followed.
        def follow_link(app):
            sheet = app.Workbooks.Item("office-test.xlsx").Worksheets.Item(1)
            link = sheet.Hyperlinks.Add(sheet.Range("E2"), r"C:\Windows\System32\notepad.exe")
            link.Follow()
        notepads_before = {h for h in win32.top_level_windows() if win32.class_name(h) == "Notepad"}
        try_open("Excel", "link warning", "Excel.Application", follow_link, excel)
        extra = {h for h in win32.top_level_windows() if win32.class_name(h) == "Notepad"} - notepads_before
        print("Notepad opened by the link:", len(extra), flush=True)
        for h in extra:
            win32.post_message(h, WM_CLOSE)
    finally:
        for top in (word, excel):
            try:
                Actions(Safety(CONFIG), mover).move_back(top)
            except Exception as error:           # noqa: BLE001
                print("move back:", error)
    (ROOT / "scratch" / "office-dialogs-result.json").write_text(
        json.dumps(found, indent=1, ensure_ascii=False), encoding="utf-8")
    return 0


if __name__ == "__main__":
    sys.exit(main())
