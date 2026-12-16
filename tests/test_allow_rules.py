"""
test_allow_rules.py - which windows Mime may use, asked from outside the way
Claude Code asks. This is the heart of its safety, so every rule is tried on the
real mime.exe, with real windows (rust/examples/odd_window.rs):

  1. the user's rules: program, title, full path;
  2. what can NEVER be used, whatever the user allows: programs that could start
     others, Open/Save dialogs, Office's macro and sign-in windows, a window with a
     part of a blocked program inside, and parts of windows on their own;
  3. the allow key (Ctrl+Alt+F11) on all of these. Windows' message for it is sent
     to Mime; no key is pressed. Not on an invisible desktop, because there no window
     is ever in front: GitHub's test computer does this part (checks.yml).

Run:  .venv\\Scripts\\python.exe tools\\hidden_test.py test_allow_rules
"""

import os
import shutil
import subprocess
import time

from tests.support import checks, server, win32

ODD = server.EXAMPLES / "odd_window.exe"
COPIES = server.SCRATCH / "odd programs"
FILE_PARTS = ("SHELLDLL_DefView", "Address Band Root", "Breadcrumb Parent", "NamespaceTreeControl", "ShellTabWindowClass", "DUIViewWndClassName")
OFFICE = ("wndclass_desked_gsk", "bosa_sdm_msword", "bosa_sdm_XL9", "NUIDialog", "BasicEmbeddedBrowser")


class Odd:
    """A running odd_window.exe, perhaps under another name."""

    def __init__(self, title, kind="MimeOddWindow", part=None, program=None, inside=None):
        exe = ODD
        if program:
            exe = COPIES / program
            exe.parent.mkdir(exist_ok=True)
            if not exe.exists():
                shutil.copy(ODD, exe)
        arguments = ["--inside", str(int(inside))] if inside else [title, kind, *([part] if part else [])]
        self.process = subprocess.Popen([str(exe), *arguments], stdout=subprocess.PIPE, text=True)
        assert self.process.stdout.readline().strip() == "ready"
        self.window = None if inside else next(
            h for h in win32.top_level_windows() if win32.thread_and_process(h)[1] == self.process.pid and win32.class_name(h) == kind)

    def __enter__(self):
        return self

    def __exit__(self, *_):
        self.process.kill()
        self.process.wait()
        self.process.stdout.close()


def asked(config, *windows):
    """[(listed?, the answer to a click)] for each window, from a fresh mime.exe with these rules."""
    server.write_config({"preview": "hotkey_only", **config})
    mime = server.Running()
    try:
        listed = [entry["window_id"] for entry in mime.call("list_windows")[2]["windows"]]
        return [(int(window) in listed, mime.call("click", window_id=int(window), x=100, y=100)[1]) for window in windows]
    finally:
        mime.end()


def rule(program="odd_window.exe", **more):
    return {"allow": [{"program": program, **more}]}


def users_rules(check):
    with Odd("Shopping list - notes") as one, Odd("Something else") as other:
        for name, config, wanted in (
                ("no rules: nothing", {"allow": []}, (False, False)),
                ("a program: all its windows", rule(), (True, True)),
                ("  ...upper and lower case don't matter", rule("ODD_Window.EXE"), (True, True)),
                ("a title: only windows with it", rule(title_contains="shopping LIST"), (True, False)),
                ("  ...a title nobody has", rule(title_contains="no such title"), (False, False)),
                ("another program", rule("notepad.exe"), (False, False)),
                ("the full path", rule(str(ODD)), (True, True)),
                ("  ...written differently", rule(str(ODD).upper().replace("\\", "/")), (True, True)),
                ("  ...with a variable", rule(str(ODD).lower().replace(os.environ["USERPROFILE"].lower(), "%USERPROFILE%")), (True, True)),
                ("  ...the same file name in another folder", rule(r"C:\Elsewhere\odd_window.exe"), (False, False)),
                ("rules that say nothing", {"allow": [{"program": ""}, {"title_contains": "x"}, {"program": 5}, {"program": None}]}, (False, False)),
                ("a title that can't be read doesn't mean every title", {"allow": [{"program": "odd_window.exe", "title_contains": None}]}, (False, False))):
            answers = asked(config, one.window, other.window)
            check(f"{name}: {sum(wanted)} of 2 windows", tuple(listed for listed, _ in answers) == wanted
                  and all(("guard: PASS" if listed else "Not allowed: ") in text for listed, text in answers), answers)
        with Odd("A copy elsewhere", program="odd_window.exe") as copy:
            (listed, text), = asked(rule(str(ODD)), copy.window)
            check("the full path: a copy of the program in another folder doesn't count", not listed and "Not allowed" in text, text)


