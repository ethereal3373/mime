"""
test_two_servers.py - Stage 5, step 4a: two Claude Code sessions = two servers.

Only ONE may act (the "lead"); the other answers BUSY and must not touch the
lead's moved windows. When the lead ends, the other takes over.

  1. server A starts first and leads; server B answers BUSY
  2. A moves the Notepad test window to the agent screen
  3. B ends -> the window stays where A put it (B must not put it back)
  4. a new server C waits; A ends -> the window goes back (A's job)
  5. C's next action works: it took over the lead
(the guard watches both servers the whole time)

Needs the Notepad test window (scratch/test.txt) open and not minimized.
Run:  .venv\\Scripts\\python.exe -m tests.test_two_servers
"""

import json
import sys
import time

from second_screen import win32
from second_screen.guard import Guard
from second_screen.monitors import restore_all
from second_screen.safety import Safety
from tests.test_server_preview import CONFIG, Server


def main():
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(json.dumps({"allow": [{"program": "notepad.exe", "title_contains": "test.txt"}],
                                  "preview": "hotkey_only"}), encoding="utf-8")
    notepads = [h for h in Safety(CONFIG).allowed_windows() if win32.class_name(h) == "Notepad"]
    if not notepads:
        raise SystemExit("Notepad test window (scratch/test.txt) is not open - cannot continue.")
    notepad = notepads[0]
    if win32.user32.IsIconic(notepad):
        raise SystemExit("The Notepad test window is minimized - please restore it, then run again.")
    original = win32.window_rect(notepad)
    results = []
    a = b = c = None
    try:
        a = Server()
        b = Server()
        with Guard(None, target_pid=a.pid) as guard_a, Guard(None, target_pid=b.pid) as guard_b:
            error, text = a.call("list_windows")
            results.append(("first server leads: its actions work", not error, ""))
            error, text = b.call("list_windows")
            results.append(("second server answers BUSY", error and "BUSY:" in text, ""))

            error, text = a.call("move_to_agent_screen", window_id=int(notepad))
            moved = win32.window_rect(notepad)
            results.append(("lead moves the window to the agent screen", not error and moved != original,
                            text[:60]))
            b.end()
            b = None
            time.sleep(1.0)
            results.append(("the waiting server ends: the window stays put",
                            win32.window_rect(notepad) == moved, ""))

            c = Server()
            error, text = c.call("list_windows")
            results.append(("a new server waits while the lead runs", error and "BUSY:" in text, ""))
            a.end()
            a = None
            time.sleep(1.0)
            results.append(("the lead ends: the window goes back", win32.window_rect(notepad) == original, ""))
            error, text = c.call("list_windows")
            results.append(("the waiting server takes over the lead", not error, ""))
        results.append(("no server came to the front, no fake input",
                        not guard_a.tool_violations and not guard_b.tool_violations, guard_a.summary()))
    finally:
        for server in (a, b, c):
            if server:
                server.end()
        restore_all()

    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    return 0 if results and all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
