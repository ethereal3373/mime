"""
test_record.py - record_window: a short recording as one picture with several
small ones. A program on an invisible desktop shows a bar that moves with the
clock and prints where it is, so each small picture can be checked.

You can use the PC normally while it runs (or: tools/hidden_test.py test_record).
Run:  .venv\\Scripts\\python.exe -m tests.test_record
"""

import base64
import re
import shutil
import sys
import threading
import time

from tests.support.server import server_running
from tests import test_programs as base
from tests.support import server as rust
from tests.support.picture import unpack
from tests.test_programs import PROJECT, PYTHON

# The bar is 10 wide and moves 100 pixels a second, for 3 seconds after F1. Holding D paints the lower part red.
PROGRAM = '''import time, tkinter as tk
root = tk.Tk(); root.title("Mime record test"); root.geometry("400x200")
field = tk.Canvas(root, bg="white", highlightthickness=0); field.pack(fill="both", expand=True)
bar = field.create_rectangle(0, 0, 10, 100, fill="blue", width=0); low = field.create_rectangle(0, 120, 400, 200, fill="white", width=0)
since = [None]
def go(_): since[0] = time.monotonic()
def step():
    if since[0] and time.monotonic() - since[0] < 3:
        x = (time.monotonic() - since[0]) * 100; field.coords(bar, x, 0, x + 10, 100)
    root.after(5, step)
root.bind("<F1>", go); root.bind("<F2>", lambda e: root.after(700, root.destroy)); root.bind("<F3>", lambda e: root.after(700, time.sleep, 600))
root.bind("<KeyPress-d>", lambda e: field.itemconfig(low, fill="red")); root.bind("<KeyRelease-d>", lambda e: field.itemconfig(low, fill="white"))
root.focus_force(); step(); root.mainloop()
'''
BLUE, RED = (0, 0, 255), (255, 0, 0)


