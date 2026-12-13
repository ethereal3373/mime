"""
Every test imports this first: Mime's windows and the small test window open on the
second real screen, if there is one, and not over the work on the main screen.
(Programs the tests start inherit these two settings.)
"""

import os

from mime.monitors import list_monitors

for _monitor in list_monitors():
    if not _monitor["primary"] and "virtual display" not in _monitor["adapter"].lower():
        os.environ.setdefault("MIME_WINDOWS_ON", _monitor["device"])
        os.environ.setdefault("MIME_TEST_WINDOW_AT", f"{_monitor['work'][0] + 200},{_monitor['work'][1] + 200}")
        break
