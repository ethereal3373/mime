"""permission.py - spike: a limited, temporary permission on the window station.

Programs started without the "sign-in session" badge (desktop.py,
token_without_session) have almost no rights on the window station that all
desktops share, so Windows ends them at startup. `with allowed():` adds one
small entry for the user's own account, which does NOT include locking the
mouse. The old list is put back at the
end; signing out clears it too. No admin rights needed.

    .venv\\Scripts\\python.exe spike\\hidden_desktop\\permission.py          shows whether the entry is there
    .venv\\Scripts\\python.exe spike\\hidden_desktop\\permission.py --undo   puts back the saved list
"""
import contextlib
import ctypes
import sys
from ctypes import wintypes as W
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from desktop import SID_AND_ATTRIBUTES, advapi32, declare, kernel32, user32  # noqa: E402

SAVED = Path(__file__).resolve().parent.parent.parent / "scratch" / "station-permissions.txt"     # never committed
# The least that works, found by trying: "sign out" (0x40, needed to start at all;
# every normal program has it, and the job limits block it), "read the screen"
# (0x200, or plain windows come out blank) and "read the permissions" (0x20000).
# NOT "write attributes" (0x10), which locks the mouse.
RIGHTS = 0x20240
DACL = W.DWORD(4)
declare(user32.GetProcessWindowStation, W.HANDLE)
declare(user32.GetUserObjectSecurity, W.BOOL, W.HANDLE, W.LPVOID, W.LPVOID, W.DWORD, W.LPVOID)
declare(user32.SetUserObjectSecurity, W.BOOL, W.HANDLE, W.LPVOID, W.LPVOID)
declare(advapi32.ConvertSecurityDescriptorToStringSecurityDescriptorW, W.BOOL, W.LPVOID, W.DWORD, W.DWORD, W.LPVOID, W.LPVOID)


def fail():
    raise ctypes.WinError(ctypes.get_last_error())


def read():
    station, size, text = user32.GetProcessWindowStation(), W.DWORD(), W.LPWSTR()
    user32.GetUserObjectSecurity(station, ctypes.byref(DACL), None, 0, ctypes.byref(size))
    data = ctypes.create_string_buffer(size.value)
    if not user32.GetUserObjectSecurity(station, ctypes.byref(DACL), data, size, ctypes.byref(size)):
        fail()
    if not advapi32.ConvertSecurityDescriptorToStringSecurityDescriptorW(data, 1, DACL, ctypes.byref(text), None):
        fail()
    return text.value


def write(rules):
    descriptor = W.LPVOID()
    if not advapi32.ConvertStringSecurityDescriptorToSecurityDescriptorW(rules, 1, ctypes.byref(descriptor), None):
        fail()
    station = user32.OpenWindowStationW("WinSta0", False, 0x60000)         # read and change its permissions
    if not station:
        fail()
    worked = user32.SetUserObjectSecurity(station, ctypes.byref(DACL), descriptor)
    error = ctypes.get_last_error()
    user32.CloseWindowStation(station)
    if not worked:
        raise ctypes.WinError(error)


def my_account():
    token, size, text = W.HANDLE(), W.DWORD(), W.LPWSTR()
    if not advapi32.OpenProcessToken(kernel32.GetCurrentProcess(), 8, ctypes.byref(token)):
        fail()
    advapi32.GetTokenInformation(token, 1, None, 0, ctypes.byref(size))
    data = ctypes.create_string_buffer(size.value)
    if not advapi32.GetTokenInformation(token, 1, data, size, ctypes.byref(size)):
        fail()
    kernel32.CloseHandle(token)
    advapi32.ConvertSidToStringSidW(SID_AND_ATTRIBUTES.from_buffer(data).sid, ctypes.byref(text))
    return text.value


@contextlib.contextmanager
def allowed(rights=RIGHTS):
    before = read()
    SAVED.write_text(before)
    try:
        write(before + f"(A;NP;{rights:#x};;;{my_account()})")
        yield
    finally:
        write(before)
        if read() != before:
            raise RuntimeError("the old permissions are not back: run permission.py --undo, or sign out")
        SAVED.unlink()


if __name__ == "__main__":
    if "--undo" in sys.argv and SAVED.exists():
        write(SAVED.read_text())
        SAVED.unlink()
    print("the temporary entry is", "THERE" if f"{RIGHTS:#x};;;{my_account()}" in read() else "not there",
          "| a saved list is waiting:", SAVED.exists())
