"""server.py - start mime.exe the way Claude Code does, and talk to it.

Mime is tested from outside, as a finished program: this module only starts it,
sends it the same messages as Claude Code, and opens windows for it to use."""

import base64
import ctypes
import ctypes.wintypes
import json
import os
import subprocess
import threading
import time
from pathlib import Path

from tests.support import win32
from tests.support.guard import GUITHREADINFO
from tests.support.picture import capture_pixels

ROOT = Path(__file__).resolve().parent.parent.parent
RUST_EXE = ROOT / "rust" / "target" / "release" / "mime.exe"
# A build only for tests: it accepts click messages on the buttons that take only
# real clicks in the real program (rust/Cargo.toml, fake-clicks-for-tests).
TEST_EXE = ROOT / "rust" / "target" / "for-tests" / "release" / "mime.exe"
EXAMPLES = ROOT / "rust" / "target" / "release" / "examples"
CARGO = Path(os.environ.get("USERPROFILE", "")) / ".cargo" / "bin" / "cargo.exe"
SCRATCH = ROOT / "scratch"
CONFIG = SCRATCH / "test-rust-config.json"
SEEN_RULES = SCRATCH / "test-rust-config.seen-rules.json"   # the server's memory of the rules
STOP_FILE = CONFIG.with_suffix(".stopped.json")
PROGRAMS = {"Rust": RUST_EXE, "Rust for tests": TEST_EXE}


def server_running():
    """True while any Mime runs (it holds a Windows "mutex" with this name)."""
    win32.kernel32.OpenMutexW.restype = ctypes.c_void_p
    handle = win32.kernel32.OpenMutexW(0x00100000, False, "Local\\MimeServer")       # SYNCHRONIZE
    if handle:
        win32.kernel32.CloseHandle(ctypes.c_void_p(handle))
    return bool(handle)


def write_config(data):
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(data if isinstance(data, str) else json.dumps(data), encoding="utf-8")


# The preview's strip (rust/src/preview.rs): how far each button's middle is from
# the right end, and the strip's from the bottom.
PREVIEW_BUTTONS = {"Stop": 12 + 64, "Settings": 12 + 128 + 6 + 38, "Open": 12 + 128 + 6 + 76 + 6 + 68}
PREVIEW_EDGE, PREVIEW_BAR = 12, 40


def client_size(hwnd):
    rect = ctypes.wintypes.RECT()
    win32.user32.GetClientRect(hwnd, ctypes.byref(rect))
    return rect.right, rect.bottom


def yellow_near(hwnd, x, y, radius=16):
    pixels, width, _ = capture_pixels(hwnd)
    origin = ctypes.wintypes.POINT(0, 0)
    win32.user32.ClientToScreen(hwnd, ctypes.byref(origin))
    left, top, _, _ = win32.window_rect(hwnd)
    dx, dy = origin.x - left, origin.y - top
    count = 0
    for yy in range(y - radius, y + radius):
        for xx in range(x - radius, x + radius):
            i = ((yy + dy) * width + (xx + dx)) * 4
            b, g, r = pixels[i], pixels[i + 1], pixels[i + 2]
            count += r > 220 and 180 < g < 240 and b < 60
    return count


def preview_button(hwnd, name):
    """Where a button of the Rust version's preview is, as x, y in the window."""
    width, height = client_size(hwnd)
    dpi = win32.user32.GetDpiForWindow(hwnd)
    return width - PREVIEW_BUTTONS[name] * dpi // 96, height - PREVIEW_BAR // 2 * dpi // 96


def spot_in_rust_preview(hwnd, monitor, sx, sy):
    """Where a point of the agent's screen is in the Rust version's preview."""
    width, height = client_size(hwnd)
    dpi = win32.user32.GetDpiForWindow(hwnd)
    edge, bar = PREVIEW_EDGE * dpi // 96, PREVIEW_BAR * dpi // 96
    room = (width - 2 * edge, height - bar - 2 * edge)
    scale = min(room[0] / monitor["width"], room[1] / monitor["height"])
    x0 = edge + (room[0] - round(monitor["width"] * scale)) // 2
    y0 = edge + (room[1] - round(monitor["height"] * scale)) // 2
    return x0 + int((sx - monitor["x"]) * scale), y0 + int((sy - monitor["y"]) * scale)


def build_for_tests():
    """Bring TEST_EXE up to date with the code (under a second if it is)."""
    cargo = Path.home() / ".cargo" / "bin" / "cargo.exe"
    done = cargo.exists() and subprocess.run(
        [str(cargo), "build", "--release", "--features", "fake-clicks-for-tests", "--target-dir", "target/for-tests"],
        cwd=ROOT / "rust", capture_output=True).returncode == 0
    return done and TEST_EXE.exists()


