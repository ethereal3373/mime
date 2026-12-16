"""
test_lead_and_stop.py - who may act, and how it all stops.

  1. several Claude Code sessions: one Mime leads, the others answer BUSY, and one
     of them takes over when the first ends;
  2. the stop key (Windows' message for it is sent to Mime; no key is pressed):
     everything is refused afterwards;
  3. another program has the stop key already: Mime does nothing at all;
  4. rules that weren't there at the last start: Claude is told once.

Run:  .venv\\Scripts\\python.exe tools\\hidden_test.py test_lead_and_stop
"""

import time

from tests.support import checks, server, win32
from tests.support.guard import Guard

RULES = {"allow": [{"program": "test_window.exe"}], "preview": "hotkey_only"}


def several(check):
    first, second, third = server.Running(), server.Running(), None
    try:
        with Guard(None, target_pid=first.process.pid) as guard:
            check("the first session works", not first.call("list_windows")[0])
            error, text, _ = second.call("list_windows")
            check("a second one answers BUSY", error and text.startswith("BUSY: "), text)
            second.end()
            time.sleep(0.5)
            third = server.Running()
            check("  ...and so does a third, after the second has ended", third.call("list_windows")[1].startswith("BUSY: "))
            check("  ...while the first goes on", not first.call("list_windows")[0])
            first.end()
            time.sleep(0.5)
            check("the first ends: the waiting one takes over", not third.call("list_windows")[0])
        check("nobody came to the front, no fake input", not guard.tool_violations, guard.summary())
    finally:
        for mime in (first, second, third):
            if mime and mime.process.poll() is None:
                mime.end()


def stop_key(check, window):
    mime = server.Running()
    try:
        before = mime.call("list_windows")[2]["windows"]
        mime.press_stop_key()
        after = mime.call("list_windows")[2]
        check("the stop key empties the list", len(before) == 1 and after["windows"] == [], (before, after))
        check("  ...the answer says who stopped it and who can go on", after["note"].startswith("STOPPED by the user") and "Resume" in after["note"], after["note"])
        for tool, arguments in (("click", {"x": 5, "y": 5}), ("screenshot_window", {}), ("type_text", {"text": "x"}), ("press_keys", {"keys": "enter"}),
                                ("scroll", {"x": 5, "y": 5}), ("wait_for_change", {}), ("record_window", {}), ("move_to_agent_screen", {}), ("move_back", {})):
            error, text, _ = mime.call(tool, window_id=window, **arguments)
            check(f"  ...{tool} is refused", error and text.startswith("STOPPED: "), text)
        error, text, _ = mime.call("start_program", program="x.exe", folder="C:\\")
        check("  ...start_program too", error and "STOPPED" in text, text)
    finally:
        mime.end()


def no_stop_key(check, window):
    taken = win32.user32.RegisterHotKey(None, 99, 0x0002 | 0x0001 | 0x4000, 0x7B)           # Ctrl+Alt+F12
    mime = server.Running()
    try:
        answer = mime.call("list_windows")[2]
        check("another program has the stop key: no windows, and why", taken and answer["windows"] == [] and answer["note"].startswith("STOPPED")
              and "another program" in answer["note"], answer)
        error, text, _ = mime.call("click", window_id=window, x=5, y=5)
        check("  ...and no action", error and "another program" in text, text)
    finally:
        mime.end()
        if taken:
            win32.user32.UnregisterHotKey(None, 99)


def new_rules(check):
    def note(config):
        server.write_config({"preview": "hotkey_only", **config})
        mime = server.Running()
        try:
            return mime.call("list_windows")[2]["note"]
        finally:
            mime.end()
    one, two = {"program": "test_window.exe", "title_contains": "mime"}, {"program": "other.exe"}
    server.forget_seen_rules()
    said = note({"allow": [one]})
    check("a rule for the first time: Claude must tell the user", "TELL THE USER FIRST" in said and "test_window.exe" in said, said)
    check("  ...only once", "TELL THE USER FIRST" not in note({"allow": [one]}))
    said = note({"allow": [one, two]})
    check("one more rule: only that one is named", "TELL THE USER FIRST" in said and "other.exe" in said and "test_window.exe" not in said, said)
    said = note({"allow": [{"program": "test_window.exe"}, two]})
    check("a rule that lost its title allows more, so it counts as new", "TELL THE USER FIRST" in said and "test_window.exe" in said, said)


def test(check):
    server.write_config(RULES)
    several(check)
    process, window = server.open_test_window()
    try:
        stop_key(check, int(window))
        no_stop_key(check, int(window))
    finally:
        process.kill()
    new_rules(check)


if __name__ == "__main__":
    checks.run(test)
