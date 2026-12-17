"""
test_actions.py - pictures, clicks, scrolling, typing and keys in a window of
another program: the right thing happens, and from outside nothing else does.

The window is a plain text box (rust/examples/test_window.rs), fresh for this
test: never active inside its own program. That is the case in which a window
used to jump to the front at the first click (fixed in 0.9.1).
A second guard, written in another language and running outside Mime, watches the
whole time: no fake input, and the window never comes to the front.

Run:  .venv\\Scripts\\python.exe tools\\hidden_test.py test_actions
"""

import time

from tests.support import checks, expected, server, win32
from tests.support.guard import Guard
from tests.support.picture import capture_pixels, encode_png, unpack_png

CALLS = [
    ("click", dict(x=320, y=240)),
    ("click", dict(x=320, y=240, double=True)),
    ("click", dict(x=320, y=240, button="right")),
    ("scroll", dict(x=320, y=240, direction="down", amount=2)),
    ("scroll", dict(x=320, y=240, direction="up", amount=2)),
    ("scroll", dict(x=320, y=240, amount=0)),                     # becomes 1
    ("click", dict(x=645, y=5)),                                  # outside the 640 x 480 window
    ("click", dict(x=-1, y=5)),
    ("press_keys", dict(keys="ctrl+end")),
    ("type_text", dict(text="\nTyped by Mime: héllo ✓")),         # the focused field, a new line
    ("type_text", dict(text="[here]", x=100, y=60)),              # at a point
    ("press_keys", dict(keys="home")),
    ("press_keys", dict(keys="shift+end")),                       # selects the line
    ("type_text", dict(text="Line replaced")),                    # replaces the selection
    ("press_keys", dict(keys="enter", x=320, y=240)),
    ("type_text", dict(text="x", x=320, y=10)),                   # the title bar: not a text field
    ("press_keys", dict(keys="alt+f4")),                          # refused before anything happens
    ("press_keys", dict(keys="ctrl+q+s")),
    ("press_keys", dict(keys="f13")),
    ("press_keys", dict(keys=" + ")),
    ("type_text", dict(text="!", x=645, y=5)),
]


def test(check):
    server.write_config({"allow": [{"program": "test_window.exe"}], "preview": "hotkey_only"})
    process, window = server.open_test_window()
    text = lambda: win32.control_text(win32.child_windows(window)[0])
    try:
        fresh = not server.active_inside_its_program(window)
        with Guard(window) as outside:
            mime = server.Running()
            try:
                # --- pictures ---------------------------------------------------------------------
                shots = []
                for _ in range(20):
                    shots.append(mime.picture(int(window)))
                    time.sleep(0.1)
                if not unpack_png(shots[0]):              # (e.g. BUSY: another Mime leads)
                    check("a picture: Mime answers with one", False, str(shots[0])[:200])
                    return
                width, height, rows = unpack_png(shots[0])
                left, top, right, bottom = win32.window_rect(window)
                check("a picture: a correct PNG of the window's size", (width, height) == (right - left, bottom - top), (width, height))
                check("  ...the same pixels as a picture made without Mime", any(
                    unpack_png(encode_png(*capture_pixels(window)))[2] == rows for _ in range(5)))        # (Windows gives half-drawn ones now and then)
                check("  ...never half-drawn (20 in a row)", shots.count(shots[0]) == 20, shots.count(shots[0]))

                # --- actions ------------------------------------------------------------------------
                answers = [server.without_user_notes(mime.call(tool, window_id=int(window), **arguments)) for tool, arguments in CALLS]
                after = text()
                all_new = server.without_user_notes(mime.call("type_text", window_id=int(window), text="All new", replace_all=True))
            finally:
                mime.end()
    finally:
        in_front = win32.user32.GetForegroundWindow() == window
        active = server.active_inside_its_program(window)
        final = text()
        process.kill()
    expected.same(check, f"{len(CALLS)} actions: the answers written down", "actions",
                  [{"call": [tool, arguments], "error": error, "answer": said} for (tool, arguments), (error, said) in zip(CALLS, answers)])
    check("what was typed is there", "Typed by Mime: héllo ✓" in after and "Line replaced" in after and "[here]" not in after, after[-200:])
    check("replace_all replaces everything", not all_new[0] and final == "All new", final[:100])
    check("every action that was done passed Mime's own guard", all("guard: PASS" in said for error, said in answers if not error), answers)
    # (Windows announces a fresh program once as "in front" when it becomes active inside
    # its own program, though the front doesn't change. So the real front counts here.)
    check("seen from outside: no fake input, and the window isn't in front", fresh and active and not in_front
          and not outside.watcher.injected_mouse and not outside.watcher.injected_keys, outside.summary())

    process, window = server.open_test_window()
    mime = server.Running()
    try:
        win32.user32.ShowWindow(window, 7)                        # SW_SHOWMINNOACTIVE
        time.sleep(0.5)
        for tool, arguments in (("screenshot_window", {}), ("click", dict(x=5, y=5))):
            error, said, _ = mime.call(tool, window_id=int(window), **arguments)
            check(f"a minimized window: {tool} is refused, and why", error and "The window is minimized" in said, said)
        win32.user32.ShowWindow(window, 4)                        # SW_SHOWNOACTIVATE
        time.sleep(0.3)
        win32.user32.EnableWindow(window, False)                  # as while the program shows a message
        error, said, _ = mime.call("click", window_id=int(window), x=320, y=240)
        check("a window that is locked by its own message: Mime says what it did or why not", "guard: PASS" in said or error, said)
        process.kill()
        process.wait()
        error, said, _ = mime.call("click", window_id=int(window), x=5, y=5)
        check("a window that is gone", error and "no longer exists" in said, said)
    finally:
        mime.end()
        process.kill()


if __name__ == "__main__":
    checks.run(test)