def forget_seen_rules():
    """So each server sees the rules as new, and both give the same notice."""
    SEEN_RULES.unlink(missing_ok=True)


class Running:
    """One server, kept running, spoken to with raw JSON lines (like Claude Code)."""

    def __init__(self, who="Rust", keep_stop=False):
        self.who = who
        if not keep_stop:                        # (else a stop in an earlier test would still count)
            STOP_FILE.unlink(missing_ok=True)
        self.process = subprocess.Popen([str(PROGRAMS[who]), "serve"], cwd=ROOT, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.DEVNULL, text=True, encoding="utf-8",
                                        env={**os.environ, "MIME_CONFIG": str(CONFIG)})
        self.next_id = 0
        self.request("initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                                    "clientInfo": {"name": "test", "version": "0"}})

    def request(self, method, params):
        self.next_id += 1
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.next_id, "method": method,
                                             "params": params}) + "\n")
        self.process.stdin.flush()
        return json.loads(self.process.stdout.readline())

    def call(self, tool, **arguments):
        """(is_error, text, structured content) of one tool call."""
        result = self.request("tools/call", {"name": tool, "arguments": arguments})["result"]
        return (bool(result.get("isError")), result["content"][0].get("text", "(a picture)"),
                result.get("structuredContent"))

    def picture(self, window_id):
        """screenshot_window's PNG bytes (in memory only), or its error text."""
        result = self.request("tools/call", {"name": "screenshot_window",
                                             "arguments": {"window_id": window_id}})["result"]
        content = result["content"][0]
        return base64.b64decode(content["data"]) if content["type"] == "image" else content["text"]

    def press_stop_key(self):
        """What Windows does when Ctrl+Alt+F12 is pressed: a WM_HOTKEY message (id 1)
        to the thread that registered it. Sent to every thread of the server."""
        for thread in threads_of(process_tree(self.process.pid)):
            win32.user32.PostThreadMessageW(thread, win32.WM_HOTKEY, 1, 0)
        time.sleep(0.5)

    def end(self):
        self.process.stdin.close()
        self.process.wait(10)


def process_tree(pid):
    """pid and its children (the Python server runs behind a small launcher)."""
    found = [pid]
    snapshot = subprocess.run(["powershell", "-NoProfile", "-Command",
                               f"(Get-CimInstance Win32_Process -Filter 'ParentProcessId={pid}').ProcessId"],
                              capture_output=True, text=True).stdout.split()
    return found + [int(child) for child in snapshot if child.isdigit()]


def threads_of(pids):
    """All thread ids of these processes (Toolhelp snapshot)."""
    wintypes = ctypes.wintypes

    class THREADENTRY32(ctypes.Structure):
        _fields_ = [("dwSize", wintypes.DWORD), ("cntUsage", wintypes.DWORD), ("th32ThreadID", wintypes.DWORD),
                    ("th32OwnerProcessID", wintypes.DWORD), ("tpBasePri", wintypes.LONG),
                    ("tpDeltaPri", wintypes.LONG), ("dwFlags", wintypes.DWORD)]
    kernel32 = ctypes.windll.kernel32
    kernel32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
    snapshot = kernel32.CreateToolhelp32Snapshot(0x4, 0)          # TH32CS_SNAPTHREAD
    entry = THREADENTRY32()
    entry.dwSize = ctypes.sizeof(entry)
    threads = []
    ok = kernel32.Thread32First(snapshot, ctypes.byref(entry))
    while ok:
        if entry.th32OwnerProcessID in pids:
            threads.append(entry.th32ThreadID)
        ok = kernel32.Thread32Next(snapshot, ctypes.byref(entry))
    kernel32.CloseHandle(snapshot)
    return threads


def freeze(pid, frozen=True):
    """Stop a program in the middle of whatever it does, as if it was stuck; or let it go on."""
    handle = ctypes.windll.kernel32.OpenProcess(0x0800, False, pid)            # PROCESS_SUSPEND_RESUME
    handle, ntdll = ctypes.c_void_p(handle), ctypes.WinDLL("ntdll")
    (ntdll.NtSuspendProcess if frozen else ntdll.NtResumeProcess)(handle)
    ctypes.windll.kernel32.CloseHandle(handle)


