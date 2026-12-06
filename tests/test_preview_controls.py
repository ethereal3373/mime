"""
test_preview_controls.py - Stage 4, step 2: the agent's cursor and the STOP
button in the preview.

  1. the agent clicks in the Notepad test window on the agent screen ->
     a yellow ring appears in the preview at exactly that spot,
     and is gone a few seconds later
  2. a click on the picture (not the button) does NOT stop anything
  3. a click on the red STOP button stops everything, puts the moved window
     back, and the button turns grey - and our program never comes to the front

The clicks on the preview are window messages to OUR OWN window (no real
mouse). Pixels are compared in memory only.

Run:  .venv\\Scripts\\python.exe -m tests.test_preview_controls
"""

import ctypes
import json
import os
import sys
import time
from ctypes import wintypes
from pathlib import Path

from second_screen import win32
from second_screen.actions import Actions, Activity, capture_pixels
from second_screen.guard import Guard
from second_screen.monitors import Mover, restore_all
from second_screen.preview import Preview, WM_LBUTTONDOWN
from second_screen.safety import Safety

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "tools"))
from measure_idle import measure  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-config.json"
STATE = ROOT / "scratch" / "moved-test.json"
win32.user32.ClientToScreen.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.POINT)]


class Picture:
    """The preview window's pixels, addressed in CLIENT coordinates."""

    def __init__(self, hwnd):
        self.pixels, self.width, _ = capture_pixels(hwnd)
        origin = wintypes.POINT(0, 0)
        win32.user32.ClientToScreen(hwnd, ctypes.byref(origin))
        left, top, _, _ = win32.window_rect(hwnd)
        self.dx, self.dy = origin.x - left, origin.y - top

    def bgr(self, x, y):
        i = ((y + self.dy) * self.width + (x + self.dx)) * 4
        return tuple(self.pixels[i:i + 3])

    def yellow_near(self, x, y, radius=16):
        def yellow(b, g, r):
            return r > 220 and 180 < g < 240 and b < 60
        return sum(1 for yy in range(y - radius, y + radius) for xx in range(x - radius, x + radius)
                   if yellow(*self.bgr(xx, yy)))


def expected_spot(preview, sx, sy):
    """Where screen point (sx, sy) on the agent screen appears in the preview."""
    client = wintypes.RECT()
    win32.user32.GetClientRect(preview.hwnd, ctypes.byref(client))
    m = preview.monitor
    height = client.bottom - 40
    scale = min(client.right / m["width"], height / m["height"])
    x0 = (client.right - int(m["width"] * scale)) // 2
    y0 = (height - int(m["height"] * scale)) // 2
    return x0 + int((sx - m["x"]) * scale), y0 + int((sy - m["y"]) * scale)


def click_preview(preview, x, y):
    win32.post_message(preview.hwnd, WM_LBUTTONDOWN, 1, win32.make_lparam(x, y))
    time.sleep(0.5)


def main():
    CONFIG.write_text(json.dumps({"allow": [{"program": "notepad.exe", "title_contains": "test.txt"}]}),
                      encoding="utf-8")
    safety = Safety(CONFIG)
    safety.on_stop.append(lambda: restore_all(STATE))
    activity = Activity()
    actions = Actions(safety, Mover(STATE), activity)
    notepad = next(h for h in safety.allowed_windows() if win32.class_name(h) == "Notepad")
    original = win32.window_rect(notepad)
    results = []

    preview = Preview(CONFIG, safety=safety, activity=activity)
    preview.start()
    try:
        actions.move_to_agent_screen(notepad)
        time.sleep(0.8)
        left, top, right, bottom = win32.window_rect(notepad)
        cx, cy = (right - left) // 2, (bottom - top) // 2
        spot = expected_spot(preview, left + cx, top + cy)
        before = Picture(preview.hwnd).yellow_near(*spot)

        actions.click(notepad, cx, cy)
        time.sleep(0.6)
        during = Picture(preview.hwnd).yellow_near(*spot)
        point = preview.agent_point()
        results.append(("yellow ring appears where the agent clicked", before < 5 and during > 20,
                        f"yellow pixels there: before {before}, after the click {during}"))
        results.append(("status knows the last action", point is not None and point[0] == "left click",
                        point[0] if point else "none"))

        cpu_showing = measure(os.getpid(), 10, warmup=0)
        after = Picture(preview.hwnd).yellow_near(*spot)
        results.append(("ring gone after a few seconds", after < 5, f"{after} yellow pixels"))

        left_b, top_b, right_b, bottom_b = preview.button
        red = Picture(preview.hwnd).bgr((left_b + right_b) // 2 - 80, (top_b + bottom_b) // 2)
        results.append(("STOP button is red", red == (0x30, 0x30, 0xD0), f"{red}"))

        with Guard(None, target_pid=os.getpid()) as guard:
            click_preview(preview, 50, 50)                   # on the picture, not the button
            not_stopped = not safety.stopped.is_set()
            click_preview(preview, (left_b + right_b) // 2, (top_b + bottom_b) // 2)
        results.append(("a click on the picture does not stop", not_stopped, ""))
        results.append(("STOP button stops everything", safety.stopped.is_set(), ""))
        results.append(("STOP puts the moved window back", win32.window_rect(notepad) == original, ""))
        grey = Picture(preview.hwnd).bgr((left_b + right_b) // 2 - 80, (top_b + bottom_b) // 2)
        results.append(("button turns grey", grey == (0x50, 0x50, 0x50), f"{grey}"))
        results.append(("our program never came to the front", not guard.tool_violations, guard.summary()))
    finally:
        restore_all(STATE)
        preview.close()
        STATE.unlink(missing_ok=True)

    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    print(f"CPU while showing (with cursor): {cpu_showing}")
    return 0 if all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
