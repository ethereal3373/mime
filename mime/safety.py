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
     the folder %LOCALAPPDATA%/mime, see paths.py), e.g.
        {"allow": [{"program": "notepad.exe", "title_contains": "test.txt"}]}
     A window is allowed if its program AND (optionally) title match a rule.
     "program" can also be a FULL PATH, e.g. "C:\\Windows\\System32\\notepad.exe":
     then only that exact program file matches, not any other file that
     happens to be called notepad.exe.

Programs that can NEVER be allowed (BLOCKED_PROGRAMS, below): terminals,
File Explorer, Task Manager, Claude Code itself, password managers... In
those, typing a line or clicking a button can start any program or change
the system, which would get around Claude Code's own permission prompts.
Neither config.json nor Ctrl+Alt+F11 can allow them (the hotkey plays the
"refused" sound). A window whose program can't be read is refused too, and
so is a window with an inner part that belongs to a blocked program (e.g.
Settings inside the frame window of ApplicationFrameHost.exe). Open/Save
dialogs are refused too, in every program: they contain the same file
browser as File Explorer, and from there a program can be started.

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
    "alacritty.exe", "wezterm.exe", "wezterm-gui.exe", "tabby.exe", "hyper.exe", "conemu.exe",
    "conemu64.exe", "cmder.exe", "git-bash.exe", "mshta.exe", "wscript.exe", "cscript.exe",
    # Windows' own control centers: they start programs or change the system
    "explorer.exe", "taskmgr.exe", "regedit.exe", "regedt32.exe", "mmc.exe", "control.exe",
    "rundll32.exe", "systemsettings.exe", "msconfig.exe", "mstsc.exe", "sudo.exe",
    "consent.exe", "credentialuibroker.exe",
    # Start menu, search box and launchers: typing a name there starts that program
    "searchhost.exe", "searchapp.exe", "startmenuexperiencehost.exe", "shellexperiencehost.exe",
    "powertoys.powerlauncher.exe", "microsoft.cmdpal.ui.exe", "everything.exe",
    "flow.launcher.exe", "wox.exe", "keypirinha.exe", "keypirinha-x64.exe", "listary.exe",
    # process tools with a "run new program" command
    "procexp.exe", "procexp64.exe", "systeminformer.exe", "processhacker.exe",
    # remote help: allowing one could hand the PC to someone else
    "quickassist.exe", "msra.exe", "anydesk.exe", "teamviewer.exe", "rustdesk.exe",
    # Claude itself: the agent could answer its own permission prompts
    "claude.exe",
    # editors with a built-in terminal or a "Run" command
    "code.exe", "code - insiders.exe", "cursor.exe", "windsurf.exe", "zed.exe", "devenv.exe",
    "sublime_text.exe", "notepad++.exe", "studio64.exe", "idea64.exe", "pycharm64.exe",
    "webstorm64.exe", "phpstorm64.exe", "rider64.exe", "clion64.exe", "goland64.exe",
    "rubymine64.exe", "datagrip64.exe", "rustrover64.exe",
    # password managers
    "keepass.exe", "keepassxc.exe", "1password.exe", "bitwarden.exe", "dashlane.exe",
    "nordpass.exe", "enpass.exe", "roboform.exe", "proton pass.exe",
}


def is_blocked_program(program):
    """True if this program may never be used by the agent ('?' = unknown -> blocked)."""
    program = program.lower().strip()
    return program in BLOCKED_PROGRAMS or program in ("", "?")


def is_path(program):
    """A rule's "program" is a full path if it contains a folder separator."""
    return "\\" in program or "/" in program


def normal_path(path):
    """Compare paths the Windows way: no case, one kind of slash, %VARIABLES% expanded."""
    return os.path.normcase(os.path.normpath(os.path.expandvars(path)))


def program_of(hwnd):
    return win32.process_name(win32.thread_and_process(hwnd)[1]).lower()


class NotAllowed(Exception):
    """The window is not on the allow-list (or is gone)."""


class Stopped(Exception):
    """The user pressed the stop hotkey."""


ADMIN_REFUSAL = ("Mime refuses to work while Claude Code runs as administrator: that "
                 "would let it reach administrator windows, which Windows normally protects. "
                 "Start Claude Code normally (not with 'Run as administrator').")


def running_as_admin():
    """True if this process runs elevated ("as administrator")."""
    try:
        return bool(ctypes.windll.shell32.IsUserAnAdmin())
    except (AttributeError, OSError):
        return False


