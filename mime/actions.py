"""
actions.py - what the agent can do, using only the methods that passed the
guard in Stage 1 (see docs/stage-1-summary.md):

  list_windows   - the windows the user allowed (nothing else is shown)
  screenshot     - PrintWindow, returned as PNG bytes (never saved to disk)
  click          - posted mouse-button messages to the control under the point
  type_text      - EM_REPLACESEL into a text field (Windows copies the text);
                   in Excel character messages, in Word one request through
                   Office's automation interface (see office.py)
  scroll         - posted scroll-bar or mouse-wheel messages
  press_keys     - posted key messages; with Ctrl/Shift the target thread
                   briefly *believes* they are held down (shared key state)

Every action:
  1. asks safety.check() - window allowed? stop hotkey not pressed?
  2. refuses with NotPossible what can't be done in the background
     (minimized windows, Chromium/Electron windows, Alt/Win shortcuts...)
  3. runs inside the Guard. If the guard sees the TOOL break a rule (fake
     input, the target coming to the front), everything is STOPPED.

There is NO fallback to real mouse or keyboard input anywhere.

Coordinates: x, y are pixels from the top-left corner of the window, exactly
as in the window's screenshot.
"""

import ctypes
import struct
import time
import zlib
from ctypes import wintypes

from . import office, win32
from .guard import Guard, _GUITHREADINFO
from .monitors import Mover, MoveError, agent_monitor
from .safety import Safety, Stopped
from .win32 import user32, gdi32, kernel32


# The virtual screen is optional: without it, Claude works in the window where it is.
NOT_MOVED = ("Not moved: there is no agent screen here (the virtual screen is optional). That is fine: go on with the "
             "window where it is, all other tools work there. The user may be using it, so tell them once which "
             "window you work in.")


class NotPossible(Exception):
    """This action can't be done in the background (no real-input fallback)."""


class Violation(Exception):
    """The guard caught the tool breaking a rule; everything is now stopped."""


GA_ROOTOWNER = 3
LSFW_LOCK, LSFW_UNLOCK = 1, 2   # LockSetForegroundWindow
NOT_PREPARED = ("This window could not be made ready for background input (Windows refused), so a "
                "click or key there could bring it to the front.")

CHROMIUM_CLASSES = {"Chrome_WidgetWin_0", "Chrome_WidgetWin_1", "Chrome_RenderWidgetHostHWND"}

# Keys press_keys understands, name -> virtual-key code.
KEY_CODES = {
    "enter": 0x0D, "return": 0x0D, "tab": 0x09, "escape": 0x1B, "esc": 0x1B,
    "backspace": 0x08, "delete": 0x2E, "del": 0x2E, "insert": 0x2D, "space": 0x20,
    "home": 0x24, "end": 0x23, "pageup": 0x21, "pagedown": 0x22,
    "left": 0x25, "up": 0x26, "right": 0x27, "down": 0x28,
    **{f"f{n}": 0x6F + n for n in range(1, 13)},
    **{chr(c): c for c in range(ord("0"), ord("9") + 1)},
    **{chr(c).lower(): c for c in range(ord("A"), ord("Z") + 1)},
}
VK_SHIFT, VK_CONTROL = 0x10, 0x11
EXTENDED_KEYS = {0x2D, 0x2E, 0x24, 0x23, 0x21, 0x22, 0x25, 0x26, 0x27, 0x28}


def is_text_field(hwnd):
    """Edit, RichEdit20W, RICHEDIT50W, RichEditD2DPT (Notepad)... all contain 'edit'."""
    return "edit" in win32.class_name(hwnd).lower()


def is_inside(child, parent):
    return child == parent or user32.IsChild(parent, child)


class Activity:
    """The agent's last action and where it happened (screen pixels), so the
    preview can draw the agent's cursor there. Nothing else is kept."""

    def __init__(self):
        self.latest = None          # (what, x, y, time) - replaced as a whole
        self.listeners = []         # called after each action (the preview speeds up)

    def record(self, what, x, y):
        self.latest = (what, int(x), int(y), time.monotonic())
        for listener in list(self.listeners):
            listener()


def center_of(hwnd):
    left, top, right, bottom = win32.window_rect(hwnd)
    return (left + right) // 2, (top + bottom) // 2


