"""
paths.py - where Mime keeps its files on this PC.

Everything lives in one folder of the user's own:
    %LOCALAPPDATA%\\mime\\
        config.json          the allow-list and options (only the user edits it)
        moved-windows.json   which windows are on the agent screen right now

MIME_CONFIG (an environment variable) can point to another config
file; the tests use that.
"""

import json
import os
import shutil
from pathlib import Path

_BASE = Path(os.environ.get("LOCALAPPDATA") or Path.home())
APP_DIR = _BASE / "mime"
# The folder's name before the project was renamed from "Second Screen" (v0.8.0).
LEGACY_APP_DIR = _BASE / "second-screen"
CONFIG_FILE = APP_DIR / "config.json"
STATE_FILE = APP_DIR / "moved-windows.json"
# Where config.json was before Stage 5 (the project folder, next to README.md).
OLD_CONFIG_FILE = Path(__file__).resolve().parent.parent / "config.json"

CONFIG_HELP = (
    "Only YOU edit this file - the agent cannot. A window is allowed if its program "
    "matches AND its title contains the text (leave title_contains empty to allow every "
    "window of that program). Example rule: {\"program\": \"notepad.exe\", \"title_contains\": "
    "\"notes.txt\"}. program can also be a full path (only that exact file matches). "
    "Terminals, File Explorer, Claude Code and similar can never be allowed. You can also allow a window by pressing Ctrl+Alt+F11 while it is in front. "
    "preview: when_used (opens when the agent moves a window to its screen), at_start, or "
    "hotkey_only. Ctrl+Alt+F10 shows/hides the preview at any time. Restart the tool after "
    "editing this file.")

DEFAULT_CONFIG = {"_help": CONFIG_HELP, "preview": "when_used", "allow": []}


def adopt_legacy_folder():
    """Move the old "second-screen" folder to "mime", once, so an upgraded
    user keeps their allow-list. Does nothing if "mime" already exists."""
    if APP_DIR.exists() or not LEGACY_APP_DIR.is_dir():
        return
    try:
        LEGACY_APP_DIR.rename(APP_DIR)
    except OSError:                       # e.g. an old server still holds a file open
        try:
            shutil.copytree(LEGACY_APP_DIR, APP_DIR)
        except OSError:
            pass                          # config_path() then starts a new, empty allow-list


adopt_legacy_folder()                     # before anyone reads config.json or the state file


def config_path():
    """The config file to use: MIME_CONFIG if set, else the user folder's.

    The first time, an old config.json from the project folder is MOVED here;
    if there is none, a new one with an EMPTY allow-list is written."""
    override = os.environ.get("MIME_CONFIG")
    if override:
        return Path(override)
    if not CONFIG_FILE.exists():
        APP_DIR.mkdir(parents=True, exist_ok=True)
        if OLD_CONFIG_FILE.exists():
            shutil.move(str(OLD_CONFIG_FILE), str(CONFIG_FILE))
        else:
            CONFIG_FILE.write_text(json.dumps(DEFAULT_CONFIG, indent=2) + "\n", encoding="utf-8")
    return CONFIG_FILE
