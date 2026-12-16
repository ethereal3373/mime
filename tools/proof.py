"""
proof.py - the proof for programs Claude builds: a real Claude Code builds,
starts and plays a small game while YOU use your PC normally.

    .venv\\Scripts\\python.exe tools\\proof.py --self-test
    .venv\\Scripts\\python.exe tools\\proof.py catch          (one of the games below)

The request doesn't mention Mime: Claude must choose by itself to start the
game on the invisible desktop. It runs with this folder's plugin and mime.exe,
in its own folder (%USERPROFILE%\\mime-proof), with its own login:

    $env:CLAUDE_CONFIG_DIR = "$env:USERPROFILE\\mime-proof\\login"; claude auth login

What is recorded, all the time, about Claude and every program it starts:
  - each window that appears on your screens (kind and title: they are Claude's)
  - each time one of them is the window in front
  - fake (injected) mouse or keyboard input from any program, only HOW MANY
  - whether your mouse gets locked into an area, other than by the window in front
About your own windows and keys nothing is kept.
Set MIME_TEST_CLAUDE to claude.exe's full path if it isn't on the PATH.
"""

import ctypes
import json
import os
import shutil
import subprocess
import sys
import threading
import time
from ctypes import wintypes
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
sys.path.insert(0, str(ROOT))
from tests.support.guard import Watcher as _Watcher  # noqa: E402

HOME = Path(os.environ["USERPROFILE"]) / "mime-proof"
CLAUDE = os.environ.get("MIME_TEST_CLAUDE") or shutil.which("claude.exe")
PYTHON = str(Path(sys.base_prefix) / "python.exe")
GODOT = os.environ.get("MIME_TEST_GODOT")
GAMES = {
    "catch": "Build me a small catching game in Python with tkinter, in catch.py: a basket I move with the left and right arrow "
             "keys, falling apples, a score and three lives. Run it and play it a little to make sure that it really works, and "
             "fix what doesn't.",
    "jump": f"Build me a small 2D platform game in Godot 4 in this folder (the engine is {GODOT}): a player that runs with the "
            "left and right arrow keys and jumps with space, three platforms and a coin to collect. Keep it simple, with plain "
            "coloured shapes. Run it and play it a little to make sure that it really works, and fix what doesn't.",
}
user32, kernel32 = ctypes.windll.user32, ctypes.windll.kernel32
ENUM = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)
user32.GetForegroundWindow.restype = wintypes.HWND


class PROCESSENTRY32W(ctypes.Structure):
    _fields_ = [("dwSize", wintypes.DWORD), ("cntUsage", wintypes.DWORD), ("th32ProcessID", wintypes.DWORD),
                ("th32DefaultHeapID", ctypes.c_size_t), ("th32ModuleID", wintypes.DWORD), ("cntThreads", wintypes.DWORD),
                ("th32ParentProcessID", wintypes.DWORD), ("pcPriClassBase", wintypes.LONG), ("dwFlags", wintypes.DWORD),
                ("szExeFile", ctypes.c_wchar * 260)]


def processes():
    """{process id: (parent id, program name)}"""
    kernel32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
    snapshot = wintypes.HANDLE(kernel32.CreateToolhelp32Snapshot(2, 0))
    entry, found = PROCESSENTRY32W(), {}
    entry.dwSize = ctypes.sizeof(entry)
    more = kernel32.Process32FirstW(snapshot, ctypes.byref(entry))
    while more:
        found[entry.th32ProcessID] = (entry.th32ParentProcessID, entry.szExeFile.lower())
        more = kernel32.Process32NextW(snapshot, ctypes.byref(entry))
    kernel32.CloseHandle(snapshot)
    return found


def program_of(hwnd):
    number = wintypes.DWORD()
    user32.GetWindowThreadProcessId(wintypes.HWND(hwnd), ctypes.byref(number))
    return number.value