class Actions:
    def __init__(self, safety: Safety, mover: Mover | None = None, activity: Activity | None = None):
        self.safety = safety
        self.mover = mover or Mover()
        self.activity = activity or Activity()
        # AttachThreadInput (used by press_keys) needs our thread to have a
        # message queue; any PeekMessage call creates one.
        msg = wintypes.MSG()
        user32.PeekMessageW(ctypes.byref(msg), None, 0, 0, 0)

    # --- shared checks ------------------------------------------------------------
    def _prepare(self, hwnd, needs_input=True):
        self.safety.check(hwnd)
        if user32.IsIconic(hwnd):
            raise NotPossible("The window is minimized. Minimized windows can't be seen or "
                              "used in the background; the user must restore it.")
        if needs_input and self._is_chromium(hwnd):
            raise NotPossible("This is a Chromium/Electron window (Chrome, Edge, VS Code...). "
                              "They come to the front or ignore background clicks and typing, so "
                              "this is not possible in the background. Reading and screenshots work.")

    @staticmethod
    def _is_chromium(hwnd):
        return win32.class_name(hwnd) in CHROMIUM_CLASSES

    def _make_active_quietly(self, hwnd):
        """Make hwnd its own program's active window WITHOUT bringing it forward.

        Each program remembers which of its windows is "active"; when the user
        switches to another program, that is cleared. A click (or key) into a
        text field makes the field take the keyboard focus, which activates its
        window - and a program activating itself is allowed to take the front.
        So Mime does the activating first, on the program's behalf: it shares
        the program's input state for a moment (AttachThreadInput) and calls
        SetActiveWindow. Mime itself has no right to the front, so Windows
        keeps the window in the background (measured: docs/STEP_LOG.md).

        Windows then announces "a window came to the front" although none did,
        so this runs BEFORE the guard starts, with its own check: if the front
        window changed anyway, everything stops.

        One exception: a program started by the app in front may take the front
        ONCE - and Mime is started by Claude Code, which Claude's own app may
        have started while it was in front. So Mime locks the front for these
        few milliseconds (LockSetForegroundWindow, which only works while Mime
        holds that right, and gives it up); without the right the lock simply
        fails and the step is quiet anyway."""
        their_thread, _ = win32.thread_and_process(hwnd)
        info = _GUITHREADINFO()
        info.cbSize = ctypes.sizeof(info)

        def active_here():
            if not user32.GetGUIThreadInfo(their_thread, ctypes.byref(info)) or not info.hwndActive:
                return False
            # the window itself, or one of its own dialogs, is active
            return info.hwndActive == hwnd or user32.GetAncestor(info.hwndActive, GA_ROOTOWNER) == hwnd

        if active_here():
            return
        front = user32.GetForegroundWindow()
        our_thread = kernel32.GetCurrentThreadId()
        locked = user32.LockSetForegroundWindow(LSFW_LOCK)
        try:
            if not user32.AttachThreadInput(our_thread, their_thread, True):
                raise NotPossible(NOT_PREPARED)
            try:
                user32.SetActiveWindow(hwnd)
            finally:
                user32.AttachThreadInput(our_thread, their_thread, False)
        finally:
            if locked:
                user32.LockSetForegroundWindow(LSFW_UNLOCK)
        time.sleep(0.05)
        if user32.GetForegroundWindow() != front:
            self.safety.stop("because preparing a window brought it to the front")
            raise Violation("Preparing the window for background input brought it to the front. "
                            "Everything is STOPPED.")
        if not active_here():
            raise NotPossible(NOT_PREPARED)

    def _guarded(self, hwnd, action, prepare_input=True):
        """Run 'action' inside the Guard; stop everything on a tool violation.
        prepare_input: first make the window active inside its own program,
        quietly (see _make_active_quietly); not needed to move a window."""
        if prepare_input:
            self._make_active_quietly(hwnd)
        with Guard(hwnd) as guard:
            result = action()
        if guard.tool_violations:
            self.safety.stop("because the guard caught a rule break")
            raise Violation("The guard caught this action breaking the rules ("
                            + "; ".join(guard.tool_violations) + "). Everything is STOPPED.")
        return result, guard.summary()

    def _to_screen(self, hwnd, x, y):
        left, top, right, bottom = win32.window_rect(hwnd)
        if not (0 <= x < right - left and 0 <= y < bottom - top):
            raise ValueError(f"({x}, {y}) is outside the window ({right - left} x {bottom - top}).")
        return left + x, top + y

    def _focused_control(self, hwnd):
        """The control that has keyboard focus inside hwnd's thread, if any."""
        info = _GUITHREADINFO()
        info.cbSize = ctypes.sizeof(info)
        thread, _ = win32.thread_and_process(hwnd)
        if user32.GetGUIThreadInfo(thread, ctypes.byref(info)) and info.hwndFocus:
            if is_inside(info.hwndFocus, hwnd):
                return info.hwndFocus
        return None

    # --- list_windows -------------------------------------------------------------
    def list_windows(self):
        windows = []
        for hwnd in self.safety.allowed_windows():
            left, top, right, bottom = win32.window_rect(hwnd)
            windows.append({
                "window_id": int(hwnd),
                "title": win32.window_text(hwnd),
                "program": win32.process_name(win32.thread_and_process(hwnd)[1]),
                "x": left, "y": top, "width": right - left, "height": bottom - top,
                "minimized": bool(user32.IsIconic(hwnd)),
                "on_agent_screen": self.mover.is_moved(hwnd),
                "input": "not possible (Chromium/Electron: read and screenshot only)"
                         if self._is_chromium(hwnd) else "background messages",
            })
        return windows

    # --- screenshot -----------------------------------------------------------------
    def screenshot(self, hwnd):
        """Return (png_bytes, width, height). Kept in memory, never saved."""
        self._prepare(hwnd, needs_input=False)
        pixels, width, height = capture_pixels(hwnd)
        return encode_png(pixels, width, height), width, height

    # --- click -------------------------------------------------------------------------
    def click(self, hwnd, x, y, button="left", double=False):
        self._prepare(hwnd)
        sx, sy = self._to_screen(hwnd, x, y)
        control, cx, cy = win32.deepest_child_at(hwnd, sx, sy)
        if win32.class_name(control) in CHROMIUM_CLASSES:
            raise NotPossible("That point is a Chromium/Electron area; not possible in the background.")
        self._refuse_office_link(hwnd, control, sx, sy)
        if button == "left":
            down, up, flag = win32.WM_LBUTTONDOWN, win32.WM_LBUTTONUP, win32.MK_LBUTTON
        elif button == "right":
            down, up, flag = win32.WM_RBUTTONDOWN, win32.WM_RBUTTONUP, win32.MK_RBUTTON
        else:
            raise ValueError("button must be 'left' or 'right'")
        point = win32.make_lparam(cx, cy)

        def do():
            win32.post_message(control, down, flag, point)
            win32.post_message(control, up, 0, point)
            if double:
                win32.post_message(control, win32.WM_LBUTTONDBLCLK, flag, point)
                win32.post_message(control, up, 0, point)
            time.sleep(0.2)

        _, guard = self._guarded(hwnd, do)
        what = "double-click" if double else f"{button} click"
        self.activity.record(what, sx, sy)
        return f"{what} sent to a '{win32.class_name(control)}' control at ({x}, {y}). {guard}"

    # --- type_text ---------------------------------------------------------------------
    def type_text(self, hwnd, text, x=None, y=None, replace_all=False):
        self._prepare(hwnd)
        kind = office.kind_of(hwnd)
        if kind:
            return self._type_in_office(hwnd, kind, text, x, y, replace_all)
        if x is not None and y is not None:
            sx, sy = self._to_screen(hwnd, x, y)
            field, cx, cy = win32.deepest_child_at(hwnd, sx, sy)
            if not is_text_field(field):
                raise NotPossible(f"The control at ({x}, {y}) is a '{win32.class_name(field)}', not a "
                                  "text field. Typing into it is not possible in the background.")
        else:
            field = self._focused_control(hwnd)
            if not (field and is_text_field(field)):
                fields = [c for c in win32.child_windows(hwnd)
                          if is_text_field(c) and user32.IsWindowVisible(c)]
                if len(fields) != 1:
                    raise NotPossible("Can't tell which text field to type into "
                                      f"({len(fields)} found). Give x and y of the field.")
                field = fields[0]
        text = text.replace("\r\n", "\n").replace("\n", "\r\n")
        buffer = ctypes.create_unicode_buffer(text)

        def do():
            if x is not None and y is not None:   # put the caret where the agent pointed
                point = win32.make_lparam(cx, cy)
                win32.post_message(field, win32.WM_LBUTTONDOWN, win32.MK_LBUTTON, point)
                win32.post_message(field, win32.WM_LBUTTONUP, 0, point)
                time.sleep(0.2)
            if replace_all:
                win32.send_message(field, win32.EM_SETSEL, 0, -1)
            if win32.send_message(field, win32.EM_REPLACESEL, 1, ctypes.addressof(buffer)) is None:
                raise NotPossible("The app did not answer (it may be frozen).")
            time.sleep(0.2)
            return win32.send_message(field, win32.WM_GETTEXTLENGTH)

        length, guard = self._guarded(hwnd, do)
        self.activity.record("type", *((sx, sy) if x is not None and y is not None else center_of(field)))
        return (f"Typed {len(text)} characters into a '{win32.class_name(field)}' field "
                f"(field now holds {length} characters). {guard}")

    # --- scroll ---------------------------------------------------------------------------
    def scroll(self, hwnd, x, y, direction="down", amount=3):
        self._prepare(hwnd)
        if direction not in ("up", "down"):
            raise ValueError("direction must be 'up' or 'down'")
        amount = max(1, min(int(amount), 50))
        sx, sy = self._to_screen(hwnd, x, y)
        control, cx, cy = win32.deepest_child_at(hwnd, sx, sy)
        if win32.class_name(control) in CHROMIUM_CLASSES:
            raise NotPossible("That point is a Chromium/Electron area; not possible in the background.")

        def do():
            if is_text_field(control):        # text fields: scroll-bar messages (tested in Notepad)
                code = win32.SB_LINEDOWN if direction == "down" else win32.SB_LINEUP
                for _ in range(amount * 3):
                    win32.post_message(control, win32.WM_VSCROLL, code, 0)
            else:                             # lists etc.: mouse wheel (tested in Explorer)
                delta = -win32.WHEEL_DELTA if direction == "down" else win32.WHEEL_DELTA
                for _ in range(amount):
                    win32.post_message(control, win32.WM_MOUSEWHEEL, (delta & 0xFFFF) << 16,
                                       win32.make_lparam(sx, sy))
                    time.sleep(0.03)
            time.sleep(0.2)

        _, guard = self._guarded(hwnd, do)
        self.activity.record(f"scroll {direction}", sx, sy)
        return f"Scrolled {direction} by {amount} in a '{win32.class_name(control)}' control. {guard}"

    # --- press_keys ---------------------------------------------------------------------------
    @staticmethod
    def _refuse_office_link(hwnd, control, sx, sy):
        """Clicking a link in Excel opens it and Office's warning comes to the
        front (docs/office-spike.md), so links are never clicked. Word opens a
        link only on Ctrl+click, unless the person changed that setting."""
        name = win32.class_name(control)
        try:
            if name == office.WORD_PAGE:
                if office.word_plain_click_opens_links(control):
                    raise NotPossible(office.WORD_LINK_SETTING_REFUSAL)
            elif name == office.EXCEL_GRID and office.link_at(hwnd, control, sx, sy):
                raise NotPossible(office.LINK_REFUSAL)
        except office.OfficeError as error:
            raise NotPossible(str(error)) from error

    def _type_in_office(self, hwnd, kind, text, x, y, replace_all):
        """Word: Word types the text itself. Excel: characters into the
        selected cell, Enter/Tab to its cell editor (see office.py)."""
        wanted = office.WORD_PAGE if kind == "word" else office.EXCEL_GRID
        place = "Word's page" if kind == "word" else "Excel's grid of cells"
        if kind == "word" and replace_all:
            raise NotPossible("replace_all is not available in Word. Click where the text should "
                              "go and type there.")
        if x is not None and y is not None:
            sx, sy = self._to_screen(hwnd, x, y)
            target, cx, cy = win32.deepest_child_at(hwnd, sx, sy)
            if win32.class_name(target) != wanted:
                raise NotPossible(f"({x}, {y}) is not on {place} (it is a "
                                  f"'{win32.class_name(target)}'). Give a point on {place}, or "
                                  "leave x and y out to type where the cursor is.")
            self._refuse_office_link(hwnd, target, sx, sy)   # typing there clicks first
        else:
            target = office.visible_child(hwnd, wanted)
            if not target:
                raise NotPossible(f"Can't find {place} in this window.")
            sx, sy = center_of(target)

        def do():
            if x is not None and y is not None:   # click first: puts the cursor / selects the cell
                point = win32.make_lparam(cx, cy)
                win32.post_message(target, win32.WM_LBUTTONDOWN, win32.MK_LBUTTON, point)
                win32.post_message(target, win32.WM_LBUTTONUP, 0, point)
                time.sleep(0.3)
            if kind == "word":
                return office.word_type(hwnd, target, text)
            office.excel_type(hwnd, target, text)
            return None

        try:
            moved, guard = self._guarded(hwnd, do)
        except office.OfficeError as error:
            raise NotPossible(str(error)) from error
        self.activity.record("type", sx, sy)
        if kind == "word":
            return (f"Word typed {moved} characters at its cursor ({len(text)} sent; a new line "
                    f"starts a new paragraph). {guard}")
        return (f"Typed {len(text)} characters into Excel's selected cell; every edit was "
                f"finished with Enter (a tab moves right, a new line moves down). {guard}")

    def press_keys(self, hwnd, keys, x=None, y=None):
        """keys like 'enter', 'f2', 'ctrl+s', 'ctrl+shift+z'. No Alt, no Windows key."""
        self._prepare(hwnd)
        parts = [p.strip().lower() for p in keys.split("+") if p.strip()]
        if not parts:
            raise ValueError("no keys given")
        modifiers, key = parts[:-1], parts[-1]
        for modifier in modifiers:
            if modifier in ("alt", "win", "windows", "meta"):
                raise NotPossible(f"'{modifier}' shortcuts are not possible in the background "
                                  "(Alt opens menus and can bring the app to the front).")
            if modifier not in ("ctrl", "control", "shift"):
                raise ValueError(f"unknown modifier '{modifier}'")
        if key not in KEY_CODES:
            raise ValueError(f"unknown key '{key}'")
        vk = KEY_CODES[key]
        held = [VK_CONTROL if m in ("ctrl", "control") else VK_SHIFT for m in modifiers]

        kind = office.kind_of(hwnd)
        if kind == "word":
            raise NotPossible("Word ignores keys sent in the background. Use type_text for text, "
                              "and click the buttons on the ribbon or the title bar (Save, Undo...) "
                              "for commands.")
        if kind == "excel" and held:
            raise NotPossible("Excel ignores Ctrl and Shift shortcuts sent in the background. Click "
                              "the buttons on the ribbon or the title bar (Save, Undo...) instead.")
        if kind == "excel" and vk in (office.VK_RETURN, office.VK_TAB):
            grid = office.visible_child(hwnd, office.EXCEL_GRID)
            if grid:
                try:
                    _, guard = self._guarded(hwnd, lambda: office.excel_enter(hwnd, grid, vk))
                except office.OfficeError as error:
                    raise NotPossible(str(error)) from error
                self.activity.record(keys, *center_of(grid))
                return f"Pressed {keys} in Excel (it finishes a cell edit, if one is open). {guard}"

        if x is not None and y is not None:
            target, _, _ = win32.deepest_child_at(hwnd, *self._to_screen(hwnd, x, y))
        else:
            target = self._focused_control(hwnd) or hwnd
        if win32.class_name(target) in CHROMIUM_CLASSES:
            raise NotPossible("That is a Chromium/Electron area; not possible in the background.")

        scan = user32.MapVirtualKeyW(vk, 0)   # 0 = MAPVK_VK_TO_VSC
        extended = (1 << 24) if vk in EXTENDED_KEYS else 0
        down_lparam = 1 | (scan << 16) | extended
        up_lparam = down_lparam | (1 << 30) | (1 << 31)

        def do():
            if not held:
                win32.post_message(target, win32.WM_KEYDOWN, vk, down_lparam)
                win32.post_message(target, win32.WM_KEYUP, vk, up_lparam)
                time.sleep(0.3)
                return
            # Share the "which keys are down" table with the TARGET's thread only,
            # mark Ctrl/Shift as down, post the key, wait, put everything back.
            their_thread, _ = win32.thread_and_process(hwnd)
            our_thread = kernel32.GetCurrentThreadId()
            if not user32.AttachThreadInput(our_thread, their_thread, True):
                raise NotPossible("Could not share the key state with the app.")
            try:
                saved = (ctypes.c_ubyte * 256)()
                user32.GetKeyboardState(saved)
                changed = (ctypes.c_ubyte * 256)(*saved)
                for code in held:
                    changed[code] = 0x80
                user32.SetKeyboardState(changed)
                try:
                    win32.post_message(target, win32.WM_KEYDOWN, vk, down_lparam)
                    win32.post_message(target, win32.WM_KEYUP, vk, up_lparam)
                    time.sleep(0.6)   # the app handles it while the keys "are down"
                finally:
                    user32.SetKeyboardState(saved)
            finally:
                user32.AttachThreadInput(our_thread, their_thread, False)

        _, guard = self._guarded(hwnd, do)
        self.activity.record(keys, *center_of(target))
        return f"Pressed {keys} in a '{win32.class_name(target)}' control. {guard}"


    # --- the agent's screen (Stage 3) ------------------------------------------------
    def move_to_agent_screen(self, hwnd):
        self.safety.check(hwnd)
        monitor = agent_monitor(self.safety.config_path)
        if monitor is None:
            return NOT_MOVED                     # not an error: Claude would stop there
        try:
            message, guard = self._guarded(hwnd, lambda: self.mover.move_to(hwnd, monitor),
                                          prepare_input=False)
        except MoveError as error:
            raise NotPossible(str(error)) from error
        return f"{message} {guard}"

    def move_back(self, hwnd):
        self.safety.check(hwnd)
        message, guard = self._guarded(hwnd, lambda: self.mover.move_back(hwnd), prepare_input=False)
        return f"{message} {guard}"


