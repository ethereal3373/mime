"""godot_test.py - spike: a 3D Godot game on the invisible desktop.

For each way of drawing: can the window be photographed, and do a held key and
a click arrive? "colours" is taken over 10 pictures; 1 means blank.

    .venv\\Scripts\\python.exe spike\\hidden_desktop\\godot_test.py <path to Godot.exe> [--no-badge]
"""
import contextlib
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from desktop import HiddenDesktop, colours, picture, save_png, user32  # noqa: E402
from permission import allowed  # noqa: E402

BADGE = "--no-badge" not in sys.argv        # --no-badge: the strongest protection, see permission.py
SCRATCH = HERE.parent.parent / "scratch"


def play(driver):
    log = SCRATCH / f"godot-{driver}.txt"
    log.unlink(missing_ok=True)
    desktop = HiddenDesktop("MimeSpikeGodot", weaker=BADGE, badge=BADGE)
    try:
        desktop.start([sys.argv[1], "--path", HERE / "games" / "godot", "--rendering-driver", driver,
                       "--audio-driver", "Dummy", "--log-file", log])
        hwnd = desktop.wait_window("spike game")
        if not hwnd:
            print(driver, "no window")
            return
        time.sleep(3)
        user32.PostMessageW(hwnd, 0x100, 0x44, 0x00200001)
        time.sleep(1.5)
        user32.PostMessageW(hwnd, 0x101, 0x44, 0xC0200001)
        for message, buttons in ((0x200, 0), (0x201, 1), (0x202, 0)):
            user32.PostMessageW(hwnd, message, buttons, 150 << 16 | 300)
        most = 0
        for _ in range(10):
            _, width, height, pixels = picture(hwnd)
            most = max(most, colours(width, height, pixels))
            time.sleep(0.2)
        save_png(SCRATCH / f"hidden-godot-{driver}.png", width, height, pixels)
        print(f"{driver}: most colours in a picture: {most}")
    finally:
        left = desktop.close()
        lines = [line for line in log.read_text(errors="replace").splitlines() if line.startswith("t=")] if log.exists() else []
        print("   game says:", lines[-1] if lines else "nothing", "| left after closing:", left)


with contextlib.nullcontext() if BADGE else allowed():
    for name in ("vulkan", "d3d12", "opengl3", "opengl3_angle"):
        thread = threading.Thread(target=play, args=(name,))
        thread.start()
        thread.join()
