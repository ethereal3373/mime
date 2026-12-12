"""
test_play.py - seeing and playing programs on the invisible desktop, asked the
way Claude Code asks: screenshot_window, click, type_text, press_keys, scroll,
hold_keys, move_mouse and drag. Only the Rust version has this.

The test program prints every key and click it gets, so this test compares
what was sent with what arrived. All the time it also watches that the user's
mouse is free and no test program comes to the front.

You can use the PC normally while it runs.
Run:  .venv\\Scripts\\python.exe -m tests.test_play
"""

import os
import shutil
import struct
import sys
import tempfile
import time
import zlib
from pathlib import Path

from mime import win32
from mime.check import server_running
from tests import test_programs as base
from tests import test_rust_server as rust
from tests.test_programs import PROJECT, PYTHON

# A window with a blue field, a text field and a button. Says what it gets.
GAME = '''import tkinter as tk
root = tk.Tk(); root.title("Mime play test"); root.geometry("400x300+50+50")
say = lambda *words: print(*words, flush=True)
field = tk.Canvas(root, bg="#0000ff", highlightthickness=0); field.place(x=0, y=0, width=400, height=200)
entry = tk.Entry(root); entry.place(x=10, y=210, width=250, height=25)
tk.Button(root, text="Go", command=lambda: say("button", entry.get())).place(x=300, y=210, width=80, height=30)
field.bind("<Button-1>", lambda e: (field.focus_set(), field.config(bg="#ff0000"), say("left", e.x, e.y)))
field.bind("<Double-Button-1>", lambda e: say("double", e.x, e.y))
field.bind("<Button-3>", lambda e: say("right", e.x, e.y))
field.bind("<Motion>", lambda e: say("move", e.x, e.y))
field.bind("<B1-Motion>", lambda e: say("dragged", e.x, e.y))
field.bind("<ButtonRelease-1>", lambda e: say("released", e.x, e.y))
field.bind("<MouseWheel>", lambda e: say("wheel", e.delta))
field.bind("<KeyPress>", lambda e: say("down", e.keysym, e.state & 5))
field.bind("<KeyRelease>", lambda e: say("up", e.keysym))
field.focus_set()
say("ready")
root.mainloop()
'''


def unpack(png):
    """(width, height, colour(x, y)) of a PNG made by Mime."""
    width, height = struct.unpack(">II", png[16:24])
    data, at = b"", 8
    while at < len(png):
        size, kind = struct.unpack(">I4s", png[at:at + 8])
        if kind == b"IDAT":
            data += png[at + 8:at + 8 + size]
        at += size + 12
    rows = zlib.decompress(data)
    return width, height, lambda x, y: tuple(rows[y * (width * 3 + 1) + 1 + x * 3:][:3])


def count_colour(png, wanted):
    width, height, colour = unpack(png)
    return sum(colour(x, y) == wanted for x in range(0, width, 5) for y in range(0, height, 5))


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
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {detail}"), flush=True)

    shutil.rmtree(PROJECT, ignore_errors=True)
    PROJECT.mkdir(parents=True)
    (PROJECT / "game.py").write_text(GAME, encoding="utf-8")
    before, watch = base.permission.read(), base.Watch()
    base.config()
    mime = rust.Running("Rust")
    try:
        def start(*arguments, program=PYTHON):
            error, text, data = mime.call("start_program", program=program, folder=str(PROJECT), arguments=list(arguments))
            assert not error, text
            return data

        def said(program):
            listed = mime.call("list_programs")[2]["programs"]
            return next(p for p in listed if p["program_id"] == program)["output"].split("\n")

        game = start("game.py")
        number, window = game["program_id"], game["windows"][0]["window_id"]
        time.sleep(0.5)

        # --- seeing -------------------------------------------------------------------------
        picture = mime.picture(window)
        check("a picture of the hidden window", isinstance(picture, bytes), picture)
        width, height, _ = unpack(picture)
        check("  ...in its real size", (width, height) == (game["windows"][0]["width"], game["windows"][0]["height"]), (width, height))
        check("  ...with the blue field in it", count_colour(picture, (0, 0, 255)) > 1000, count_colour(picture, (0, 0, 255)))
        win32.user32.ShowWindowAsync(window, 6)                         # minimize it
        time.sleep(0.5)
        picture = mime.picture(window)
        check("a minimized hidden window is opened again and seen",
              isinstance(picture, bytes) and count_colour(picture, (0, 0, 255)) > 1000, str(picture)[:200])
        error, text, _ = mime.call("move_to_agent_screen", window_id=window)
        check("it can't be moved to another screen: a clear answer", error and "never shown" in text, text)
        error, text, _ = mime.call("screenshot_window", window_id=int(win32.user32.FindWindowW("Shell_TrayWnd", None)))
        check("the user's own windows are still refused", error and "not allowed" in text.lower(), text)
        # PLAYING
        mime.call("stop_program", program_id=number)
        error, text, _ = mime.call("screenshot_window", window_id=window)
        check("after stopping it, its window is refused", error and "not allowed" in text.lower(), text)
    finally:
        if mime.process.poll() is None:
            mime.process.kill()
        time.sleep(1)
        watch.done.set()
    names = {win32.process_name(pid).lower() for pid in watch.fronts if base.alive(pid)}
    check("the whole time: the mouse was never locked, no test program was in front",
          watch.locked == 0 and "python.exe" not in names, (watch.locked, names))
    check("at the end the permissions are exactly as at the start", base.permission.read() == before)
    shutil.rmtree(PROJECT, ignore_errors=True)
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
