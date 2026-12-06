"""
test_safety.py - checks the allow-list and the stop hotkey.

Uses a temporary config (scratch/test-config.json) that allows only Notepad
windows whose title contains "test.txt". Needs the Notepad test window
(scratch/test.txt open in Notepad) to be open for the "allowed" check.

The stop hotkey is simulated by sending the hotkey MESSAGE directly to our
own hotkey thread (no keys are pressed).

Run:  .venv\\Scripts\\python.exe -m tests.test_safety
"""

import json
import sys
import time
from pathlib import Path

from second_screen import win32
from second_screen.safety import Safety, HotkeyThread, NotAllowed, Stopped, HOTKEY_STOP

CONFIG = Path(__file__).resolve().parent.parent / "scratch" / "test-config.json"


def main():
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(json.dumps({"allow": [{"program": "notepad.exe", "title_contains": "test.txt"}]}),
                      encoding="utf-8")
    safety = Safety(CONFIG)
    results = []

    allowed = safety.allowed_windows()
    notepads = [h for h in allowed if win32.class_name(h) == "Notepad"]
    results.append(("rule allows the Notepad test window", len(notepads) == 1))
    results.append(("nothing else is allowed", len(allowed) == len(notepads)))

    desktop = win32.user32.GetDesktopWindow()
    try:
        safety.check(desktop)
        results.append(("other window refused", False))
    except NotAllowed:
        results.append(("other window refused", True))

    if notepads:
        child = win32.child_windows(notepads[0])[0]
        results.append(("child window of an allowed window refused", not safety.is_allowed(child)))

    hotkeys = HotkeyThread(safety)
    hotkeys.start()
    hotkeys.ready.wait(2)
    results.append(("hotkeys registered", "already used" not in safety.hotkey_status))

    stop_actions = []
    safety.on_stop.append(lambda: stop_actions.append('windows put back'))
    win32.user32.PostThreadMessageW(hotkeys.thread_id, win32.WM_HOTKEY, HOTKEY_STOP, 0)
    time.sleep(0.3)
    results.append(('stop runs the put-windows-back step', stop_actions == ['windows put back']))
    try:
        safety.check(notepads[0] if notepads else desktop)
        results.append(("stop refuses everything", False))
    except Stopped:
        results.append(("stop refuses everything", True))
    results.append(("stop empties the allowed list", safety.allowed_windows() == []))
    hotkeys.stop_listening()

    for name, ok in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}")
    print("hotkeys:", safety.hotkey_status)
    return 0 if all(ok for _, ok in results) else 1


if __name__ == "__main__":
    sys.exit(main())
