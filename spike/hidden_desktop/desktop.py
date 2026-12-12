"""desktop.py - spike: run programs on an invisible Windows desktop.

Windows can hold several "desktops"; only one is shown. This makes a second
one and NEVER switches to it. Programs started there are put in a job object,
so closing it ends them and everything they started, and so they can't change
the screen resolution or switch desktops (Windows' own job limits).

Use it from a thread without windows: the thread joins the invisible desktop.
"""
import ctypes
import itertools
import struct
import subprocess
import time
import zlib
from ctypes import wintypes as W

user32, kernel32, gdi32 = (ctypes.WinDLL(n, use_last_error=True) for n in ("user32", "kernel32", "gdi32"))
advapi32 = ctypes.WinDLL("advapi32", use_last_error=True)


def declare(function, result, *arguments):
    function.restype, function.argtypes = result, arguments


ENUM = ctypes.WINFUNCTYPE(W.BOOL, W.HWND, W.LPARAM)
declare(user32.CreateDesktopW, W.HANDLE, W.LPCWSTR, W.LPVOID, W.LPVOID, W.DWORD, W.DWORD, W.LPVOID)
declare(user32.OpenWindowStationW, W.HANDLE, W.LPCWSTR, W.BOOL, W.DWORD)
declare(user32.CloseWindowStation, W.BOOL, W.HANDLE)
declare(user32.SetThreadDesktop, W.BOOL, W.HANDLE)
declare(user32.CloseDesktop, W.BOOL, W.HANDLE)
declare(user32.EnumDesktopWindows, W.BOOL, W.HANDLE, ENUM, W.LPARAM)
declare(user32.GetWindowThreadProcessId, W.DWORD, W.HWND, W.LPVOID)
declare(user32.IsWindowVisible, W.BOOL, W.HWND)
declare(user32.GetForegroundWindow, W.HWND)
declare(user32.PostMessageW, W.BOOL, W.HWND, W.UINT, W.WPARAM, W.LPARAM)
declare(user32.PrintWindow, W.BOOL, W.HWND, W.HDC, W.UINT)
declare(user32.GetDC, W.HDC, W.HWND)
declare(user32.GetWindowDC, W.HDC, W.HWND)
declare(user32.ReleaseDC, ctypes.c_int, W.HWND, W.HDC)
declare(kernel32.GetCurrentProcess, W.HANDLE)
declare(advapi32.OpenProcessToken, W.BOOL, W.HANDLE, W.DWORD, W.LPVOID)
declare(advapi32.GetTokenInformation, W.BOOL, W.HANDLE, ctypes.c_int, W.LPVOID, W.DWORD, W.LPVOID)
declare(advapi32.CreateRestrictedToken, W.BOOL, W.HANDLE, W.DWORD, W.DWORD, W.LPVOID, W.DWORD, W.LPVOID, W.DWORD, W.LPVOID, W.LPVOID)
declare(advapi32.ConvertSidToStringSidW, W.BOOL, W.LPVOID, W.LPVOID)
declare(advapi32.ConvertStringSecurityDescriptorToSecurityDescriptorW, W.BOOL, W.LPCWSTR, W.DWORD, W.LPVOID, W.LPVOID)
declare(advapi32.CreateProcessAsUserW, W.BOOL, W.HANDLE, W.LPCWSTR, W.LPVOID, W.LPVOID, W.LPVOID, W.BOOL, W.DWORD, W.LPVOID, W.LPCWSTR, W.LPVOID, W.LPVOID)
declare(gdi32.CreateCompatibleDC, W.HDC, W.HDC)
declare(gdi32.CreateCompatibleBitmap, W.HANDLE, W.HDC, ctypes.c_int, ctypes.c_int)
declare(gdi32.SelectObject, W.HANDLE, W.HDC, W.HANDLE)
declare(gdi32.DeleteObject, W.BOOL, W.HANDLE)
declare(gdi32.DeleteDC, W.BOOL, W.HDC)
declare(gdi32.GetDIBits, ctypes.c_int, W.HDC, W.HANDLE, W.UINT, W.UINT, W.LPVOID, W.LPVOID, W.UINT)
declare(gdi32.BitBlt, W.BOOL, W.HDC, *[ctypes.c_int] * 4, W.HDC, ctypes.c_int, ctypes.c_int, W.DWORD)
declare(kernel32.CreateJobObjectW, W.HANDLE, W.LPVOID, W.LPCWSTR)
declare(kernel32.SetInformationJobObject, W.BOOL, W.HANDLE, ctypes.c_int, W.LPVOID, W.DWORD)
declare(kernel32.QueryInformationJobObject, W.BOOL, W.HANDLE, ctypes.c_int, W.LPVOID, W.DWORD, W.LPVOID)
declare(kernel32.AssignProcessToJobObject, W.BOOL, W.HANDLE, W.HANDLE)
declare(kernel32.TerminateJobObject, W.BOOL, W.HANDLE, W.UINT)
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


