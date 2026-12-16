"""
test_without_screen.py - Mime on a PC without the virtual screen (it is optional).

  - the setup check says "ready", with a note about the screen;
  - moving a window to the agent's screen: Claude is told that it stays where it
    is and to go on there, and no empty preview opens;
  - looking, clicking and typing work in the window where it is, without the
    focus, and move_back has nothing to do;
  - both versions answer the same.

On a PC that has the virtual screen, its absence is simulated: the settings name
a screen that doesn't exist. Opens a small test window, never in front.
Run:  .venv\\Scripts\\python.exe -m tests.test_without_screen
"""

import os
import sys
import threading
import time

from tests.support import win32
from tests.support.server import server_running
from tests.support.guard import Guard
from tests.support.monitors import agent_monitor, monitor_of
from tests.support import server as rust
from tests.test_watch import press_preview_key, previews



def text_in(window):
    """What stands in the test window's text box."""
    return win32.control_text(win32.child_windows(window)[0])


class FrontWatch(threading.Thread):
    """Looks every 2 ms which window is in front. (Not Windows' announcements: while Mime
    quietly prepares a window, Windows announces "came to the front" although it didn't.
    See make_active_quietly in rust/src/actions.rs.)"""

    def __init__(self, window):
        super().__init__(daemon=True)
        self.window, self.looks, self.seen, self.going = int(window), 0, 0, True

    def run(self):
        while self.going:
            self.looks += 1
            self.seen += win32.user32.GetForegroundWindow() == self.window
            time.sleep(0.002)


def main():
    if server_running():
        print("SKIP a Mime is running already. Close Claude Code first.")
        return 2
    results = []

    def check(name, ok, detail=""):
        results.append(bool(ok))
        print(("OK   " if ok else "FAIL ") + name + ("" if ok else f"  - {detail}"), flush=True)

    really = agent_monitor() is None
    print("no virtual screen here" if really else "the virtual screen is here: its absence is simulated")
    config = {"allow": [{"program": "test_window.exe"}], "preview": "when_used"}
    if not really:
        config["agent_monitor"] = "\\\\.\\DISPLAY99"
    answers = {}
    for who in ("Rust", "Python"):
        rust.write_config(config)
        if who == "Rust":
            code, report = rust.run_check("Rust", rust.CONFIG)
            screen = next(line for line in report["checks"] if line["check"] == "Agent screen")
            check("mime check: ready, with a note about the screen", code == 0 and report["ready"] and screen["status"] == "NOTE", report)
            check("  ...that says it isn't needed" if really else "  ...that names the missing screen",
                  ("works without one" if really else "DISPLAY99") in screen["found"], screen)
        process, window = rust.open_test_window()
        try:
            place = win32.window_rect(window)
            front = FrontWatch(window)
            front.start()
            with Guard(window) as outside:
                server = rust.Running(who)
                try:
                    listed = server.call("list_windows")[2]["windows"]
                    check(f"{who}: the window is listed", [entry["window_id"] for entry in listed] == [int(window)], listed)
                    moved = server.call("move_to_agent_screen", window_id=int(window))[:2]
                    check(f"{who}: 'move' says it stays there and to go on, not an error",
                          not moved[0] and moved[1].startswith("Not moved") and "go on" in moved[1], moved)
                    check(f"{who}: the window didn't move", win32.window_rect(window) == place)
                    own = [h for h in win32.top_level_windows() if win32.class_name(h) == "MimePreview"
                           and win32.thread_and_process(h)[1] in rust.process_tree(server.process.pid)]
                    check(f"{who}: no empty preview opens", not own, own)
                    picture = server.picture(int(window))
                    check(f"{who}: a picture of it there", isinstance(picture, bytes) and picture.startswith(b"\x89PNG"), picture if isinstance(picture, str) else "")
                    typed = server.call("type_text", window_id=int(window), text="typed without a screen")[:2]
                    clicked = server.call("click", window_id=int(window), x=320, y=240)[:2]
                    check(f"{who}: typing and clicking work there", not typed[0] and not clicked[0], (typed, clicked))
                    check(f"{who}: what was typed is there", "typed without a screen" in text_in(window), text_in(window))
                    back = server.call("move_back", window_id=int(window))[:2]
                    check(f"{who}: move_back has nothing to do", not back[0] and win32.window_rect(window) == place, back)
                    answers[who] = tuple(rust.without_user_notes(answer) for answer in (moved, typed, back))
                    if who == "Rust":
                        press_preview_key(server)
                        opened = previews(server)
                        check("Ctrl+Alt+F10 still opens the preview", len(opened) == 1 and win32.window_text(opened[0]) == "Mime", opened)
                        wanted = os.environ.get("MIME_WINDOWS_ON")
                        where = [monitor_of(win32.window_rect(h))["device"] for h in (opened[0], window)] if opened else []
                        check("  ...on the screen chosen for the tests", not wanted or where == [wanted] * 2, where)
                        if "--picture" in sys.argv and opened:
                            from tests.support.picture import capture_pixels, encode_png
                            (rust.SCRATCH / "preview-no-screen.png").write_bytes(encode_png(*capture_pixels(opened[0])))
                finally:
                    server.end()
            front.going = False
            front.join()
            check(f"{who}: never in front ({'many' if front.looks > 500 else front.looks} looks), no fake input",
                  front.looks > 500 and not front.seen and not outside.watcher.injected_mouse and not outside.watcher.injected_keys,
                  (front.looks, front.seen, outside.summary()))
        finally:
            process.kill()
    check("the same answers from both", answers["Rust"] == answers["Python"], answers)
    print(f"\n{sum(results)} of {len(results)} checks passed")
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