def capture_pixels(hwnd):
    """PrintWindow -> (raw 32-bit BGRA pixels, width, height), in memory only."""
    left, top, right, bottom = win32.window_rect(hwnd)
    width, height = right - left, bottom - top
    screen_dc = user32.GetDC(None)
    memory_dc = gdi32.CreateCompatibleDC(screen_dc)
    bitmap = gdi32.CreateCompatibleBitmap(screen_dc, width, height)
    old = gdi32.SelectObject(memory_dc, bitmap)
    try:
        PW_RENDERFULLCONTENT = 2      # needed for DirectX-drawn apps
        if not user32.PrintWindow(hwnd, memory_dc, PW_RENDERFULLCONTENT):
            raise NotPossible("PrintWindow failed for this window.")
        header = struct.pack("<IiiHHIIiiII", 40, width, -height, 1, 32, 0, 0, 0, 0, 0, 0)
        pixels = ctypes.create_string_buffer(width * height * 4)
        gdi32.GetDIBits(memory_dc, bitmap, 0, height, pixels, header, 0)
    finally:
        gdi32.SelectObject(memory_dc, old)
        gdi32.DeleteObject(bitmap)
        gdi32.DeleteDC(memory_dc)
        user32.ReleaseDC(None, screen_dc)
    return pixels.raw, width, height


def encode_png(bgra, width, height):
    """Turn raw 32-bit BGRA pixels into PNG bytes (pure Python + zlib)."""
    rgb = bytearray(width * height * 3)
    rgb[0::3] = bgra[2::4]   # red
    rgb[1::3] = bgra[1::4]   # green
    rgb[2::3] = bgra[0::4]   # blue
    stride = width * 3
    rows = b"".join(b"\x00" + rgb[i * stride:(i + 1) * stride] for i in range(height))

    def chunk(kind, data):
        return (struct.pack(">I", len(data)) + kind + data
                + struct.pack(">I", zlib.crc32(kind + data) & 0xFFFFFFFF))

    return (b"\x89PNG\r\n\x1a\n"
            + chunk(b"IHDR", struct.pack(">IIBBBBB", width, height, 8, 2, 0, 0, 0))
            + chunk(b"IDAT", zlib.compress(rows, 6))
            + chunk(b"IEND", b""))
