"""
test_check.py - Stage 5, step 3: the setup check (`mime check`).

Makes each problem happen on purpose and checks that it is reported:
  - a good setup -> all 6 checks, "ready"
  - no windows allowed yet -> a NOTE with what to do (still ready)
  - a broken config.json -> FAIL, not ready, exit code 1
  - no virtual monitor -> FAIL
  - the stop key taken by another program -> FAIL
  - a Mime server already running -> hotkeys OK, and no second
    server is started (it would put back the first one's windows)

Uses temporary configs in scratch/ (MIME_CONFIG), never yours.
Run:  .venv\\Scripts\\python.exe -m tests.test_check
"""

import json
import os
import subprocess
import sys
import time
from pathlib import Path

from mime import check
from mime.safety import MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_F12, Safety
from mime.win32 import kernel32, user32

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-check-config.json"
COMMAND = [sys.executable, "-m", "mime.cli", "check"]


def use_config(text):
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(text, encoding="utf-8")
    os.environ["MIME_CONFIG"] = str(CONFIG)


def by_name(results):
    return {r["check"]: r for r in results}


def cli(arguments=()):
    run = subprocess.run(COMMAND + list(arguments), cwd=ROOT, capture_output=True, text=True,
                         encoding="utf-8", env=os.environ.copy())
    return run.returncode, run.stdout


def main():
    results = []

    use_config(json.dumps({"allow": [{"program": "notepad.exe"}], "preview": "when_used"}))
    Safety(CONFIG).new_rules_since_last_start()     # as if Mime had started with it before
    report = by_name(check.run_checks())
    # (the virtual screen is optional: a NOTE on a PC without it)
    wanted = {"Agent screen": "OK" if check.agent_monitor(CONFIG) else "NOTE"}
    results.append(("good setup: all 6 checks, all OK",
                    list(report) == ["Windows", "Python", "Config", "Agent screen", "Hotkeys", "Server"]
                    and all(r["status"] == wanted.get(name, "OK") for name, r in report.items()),
                    ", ".join(f"{n} {r['status']}" for n, r in report.items())))
    code, out = cli()
    results.append(("command says ready, exit code 0", code == 0 and "RESULT: ready" in out, f"exit {code}"))
    code, out = cli(["--json"])
    results.append(("--json gives a readable answer", code == 0 and json.loads(out)["ready"] is True, ""))

    use_config(json.dumps({"allow": []}))
    config = check.check_config()
    results.append(("no windows allowed: NOTE with what to do",
                    config[0] == "NOTE" and "Ctrl+Alt+F11" in config[2], config[0]))

    use_config("{ this is not json")
    started = time.monotonic()
    code, out = cli()
    seconds = time.monotonic() - started
    results.append(("broken config: FAIL, not ready, exit code 1",
                    code == 1 and "FAIL Config" in out and "not ready" in out, f"exit {code}"))
    results.append(("broken config: the server problem is found at once",
                    "stopped right after starting" in out and seconds < 10, f"{seconds:.1f} s"))

    use_config(json.dumps({"allow": [], "agent_monitor": "\\\\.\\DISPLAY99"}))
    screen = check.check_agent_screen()
    results.append(("a screen named in the settings that isn't there: NOTE, and which one",
                    screen[0] == "NOTE" and "DISPLAY99" in screen[1], screen[0]))
    use_config(json.dumps({"allow": []}))
    real, check.agent_monitor = check.agent_monitor, lambda path: None       # a PC without the virtual screen
    screen = check.check_agent_screen()
    report = by_name(check.run_checks())
    check.agent_monitor = real
    results.append(("no virtual screen: only a NOTE, Mime is ready",
                    screen[0] == "NOTE" and "INSTALL.md" in screen[2] and all(r["status"] != "FAIL" for r in report.values()),
                    screen[0]))

    taken = user32.RegisterHotKey(None, 0xBEEF, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_F12)
    hotkeys = check.check_hotkeys()
    user32.UnregisterHotKey(None, 0xBEEF)
    results.append(("stop key used by another program: FAIL",
                    taken and hotkeys[0] == "FAIL" and "F12" in hotkeys[1], hotkeys[0]))

    marker = check.mark_server_running()
    running = check.server_running()
    taken = user32.RegisterHotKey(None, 0xBEEF, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_F12)
    hotkeys = check.check_hotkeys()
    user32.UnregisterHotKey(None, 0xBEEF)
    server = check.check_server()
    kernel32.CloseHandle(marker)
    results.append(("server running: its hotkeys are fine", running and taken and hotkeys[0] == "OK", hotkeys[0]))
    results.append(("server running: no second server started",
                    server[0] == "OK" and "not started" in server[1], ""))
    results.append(("marker gone when the server ends", not check.server_running(), ""))

    CONFIG.unlink(missing_ok=True)
    Safety(CONFIG).seen_rules_path().unlink(missing_ok=True)
    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    return 0 if results and all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
