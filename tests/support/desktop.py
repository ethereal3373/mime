"""desktop.py - an invisible Windows desktop for the tests themselves.

Windows can hold several "desktops"; only one is shown. This makes a second one and
NEVER switches to it. Programs started there have all their windows there. They are in a
"job object", so closing it ends them and everything they started.
(Mime does the same, with more protection, for what Claude builds: rust/src/hidden.rs.)
"""

import ctypes
import itertools
import subprocess
import time
from ctypes import wintypes as W

user32, kernel32 = (ctypes.WinDLL(name, use_last_error=True) for name in ("user32", "kernel32"))


def declare(function, result, *arguments):
    function.restype, function.argtypes = result, arguments


declare(user32.CreateDesktopW, W.HANDLE, W.LPCWSTR, W.LPVOID, W.LPVOID, W.DWORD, W.DWORD, W.LPVOID)
declare(user32.CloseDesktop, W.BOOL, W.HANDLE)
declare(kernel32.CreateJobObjectW, W.HANDLE, W.LPVOID, W.LPCWSTR)
declare(kernel32.SetInformationJobObject, W.BOOL, W.HANDLE, ctypes.c_int, W.LPVOID, W.DWORD)
declare(kernel32.QueryInformationJobObject, W.BOOL, W.HANDLE, ctypes.c_int, W.LPVOID, W.DWORD, W.LPVOID)
declare(kernel32.AssignProcessToJobObject, W.BOOL, W.HANDLE, W.HANDLE)
declare(kernel32.TerminateJobObject, W.BOOL, W.HANDLE, W.UINT)
declare(kernel32.TerminateProcess, W.BOOL, W.HANDLE, W.UINT)
declare(kernel32.ResumeThread, W.DWORD, W.HANDLE)
declare(kernel32.CloseHandle, W.BOOL, W.HANDLE)


class STARTUPINFO(ctypes.Structure):
    _fields_ = ([("cb", W.DWORD), ("r1", W.LPWSTR), ("desktop", W.LPWSTR), ("title", W.LPWSTR)]
                + [(n, W.DWORD) for n in ("x", "y", "xs", "ys", "xc", "yc", "fill", "flags")]
                + [("show", W.WORD), ("cb2", W.WORD), ("r2", W.LPVOID), ("i", W.HANDLE), ("o", W.HANDLE), ("e", W.HANDLE)])


class PROCESS_INFORMATION(ctypes.Structure):
    _fields_ = [("process", W.HANDLE), ("thread", W.HANDLE), ("pid", W.DWORD), ("tid", W.DWORD)]


class LIMITS(ctypes.Structure):     # JOBOBJECT_EXTENDED_LIMIT_INFORMATION
    _fields_ = [("t1", ctypes.c_int64), ("t2", ctypes.c_int64), ("flags", W.DWORD), ("min", ctypes.c_size_t),
                ("max", ctypes.c_size_t), ("active", W.DWORD), ("affinity", ctypes.c_size_t), ("priority", W.DWORD),
                ("scheduling", W.DWORD), ("io", ctypes.c_uint64 * 6), ("memory", ctypes.c_size_t * 4)]


NUMBERS = itertools.count(1)
GENERIC_ALL, END_WITH_JOB = 0x10000000, 0x2000
SUSPENDED, NO_CONSOLE = 0x4, 0x08000000


class HiddenDesktop:
    def __init__(self, name):
        # (a new name every time: asking for one that still exists would join the OLD desktop)
        self.name = f"{name}-{kernel32.GetCurrentProcessId()}-{next(NUMBERS)}"
        self.handle = user32.CreateDesktopW(self.name, None, None, 0, GENERIC_ALL, None)
        self.job = kernel32.CreateJobObjectW(None, None)
        limits = LIMITS(flags=END_WITH_JOB)
        if not self.handle or not kernel32.SetInformationJobObject(self.job, 9, ctypes.byref(limits), ctypes.sizeof(limits)):
            raise ctypes.WinError(ctypes.get_last_error())

    def start(self, arguments, folder):
        info, made = STARTUPINFO(cb=ctypes.sizeof(STARTUPINFO), desktop=self.name), PROCESS_INFORMATION()
        line = ctypes.create_unicode_buffer(subprocess.list2cmdline([str(argument) for argument in arguments]))
        if not kernel32.CreateProcessW(None, line, None, None, False, SUSPENDED | NO_CONSOLE, None, str(folder), ctypes.byref(info), ctypes.byref(made)):
            raise ctypes.WinError(ctypes.get_last_error())
        joined = kernel32.AssignProcessToJobObject(self.job, made.process)           # (it only runs once it is in the job)
        if joined:
            kernel32.ResumeThread(made.thread)
        else:
            kernel32.TerminateProcess(made.process, 1)
        kernel32.CloseHandle(made.thread)
        kernel32.CloseHandle(made.process)
        if not joined:
            raise RuntimeError("could not put the program in the job")

    def running(self):
        """How many programs run in the job."""
        data = (ctypes.c_uint32 * 12)()
        kernel32.QueryInformationJobObject(self.job, 1, data, 48, None)
        return data[10]

    def close(self):
        kernel32.TerminateJobObject(self.job, 0)
        end = time.time() + 5
        while self.running() and time.time() < end:
            time.sleep(0.05)
        kernel32.CloseHandle(self.job)
        user32.CloseDesktop(self.handle)
