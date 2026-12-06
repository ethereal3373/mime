"""
measure_idle.py - how much CPU and memory does a process use while idle?

The hard rule: the idle tool must use about 0 % CPU and little memory, and
we measure it at the end of every stage. This script watches ONE process
for a number of seconds and reports:
  - CPU: how much processor time it used, as % of one CPU core and of the
    whole processor (all cores together);
  - memory: "working set" (RAM it occupies right now) and "private bytes"
    (memory that belongs only to it).

Usage:
    python tools\\measure_idle.py --pid 1234 --seconds 60
    python tools\\measure_idle.py --scenario stage1 --seconds 60
The scenario mode starts a child process that loads the project's libraries
and then just waits, so we measure the child, not this script.

Only the Python standard library is used.
"""

import argparse
import ctypes
import os
import subprocess
import sys
import time
from ctypes import wintypes
from pathlib import Path

kernel32 = ctypes.WinDLL("kernel32", use_last_error=True)
psapi = ctypes.WinDLL("psapi", use_last_error=True)

PROCESS_QUERY_LIMITED_INFORMATION = 0x1000
PROCESS_VM_READ = 0x0010


class PROCESS_MEMORY_COUNTERS_EX(ctypes.Structure):
    _fields_ = [("cb", wintypes.DWORD), ("PageFaultCount", wintypes.DWORD),
                ("PeakWorkingSetSize", ctypes.c_size_t), ("WorkingSetSize", ctypes.c_size_t),
                ("QuotaPeakPagedPoolUsage", ctypes.c_size_t), ("QuotaPagedPoolUsage", ctypes.c_size_t),
                ("QuotaPeakNonPagedPoolUsage", ctypes.c_size_t), ("QuotaNonPagedPoolUsage", ctypes.c_size_t),
                ("PagefileUsage", ctypes.c_size_t), ("PeakPagefileUsage", ctypes.c_size_t),
                ("PrivateUsage", ctypes.c_size_t)]


kernel32.OpenProcess.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.DWORD]
kernel32.OpenProcess.restype = wintypes.HANDLE
kernel32.GetProcessTimes.argtypes = [wintypes.HANDLE] + [ctypes.POINTER(wintypes.FILETIME)] * 4
kernel32.CloseHandle.argtypes = [wintypes.HANDLE]
psapi.GetProcessMemoryInfo.argtypes = [wintypes.HANDLE, ctypes.POINTER(PROCESS_MEMORY_COUNTERS_EX),
                                       wintypes.DWORD]

# What the child process does in each scenario: load what the real tool
# would load, then wait without doing anything.
SCENARIOS = {
    "stage1": (
        "import sys, time; sys.path.insert(0, r'{spike}');"
        "import guard, notepad_test, websockets;"   # UIA (comtypes), hooks code, CDP lib
        "time.sleep(10**6)"
    ),
    "stage1-guard": (
        "import sys, time; sys.path.insert(0, r'{spike}');"
        "import guard, notepad_test, websockets;"
        "g = guard.Guard('idle'); g.__enter__();"   # hooks installed and listening
        "time.sleep(10**6)"
    ),
}


class PROCESSENTRY32W(ctypes.Structure):
    _fields_ = [("dwSize", wintypes.DWORD), ("cntUsage", wintypes.DWORD),
                ("th32ProcessID", wintypes.DWORD), ("th32DefaultHeapID", ctypes.c_size_t),
                ("th32ModuleID", wintypes.DWORD), ("cntThreads", wintypes.DWORD),
                ("th32ParentProcessID", wintypes.DWORD), ("pcPriClassBase", wintypes.LONG),
                ("dwFlags", wintypes.DWORD), ("szExeFile", wintypes.WCHAR * 260)]


kernel32.CreateToolhelp32Snapshot.argtypes = [wintypes.DWORD, wintypes.DWORD]
kernel32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
kernel32.Process32FirstW.argtypes = [wintypes.HANDLE, ctypes.POINTER(PROCESSENTRY32W)]
kernel32.Process32NextW.argtypes = [wintypes.HANDLE, ctypes.POINTER(PROCESSENTRY32W)]