def blocked_inner_program(hwnd):
    """The first blocked program that owns one of hwnd's INNER windows, or None.

    Some windows are a frame around another program: Store apps such as
    Settings sit inside a frame of ApplicationFrameHost.exe, so the top window's
    program alone says nothing about what is really inside (re-check, finding 12)."""
    top_pid = win32.thread_and_process(hwnd)[1]
    seen = {top_pid}
    for child in win32.child_windows(hwnd):
        pid = win32.thread_and_process(child)[1]
        if pid in seen:
            continue
        seen.add(pid)
        program = win32.process_name(pid).lower()
        if is_blocked_program(program):
            return program
    return None


# The parts File Explorer is built from. Open/Save/Browse dialogs contain them
# too: typing "cmd" in their address bar, or "Open" on a file there, starts a
# program, a well-known way out of locked-down PCs (re-check, finding 11).
FILE_BROWSER_CLASSES = {"shelldll_defview", "address band root", "breadcrumb parent",
                        "namespacetreecontrol", "shelltabwindowclass", "duiviewwndclassname"}

FILE_BROWSER_REFUSAL = ("This is an Open/Save dialog (or a window with a file browser inside). "
                        "From there any program could be started, so Mime never uses "
                        "it. Ask the user to do this step themselves.")


def has_file_browser(hwnd):
    """True if hwnd contains a File-Explorer-like part (e.g. it is an Open/Save dialog)."""
    return any(win32.class_name(child).lower() in FILE_BROWSER_CLASSES
               for child in win32.child_windows(hwnd))


# Office's own windows that Mime never uses (docs/office-spike.md), in any
# program, whatever the rules say:
#   wndclass_desked_gsk  the macro editor (macros can start other programs)
#   bosa_sdm_...         Office's classic dialogs: the "Macros" list, which can
#                        run any macro, uses the same class as Font, Paragraph
#                        and Find and Replace, so all of them are refused
#   NUIDialog            Options (its Trust Center switches macros on) and
#                        Office's sign-in window
#   BasicEmbeddedBrowser Office's small web pop-ups (account and sign-in)
OFFICE_RISKY_CLASSES = {"wndclass_desked_gsk", "nuidialog", "basicembeddedbrowser"}
OFFICE_RISKY_PREFIXES = ("bosa_sdm_",)

OFFICE_REFUSAL = ("This is one of Office's own windows that Mime never uses: the macro "
                  "editor, a classic Office dialog (Macros, Font, Find and Replace...), "
                  "Options with the Trust Center, or a sign-in or account pop-up. Macros can "
                  "start other programs and sign-ins belong to the user. Work in the document "
                  "and the ribbon instead, or ask the user to do this step themselves.")


def is_office_risky(hwnd):
    """True if hwnd is one of Office's windows listed above."""
    name = win32.class_name(hwnd).lower()
    return name in OFFICE_RISKY_CLASSES or name.startswith(OFFICE_RISKY_PREFIXES)


def window_identity(hwnd):
    """(process id, program) of a window. Windows reuses window numbers after a
    window closes, so a number alone could later point to an unrelated window."""
    pid = win32.thread_and_process(hwnd)[1]
    return pid, win32.process_name(pid).lower()


