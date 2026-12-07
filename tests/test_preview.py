"""
test_preview.py - checks the preview window (Stage 4, step 1).

  1. it opens without taking the focus (guard on OUR OWN program: it must
     never come to the front, and no fake input)
  2. it shows the agent screen LIVE: moving the Notepad test window onto the
     agent screen changes the preview's picture
  3. it draws 1 picture per second while the agent does nothing, and about 5
     per second right after an action (it speeds up at once)
  4. minimized, it stops drawing; restored, it draws again
  5. CPU while showing (agent idle), and while minimized (10 s each)

Uses the Notepad test window (scratch/test.txt); it goes back where it was.
The preview's pixels are compared in memory only.

Run:  .venv\\Scripts\\python.exe -m tests.test_preview
"""

import json
import os
import sys
import time
from pathlib import Path

from second_screen import win32
from second_screen.actions import Activity, capture_pixels
from second_screen.guard import Guard
from second_screen.monitors import Mover, agent_monitor
from second_screen.preview import Preview
from second_screen.safety import Safety

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "tools"))
from measure_idle import measure  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-config.json"
STATE = ROOT / "scratch" / "moved-test.json"
SW_SHOWNOACTIVATE, SW_SHOWMINNOACTIVE = 4, 7


def changed_fraction(a, b):
    """How much of the picture changed (0.0 - 1.0), comparing every 4th pixel."""
    step = 16
    total = len(a) // step
    differ = sum(1 for i in range(0, len(a) - 3, step) if a[i:i + 3] != b[i:i + 3])
    return differ / max(total, 1)


def main():
    CONFIG.write_text(json.dumps({"allow": [{"program": "notepad.exe", "title_contains": "test.txt"}]}),
                      encoding="utf-8")
    monitor = agent_monitor(CONFIG)
    notepad = next(h for h in Safety(CONFIG).allowed_windows() if win32.class_name(h) == "Notepad")
    print("agent screen:", monitor["adapter"] if monitor else None)
    results = []

    with Guard(None, target_pid=os.getpid()) as guard:
        activity = Activity()
        preview = Preview(CONFIG, activity=activity)
        preview.start()
        time.sleep(1.5)
    results.append(("opens without taking the focus", not guard.tool_violations, guard.summary()))
    hwnd = preview.hwnd
    results.append(("window exists and is visible", bool(hwnd and win32.user32.IsWindowVisible(hwnd)), ""))

    # live picture: move the Notepad test window onto the agent screen
    before, _, _ = capture_pixels(hwnd)
    mover = Mover(STATE)
    with Guard(None, target_pid=os.getpid()) as guard:
        mover.move_to(notepad, monitor)
        time.sleep(1.5)
        after, _, _ = capture_pixels(hwnd)
        mover.move_back(notepad)
        time.sleep(0.5)
    change = changed_fraction(before, after)
    results.append(("picture changes when a window appears on the agent screen",
                    change > 0.05 and not guard.tool_violations, f"{change:.0%} changed; {guard.summary()}"))

    frames = preview.frames
    time.sleep(3.0)
    drawn = preview.frames - frames
    results.append(("agent idle: about 1 picture per second", 2 <= drawn <= 4, f"{drawn} in 3 s"))

    activity.record("test click", monitor["x"] + 10, monitor["y"] + 10)   # as after an action
    time.sleep(0.1)
    frames = preview.frames
    time.sleep(1.0)
    drawn = preview.frames - frames
    results.append(("after an action: about 5 pictures per second", 3 <= drawn <= 7, f"{drawn} in 1 s"))
    activity.latest = None                   # idle again for the CPU measurement below
    time.sleep(1.5)

    cpu_showing = measure(os.getpid(), 10, warmup=1)

    win32.user32.ShowWindow(hwnd, SW_SHOWMINNOACTIVE)
    time.sleep(0.5)
    frames = preview.frames
    cpu_minimized = measure(os.getpid(), 10, warmup=1)
    results.append(("minimized: no pictures drawn", preview.paused and preview.frames == frames,
                    f"{preview.frames - frames} drawn in 11 s"))

    win32.user32.ShowWindow(hwnd, SW_SHOWNOACTIVATE)
    time.sleep(1.0)
    results.append(("restored: drawing again", not preview.paused and preview.frames > frames, ""))

    preview.close()
    time.sleep(0.5)
    results.append(("closes cleanly", not win32.user32.IsWindow(hwnd), ""))
    STATE.unlink(missing_ok=True)

    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    print(f"CPU while showing  : {cpu_showing}")
    print(f"CPU while minimized: {cpu_minimized}")
    return 0 if all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