class SID_AND_ATTRIBUTES(ctypes.Structure):
    _fields_ = [("sid", W.LPVOID), ("attributes", W.DWORD)]


class SECURITY_ATTRIBUTES(ctypes.Structure):
    _fields_ = [("size", W.DWORD), ("descriptor", W.LPVOID), ("inherit", W.BOOL)]


def token_without_session():
    """(token, security text for the desktop). The token is ours minus the
    "sign-in session" badge. Windows hands out the right to lock the mouse, and
    to open the user's normal desktop, to that badge; every program started
    with this token, and everything THEY start, has neither. Needs no admin.
    Such programs only start while permission.py's entry is in place: without
    it Windows ends them at once (0xC0000142)."""
    ours, less, size = W.HANDLE(), W.HANDLE(), W.DWORD()
    if not advapi32.OpenProcessToken(kernel32.GetCurrentProcess(), 0xB, ctypes.byref(ours)):
        raise ctypes.WinError(ctypes.get_last_error())

    def ask(kind):
        advapi32.GetTokenInformation(ours, kind, None, 0, ctypes.byref(size))
        data = ctypes.create_string_buffer(size.value)
        if not advapi32.GetTokenInformation(ours, kind, data, size, ctypes.byref(size)):
            raise ctypes.WinError(ctypes.get_last_error())
        return data

    def text(sid):
        result = W.LPWSTR()
        advapi32.ConvertSidToStringSidW(sid, ctypes.byref(result))
        return result.value
    user, groups = ask(1), ask(2)
    count = W.DWORD.from_buffer(groups).value
    session = [g for g in (SID_AND_ATTRIBUTES * count).from_buffer(groups, 8) if g.attributes & 0xC0000000 == 0xC0000000]
    badge = SID_AND_ATTRIBUTES(session[0].sid, 0)
    if not advapi32.CreateRestrictedToken(ours, 0, 1, ctypes.byref(badge), 0, None, 0, None, ctypes.byref(less)):
        raise ctypes.WinError(ctypes.get_last_error())
    kernel32.CloseHandle(ours)
    me = text(SID_AND_ATTRIBUTES.from_buffer(user).sid)
    return less, f"D:(A;;GA;;;{me})(A;;GA;;;SY)(A;;GA;;;{text(badge.sid)})"


NUMBERS = itertools.count(1)


