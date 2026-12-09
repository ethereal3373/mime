"""
test_office_typing.py - typing in Word and Excel, with the guard each time.

Needs the two Office test windows open (made by spike/office_test.py):
scratch/office-test.docx in Word and scratch/office-test.xlsx in Excel.
On a PC without Microsoft Office the test is skipped.

The results are read back through Office's automation interface (Mime's
own office.Dispatch, read-only use), only from these two test windows.

Both windows are moved to the agent screen first (as in real use) and back
after.

Word:  typing at the cursor, a new line making a new paragraph, typing at a
       point, and the refusals (replace_all, a point off the page, keys).
Excel: a number into a cell, tab and new line moving to the next cell,
       typing at a point, ten cells in a row (each with the guard), arrow
       keys and Enter, the refusal of Ctrl shortcuts, and a simulated
       Office pop-up.

Run:  .venv\\Scripts\\python.exe -m tests.test_office_typing
"""

import json
import sys
import time
import winreg
from pathlib import Path

from mime import office, win32
from mime.actions import Actions, NotPossible
from mime.monitors import Mover
from mime.office import Apartment, window_object
from mime.safety import Safety

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-office-config.json"
STATE = ROOT / "scratch" / "test-office-moved-windows.json"


def office_installed():
    for exe in ("winword.exe", "excel.exe"):
        try:
            winreg.CloseKey(winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,
                                           rf"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe}"))
        except OSError:
            return False
    return True


def find(class_name):
    return next((h for h in win32.top_level_windows()
                 if win32.class_name(h) == class_name and "office-test" in win32.window_text(h)), None)


def word_text(page):
    with Apartment(), window_object(page) as window, window.get("Document") as doc, \
            doc.get("Content") as content:
        return content.get("Text")


def word_caret_to_start(page):
    with Apartment(), window_object(page) as window, window.get("Selection") as selection:
        selection.call("HomeKey", 6)                       # 6 = the start of the document


def excel_cell(grid, address, select=False, clear=False):
    with Apartment(), window_object(grid) as window, window.get("ActiveSheet") as sheet, \
            sheet.get("Range", address) as cell:
        if clear:
            cell.call("ClearContents")
        if select:
            cell.call("Select")
        return cell.get("Value2")


def excel_active(grid):
    with Apartment(), window_object(grid) as window, window.get("ActiveCell") as cell:
        return cell.get("Address")


def excel_cell_at(grid, sx, sy):
    with Apartment(), window_object(grid) as window, window.call("RangeFromPoint", sx, sy) as cell:
        return cell.get("Address").replace("$", "")


def main():
    if not office_installed():
        print("OK   skipped: Microsoft Office is not installed")
        return 0
    word_top, excel_top = find("OpusApp"), find("XLMAIN")
    if not (word_top and excel_top):
        print("FAIL the Office test windows are open  - run spike\\office_test.py once to open them")
        return 1
    CONFIG.write_text(json.dumps({"allow": [
        {"program": "winword.exe", "title_contains": "office-test"},
        {"program": "excel.exe", "title_contains": "office-test"}]}), encoding="utf-8")
    mover = Mover(state_file=STATE)
    actions = Actions(Safety(CONFIG), mover)
    results = []
    moved = []
    for top in (word_top, excel_top):         # like real use: on the agent screen
        try:
            actions.move_to_agent_screen(top)
            moved.append(top)
        except NotPossible as error:
            print(f"note: stays where it is ({error})")
    try:
        return run_checks(actions, word_top, excel_top, results)
    finally:
        for top in moved:
            Actions(Safety(CONFIG), mover).move_back(top)


