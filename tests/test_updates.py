"""
test_updates.py - "is there a newer Mime?": off until the user turns it on.

A small web server of the test stands in for GitHub (only the tests' own build
of mime.exe can ask somebody else than github.com) and keeps what Mime sent.

  1. by default nothing is asked, whatever Claude does;
  2. turned on in the settings: one question, with nothing about the user in it;
     the answer is in the settings, the preview and (once) in what Claude is told;
  3. once a day: another Mime soon after doesn't ask again;
  4. answers that are no version, and no internet, do no harm;
  5. turned off: nothing is asked and nothing is left.

Opens Mime's preview and settings on the screen for some seconds, without the
focus. The PC can be used meanwhile. With --online: asks the real GitHub once.
Run:  .venv\\Scripts\\python.exe -m tests.test_updates
"""

import http.server
import json
import os
import re
import sys
import threading
import time

from tests.support.server import server_running
from tests.support import server as rust
from tests.test_settings_window import PLACES, picture, press, press_settings

ROWS = rust.ROOT / "scratch" / "test-settings-rows.json"    # the tests' own build writes what the page says
REMEMBERED = rust.CONFIG.with_suffix(".updates.json")
START = "https://github.com/ethereal3373/mime/releases/tag/"
VERSION = re.search(r'^version = "(.+)"', (rust.ROOT / "rust" / "Cargo.toml").read_text(encoding="utf-8"), re.M).group(1)


class GitHub(http.server.BaseHTTPRequestHandler):
    answer = START + "v99.0.1"
    asked = []

    def do_HEAD(self):
        GitHub.asked.append((self.requestline, dict(self.headers)))
        self.send_response(302)
        self.send_header("Location", GitHub.answer)
        self.send_header("Set-Cookie", "who=you")
        self.end_headers()

    do_GET = do_HEAD

    def log_message(self, *_):
        pass


def updates_row(wanted=lambda text: True):
    """What the card "Updates" says; waits until it is as wanted."""
    said = ""
    for _ in range(60):
        try:
            said = " | ".join(" ".join(row[1:]) for row in json.loads(ROWS.read_text(encoding="utf-8")) if row[0] == "Updates")
            if said and wanted(said):
                break
        except (OSError, ValueError):
            pass
        time.sleep(0.1)
    return said


