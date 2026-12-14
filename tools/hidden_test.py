"""
hidden_test.py - run tests without seeing or hearing anything of them: on an
invisible Windows desktop, with every window they open (Mime's preview and
settings too). You can work normally meanwhile.

    .venv\\Scripts\\python.exe tools\\hidden_test.py test_watch test_settings_window

Not for tests that need your own screen: those that move windows between
monitors, or use Notepad, Word or Excel windows you opened for them. A test that
looks at YOUR front window or mouse sees only the invisible desktop here, so this
doesn't replace a run on the real screen before a release.
Two checks of test_play always fail here: Windows gives fake input from other
programs only to the real screen.
What a test prints is in scratch/hidden-<test>.txt (stays on this PC).
"""

import sys
import threading
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "spike" / "hidden_desktop"))
from desktop import HiddenDesktop  # noqa: E402

LONGEST = 280           # seconds a test may take; then everything it started is ended
results = {}
options = [word for word in sys.argv[1:] if word.startswith("--")]     # for the tests, e.g. --picture


def run(test):
    output, done = ROOT / "scratch" / f"hidden-{test}.txt", ROOT / "scratch" / f"hidden-{test}.done"
    done.unlink(missing_ok=True)
    # (a program of its own writes the files: this one can't hand its output over)
    code = (f"import pathlib, subprocess, sys; f = open(r'{output}', 'w', encoding='utf-8'); "
            f"r = subprocess.run([sys.executable, '-X', 'utf8', '-m', 'tests.{test}', *{options}], stdout=f, stderr=f, stdin=subprocess.DEVNULL); "
            f"f.close(); pathlib.Path(r'{done}').write_text(str(r.returncode))")
    desktop = HiddenDesktop("MimeTests", protect=False, weaker=False)
    try:
        desktop.start([sys.executable, "-c", code], ROOT)
        end = time.time() + LONGEST
        while time.time() < end and not done.exists():
            time.sleep(0.2)
        time.sleep(0.2)
        results[test] = int(done.read_text()) if done.exists() else None
    finally:
        desktop.close()
        done.unlink(missing_ok=True)
    lines = output.read_text(encoding="utf-8", errors="replace").splitlines()
    good, bad = (sum(line.startswith(word) for line in lines) for word in ("OK ", "FAIL "))
    print(f"{ {0: 'PASS', None: 'TOO LONG'}.get(results[test], 'FAIL') } {test}  ({good} OK, {bad} FAIL)", flush=True)
    if results[test] != 0:
        print("\n".join(line[:700] for line in lines if not line.startswith("OK ")))


if __name__ == "__main__":
    for name in [word for word in sys.argv[1:] if not word.startswith("--")]:
        thread = threading.Thread(target=run, args=(name,))     # a thread of its own goes to the invisible desktop
        thread.start()
        thread.join()
    sys.exit(0 if results and all(code == 0 for code in results.values()) else 1)
