"""
check.py - the setup check: is everything in place for Mime?

    mime check            plain-language report
    mime check --json     the same, for programs (e.g. the install guide)

It looks at, in this order:
  1. Windows       Windows 10 or 11, 64-bit
  2. Python        3.13 or newer
  3. Config        %LOCALAPPDATA%\\mime\\config.json readable, and how
                   many windows are allowed
  4. Agent screen  the virtual screen, if there is one (it is optional)
  5. Hotkeys       Ctrl+Alt+F12 / F11 / F10 are free (or held by a running
                   Mime, which is fine)
  6. Server        the MCP server starts and offers its 8 tools

It only reads and asks; it changes nothing (apart from creating an empty
config.json the very first time, like the server does).
Exit code: 0 = ready, 1 = something must be fixed first.
"""

import ctypes
import json
import os
import platform
import queue
import subprocess
import sys
import threading
from ctypes import wintypes

from . import paths
from .monitors import agent_monitor, named_monitor, safe_python_args, safe_python_env
from .safety import (MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, VK_F10, VK_F11, VK_F12, is_blocked_program,
                     is_path, normal_path, running_as_admin, Safety)
from .win32 import kernel32, user32

RUNNING_MUTEX = "Local\\MimeServer"   # exists while a server runs (any session of this user)
SYNCHRONIZE = 0x00100000
TOOLS = {"list_windows", "screenshot_window", "click", "type_text", "scroll", "press_keys",
         "move_to_agent_screen", "move_back"}

kernel32.CreateMutexW.argtypes = [wintypes.LPVOID, wintypes.BOOL, wintypes.LPCWSTR]
kernel32.CreateMutexW.restype = wintypes.HANDLE
kernel32.OpenMutexW.argtypes = [wintypes.DWORD, wintypes.BOOL, wintypes.LPCWSTR]
kernel32.OpenMutexW.restype = wintypes.HANDLE
kernel32.CloseHandle.argtypes = [wintypes.HANDLE]


# --- "a server is running" marker -------------------------------------------------------
def mark_server_running():
    """Called by the server at start. Windows removes the marker when the server ends,
    even if it crashes. Returns the handle (keep it)."""
    return kernel32.CreateMutexW(None, False, RUNNING_MUTEX)


kernel32.WaitForSingleObject.argtypes = [wintypes.HANDLE, wintypes.DWORD]
kernel32.WaitForSingleObject.restype = wintypes.DWORD
WAIT_OBJECT_0, WAIT_ABANDONED = 0x0, 0x80


def try_take_lead(marker):
    """Only ONE server may act at a time. Returns True if this one now leads.

    The marker (a mutex) is "owned" by the thread that takes it, until that
    process ends - even by a crash ("abandoned"), which also counts as free.
    Call it always from the same thread."""
    return kernel32.WaitForSingleObject(marker, 0) in (WAIT_OBJECT_0, WAIT_ABANDONED)


def server_running():
    handle = kernel32.OpenMutexW(SYNCHRONIZE, False, RUNNING_MUTEX)
    if handle:
        kernel32.CloseHandle(handle)
    return bool(handle)


# --- the checks -----------------------------------------------------------------------
# Each returns (status, what was found, what to do). status: OK, NOTE, FAIL.

def check_windows():
    if sys.platform != "win32":
        return "FAIL", f"This is {platform.system()}, not Windows.", "Mime works only on Windows 10 or 11."
    build = sys.getwindowsversion().build
    name = "Windows 11" if build >= 22000 else "Windows 10"
    # Not platform.machine(): it asks Windows through WMI, and then Python itself
    # crashes in about 1 of 1000 runs while it closes (3.13 and 3.15, see STEP_LOG).
    bits = os.environ.get("PROCESSOR_ARCHITEW6432") or os.environ.get("PROCESSOR_ARCHITECTURE", "")
    if bits.upper() not in ("AMD64", "ARM64"):
        return "FAIL", f"{name} (build {build}), {bits}", "A 64-bit Windows is needed."
    if running_as_admin():
        return ("FAIL", f"{name} (build {build}), {bits}, running as administrator",
                "Start Claude Code (and this check) normally, not with 'Run as administrator'. "
                "Mime refuses to work as administrator.")
    if build < 19041:
        return "NOTE", f"{name} (build {build}), {bits}", "Older than Windows 10 2004: not tested."
    return "OK", f"{name} (build {build}), {bits}", ""


def check_python():
    version = platform.python_version()
    if sys.version_info < (3, 13):
        return "FAIL", f"Python {version}", "Python 3.13 or newer is needed (uv installs it for you)."
    return "OK", f"Python {version}", ""


def check_config():
    try:
        path = paths.config_path()
        data = json.loads(path.read_text(encoding="utf-8"))
    except (OSError, ValueError) as error:
        return "FAIL", f"config.json can't be read: {error}", "Fix the file, or delete it to get a new empty one."
    rules = data.get("allow", [])
    preview = str(data.get("preview", "when_used"))
    if preview not in ("when_used", "at_start", "hotkey_only"):
        return "FAIL", f"{path}: preview is '{preview}'", "Use when_used, at_start or hotkey_only."
    names = [str(r.get("program", "")).strip() for r in rules]
    names = [os.path.basename(normal_path(n)) if is_path(n) else n.lower() for n in names if n]
    blocked = sorted({n for n in names if is_blocked_program(n)})
    if blocked:
        return ("NOTE", f"{path}: the rule(s) for {', '.join(blocked)} are ignored",
                "These programs can never be allowed: they could start other programs "
                "(terminals, File Explorer, Claude Code itself...). Remove those rules.")
    if not rules:
        return ("NOTE", f"{path}: no windows allowed yet",
                "Allow a window with Ctrl+Alt+F11 while it is in front, or add a rule to this file.")
    new = Safety(path).new_rules_since_last_start(remember=False)
    if new:
        return ("NOTE", f"{path}: {len(rules)} rule(s), preview {preview}; new since Mime "
                        f"last started: {'; '.join(new)}",
                "If you didn't add these rules yourself, remove them. (Right after installing, "
                "this lists the apps you named.)")
    return "OK", f"{path}: {len(rules)} rule(s), preview {preview}", ""


