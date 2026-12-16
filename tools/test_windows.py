"""
test_windows.py - open (or close) the three windows that the tests on the real
screen use: Notepad with scratch/test.txt, Word and Excel with scratch/office-test.*.
They come to the front for a moment; then the window you had in front is put back.
Other windows of these programs are never touched.

    .venv\\Scripts\\python.exe tools\\test_windows.py open
    .venv\\Scripts\\python.exe tools\\test_windows.py close
"""

import os
import subprocess
import sys
import time
import zipfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
from tests.support import win32  # noqa: E402
from tests.support.office import office_installed  # noqa: E402

SCRATCH = ROOT / "scratch"
WM_CLOSE, SW_RESTORE = 0x0010, 9


# --- the two Office documents, written by hand: no library needed ----------------------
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


# --- the windows --------------------------------------------------------------------------
def find(program, title):
    return next((h for h in win32.top_level_windows() if title in win32.window_text(h)
                 and win32.process_name(win32.thread_and_process(h)[1]).lower() == program), None)


def open_one(program, file, start):
    window = find(program, file.stem)
    if not window:
        start()
        end = time.time() + 60
        while not window and time.time() < end:
            time.sleep(0.5)
            window = find(program, file.stem)
        time.sleep(3)                                # (it goes on loading)
    if window and win32.user32.IsZoomed(window):
        win32.user32.ShowWindow(window, SW_RESTORE)
    print(f"{program}: {'open' if window else 'did NOT open'}")


def open_all():
    SCRATCH.mkdir(exist_ok=True)
    front = win32.user32.GetForegroundWindow()
    text, word, excel = SCRATCH / "test.txt", SCRATCH / "office-test.docx", SCRATCH / "office-test.xlsx"
    if not text.exists():
        text.write_text("Mime's test file.\n", encoding="utf-8")
    if office_installed():
        for program, file, make in (("excel.exe", excel, make_xlsx), ("winword.exe", word, make_docx)):
            if not file.exists():
                make(file)
            open_one(program, file, lambda file=file: os.startfile(str(file)))
    else:
        print("Microsoft Office is not installed: without Word and Excel")
    open_one("notepad.exe", text, lambda: subprocess.Popen(["notepad.exe", str(text)]))
    win32.user32.SetForegroundWindow(front)


def close_all():
    for program, title in (("notepad.exe", "test.txt"), ("winword.exe", "office-test"), ("excel.exe", "office-test")):
        window = find(program, title)
        if window:
            win32.post_message(window, WM_CLOSE, 0, 0)
            print(f"{program}: closing")


if __name__ == "__main__":
    {"open": open_all, "close": close_all}[sys.argv[1]]()
