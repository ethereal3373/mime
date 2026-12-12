"""disturb_test.py - spike, HANDS OFF (about a minute): can a game on the
invisible desktop lock or move the user's mouse, take the front, or change the
user's screen? Nobody may touch the mouse or keyboard while it runs.

    .venv\\Scripts\\python.exe spike\\hidden_desktop\\disturb_test.py <path to Godot.exe>
"""
import ctypes
import json
import sys
import threading
import time
from ctypes import wintypes as W
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from desktop import HiddenDesktop, colours, picture, user32  # noqa: E402

SCRATCH = HERE.parent.parent / "scratch"


def state():
    """What the user would notice: mouse place, mouse cage, front window, screen size."""
    point, cage = W.POINT(), W.RECT()
    user32.GetCursorPos(ctypes.byref(point))
    user32.GetClipCursor(ctypes.byref(cage))
    return {"mouse place": (point.x, point.y), "mouse cage": (cage.left, cage.top, cage.right, cage.bottom),
            "front window": user32.GetForegroundWindow(), "screen": (user32.GetSystemMetrics(0), user32.GetSystemMetrics(1))}


def watched(name, job, *arguments):
    changes, before, thread = dict.fromkeys(state(), 0), state(), threading.Thread(target=job, args=arguments)
    thread.start()
    while thread.is_alive():
        now = state()
        for key in now:
            changes[key] += now[key] != before[key]
        before = now
        time.sleep(0.002)
    print(f"{name}: changes on your desktop: {changes} -> {'OK' if not any(changes.values()) else 'DISTURBED'}", flush=True)


def rude(protect, weaker=True):
    result = SCRATCH / "disturb.json"
    result.unlink(missing_ok=True)
    desktop = HiddenDesktop("MimeSpikeRude", protect, weaker)
    try:
        desktop.start([sys.executable, HERE / "disturb.py", result])
        end = time.time() + 15
        while desktop.running() and time.time() < end:
            time.sleep(0.1)
        print("   Windows answered:", json.loads(result.read_text()) if result.exists() else "nothing")
    finally:
        desktop.close()


def godot(*words):
    log = SCRATCH / f"godot-disturb-{'-'.join(words)}.txt"
    log.unlink(missing_ok=True)
    desktop = HiddenDesktop("MimeSpikeFull")
    try:
        desktop.start([sys.argv[1], "--path", HERE / "games" / "godot", "--rendering-driver", "vulkan",
                       "--audio-driver", "Dummy", "--log-file", log, "--", *words])
        hwnd = desktop.wait_window("spike game")
        time.sleep(4)
        for step in range(20):                          # mouse look, as messages to the game's window
            user32.PostMessageW(hwnd, 0x200, 0, 150 << 16 | 200 + step * 5)
            time.sleep(0.02)
        time.sleep(2)
        worked, width, height, pixels = picture(hwnd)
        print(f"   picture {width}x{height}, {colours(width, height, pixels)} colours")
    finally:
        desktop.close()
        lines = [line for line in log.read_text(errors="replace").splitlines() if line.startswith("t=")] if log.exists() else []
        print("   game says:", lines[-1] if lines else "nothing")


START = state()["screen"]
try:
    watched("nothing running", time.sleep, 3)
    if "--only-fullscreen" not in sys.argv:
        watched("rude program, no mouse protection", rude, True, False)
        watched("rude program, protected", rude, True)
        watched("rude program, protected, plain job", rude, False)
        watched("Godot locking the mouse", godot, "capture")
    watched("Godot fullscreen", godot, "fullscreen")
    watched("Godot fullscreen + locked mouse", godot, "capture", "fullscreen")
finally:
    user32.ClipCursor(None)                             # put everything back, whatever happened
    if user32.GetSystemMetrics(0) != START[0]:
        user32.ChangeDisplaySettingsW(None, 0)
    print("finished: you can use your PC again")
