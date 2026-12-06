"""
test_full_path.py - security: a rule can name a program's FULL PATH, so only
that exact program file matches (security review, finding 8).

Needs the Notepad test window (scratch\\test.txt open in Notepad).
  - a rule with Notepad's real full path allows it (any case, %SystemRoot% works)
  - a rule with the same file name in ANOTHER folder does not
  - a plain "notepad.exe" rule still works as before
  - a full-path rule for a blocked program (cmd.exe) is ignored, and the
    setup check says so

Uses temporary configs in scratch/, never yours.
Run:  .venv\\Scripts\\python.exe -m tests.test_full_path
"""

import json
import os
import sys
from pathlib import Path

from second_screen import check, win32
from second_screen.safety import Safety

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-full-path-config.json"


def safety_with(rules):
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(json.dumps({"allow": rules}), encoding="utf-8")
    return Safety(CONFIG)


def main():
    results = []
    notepads = [h for h in win32.top_level_windows() if win32.class_name(h) == "Notepad"]
    results.append(("the Notepad test window is open", bool(notepads), ""))
    if notepads:
        notepad = notepads[0]
        real = win32.process_path(win32.thread_and_process(notepad)[1])
        results.append(("Notepad's full path can be read", real.lower().endswith("notepad.exe"), ""))

        results.append(("rule with the real full path: allowed",
                        safety_with([{"program": real.upper()}]).is_allowed(notepad), ""))
        system_root = os.path.expandvars("%SystemRoot%").lower()
        if real.lower().startswith(system_root):
            with_variable = "%SystemRoot%" + real[len(system_root):]
            results.append(("rule with %SystemRoot% in the path: allowed",
                            safety_with([{"program": with_variable}]).is_allowed(notepad), ""))
        results.append(("same file name in another folder: not allowed",
                        not safety_with([{"program": r"C:\Somewhere\Else\notepad.exe"}]).is_allowed(notepad), ""))
        results.append(("plain notepad.exe rule: still allowed",
                        safety_with([{"program": "notepad.exe"}]).is_allowed(notepad), ""))

    blocked = safety_with([{"program": r"C:\Windows\System32\cmd.exe"}])
    results.append(("full-path rule for cmd.exe: ignored",
                    blocked.rules == [] and blocked.blocked_rules == ["cmd.exe"], ""))
    os.environ["SECOND_SCREEN_CONFIG"] = str(CONFIG)
    status, found, _ = check.check_config()
    results.append(("the setup check says it is ignored", status == "NOTE" and "cmd.exe" in found, status))

    CONFIG.unlink(missing_ok=True)
    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    return 0 if results and all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