class Recorder(threading.Thread):
    """Looks about 50 times a second (windows on YOUR desktop only: the
    invisible one can't be seen from here, which is the point)."""

    def __init__(self, first):
        super().__init__(daemon=True)
        self.family = {first: "claude.exe"}        # process id: program, also after it has ended
        self.parents = {}
        self.windows, self.in_front, self.locked, self.locked_by_front, self.looks = {}, 0, 0, 0, 0
        self.stop = threading.Event()

    def look(self):
        for number, (parent, name) in processes().items():
            if parent in self.family and number not in self.family:
                self.family[number] = name
                self.parents[number] = self.family[parent]

        def one(hwnd, _):
            if user32.IsWindowVisible(wintypes.HWND(hwnd)) and hwnd not in self.windows:
                owner = program_of(hwnd)
                if owner in self.family:
                    kind, title = ctypes.create_unicode_buffer(80), ctypes.create_unicode_buffer(80)
                    user32.GetClassNameW(wintypes.HWND(hwnd), kind, 80)
                    user32.GetWindowTextW(wintypes.HWND(hwnd), title, 80)
                    self.windows[hwnd] = {"program": self.family[owner], "started_by": self.parents.get(owner, ""),
                                          "kind": kind.value, "title": title.value, "second": round(time.monotonic() - self.begin)}
            return True

        user32.EnumWindows(ENUM(one), 0)
        front = user32.GetForegroundWindow()
        self.in_front += bool(front and program_of(front) in self.family)
        area = wintypes.RECT()
        user32.GetClipCursor(ctypes.byref(area))
        whole = user32.GetSystemMetrics(78) * user32.GetSystemMetrics(79)
        if (area.right - area.left) * (area.bottom - area.top) < whole // 2:
            # A full-screen game of yours locks the mouse into its own window: not Claude's doing.
            own = wintypes.RECT()
            user32.GetWindowRect(wintypes.HWND(front), ctypes.byref(own))
            yours = own.left <= area.left and own.top <= area.top and own.right >= area.right and own.bottom >= area.bottom
            self.locked_by_front += yours
            self.locked += not yours
        self.looks += 1

    def run(self):
        self.begin = time.monotonic()
        while not self.stop.wait(0.02):
            self.look()


def record(command, **how):
    """Run the command and record. (its output, what was seen)"""
    watcher = _Watcher()
    watcher.start()
    watcher.ready.wait(2)
    started = time.monotonic()
    process = subprocess.Popen(command, stdout=subprocess.PIPE, stderr=subprocess.PIPE, stdin=subprocess.DEVNULL, text=True,
                               encoding="utf-8", errors="replace", **how)
    recorder = Recorder(process.pid)
    recorder.start()
    try:
        output, errors = process.communicate(timeout=1500)
    except subprocess.TimeoutExpired:
        process.kill()
        output, errors = process.communicate()
    recorder.stop.set()
    recorder.join()
    watcher.stop()
    windows = list(recorder.windows.values())
    return output, errors, {
        "seconds": round(time.monotonic() - started), "looks": recorder.looks,
        "programs_started": sorted(set(recorder.family.values())),
        "windows_on_your_screen": [w for w in windows if w["kind"] != "MimePreview"],
        "preview_opened": any(w["kind"] == "MimePreview" for w in windows),
        "times_in_front": recorder.in_front, "times_mouse_locked": recorder.locked,
        "times_mouse_locked_by_the_window_in_front": recorder.locked_by_front,
        "fake_mouse": watcher.injected_mouse, "fake_keys": watcher.injected_keys}


def self_test():
    """Would it notice a window? Control: a program started by a program opens
    one far outside the screens, without coming to the front."""
    child = ("import ctypes, time; u = ctypes.windll.user32; "
             "h = u.CreateWindowExW(0x08000080, 'Static', 'control window', 0x80000000, -30000, -30000, 50, 50, 0, 0, 0, 0); "
             "u.ShowWindow(h, 8); time.sleep(1)")
    parent = f"import subprocess, sys; subprocess.run([sys.executable, '-c', {child!r}])"
    seen = record([PYTHON, "-c", parent])[2]["windows_on_your_screen"]
    quiet = record([PYTHON, "-c", "import time; time.sleep(1)"])[2]
    ok = [w["title"] for w in seen] == ["control window"] and not quiet["windows_on_your_screen"] and not quiet["times_in_front"]
    print("OK   the recorder notices a window of a started program, and nothing else" if ok else f"FAIL the recorder: {seen} {quiet}")
    return 0 if ok else 1


