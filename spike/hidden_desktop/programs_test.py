"""programs_test.py - spike: do different kinds of programs run, draw and
react on the invisible desktop? Everything is closed at the end.

    .venv\\Scripts\\python.exe spike\\hidden_desktop\\programs_test.py [--no-badge]
"""
import contextlib
import ctypes
import subprocess
import sys
import tempfile
import threading
import time
from pathlib import Path

HERE = Path(__file__).resolve().parent
sys.path.insert(0, str(HERE))
from desktop import HiddenDesktop, colours, kernel32, picture, save_png, user32  # noqa: E402
from permission import allowed  # noqa: E402

BADGE = "--no-badge" not in sys.argv        # --no-badge: the strongest protection, see permission.py
GAMES, SCRATCH = HERE / "games", HERE.parent.parent / "scratch"
CSC = r"C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
BROWSER = next((p for p in (r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                            r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
                            r"C:\Program Files\Microsoft\Edge\Application\msedge.exe") if Path(p).exists()), None)


def key(hwnd, code, scan, extended=0, hold=0.5):
    user32.PostMessageW(hwnd, 0x100, code, scan << 16 | extended << 24 | 1)
    time.sleep(hold)
    user32.PostMessageW(hwnd, 0x101, code, 0xC0000001 | scan << 16 | extended << 24)


def click(hwnd, x, y):
    """Tkinter also asks Windows "is the button down?", so for a moment the
    game's OWN key table says yes (Mime does the same for Ctrl shortcuts)."""
    place, table = y << 16 | x, (ctypes.c_ubyte * 256)()
    mine, theirs = kernel32.GetCurrentThreadId(), user32.GetWindowThreadProcessId(hwnd, None)
    user32.AttachThreadInput(mine, theirs, True)
    user32.GetKeyboardState(table)
    table[1] = 0x80
    user32.SetKeyboardState(table)
    user32.PostMessageW(hwnd, 0x200, 0, place)
    user32.PostMessageW(hwnd, 0x201, 1, place)
    time.sleep(0.2)
    table[1] = 0
    user32.SetKeyboardState(table)
    user32.PostMessageW(hwnd, 0x202, 0, place)
    user32.AttachThreadInput(mine, theirs, False)


def title(hwnd, desktop):
    return next((w[3] for w in desktop.windows() if w[0] == hwnd), "(gone)")


def try_program(desktop, name, command, text, code, scan, extended=0, child=None):
    started = time.time()
    desktop.start(command, GAMES)
    hwnd = desktop.wait_window(text)
    if not hwnd:
        print(f"{name}: NO WINDOW; there: {[w[2:] for w in desktop.windows()]}")
        return
    print(f"{name}: window after {time.time() - started:.1f} s")
    time.sleep(3)
    target = hwnd
    if child:
        inner = user32.FindWindowExW(ctypes_hwnd(hwnd), None, child, None)
        while inner:                                    # the innermost one, where a real click would land
            target, inner = inner, user32.FindWindowExW(ctypes_hwnd(inner), None, child, None)
    key(target, code, scan, extended)
    click(target, 250, 150)
    time.sleep(1)
    worked, width, height, pixels = picture(hwnd)
    save_png(SCRATCH / f"hidden-{name}.png", width, height, pixels)
    print(f"   title: {title(hwnd, desktop)}\n   picture: {worked}, {width}x{height}, {colours(width, height, pixels)} colours")


def ctypes_hwnd(hwnd):
    user32.FindWindowExW.restype = ctypes.wintypes.HWND
    return ctypes.wintypes.HWND(hwnd)


def main():
    exe = SCRATCH / "PollGame.exe"
    subprocess.run([CSC, "/nologo", "/target:winexe", f"/out:{exe}", str(GAMES / "PollGame.cs")], check=True, creationflags=0x08000000)
    desktop = HiddenDesktop("MimeSpikePrograms", weaker=BADGE, badge=BADGE)
    try:
        # through cmd's "start": a program started by a program started by a program
        try_program(desktop, "tk", [sys.executable, GAMES / "tk_game.py"], "Spike Tk game", 0x27, 0x4D, 1, child="TkChild")
        try_program(desktop, "tk-popup", ["cmd.exe", "/d", "/c", "start", "", sys.executable, GAMES / "tk_game.py", "--popup"], "Spike error", 0x27, 0x4D, 1)
        popup = desktop.wait_window("Spike error", 3)
        print("   its pop-up is found:", bool(popup))
        if popup:
            user32.PostMessageW(popup, 0x0010, 0, 0)
            time.sleep(0.5)
            print("   and closed:", not desktop.wait_window("Spike error", 0.5))
        try_program(desktop, "csharp", [exe], "Spike C# game", 0x44, 0x20)
    finally:
        print("programs running:", desktop.running(), "| left after closing:", desktop.close())


def web():
    """Chrome, in a job without the extra limits."""
    desktop = HiddenDesktop("MimeSpikeWeb", protect=False, weaker=BADGE, badge=BADGE)
    with tempfile.TemporaryDirectory(ignore_cleanup_errors=True) as profile:
        try:
            try_program(desktop, "web", [BROWSER, f"--user-data-dir={profile}", "--no-first-run", "--no-default-browser-check", "--mute-audio",
                                         "--window-size=600,450", f"--app={(GAMES / 'web_game.html').as_uri()}"],
                        "Spike web game", 0x44, 0x20, child="Chrome_RenderWidgetHostHWND")
        finally:
            print("programs running:", desktop.running(), "| left after closing:", desktop.close())
            time.sleep(1)


with contextlib.nullcontext() if BADGE else allowed():
    for job in (main, web):
        thread = threading.Thread(target=job)
        thread.start()
        thread.join()
