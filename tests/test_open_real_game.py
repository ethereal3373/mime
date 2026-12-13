"""
test_open_real_game.py - "Open on my screen" with real windows: a Tkinter
window and a Godot game (if installed) run hidden, then the preview's button
opens a copy that the user can really see and use.

HANDS OFF while it runs (about 20 seconds): windows open on your main screen
and come to the front, as they should. The test closes them again.
Run:  .venv\\Scripts\\python.exe -m tests.test_open_real_game
"""

import shutil
import sys
import time

from mime import win32
from mime.actions import capture_pixels
from mime.check import server_running
from mime.preview import BAR_HEIGHT, BUTTON_WIDTH
from tests import test_programs as base
from tests import test_rust_server as rust
from tests.test_play_games import godot
from tests.test_programs import PROJECT, PYTHON
from tests.test_server_preview import client_size
from tests.test_watch import BLUE, OPEN_WIDTH, click_at, press_preview_key, previews

TITLE = "Mime test game"
TK = f"""import sys, tkinter
root = tkinter.Tk(); root.title("{TITLE}"); root.geometry("500x300+300+300"); root.configure(bg="#0000ff")
root.after(60000, root.destroy); root.mainloop()
"""
FILES = {
    "game.py": TK,
    "project.godot": f'config_version=5\n[application]\nconfig/name="{TITLE}"\nrun/main_scene="res://main.tscn"\n'
                     '[display]\nwindow/size/viewport_width=500\nwindow/size/viewport_height=300\n',
    "main.tscn": '[gd_scene load_steps=2 format=3]\n[ext_resource type="Script" path="res://main.gd" id="1"]\n'
                 '[node name="Main" type="Node2D"]\nscript = ExtResource("1")\n',
    "main.gd": "extends Node2D\nfunc _ready():\n\tRenderingServer.set_default_clear_color(Color(0, 0, 1))\n"
               "\tget_tree().create_timer(60).timeout.connect(get_tree().quit)\n",
}


def games():
    """The test's windows on the user's own desktop."""
    return [h for h in win32.top_level_windows() if win32.user32.IsWindowVisible(h) and win32.window_text(h).startswith(TITLE)]


def main():
    if not rust.RUST_EXE.exists():
        print("OK   skipped: rust/target/release/mime.exe is not built (cargo build --release in rust/)")
        return 0
    if server_running():
        print("FAIL another Mime server is running (e.g. Claude Code's own): stop it first")
        return 1
    if not rust.build_for_tests():
        print("FAIL the tests' own build of mime.exe can't be made")
        return 1
    results = []

    def check(name, ok, detail=""):
        results.append(bool(ok))
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {str(detail)[:600]}"), flush=True)

    shutil.rmtree(PROJECT, ignore_errors=True)
    PROJECT.mkdir(parents=True)
    for name, text in FILES.items():
        (PROJECT / name).write_text(text, encoding="utf-8")
    engine = godot()
    base.config(project_programs=[PYTHON] + ([engine] if engine else []))
    front_before = win32.user32.GetForegroundWindow()
    mime = rust.Running("Rust for tests")                 # its buttons accept click messages
    try:
        press_preview_key(mime)
        preview = previews(mime)[0]
        for what, program, arguments in (("a Tkinter window", PYTHON, ["game.py"]),
                                         ("a Godot game", engine, ["--path", ".", "--rendering-driver", "vulkan", "--audio-driver", "Dummy"])):
            if not program:
                print("OK   skipped: Godot is not installed")
                continue
            error, text, data = mime.call("start_program", program=program, folder=str(PROJECT), arguments=arguments)
            time.sleep(2)
            check(f"{what}: runs hidden, nothing on the user's desktop", not error and data["windows"] and games() == [], text)
            width, height = client_size(preview)
            click_at(preview, width - 6 - BUTTON_WIDTH - 6 - OPEN_WIDTH // 2, height - BAR_HEIGHT // 2)
            rust.wait_until(games, 15)
            time.sleep(2)
            shown = games()
            check("  ...'Open on my screen' opens one real window there", len(shown) == 1, shown)
            if not shown:
                continue
            pixels, width, height = capture_pixels(shown[0])
            middle = (height // 2 * width + width // 2) * 4
            check("  ...that shows the game", tuple(pixels[middle + 2 - i] for i in range(3)) == BLUE, tuple(pixels[middle:middle + 3]))
            left, top, right, bottom = win32.window_rect(shown[0])
            monitor = win32.user32.MonitorFromWindow(shown[0], 0)
            check("  ...on one of the screens, not minimized", monitor and right - left > 300 and bottom - top > 200 and left > -30000,
                  (left, top, right, bottom))
            check("  ...in front, ready to play", win32.thread_and_process(win32.user32.GetForegroundWindow())[1]
                  == win32.thread_and_process(shown[0])[1], win32.process_name(win32.thread_and_process(win32.user32.GetForegroundWindow())[1]))
            listed = mime.call("list_programs")[2]["programs"][-1]
            check("  ...the hidden one goes on", listed["status"] == "running" and len(listed["windows"]) == 1, listed)
            error, text, _ = mime.call("screenshot_window", window_id=int(shown[0]))
            check("  ...and Claude can't see the user's copy", error and "not allowed" in text.lower(), text)
            mime.call("stop_program", program_id=listed["program_id"])
            check("  ...which stays open when the hidden one is stopped", games() == shown, games())
            win32.post_message(shown[0], 0x0010, 0, 0)                      # WM_CLOSE, as the X button does
            rust.wait_until(lambda: not games(), 10)
            check("  ...and closes like any window", games() == [], games())
        mime.end()
    finally:
        if mime.process.poll() is None:
            mime.process.kill()
        for window in games():
            win32.post_message(window, 0x0010, 0, 0)
        win32.user32.SetForegroundWindow(front_before)                      # back to what was in front (if Windows allows it)
        time.sleep(1)
    shutil.rmtree(PROJECT, ignore_errors=True)
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
