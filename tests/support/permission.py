"""permission.py - who may do what on the "window station" (what all desktops of a
signed-in user share), written as text. Mime adds one small entry there while a hidden
program runs, and must remove it again: the tests compare before and after. Only reads."""

import ctypes
from ctypes import wintypes as W

user32, advapi32 = (ctypes.WinDLL(name, use_last_error=True) for name in ("user32", "advapi32"))
user32.GetProcessWindowStation.restype = W.HANDLE
user32.GetUserObjectSecurity.argtypes = [W.HANDLE, W.LPVOID, W.LPVOID, W.DWORD, W.LPVOID]
advapi32.ConvertSecurityDescriptorToStringSecurityDescriptorW.argtypes = [W.LPVOID, W.DWORD, W.DWORD, W.LPVOID, W.LPVOID]
DACL = W.DWORD(4)                                            # "the list of permissions"


def read():
    station, size, text = user32.GetProcessWindowStation(), W.DWORD(), W.LPWSTR()
    user32.GetUserObjectSecurity(station, ctypes.byref(DACL), None, 0, ctypes.byref(size))          # asks only for the size
    data = ctypes.create_string_buffer(size.value)
    if not user32.GetUserObjectSecurity(station, ctypes.byref(DACL), data, size, ctypes.byref(size)) \
            or not advapi32.ConvertSecurityDescriptorToStringSecurityDescriptorW(data, 1, DACL, ctypes.byref(text), None):
        raise ctypes.WinError(ctypes.get_last_error())
    return text.value
