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

import json
import shutil
import struct
import subprocess
import sys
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
from tkinter import filedialog
root = tk.Tk(); root.title("Mime play test"); root.geometry("400x300+50+50")
say = lambda *words: print(*words, flush=True)
field = tk.Canvas(root, bg="#0000ff", highlightthickness=0); field.place(x=0, y=0, width=400, height=200)
entry = tk.Entry(root); entry.place(x=10, y=210, width=250, height=25)
tk.Button(root, text="Go", command=lambda: say("button", entry.get())).place(x=300, y=210, width=80, height=30)
field.bind("<Button-1>", lambda e: (field.focus_set(), field.config(bg="#ff0000"), say("left", e.x, e.y)))
field.bind("<Double-Button-1>", lambda e: say("double", e.x, e.y))
field.bind("<Button-3>", lambda e: say("right", e.x, e.y))
field.bind("<Enter>", lambda e: say("enter", e.x, e.y))
field.bind("<Motion>", lambda e: say("move", e.x, e.y))
field.bind("<B1-Motion>", lambda e: say("dragged", e.x, e.y))
field.bind("<ButtonRelease-1>", lambda e: say("released", e.x, e.y))
field.bind("<MouseWheel>", lambda e: say("wheel", e.delta))
field.bind("<KeyPress>", lambda e: say("down", e.keysym, e.state & 5))
field.bind("<KeyRelease>", lambda e: say("up", e.keysym))
root.bind("<F2>", lambda e: root.iconify())
root.bind("<F3>", lambda e: root.after(10, filedialog.asksaveasfilename))
root.bind("<Unmap>", lambda e: e.widget == root and say("minimized"))
root.bind("<Map>", lambda e: e.widget == root and say("open again"))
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


