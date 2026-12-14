"""
Every test imports this first: it decides where Mime's windows and the small test
window open. Normally that is the main screen, as in normal use. With

    MIME_TESTS_ON=second

they open on the second real screen, if there is one.
(Programs the tests start inherit the two settings made here.)
"""

import os

from mime.monitors import list_monitors

if os.environ.get("MIME_TESTS_ON", "").lower() == "second":
    for _monitor in list_monitors():
        if not _monitor["primary"] and "virtual display" not in _monitor["adapter"].lower():
            os.environ.setdefault("MIME_WINDOWS_ON", _monitor["device"])
            os.environ.setdefault("MIME_TEST_WINDOW_AT", f"{_monitor['work'][0] + 200},{_monitor['work'][1] + 200}")
            break
