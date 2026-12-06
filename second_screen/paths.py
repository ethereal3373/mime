"""
paths.py - where Second Screen keeps its files on this PC.

Everything lives in one folder of the user's own:
    %LOCALAPPDATA%\\second-screen\\
        config.json          the allow-list and options (only the user edits it)
        moved-windows.json   which windows are on the agent screen right now

SECOND_SCREEN_CONFIG (an environment variable) can point to another config
file; the tests use that.
"""

import json
import os
import shutil
from pathlib import Path

APP_DIR = Path(os.environ.get("LOCALAPPDATA") or Path.home()) / "second-screen"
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


def config_path():
    """The config file to use: SECOND_SCREEN_CONFIG if set, else the user folder's.

    The first time, an old config.json from the project folder is MOVED here;
    if there is none, a new one with an EMPTY allow-list is written."""
    override = os.environ.get("SECOND_SCREEN_CONFIG")
    if override:
        return Path(override)
    if not CONFIG_FILE.exists():
        APP_DIR.mkdir(parents=True, exist_ok=True)
        if OLD_CONFIG_FILE.exists():
            shutil.move(str(OLD_CONFIG_FILE), str(CONFIG_FILE))
        else:
            CONFIG_FILE.write_text(json.dumps(DEFAULT_CONFIG, indent=2) + "\n", encoding="utf-8")
    return CONFIG_FILE
