"""
office_test.py - Step 1 of docs/office-plan.md: what can Mime do in Word and
Excel today, and which kind of typing would work?

It makes two TEST files in scratch/ (never the user's files), opens them,
moves their windows to the agent screen and tries each action with Mime's
own code, so every action runs inside the usual Guard (cursor and front
window must not change, no fake input).

To CHECK what happened, it reads Word and Excel through their automation
interface (COM). That is only for checking: it never types or clicks with
it. It only looks at the two test files, never at other open documents.

Screenshots are saved to scratch/ (ignored by git) so they can be looked at.

Run:  .venv\\Scripts\\python.exe spike\\office_test.py
"""

import ctypes
import json
import os
import sys
import time
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))

import comtypes                      # noqa: E402  (spike extra)
import comtypes.client                # noqa: E402

from mime import win32                                         # noqa: E402
from mime.actions import Actions, NotPossible, Violation, capture_pixels, encode_png  # noqa: E402
from mime.monitors import Mover                                # noqa: E402
from mime.safety import Safety, Stopped                        # noqa: E402

user32 = ctypes.windll.user32
SCRATCH = ROOT / "scratch"
CONFIG = SCRATCH / "office-config.json"
STATE = SCRATCH / "office-moved-windows.json"
DOCX = SCRATCH / "office-test.docx"
XLSX = SCRATCH / "office-test.xlsx"
WM_CHAR, WM_KEYDOWN, WM_KEYUP, WM_IME_CHAR = 0x0102, 0x0100, 0x0101, 0x0286
UIA = comtypes.client.GetModule("UIAutomationCore.dll")

results = []          # (area, check, ok, detail)


def record(area, check, ok, detail=""):
    results.append((area, check, ok, detail))
    mark = {True: "OK  ", False: "FAIL", None: "INFO"}[ok]
    print(f"{mark} [{area}] {check}  {detail}", flush=True)


# --- the two test files -------------------------------------------------------------
def make_docx(path):
    lines = [f"Mime test line {n}: the quick brown fox jumps over the lazy dog." for n in range(1, 31)]
    body = "".join(f"<w:p><w:r><w:t>{line}</w:t></w:r></w:p>" for line in lines)
    files = {
        "[Content_Types].xml":
            '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/>'
            '<Override PartName="/word/document.xml" ContentType="application/vnd.openxmlformats-officedocument.wordprocessingml.document.main+xml"/></Types>',
        "_rels/.rels":
            '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="word/document.xml"/></Relationships>',
        "word/document.xml":
            '<?xml version="1.0" encoding="UTF-8"?><w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main">'
            f"<w:body>{body}</w:body></w:document>",
    }
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for name, text in files.items():
            z.writestr(name, text)


def make_xlsx(path):
    rows = "".join(f'<row r="{r}"><c r="A{r}" t="inlineStr"><is><t>row {r}</t></is></c></row>' for r in range(1, 41))
    files = {
        "[Content_Types].xml":
            '<?xml version="1.0" encoding="UTF-8"?><Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">'
            '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>'
            '<Default Extension="xml" ContentType="application/xml"/>'
            '<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>'
            '<Override PartName="/xl/worksheets/sheet1.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/></Types>',
        "_rels/.rels":
            '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/></Relationships>',
        "xl/workbook.xml":
            '<?xml version="1.0" encoding="UTF-8"?><workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" '
            'xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">'
            '<sheets><sheet name="Test" sheetId="1" r:id="rId1"/></sheets></workbook>',
        "xl/_rels/workbook.xml.rels":
            '<?xml version="1.0" encoding="UTF-8"?><Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">'
            '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet1.xml"/></Relationships>',
        "xl/worksheets/sheet1.xml":
            '<?xml version="1.0" encoding="UTF-8"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">'
            f"<sheetData>{rows}</sheetData></worksheet>",
    }
    with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
        for name, text in files.items():
            z.writestr(name, text)