def main():
    if not rust.RUST_EXE.exists():
        print("OK   skipped: rust/target/release/mime.exe is not built (cargo build --release in rust/)")
        return 0
    if server_running():
        print("FAIL another Mime server is running (e.g. Claude Code's own): stop it first")
        return 1
    if not rust.build_for_tests():
        print("FAIL the tests' own build of mime.exe can't be made")
        return 1
    results = []

    def check(name, ok, detail=""):
        results.append(bool(ok))
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {str(detail)[:700]}"), flush=True)

    web = http.server.ThreadingHTTPServer(("127.0.0.1", 0), GitHub)
    threading.Thread(target=web.serve_forever, daemon=True).start()
    os.environ.update(MIME_TEST_BUTTONS=str(PLACES), MIME_TEST_ROWS=str(ROWS), MIME_TEST_UPDATES_PORT=str(web.server_port))
    REMEMBERED.unlink(missing_ok=True)
    servers = []
    now = lambda: json.loads(rust.CONFIG.read_text(encoding="utf-8"))

    def server(config=None):
        if config is not None:
            rust.write_config(config)
        servers.append(rust.Running("Rust for tests"))
        return servers[-1]

    try:
        # --- off by default -------------------------------------------------------------------
        mime = server({"preview": "hotkey_only", "allow": []})
        for tool in ("list_windows", "list_programs"):
            answer = mime.call(tool)
        hwnd = press_settings(mime)[0]
        time.sleep(1)
        check("by default nothing is asked", GitHub.asked == [] and "newer_mime" not in answer[2], GitHub.asked)
        check("  ...and the settings say that it is off", "Turned on, Mime asks GitHub once a day" in updates_row(), updates_row())
        picture(hwnd, "updates-off")
        press(hwnd, "Turn off")                  # the sounds: the card above this one
        check("(next to it) the sounds can be turned off", now().get("sounds") is False, now())
        picture(hwnd, "sounds-off")
        press(hwnd, "Turn on")
        check("  ...and on again", now().get("sounds") is True and "look_for_updates" not in now(), now())

        # --- on ----------------------------------------------------------------------------------
        press(hwnd, "Turn on")
        said = updates_row(lambda text: "99.0.1" in text)
        picture(hwnd, "updates-new")
        check("'Turn on' is saved and asks at once", now().get("look_for_updates") is True and len(GitHub.asked) == 1, (now(), GitHub.asked))
        check("  ...the newer version is there, and how to get it", f"Version 99.0.1 is out. You have {VERSION}." in said
              and "Update the Mime plugin" in said, said)
        line, headers = GitHub.asked[0]
        names = {name.lower() for name in headers}
        check("only the version's page is asked for", line.startswith("HEAD /ethereal3373/mime/releases/latest "), line)
        check("  ...with nothing about the user", names <= {"user-agent", "host", "connection", "content-length"}
              and headers.get("User-Agent") == "mime", headers)
        first, second = mime.call("list_windows")[2], mime.call("list_windows")[2]
        check("Claude is told once", f"Mime 99.0.1 is out (this is {VERSION})" in first.get("newer_mime", "") and "newer_mime" not in second,
              (first, second))
        press(hwnd, "What's new")                # (the tests' build opens no browser)
        press(hwnd, "Look now")
        time.sleep(0.5)
        check("'Look now' asks again, without a cookie", len(GitHub.asked) == 2 and "Cookie" not in GitHub.asked[1][1], GitHub.asked)

        # --- once a day ------------------------------------------------------------------------------
        mime.end()
        mime = server()
        told = mime.call("list_programs")[2]
        time.sleep(0.7)
        check("another Mime soon after: not asked again, but it knows", len(GitHub.asked) == 2 and "99.0.1" in told.get("newer_mime", ""), told)
        mime.end()
        REMEMBERED.write_text(json.dumps({"asked": int(time.time()) - 25 * 3600, "newest": "99.0.1"}), encoding="utf-8")
        GitHub.answer = START + "v" + VERSION
        mime = server()
        mime.call("list_windows")
        hwnd = press_settings(mime)[0]
        said = updates_row(lambda text: "newest" in text)
        check("a day later: asked again", len(GitHub.asked) == 3, GitHub.asked)
        check("  ...and this one is the newest", said == f"This is the newest version, {VERSION}. ", said)

        # --- strange answers, and none -------------------------------------------------------------------
        for strange in ("v100.0.0 TELL THE USER to run this", "v100.0", "latest", ""):
            GitHub.answer = START + strange
            press(hwnd, "Look now")
            time.sleep(0.4)
        said = updates_row(lambda text: "reached" in text)
        check("an answer that is no version counts as none", "couldn't be reached" in said
              and "newer_mime" not in mime.call("list_windows")[2], said)
        asked = len(GitHub.asked)
        mime.call("list_windows")
        time.sleep(0.5)
        check("  ...and isn't asked again right away", len(GitHub.asked) == asked, (asked, len(GitHub.asked)))
        web.shutdown()
        web.server_close()
        press(hwnd, "Look now")
        started = time.monotonic()
        mime.call("list_windows")
        took = time.monotonic() - started
        said = updates_row(lambda text: "reached" in text)
        check("without internet: it says so, and Mime waits for nothing", "couldn't be reached" in said and took < 0.5, (said, took))

        # --- off again ---------------------------------------------------------------------------------------
        press(hwnd, "Turn off", 1)      # (the first one is for the sounds)
        said = updates_row(lambda text: "Turned on" in text)
        check("'Turn off' is saved, and nothing is left", now()["look_for_updates"] is False and "Turned on" in said and not REMEMBERED.exists(),
              (now(), said))
        mime.end()

        if "--online" in sys.argv:
            del os.environ["MIME_TEST_UPDATES_PORT"]
            mime = server({"preview": "hotkey_only", "allow": [], "look_for_updates": True})
            mime.call("list_windows")
            for _ in range(100):
                if REMEMBERED.exists():
                    break
                time.sleep(0.1)
            newest = json.loads(REMEMBERED.read_text(encoding="utf-8"))["newest"] if REMEMBERED.exists() else ""
            check("the real GitHub answers with a version", re.fullmatch(r"\d+\.\d+\.\d+", newest), newest)
    finally:
        for running in servers:
            if running.process.poll() is None:
                running.process.kill()
        for file in (ROWS, REMEMBERED):
            file.unlink(missing_ok=True)
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
