"""
measure.py - what Mime costs while it waits: processor time and memory, and how
long it takes to start.

    .venv\\Scripts\\python.exe tools\\measure.py [seconds]
"""

import ctypes
import sys
import time
from ctypes import wintypes
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from tests.support import server  # noqa: E402


class Memory(ctypes.Structure):                     # PROCESS_MEMORY_COUNTERS_EX
    _fields_ = [("cb", wintypes.DWORD), ("faults", wintypes.DWORD)] + [
        (name, ctypes.c_size_t) for name in ("peak", "working_set", "a", "b", "c", "d", "page", "peak_page", "private")]


def usage(handle):
    """(processor seconds so far, memory in MB that only this program uses, all it occupies)"""
    times, memory = [ctypes.c_ulonglong() for _ in range(4)], Memory(cb=ctypes.sizeof(Memory))
    ctypes.windll.kernel32.GetProcessTimes(handle, *(ctypes.byref(one) for one in times))
    ctypes.windll.psapi.GetProcessMemoryInfo(handle, ctypes.byref(memory), memory.cb)
    return (times[2].value + times[3].value) / 1e7, memory.private / 2**20, memory.working_set / 2**20


def main():
    seconds = float(sys.argv[1]) if len(sys.argv) > 1 else 30
    if server.server_running():
        sys.exit("Another Mime is running (close Claude Code first).")
    server.write_config({"allow": [{"program": "notepad.exe"}], "preview": "hotkey_only"})
    began = time.perf_counter()
    mime = server.Running()
    mime.call("list_windows")                       # (now it leads: the keys are registered, as in real use)
    print(f"started and answered after {time.perf_counter() - began:.2f} s")
    handle = wintypes.HANDLE(int(mime.process._handle))
    before = usage(handle)[0]
    time.sleep(seconds)
    after, private, working_set = usage(handle)
    print(f"waiting {seconds:.0f} s: {after - before:.3f} s of processor time, {private:.1f} MB of its own memory, {working_set:.1f} MB in all")
    mime.end()


if __name__ == "__main__":
    main()
