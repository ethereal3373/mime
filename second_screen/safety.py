"""
safety.py - WHICH windows the agent may touch, and the STOP button.

Rules (from the project's hard rules):
  - The agent may only touch windows the user explicitly allowed.
  - There is a stop hotkey.

How the user allows a window:
  1. Hotkey Ctrl+Alt+F11 while that window is in front -> allowed
     (press again on the same window -> not allowed any more).
     A short "ding" confirms.
  2. Or a rule in config.json (only the user edits this file; it lives in
     the folder %LOCALAPPDATA%/second-screen, see paths.py), e.g.
        {"allow": [{"program": "notepad.exe", "title_contains": "test.txt"}]}
     A window is allowed if its program AND (optionally) title match a rule.

Programs that can NEVER be allowed (BLOCKED_PROGRAMS, below): terminals,
File Explorer, Task Manager, Claude Code itself, password managers... In
those, typing a line or clicking a button can start any program or change
the system, which would get around Claude Code's own permission prompts.
Neither config.json nor Ctrl+Alt+F11 can allow them (the hotkey plays the
"refused" sound). A window whose program can't be read is refused too.

How the user stops everything:
  Hotkey Ctrl+Alt+F12 -> every action is refused from then on, until the
  tool is restarted. (Deliberately no "resume" key: no accidental restart.)

The agent can NOT change any of this: there is no tool for it.
"""

import ctypes
import json
import os
import sys
import threading
from ctypes import wintypes
from pathlib import Path

from . import paths, win32
from .win32 import user32, kernel32

MOD_ALT, MOD_CONTROL, MOD_NOREPEAT = 0x0001, 0x0002, 0x4000
VK_F10, VK_F11, VK_F12 = 0x79, 0x7A, 0x7B
HOTKEY_STOP, HOTKEY_ALLOW, HOTKEY_PREVIEW = 1, 2, 3
GA_ROOT = 2
BEEP_OK, BEEP_STOP, BEEP_REMOVED = 0x00000000, 0x00000010, 0x00000040


# Windows the agent may never use, whatever the user allows (security review,
# finding 2). Lower-case program file names.
BLOCKED_PROGRAMS = {
    # terminals and script hosts: typing a line runs it
    "cmd.exe", "powershell.exe", "pwsh.exe", "powershell_ise.exe", "windowsterminal.exe", "wt.exe",
    "openconsole.exe", "conhost.exe", "wsl.exe", "wslhost.exe", "bash.exe", "mintty.exe",
    "putty.exe", "python.exe", "pythonw.exe", "py.exe", "pyw.exe",
    # Windows' own control centers: they start programs or change the system
    "explorer.exe", "taskmgr.exe", "regedit.exe", "regedt32.exe", "mmc.exe", "control.exe",
    "rundll32.exe", "systemsettings.exe", "msconfig.exe", "mstsc.exe", "sudo.exe",
    "consent.exe", "credentialuibroker.exe",
    # Claude itself: the agent could answer its own permission prompts
    "claude.exe",
    # editors with a built-in terminal
    "code.exe", "code - insiders.exe", "cursor.exe", "windsurf.exe",
    # password managers
    "keepass.exe", "keepassxc.exe", "1password.exe", "bitwarden.exe", "dashlane.exe",
    "nordpass.exe", "enpass.exe", "roboform.exe",
}


def is_blocked_program(program):
    """True if this program may never be used by the agent ('?' = unknown -> blocked)."""
    program = program.lower().strip()
    return program in BLOCKED_PROGRAMS or program in ("", "?")


def program_of(hwnd):
    return win32.process_name(win32.thread_and_process(hwnd)[1]).lower()


class NotAllowed(Exception):
    """The window is not on the allow-list (or is gone)."""


class Stopped(Exception):
    """The user pressed the stop hotkey."""


