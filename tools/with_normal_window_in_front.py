"""
with_normal_window_in_front.py - run a program while a small normal window is in front.

Only for GitHub's test computers: there an administrator's window is in front, and
Windows hides what is typed into it from every program with normal rights, so also
from Mime's guard. On a PC that is rarely so (Task Manager, for example).

    python tools/as_normal_user.py python tools/with_normal_window_in_front.py cargo test

With --front-for-all as the first word, the program may bring other windows to the
front, which Windows otherwise forbids (it changes a setting of that computer).
"""

import ctypes
import subprocess
import sys
import time
import tkinter

user32 = ctypes.WinDLL("user32")
user32.GetForegroundWindow.restype = user32.GetAncestor.restype = ctypes.c_void_p
window = tkinter.Tk()
window.title("A normal window")
window.geometry("300x100+20+20")
window.update()
front = user32.GetAncestor(window.winfo_id(), 2)
for _ in range(20):
    user32.SetForegroundWindow(ctypes.c_void_p(front))
    window.update()
    time.sleep(0.2)
    if user32.GetForegroundWindow() == front:
        break
print("a normal window is in front:", user32.GetForegroundWindow() == front, flush=True)
command = sys.argv[1:]
if command[0] == "--front-for-all":
    command = command[1:]
    user32.SystemParametersInfoW(0x2001, 0, None, 0)         # SPI_SETFOREGROUNDLOCKTIMEOUT: none
program = subprocess.Popen(command)
while program.poll() is None:
    window.update()
    time.sleep(0.02)
print("still in front:", user32.GetForegroundWindow() == front, flush=True)
sys.exit(program.returncode)