def run_checks(actions, word_top, excel_top, results):
    stamp = int(time.time()) % 100000

    def check(name, ok, detail=""):
        results.append((name, bool(ok), detail))

    def passed(message):
        return "guard: PASS" in message

    def refused(fn, words):
        try:
            fn()
            return False
        except NotPossible as error:
            return words in str(error)

    # --- Word ---------------------------------------------------------------------
    page = office.visible_child(word_top, office.WORD_PAGE)
    left, top, right, bottom = win32.window_rect(word_top)
    word_caret_to_start(page)
    marker = f"Mime-{stamp} àé"
    message = actions.type_text(word_top, marker)
    check("Word: typing at the cursor", marker in word_text(page) and passed(message), message)
    check("Word: it reports how many characters arrived", f"typed {len(marker)} characters" in message)

    message = actions.type_text(word_top, f"\nline two {stamp}")
    check("Word: a new line starts a new paragraph", f"\rline two {stamp}" in word_text(page)
          and passed(message), message)

    word_caret_to_start(page)
    pl, pt, pr, pb = win32.window_rect(page)
    px, py = (pl + pr) // 2 - left, pt + int((pb - pt) * 0.45) - top
    marker = f"[at-a-point-{stamp}]"
    message = actions.type_text(word_top, marker, px, py)
    text = word_text(page)
    check("Word: typing at a point (the click moves the cursor first)",
          text.find(marker) > 0 and passed(message), message)

    check("Word: replace_all is refused", refused(
        lambda: actions.type_text(word_top, "x", replace_all=True), "not available in Word"))
    check("Word: a point off the page is refused", refused(
        lambda: actions.type_text(word_top, "x", 10, 5), "not on Word's page"))
    check("Word: press_keys is refused with advice", refused(
        lambda: actions.press_keys(word_top, "ctrl+s"), "Word ignores keys"))

    # --- Excel --------------------------------------------------------------------
    grid = office.visible_child(excel_top, office.EXCEL_GRID)
    left, top, right, bottom = win32.window_rect(excel_top)

    excel_cell(grid, "C10", select=True, clear=True)
    message = actions.type_text(excel_top, "42")
    check("Excel: a number into the selected cell", excel_cell(grid, "C10") == 42 and passed(message),
          message)
    check("Excel: the edit was finished (Excel answers again)", excel_active(grid) == "$C$11")

    for address in ("E10", "F10", "E11", "F11"):
        excel_cell(grid, address, clear=True)
    excel_cell(grid, "E10", select=True)
    message = actions.type_text(excel_top, "a\tb\nc")
    values = {a: excel_cell(grid, a) for a in ("E10", "F10", "E11", "F11")}
    check("Excel: a tab moves right, a new line moves down",
          values["E10"] == "a" and values["F10"] == "b" and "c" in (values["E11"], values["F11"])
          and passed(message), f"{values}")

    gl, gt, gr, gb = win32.window_rect(grid)
    sx, sy = gl + int((gr - gl) * 0.35), gt + int((gb - gt) * 0.4)
    address = excel_cell_at(grid, sx, sy)
    excel_cell(grid, address, clear=True)
    excel_cell(grid, "A1", select=True)
    message = actions.type_text(excel_top, "7", sx - left, sy - top)
    check(f"Excel: typing at a point goes into the cell under it ({address})",
          excel_cell(grid, address) == 7 and passed(message), message)

    guards = []
    for n in range(10):
        excel_cell(grid, f"H{20 + n}", select=True, clear=True)
        guards.append(passed(actions.type_text(excel_top, str(n + 1))))
    typed = sum(excel_cell(grid, f"H{20 + n}") == n + 1 for n in range(10))
    check("Excel: ten cells in a row, guard passed every time",
          typed == 10 and all(guards), f"{typed} of 10 typed, {sum(guards)} guards passed")

    excel_cell(grid, "C30", select=True)
    message = actions.press_keys(excel_top, "down")
    check("Excel: an arrow key moves the selection", excel_active(grid) == "$C$31" and passed(message),
          message)
    message = actions.press_keys(excel_top, "enter")
    check("Excel: Enter moves the selection", excel_active(grid) == "$C$32" and passed(message), message)
    check("Excel: Ctrl shortcuts are refused with advice", refused(
        lambda: actions.press_keys(excel_top, "ctrl+s"), "Excel ignores Ctrl"))

    real = office.user32.IsWindowEnabled
    office.user32.IsWindowEnabled = lambda hwnd: 0 if hwnd == excel_top else real(hwnd)
    try:
        check("Excel: an Office pop-up is reported (simulated)", refused(
            lambda: actions.type_text(excel_top, "1"), "pop-up"))
    finally:
        office.user32.IsWindowEnabled = real

    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {detail}"))
    return 0 if all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
