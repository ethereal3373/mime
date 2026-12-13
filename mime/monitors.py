"""
monitors.py - the agent's own screen (Stage 3).

  list_monitors()          - every monitor Windows knows (name, position, size)
  agent_monitor(config)    - which one is the AGENT's screen:
                               1. "agent_monitor" in config.json, e.g. "\\\\.\\DISPLAY3"
                               2. otherwise the monitor of the Virtual Display Driver
  Mover.move_to(hwnd, mon) - move a window there WITHOUT activating it
  Mover.move_back(hwnd)    - put it back exactly where it was
  restore_all(state_file)  - put EVERY moved window back (stop / exit / crash)

Where windows came from is written to a small state file
(%LOCALAPPDATA%\\mime\\moved-windows.json) the moment they move, so
that even after a crash they can be put back:
  - a tiny watchdog process (watchdog.py), started with the first move, waits
    for the server to end, for any reason, and then calls restore_all();
  - and the next server start restores anything still listed.
The file holds only window handles, process ids and positions - no titles.

SetWindowPos with SWP_NOACTIVATE | SWP_NOZORDER moves a window without
bringing it to the front and without touching the mouse or keyboard.
"""

import ctypes
import json
import os
from ctypes import wintypes
from pathlib import Path

from . import win32
from .paths import STATE_FILE
from .win32 import user32, kernel32


SWP_NOSIZE, SWP_NOZORDER, SWP_NOACTIVATE, SWP_NOOWNERZORDER = 0x0001, 0x0004, 0x0010, 0x0200
MOVE_FLAGS = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER
MONITORINFOF_PRIMARY = 1
PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
STILL_ACTIVE = 259


class MONITORINFOEXW(ctypes.Structure):
    _fields_ = [("cbSize", wintypes.DWORD), ("rcMonitor", wintypes.RECT),
                ("rcWork", wintypes.RECT), ("dwFlags", wintypes.DWORD),
                ("szDevice", wintypes.WCHAR * 32)]


class DISPLAY_DEVICEW(ctypes.Structure):
    _fields_ = [("cb", wintypes.DWORD), ("DeviceName", wintypes.WCHAR * 32),
                ("DeviceString", wintypes.WCHAR * 128), ("StateFlags", wintypes.DWORD),
                ("DeviceID", wintypes.WCHAR * 128), ("DeviceKey", wintypes.WCHAR * 128)]


MONITORENUMPROC = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HANDLE, wintypes.HDC,
                                     ctypes.POINTER(wintypes.RECT), wintypes.LPARAM)
user32.EnumDisplayMonitors.argtypes = [wintypes.HDC, ctypes.POINTER(wintypes.RECT),
                                       MONITORENUMPROC, wintypes.LPARAM]
user32.GetMonitorInfoW.argtypes = [wintypes.HANDLE, ctypes.POINTER(MONITORINFOEXW)]
user32.EnumDisplayDevicesW.argtypes = [wintypes.LPCWSTR, wintypes.DWORD,
                                       ctypes.POINTER(DISPLAY_DEVICEW), wintypes.DWORD]
user32.SetWindowPos.argtypes = [wintypes.HWND, wintypes.HWND, ctypes.c_int, ctypes.c_int,
                                ctypes.c_int, ctypes.c_int, wintypes.UINT]
user32.IsZoomed.argtypes = [wintypes.HWND]
kernel32.GetExitCodeProcess.argtypes = [wintypes.HANDLE, ctypes.POINTER(wintypes.DWORD)]


class MoveError(Exception):
    """The window can't be moved (in the background)."""


# --- monitors -------------------------------------------------------------------------
def _adapter_name(device):
    """'\\\\.\\DISPLAY2' -> the graphics adapter's name, e.g. 'Virtual Display Driver'."""
    index = 0
    info = DISPLAY_DEVICEW()
    info.cb = ctypes.sizeof(info)
    while user32.EnumDisplayDevicesW(None, index, ctypes.byref(info), 0):
        if info.DeviceName == device:
            return info.DeviceString
        index += 1
    return ""


def list_monitors():
    monitors = []

    def callback(handle, _dc, _rect, _data):
        info = MONITORINFOEXW()
        info.cbSize = ctypes.sizeof(info)
        user32.GetMonitorInfoW(handle, ctypes.byref(info))
        m, w = info.rcMonitor, info.rcWork
        monitors.append({
            "device": info.szDevice,
            "adapter": _adapter_name(info.szDevice),
            "primary": bool(info.dwFlags & MONITORINFOF_PRIMARY),
            "x": m.left, "y": m.top, "width": m.right - m.left, "height": m.bottom - m.top,
            "work": (w.left, w.top, w.right, w.bottom),
        })
        return True

    user32.EnumDisplayMonitors(None, None, MONITORENUMPROC(callback), 0)
    return monitors