def check_agent_screen():
    monitor = agent_monitor(paths.config_path())
    named = named_monitor(paths.config_path())
    if monitor is None and named:
        return ("NOTE", f"The screen named in config.json (agent_monitor) is not there: {named}",
                "Correct or remove that line. Until then Claude works in your apps' windows where they are.")
    if monitor is None:
        return ("NOTE", "No virtual screen. Mime works without one.",
                "Games and apps Claude builds run hidden either way. Your own apps stay on your screen while Claude "
                "works in them. To give Claude a screen of its own: INSTALL.md, \"The virtual screen\".")
    return ("OK", f"{monitor['device']} ({monitor['adapter'] or 'from config'}), "
                  f"{monitor['width']}x{monitor['height']} at ({monitor['x']},{monitor['y']})", "")


def check_hotkeys():
    keys = [("Ctrl+Alt+F12 (stop)", VK_F12), ("Ctrl+Alt+F11 (allow window)", VK_F11),
            ("Ctrl+Alt+F10 (preview)", VK_F10)]
    taken = []
    for number, (name, key) in enumerate(keys, start=0xB000):
        if user32.RegisterHotKey(None, number, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, key):
            user32.UnregisterHotKey(None, number)
        else:
            taken.append(name)
    if not taken:
        return "OK", "Ctrl+Alt+F12, F11 and F10 are free.", ""
    if server_running():
        return "OK", "Held by Mime itself (a Claude Code session has it running).", ""
    status = "FAIL" if any("stop" in name for name in taken) else "NOTE"
    return (status, "Used by another program: " + ", ".join(taken),
            "Close the program that uses them. Without its stop key, Mime refuses to act.")


def check_server(timeout=30):
    """Start the server like Claude Code does, ask for its tools, end it.

    Not while another server runs: a second one would, when it ends, put back
    the windows the first one moved."""
    if server_running():
        return "OK", "Already running in a Claude Code session (not started a second time).", ""
    process = subprocess.Popen([sys.executable, *safe_python_args(), "-m", "mime.server"],
                               stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                               text=True, encoding="utf-8", env=safe_python_env(),
                               creationflags=0x08000000)  # no console window
    lines = queue.Queue()
    def read():
        for line in process.stdout:
            lines.put(line)
        lines.put(None)                       # the server ended (e.g. it could not start)
    threading.Thread(target=read, daemon=True).start()

    def ask(number, method, params):
        process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": number, "method": method,
                                        "params": params}) + "\n")
        process.stdin.flush()
        while True:
            line = lines.get(timeout=timeout)
            if line is None:
                raise EOFError
            message = json.loads(line)
            if message.get("id") == number:
                return message

    try:
        ask(1, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                              "clientInfo": {"name": "mime check", "version": "0"}})
        process.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
        offered = {tool["name"] for tool in ask(2, "tools/list", {})["result"]["tools"]}
    except EOFError:
        return ("FAIL", "The server stopped right after starting.",
                "Fix the problems above first (often config.json); if it persists, report it on GitHub.")
    except (queue.Empty, OSError, ValueError, KeyError) as error:
        process.kill()
        return "FAIL", f"The server did not answer ({type(error).__name__}).", \
            "Reinstall Mime; if it persists, report it on GitHub."
    finally:
        try:
            process.stdin.close()
            process.wait(15)
        except (OSError, subprocess.TimeoutExpired):
            process.kill()
    missing = TOOLS - offered
    if missing:
        return "FAIL", "The server is missing tools: " + ", ".join(sorted(missing)), "Reinstall Mime."
    return "OK", f"Starts and offers its {len(TOOLS)} tools.", ""


CHECKS = [("Windows", check_windows), ("Python", check_python), ("Config", check_config),
          ("Agent screen", check_agent_screen), ("Hotkeys", check_hotkeys), ("Server", check_server)]


def run_checks():
    results = []
    for name, check in CHECKS:
        try:
            status, found, todo = check()
        except Exception as error:          # a check must never crash the whole report
            status, found, todo = "FAIL", f"The check itself failed: {error!r}", "Report this on GitHub."
        results.append({"check": name, "status": status, "found": found, "todo": todo})
    return results


def main(arguments=()):
    results = run_checks()
    ready = not any(r["status"] == "FAIL" for r in results)
    if "--json" in arguments:
        print(json.dumps({"ready": ready, "checks": results}, indent=2))
    else:
        print("Mime - setup check\n")
        for r in results:
            print(f"{r['status']:<4} {r['check']:<13} {r['found']}")
            if r["todo"]:
                print(f"{'':<19}-> {r['todo']}")
        problems = sum(r["status"] == "FAIL" for r in results)
        print("\nRESULT: " + ("ready" if ready else f"not ready ({problems} problem(s) to fix first)"))
    return 0 if ready else 1


if __name__ == "__main__":
    sys.exit(main(sys.argv[1:]))
