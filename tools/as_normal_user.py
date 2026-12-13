"""
as_normal_user.py - run a program without administrator rights.

Only for GitHub's test computers: there everything runs as administrator, and
Mime refuses to work like that. Windows makes a copy of our own rights without
the administrator part (as it does for every program you start normally).

    python tools/as_normal_user.py python -m tests.test_watch
"""

import ctypes
import subprocess
import sys
from ctypes import wintypes as w

kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
advapi32 = ctypes.WinDLL("advapi32", use_last_error=True)
kernel32.GetCurrentProcess.restype = w.HANDLE
TOKEN_ALL_ACCESS, LUA_TOKEN, TOKEN_INTEGRITY_LEVEL = 0xF01FF, 0x4, 25


class StartupInfo(ctypes.Structure):
    _fields_ = [("cb", w.DWORD), ("a", w.LPWSTR), ("desktop", w.LPWSTR), ("title", w.LPWSTR)] + \
               [(f"n{i}", w.DWORD) for i in range(7)] + [("flags", w.DWORD), ("show", w.WORD), ("c2", w.WORD),
               ("r2", ctypes.c_void_p), ("stdin", w.HANDLE), ("stdout", w.HANDLE), ("stderr", w.HANDLE)]


class ProcessInfo(ctypes.Structure):
    _fields_ = [("process", w.HANDLE), ("thread", w.HANDLE), ("pid", w.DWORD), ("tid", w.DWORD)]


class Label(ctypes.Structure):
    _fields_ = [("sid", ctypes.c_void_p), ("attributes", w.DWORD)]


def need(ok, what):
    if not ok:
        raise ctypes.WinError(ctypes.get_last_error(), what)


def main():
    mine, normal = w.HANDLE(), w.HANDLE()
    need(advapi32.OpenProcessToken(w.HANDLE(kernel32.GetCurrentProcess()), TOKEN_ALL_ACCESS, ctypes.byref(mine)), "OpenProcessToken")
    need(advapi32.CreateRestrictedToken(mine, LUA_TOKEN, 0, None, 0, None, 0, None, ctypes.byref(normal)), "CreateRestrictedToken")
    sid = ctypes.c_void_p()
    need(advapi32.ConvertStringSidToSidW("S-1-16-8192", ctypes.byref(sid)), "the 'medium' level")   # like every normal program
    label = Label(sid, 0x20)
    need(advapi32.SetTokenInformation(normal, TOKEN_INTEGRITY_LEVEL, ctypes.byref(label), ctypes.sizeof(label)), "SetTokenInformation")
    start, info = StartupInfo(), ProcessInfo()
    start.cb, start.flags = ctypes.sizeof(start), 0x100                 # use these three for input and output
    for name, number in (("stdin", -10), ("stdout", -11), ("stderr", -12)):
        kernel32.GetStdHandle.restype = w.HANDLE
        handle = kernel32.GetStdHandle(number)
        kernel32.SetHandleInformation(w.HANDLE(handle), 1, 1)           # the new program may use it
        setattr(start, name, handle)
    line = ctypes.create_unicode_buffer(subprocess.list2cmdline(sys.argv[1:]))
    need(advapi32.CreateProcessAsUserW(normal, None, line, None, None, True, 0, None, None, ctypes.byref(start), ctypes.byref(info)),
         "CreateProcessAsUser")
    kernel32.WaitForSingleObject(info.process, 0xFFFFFFFF)
    code = w.DWORD()
    kernel32.GetExitCodeProcess(info.process, ctypes.byref(code))
    return code.value


if __name__ == "__main__":
    sys.exit(main())