def main():
    if not rust.RUST_EXE.exists():
        print("OK   skipped: rust/target/release/mime.exe is not built (cargo build --release in rust/)")
        return 0
    if server_running():
        print("FAIL another Mime server is running (e.g. Claude Code's own): stop it first")
        return 1
    results = []

    def check(name, ok, detail=""):
        results.append(bool(ok))
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {str(detail)[:700]}"), flush=True)

    shutil.rmtree(PROJECT, ignore_errors=True)
    PROJECT.mkdir(parents=True)
    (PROJECT / "moving.py").write_text(PROGRAM, encoding="utf-8")
    base.config()
    mime = rust.Running("Rust")

    def start():
        error, text, data = mime.call("start_program", program=PYTHON, folder=str(PROJECT), arguments=["-u", "moving.py"])
        assert not error, text
        time.sleep(0.5)
        return data["program_id"], data["windows"][0]["window_id"]

    def record(window, **wishes):
        """(error, text, the sheet as PNG or None, seconds it took)"""
        began = time.monotonic()
        result = mime.request("tools/call", {"name": "record_window", "arguments": {"window_id": window, **wishes}})["result"]
        pictures = [base64.b64decode(part["data"]) for part in result["content"] if part["type"] == "image"]
        text = " ".join(part["text"] for part in result["content"] if part["type"] == "text")
        return bool(result.get("isError")), text, pictures[0] if pictures else None, time.monotonic() - began

    def bars(sheet, columns, rows):
        """Where the blue bar is in each small picture: its left edge, in parts of the picture's width."""
        width, height, colour = unpack(sheet)
        found = []
        for row in range(rows):
            for column in range(columns):
                left, right = 8 + (width - 8) * column // columns, 8 + (width - 8) * (column + 1) // columns - 8
                y = 8 + (height - 8) * row // rows + 22 + ((height - 8) // rows - 30) // 4
                blue = [x for x in range(left, right) if colour(x, y)[2] > 200 and colour(x, y)[0] < 80]
                found.append(round((blue[0] - left) / (right - left), 3) if blue else None)
        return found

    def key(window, name):
        error, text, _ = mime.call("press_keys", window_id=window, keys=name)
        assert not error, text

    try:
        program, window = start()
        # --- a movement ------------------------------------------------------------------------------
        key(window, "f1")
        area = dict(x=8, y=31, width=400, height=200)                # the inside of the window
        error, text, sheet, took = record(window, seconds=2, pictures=5, **area)
        assert sheet, text
        (rust.SCRATCH / "record.png").write_bytes(sheet) if "--picture" in sys.argv else None
        width, height, _ = unpack(sheet)
        columns = round((width - 8) / 408)
        places = bars(sheet, columns, -(-5 // columns))[:5]
        steps = [b - a for a, b in zip(places, places[1:]) if None not in (a, b)]
        check("a movement: in each small picture it is half a second further", not error and len(steps) == 4
              and all(0.05 <= step <= 0.20 for step in steps) and 0.45 <= sum(steps) <= 0.55, (text, (width, height), places))
        check("  ...it says how to read it", text.startswith("5 pictures in 2.0 seconds, from left to right"), text)
        check("  ...and takes as long as asked for", 1.9 < took < 2.8, took)
        time.sleep(1)
        error, text, sheet, took = record(window, seconds=0.5)
        check("nothing moves: it says so", not error and "Nothing changed in that time" in text, text)
        key(window, "f1")
        time.sleep(2)
        error, text, sheet, took = record(window, seconds=3, pictures=13)
        stopped = re.search(r"Nothing changed after picture (\d+) \((\d\.\d\d) s\)", text)
        check("it stops on the way: it says after which picture", stopped and 0.4 <= float(stopped[2]) <= 1.3, text)
        width, height, _ = unpack(sheet)
        check("13 whole windows still fit on one sheet", width <= 1500 and height <= 1200, (width, height))
        error, text, _ = mime.call("wait_for_change", window_id=window, seconds=1)
        check("a wait afterwards compares with the end of the recording", text.startswith("Nothing changed"), text)

        # --- keys while it records -----------------------------------------------------------------------------
        def reds(sheet, number):
            """In which small pictures the lower part is red."""
            width, height, colour = unpack(sheet)
            columns = round((width - 8) / 408)
            return [colour(8 + 408 * (i % columns) + 200, 8 + 230 * (i // columns) + 22 + 160) == RED for i in range(number)]
        error, text, sheet, took = record(window, seconds=2, pictures=9, keys="d", keys_seconds=1, **area)
        shown = reds(sheet, 9) if sheet else []
        check("a key held for the first second: seen in those pictures only", not error and not shown[0] and all(shown[1:4]) and not any(shown[6:]), (text, shown))
        check("  ...and it says so, with the guard's word", "Held d for 1 seconds" in text and "guard: PASS" in text, text)
        for name, wishes in (("a key that doesn't exist", dict(keys="jump")), ("a key longer than the recording", dict(keys="d", keys_seconds=3))):
            error, text, sheet, took = record(window, **wishes)
            check(f"refused: {name}", error and not sheet, text)

        # --- wrong wishes ----------------------------------------------------------------------------------
        for name, wishes in (("too long", dict(seconds=11)), ("one picture", dict(pictures=1)), ("too many", dict(pictures=17)),
                             ("more than 20 a second", dict(seconds=0.5, pictures=16)), ("a part outside", dict(x=300, y=0, width=400, height=10)),
                             ("half a part", dict(x=1, y=1))):
            error, text, _, took = record(window, **wishes)
            check(f"refused: {name}", error and took < 1, text)

        # --- it ends early ------------------------------------------------------------------------------------
        key(window, "f2")
        error, text, sheet, took = record(window, seconds=5, pictures=11)
        check("the window closes: the pictures until then, and it says so", not error and sheet and "ended early: The window closed" in text
              and took < 2, (text, took))
        check("  ...the sheet is only as high as needed", unpack(sheet)[1] < 700, unpack(sheet)[:2])
        program, window = start()
        key(window, "f3")
        error, text, sheet, took = record(window, seconds=5, pictures=11)
        check("the program gets stuck: the pictures until then, and it says so", not error and sheet and "doesn't react" in text and took < 5, (text, took))
        mime.call("stop_program", program_id=program)

        # --- the stop key ------------------------------------------------------------------------------------------
        program, window = start()
        threads = rust.threads_of(rust.process_tree(mime.process.pid))
        pressed = []

        def stop_key():                                              # what Windows does when Ctrl+Alt+F12 is pressed
            pressed.append(time.monotonic())
            for thread in threads:
                rust.win32.user32.PostThreadMessageW(thread, rust.win32.WM_HOTKEY, 1, 0)
        threading.Timer(1, stop_key).start()
        error, text, sheet, took = record(window, seconds=10)
        took = time.monotonic() - pressed[0] if pressed else 99
        check("the stop key ends a recording at once, without a picture", error and "STOPPED" in text and not sheet and took < 1, (took, text))
    finally:
        mime.end()
        shutil.rmtree(PROJECT, ignore_errors=True)
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
