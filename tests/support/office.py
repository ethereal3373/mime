"""office.py - look into the two Office test documents from outside: what does
Word or Excel really hold now? Through Office's own automation interface, and
only with the windows of scratch/office-test.docx and .xlsx."""

import ctypes
import time
import winreg
from ctypes import wintypes

from tests.support import win32
from tests.support.win32 import user32

WORD_PAGE, WORD_MAIN = "_WwG", "OpusApp"
EXCEL_GRID, EXCEL_EDITOR, EXCEL_MAIN = "EXCEL7", "EXCEL6", "XLMAIN"


class OfficeError(Exception):
    """Word or Excel could not do it (busy, a pop-up open, ...). The message
    is meant for the agent."""


def visible_child(top, name):
    """The visible child window of 'top' with this class, if any."""
    for child in win32.child_windows(top):
        if win32.class_name(child) == name and user32.IsWindowVisible(child):
            return child
    return None


ole32 = ctypes.WinDLL("ole32")
oleaut32 = ctypes.WinDLL("oleaut32")
oleacc = ctypes.WinDLL("oleacc")


class GUID(ctypes.Structure):
    _fields_ = [("Data1", wintypes.DWORD), ("Data2", wintypes.WORD),
                ("Data3", wintypes.WORD), ("Data4", ctypes.c_ubyte * 8)]

    @classmethod
    def parse(cls, text):
        guid = cls()
        ole32.CLSIDFromString(text, ctypes.byref(guid))
        return guid


class _VariantValue(ctypes.Union):
    _fields_ = [("llVal", ctypes.c_longlong), ("lVal", ctypes.c_long), ("boolVal", ctypes.c_short),
                ("ptr", ctypes.c_void_p), ("_size", ctypes.c_void_p * 2)]


class VARIANT(ctypes.Structure):
    _fields_ = [("vt", ctypes.c_ushort), ("r1", ctypes.c_ushort), ("r2", ctypes.c_ushort),
                ("r3", ctypes.c_ushort), ("value", _VariantValue)]


class DISPPARAMS(ctypes.Structure):
    _fields_ = [("rgvarg", ctypes.POINTER(VARIANT)), ("rgdispidNamedArgs", ctypes.POINTER(ctypes.c_long)),
                ("cArgs", ctypes.c_uint), ("cNamedArgs", ctypes.c_uint)]


class EXCEPINFO(ctypes.Structure):
    _fields_ = [("wCode", ctypes.c_ushort), ("wReserved", ctypes.c_ushort),
                ("bstrSource", ctypes.c_void_p), ("bstrDescription", ctypes.c_void_p),
                ("bstrHelpFile", ctypes.c_void_p), ("dwHelpContext", wintypes.DWORD),
                ("pvReserved", ctypes.c_void_p), ("pfnDeferredFillIn", ctypes.c_void_p),
                ("scode", ctypes.c_long)]


ole32.CLSIDFromString.argtypes = [wintypes.LPCWSTR, ctypes.POINTER(GUID)]
ole32.CoInitializeEx.argtypes = [ctypes.c_void_p, wintypes.DWORD]
ole32.CoInitializeEx.restype = ctypes.c_long
oleaut32.SysAllocString.argtypes = [wintypes.LPCWSTR]
oleaut32.SysAllocString.restype = ctypes.c_void_p
oleaut32.SysFreeString.argtypes = [ctypes.c_void_p]
oleaut32.VariantClear.argtypes = [ctypes.POINTER(VARIANT)]
oleacc.AccessibleObjectFromWindow.argtypes = [wintypes.HWND, wintypes.DWORD,
                                              ctypes.POINTER(GUID), ctypes.POINTER(ctypes.c_void_p)]
oleacc.AccessibleObjectFromWindow.restype = ctypes.c_long