# --- helpers --------------------------------------------------------------------------
def find_window(program, title_part, timeout=60):
    end = time.time() + timeout
    while time.time() < end:
        for hwnd in win32.top_level_windows():
            if (title_part in win32.window_text(hwnd)
                    and win32.process_name(win32.thread_and_process(hwnd)[1]).lower() == program):
                return hwnd
        time.sleep(0.5)
    return None


def com_retry(fn, tries=60):
    """Office rejects COM calls while it is busy; try again a few times."""
    for attempt in range(tries):
        try:
            return fn()
        except (comtypes.COMError, OSError):
            if attempt == tries - 1:
                raise
            time.sleep(0.5)


def child_of_class(top, name):
    for child in win32.child_windows(top):
        if win32.class_name(child) == name and user32.IsWindowVisible(child):
            return child
    return None


def classes_inside(top):
    seen = {}
    for child in win32.child_windows(top):
        seen[win32.class_name(child)] = seen.get(win32.class_name(child), 0) + 1
    return ", ".join(f"{name}×{count}" if count > 1 else name for name, count in sorted(seen.items()))


def relative(top, sx, sy):
    left, top_, _, _ = win32.window_rect(top)
    return sx - left, sy - top_


def guarded(actions, top, fn):
    """Run fn inside Mime's Guard; return (ok, guard summary)."""
    try:
        _, summary = actions._guarded(top, fn)
        return True, summary
    except Violation as error:
        return False, str(error)


def post_chars(control, text, how):
    for ch in text:
        code = ord(ch)
        if how == "WM_CHAR":
            win32.post_message(control, WM_CHAR, code, 1)
        elif how == "KEYDOWN+CHAR+KEYUP":
            vk = user32.VkKeyScanW(code) & 0xFF
            scan = user32.MapVirtualKeyW(vk, 0)
            win32.post_message(control, WM_KEYDOWN, vk, 1 | (scan << 16))
            win32.post_message(control, WM_CHAR, code, 1 | (scan << 16))
            win32.post_message(control, WM_KEYUP, vk, 1 | (scan << 16) | (3 << 30))
        elif how == "WM_IME_CHAR":
            win32.post_message(control, WM_IME_CHAR, code, 1)
        elif how == "SETFOCUS+WM_CHAR":
            # Only a message: it tells the control it has the keyboard. It does
            # NOT move the real focus (the Guard checks the front window).
            if ch == text[0]:
                win32.send_message(control, 0x0007, 0, 0)     # WM_SETFOCUS
                time.sleep(0.2)
            win32.post_message(control, WM_CHAR, code, 1)
        time.sleep(0.02)
    time.sleep(0.8)


def screenshot_check(area, actions, top, name):
    try:
        png, width, height = actions.screenshot(top)
        pixels, _, _ = capture_pixels(top)
        sample = pixels[::4 * 97]
        distinct = len(set(sample))
        (SCRATCH / f"office-{name}.png").write_bytes(png)
        record(area, "screenshot has real content (not black)", distinct > 20,
               f"{width}x{height}, {distinct} distinct sampled bytes, saved scratch/office-{name}.png")
    except Exception as error:                      # noqa: BLE001
        record(area, "screenshot", False, repr(error))


def excel_keyboard_control(top):
    """The control Excel itself treats as having the keyboard (its own
    bookkeeping; it does not change the real focus)."""
    from mime.actions import _GUITHREADINFO
    info = _GUITHREADINFO()
    info.cbSize = ctypes.sizeof(info)
    user32.GetGUIThreadInfo(win32.thread_and_process(top)[0], ctypes.byref(info))
    return info.hwndFocus or None


def ui_element_rect(top, automation_id):
    uia = comtypes.CoCreateInstance(UIA.CUIAutomation._reg_clsid_, interface=UIA.IUIAutomation,
                                    clsctx=comtypes.CLSCTX_INPROC_SERVER)
    condition = uia.CreatePropertyCondition(UIA.UIA_AutomationIdPropertyId, automation_id)
    element = uia.ElementFromHandle(top).FindFirst(UIA.TreeScope_Descendants, condition)
    if not element:
        return None
    r = element.CurrentBoundingRectangle
    return (r.left + r.right) // 2, (r.top + r.bottom) // 2