class Safety:
    def __init__(self, config_path=None):
        self.config_path = Path(config_path) if config_path else paths.config_path()
        self.rules = self._load_rules()
        self.elevated = running_as_admin()   # then: refuse everything (see ADMIN_REFUSAL)
        if self.elevated:
            print("mime: runs as administrator -> refusing all actions", file=sys.stderr)
        self.hotkey_allowed = {}             # Ctrl+Alt+F11: window handle -> (process id, program)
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
            program = str(rule.get("program", "")).strip()
            if not program:
                continue   # a rule must at least name the program
            path = normal_path(program) if is_path(program) else ""
            name = os.path.basename(path) if path else program.lower()
            if is_blocked_program(name):
                self.blocked_rules.append(name)
                print(f"mime: the rule for {name} is ignored - that program can never "
                      "be allowed (it could start other programs)", file=sys.stderr)
                continue
            rules.append({"program": name, "path": path,
                          "title_contains": str(rule.get("title_contains", "")).lower()})
        return rules

    # --- noticing rules nobody expected ---------------------------------------
    def seen_rules_path(self):
        """Where the rules of the last start are remembered, next to the config file."""
        return self.config_path.with_name(self.config_path.stem + ".seen-rules.json")

    def new_rules_since_last_start(self, remember=True):
        """Allow rules that weren't there at the last start, as short descriptions.

        The leading server calls this at start: if the list isn't empty it beeps and
        tells the agent to tell the user, so a rule that someone or something else
        added (e.g. an agent's file tool) gets noticed. No remembered list yet
        counts as "all new". remember=False only looks (for the setup check)."""
        # The brackets matter: without them a full-path rule lost its title part, so
        # removing its title filter (= allowing more windows) went unnoticed (finding 13).
        now = sorted({(rule["path"] or rule["program"])
                      + (f' (title contains "{rule["title_contains"]}")' if rule["title_contains"] else "")
                      for rule in self.rules})
        path = self.seen_rules_path()
        try:
            seen = set(json.loads(path.read_text(encoding="utf-8"))["rules"])
        except (OSError, ValueError, KeyError, TypeError):
            seen = set()
        if remember:
            try:
                path.write_text(json.dumps({"rules": now}, indent=2) + "\n", encoding="utf-8")
            except OSError as error:
                print(f"mime: can't remember the rules: {error}", file=sys.stderr)
        return [rule for rule in now if rule not in seen]

    def _matches_rule(self, hwnd, program, pid):
        if not self.rules:
            return False
        title = win32.window_text(hwnd).lower()
        full_path = None
        for rule in self.rules:
            if rule["program"] != program or rule["title_contains"] not in title:
                continue
            if not rule["path"]:
                return True
            if full_path is None:
                full_path = normal_path(win32.process_path(pid))
            if full_path == rule["path"]:
                return True
        return False

    # --- questions the actions ask ----------------------------------------------
    def is_allowed(self, hwnd):
        if self.stopped.is_set() or self.elevated or not hwnd or not user32.IsWindow(hwnd):
            return False
        if user32.GetAncestor(hwnd, GA_ROOT) != hwnd:
            return False   # only top-level windows can be allowed
        pid, program = window_identity(hwnd)
        if is_blocked_program(program) or is_office_risky(hwnd):
            return False   # never, whatever the user allowed
        allowed = False
        with self.lock:
            if hwnd in self.hotkey_allowed:
                if self.hotkey_allowed[hwnd] == (pid, program):
                    allowed = True
                else:
                    del self.hotkey_allowed[hwnd]   # the number now belongs to another window
        if not allowed:
            allowed = self._matches_rule(hwnd, program, pid)
        # Only for windows that passed so far (this looks at every inner window):
        return allowed and blocked_inner_program(hwnd) is None and not has_file_browser(hwnd)

    def check(self, hwnd):
        """Raise Stopped / NotAllowed unless the agent may act on hwnd now."""
        if self.stopped.is_set():
            raise Stopped("STOPPED by the user (stop key Ctrl+Alt+F12 or the preview's STOP button). "
                          "Restart the tool to continue.")
        if self.elevated:
            raise NotAllowed(ADMIN_REFUSAL)
        if not self.is_allowed(hwnd):
            if hwnd and user32.IsWindow(hwnd) and has_file_browser(hwnd):
                raise NotAllowed(FILE_BROWSER_REFUSAL)
            if hwnd and user32.IsWindow(hwnd) and is_office_risky(hwnd):
                raise NotAllowed(OFFICE_REFUSAL)
            raise NotAllowed(f"Window {hwnd} is not allowed (or no longer exists). "
                             "Only the user can allow windows.")

    def allowed_windows(self):
        """All currently allowed top-level windows."""
        if self.stopped.is_set():
            return []
        return [hwnd for hwnd in win32.top_level_windows() if self.is_allowed(hwnd)]

    def beep(self, kind):
        """Not if the user turned the sounds off (or the tests did, with MIME_SILENT)."""
        if self.options.get("sounds") is not False and "MIME_SILENT" not in os.environ:
            user32.MessageBeep(kind)

    # --- what the hotkeys do -------------------------------------------------------
    def stop(self, reason="by the user (Ctrl+Alt+F12)"):
        self.stopped.set()
        self.beep(BEEP_STOP)
        print(f"mime: STOPPED {reason}", file=sys.stderr)
        for action in self.on_stop:
            try:
                action()
            except Exception as error:      # stopping must never fail half-way
                print(f"mime: while stopping: {error}", file=sys.stderr)

    def toggle_front_window(self):
        """Allow the window that is in front now, or remove it again."""
        hwnd = user32.GetAncestor(user32.GetForegroundWindow(), GA_ROOT)
        if not hwnd:
            return
        identity = window_identity(hwnd)
        if (self.elevated or is_blocked_program(identity[1]) or blocked_inner_program(hwnd)
                or has_file_browser(hwnd) or is_office_risky(hwnd)):
            self.beep(BEEP_STOP)    # refused: this program can never be allowed
            print("mime: that window can't be allowed "
                  + ("(running as administrator)" if self.elevated
                     else "(it is an Office macro, dialog or sign-in window)" if is_office_risky(hwnd)
                     else "(its program could start other programs)"), file=sys.stderr)
            return
        with self.lock:
            if self.hotkey_allowed.get(hwnd) == identity:
                del self.hotkey_allowed[hwnd]
                self.beep(BEEP_REMOVED)
            else:
                self.hotkey_allowed[hwnd] = identity
                self.beep(BEEP_OK)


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
            print("mime: stop hotkey unavailable -> refusing all actions", file=sys.stderr)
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
