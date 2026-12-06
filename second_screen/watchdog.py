"""
watchdog.py - puts moved windows back when the server ends, even by a crash.

The server starts it as a separate tiny process:
    python -m second_screen.watchdog <server pid> <state file>

It asks Windows to wake it when the server process ends (WaitForSingleObject:
sleeping, 0 % CPU), then moves every window listed in the state file back
where it was, and exits.
"""

import ctypes
import sys
from ctypes import wintypes

from .monitors import restore_all, _spawn_quietly
from .win32 import kernel32

SYNCHRONIZE = 0x00100000
INFINITE = 0xFFFFFFFF
kernel32.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]


def main():
    if sys.argv[1] == "--spawn":            # middle process: start the real watchdog, leave
        _spawn_quietly(sys.argv[2:])
        return
    server_pid, state_file = int(sys.argv[1]), sys.argv[2]
    handle = kernel32.OpenProcess(SYNCHRONIZE, False, server_pid)
    if handle:
        kernel32.WaitForSingleObject(handle, INFINITE)
        kernel32.CloseHandle(handle)
    restore_all(state_file)


if __name__ == "__main__":
    main()