# --- Word -------------------------------------------------------------------------
def word_tests(actions, top):
    area = "Word"
    app = com_retry(lambda: comtypes.client.GetActiveObject("Word.Application", dynamic=True))
    doc = next(d for d in (app.Documents.Item(i) for i in range(1, app.Documents.Count + 1))
               if d.Name.lower() == DOCX.name.lower())
    record(area, "window classes", None, classes_inside(top))
    page = child_of_class(top, "_WwG")
    record(area, "page control _WwG found", page is not None)
    screenshot_check(area, actions, top, "word")

    # click: put the caret at the very start, click in the text, see if it moved
    com_retry(lambda: doc.Range(0, 0).Select())
    left, top_, right, bottom = win32.window_rect(page)
    sx, sy = left + (right - left) // 2, top_ + int((bottom - top_) * 0.45)
    try:
        message = actions.click(top, *relative(top, sx, sy))
        start = com_retry(lambda: app.Selection.Start)
        record(area, "click moves the caret", start > 0, f"caret at {start}; {message}")
    except (NotPossible, Violation, Stopped) as error:
        record(area, "click moves the caret", False, str(error))

    # today's type_text: expected to refuse
    try:
        actions.type_text(top, "x", *relative(top, sx, sy))
        record(area, "today's type_text", None, "it typed (unexpected)")
    except NotPossible as error:
        record(area, "today's type_text refuses", None, str(error)[:110])

    # the candidate ways of typing
    for how in ("WM_CHAR", "KEYDOWN+CHAR+KEYUP", "WM_IME_CHAR", "SETFOCUS+WM_CHAR"):
        marker = f"[{how[:8]}-ok àé]"
        com_retry(lambda: doc.Range(0, 0).Select())
        before = com_retry(lambda: doc.Content.Text)
        ok, guard = guarded(actions, top, lambda: post_chars(page, marker, how))
        after = com_retry(lambda: doc.Content.Text)
        typed = marker in after and marker not in before
        record(area, f"typing with {how}", typed and ok,
               f"text {'arrived' if typed else 'did NOT arrive'}; {guard}")

    # Ctrl+Z, Ctrl+S
    text_before_undo = com_retry(lambda: doc.Content.Text)
    try:
        message = actions.press_keys(top, "ctrl+z", *relative(top, sx, sy))
        changed = com_retry(lambda: doc.Content.Text) != text_before_undo
        record(area, "ctrl+z undoes", changed, message)
    except (NotPossible, Violation, Stopped) as error:
        record(area, "ctrl+z undoes", False, str(error))
    mtime = DOCX.stat().st_mtime
    try:
        message = actions.press_keys(top, "ctrl+s", *relative(top, sx, sy))
        time.sleep(2)
        record(area, "ctrl+s saves", DOCX.stat().st_mtime != mtime, message)
    except (NotPossible, Violation, Stopped) as error:
        record(area, "ctrl+s saves", False, str(error))

    # scroll
    window = com_retry(lambda: doc.ActiveWindow)
    before = com_retry(lambda: window.VerticalPercentScrolled)
    try:
        message = actions.scroll(top, *relative(top, sx, sy), direction="down", amount=5)
        time.sleep(0.5)
        after = com_retry(lambda: window.VerticalPercentScrolled)
        record(area, "scroll moves the page", after != before, f"{before}% -> {after}%; {message}")
    except (NotPossible, Violation, Stopped) as error:
        record(area, "scroll moves the page", False, str(error))

    # ribbon: select the first word, click the Bold button (found by its ID, not its name)
    com_retry(lambda: doc.Range(0, 4).Select())
    point = ui_element_rect(top, "Bold")
    if point is None:
        record(area, "ribbon Bold button found", False, "no element with AutomationId 'Bold'")
    else:
        ribbon_class = win32.class_name(win32.deepest_child_at(top, *point)[0])
        try:
            was = com_retry(lambda: doc.Range(0, 4).Font.Bold)
            message = actions.click(top, *relative(top, *point))
            time.sleep(0.8)
            bold = com_retry(lambda: doc.Range(0, 4).Font.Bold)
            record(area, f"ribbon click (Bold, in a '{ribbon_class}')", bold != was, f"bold {was} -> {bold}; {message}")
        except (NotPossible, Violation, Stopped) as error:
            record(area, f"ribbon click (Bold, in a '{ribbon_class}')", False, str(error))
    screenshot_check(area, actions, top, "word-after")
    com_retry(lambda: doc.Save())


