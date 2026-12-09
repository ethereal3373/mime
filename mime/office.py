"""
office.py - typing in Microsoft Word and Excel (see docs/office-spike.md).

Word and Excel react to background clicks and scrolling like any other app,
but typing needs special handling:

  Excel  Characters sent to the grid ('EXCEL7') start editing the cell. Excel
         then treats a hidden cell editor ('EXCEL6') as having the keyboard,
         and Enter (or Tab) must go THERE to finish the edit. Window messages
         only, like the rest of Mime.

  Word   A Word window in the background ignores every keyboard message. So
         Mime asks Word itself to type, through Office's automation
         interface, with ONE narrow request: "type this text where this
         window's cursor is". Windows hands over the object of exactly one
         window (AccessibleObjectFromWindow on the allowed window's page), so
         Mime can only ever reach that document. Nothing else of the
         interface is used: no macros, no files, no other documents.

The automation interface is reached with plain ctypes (IDispatch), so Mime
keeps zero outside dependencies.
"""

import ctypes
import time
from ctypes import wintypes

from . import win32
from .guard import _GUITHREADINFO
from .win32 import user32

WORD_PAGE, WORD_MAIN = "_WwG", "OpusApp"
EXCEL_GRID, EXCEL_EDITOR, EXCEL_MAIN = "EXCEL7", "EXCEL6", "XLMAIN"
WM_CHAR, WM_KEYDOWN, WM_KEYUP = 0x0102, 0x0100, 0x0101
VK_RETURN, VK_TAB = 0x0D, 0x09


class OfficeError(Exception):
    """Word or Excel could not do it (busy, a pop-up open, ...). The message
    is meant for the agent."""


def visible_child(top, name):
    """The visible child window of 'top' with this class, if any."""
    for child in win32.child_windows(top):
        if win32.class_name(child) == name and user32.IsWindowVisible(child):
            return child
    return None


def kind_of(top):
    """'word', 'excel' or None, from the main window's class."""
    name = win32.class_name(top)
    return "word" if name == WORD_MAIN else "excel" if name == EXCEL_MAIN else None


def check_not_blocked(top):
    """A pop-up of the app (sign-in, a message...) disables its main window;
    then nothing can be done until the user closes it."""
    if not user32.IsWindowEnabled(top):
        raise OfficeError("Office is showing a pop-up for this window (for example a sign-in or "
                          "a message), so it can't be used right now. Ask the user to look at "
                          "the app and close the pop-up; Mime never touches it.")


def keyboard_control(top):
    """The control the app itself treats as having the keyboard. This is the
    app's own bookkeeping, not the real focus: it doesn't move anything."""
    info = _GUITHREADINFO()
    info.cbSize = ctypes.sizeof(info)
    if user32.GetGUIThreadInfo(win32.thread_and_process(top)[0], ctypes.byref(info)):
        return info.hwndFocus or None
    return None


# --- Excel: window messages -------------------------------------------------------
def _post_key(hwnd, vk):
    scan = user32.MapVirtualKeyW(vk, 0)
    win32.post_message(hwnd, WM_KEYDOWN, vk, 1 | (scan << 16))
    win32.post_message(hwnd, WM_KEYUP, vk, 1 | (scan << 16) | (3 << 30))


def _excel_finish(top, grid, vk):
    """Send Enter/Tab to the cell editor if a cell is being edited (else to the grid)."""
    time.sleep(0.25)                                 # let Excel handle the characters first
    control = keyboard_control(top)
    editing = control and win32.class_name(control) == EXCEL_EDITOR
    _post_key(control if editing else grid, vk)
    time.sleep(0.25)


def excel_type(top, grid, text):
    """Type into the selected cell. A tab finishes the cell and moves right,
    a new line finishes it and moves down. At the end, an open edit is always
    finished with Enter: while a cell is being edited Excel is stuck."""
    check_not_blocked(top)
    text = text.replace("\r\n", "\n").replace("\r", "\n")
    pending = False                                   # characters typed since the last Enter/Tab
    for ch in text:
        if ch in "\n\t":
            _excel_finish(top, grid, VK_RETURN if ch == "\n" else VK_TAB)
            pending = False
        else:
            win32.post_message(grid, WM_CHAR, ord(ch), 1)
            pending = True
            time.sleep(0.01)
    if pending:
        _excel_finish(top, grid, VK_RETURN)
    time.sleep(0.2)
    control = keyboard_control(top)
    if control and win32.class_name(control) == EXCEL_EDITOR:
        raise OfficeError("Excel did not finish editing the cell. Ask the user to look at it.")


def excel_enter(top, grid, vk=VK_RETURN):
    """Enter (or Tab) in Excel: finishes an open cell edit, else moves the selection."""
    check_not_blocked(top)
    _excel_finish(top, grid, vk)


# --- Word: one request through Office's automation interface ---------------------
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


LINK_REFUSAL = ("That spot holds a link. Clicking it would open the link, and Office would show "
                "a security warning and come to the front, so Mime never clicks links in Excel. "
                "Select the cell with the arrow keys instead.")


WORD_LINK_SETTING_REFUSAL = (
    "In this Word, a plain click opens links (the setting \"Use Ctrl+Click to follow "
    "hyperlink\" is off), and Office would come to the front. So Mime doesn't click on the "
    "page here. Ask the user to switch that setting back on (File > Options > Advanced).")


def word_plain_click_opens_links(page):
    """Word opens a link only with Ctrl+click (unless the person changed that),
    and Mime never holds Ctrl while clicking. Finding the link under one exact
    point is not reliable in Word (a link holds its hidden address as text), so
    Mime checks the setting instead."""
    with Apartment(), window_object(page) as window, window.get("Application") as app, \
            app.get("Options") as options:
        return not options.get("CtrlClickHyperlinkToOpen")


def _has_link(found, kind):
    """Excel: found is what RangeFromPoint returned (a cell, or a shape)."""
    try:
        with found.get("Hyperlinks") as links:
            if links.get("Count") > 0:
                return True
        if kind == "excel":
            formula = found.get("Formula")
            return isinstance(formula, str) and "HYPERLINK(" in formula.upper()
        return False
    except OfficeError:                          # a shape or picture: it has one Hyperlink, or none
        try:
            link = found.get("Hyperlink")
        except OfficeError:
            return False
        if link is None:
            return False
        with link:
            return bool(link.get("Address") or link.get("SubAddress"))


def link_at(top, control, screen_x, screen_y):
    """Excel: True if the point is on a cell (or shape) with a link."""
    kind = kind_of(top)
    check_not_blocked(top)
    with Apartment(), window_object(control) as window:
        found = window.call("RangeFromPoint", screen_x, screen_y)
        if found is None:
            return False
        with found:
            return _has_link(found, kind)


def word_type(top, page, text):
    """Ask Word to type 'text' at this window's cursor. Returns how far the
    cursor moved (the number of characters Word inserted)."""
    check_not_blocked(top)
    text = text.replace("\r\n", "\n").replace("\n", "\r")    # Word: \r starts a new paragraph
    with Apartment(), window_object(page) as window, window.get("Selection") as selection:
        before = selection.get("Start")
        selection.call("TypeText", text)
        return selection.get("Start") - before
