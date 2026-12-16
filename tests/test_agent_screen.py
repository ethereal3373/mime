"""
test_agent_screen.py - moving a window to Claude's own screen and back, and the
preview of that screen.

  1. there and back to exactly the same place, also maximized;
  2. the window always comes back: when Mime ends, on the stop key, when Mime is
     killed (its watchdog does it) and at the next start after a crash;
  3. the preview: opens with the first move, never takes the focus, shows a yellow
     ring where Claude acted, Ctrl+Alt+F10 (as a message, no key is pressed), STOP.

It uses the virtual screen if there is one, else the second real one. On an
invisible desktop (tools/hidden_test.py) nothing of it can be seen there either.
With a single screen it can't run, and says so.

Run:  .venv\\Scripts\\python.exe tools\\hidden_test.py test_agent_screen
"""

import ctypes
import json
import os
import subprocess
import time
from pathlib import Path

from tests.support import checks, server, win32
from tests.support.guard import Guard
from tests.support.monitors import agent_monitor, list_monitors, monitor_of
from tests.support.picture import capture_pixels

STATE_FILE = Path(os.environ["LOCALAPPDATA"]) / "mime" / "moved-windows.json"


def there_and_back(check, screen):
    process, window = server.open_test_window()
    on_screen = lambda: monitor_of(win32.window_rect(window))["device"] == screen["device"]
    try:
        original = win32.window_rect(window)
        with Guard(window) as outside:
            mime = server.Running()
            try:
                call = lambda tool, **arguments: server.without_user_notes(mime.call(tool, window_id=int(window), **arguments))[1]
                check("move_back, never moved: says so", call("move_back").startswith("This window was not moved by Mime."))
                said = call("move_to_agent_screen")
                check("move_to_agent_screen: it is there", said.startswith(f"Moved to {screen['device']}.") and "guard: PASS" in said and on_screen(), said)
                check("  ...once more: already there", call("move_to_agent_screen").startswith("The window is already on that screen."))
                check("  ...typing and a picture work there", "guard: PASS" in call("type_text", text="there") and isinstance(mime.picture(int(window)), bytes))
                said = call("move_back")
                check("move_back: exactly where it was", said.startswith("Moved back to where it was.") and win32.window_rect(window) == original, said)
                win32.user32.ShowWindow(window, 3)                # SW_MAXIMIZE
                time.sleep(0.5)
                maximized = win32.window_rect(window)
                said = call("move_to_agent_screen")
                check("a maximized window goes there, still maximized", on_screen() and win32.user32.IsZoomed(window) and "guard: PASS" in said, said)
                call("move_back")
                check("  ...and back, still maximized", win32.window_rect(window) == maximized and win32.user32.IsZoomed(window), win32.window_rect(window))
                win32.user32.ShowWindow(window, 4)                # SW_SHOWNOACTIVATE
                time.sleep(0.5)
                win32.user32.ShowWindow(window, 7)                # SW_SHOWMINNOACTIVE
                time.sleep(0.5)
                check("a minimized window isn't moved, and why", "The window is minimized" in call("move_to_agent_screen"))
                win32.user32.ShowWindow(window, 4)
                time.sleep(0.5)
                call("move_to_agent_screen")
            finally:
                mime.end()
            check("Mime ends: the window comes back", server.wait_until(lambda: win32.window_rect(window) == original, 5), win32.window_rect(window))
        check("seen from outside: no fake input", not outside.watcher.injected_mouse and not outside.watcher.injected_keys, outside.summary())
    finally:
        process.kill()


def always_back(check, screen):
    process, window = server.open_test_window()
    back = lambda: server.wait_until(lambda: win32.window_rect(window) == original, 5)
    try:
        original = win32.window_rect(window)
        mime = server.Running()
        mime.call("move_to_agent_screen", window_id=int(window))
        away = win32.window_rect(window) != original
        mime.press_stop_key()
        check("the stop key: the window comes back", away and back())
        mime.end()

        mime = server.Running()
        mime.call("move_to_agent_screen", window_id=int(window))
        server.freeze(process.pid)
        mime.press_stop_key()
        began = time.time()
        note = mime.call("list_windows")[2]["note"]
        check("the stop key while the program is stuck: Mime doesn't wait for it", note.startswith("STOPPED") and time.time() - began < 10, time.time() - began)
        server.freeze(process.pid, False)
        check("  ...and the window comes back as soon as it reacts again", back(), win32.window_rect(window))
        mime.end()

        mime = server.Running()
        mime.call("move_to_agent_screen", window_id=int(window))
        away = win32.window_rect(window) != original
        subprocess.run(["taskkill", "/F", "/PID", str(mime.process.pid)], capture_output=True)
        check("Mime is killed: its watchdog brings the window back", away and back())
        check("  ...and then ends too", server.wait_until(lambda: server.mime_exe_processes() == 0, 5), server.mime_exe_processes())

        gone = subprocess.Popen(["cmd", "/c", "exit"])            # as after a power cut: moved, listed, nobody left to bring it back
        gone.wait()
        x, y = screen["work"][0] + 50, screen["work"][1] + 50
        win32.user32.SetWindowPos(window, None, x, y, 0, 0, 0x0001 | 0x0004 | 0x0010)              # NOSIZE | NOZORDER | NOACTIVATE
        STATE_FILE.write_text(json.dumps({"owner_pid": gone.pid, "windows": [
            {"hwnd": int(window), "pid": process.pid, "rect": list(original)}]}), encoding="utf-8")
        mime = server.Running()
        mime.call("list_windows")
        mime.end()
        check("after a crash of everything: the next start brings it back", back(), win32.window_rect(window))
    finally:
        process.kill()