class Safety:
    def __init__(self, config_path=None):
        self.config_path = Path(config_path) if config_path else paths.config_path()
        self.rules = self._load_rules()
        self.hotkey_allowed = set()          # window handles allowed with Ctrl+Alt+F11
        self.stopped = threading.Event()
        self.lock = threading.Lock()
        self.hotkey_status = "not started"
        self.on_stop = []                    # things to do when stopped (e.g. put windows back)

    # --- config rules --------------------------------------------------------
    def _load_rules(self):
        self.options = {}                    # other settings, e.g. "preview"
        self.blocked_rules = []              # rules naming a blocked program: ignored
        if not self.config_path.exists():
            return []
        data = json.loads(self.config_path.read_text(encoding="utf-8"))
        self.options = {k: v for k, v in data.items() if k not in ("allow", "_help")}
        rules = []
        for rule in data.get("allow", []):
            program = str(rule.get("program", "")).lower().strip()
            if not program:
                continue   # a rule must at least name the program
            if is_blocked_program(program):
                self.blocked_rules.append(program)
                print(f"second-screen: the rule for {program} is ignored - that program can never "
                      "be allowed (it could start other programs)", file=sys.stderr)
                continue
            rules.append({"program": program,
                          "title_contains": str(rule.get("title_contains", "")).lower()})
        return rules

    def _matches_rule(self, hwnd, program):
        if not self.rules:
            return False
        title = win32.window_text(hwnd).lower()
        return any(rule["program"] == program and rule["title_contains"] in title
                   for rule in self.rules)

    # --- questions the actions ask ----------------------------------------------
    def is_allowed(self, hwnd):
        if self.stopped.is_set() or not hwnd or not user32.IsWindow(hwnd):
            return False
        if user32.GetAncestor(hwnd, GA_ROOT) != hwnd:
            return False   # only top-level windows can be allowed
        program = program_of(hwnd)
        if is_blocked_program(program):
            return False   # never, whatever the user allowed
        with self.lock:
            if hwnd in self.hotkey_allowed:
                return True
        return self._matches_rule(hwnd, program)

    def check(self, hwnd):
        """Raise Stopped / NotAllowed unless the agent may act on hwnd now."""
        if self.stopped.is_set():
            raise Stopped("STOPPED by the user (stop key Ctrl+Alt+F12 or the preview's STOP button). "
                          "Restart the tool to continue.")
        if not self.is_allowed(hwnd):
            raise NotAllowed(f"Window {hwnd} is not allowed (or no longer exists). "
                             "Only the user can allow windows.")

    def allowed_windows(self):
        """All currently allowed top-level windows."""
        if self.stopped.is_set():
            return []
        return [hwnd for hwnd in win32.top_level_windows() if self.is_allowed(hwnd)]

    # --- what the hotkeys do -------------------------------------------------------
    def stop(self, reason="by the user (Ctrl+Alt+F12)"):
        self.stopped.set()
        user32.MessageBeep(BEEP_STOP)
        print(f"second-screen: STOPPED {reason}", file=sys.stderr)
        for action in self.on_stop:
            try:
                action()
            except Exception as error:      # stopping must never fail half-way
                print(f"second-screen: while stopping: {error}", file=sys.stderr)

    def toggle_front_window(self):
        """Allow the window that is in front now, or remove it again."""
        hwnd = user32.GetAncestor(user32.GetForegroundWindow(), GA_ROOT)
        if not hwnd:
            return
        if is_blocked_program(program_of(hwnd)):
            user32.MessageBeep(BEEP_STOP)    # refused: this program can never be allowed
            print("second-screen: that window's program can never be allowed "
                  "(it could start other programs)", file=sys.stderr)
            return
        with self.lock:
            if hwnd in self.hotkey_allowed:
                self.hotkey_allowed.discard(hwnd)
                user32.MessageBeep(BEEP_REMOVED)
            else:
                self.hotkey_allowed.add(hwnd)
                user32.MessageBeep(BEEP_OK)


class HotkeyThread(threading.Thread):
    """Listens for Ctrl+Alt+F12 (stop) and Ctrl+Alt+F11 (allow front window).

    RegisterHotKey asks Windows to tell us when the keys are pressed. This is
    NOT a hook: we don't see any other key presses. While waiting, the thread
    sleeps inside GetMessageW and uses no CPU."""

    def __init__(self, safety, on_preview=None):
        super().__init__(daemon=True, name="hotkeys")
        self.safety = safety
        self.on_preview = on_preview         # Ctrl+Alt+F10: show/hide the preview
        self.thread_id = None
        self.ready = threading.Event()

    def run(self):
        self.thread_id = kernel32.GetCurrentThreadId()
        problems = []
        if not user32.RegisterHotKey(None, HOTKEY_STOP, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_F12):
            problems.append("Ctrl+Alt+F12 (stop) is already used by another program")
        if not user32.RegisterHotKey(None, HOTKEY_ALLOW, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_F11):
            problems.append("Ctrl+Alt+F11 (allow window) is already used by another program")
        keys = "Ctrl+Alt+F12 = stop, Ctrl+Alt+F11 = allow/remove front window"
        if self.on_preview:
            if user32.RegisterHotKey(None, HOTKEY_PREVIEW, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, VK_F10):
                keys += ", Ctrl+Alt+F10 = show/hide preview"
            else:
                problems.append("Ctrl+Alt+F10 (preview) is already used by another program")
        self.safety.hotkey_status = "; ".join(problems) or keys
        if any("stop" in p for p in problems):
            # Without a working stop key the tool must not act at all.
            self.safety.stopped.set()
            print("second-screen: stop hotkey unavailable -> refusing all actions", file=sys.stderr)
        self.ready.set()

        msg = wintypes.MSG()
        while user32.GetMessageW(ctypes.byref(msg), None, 0, 0) > 0:
            if msg.message == win32.WM_HOTKEY:
                if msg.wParam == HOTKEY_STOP:
                    self.safety.stop()
                elif msg.wParam == HOTKEY_ALLOW:
                    self.safety.toggle_front_window()
                elif msg.wParam == HOTKEY_PREVIEW and self.on_preview:
                    self.on_preview()
        user32.UnregisterHotKey(None, HOTKEY_STOP)
        user32.UnregisterHotKey(None, HOTKEY_ALLOW)
        user32.UnregisterHotKey(None, HOTKEY_PREVIEW)

    def stop_listening(self):
        if self.thread_id:
            user32.PostThreadMessageW(self.thread_id, win32.WM_QUIT, 0, 0)