class HiddenDesktop:
    def __init__(self, name="MimeSpike", protect=True, weaker=True, clipboard=True, badge=True):
        """protect=False: needed by Chrome, whose own sandbox fails inside a job with these limits.

        weaker=True: programs get a handle to the "window station" (what all
        desktops share) without the right to change it. ClipCursor, which locks
        the mouse in a box, needs that right, so Windows refuses it.
        clipboard=False also takes away the right to use the clipboard."""
        # every right of a window station (0x37F), except "write attributes" (0x10), plus "read control"
        rights = 0x2037F & ~0x10 & ~(0 if clipboard else 0x04)
        self.station = user32.OpenWindowStationW("WinSta0", True, rights) if weaker else None
        if weaker and not self.station:
            raise ctypes.WinError(ctypes.get_last_error())
        # A new name every time: a desktop lives on while a thread uses it, and
        # asking for the same name again would join the OLD one, with its rules.
        name = f"{name}-{kernel32.GetCurrentProcessId()}-{next(NUMBERS)}"
        self.name, self.token, security = name, None, None
        if not badge:                                       # badge=False: see token_without_session
            self.token, rules = token_without_session()
            security = SECURITY_ATTRIBUTES(size=ctypes.sizeof(SECURITY_ATTRIBUTES))
            descriptor = W.LPVOID()
            if not advapi32.ConvertStringSecurityDescriptorToSecurityDescriptorW(rules, 1, ctypes.byref(descriptor), None):
                raise ctypes.WinError(ctypes.get_last_error())
            security.descriptor = descriptor
        self.handle = user32.CreateDesktopW(name, None, None, 0, 0x10000000, ctypes.byref(security) if security else None)
        if not self.handle or not user32.SetThreadDesktop(self.handle):
            raise ctypes.WinError(ctypes.get_last_error())
        self.job = kernel32.CreateJobObjectW(None, None)
        limits = LIMITS(flags=0x2000)                       # closing the job ends every program in it
        ui = W.DWORD(0x08 | 0x10 | 0x40 | 0x80)             # no system settings, resolution, desktop switch, sign-out
        worked = kernel32.SetInformationJobObject(self.job, 9, ctypes.byref(limits), ctypes.sizeof(limits))
        if worked and protect:
            worked = kernel32.SetInformationJobObject(self.job, 4, ctypes.byref(ui), 4)
        if not worked:
            raise ctypes.WinError(ctypes.get_last_error())

    def start(self, arguments, folder=None):
        info, made = STARTUPINFO(cb=ctypes.sizeof(STARTUPINFO), desktop=self.name), PROCESS_INFORMATION()
        line = ctypes.create_unicode_buffer(subprocess.list2cmdline([str(a) for a in arguments]))
        # suspended + no console window; it only runs once it is inside the job
        rest = (line, None, None, bool(self.station), 0x4 | 0x08000000, None,
                str(folder) if folder else None, ctypes.byref(info), ctypes.byref(made))
        if not (advapi32.CreateProcessAsUserW(self.token, None, *rest) if self.token else kernel32.CreateProcessW(None, *rest)):
            raise ctypes.WinError(ctypes.get_last_error())
        joined = kernel32.AssignProcessToJobObject(self.job, made.process)
        if joined:
            kernel32.ResumeThread(made.thread)
        else:
            kernel32.TerminateProcess(W.HANDLE(made.process), 1)
        kernel32.CloseHandle(made.thread)
        kernel32.CloseHandle(made.process)
        if not joined:
            raise RuntimeError("could not put the program in the job")
        return made.pid

    def windows(self):
        """[(handle, process id, class, title)] of the visible windows there."""
        found = []

        def each(hwnd, _):
            if user32.IsWindowVisible(hwnd):
                pid, kind, title = W.DWORD(), ctypes.create_unicode_buffer(99), ctypes.create_unicode_buffer(200)
                user32.GetWindowThreadProcessId(hwnd, ctypes.byref(pid))
                user32.GetClassNameW(W.HWND(hwnd), kind, 99)
                user32.GetWindowTextW(W.HWND(hwnd), title, 200)
                found.append((hwnd, pid.value, kind.value, title.value))
            return True
        user32.EnumDesktopWindows(self.handle, ENUM(each), 0)
        return found

    def wait_window(self, text, seconds=25):
        end = time.time() + seconds
        while time.time() < end:
            for window in self.windows():
                if text.lower() in window[3].lower():
                    return window[0]
            time.sleep(0.1)
        return None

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
        left = self.running()
        kernel32.CloseHandle(self.job)
        user32.CloseDesktop(self.handle)
        if self.station:
            user32.CloseWindowStation(self.station)
        if self.token:
            kernel32.CloseHandle(self.token)
        return left


def picture(hwnd, way=2):
    """(worked, width, height, BGRA bytes). way: PrintWindow's flag, or "bitblt"."""
    box = W.RECT()
    user32.GetWindowRect(W.HWND(hwnd), ctypes.byref(box))
    width, height = box.right - box.left, box.bottom - box.top
    screen = user32.GetWindowDC(hwnd) if way == "bitblt" else user32.GetDC(None)
    memory = gdi32.CreateCompatibleDC(screen)
    bitmap = gdi32.CreateCompatibleBitmap(screen, width, height)
    old = gdi32.SelectObject(memory, bitmap)
    worked = (gdi32.BitBlt(memory, 0, 0, width, height, screen, 0, 0, 0x00CC0020) if way == "bitblt"
              else user32.PrintWindow(hwnd, memory, way))
    pixels = ctypes.create_string_buffer(width * height * 4)
    header = struct.pack("<IiiHHIIiiII16x", 40, width, -height, 1, 32, 0, 0, 0, 0, 0, 0)
    gdi32.GetDIBits(memory, bitmap, 0, height, pixels, ctypes.create_string_buffer(header), 0)
    gdi32.SelectObject(memory, old)
    gdi32.DeleteObject(bitmap)
    gdi32.DeleteDC(memory)
    user32.ReleaseDC(hwnd if way == "bitblt" else None, screen)
    return bool(worked), width, height, pixels.raw


def colours(width, height, pixels):
    """How many different colours inside the window (1 = blank)."""
    return len({pixels[p:p + 3] for y in range(50, height - 20, 8)
                for p in range((y * width + 20) * 4, (y * width + width - 20) * 4, 32)})


def save_png(path, width, height, pixels):
    rows = bytearray()
    for y in range(height):
        line = pixels[y * width * 4:(y + 1) * width * 4]
        rgb = bytearray(width * 3)
        rgb[0::3], rgb[1::3], rgb[2::3] = line[2::4], line[1::4], line[0::4]
        rows += b"\0" + rgb

    def chunk(kind, data):
        return struct.pack(">I", len(data)) + kind + data + struct.pack(">I", zlib.crc32(kind + data))
    path.write_bytes(b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
                     + chunk(b"IDAT", zlib.compress(bytes(rows))) + chunk(b"IEND", b""))
