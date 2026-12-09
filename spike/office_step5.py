"""
office_step5.py - Step 5 of docs/office-plan.md, measured on the TEST windows
(scratch/office-test.docx and .xlsx, opened by office_test.py).

  link     A test cell in Excel links to Notepad. Mime clicks it the normal way
           (posted mouse messages). Which window appears: a warning, or
           Notepad itself? Whatever appears is written down and closed.

  max      The Word test window is maximized (setup), then moved to the agent
           screen and back with SetWindowPos only, keeping it maximized. Does
           it stay there, stay maximized, keep working, and never come to the
           front?

Run:  .venv\\Scripts\\python.exe spike\\office_step5.py link|max
"""

import ctypes
import json
import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

from mime import office, win32                          # noqa: E402
from mime.actions import Actions, capture_pixels        # noqa: E402
from mime.guard import Guard                             # noqa: E402
from mime.monitors import agent_monitor, monitor_of, MOVE_FLAGS   # noqa: E402
from mime.office import Apartment, window_object         # noqa: E402
from mime.safety import Safety                           # noqa: E402

user32 = ctypes.windll.user32
CONFIG = ROOT / "scratch" / "office-config.json"
NOTEPAD = r"C:\Windows\System32\notepad.exe"


def find(class_name):
    return next((h for h in win32.top_level_windows()
                 if win32.class_name(h) == class_name and "office-test" in win32.window_text(h)), None)


def describe(h):
    owner = user32.GetWindow(h, 4)
    return {"class": win32.class_name(h), "title": win32.window_text(h),
            "program": win32.process_name(win32.thread_and_process(h)[1]),
            "owner_class": win32.class_name(owner) if owner else None,
            "inside": sorted({win32.class_name(c) for c in win32.child_windows(h)})}


def visible_tops():
    return {h for h in win32.top_level_windows() if user32.IsWindowVisible(h)}


def link_test():
    top = find("XLMAIN")
    grid = office.visible_child(top, office.EXCEL_GRID)
    # Setup with the spike's helper library (Mime's own bridge can't set values).
    import comtypes.client
    app = comtypes.client.GetActiveObject("Excel.Application", dynamic=True)
    sheet = app.Workbooks.Item("office-test.xlsx").Worksheets.Item(1)
    sheet.Range("E2").Formula = f'=HYPERLINK("{NOTEPAD}","test link")'
    sheet.Range("A1").Select()
    del sheet, app
    gl, gt, gr, gb = win32.window_rect(grid)
    point = None
    with Apartment(), window_object(grid) as window:
        for y in range(gt + 5, gt + 150, 4):
            for x in range(gl + 30, gr - 30, 12):
                cell = window.call("RangeFromPoint", x, y)
                if cell is None:
                    continue
                with cell:
                    if cell.get("Address") == "$E$2":
                        point = (x + 6, y + 2)
                        break
            if point:
                break
    print("E2 holds:", end=" ")
    with Apartment(), window_object(grid) as window, window.get("ActiveSheet") as sheet, \
            sheet.get("Range", "E2") as cell:
        print(repr(cell.get("Formula")), "| on screen at", point, flush=True)
    if not point:
        return

    actions = Actions(Safety(CONFIG))
    before = visible_tops()
    left, top_ = win32.window_rect(top)[:2]
    try:
        print("click:", actions.click(top, point[0] - left, point[1] - top_), flush=True)
    except Exception as error:                              # noqa: BLE001
        print("click:", error, flush=True)
    time.sleep(5)
    new = visible_tops() - before
    print("new windows:", json.dumps([describe(h) for h in new], ensure_ascii=False), flush=True)
    for h in new:
        win32.post_message(h, 0x0100, 0x1B, 1)             # Escape (= "No" / cancel)
        win32.post_message(h, 0x0010)                       # WM_CLOSE
    time.sleep(1.5)
    print("still open:", [describe(h)["class"] for h in new if user32.IsWindow(h) and user32.IsWindowVisible(h)])
    with Apartment(), window_object(grid) as window, window.get("ActiveSheet") as sheet, \
            sheet.get("Range", "E2") as cell:
        cell.call("ClearContents")


def max_test():
    top = find("OpusApp")
    page = office.visible_child(top, office.WORD_PAGE)
    if not user32.IsZoomed(top):
        user32.ShowWindow(top, 3)                           # SW_MAXIMIZE (setup only)
        time.sleep(2)
    print("maximized:", bool(user32.IsZoomed(top)), win32.window_rect(top), flush=True)
    original = win32.window_rect(top)
    here = monitor_of(original)
    target = agent_monitor(CONFIG)
    # Same place relative to the screen's work area (a maximized window hangs
    # a few pixels over the edges), sized to the agent screen's work area.
    dx, dy = original[0] - here["work"][0], original[1] - here["work"][1]
    extra_w = (original[2] - original[0]) - (here["work"][2] - here["work"][0])
    extra_h = (original[3] - original[1]) - (here["work"][3] - here["work"][1])
    tl, tt, tr, tb = target["work"]
    x, y, w, h = tl + dx, tt + dy, (tr - tl) + extra_w, (tb - tt) + extra_h

    with Guard(top) as guard:
        user32.SetWindowPos(top, None, x, y, w, h, MOVE_FLAGS)
        time.sleep(2)
    print("moved:", win32.window_rect(top), "| still maximized:", bool(user32.IsZoomed(top)),
          "| on", (monitor_of(win32.window_rect(top)) or {}).get("device"), "|", guard.summary(), flush=True)
    pixels, width, height = capture_pixels(top)
    print("screenshot:", width, "x", height, "distinct sampled bytes:", len(set(pixels[::4 * 97])), flush=True)
    with Guard(top) as guard:
        moved = office.word_type(top, page, " [typed while maximized on the agent screen]")
    print("typing:", moved, "characters |", guard.summary(), flush=True)
    time.sleep(3)
    print("3 s later:", win32.window_rect(top), "| still maximized:", bool(user32.IsZoomed(top)), flush=True)
    with Guard(top) as guard:
        user32.SetWindowPos(top, None, original[0], original[1], original[2] - original[0],
                            original[3] - original[1], MOVE_FLAGS)
        time.sleep(1)
    print("back:", win32.window_rect(top) == original, win32.window_rect(top),
          "| still maximized:", bool(user32.IsZoomed(top)), "|", guard.summary(), flush=True)


if __name__ == "__main__":
    {"link": link_test, "max": max_test}[sys.argv[1]]()