def place_for_windows():
    """Where Mime's own windows open: the main screen's free area (left, top, right, bottom).
    The tests name another screen with MIME_WINDOWS_ON, so they don't open over your work."""
    wanted = os.environ.get("MIME_WINDOWS_ON", "").lower()
    monitors = list_monitors()
    named = [m for m in monitors if wanted and m["device"].lower() == wanted]
    return (named or [m for m in monitors if m["primary"]])[0]["work"]


def named_monitor(config_path=None):
    """The screen named in config.json ("agent_monitor"), or "": the virtual one."""
    if config_path and Path(config_path).exists():
        return str(json.loads(Path(config_path).read_text(encoding="utf-8")).get("agent_monitor", ""))
    return ""


def agent_monitor(config_path=None):
    """The agent's screen, or None if there is none."""
    wanted = named_monitor(config_path)
    for monitor in list_monitors():
        if wanted and monitor["device"].lower() == wanted.lower():
            return monitor
        if not wanted and "virtual display" in monitor["adapter"].lower():
            return monitor
    return None


def monitor_of(rect, monitors=None):
    """The monitor that holds the centre of rect."""
    cx, cy = (rect[0] + rect[2]) // 2, (rect[1] + rect[3]) // 2
    for monitor in monitors or list_monitors():
        if (monitor["x"] <= cx < monitor["x"] + monitor["width"]
                and monitor["y"] <= cy < monitor["y"] + monitor["height"]):
            return monitor
    return None


# --- state file ---------------------------------------------------------------------------
def _read_state(path):
    try:
        return json.loads(Path(path).read_text(encoding="utf-8"))
    except (OSError, ValueError):
        return {"owner_pid": 0, "windows": []}


def _write_state(path, state):
    path = Path(path)
    path.parent.mkdir(parents=True, exist_ok=True)
    temporary = path.with_suffix(".tmp")
    temporary.write_text(json.dumps(state), encoding="utf-8")
    os.replace(temporary, path)   # all-or-nothing: never a half-written file


def process_alive(pid):
    handle = kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
    if not handle:
        return False
    code = wintypes.DWORD()
    kernel32.GetExitCodeProcess(handle, ctypes.byref(code))
    kernel32.CloseHandle(handle)
    return code.value == STILL_ACTIVE


def _put_back(entry):
    """Move one recorded window back. False if the window is gone."""
    hwnd = entry["hwnd"]
    if not user32.IsWindow(hwnd) or win32.thread_and_process(hwnd)[1] != entry["pid"]:
        return False          # closed, or the handle now belongs to something else
    left, top, right, bottom = entry["rect"]
    return bool(user32.SetWindowPos(hwnd, None, left, top, right - left, bottom - top, MOVE_FLAGS))


def restore_all(path=STATE_FILE, only_if_owner_dead=False):
    """Put every recorded window back. Returns how many were moved back."""
    state = _read_state(path)
    if not state["windows"]:
        return 0
    if only_if_owner_dead and state.get("owner_pid") and process_alive(state["owner_pid"]):
        return 0              # another running server owns these windows
    restored = sum(1 for entry in state["windows"] if _put_back(entry))
    _write_state(path, {"owner_pid": state.get("owner_pid", 0), "windows": []})
    return restored


