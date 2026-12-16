"""
test_wait.py - wait_for_change: wait until a window changes or stops changing,
asked the way Claude Code asks. Also cancelling (Esc in Claude Code). Only the
Rust version has this.

A small program on the invisible desktop changes, blinks, moves, opens a window
and closes on command; once the same with a window of the user's.

You can use the PC normally while it runs.
Run:  .venv\\Scripts\\python.exe -m tests.test_wait
"""

import ctypes
import json
import shutil
import sys
import threading
import time
from ctypes import wintypes

from tests.support import win32
from tests.support.server import server_running
from tests import test_programs as base
from tests.support import server as rust
from tests.test_programs import PROJECT, PYTHON
from tests.test_without_screen import FrontWatch

PROGRAM = '''import time, tkinter as tk
root = tk.Tk(); root.title("Mime wait test"); root.geometry("600x400+50+50")
field = tk.Canvas(root, bg="white", highlightthickness=0); field.place(x=0, y=0, width=600, height=400)
box = field.create_rectangle(50, 50, 150, 100, fill="blue")
cursor = field.create_rectangle(300, 50, 301, 68, fill="black", width=0)
ball = field.create_oval(20, 300, 50, 330, fill="green")
moving = 0
colours = iter(["red", "orange", "purple", "pink", "brown", "cyan", "black", "gold"] * 3)
def recolour(): field.itemconfig(box, fill=next(colours)); print("recoloured", flush=True)
def blink():
    field.itemconfig(cursor, state="hidden" if field.itemcget(cursor, "state") != "hidden" else "normal"); root.after(300, blink)
def move():
    global moving
    if moving > 0:
        moving -= 1; field.move(ball, 3 if moving % 2 else -2, 0)
    root.after(30, move)
def go(steps):
    global moving
    moving = steps
def another(): top = tk.Toplevel(root); top.title("Second window"); top.geometry("300x200+80+80"); top.focus_set(); root.after(300, root.focus_force)
for key, action in {"<F1>": recolour, "<F2>": lambda: root.after(1500, recolour), "<F3>": lambda: go(60), "<F4>": lambda: go(10**6),
                    "<F5>": lambda: go(0), "<F6>": lambda: root.after(1000, another), "<F7>": lambda: root.after(1000, root.destroy),
                    "<F9>": lambda: root.after(200, lambda: (time.sleep(6), recolour())), "<F11>": lambda: root.after(200, time.sleep, 600),
                    "<F8>": lambda: root.after(1000, lambda: root.title("Saved"))}.items():
    root.bind(key, lambda event, action=action: action())
field.bind("<Button-1>", lambda event: print("clicked", flush=True))
root.focus_force(); blink(); move(); print("ready", flush=True)
root.mainloop()
'''


def cpu_seconds(pid):
    """Processor time a program has used so far."""
    kernel32 = ctypes.WinDLL("kernel32")
    kernel32.OpenProcess.restype = wintypes.HANDLE
    handle = wintypes.HANDLE(kernel32.OpenProcess(0x1000, False, pid))
    times = [ctypes.c_ulonglong() for _ in range(4)]
    kernel32.GetProcessTimes(handle, *(ctypes.byref(one) for one in times))
    kernel32.CloseHandle(handle)
    return (times[2].value + times[3].value) / 1e7