def preview(check, screen, config):
    def previews():
        return [h for h in win32.top_level_windows() if win32.class_name(h) == "MimePreview" and win32.thread_and_process(h)[1] == mime.process.pid]

    def preview_key():
        for thread in server.threads_of([mime.process.pid]):
            win32.user32.PostThreadMessageW(thread, win32.WM_HOTKEY, 3, 0)
        time.sleep(1)

    def strip(hwnd):
        pixels, width, height = capture_pixels(hwnd)
        return pixels[(height - 40) * width * 4:]

    process, window = server.open_test_window()
    original, front = win32.window_rect(window), win32.user32.GetForegroundWindow()
    server.write_config({**config, "preview": "when_used"})
    mime = server.Running()
    try:
        with Guard(None, target_pid=mime.process.pid) as guard:
            mime.call("list_windows")
            check("the preview: not there at the start", previews() == [])
            mime.call("move_to_agent_screen", window_id=int(window))
            time.sleep(1)
            check("  ...opens with the first move", len(previews()) == 1)
            hwnd = previews()[0]
            left, top, right, bottom = win32.window_rect(window)
            x, y = (right - left) // 2, (bottom - top) // 2
            mime.call("click", window_id=int(window), x=x, y=y)
            time.sleep(0.6)
            seen = server.yellow_near(hwnd, *server.spot_in_rust_preview(hwnd, screen, left + x, top + y))
            check("  ...a yellow ring where Claude clicked", seen > 20, seen)
            running = strip(hwnd)
            preview_key()
            hidden = previews() == []
            preview_key()
            check("  ...Ctrl+Alt+F10 hides it and shows it again", hidden and len(previews()) == 1)
            hwnd = previews()[0]
            win32.post_message(hwnd, win32.WM_LBUTTONDOWN, 1, win32.make_lparam(*server.client_size(hwnd)))      # a click beside every button
            time.sleep(0.3)
            check("  ...a click beside the buttons stops nothing", not mime.call("list_windows")[2]["note"].startswith("STOPPED"))
            win32.post_message(hwnd, win32.WM_LBUTTONDOWN, 1, win32.make_lparam(*server.preview_button(hwnd, "Stop")))
            time.sleep(0.8)
            error, said, _ = mime.call("click", window_id=int(window), x=x, y=y)
            check("  ...STOP: the next action is refused", error and said.startswith("STOPPED"), said)
            check("  ...the window comes back", server.wait_until(lambda: win32.window_rect(window) == original, 3))
            check("  ...and the strip shows it", strip(hwnd) != running)
        check("  ...it never took the focus, no fake input", not guard.tool_violations and win32.user32.GetForegroundWindow() == front, guard.summary())
    finally:
        mime.end()
    time.sleep(0.5)
    check("  ...gone when Mime ends", previews() == [])
    for mode, wanted in (("at_start", (1, 1)), ("hotkey_only", (0, 0))):
        server.write_config({**config, "preview": mode})
        mime = server.Running()
        try:
            mime.call("list_windows")
            time.sleep(1)
            at_start = len(previews())
            mime.call("move_to_agent_screen", window_id=int(window))
            time.sleep(1)
            check(f"preview {mode!r}: {wanted[0]} at the start, {wanted[1]} after a move", (at_start, len(previews())) == wanted, at_start)
        finally:
            mime.end()
    process.kill()


def test(check):
    screens = list_monitors()
    screen = agent_monitor() or next((one for one in screens if not one["primary"]), None)
    if not screen:
        check("skipped: this PC has only one screen", True)
        return
    ctypes.windll.user32.IsZoomed.argtypes = [ctypes.c_void_p]
    config = {"allow": [{"program": "test_window.exe"}], "agent_monitor": screen["device"], "preview": "hotkey_only"}
    server.write_config(config)
    there_and_back(check, screen)
    always_back(check, screen)
    preview(check, screen, config)


if __name__ == "__main__":
    checks.run(test)