def bring_to_front(window):
    """Only for tests that need a window really in front. Windows allows that only to the
    program in front, so for a moment this thread shares its input with that one."""
    user32, mine = win32.user32, win32.kernel32.GetCurrentThreadId()

    def is_in_front():
        now = user32.GetForegroundWindow()               # (None for a moment after the last one was closed)
        if now != window:
            front = win32.thread_and_process(now)[0] if now else 0
            user32.AttachThreadInput(mine, front, True)
            user32.SetForegroundWindow(window)
            user32.AttachThreadInput(mine, front, False)
        return user32.GetForegroundWindow() == window
    in_front = wait_until(is_in_front, 5)
    time.sleep(0.2)
    return in_front and user32.GetForegroundWindow() == window


def cursor_position():
    point = (ctypes.c_long * 2)()
    win32.user32.GetCursorPos(point)
    return tuple(point)


def active_inside_its_program(window):
    """True if 'window' is its own program's active window (GetGUIThreadInfo)."""
    info = GUITHREADINFO()
    info.cbSize = ctypes.sizeof(info)
    win32.user32.GetGUIThreadInfo(win32.thread_and_process(window)[0], ctypes.byref(info))
    return info.hwndActive == window


def open_test_window():
    """Start a fresh test window (rust/examples/test_window.rs) without it
    coming to the front: never active inside its own program, the case that
    used to jump forward at the first click. Returns (process, window)."""
    subprocess.run([CARGO, "build", "--release", "--quiet", "--example", "test_window"], cwd=ROOT / "rust",
                   check=True)
    startup = subprocess.STARTUPINFO()
    startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = 4                                  # SW_SHOWNOACTIVATE
    process = subprocess.Popen([str(EXAMPLES / "test_window.exe")], startupinfo=startup)
    for _ in range(50):
        time.sleep(0.1)
        found = [h for h in win32.top_level_windows() if win32.class_name(h) == "MimeTestWindow"
                 and win32.thread_and_process(h)[1] == process.pid]
        if found:
            # Let it finish drawing: two pictures in a row the same (up to 3 s).
            # (A fixed wait was sometimes too short on a busy PC.)
            time.sleep(0.3)
            previous = None
            for _ in range(15):
                picture = capture_pixels(found[0])[0]
                if picture == previous:
                    break
                previous = picture
                time.sleep(0.2)
            return process, found[0]
    process.kill()
    raise RuntimeError("the test window did not open")


def without_user_notes(answer):
    """The guard's notes are about the USER (cursor moved, another window in
    front), so they depend on what you do during the test: set aside."""
    error, text = answer[:2]
    return error, text.split(" - note: ")[0]


def wait_until(condition, seconds):
    end = time.time() + seconds
    while time.time() < end and not condition():
        time.sleep(0.1)
    return condition()


def mime_exe_processes():
    """How many mime.exe processes run (servers and watchdogs)."""
    listing = subprocess.run(["tasklist", "/FI", "IMAGENAME eq mime.exe", "/FO", "CSV", "/NH"],
                             capture_output=True).stdout.decode("latin-1")   # (Windows' own language)
    return listing.lower().count('"mime.exe"')


def setup_check(config=CONFIG, env=None, text=False):
    """`mime check`: (exit code, its report as data or as text)."""
    # The previous check's short test server may still be closing: wait for it,
    # else this check would (rightly) report "already running".
    wait_until(lambda: not server_running(), 10)
    environment = {**os.environ, **(env or {})}
    environment.pop("MIME_CONFIG", None)
    if config:
        environment["MIME_CONFIG"] = str(config)
    done = subprocess.run([str(RUST_EXE), "check"] + ([] if text else ["--json"]), cwd=ROOT, capture_output=True, timeout=120, env=environment)
    output = done.stdout.decode("utf-8", "replace")
    return done.returncode, (output if text else json.loads(output))


def desktop_name():
    """The Windows desktop this test runs on: "Default" is the one the user sees."""
    user32, name = win32.user32, ctypes.create_unicode_buffer(99)
    user32.GetThreadDesktop.restype = ctypes.c_void_p
    desktop = user32.GetThreadDesktop(ctypes.windll.kernel32.GetCurrentThreadId())
    user32.GetUserObjectInformationW(ctypes.c_void_p(desktop), 2, name, 198, None)
    return name.value


def on_invisible_desktop():
    return desktop_name() != "Default"


class FrontWatch(threading.Thread):
    """Looks every 2 ms which window is in front. (Not Windows' announcements: while Mime
    quietly prepares a window, Windows announces "came to the front" although it didn't.
    See make_active_quietly in rust/src/actions.rs.)"""

    def __init__(self, window):
        super().__init__(daemon=True)
        self.window, self.looks, self.seen, self.going = int(window), 0, 0, True

    def run(self):
        while self.going:
            self.looks += 1
            self.seen += win32.user32.GetForegroundWindow() == self.window
            time.sleep(0.002)
