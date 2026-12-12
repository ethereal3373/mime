"""cage_test.py - spike: can a program on the invisible desktop lock the
user's mouse in a box (ClipCursor)? Safe while you work: the box is the whole
screen area minus one pixel, and a guard frees the mouse at once.

    .venv\\Scripts\\python.exe spike\\hidden_desktop\\cage_test.py
"""
import ctypes
import sys
import threading
import time
from ctypes import wintypes as W
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from desktop import HiddenDesktop, user32  # noqa: E402
from permission import allowed  # noqa: E402

OUT = HERE.parent.parent / "scratch" / "cage.txt"
SCRIPT = OUT.with_name("cage_try.py")
LEFT, TOP, WIDTH, HEIGHT = (user32.GetSystemMetrics(n) for n in (76, 77, 78, 79))
FREE = (LEFT, TOP, LEFT + WIDTH, TOP + HEIGHT)
TRY = f"""import ctypes, sys, time
from ctypes import wintypes as W
user32 = ctypes.WinDLL("user32", use_last_error=True)
worked = user32.ClipCursor(ctypes.byref(W.RECT({LEFT}, {TOP}, {LEFT + WIDTH - 1}, {TOP + HEIGHT})))
error = ctypes.get_last_error()
open(sys.argv[1], "w").write("locked it" if worked else f"refused, error {{error}}")
time.sleep(1)"""
PASS_ON = "import subprocess, sys; subprocess.run(sys.argv[1:], close_fds={})"     # False: hands its handles on


def cage():
    box = W.RECT()
    user32.GetClipCursor(ctypes.byref(box))
    return box.left, box.top, box.right, box.bottom


def attempt(name, before, weaker, badge=True):
    OUT.unlink(missing_ok=True)
    changed, desktop = False, HiddenDesktop("MimeSpikeCage", weaker=weaker, badge=badge)
    try:
        desktop.start([*before, sys.executable, SCRIPT, OUT])
        end = time.time() + 3
        while time.time() < end:
            if cage() != FREE:
                user32.ClipCursor(None)
                changed = True
            time.sleep(0.002)
    finally:
        desktop.close()
    print(f"{name:52} Windows: {OUT.read_text() if OUT.exists() else 'NO ANSWER':18} your mouse: {'LOCKED' if changed else 'free'}")


SCRIPT.write_text(TRY)
if cage() != FREE:
    sys.exit("another program is using the mouse lock right now")
SHARES, DOESNT = ([sys.executable, "-c", PASS_ON.format(close)] for close in (False, True))
CMD = ["cmd.exe", "/d", "/c", "start", "", "/b"]


def all_of(cases):
    for case in cases:
        thread = threading.Thread(target=attempt, args=case)
        thread.start()
        thread.join()


all_of((("no protection", [], False), ("weaker handle", [], True), ("weaker handle, started by cmd", CMD, True),
        ("weaker handle, started by one that shares handles", SHARES, True),
        ("weaker handle, started by one that doesn't", DOESNT, True)))
with allowed():
    all_of((("no badge", [], False, False), ("no badge, started by cmd", CMD, False, False),
            ("no badge, started by one that shares handles", SHARES, False, False),
            ("no badge, started by one that doesn't", DOESNT, False, False),
            ("no badge, two levels down", DOESNT + DOESNT, False, False)))