# --- moving -------------------------------------------------------------------------------
class Mover:
    def __init__(self, state_file=STATE_FILE, watchdog_on_first_move=False):
        """watchdog_on_first_move: start the watchdog just before the first window is
        moved. Until then there is nothing to put back, so most sessions never need
        that extra process (about 17 MB)."""
        self.state_file = Path(state_file)
        self.watchdog_on_first_move = watchdog_on_first_move
        self.watchdog_started = False

    def _state(self):
        state = _read_state(self.state_file)
        state["owner_pid"] = os.getpid()
        return state

    def is_moved(self, hwnd):
        return any(entry["hwnd"] == hwnd for entry in _read_state(self.state_file)["windows"])

    def move_to(self, hwnd, monitor):
        if user32.IsIconic(hwnd):
            raise MoveError("The window is minimized. Restoring it would bring it to the front, "
                            "so moving it is not possible in the background.")
        rect = win32.window_rect(hwnd)
        current = monitor_of(rect)
        if current and current["device"] == monitor["device"]:
            return "The window is already on that screen."
        left, top, right, bottom = monitor["work"]
        if user32.IsZoomed(hwnd) and current:
            # A maximized window is moved WITHOUT un-maximizing it (that would
            # bring it to the front): it gets the same place over the edges of
            # the new screen's work area, and that area's size.
            x = left + rect[0] - current["work"][0]
            y = top + rect[1] - current["work"][1]
            width = (right - left) + (rect[2] - rect[0]) - (current["work"][2] - current["work"][0])
            height = (bottom - top) + (rect[3] - rect[1]) - (current["work"][3] - current["work"][1])
        else:
            width = min(rect[2] - rect[0], right - left)
            height = min(rect[3] - rect[1], bottom - top)
            # keep the same distance from the top-left corner of the screen, if it fits
            offset_x = rect[0] - current["work"][0] if current else 0
            offset_y = rect[1] - current["work"][1] if current else 0
            x = left + max(0, min(offset_x, (right - left) - width))
            y = top + max(0, min(offset_y, (bottom - top) - height))

        # Crash safety, part 1: the watchdog runs before any window leaves its place.
        if self.watchdog_on_first_move and not self.watchdog_started:
            start_watchdog(self.state_file)
            self.watchdog_started = True
        # Part 2: write down where it was BEFORE moving it.
        state = self._state()
        if not self.is_moved(hwnd):
            state["windows"].append({"hwnd": int(hwnd), "pid": win32.thread_and_process(hwnd)[1],
                                     "rect": list(rect)})
        _write_state(self.state_file, state)
        if not user32.SetWindowPos(hwnd, None, x, y, width, height, MOVE_FLAGS):
            raise MoveError("Windows refused to move this window (it may run as administrator).")
        return f"Moved to {monitor['device']}."

    def move_back(self, hwnd):
        state = self._state()
        entry = next((e for e in state["windows"] if e["hwnd"] == hwnd), None)
        if entry is None:
            return "This window was not moved by Mime."
        ok = _put_back(entry)
        state["windows"] = [e for e in state["windows"] if e["hwnd"] != hwnd]
        _write_state(self.state_file, state)
        return "Moved back to where it was." if ok else "The window no longer exists."


# --- starting our own Python processes safely ----------------------------------------------
PACKAGE_ROOT = Path(__file__).resolve().parent.parent   # the folder that holds mime/


def safe_python_args():
    """-P: Python must NOT look for code in the current folder. Otherwise a folder
    the user opens in Claude Code could slip in its own 'mime' or 'json.py'."""
    return ["-P"]


def safe_python_env():
    """The environment for our own Python processes: our package is found through
    PYTHONPATH (its real folder), never through the current folder."""
    env = dict(os.environ)
    env["PYTHONPATH"] = os.pathsep.join(p for p in (str(PACKAGE_ROOT), env.get("PYTHONPATH")) if p)
    return env


# --- watchdog -------------------------------------------------------------------------------
def _spawn_quietly(arguments):
    import subprocess
    import sys
    # The plain interpreter (not the venv launcher): the watchdog needs only the
    # standard library, and this saves one extra process.
    python = getattr(sys, "_base_executable", None) or sys.executable
    CREATE_NO_WINDOW, CREATE_BREAKAWAY_FROM_JOB = 0x08000000, 0x01000000
    quiet = dict(cwd=PACKAGE_ROOT, env=safe_python_env(), stdin=subprocess.DEVNULL,
                 stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL, close_fds=True)
    command = [python, *safe_python_args(), "-m", "mime.watchdog", *arguments]
    try:
        # Break away from the job object, so that whoever kills the server's
        # job (e.g. Claude Code closing it) does not kill the watchdog too.
        return subprocess.Popen(command, creationflags=CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB, **quiet)
    except OSError:
        return subprocess.Popen(command, creationflags=CREATE_NO_WINDOW, **quiet)


def start_watchdog(state_file=STATE_FILE):
    """Start watchdog.py for THIS process; it restores windows when we end.

    It is started through a short-lived middle process, so the watchdog is
    nobody's child: killing the server's whole process tree can't kill it."""
    middle = _spawn_quietly(["--spawn", str(os.getpid()), str(state_file)])
    middle.wait(10)