# Tries to fake a mouse move over no distance and the release of F24 (a key normal
# keyboards don't have), both harmless.
FAKER = '''import ctypes, sys, time, tkinter
from ctypes import wintypes
user32 = ctypes.WinDLL("user32", use_last_error=True)
class Input(ctypes.Structure):
    _fields_ = [("type", wintypes.DWORD), ("pad", wintypes.DWORD), ("data", ctypes.c_ubyte * 32)]
mouse, key = Input(type=0), Input(type=1)
mouse.data[12] = 1                       # move, by 0 and 0
key.data[0], key.data[4] = 0x87, 2       # F24, up
if "hidden" in sys.argv:
    root = tkinter.Tk(); root.title("Mime test"); root.update()
print("accepted", sum(user32.SendInput(1, ctypes.byref(one), 40) for one in (mouse, key) for _ in range(5)), ctypes.get_last_error(), flush=True)
if "hidden" in sys.argv:
    root.mainloop()
'''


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
            return next(p for p in listed if p["program_id"] == program)["output"].splitlines()

        game = start("game.py")
        number, window = game["program_id"], game["windows"][0]["window_id"]
        time.sleep(0.5)

        # --- seeing -------------------------------------------------------------------------
        picture = mime.picture(window)
        check("a picture of the hidden window", isinstance(picture, bytes), picture)
        width, height, _ = unpack(picture)
        check("  ...in its real size", (width, height) == (game["windows"][0]["width"], game["windows"][0]["height"]), (width, height))
        check("  ...with the blue field in it", count_colour(picture, (0, 0, 255)) > 1000, count_colour(picture, (0, 0, 255)))
        mime.call("press_keys", window_id=window, keys="f2")             # the program minimizes itself
        time.sleep(0.5)
        hidden = said(number)[-1]
        picture = mime.picture(window)
        check("a minimized hidden window is opened again and seen", hidden == "minimized" and said(number)[-1] == "open again"
              and isinstance(picture, bytes) and count_colour(picture, (0, 0, 255)) > 1000, (hidden, said(number)))
        error, text, _ = mime.call("move_to_agent_screen", window_id=window)
        check("it can't be moved to another screen: a clear answer", error and "never shown" in text, text)
        error, text, _ = mime.call("screenshot_window", window_id=int(win32.user32.FindWindowW("Shell_TrayWnd", None)))
        check("the user's own windows are still refused", error and "not allowed" in text.lower(), text)

        # --- playing -------------------------------------------------------------------------
        left = top = 0                          # the frame: where the field starts inside the window
        width, height, colour = unpack(mime.picture(window))
        while colour(width // 2, top) != (0, 0, 255):
            top += 1
        while colour(left, top + 50) != (0, 0, 255):
            left += 1

        def act(tool, **arguments):
            """Do it; what the program said meanwhile, and the answer."""
            known = len(said(number))
            error, text, _ = mime.call(tool, window_id=window, **arguments)
            time.sleep(0.2)
            return said(number)[known:], text, not error and "guard: PASS" in text

        lines, text, ok = act("move_mouse", x=left + 10, y=top + 10)
        check("move_mouse: the program sees the mouse come in", ok and lines[:1] == ["enter 10 10"], (text, lines))
        lines, text, ok = act("move_mouse", x=left + 30, y=top + 40)
        # (Tkinter asks Windows where the mouse is, gets no answer here and takes it
        # for gone, so it may come "in" again)
        check("  ...and at its next place", ok and (lines[-1:] == ["enter 30 40"] or lines[-1:] == ["move 30 40"]), (text, lines))
        lines, text, ok = act("click", x=left + 100, y=top + 50)
        check("click: pressed and let go at the right spot", ok and "left 100 50" in lines and "released 100 50" in lines, (text, lines))
        check("  ...and the picture shows what it did", count_colour(mime.picture(window), (255, 0, 0)) > 1000)
        lines, text, ok = act("click", x=left + 20, y=top + 60, button="right")
        check("right click", ok and "right 20 60" in lines, (text, lines))
        lines, text, ok = act("click", x=left + 20, y=top + 60, double=True)
        check("double click", ok and "double 20 60" in lines, (text, lines))
        lines, text, ok = act("scroll", x=left + 100, y=top + 100, direction="down", amount=2)
        check("scroll: two notches down", ok and lines.count("wheel -120") == 2, (text, lines))
        lines, text, ok = act("drag", from_x=left + 10, from_y=top + 10, to_x=left + 210, to_y=top + 110, seconds=0.5)
        dragged = [tuple(map(int, line.split()[1:])) for line in lines if line.startswith("dragged")]
        # Tkinter also asks Windows now and then where the mouse is. On the invisible
        # desktop it gets no answer and reports the screen's corner (outside the field).
        dragged = [spot for spot in dragged if min(spot) >= 0]
        check("drag: smoothly from one point to the other", ok and "left 10 10" in lines and "released 210 110" in lines
              and len(dragged) > 10 and dragged == sorted(dragged), (text, lines))
        error, text, _ = mime.call("drag", window_id=window, from_x=5, from_y=5, to_x=5000, to_y=5)
        check("a point outside the window is refused", error and "outside the window" in text, text)

        lines, text, ok = act("press_keys", keys="space")
        check("press_keys: down and up, once", ok and lines == ["down space 0", "up space"], (text, lines))
        lines, text, ok = act("press_keys", keys="ctrl+shift+z")
        check("  ...Ctrl and Shift are seen as held", ok and any(line.lower() == "down z 5" for line in lines), (text, lines))
        lines, text, ok = act("press_keys", keys="b")
        check("  ...and not any more after that", ok and lines == ["down b 0", "up b"], (text, lines))
        started = time.time()
        lines, text, ok = act("hold_keys", keys="right", seconds=1.5)
        check("hold_keys: held for the time asked, repeating like a real key", ok and 1.5 <= time.time() - started < 4
              and 20 <= lines.count("down Right 0") <= 45, (text, lines.count("down Right 0")))
        lines, text, ok = act("hold_keys", keys="right+space", seconds=0.3)
        check("  ...two keys together", ok and lines == ["down Right 0", "down space 0", "up space", "up Right"], (text, lines))
        for wrong, arguments in (("too long", {"keys": "a", "seconds": 11}), ("an unknown key", {"keys": "jump", "seconds": 1}),
                                 ("Alt", {"keys": "alt+f4", "seconds": 1}), ("a time that is no number", {"keys": "a", "seconds": "long"})):
            error, text, _ = mime.call("hold_keys", window_id=window, **arguments)
            check(f"hold_keys refuses {wrong}", error, text)

        # Other programs of the user's may fake input (mouse software does): not Claude's doing.
        (PROJECT / "faker.py").write_text(FAKER, encoding="utf-8")
        faker = start("-u", "faker.py", "hidden")
        rust.wait_until(lambda: said(faker["program_id"]), 5)
        check("a hidden program can't fake mouse or keyboard input: Windows refuses", said(faker["program_id"]) == ["accepted 0 5"],
              said(faker["program_id"]))
        mime.call("stop_program", program_id=faker["program_id"])
        other = subprocess.Popen([PYTHON, "-c", "import time; time.sleep(1)\n" + FAKER], stdout=subprocess.PIPE, text=True)
        lines, text, ok = act("hold_keys", keys="right", seconds=3)
        sent = other.communicate()[0].split()
        check("  ...another program on the PC can", sent[:2] == ["accepted", "10"], sent)
        # (Windows drops a move over no distance, so only the keys are seen; the mouse: cargo test.)
        check("  ...Mime then goes on, and says so in its answer", ok and "note: 5 fake keyboard event(s) came from another"
              in text and "guard: PASS" in text, text)
        lines, text, ok = act("hold_keys", keys="right", seconds=0.3)
        check("  ...and the next action works as always", ok and "no fake input" in text and "down Right 0" in lines, text)

        entry = {"x": left + 50, "y": top + 222}
        for what, text_in, more in (("a sentence, with letters like è and €", "Ciao è 5 €, (ok)?", {}), ("replace_all", "new text", {"replace_all": True})):
            error, text, _ = mime.call("type_text", window_id=window, text=text_in, **entry, **more)
            lines, _, ok = act("click", x=left + 340, y=top + 225)
            check(f"type_text: {what}", not error and ok and f"button {text_in}" in lines, (text, lines))

        error, text, _ = mime.call("hold_keys", window_id=int(win32.user32.FindWindowW("Shell_TrayWnd", None)), keys="a", seconds=1)
        check("hold_keys in one of the user's windows: refused", error and "only in windows of programs" in text, text)

        mime.call("press_keys", window_id=window, keys="f3", x=left + 5, y=top + 5)
        windows = lambda: next(p for p in mime.call("list_programs")[2]["programs"] if p["program_id"] == number)["windows"]
        rust.wait_until(lambda: len(windows()) == 2, 5)
        time.sleep(1)
        dialog = [w["window_id"] for w in windows() if w["window_id"] != window]
        error, text, _ = mime.call("screenshot_window", window_id=dialog[0] if dialog else 0)
        check("a Save dialog on the invisible desktop is refused too", dialog and error and "Save dialog" in text, (windows(), text))

        # --- two programs, and the stop key while a key is held ----------------------------------
        second = start("game.py")
        before_hold = said(number)
        mime.call("press_keys", window_id=second["windows"][0]["window_id"], keys="x")
        check("with two programs, only the one meant gets the key", "down x 0" in said(second["program_id"])
              and said(number) == before_hold, (said(second["program_id"]), said(number)[len(before_hold):]))
        mime.call("stop_program", program_id=second["program_id"])
        mime.call("stop_program", program_id=number)
        error, text, _ = mime.call("screenshot_window", window_id=window)
        check("after stopping it, its window is refused", error and "not allowed" in text.lower(), text)

        window = start("game.py")["windows"][0]["window_id"]
        mime.next_id += 1
        mime.process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": mime.next_id, "method": "tools/call", "params": {
            "name": "hold_keys", "arguments": {"window_id": window, "keys": "right", "seconds": 10}}}) + "\n")
        mime.process.stdin.flush()
        time.sleep(1.5)
        started = time.time()
        mime.press_stop_key()
        result = json.loads(mime.process.stdout.readline())["result"]
        check("the stop key ends a long hold at once", result.get("isError") and "STOPPED" in result["content"][0]["text"]
              and time.time() - started < 4, (result, time.time() - started))
        check("  ...and the program", all(p["status"] == "ended" for p in mime.call("list_programs")[2]["programs"]))
        error, text, _ = mime.call("hold_keys", window_id=window, keys="a", seconds=1)
        check("  ...and nothing works any more", error and text.startswith("STOPPED"), text)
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
