"""
test_blocked.py - security: programs that could start other programs can
never be allowed (security review, finding 2).

Uses the taskbar, which always exists and belongs to File Explorer
(explorer.exe), as the "powerful" window. Checks:
  - the block list has the important programs (terminals, Explorer, Task
    Manager, Claude Code, password managers), and an unknown program counts
    as blocked
  - a config rule for explorer.exe is ignored, and the setup check says so
  - even with such a rule, the taskbar is not allowed and the action is refused
  - Ctrl+Alt+F11 on an Explorer window is refused (the hotkey is simulated by
    pretending the taskbar is in front; no keys are pressed)
  - a normal program (notepad.exe) can still be allowed by a rule
  - a window with an inner part owned by a blocked program is refused (like
    Settings inside ApplicationFrameHost's frame); simulated with the taskbar

Uses a temporary config in scratch/, never yours.
Run:  .venv\\Scripts\\python.exe -m tests.test_blocked
"""

import json
import os
import sys
from pathlib import Path

from second_screen import check, safety as safety_module, win32
from second_screen.safety import Safety, NotAllowed, is_blocked_program

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-blocked-config.json"


def main():
    results = []
    must_block = ["cmd.exe", "PowerShell.exe", "WindowsTerminal.exe", "explorer.exe", "Taskmgr.exe",
                  "regedit.exe", "claude.exe", "Claude.exe", "Code.exe", "KeePassXC.exe", "?", "",
                  # added by the re-check (finding 12)
                  "WezTerm-gui.exe", "pycharm64.exe", "notepad++.exe", "SearchHost.exe",
                  "PowerToys.PowerLauncher.exe", "QuickAssist.exe", "AnyDesk.exe", "mshta.exe",
                  "procexp64.exe"]
    missing = [p for p in must_block if not is_blocked_program(p)]
    results.append(("block list: terminals, Explorer, Claude, password managers, unknown",
                    not missing, ", ".join(missing)))
    results.append(("normal programs are not blocked",
                    not any(is_blocked_program(p) for p in ["notepad.exe", "mspaint.exe", "chrome.exe"]), ""))

    taskbar = win32.user32.FindWindowW("Shell_TrayWnd", None)
    results.append(("the taskbar belongs to explorer.exe",
                    bool(taskbar) and safety_module.program_of(taskbar) == "explorer.exe", ""))

    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(json.dumps({"allow": [{"program": "explorer.exe", "title_contains": ""},
                                            {"program": "notepad.exe", "title_contains": ""}]}),
                      encoding="utf-8")
    safety = Safety(CONFIG)
    results.append(("a rule for explorer.exe is ignored",
                    safety.blocked_rules == ["explorer.exe"]
                    and [r["program"] for r in safety.rules] == ["notepad.exe"], ""))
    results.append(("even with that rule the taskbar is not allowed", not safety.is_allowed(taskbar), ""))
    try:
        safety.check(taskbar)
        results.append(("an action on it is refused", False, ""))
    except NotAllowed:
        results.append(("an action on it is refused", True, ""))

    os.environ["SECOND_SCREEN_CONFIG"] = str(CONFIG)
    status, found, todo = check.check_config()
    results.append(("the setup check says the rule is ignored",
                    status == "NOTE" and "explorer.exe" in found and "never be allowed" in todo, status))

    real_foreground = win32.user32.GetForegroundWindow
    win32.user32.GetForegroundWindow = lambda: taskbar      # pretend the taskbar is in front
    try:
        safety.toggle_front_window()
    finally:
        win32.user32.GetForegroundWindow = real_foreground
    results.append(("Ctrl+Alt+F11 on an Explorer window is refused",
                    taskbar not in safety.hotkey_allowed and not safety.is_allowed(taskbar), ""))

    notepads = [h for h in win32.top_level_windows() if win32.class_name(h) == "Notepad"]
    if notepads:
        results.append(("a notepad.exe rule still allows Notepad", safety.is_allowed(notepads[0]), ""))

    # Re-check, finding 12: an allowed window with an INNER part that belongs to a
    # blocked program is refused. Simulated: any allowed-able window, with the
    # taskbar (explorer.exe) pretending to be one of its inner windows.
    normal = next((h for h in win32.top_level_windows()
                   if win32.user32.GetAncestor(h, safety_module.GA_ROOT) == h
                   and not is_blocked_program(safety_module.program_of(h))
                   and safety_module.blocked_inner_program(h) is None), None)
    if normal:
        inner = Safety(CONFIG)
        inner.hotkey_allowed[normal] = safety_module.window_identity(normal)
        results.append(("a normal window allowed by hotkey is allowed", inner.is_allowed(normal), ""))
        real_children = win32.child_windows
        win32.child_windows = lambda parent: real_children(parent) + [taskbar]
        try:
            results.append(("with a blocked program inside it, it is refused",
                            not inner.is_allowed(normal)
                            and safety_module.blocked_inner_program(normal) == "explorer.exe", ""))
        finally:
            win32.child_windows = real_children
    else:
        results.append(("a normal window to test inner parts with", False, "none open"))

    CONFIG.unlink(missing_ok=True)
    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    return 0 if results and all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
