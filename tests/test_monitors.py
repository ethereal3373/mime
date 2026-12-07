"""
test_monitors.py - Stage 3 on the REAL second monitor (until the virtual one
is installed). Uses only the Notepad test window (scratch/test.txt).

Checks, each move inside the guard (cursor + front window unchanged, no fake input):
  1. move the window to the other monitor, then back to the exact same place
  2. CRASH: a helper process moves the window and is then killed hard;
     the watchdog must put the window back within a few seconds. The helper
     works like the server: its watchdog starts only with that first move.
  3. leftover state from a crashed run is restored at the next start,
     but NOT while the owning server is still alive

Run:  .venv\\Scripts\\python.exe -m tests.test_monitors
"""

import json
import os
import subprocess
import sys
import time
from pathlib import Path

from second_screen import win32
from second_screen.guard import Guard
from second_screen.monitors import Mover, agent_monitor, list_monitors, monitor_of, restore_all, _write_state
from second_screen.safety import Safety

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-config.json"
STATE = ROOT / "scratch" / "moved-test.json"

CHILD = r"""
import sys, time
from second_screen.monitors import Mover, agent_monitor, list_monitors
hwnd, device, state = int(sys.argv[1]), sys.argv[2], sys.argv[3]
# Like the server: the watchdog starts only with the first move (no head start).
Mover(state, watchdog_on_first_move=True).move_to(hwnd, next(m for m in list_monitors() if m["device"] == device))
print("moved", flush=True)
time.sleep(60)                       # the test kills us long before this
"""


def wait_until(condition, seconds):
    end = time.time() + seconds
    while time.time() < end:
        if condition():
            return True
        time.sleep(0.1)
    return condition()


def main():
    CONFIG.write_text(json.dumps({"allow": [{"program": "notepad.exe", "title_contains": "test.txt"}]}),
                      encoding="utf-8")
    STATE.unlink(missing_ok=True)
    windows = [h for h in Safety(CONFIG).allowed_windows() if win32.class_name(h) == "Notepad"]
    if len(windows) != 1:
        print("Notepad test window (scratch/test.txt) is not open.")
        return 1
    hwnd = windows[0]
    monitors = list_monitors()
    original = win32.window_rect(hwnd)
    home = monitor_of(original, monitors)
    other = agent_monitor() or next(m for m in monitors if m["device"] != home["device"])
    print(f"window on {home['device']}, test target {other['device']}")
    results = []
    mover = Mover(STATE)

    # 1. there and back
    with Guard(hwnd) as guard:
        mover.move_to(hwnd, other)
        time.sleep(0.5)
    on_other = monitor_of(win32.window_rect(hwnd), monitors)["device"] == other["device"]
    results.append(("move to the other monitor", on_other and not guard.tool_violations, guard.summary()))
    results.append(("state file lists the window", mover.is_moved(hwnd), ""))
    with Guard(hwnd) as guard:
        mover.move_back(hwnd)
        time.sleep(0.5)
    back = win32.window_rect(hwnd)
    results.append(("move back to the exact same place", back == original and not guard.tool_violations,
                    f"{back} vs {original}; {guard.summary()}"))
    results.append(("state file empty again", not mover.is_moved(hwnd), ""))

    # 2. crash: helper moves the window, then is killed without any cleanup
    child = subprocess.Popen([sys.executable, "-c", CHILD, str(hwnd), other["device"], str(STATE)],
                             cwd=ROOT, stdout=subprocess.PIPE, text=True,
                             env={**os.environ, "PYTHONPATH": str(ROOT)})
    moved = child.stdout.readline().strip() == "moved"
    away = monitor_of(win32.window_rect(hwnd), monitors)["device"] == other["device"]
    subprocess.run(["taskkill", "/F", "/T", "/PID", str(child.pid)], capture_output=True)
    restored = wait_until(lambda: win32.window_rect(hwnd) == original, 5)
    results.append(("crash: watchdog puts the window back", moved and away and restored,
                    f"moved={moved} away={away} restored={restored}"))

    # 3. leftover state from a crashed run
    mover.move_to(hwnd, other)
    state = json.loads(STATE.read_text(encoding="utf-8"))
    results.append(("not restored while its server is alive",
                    restore_all(STATE, only_if_owner_dead=True) == 0, ""))
    state["owner_pid"] = 999999          # a process id that does not exist
    _write_state(STATE, state)
    count = restore_all(STATE, only_if_owner_dead=True)
    results.append(("restored at next start when the server is gone",
                    count == 1 and win32.window_rect(hwnd) == original, f"{count} window(s)"))

    STATE.unlink(missing_ok=True)
    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    return 0 if all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
