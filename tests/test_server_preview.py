"""
test_server_preview.py - Stage 4, step 3: the preview inside the real server.

Part A, over MCP like Claude Code (config "preview": "when_used"):
  1. no preview window when the server starts
  2. move_to_agent_screen -> the preview opens, without taking the focus
  3. an agent click -> the yellow ring in the preview at that spot
  4. STOP in the preview -> the server refuses the next action, and the window
     is back where it was
  5. the server ends -> the preview is gone
  (the guard watches the SERVER's program the whole time)

Part B, in this process: Ctrl+Alt+F10 shows and hides the preview (the
hotkey is simulated as a message to the hotkey thread, no keys pressed).

Run:  .venv\\Scripts\\python.exe -m tests.test_server_preview
"""

import ctypes
import json
import os
import subprocess
import sys
import time
from ctypes import wintypes
from pathlib import Path

from second_screen import win32
from second_screen.actions import capture_pixels
from second_screen.guard import Guard
from second_screen.monitors import agent_monitor, restore_all
from second_screen.preview import PreviewControl, WM_LBUTTONDOWN, BAR_HEIGHT, BUTTON_WIDTH
from second_screen.safety import Safety, HotkeyThread, HOTKEY_PREVIEW

sys.path.insert(0, str(Path(__file__).resolve().parent.parent / "tools"))
from measure_idle import real_python_pid  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-config.json"
win32.user32.ClientToScreen.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.POINT)]


def preview_windows(pid):
    """Top-level preview windows that belong to process pid."""
    return [h for h in win32.top_level_windows()
            if win32.class_name(h) == "SecondScreenPreview" and win32.thread_and_process(h)[1] == pid]


def client_size(hwnd):
    rect = wintypes.RECT()
    win32.user32.GetClientRect(hwnd, ctypes.byref(rect))
    return rect.right, rect.bottom


def yellow_near(hwnd, x, y, radius=16):
    pixels, width, _ = capture_pixels(hwnd)
    origin = wintypes.POINT(0, 0)
    win32.user32.ClientToScreen(hwnd, ctypes.byref(origin))
    left, top, _, _ = win32.window_rect(hwnd)
    dx, dy = origin.x - left, origin.y - top
    count = 0
    for yy in range(y - radius, y + radius):
        for xx in range(x - radius, x + radius):
            i = ((yy + dy) * width + (xx + dx)) * 4
            b, g, r = pixels[i], pixels[i + 1], pixels[i + 2]
            count += r > 220 and 180 < g < 240 and b < 60
    return count


def spot_in_preview(hwnd, monitor, sx, sy):
    width, height = client_size(hwnd)
    height -= BAR_HEIGHT
    scale = min(width / monitor["width"], height / monitor["height"])
    x0 = (width - int(monitor["width"] * scale)) // 2
    y0 = (height - int(monitor["height"] * scale)) // 2
    return x0 + int((sx - monitor["x"]) * scale), y0 + int((sy - monitor["y"]) * scale)


class Server:
    """The MCP server as a separate process, spoken to with plain JSON-RPC lines."""

    def __init__(self):
        self.process = subprocess.Popen(
            [sys.executable, "-m", "second_screen.server"], cwd=ROOT,
            stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
            env={**os.environ, "SECOND_SCREEN_CONFIG": str(CONFIG)}, text=True, encoding="utf-8")
        self.next_id = 0
        self.request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                    "clientInfo": {"name": "test", "version": "0"}})
        self.send({"jsonrpc": "2.0", "method": "notifications/initialized"})
        self.pid = real_python_pid(self.process.pid)

    def send(self, message):
        self.process.stdin.write(json.dumps(message) + "\n")
        self.process.stdin.flush()

    def request(self, method, params):
        self.next_id += 1
        self.send({"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params})
        return json.loads(self.process.stdout.readline())

    def call(self, tool, **arguments):
        result = self.request("tools/call", {"name": tool, "arguments": arguments})["result"]
        text = " ".join(part.get("text", "") for part in result["content"])
        return result.get("isError", False), text

    def end(self):
        self.process.stdin.close()
        self.process.wait(15)


def part_a(results):
    rule = {"program": "notepad.exe", "title_contains": "test.txt"}
    CONFIG.write_text(json.dumps({"allow": [rule], "preview": "when_used"}), encoding="utf-8")
    monitor = agent_monitor(CONFIG)
    notepad = next(h for h in Safety(CONFIG).allowed_windows() if win32.class_name(h) == "Notepad")
    if win32.user32.IsIconic(notepad):
        raise SystemExit("The Notepad test window is minimized - please restore it, then run again.")
    original = win32.window_rect(notepad)

    server = Server()
    try:
        with Guard(None, target_pid=server.pid) as guard:
            results.append(("no preview when the server starts", preview_windows(server.pid) == [], ""))

            error, text = server.call("move_to_agent_screen", window_id=int(notepad))
            time.sleep(1.0)
            found = preview_windows(server.pid)
            results.append(("move_to_agent_screen opens the preview", not error and len(found) == 1,
                            text[:70]))
            if not found:
                return
            hwnd = found[0]

            left, top, right, bottom = win32.window_rect(notepad)
            cx, cy = (right - left) // 2, (bottom - top) // 2
            error, text = server.call("click", window_id=int(notepad), x=cx, y=cy)
            time.sleep(0.6)
            spot = spot_in_preview(hwnd, monitor, left + cx, top + cy)
            yellow = yellow_near(hwnd, *spot)
            results.append(("the agent's click shows as a yellow ring", not error and yellow > 20,
                            f"{yellow} yellow pixels"))

            width, height = client_size(hwnd)
            button = (width - 6 - BUTTON_WIDTH // 2, height - BAR_HEIGHT // 2)
            win32.post_message(hwnd, WM_LBUTTONDOWN, 1, win32.make_lparam(*button))
            time.sleep(0.8)
            error, text = server.call("click", window_id=int(notepad), x=cx, y=cy)
            results.append(("after STOP in the preview the server refuses", error and "STOPPED" in text,
                            text[:80]))
            results.append(("after STOP the window is back", win32.window_rect(notepad) == original, ""))
        results.append(("the server never came to the front", not guard.tool_violations,
                        guard.summary()))
    finally:
        pid = server.pid
        server.end()
        restore_all()
    time.sleep(0.5)
    results.append(("preview gone when the server ends", preview_windows(pid) == [], ""))


def part_b(results):
    CONFIG.write_text(json.dumps({"allow": []}), encoding="utf-8")
    safety = Safety(CONFIG)
    control = PreviewControl(config_path=CONFIG, safety=safety)
    hotkeys = HotkeyThread(safety, on_preview=control.toggle)
    hotkeys.start()
    hotkeys.ready.wait(2)
    results.append(("Ctrl+Alt+F10 registered", "Ctrl+Alt+F10" in safety.hotkey_status, safety.hotkey_status))
    win32.user32.PostThreadMessageW(hotkeys.thread_id, win32.WM_HOTKEY, HOTKEY_PREVIEW, 0)
    time.sleep(1.0)
    shown = control.is_open
    win32.user32.PostThreadMessageW(hotkeys.thread_id, win32.WM_HOTKEY, HOTKEY_PREVIEW, 0)
    time.sleep(1.0)
    results.append(("hotkey shows the preview, and hides it again", shown and not control.is_open, ""))
    hotkeys.stop_listening()


def main():
    results = []
    part_a(results)
    part_b(results)
    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    return 0 if results and all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