def child_pids(parent_pid):
    """Process ids whose parent is 'parent_pid' (a snapshot of all processes)."""
    TH32CS_SNAPPROCESS = 0x2
    snapshot = kernel32.CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0)
    entry = PROCESSENTRY32W()
    entry.dwSize = ctypes.sizeof(entry)
    children = []
    try:
        ok = kernel32.Process32FirstW(snapshot, ctypes.byref(entry))
        while ok:
            if entry.th32ParentProcessID == parent_pid:
                children.append(entry.th32ProcessID)
            ok = kernel32.Process32NextW(snapshot, ctypes.byref(entry))
    finally:
        kernel32.CloseHandle(snapshot)
    return children


def real_python_pid(pid, wait=5.0):
    """A venv's python.exe is only a small launcher that starts the real
    Python as a child process. Return that child's id (or pid itself)."""
    deadline = time.time() + wait
    while time.time() < deadline:
        children = child_pids(pid)
        if children:
            return children[0]
        time.sleep(0.1)
    return pid


def cpu_seconds(handle):
    """Total processor time (kernel + user) the process has used so far."""
    created, exited, kernel, user = (wintypes.FILETIME() for _ in range(4))
    if not kernel32.GetProcessTimes(handle, ctypes.byref(created), ctypes.byref(exited),
                                    ctypes.byref(kernel), ctypes.byref(user)):
        raise OSError(f"GetProcessTimes failed ({ctypes.get_last_error()})")

    def to_seconds(ft):   # FILETIME counts in steps of 100 nanoseconds
        return ((ft.dwHighDateTime << 32) | ft.dwLowDateTime) / 10_000_000

    return to_seconds(kernel) + to_seconds(user)


def memory_mb(handle):
    counters = PROCESS_MEMORY_COUNTERS_EX()
    counters.cb = ctypes.sizeof(counters)
    if not psapi.GetProcessMemoryInfo(handle, ctypes.byref(counters), counters.cb):
        raise OSError(f"GetProcessMemoryInfo failed ({ctypes.get_last_error()})")
    return counters.WorkingSetSize / 2**20, counters.PrivateUsage / 2**20


def measure(pid, seconds, warmup=5):
    """Wait 'warmup' seconds, then measure CPU use over 'seconds'."""
    handle = kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, False, pid)
    if not handle:
        raise SystemExit(f"Cannot open process {pid}.")
    try:
        time.sleep(warmup)
        cpu_start, wall_start = cpu_seconds(handle), time.perf_counter()
        time.sleep(seconds)
        cpu_used = cpu_seconds(handle) - cpu_start
        wall = time.perf_counter() - wall_start
        working_set, private = memory_mb(handle)
    finally:
        kernel32.CloseHandle(handle)
    one_core = cpu_used / wall * 100
    return {
        "seconds": round(wall, 1),
        "cpu_seconds_used": round(cpu_used, 3),
        "cpu_percent_one_core": round(one_core, 3),
        "cpu_percent_whole_cpu": round(one_core / os.cpu_count(), 4),
        "working_set_mb": round(working_set, 1),
        "private_mb": round(private, 1),
    }


def main():
    parser = argparse.ArgumentParser(description=__doc__.split("\n")[1])
    parser.add_argument("--pid", type=int)
    parser.add_argument("--scenario", choices=sorted(SCENARIOS))
    parser.add_argument("--seconds", type=int, default=60)
    args = parser.parse_args()

    if args.pid:
        print(measure(real_python_pid(args.pid, wait=0.5), args.seconds))
        return
    if not args.scenario:
        parser.error("give --pid or --scenario")

    spike = Path(__file__).resolve().parent.parent / "spike"
    code = SCENARIOS[args.scenario].format(spike=spike)
    child = subprocess.Popen([sys.executable, "-c", code])
    try:
        result = measure(real_python_pid(child.pid), args.seconds)
    finally:
        child.kill()
    print(f"scenario {args.scenario}: {result}")


if __name__ == "__main__":
    main()