# --- Excel ------------------------------------------------------------------------
def excel_tests(actions, top):
    area = "Excel"
    app = com_retry(lambda: comtypes.client.GetActiveObject("Excel.Application", dynamic=True))
    book = next(b for b in (app.Workbooks.Item(i) for i in range(1, app.Workbooks.Count + 1))
                if b.Name.lower() == XLSX.name.lower())
    sheet = book.Worksheets.Item(1)
    record(area, "window classes", None, classes_inside(top))
    grid = child_of_class(top, "EXCEL7")
    record(area, "grid control EXCEL7 found", grid is not None)
    screenshot_check(area, actions, top, "excel")

    # click a cell: compare the active cell with the cell under the point
    com_retry(lambda: sheet.Range("A1").Select())
    left, top_, right, bottom = win32.window_rect(grid)
    sx, sy = left + int((right - left) * 0.35), top_ + int((bottom - top_) * 0.3)
    under = com_retry(lambda: app.ActiveWindow.RangeFromPoint(sx, sy))
    expected = com_retry(lambda: under.Address()) if under is not None else "?"
    try:
        message = actions.click(top, *relative(top, sx, sy))
        time.sleep(0.5)
        active = com_retry(lambda: app.ActiveCell.Address())
        record(area, "click selects the cell under the point", active == expected and active != "$A$1",
               f"active {active}, expected {expected}; {message}")
    except (NotPossible, Violation, Stopped) as error:
        record(area, "click selects the cell under the point", False, str(error))

    try:
        actions.type_text(top, "x", *relative(top, sx, sy))
        record(area, "today's type_text", None, "it typed (unexpected)")
    except NotPossible as error:
        record(area, "today's type_text refuses", None, str(error)[:110])

    # Typing starts Excel's cell editor (a hidden 'EXCEL6' control that Excel
    # itself treats as having the keyboard). Enter must go THERE to finish the
    # edit; while a cell is being edited, Excel refuses automation calls.
    com_retry(lambda: [sheet.Range(f"C{r}").ClearContents() for r in range(3, 7)])
    for row, how in ((3, "WM_CHAR"), (4, "KEYDOWN+CHAR+KEYUP"), (5, "WM_IME_CHAR"), (6, "SETFOCUS+WM_CHAR")):
        cell = f"C{row}"
        com_retry(lambda: sheet.Range(cell).Select())
        ok, guard = guarded(actions, top, lambda: post_chars(grid, "42", how))
        editor = excel_keyboard_control(top)

        def enter():
            scan = user32.MapVirtualKeyW(0x0D, 0)
            win32.post_message(editor or grid, WM_KEYDOWN, 0x0D, 1 | (scan << 16))
            win32.post_message(editor or grid, WM_KEYUP, 0x0D, 1 | (scan << 16) | (3 << 30))
            time.sleep(0.8)

        ok2, guard2 = guarded(actions, top, enter)
        value = com_retry(lambda: sheet.Range(cell).Value2)
        record(area, f"typing with {how} + Enter to '{win32.class_name(editor) if editor else 'grid'}'",
               value == 42 and ok and ok2, f"{cell} = {value!r}; typing {guard}; enter {guard2}")

    mtime = XLSX.stat().st_mtime
    try:
        message = actions.press_keys(top, "ctrl+s", *relative(top, sx, sy))
        time.sleep(2)
        record(area, "ctrl+s saves", XLSX.stat().st_mtime != mtime, message)
    except (NotPossible, Violation, Stopped) as error:
        record(area, "ctrl+s saves", False, str(error))

    before = com_retry(lambda: app.ActiveWindow.ScrollRow)
    try:
        message = actions.scroll(top, *relative(top, sx, sy), direction="down", amount=5)
        time.sleep(0.5)
        after = com_retry(lambda: app.ActiveWindow.ScrollRow)
        record(area, "scroll moves the sheet", after != before, f"row {before} -> {after}; {message}")
    except (NotPossible, Violation, Stopped) as error:
        record(area, "scroll moves the sheet", False, str(error))

    com_retry(lambda: sheet.Range("A2").Select())
    point = ui_element_rect(top, "Bold")
    if point is None:
        record(area, "ribbon Bold button found", False, "no element with AutomationId 'Bold'")
    else:
        ribbon_class = win32.class_name(win32.deepest_child_at(top, *point)[0])
        try:
            was = com_retry(lambda: sheet.Range("A2").Font.Bold)
            message = actions.click(top, *relative(top, *point))
            time.sleep(0.8)
            bold = com_retry(lambda: sheet.Range("A2").Font.Bold)
            record(area, f"ribbon click (Bold, in a '{ribbon_class}')", bold != was, f"bold {was} -> {bold}; {message}")
        except (NotPossible, Violation, Stopped) as error:
            record(area, f"ribbon click (Bold, in a '{ribbon_class}')", False, str(error))
    screenshot_check(area, actions, top, "excel-after")
    com_retry(lambda: book.Save())


