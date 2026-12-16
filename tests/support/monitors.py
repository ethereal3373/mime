"""monitors.py - which screens there are, for the tests."""

import ctypes
import json
from ctypes import wintypes
from pathlib import Path

from tests.support.win32 import user32

MONITORINFOF_PRIMARY = 1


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
