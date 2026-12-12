"""input_test.py - spike: does the user's real input reach the invisible desktop?

Runs probe.py on the invisible desktop and, as a control, on the user's own
desktop (with no window there), at the same time, while the user works
normally. The invisible one also tries to take the front.

    .venv\\Scripts\\python.exe spike\\hidden_desktop\\input_test.py [seconds]
"""
import ctypes
import json
import subprocess
import sys
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path[:0] = [str(HERE), str(HERE.parent.parent)]
from desktop import HiddenDesktop, user32  # noqa: E402
from mime import win32  # noqa: E402

SCRATCH = HERE.parent.parent / "scratch"
seconds = sys.argv[1] if len(sys.argv) > 1 else "45"
long_run = ["--no-mouse-hook"] if float(seconds) > 60 else []
fronts, done = [], threading.Event()


def watch_front():
    last = user32.GetForegroundWindow()
    while not done.is_set():
        now = user32.GetForegroundWindow()
        if now != last:
            fronts.append(win32.process_name(win32.thread_and_process(now)[1]) if now else "(none)")
            last = now
        time.sleep(0.002)


def hidden(result):
    desktop = HiddenDesktop("MimeSpikeInput")
    try:
        desktop.start([sys.executable, HERE / "probe.py", seconds, result, "--window", "--grab", *long_run])
        end = time.time() + float(seconds) + 10
        while desktop.running() and time.time() < end:
            time.sleep(0.2)
    finally:
        print("programs left after closing:", desktop.close())


files = {name: SCRATCH / f"probe-{name}.json" for name in ("hidden", "control")}
for file in files.values():
    file.unlink(missing_ok=True)
threading.Thread(target=watch_front, daemon=True).start()
thread = threading.Thread(target=hidden, args=(files["hidden"],))
thread.start()
subprocess.run([sys.executable, str(HERE / "probe.py"), seconds, str(files["control"]), *long_run], creationflags=0x08000000)
thread.join()
done.set()
results = {name: json.loads(file.read_text()) if file.exists() else None for name, file in files.items()}
for key in results["control"]:
    print(f"{key:22} your desktop: {results['control'][key]!s:14} invisible: {results['hidden'] and results['hidden'][key]}")
print("front window changes on your desktop:", len(fronts), "| by a Python program:", sum("python" in f.lower() for f in fronts))
