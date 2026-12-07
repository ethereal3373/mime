"""
test_rename_migration.py - checks that an upgrade from "Second Screen" keeps
the user's settings.

The project was renamed to Mime in v0.8.0, and its folder in %LOCALAPPDATA%
moved from "second-screen" to "mime". paths.py moves the old folder once.
This test points LOCALAPPDATA at a temporary folder (never the real one) and
imports mime.paths in a fresh Python, so nothing of the user's is touched.

Run:  .venv\\Scripts\\python.exe -m tests.test_rename_migration
"""

import os
import subprocess
import sys
import tempfile
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def import_paths(local_appdata):
    """Import mime.paths in a new Python whose LOCALAPPDATA is our temp folder."""
    env = dict(os.environ, LOCALAPPDATA=str(local_appdata))
    env.pop("MIME_CONFIG", None)
    return subprocess.run([sys.executable, "-c", "import mime.paths"], cwd=ROOT, env=env,
                          capture_output=True, text=True, timeout=30).returncode == 0


def main():
    results = []
    with tempfile.TemporaryDirectory() as temp:
        temp = Path(temp)

        # 1. Only the old folder exists: it becomes the new one, contents and all.
        old = temp / "a" / "second-screen"
        old.mkdir(parents=True)
        (old / "config.json").write_text('{"allow": ["kept"]}', encoding="utf-8")
        ok = import_paths(temp / "a")
        new_config = temp / "a" / "mime" / "config.json"
        results.append(("old folder moved to the new name",
                        ok and new_config.exists() and not old.exists()))
        results.append(("allow-list kept", new_config.exists()
                        and "kept" in new_config.read_text(encoding="utf-8")))

        # 2. Both exist: nothing is moved or overwritten.
        both = temp / "b"
        (both / "second-screen").mkdir(parents=True)
        (both / "mime").mkdir()
        (both / "second-screen" / "config.json").write_text("old", encoding="utf-8")
        (both / "mime" / "config.json").write_text("new", encoding="utf-8")
        ok = import_paths(both)
        results.append(("existing new folder left alone",
                        ok and (both / "mime" / "config.json").read_text(encoding="utf-8") == "new"
                        and (both / "second-screen" / "config.json").exists()))

        # 3. Neither exists: importing creates nothing (the folder is made on first use).
        ok = import_paths(temp / "c")
        results.append(("fresh install untouched", ok and not (temp / "c" / "mime").exists()))

    for name, ok in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}")
    return 0 if all(ok for _, ok in results) else 1


if __name__ == "__main__":
    sys.exit(main())
