"""
try_preview.py - opens the preview for a hands-on check, with the guard
watching OUR OWN program the whole time.

Do this: click into another app (e.g. the Notepad test window) and type,
click the red STOP button, and type again without clicking anything else.
Then close the preview window. This prints whether the preview ever came to
the front (it must not) and whether STOP was pressed. Only program names are
reported, never window contents.

    .venv\\Scripts\\python.exe tools\\try_preview.py
"""

import os
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent.parent))
from second_screen.guard import Guard  # noqa: E402
from second_screen.preview import Preview  # noqa: E402
from second_screen.safety import Safety  # noqa: E402


def main():
    safety = Safety()
    with Guard(None, target_pid=os.getpid()) as guard:
        Preview(safety=safety).run()          # returns when you close the window
    ours = sum(1 for _, pid in guard.watcher.foreground_changes if pid == os.getpid())
    print(f"STOP pressed: {safety.stopped.is_set()}")
    print(f"preview came to the front: {ours} time(s)")
    print(guard.summary())


if __name__ == "__main__":
    main()
