"""
test_programs.py - programs on the invisible desktop (start_program,
list_programs, stop_program), asked the way Claude Code asks. Only the Rust
version has them.

Checked, from outside Mime:
  - nothing may be started until the user allows a folder; programs outside
    it, terminals, scripts and too broad folders are refused;
  - a started program's window is open but not among the windows of the user's
    desktop, never in front, and the program has the right folder, arguments
    (also odd ones) and output;
  - it can't lock the user's mouse, and neither can a program it starts (the
    box it tries is one pixel smaller than the screens, and a guard here would
    free the mouse at once); it can't open the user's desktop;
  - stopping ends everything it started: stop_program, the stop key, Claude
    Code closing, and Mime being killed;
  - afterwards the small permission is gone, after a crash too, and the
    window station's permissions are exactly as before;
  - Chrome (if installed), listed as "chromium", runs with the weaker protection.

You can use the PC normally while it runs.
Run:  .venv\\Scripts\\python.exe -m tests.test_programs
"""

import ctypes
import json
import os
import shutil
import subprocess
import sys
import tempfile
import threading
import time
from ctypes import wintypes as W
from pathlib import Path

from mime import win32
from mime.check import server_running

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT / "spike" / "hidden_desktop"))
import permission  # noqa: E402
from tests import test_rust_server as rust  # noqa: E402

PROJECT = ROOT / "scratch" / "test project"            # a space in the name, on purpose
PYTHON = str(Path(sys.base_prefix) / "python.exe")     # the real one, not the venv's small launcher
user32 = ctypes.WinDLL("user32", use_last_error=True)

WINDOW = """import sys, tkinter
root = tkinter.Tk(); root.title(sys.argv[1]); root.geometry("300x200")
print("window open", flush=True)
root.mainloop()
"""
STUBBORN = WINDOW.replace("root.mainloop()", "root.protocol('WM_DELETE_WINDOW', lambda: None); root.mainloop()")
REPORT = """import json, os, sys
print(json.dumps({"folder": os.getcwd(), "arguments": sys.argv[1:]}))
sys.exit(7)
"""
PARENT = """import subprocess, sys
child = subprocess.Popen([sys.executable, "window.py", "Mime test child"])
print(child.pid, flush=True)
child.wait()
"""
RUDE = """import ctypes, subprocess, sys, time
from ctypes import wintypes as W
user32 = ctypes.WinDLL("user32", use_last_error=True)
user32.OpenDesktopW.restype = W.HANDLE
left, top, width, height = (user32.GetSystemMetrics(n) for n in (76, 77, 78, 79))
box = W.RECT(left, top, left + width - 1, top + height)
print("lock:", bool(user32.ClipCursor(ctypes.byref(box))), ctypes.get_last_error(), flush=True)
print("desktop:", bool(user32.OpenDesktopW("Default", 0, False, 1)), ctypes.get_last_error(), flush=True)
if len(sys.argv) > 1:
    subprocess.run([sys.executable, __file__])
time.sleep(1)
"""


def full_area():
    left, top, width, height = (user32.GetSystemMetrics(n) for n in (76, 77, 78, 79))
    return left, top, left + width, top + height


class Watch:
    """Looks at the user's desktop all the time: the mouse lock and the front window."""

    def __init__(self):
        self.locked, self.fronts, self.done = 0, set(), threading.Event()
        threading.Thread(target=self.run, daemon=True).start()

    def run(self):
        box, free, front = W.RECT(), full_area(), None
        almost = (free[0], free[1], free[2] - 1, free[3])       # only the box this test's program tries
        while not self.done.is_set():
            user32.GetClipCursor(ctypes.byref(box))
            if (box.left, box.top, box.right, box.bottom) == almost:
                user32.ClipCursor(None)
                self.locked += 1
            now = win32.user32.GetForegroundWindow()
            if now and now != front:
                front = now
                self.fronts.add(win32.thread_and_process(now)[1])
            time.sleep(0.002)


def alive(pid):
    handle = ctypes.windll.kernel32.OpenProcess(0x100000, False, pid)       # SYNCHRONIZE
    if not handle:
        return False
    running = ctypes.windll.kernel32.WaitForSingleObject(handle, 0) == 0x102
    ctypes.windll.kernel32.CloseHandle(handle)
    return running


def titles_on_my_desktop():
    return [win32.window_text(hwnd) for hwnd in win32.top_level_windows()]


def titles(data):
    return [window["title"] for window in data["windows"]]


def config(**more):
    rust.write_config({"allow": [], "preview": "hotkey_only", "project_folders": [str(PROJECT)],
                       "project_programs": [PYTHON], **more})