def main():
    if server_running():
        print("SKIP a Mime is running already. Close Claude Code first.")
        return 2
    results = []

    def check(name, ok, detail=""):
        results.append(bool(ok))
        print(("OK   " if ok else "FAIL ") + name + ("" if ok else f"  - {str(detail)[:600]}"), flush=True)

    shutil.rmtree(PROJECT, ignore_errors=True)
    PROJECT.mkdir(parents=True)
    (PROJECT / "waiting.py").write_text(PROGRAM, encoding="utf-8")
    base.config()
    mime = rust.Running("Rust")

    def start():
        error, text, data = mime.call("start_program", program=PYTHON, folder=str(PROJECT), arguments=["-u", "waiting.py"])
        assert not error, text
        time.sleep(0.5)
        return data["program_id"], data["windows"][0]["window_id"]

    def wait(window, **wishes):
        """(error, text, has a picture, seconds it took)"""
        began = time.monotonic()
        result = mime.request("tools/call", {"name": "wait_for_change", "arguments": {"window_id": window, **wishes}})["result"]
        kinds = [part["type"] for part in result["content"]]
        text = " ".join(part["text"] for part in result["content"] if part["type"] == "text")
        return bool(result.get("isError")), text, "image" in kinds, time.monotonic() - began

    def key(name):
        error, text, _ = mime.call("press_keys", window_id=window, keys=name)
        assert not error, text

    def send(method, number=None, **params):
        message = {"jsonrpc": "2.0", "method": method, "params": params}
        if number is not None:
            message["id"] = number
        mime.process.stdin.write(json.dumps(message) + "\n")
        mime.process.stdin.flush()

    def printed(program):
        listed = mime.call("list_programs")[2]["programs"]
        return next(p for p in listed if p["program_id"] == program)["output"].split()

    try:
        program, window = start()
        # --- nothing, a change, a change before the wait -----------------------------------------
        error, text, image, took = wait(window, seconds=1)
        check("no picture seen yet, nothing changes: says so, with a picture", not error and "Nothing changed in 1 second" in text and image, (text, image))
        mime.picture(window)
        error, text, image, took = wait(window, seconds=3)
        # (its title bar blinks too: the program asked Windows for attention when it started)
        check("only a blinking text cursor and title bar: no change", not error and text.startswith("Nothing changed") and not image and 2.9 < took < 4, (text, took))
        key("f2")                                                    # changes in 1.5 seconds
        error, text, image, took = wait(window)
        check("a change: answers soon after it, with the picture", not error and image and text.startswith("It changed, within") and took < 2.6, (text, took))
        check("  ...and says where", "x 5" in text or "x 6" in text, text)
        key("f1")                                                    # changes at once
        time.sleep(0.5)
        error, text, image, took = wait(window)
        check("a change just before the wait isn't missed", image and "before this wait began" in text and took < 1, (text, took))
        error, text, image, took = wait(window, seconds=1)
        check("  ...and isn't reported twice", text.startswith("Nothing changed"), text)

        key("f8")
        error, text, image, took = wait(window)
        check("a new title counts (its colours don't: they change when the user clicks elsewhere)", image and "title changed to" in text
              and "Saved" in text and took < 2.2, (text, took))

        # --- until still, and only a part -------------------------------------------------------------
        key("f3")                                                    # moves for about 2 seconds
        error, text, image, took = wait(window, until="still")
        check("until=still: waits for the end of a movement", image and "looked the same for a second" in text and 2 < took < 6, (text, took))
        key("f4")                                                    # moves on and on
        error, text, image, took = wait(window, until="still", seconds=2)
        check("  ...a movement without an end: says so, with a picture", not error and image and "still changing after 2 seconds" in text, text)
        corner = dict(x=20, y=60, width=200, height=120)
        error, text, image, took = wait(window, until="still", seconds=5, **corner)
        check("  ...the part without movement is still", image and "looked the same" in text and took < 3, (text, took))
        error, text, image, took = wait(window, seconds=2, **corner)
        check("only that part: the movement beside it doesn't count", text.startswith("Nothing changed"), text)
        key("f2")
        error, text, image, took = wait(window, **corner)
        check("  ...a change in it does", image and "It changed, within" in text and took < 2.6, (text, took))
        key("f5")

        # --- wrong wishes ---------------------------------------------------------------------------------
        for name, wishes in (("too long", dict(seconds=61)), ("no time", dict(seconds=0)), ("half a part", dict(x=1, y=1)),
                             ("a part outside", dict(x=500, y=0, width=500, height=10)), ("an unknown wish", dict(until="later"))):
            error, text, image, took = wait(window, **wishes)
            check(f"refused: {name}", error and took < 2, text)
        error, text, image, took = wait(int(win32.user32.FindWindowW("Shell_TrayWnd", None)))
        check("refused: a window the user hasn't allowed", error and "not allowed" in text.lower(), text)

        # --- cancelling ---------------------------------------------------------------------------------------
        mime.picture(window)
        before = printed(program).count("clicked")
        began = time.monotonic()
        send("tools/call", "wait-1", name="wait_for_change", arguments={"window_id": window, "seconds": 60})
        send("tools/call", "click-1", name="click", arguments={"window_id": window, "x": 300, "y": 300})
        time.sleep(1)
        send("notifications/cancelled", requestId="click-1")
        send("notifications/cancelled", requestId="wait-1")
        answer = mime.request("tools/call", {"name": "list_programs", "arguments": {}})
        check("Esc ends a wait at once, and the next call is answered", answer["id"] == mime.next_id and time.monotonic() - began < 3,
              (answer.get("id"), time.monotonic() - began))
        check("  ...a cancelled click that still waited is never done", printed(program).count("clicked") == before, printed(program))
        mime.call("click", window_id=window, x=300, y=300)
        time.sleep(0.3)
        check("  ...a normal one is", printed(program).count("clicked") == before + 1, printed(program))

        # --- how much work it is ----------------------------------------------------------------------------------
        mime.picture(window)
        used = cpu_seconds(mime.process.pid)
        error, text, image, took = wait(window, seconds=10)
        used = cpu_seconds(mime.process.pid) - used
        check(f"10 seconds of waiting cost {used:.2f} s of one processor core", text.startswith("Nothing changed") and used < 0.8, (text, used))

        # --- a program that is busy, or stuck (a picture of it would make Mime wait too) -----------------------------
        key("f9")                                                    # doesn't react for 6 seconds, then changes
        time.sleep(0.5)
        began = time.monotonic()
        answer = mime.request("tools/call", {"name": "screenshot_window", "arguments": {"window_id": window}})["result"]
        took = time.monotonic() - began
        check("a busy program: no picture, says why, and soon", answer.get("isError") and "doesn't react" in str(answer) and took < 5, (took, str(answer)[:200]))
        error, text, image, took = wait(window, until="still", seconds=20)
        check("  ...waiting goes on until it reacts again", not error and image and "looked the same" in text and took < 8, (text, took))
        other_program, other = start()
        mime.picture(other)
        error, text, _ = mime.call("press_keys", window_id=other, keys="f11")     # stuck for good
        assert not error, text
        time.sleep(0.5)
        for name, wishes in (("a change", {}), ("stillness", {"until": "still"})):
            error, text, image, took = wait(other, seconds=3, **wishes)
            check(f"a stuck one: waiting for {name} ends, and says so", "doesn't react" in text and took < 8, (text, took))
        error, text, _ = mime.call("stop_program", program_id=other_program)
        check("  ...and it can be stopped", not error and "Stopped" in text, text)

        # --- other windows, the end ------------------------------------------------------------------------------------
        key("f6")
        error, text, image, took = wait(window)
        check("the program opens another window: answers with its number", "another window" in text and "'Second window'" in text.replace('"', "'")
              and took < 2.5, (text, took))
        error, text, image, took = wait(window, seconds=1)
        check("  ...only once", "another window" not in text, text)
        key("f7")
        error, text, image, took = wait(window)
        check("the window closes: says so", not error and "The window closed" in text and "list_programs" in text and took < 2.5, (text, took))

        # --- a window of the user's ----------------------------------------------------------------------------------------
        process, theirs = rust.open_test_window()
        front = FrontWatch(theirs)
        front.start()
        try:
            data = json.loads(rust.CONFIG.read_text(encoding="utf-8"))
            mime.end()
            rust.write_config({**data, "allow": [{"program": "test_window.exe"}]})
            mime = rust.Running("Rust")
            theirs = int(theirs)
            check("a window of the user's: a picture first", isinstance(mime.picture(theirs), bytes))
            error, text, image, took = wait(theirs, seconds=2)
            check("  ...nothing changes", not error and text.startswith("Nothing changed"), text)
            settext = ctypes.WinDLL("user32").SendMessageW          # (SetWindowText doesn't reach other programs' text fields)
            settext.argtypes = [wintypes.HWND, wintypes.UINT, wintypes.WPARAM, wintypes.LPCWSTR]
            threading.Timer(1, settext, (win32.child_windows(theirs)[0], 0x000C, 0, "Something new")).start()
            error, text, image, took = wait(theirs)
            check("  ...a change is seen", not error and image and "changed" in text and took < 2.5, (text, took))
            threading.Timer(1, process.kill).start()
            error, text, image, took = wait(theirs)
            check("  ...and that it closes", not error and "The window closed" in text and took < 2.5, (text, took))
        finally:
            process.kill()
            front.going = False
            front.join()
        check("  ...it was never in front", front.looks > 500 and not front.seen, (front.looks, front.seen))

        # --- the stop key, and the end of Claude Code ----------------------------------------------------------------------------
        program, window = start()
        mime.picture(window)
        threads = rust.threads_of(rust.process_tree(mime.process.pid))    # (finding them can take a while: not Mime's time)
        pressed = []

        def stop_key():                                              # what Windows does when Ctrl+Alt+F12 is pressed
            pressed.append(time.monotonic())
            for thread in threads:
                win32.user32.PostThreadMessageW(thread, win32.WM_HOTKEY, 1, 0)
        threading.Timer(1, stop_key).start()
        error, text, image, took = wait(window, seconds=30)
        took = time.monotonic() - pressed[0] if pressed else 99
        check("the stop key ends a wait at once", error and "STOPPED" in text and took < 1, (f"{took:.2f} s", text))
        print(f"     (it took {took:.2f} s)")
        mime.end()
        mime = rust.Running("Rust")
        program, window = start()
        send("tools/call", 99, name="wait_for_change", arguments={"window_id": window, "seconds": 60})
        time.sleep(1)
        began = time.monotonic()
        mime.process.stdin.close()
        mime.process.stdout.read()                                   # (until Mime ends)
        mime.process.wait(20)
        check("Claude Code closes during a wait: Mime ends soon", time.monotonic() - began < 6, time.monotonic() - began)
    finally:
        if mime.process.poll() is None:
            mime.end()
        shutil.rmtree(PROJECT, ignore_errors=True)
    print(f"\n{sum(results)} of {len(results)} checks passed")
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