IID_IDISPATCH = GUID.parse("{00020400-0000-0000-C000-000000000046}")
IID_NULL = GUID()
OBJID_NATIVEOM = 0xFFFFFFF0          # "the app's own object for this window"
VT_EMPTY, VT_I4, VT_BSTR, VT_DISPATCH, VT_BOOL = 0, 3, 8, 9, 11
DISPATCH_METHOD, DISPATCH_PROPERTYGET = 1, 2
RPC_E_CALL_REJECTED, DISP_E_EXCEPTION = -2147418111, -2147352567

_RELEASE = ctypes.WINFUNCTYPE(ctypes.c_ulong, ctypes.c_void_p)
_GET_IDS = ctypes.WINFUNCTYPE(ctypes.c_long, ctypes.c_void_p, ctypes.POINTER(GUID),
                              ctypes.POINTER(ctypes.c_wchar_p), ctypes.c_uint, wintypes.DWORD,
                              ctypes.POINTER(ctypes.c_long))
_INVOKE = ctypes.WINFUNCTYPE(ctypes.c_long, ctypes.c_void_p, ctypes.c_long, ctypes.POINTER(GUID),
                             wintypes.DWORD, wintypes.WORD, ctypes.POINTER(DISPPARAMS),
                             ctypes.POINTER(VARIANT), ctypes.POINTER(EXCEPINFO),
                             ctypes.POINTER(ctypes.c_uint))


class Dispatch:
    """A minimal late-bound automation object: get a property, call a method."""

    def __init__(self, pointer):
        self.pointer = pointer
        self._vtable = ctypes.cast(pointer, ctypes.POINTER(ctypes.POINTER(ctypes.c_void_p)))[0]

    def release(self):
        if self.pointer:
            _RELEASE(self._vtable[2])(self.pointer)
            self.pointer = None

    def __enter__(self):
        return self

    def __exit__(self, *error):
        self.release()

    def _invoke(self, name, flags, args):
        dispid = ctypes.c_long()
        names = (ctypes.c_wchar_p * 1)(name)
        hr = _GET_IDS(self._vtable[5])(self.pointer, ctypes.byref(IID_NULL), names, 1, 0,
                                       ctypes.byref(dispid))
        if hr < 0:
            raise OfficeError(f"Office doesn't know '{name}' (error {hr & 0xFFFFFFFF:#x}).")
        arguments = (VARIANT * max(len(args), 1))()
        strings = []
        for index, value in enumerate(reversed(args)):    # Office wants them last-first
            slot = arguments[index]
            if isinstance(value, Dispatch):
                slot.vt, slot.value.ptr = VT_DISPATCH, value.pointer   # still ours, not given away
            elif isinstance(value, bool):
                slot.vt, slot.value.boolVal = VT_BOOL, -1 if value else 0
            elif isinstance(value, int):
                slot.vt, slot.value.lVal = VT_I4, value
            else:
                slot.vt, slot.value.ptr = VT_BSTR, oleaut32.SysAllocString(str(value))
                strings.append(slot.value.ptr)
        params = DISPPARAMS(arguments if args else None, None, len(args), 0)
        result, error = VARIANT(), EXCEPINFO()
        try:
            for attempt in range(20):                     # Office says "busy" now and then
                hr = _INVOKE(self._vtable[6])(self.pointer, dispid, ctypes.byref(IID_NULL), 0, flags,
                                              ctypes.byref(params), ctypes.byref(result),
                                              ctypes.byref(error), None)
                if hr != RPC_E_CALL_REJECTED:
                    break
                time.sleep(0.25)
        finally:
            for pointer in strings:
                oleaut32.SysFreeString(pointer)
        if hr == RPC_E_CALL_REJECTED:
            raise OfficeError("Office is busy or showing a pop-up and refused the request. "
                              "Ask the user to look at the app.")
        if hr < 0:
            for pointer in (error.bstrSource, error.bstrDescription, error.bstrHelpFile):
                if pointer:
                    oleaut32.SysFreeString(pointer)
            raise OfficeError(f"Office could not do '{name}' (error {hr & 0xFFFFFFFF:#x}).")
        return self._unwrap(result)

    @staticmethod
    def _unwrap(result):
        kind = result.vt
        if kind == VT_DISPATCH:
            return Dispatch(result.value.ptr) if result.value.ptr else None   # we now own it
        if kind == VT_BSTR:
            value = ctypes.wstring_at(result.value.ptr) if result.value.ptr else ""
        elif kind == VT_I4:
            value = result.value.lVal
        elif kind == VT_BOOL:
            value = result.value.boolVal != 0
        elif kind == 5:                                    # VT_R8, e.g. a number in a cell
            value = ctypes.cast(ctypes.pointer(result.value), ctypes.POINTER(ctypes.c_double))[0]
        elif kind == VT_EMPTY:
            value = None
        else:
            value = f"<value of kind {kind}>"
        oleaut32.VariantClear(ctypes.byref(result))
        return value

    def get(self, name, *args):
        return self._invoke(name, DISPATCH_PROPERTYGET | DISPATCH_METHOD, args)

    def call(self, name, *args):
        return self._invoke(name, DISPATCH_METHOD, args)


