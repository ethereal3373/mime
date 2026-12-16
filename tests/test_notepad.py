"""
test_notepad.py - the real Notepad of Windows 11, whose text field is a modern
control, not a classic one: that is where background input is hardest.

Needs the real screen, and a Notepad window with scratch/test.txt. Nothing else
of yours is touched. Best with your hands off mouse and keyboard.
Run:  .venv\\Scripts\\python.exe -m tests.test_notepad
"""

import time

from tests.support import checks, server, win32
from tests.support.guard import Guard
from tests.support.picture import unpack_png

TEST_FILE = server.SCRATCH / "test.txt"


def test(check):
    window = next((h for h in win32.top_level_windows() if win32.class_name(h) == "Notepad" and "test.txt" in win32.window_text(h)), None)
    check("Notepad is open with scratch/test.txt", window)
    if not window:
        return
    path = win32.process_path(win32.thread_and_process(window)[1])
    for name, rule in (("by name and title", {"program": "notepad.exe", "title_contains": "test.txt"}), ("by its full path", {"program": path})):
        server.write_config({"allow": [rule], "preview": "hotkey_only"})
        mime = server.Running()
        try:
            listed = [entry["window_id"] for entry in mime.call("list_windows")[2]["windows"]]
        finally:
            mime.end()
        check(f"a rule {name} finds it", int(window) in listed, listed)

    server.write_config({"allow": [{"program": "notepad.exe", "title_contains": "test.txt"}], "preview": "hotkey_only"})
    marker = f"[test {time.strftime('%H:%M:%S')}]"
    field = next((h for h in win32.child_windows(window) if "edit" in win32.class_name(h).lower()), None)
    front = server.FrontWatch(window)
    front.start()
    with Guard(window) as outside:
        mime = server.Running()
        try:
            left, top, right, bottom = win32.window_rect(window)
            picture = unpack_png(mime.picture(int(window)))
            check("a picture of it, though it is drawn with DirectX", picture[:2] == (right - left, bottom - top) and len(set(picture[2])) > 20, picture[:2])
            for tool, arguments in (("press_keys", dict(keys="ctrl+end")), ("type_text", dict(text="\n" + marker)),
                                    ("click", dict(x=(right - left) // 2, y=(bottom - top) // 2)), ("scroll", dict(x=(right - left) // 2, y=(bottom - top) // 2, direction="up")),
                                    ("press_keys", dict(keys="ctrl+s"))):
                error, said, _ = mime.call(tool, window_id=int(window), **arguments)
                check(f"{tool} {arguments}", not error and "guard: PASS" in said, said)
            check("what was typed is there", marker in (win32.control_text(field) or ""))
            check("  ...and saved", server.wait_until(lambda: marker in TEST_FILE.read_text(encoding="utf-8"), 3))
        finally:
            mime.end()
    front.going = False
    front.join()
    check("no fake input, and never in front", front.looks > 500 and not front.seen and not outside.watcher.injected_mouse
          and not outside.watcher.injected_keys, (front.looks, front.seen, outside.summary()))


if __name__ == "__main__":
    checks.run(test)
