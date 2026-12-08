"""
test_office_windows.py - security: Office's macro editor, its classic
dialogs (such as the "Macros" list), Options with the Trust Center, and its
sign-in and account pop-ups can never be used, whatever the rules say.

The class names come from spike/office_dialogs.py (see docs/office-spike.md).
Opening those windows for real would put them on the user's screen, so the
test takes a normal window, allows it with Ctrl+Alt+F11 (simulated), and
then makes Mime see it under each Office class name. Checks, per class:
  - the window is refused
  - the refusal says why (it names Office's windows)
  - Ctrl+Alt+F11 on it is refused too (simulated; no keys are pressed)
and that a normal Office window (Word's "OpusApp") is NOT refused.

Run:  .venv\\Scripts\\python.exe -m tests.test_office_windows
"""

import sys
from pathlib import Path

from mime import safety as safety_module, win32
from mime.safety import Safety, NotAllowed, has_file_browser, is_blocked_program

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-office-windows-config.json"   # never created: no rules

RISKY = {
    "wndclass_desked_gsk": "the macro editor",
    "bosa_sdm_msword": "Word's classic dialogs (Macros, Font...)",
    "bosa_sdm_XL9": "Excel's classic dialogs (Macro...)",
    "NUIDialog": "Options / Trust Center and sign-in",
    "BasicEmbeddedBrowser": "Office's web pop-ups",
}


def main():
    results = []
    normal = next((h for h in win32.top_level_windows()
                   if win32.user32.GetAncestor(h, safety_module.GA_ROOT) == h
                   and win32.user32.IsWindowVisible(h)
                   and not is_blocked_program(safety_module.program_of(h))
                   and safety_module.blocked_inner_program(h) is None
                   and not has_file_browser(h)
                   and not safety_module.is_office_risky(h)), None)
    if not normal:
        print("FAIL a normal window to test with  - none open")
        return 1

    safety = Safety(CONFIG)
    identity = safety_module.window_identity(normal)
    real_class_name = win32.class_name
    real_foreground = win32.user32.GetForegroundWindow
    try:
        win32.user32.GetForegroundWindow = lambda: normal     # pretend it is in front
        for fake, what in [("OpusApp", "Word's main window")] + list(RISKY.items()):
            win32.class_name = lambda h, fake=fake: fake if h == normal else real_class_name(h)
            safety.hotkey_allowed[normal] = identity
            if fake == "OpusApp":
                results.append((f"{what} ({fake}) stays allowed", safety.is_allowed(normal)))
                continue
            results.append((f"{what} ({fake}) is refused", not safety.is_allowed(normal)))
            try:
                safety.check(normal)
                results.append((f"  the refusal names Office's windows", False))
            except NotAllowed as error:
                results.append((f"  the refusal names Office's windows", "Office's own windows" in str(error)))
            safety.hotkey_allowed.clear()
            safety.toggle_front_window()
            results.append((f"  Ctrl+Alt+F11 on it is refused", normal not in safety.hotkey_allowed))
    finally:
        win32.class_name = real_class_name
        win32.user32.GetForegroundWindow = real_foreground

    for name, ok in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}")
    return 0 if results and all(ok for _, ok in results) else 1


if __name__ == "__main__":
    sys.exit(main())