def chrome():
    for place in (r"C:\Program Files\Google\Chrome\Application\chrome.exe",
                  r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe"):
        if Path(place).exists():
            return place
    return None


def main():
    if not rust.RUST_EXE.exists():
        print("OK   skipped: rust/target/release/mime.exe is not built (cargo build --release in rust/)")
        return 0
    if server_running():
        print("FAIL another Mime server is running (e.g. Claude Code's own): stop it first")
        return 1
    results = []

    def check(name, ok, detail=""):
        results.append(bool(ok))
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {detail}"), flush=True)

    shutil.rmtree(PROJECT, ignore_errors=True)
    PROJECT.mkdir(parents=True)
    for name, text in (("window.py", WINDOW), ("stubborn.py", STUBBORN), ("report.py", REPORT),
                       ("parent.py", PARENT), ("rude.py", RUDE), ("run.bat", "echo hi\n")):
        (PROJECT / name).write_text(text, encoding="utf-8")
    shutil.copy(os.path.expandvars(r"%SystemRoot%\System32\cmd.exe"), PROJECT / "cmd.exe")
    before, folder, watch = permission.read(), str(PROJECT), Watch()
    servers = []

    def server():
        servers.append(rust.Running("Rust"))
        return servers[-1]

    def start(mime, *arguments, program=PYTHON, where=folder):
        """(True, the answer as data) or (False, the refusal's text)."""
        error, text, data = mime.call("start_program", program=program, folder=where, arguments=list(arguments))
        return (False, text) if error else (True, data)

    try:
        # --- what may be started -------------------------------------------------------------
        rust.write_config({"allow": []})
        mime = server()
        ok, text = start(mime, "report.py")
        check("without project_folders nothing can be started", not ok and "No project folder is allowed" in text, text)
        check("  ...and list_programs says how the user can allow one",
              "project_folders" in mime.call("list_programs")[2]["note"])
        mime.end()

        config()
        mime = server()
        for what, program, where, why in (
                ("a program outside the folder", os.path.expandvars(r"%SystemRoot%\System32\notepad.exe"), folder, "outside"),
                ("a terminal copied into the folder", "cmd.exe", folder, "never be started"),
                ("a batch file", "run.bat", folder, "not a program"),
                ("another working folder", PYTHON, str(ROOT), "not inside a project folder"),
                ("a way out with ..", "..\\..\\rust\\target\\release\\mime.exe", folder, "outside")):
            ok, text = start(mime, program=program, where=where)
            check(f"refused: {what}", not ok and why in text, text)
        error, text, _ = mime.call("start_program", program=PYTHON, folder=folder, arguments="report.py")
        check("refused: arguments that are not a list", error and "must be array" in text, text)
        check("nothing started, so no permission was added", permission.read() == before)

        # --- a program that ends by itself ------------------------------------------------------
        odd = ["two words", 'say "hi"', "back\\slash\\", "", "città", "a&b|c %PATH%"]
        ok, data = start(mime, "report.py", *odd)
        said = json.loads(data["output"]) if ok and data["output"].strip() else {}
        check("a short program: ended, exit code 7", ok and data["status"] == "ended" and data["exit_code"] == 7, data)
        check("  ...it ran in the project's folder", said.get("folder", "").lower() == folder.lower(), said)
        check("  ...and got its arguments unchanged", said.get("arguments") == odd, said)
        check("  ...the permission is gone right after", permission.read() == before)

        # --- a program with a window ---------------------------------------------------------------
        ok, data = start(mime, "window.py", "Mime test window")
        first = data.get("program_id") if ok else None
        check("a program with a window: running, the window is found",
              ok and data["status"] == "running" and titles(data) == ["Mime test window"], data)
        check("  ...the guard says PASS", ok and data["guard"].startswith("guard: PASS"), data)
        check("  ...its output is there", ok and "window open" in data["output"], data)
        check("  ...its window is not on the user's desktop", "Mime test window" not in titles_on_my_desktop())
        check("  ...while it runs, the small permission is there", permission.read() != before)
        ok, data = start(mime, "parent.py")
        child = int(data["output"].split()[0]) if ok and data["output"].split() else 0
        check("a program started by a program: its window is there too", ok and titles(data) == ["Mime test child"], data)
        listed = mime.call("list_programs")[2]["programs"]
        check("list_programs shows all three", [p["status"] for p in listed] == ["ended", "running", "running"], listed)
        error, text, _ = mime.call("stop_program", program_id=data["program_id"])
        check("stop_program ends it and what it started", not error and child and not alive(child), text)
        check("  ...but not the other program", mime.call("list_programs")[2]["programs"][1]["status"] == "running")
        check("  ...so the permission stays for now", permission.read() != before)
        error, text, _ = mime.call("stop_program", program_id=first)
        check("a program that closes its window ends by itself", not error and "closed by itself" in text, text)
        check("  ...and after the last one the permission is gone", permission.read() == before)
        ok, data = start(mime, "stubborn.py", "Mime test stubborn")
        error, text, _ = mime.call("stop_program", program_id=data["program_id"])
        check("a program that refuses to close is ended", not error and "was ended" in text, text)
        error, text, _ = mime.call("stop_program", program_id=99)
        check("stopping a program that doesn't exist: a clear answer", error and "no program 99" in text, text)

        # --- a rude program ------------------------------------------------------------------------
        ok, data = start(mime, "rude.py", "and a child")
        time.sleep(3)
        said = mime.call("list_programs")[2]["programs"][-1]["output"]
        check("locking the mouse is refused, also for a program it starts (access denied, twice)",
              said.count("lock: False 5") == 2, said)
        check("opening the user's desktop is refused, twice", said.count("desktop: False 5") == 2, said)

        # --- the stop key ----------------------------------------------------------------------------
        ok, data = start(mime, "parent.py")
        child = int(data["output"].split()[0])
        mime.press_stop_key()
        time.sleep(1)
        listed = mime.call("list_programs")[2]
        check("the stop key ends every program", not alive(child)
              and all(p["status"] == "ended" for p in listed["programs"]), listed)
        check("  ...says who did it", listed["programs"][-1]["ended_by"] == "the user's stop key", listed)
        check("  ...the permission is gone", permission.read() == before)
        ok, text = start(mime, "report.py")
        check("  ...and nothing can be started any more", not ok and text.startswith("STOPPED"), text)
        mime.end()

        # --- Claude Code closes, or Mime is killed -------------------------------------------------------
        mime = server()
        ok, data = start(mime, "parent.py")
        child = int(data["output"].split()[0])
        mime.end()
        check("when Claude Code closes, the programs end", not alive(child))
        check("  ...and the permission is gone", permission.read() == before)
        mime = server()
        ok, data = start(mime, "parent.py")
        child = int(data["output"].split()[0])
        mime.process.kill()
        mime.process.wait(10)
        gone = rust.wait_until(lambda: not alive(child), 5)
        check("when Mime is killed, Windows ends the programs", not alive(child), gone)
        rust.wait_until(lambda: permission.read() == before, 5)
        check("  ...and the watchdog removes the permission", permission.read() == before)

        # --- a rule the user didn't add, and Chrome ---------------------------------------------------------
        rust.forget_seen_rules()
        mime = server()
        note = mime.call("list_windows")[2]["note"]
        check("a new project folder is reported to the user", "TELL THE USER" in note and "starting programs in the folder" in note, note)
        mime.end()

        # --- the settings changed while this session's server was waiting ------------------------------------
        def taking_over(changed):
            """The answers of a server that started with an empty list, once it leads."""
            rust.write_config({"allow": []})
            rust.forget_seen_rules()
            lead = server()
            lead.call("list_programs")  # (it leads)
            waiting = server()
            changed()
            lead.end()
            time.sleep(0.5)
            answers = [waiting.call(tool)[2]["note"] for tool in ("list_programs", "list_windows")]
            started = start(waiting, "report.py")
            waiting.end()
            return answers, started

        (programs_note, windows_note), (ok, data) = taking_over(config)
        check("a server that takes over reads the settings again", ok and folder in programs_note, (programs_note, data))
        check("  ...and names what is new", "TELL THE USER" in windows_note and folder in windows_note, windows_note)
        (programs_note, windows_note), (ok, data) = taking_over(lambda: rust.write_config("{ half"))
        check("  ...and if the file is broken, nothing is allowed, and it says why", not ok
              and all("can't read its settings file" in note and "not valid JSON" in note for note in (programs_note, windows_note)),
              (programs_note, windows_note, data))
        if chrome():
            config(project_programs=[{"program": chrome(), "chromium": True}])
            (PROJECT / "page.html").write_text("<title>Mime test page</title>hello", encoding="utf-8")
            profile = tempfile.mkdtemp()
            mime = server()
            ok, data = start(mime, f"--user-data-dir={profile}", "--no-first-run", "--no-default-browser-check", "--mute-audio",
                             f"--app={(PROJECT / 'page.html').as_uri()}", program=chrome())
            seen = lambda: mime.call("list_programs")[2]["programs"][-1]
            rust.wait_until(lambda: "Mime test page" in str(seen().get("windows")), 10)
            about = seen()
            check("Chrome runs with the weaker protection, which is said",
                  "Mime test page" in str(about.get("windows")) and "weaker" in about.get("protection", ""), about)
            check("  ...without the permission, and not on the user's desktop", permission.read() == before
                  and not any("Mime test page" in title for title in titles_on_my_desktop()))
            mime.call("stop_program", program_id=about["program_id"])
            mime.end()
            time.sleep(1)
            shutil.rmtree(profile, ignore_errors=True)
    finally:
        for running in servers:
            if running.process.poll() is None:
                running.process.kill()
        time.sleep(1)
        watch.done.set()
    names = {win32.process_name(pid).lower() for pid in watch.fronts if alive(pid)}
    check("the whole time: the mouse was never locked", watch.locked == 0, watch.locked)
    check("  ...and no test program was in front", "python.exe" not in names, names)
    check("at the end the permissions are exactly as at the start", permission.read() == before)
    shutil.rmtree(PROJECT, ignore_errors=True)
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