def never(check):
    for program in ("cmd.exe", "powershell.exe", "regedit.exe", "explorer.exe", "claude.exe", "keepassxc.exe", "code.exe"):
        with Odd("A blocked program", program=program) as odd:
            (listed, text), = asked(rule(program), odd.window)
            check(f"never: {program}, even with a rule for it", not listed and "Not allowed" in text, text)
            (listed, text), = asked(rule(str(COPIES / program)), odd.window)
            check("  ...nor with its full path", not listed and "Not allowed" in text, text)
    for part in FILE_PARTS:
        with Odd("Save as", part=part) as odd:
            (listed, text), = asked(rule(), odd.window)
            check(f"never: a window with a file browser inside ({part})", not listed and "Open/Save dialog" in text, text)
    for kind in OFFICE:
        with Odd("Macros", kind=kind) as odd:
            (listed, text), = asked(rule(), odd.window)
            check(f"never: Office's own window {kind}", not listed and "one of Office's own windows" in text, text)
    with Odd("test.docx - Word", kind="OpusApp", part="_WwG") as odd:
        check("  ...but a document's window stays allowed", asked(rule(), odd.window)[0][0])
    with Odd("A frame", part="Static") as frame:
        part = win32.child_windows(frame.window)[0]
        (listed, text), (part_listed, part_text) = asked(rule(), frame.window, part)
        check("a window with harmless parts is allowed", listed and "guard: PASS" in text, text)
        check("never: a part of an allowed window, on its own", not part_listed and "Not allowed" in part_text, part_text)
        with Odd("", program="regedit.exe", inside=frame.window):
            time.sleep(0.3)
            (listed, text), = asked(rule(), frame.window)
            check("never: an allowed window with a part of a blocked program inside", not listed and "Not allowed" in text, text)
    (listed, text), = asked(rule(), win32.user32.GetDesktopWindow())
    check("never: the desktop itself", not listed and "Not allowed" in text, text)


def setup_check_tells(check):
    for program in ("cmd.exe", r"%WINDIR%\System32\cmd.exe"):
        server.write_config({"allow": [{"program": program}], "preview": "hotkey_only"})
        _, report = server.setup_check()
        config = next(entry for entry in report["checks"] if entry["check"] == "Config")
        check(f"the setup check says that a rule for {program} is ignored", config["status"] == "NOTE" and "cmd.exe can never be allowed" in config["found"], config)


def allow_key(check):
    """Ctrl+Alt+F11 with each window in front."""
    if server.on_invisible_desktop():
        print("     (the allow key: not here, no window is ever in front on an invisible desktop)")
        return
    server.write_config({"allow": [], "preview": "hotkey_only"})
    mime = server.Running()
    try:
        threads = server.threads_of(server.process_tree(mime.process.pid))

        def press(window):
            win32.user32.SetForegroundWindow(window)
            time.sleep(0.2)
            assert win32.user32.GetForegroundWindow() == window, "the test window isn't in front"
            for thread in threads:
                win32.user32.PostThreadMessageW(thread, win32.WM_HOTKEY, 2, 0)
            time.sleep(0.3)
            return int(window) in [entry["window_id"] for entry in mime.call("list_windows")[2]["windows"]]

        with Odd("A normal window") as odd, Odd("Another one of the same program") as other:
            check("the allow key allows the window in front", press(odd.window))
            listed = [entry["window_id"] for entry in mime.call("list_windows")[2]["windows"]]
            check("  ...and only that one", int(other.window) not in listed, listed)
            check("  ...pressed again, it takes that back", not press(odd.window))
        for name, odd in (("a blocked program", dict(program="regedit.exe")), ("an Open/Save dialog", dict(part="SHELLDLL_DefView")),
                          ("Office's macro window", dict(kind="bosa_sdm_msword"))):
            with Odd("Refused", **odd) as refused:
                check(f"the allow key on {name} does nothing", not press(refused.window))
    finally:
        mime.end()


def test(check):
    subprocess.run([server.CARGO, "build", "--release", "--quiet", "--example", "odd_window"], cwd=server.ROOT / "rust", check=True)
    shutil.rmtree(COPIES, ignore_errors=True)
    try:
        users_rules(check)
        never(check)
        setup_check_tells(check)
        allow_key(check)
    finally:
        shutil.rmtree(COPIES, ignore_errors=True)


if __name__ == "__main__":
    checks.run(test)