# --- main ---------------------------------------------------------------------------
def prepare(program, path, title_part):
    """Open the test file if needed; un-maximize it; return its window."""
    hwnd = find_window(program, title_part, timeout=1)
    if hwnd is None:
        os.startfile(str(path))                       # opens in Word/Excel (comes to the front once)
        hwnd = find_window(program, title_part)
    if hwnd is None:
        return None, "did not open"
    time.sleep(3)
    note = "opened maximized" if user32.IsZoomed(hwnd) else "opened as a normal window"
    if user32.IsZoomed(hwnd):
        user32.ShowWindow(hwnd, 9)                    # SW_RESTORE (setup only, before measuring)
        time.sleep(1)
    return hwnd, note


def main():
    SCRATCH.mkdir(exist_ok=True)
    if not DOCX.exists():
        make_docx(DOCX)
    if not XLSX.exists():
        make_xlsx(XLSX)
    CONFIG.write_text(json.dumps({"allow": [
        {"program": "winword.exe", "title_contains": "office-test"},
        {"program": "excel.exe", "title_contains": "office-test"},
    ]}), encoding="utf-8")

    word, word_note = prepare("winword.exe", DOCX, "office-test")
    excel, excel_note = prepare("excel.exe", XLSX, "office-test")
    record("Word", "test window", word is not None, word_note)
    record("Excel", "test window", excel is not None, excel_note)
    time.sleep(2)

    mover = Mover(state_file=STATE)
    for area, top, tests in (("Word", word, word_tests), ("Excel", excel, excel_tests)):
        if top is None:
            continue
        actions = Actions(Safety(CONFIG), mover)       # a fresh one: a guard alarm stops the old one
        try:
            record(area, "move to the agent screen", True, actions.move_to_agent_screen(top))
        except (NotPossible, Violation, Stopped) as error:
            record(area, "move to the agent screen", False, str(error))
        try:
            tests(actions, top)
        except Exception as error:                     # noqa: BLE001
            record(area, "test crashed", False, repr(error))
        finally:
            try:
                Actions(Safety(CONFIG), mover).move_back(top)
            except Exception as error:                 # noqa: BLE001
                record(area, "move back", False, repr(error))

    (SCRATCH / "office-spike-result.json").write_text(json.dumps(results, indent=1), encoding="utf-8")
    failed = [r for r in results if r[2] is False]
    print(f"\n{sum(1 for r in results if r[2])} OK, {len(failed)} FAIL")


if __name__ == "__main__":
    main()
