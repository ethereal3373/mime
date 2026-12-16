"""
test_office.py - Word and Excel, whose documents take no ordinary keyboard messages.

Needs the real screen and the two test documents (tools/test_windows.py open).
What really arrived is read back from the documents, through Office itself.
Without Microsoft Office there is nothing to test, and it says so.
Best with your hands off mouse and keyboard.
Run:  .venv\\Scripts\\python.exe -m tests.test_office
"""

import time

from tests.support import checks, office, server, win32
from tests.support.guard import Guard
from tests.support.office import (Apartment, excel_active, excel_cell, excel_cell_at, find, point_where, window_object, word_caret_to_start,
                                  word_text)

LINK = r"C:\Windows\System32\notepad.exe"


class App:
    """Mime, used on one window; the window's place, to turn screen points into window points."""

    def __init__(self, mime, top):
        self.mime, self.top = mime, top
        self.left, self.upper = win32.window_rect(top)[:2]

    def __call__(self, tool, **arguments):
        """(refused?, the answer)"""
        if "at" in arguments:
            x, y = arguments.pop("at")
            arguments.update(x=x - self.left, y=y - self.upper)
        return self.mime.call(tool, window_id=int(self.top), **arguments)[:2]


def good(answer):
    return not answer[0] and "guard: PASS" in answer[1]


def open_windows():
    return {h for h in win32.top_level_windows() if win32.user32.IsWindowVisible(h)}


def word(check, app):
    page = office.visible_child(app.top, office.WORD_PAGE)
    stamp = int(time.time()) % 100000
    left, top, right, bottom = win32.window_rect(page)
    middle = (left + right) // 2, top + int((bottom - top) * 0.45)

    word_caret_to_start(page)
    said = app("type_text", text=f"Mime-{stamp} àé")
    check("Word: typing at the cursor", good(said) and f"Mime-{stamp} àé" in word_text(page), said)
    said = app("type_text", text=f"\nline two {stamp}")
    check("  ...a new line is a new paragraph", good(said) and f"\rline two {stamp}" in word_text(page), said)
    word_caret_to_start(page)
    said = app("type_text", text=f"[here {stamp}]", at=middle)
    check("  ...typing at a point", good(said) and word_text(page).find(f"[here {stamp}]") > 0, said)
    for name, words, tool, arguments in (
            ("replacing everything", "not available in Word", "type_text", dict(text="x", replace_all=True)),
            ("a point off the page", "not on Word's page", "type_text", dict(text="x", x=10, y=5)),
            ("keys", "Word ignores keys", "press_keys", dict(keys="ctrl+s"))):
        refused, said = app(tool, **arguments)
        check(f"  ...refused, and why: {name}", refused and words in said, said)

    with Apartment(), window_object(page) as window, window.get("Document") as doc, doc.get("Range", 0, 4) as words, doc.get("Hyperlinks") as links:
        with links.call("Add", words, LINK) as added, added.get("Range") as text:
            start, end = text.get("Start"), text.get("End")
    try:
        spot, before = point_where(page, lambda found: start <= found.get("Start") < min(end, start + 2)), open_windows()
        said = app("click", at=spot)
        time.sleep(2)
        check("  ...a click on a link only moves the cursor", good(said) and open_windows() == before, said)
    finally:
        with Apartment(), window_object(page) as window, window.get("Document") as doc, doc.get("Hyperlinks") as links:
            while links.get("Count"):
                with links.call("Item", 1) as link:
                    link.call("Delete")              # (the text stays)