class Apartment:
    """COM needs this on the thread that uses it (cheap, and undone after)."""

    def __enter__(self):
        self.started = ole32.CoInitializeEx(None, 0x2) >= 0    # COINIT_APARTMENTTHREADED
        return self

    def __exit__(self, *error):
        if self.started:
            ole32.CoUninitialize()


def window_object(control):
    """Office's own object for exactly this window (Word: its Window object;
    Excel: its Window object). Must be used inside an Apartment."""
    pointer = ctypes.c_void_p()
    hr = oleacc.AccessibleObjectFromWindow(control, OBJID_NATIVEOM, ctypes.byref(IID_IDISPATCH),
                                           ctypes.byref(pointer))
    if hr < 0 or not pointer.value:
        raise OfficeError("Office did not hand over this window's document "
                          f"(error {hr & 0xFFFFFFFF:#x}).")
    return Dispatch(pointer.value)


# --- the test documents ---------------------------------------------------------------
def office_installed():
    for exe in ("winword.exe", "excel.exe"):
        try:
            winreg.CloseKey(winreg.OpenKey(winreg.HKEY_LOCAL_MACHINE,
                                           rf"SOFTWARE\Microsoft\Windows\CurrentVersion\App Paths\{exe}"))
        except OSError:
            return False
    return True


def find(class_name):
    return next((h for h in win32.top_level_windows()
                 if win32.class_name(h) == class_name and "office-test" in win32.window_text(h)), None)


def word_text(page):
    with Apartment(), window_object(page) as window, window.get("Document") as doc, \
            doc.get("Content") as content:
        return content.get("Text")


def word_caret_to_start(page):
    with Apartment(), window_object(page) as window, window.get("Selection") as selection:
        selection.call("HomeKey", 6)                       # 6 = the start of the document


def excel_cell(grid, address, select=False, clear=False):
    with Apartment(), window_object(grid) as window, window.get("ActiveSheet") as sheet, \
            sheet.get("Range", address) as cell:
        if clear:
            cell.call("ClearContents")
        if select:
            cell.call("Select")
        return cell.get("Value2")


def excel_active(grid):
    with Apartment(), window_object(grid) as window, window.get("ActiveCell") as cell:
        return cell.get("Address")


def excel_cell_at(grid, sx, sy):
    with Apartment(), window_object(grid) as window, window.call("RangeFromPoint", sx, sy) as cell:
        return cell.get("Address").replace("$", "")


def point_where(control, test):
    """Search the control for a screen point whose RangeFromPoint passes test(found)."""
    left, top, right, bottom = win32.window_rect(control)
    with Apartment(), window_object(control) as window:
        for y in range(top + 5, min(bottom, top + 300), 5):
            for x in range(left + 20, right - 20, 8):
                found = window.call("RangeFromPoint", x, y)
                if found is None:
                    continue
                with found:
                    if test(found):
                        return x, y
    return None