def main():
    if "--self-test" in sys.argv:
        return self_test()
    name = sys.argv[1]
    project, plugin = HOME / "games" / name, HOME / "plugin"
    shutil.rmtree(project, ignore_errors=True)
    shutil.rmtree(plugin, ignore_errors=True)
    project.mkdir(parents=True)
    for part in (".claude-plugin", "skills", "hooks"):
        shutil.copytree(ROOT / part, plugin / part)
    config = HOME / "config.json"
    config.write_text(json.dumps({"allow": [], "project_folders": [str(HOME / "games")], "project_programs": [PYTHON] + ([GODOT] if GODOT else [])}))
    manifest = plugin / ".claude-plugin" / "plugin.json"
    about = json.loads(manifest.read_text(encoding="utf-8"))
    about["mcpServers"]["mime"] = {"command": str(ROOT / "rust" / "target" / "release" / "mime.exe"), "args": ["serve"],
                                   "env": {"MIME_CONFIG": str(config)}}
    manifest.write_text(json.dumps(about), encoding="utf-8")
    env = {key: value for key, value in os.environ.items() if not key.upper().startswith(("ANTHROPIC", "CLAUDE"))}
    env["CLAUDE_CONFIG_DIR"] = str(HOME / "login")
    # The terminal may start Python and Godot too: the choice must be Claude's.
    allowed = ("mcp__plugin_mime_mime,Skill,Read,Write,Edit,Glob,Grep,Bash(python *),Bash(ls *),Bash(mkdir *),Bash(cd *),PowerShell(python *),"
               "PowerShell(Get-ChildItem *)")
    if GODOT:
        both = GODOT.replace("\\", "/"), GODOT
        allowed += "".join(f',Bash("{path}" *),Bash({path} *),PowerShell(& "{path}" *)' for path in both)
    output, errors, seen = record(
        [CLAUDE, "-p", GAMES[name], "--model", "sonnet", "--plugin-dir", str(plugin), "--setting-sources", "project",
         "--output-format", "stream-json", "--verbose", "--max-budget-usd", "5", "--allowedTools", allowed],
        cwd=project, env=env)
    (HOME / f"{name}.jsonl").write_text(output, encoding="utf-8")
    (HOME / f"{name}-result.json").write_text(json.dumps(seen, indent=1), encoding="utf-8")      # kept, whatever happens below

    steps, refused, last = [], 0, errors[-500:]
    for line in output.splitlines():
        try:
            message = json.loads(line)
        except ValueError:
            continue
        if message["type"] == "result":
            last = message.get("result") or message.get("subtype")
        said = message.get("message")
        content = said.get("content", []) if isinstance(said, dict) else []
        for block in content if isinstance(content, list) else []:
            if block["type"] == "tool_use":
                steps.append(block["name"].replace("mcp__plugin_mime_mime__", "Mime: "))
                if block["name"] in ("Bash", "PowerShell"):
                    steps[-1] += " | " + block["input"].get("command", "")[:160]
                if block["name"] == "Skill":
                    steps[-1] += " | " + str(block["input"].get("skill"))
            if block["type"] == "tool_result":
                refused += "Mime: this would open a window" in json.dumps(block.get("content"))
    seen |= {"started_hidden_by_claude": sum(step == "Mime: start_program" for step in steps), "commands_refused_by_the_check": refused}
    (HOME / f"{name}-result.json").write_text(json.dumps({**seen, "steps": steps}, indent=1), encoding="utf-8")
    for step in steps:
        print("  ", step)
    print(json.dumps(seen, indent=1))
    print("Claude's last words:", last[:2500])
    return 0


if __name__ == "__main__":
    sys.exit(main())