def excel(check, app):
    grid = office.visible_child(app.top, office.EXCEL_GRID)
    cell = lambda address, **more: excel_cell(grid, address, **more)
    cell("C10", select=True, clear=True)
    said = app("type_text", text="42")
    check("Excel: a number into the chosen cell", good(said) and cell("C10") == 42 and excel_active(grid) == "$C$11", (said, cell("C10")))
    for address in ("E10", "F10", "E11", "F11"):
        cell(address, clear=True)
    cell("E10", select=True)
    said = app("type_text", text="a\tb\nc")
    check("  ...a tab goes right, a new line down", good(said) and cell("E10") == "a" and cell("F10") == "b" and "c" in (cell("E11"), cell("F11")), said)
    done = 0
    for row in range(20, 30):
        cell(f"H{row}", select=True, clear=True)
        done += good(app("type_text", text=str(row))) and cell(f"H{row}") == row
    check("  ...ten cells one after the other", done == 10, done)
    cell("C30", select=True)
    places = []
    for key in ("down", "enter", "tab"):
        app("press_keys", keys=key)
        places.append(excel_active(grid))
    check("  ...arrow, Enter and Tab move the choice", places == ["$C$31", "$C$32", "$D$32"], places)
    refused, said = app("press_keys", keys="ctrl+s")
    check("  ...Ctrl shortcuts are refused, and why", refused and "Excel ignores Ctrl" in said, said)

    left, top, right, bottom = win32.window_rect(grid)
    spot = left + int((right - left) * 0.35), top + int((bottom - top) * 0.4)
    cell("A1", select=True)
    address = excel_cell_at(grid, *spot)
    cell(address, clear=True)
    said = app("type_text", text="7", at=spot)
    check("  ...typing at a point: into the cell there", good(said) and cell(address) == 7, (address, said))

    with Apartment(), window_object(grid) as window, window.get("VisibleRange") as visible:
        address = f"$L${visible.get('Row') + 3}"
    with Apartment(), window_object(grid) as window, window.get("ActiveSheet") as sheet, sheet.get("Range", address) as place, \
            sheet.get("Hyperlinks") as links:
        place.call("ClearContents")
        links.call("Add", place, LINK).release()
    try:
        spot, before = point_where(grid, lambda found: found.get("Address") == address), open_windows()
        click, typing = app("click", at=spot), app("type_text", text="x", at=spot)
        time.sleep(1)
        check("  ...a cell with a link: clicking and typing are refused, nothing opens", click[0] and typing[0] and "holds a link" in click[1]
              and "holds a link" in typing[1] and open_windows() == before, (click, typing))
    finally:
        with Apartment(), window_object(grid) as window, window.get("ActiveSheet") as sheet, sheet.get("Range", address) as place:
            with place.get("Hyperlinks") as links:
                links.call("Delete")
            place.call("ClearContents")

    win32.user32.EnableWindow(app.top, False)        # what an Office message does to the window behind it
    try:
        answers = app("type_text", text="1"), app("press_keys", keys="enter")
    finally:
        win32.user32.EnableWindow(app.top, True)
    check("  ...behind an Office message: refused, and why", all(refused and "showing a pop-up" in said for refused, said in answers), answers)


def test(check):
    if not office.office_installed():
        check("skipped: Microsoft Office is not installed", True)
        return
    windows = {"Word": find("OpusApp"), "Excel": find("XLMAIN")}
    check("the two test documents are open (tools/test_windows.py open)", all(windows.values()), windows)
    if not all(windows.values()):
        return
    server.write_config({"preview": "hotkey_only", "allow": [{"program": "winword.exe", "title_contains": "office-test"},
                                                             {"program": "excel.exe", "title_contains": "office-test"}]})
    for name, part in (("Word", word), ("Excel", excel)):
        front = server.FrontWatch(windows[name])
        front.start()
        with Guard(windows[name]) as outside:
            mime = server.Running()
            try:
                part(check, App(mime, windows[name]))
            finally:
                mime.end()
        front.going = False
        front.join()
        check(f"{name}: no fake input, and never in front", front.looks > 500 and not front.seen and not outside.watcher.injected_mouse
              and not outside.watcher.injected_keys, (front.looks, front.seen, outside.summary()))


if __name__ == "__main__":
    checks.run(test)
