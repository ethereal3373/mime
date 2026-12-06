"""
test_rights.py - security: no work as administrator, and a Ctrl+Alt+F11
permission belongs to one window only (security review, findings 6 and 7).

  - this test runs normally (not as administrator), and Second Screen knows it
  - pretending to run as administrator: every action is refused with a clear
    message, nothing is allowed, and Ctrl+Alt+F11 does nothing
  - Ctrl+Alt+F11 remembers the window's process and program; if the window
    number later belongs to another process, the permission is gone

Ctrl+Alt+F11 is simulated by pretending a window is in front; no keys are
pressed. The window used is any normal (not blocked) window that is open; the
permission only lives inside this test. Uses a temporary empty config.
Run:  .venv\\Scripts\\python.exe -m tests.test_rights
"""

import json
import sys
from pathlib import Path

from second_screen import win32
from second_screen.safety import (Safety, NotAllowed, is_blocked_program, running_as_admin,
                                  window_identity)

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-rights-config.json"


def press_allow_on(safety, hwnd):
    """Simulate Ctrl+Alt+F11 with hwnd in front."""
    real = win32.user32.GetForegroundWindow
    win32.user32.GetForegroundWindow = lambda: hwnd
    try:
        safety.toggle_front_window()
    finally:
        win32.user32.GetForegroundWindow = real


def main():
    results = []
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(json.dumps({"allow": []}), encoding="utf-8")

    results.append(("this test runs normally (not as administrator)", running_as_admin() is False, ""))

    normal = next((h for h in win32.top_level_windows()
                   if win32.user32.GetAncestor(h, 2) == h and not is_blocked_program(window_identity(h)[1])),
                  None)
    results.append(("found a normal window to test with", normal is not None, ""))

    admin = Safety(CONFIG)
    admin.elevated = True                     # pretend: running as administrator
    try:
        admin.check(normal or 0)
        results.append(("as administrator: actions are refused", False, ""))
    except NotAllowed as error:
        results.append(("as administrator: actions are refused", "administrator" in str(error), ""))
    if normal:
        press_allow_on(admin, normal)
        results.append(("as administrator: Ctrl+Alt+F11 does nothing",
                        not admin.hotkey_allowed and admin.allowed_windows() == [], ""))

    if normal:
        safety = Safety(CONFIG)
        press_allow_on(safety, normal)
        results.append(("Ctrl+Alt+F11 allows the window, with its process and program",
                        safety.is_allowed(normal) and safety.hotkey_allowed.get(normal) == window_identity(normal), ""))
        pid, program = window_identity(normal)
        safety.hotkey_allowed[normal] = (pid + 4, program)   # as if the number now belonged to another process
        results.append(("same window number, other process: not allowed, permission dropped",
                        not safety.is_allowed(normal) and normal not in safety.hotkey_allowed, ""))
        press_allow_on(safety, normal)
        press_allow_on(safety, normal)
        results.append(("pressing twice still removes it again", not safety.is_allowed(normal), ""))

    CONFIG.unlink(missing_ok=True)
    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    return 0 if results and all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
