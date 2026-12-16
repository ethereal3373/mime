"""
test_without_screen.py - Mime on a PC without a screen of its own for Claude (it is
optional): everything works in the window where it is.

On a PC that has the virtual screen, its absence is simulated: the settings name a
screen that doesn't exist.
Run:  .venv\\Scripts\\python.exe tools\\hidden_test.py test_without_screen
On the real screen it also proves that the window is never in front, not even for
a moment:  .venv\\Scripts\\python.exe -m tests.test_without_screen
"""

from tests.support import checks, server, win32
from tests.support.guard import Guard
from tests.support.monitors import agent_monitor
from tests.test_watch import press_preview_key, previews


def test(check):
    really = agent_monitor() is None
    print("no virtual screen here" if really else "the virtual screen is here: its absence is simulated")
    config = {"allow": [{"program": "test_window.exe"}], "preview": "when_used"}
    if not really:
        config["agent_monitor"] = "\\\\.\\DISPLAY99"
    server.write_config(config)
    code, report = server.setup_check()
    screen = next(entry for entry in report["checks"] if entry["check"] == "Agent screen")
    check("the setup check says ready, with a note about the screen", code == 0 and report["ready"] and screen["status"] == "NOTE"
          and ("works without one" if really else "DISPLAY99") in screen["found"], screen)

    process, window = server.open_test_window()
    place, front = win32.window_rect(window), server.FrontWatch(window)
    front.start()
    mime = None
    try:
        with Guard(window) as outside:
            mime = server.Running()
            check("the window is listed", [entry["window_id"] for entry in mime.call("list_windows")[2]["windows"]] == [int(window)])
            error, said, _ = mime.call("move_to_agent_screen", window_id=int(window))
            check("moving it: it stays, and Claude is told to go on there", not error and said.startswith("Not moved") and "go on" in said
                  and win32.window_rect(window) == place, said)
            check("  ...no empty preview opens", previews(mime) == [])
            check("a picture of it there", isinstance(mime.picture(int(window)), bytes))
            mime.call("type_text", window_id=int(window), text="typed without a screen")
            error, said, _ = mime.call("click", window_id=int(window), x=320, y=240)
            check("typing and clicking work there", not error and "typed without a screen" in win32.control_text(win32.child_windows(window)[0]), said)
            error, said, _ = mime.call("move_back", window_id=int(window))
            check("move_back has nothing to do", not error and win32.window_rect(window) == place, said)
            press_preview_key(mime)
            check("Ctrl+Alt+F10 still opens the preview", [win32.window_text(h) for h in previews(mime)] == ["Mime"], previews(mime))
            mime.end()
        front.going = False
        front.join()
        check("no fake input", not outside.watcher.injected_mouse and not outside.watcher.injected_keys, outside.summary())
        if server.on_invisible_desktop():
            print("     (whether it was ever in front: only the real screen can tell)")
        else:
            check("never in front, not even for a moment", front.looks > 500 and not front.seen, (front.looks, front.seen))
    finally:
        process.kill()
        if mime and mime.process.poll() is None:
            mime.end()


if __name__ == "__main__":
    checks.run(test)
