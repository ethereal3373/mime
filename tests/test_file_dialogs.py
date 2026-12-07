"""
test_file_dialogs.py - security: Open/Save dialogs can never be used, in any
program (security re-check, finding 11).

Open/Save/Browse dialogs are built from the same parts as File Explorer. From
their address bar or file list a program can be started (typing "cmd" there
is a well-known way out of locked-down PCs). So Second Screen refuses every
window that contains such a part, even in an allowed program like Notepad.

Opening a real dialog would put a window on the user's screen, so the test
uses the desktop instead: it is made of the same file-browser part
(SHELLDLL_DefView), which proves the class names are the real ones. Checks:
  - the desktop's window really contains a file-browser part
  - a normal window allowed with Ctrl+Alt+F11 is allowed
  - the same window with a file-browser part inside is refused, and the
    refusal says why (the part is borrowed from the desktop for the test)
  - Ctrl+Alt+F11 on such a window is refused too (simulated; no keys pressed)

Run:  .venv\\Scripts\\python.exe -m tests.test_file_dialogs
"""

import sys
from pathlib import Path

from second_screen import safety as safety_module, win32
from second_screen.safety import Safety, NotAllowed, has_file_browser, is_blocked_program

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-file-dialogs-config.json"   # never created: no rules


def find_desktop_file_view():
    """(top window, its SHELLDLL_DefView) of the desktop, or (None, None)."""
    for top in win32.top_level_windows() + [win32.user32.FindWindowW("Progman", None)]:
        for child in win32.child_windows(top):
            if win32.class_name(child) == "SHELLDLL_DefView":
                return top, child
    return None, None


def main():
    results = []
    desktop, file_view = find_desktop_file_view()
    results.append(("the desktop contains a real file-browser part (SHELLDLL_DefView)",
                    bool(file_view) and has_file_browser(desktop), ""))

    normal = next((h for h in win32.top_level_windows()
                   if win32.user32.GetAncestor(h, safety_module.GA_ROOT) == h
                   and not is_blocked_program(safety_module.program_of(h))
                   and safety_module.blocked_inner_program(h) is None
                   and not has_file_browser(h)), None)
    if not (normal and file_view):
        results.append(("a normal window to test with", False, "none open"))
    else:
        safety = Safety(CONFIG)
        safety.hotkey_allowed[normal] = safety_module.window_identity(normal)
        results.append(("a normal window allowed by hotkey is allowed", safety.is_allowed(normal), ""))

        real_children = win32.child_windows
        win32.child_windows = lambda parent: real_children(parent) + (
            [file_view] if parent == normal else [])
        real_foreground = win32.user32.GetForegroundWindow
        try:
            results.append(("with a file-browser part inside, it is refused",
                            not safety.is_allowed(normal), ""))
            try:
                safety.check(normal)
                results.append(("the refusal says it is an Open/Save dialog", False, "not refused"))
            except NotAllowed as error:
                results.append(("the refusal says it is an Open/Save dialog",
                                "Open/Save dialog" in str(error), ""))
            safety.hotkey_allowed.clear()
            win32.user32.GetForegroundWindow = lambda: normal   # pretend it is in front
            safety.toggle_front_window()
            results.append(("Ctrl+Alt+F11 on it is refused", normal not in safety.hotkey_allowed, ""))
        finally:
            win32.child_windows = real_children
            win32.user32.GetForegroundWindow = real_foreground

    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    return 0 if results and all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
