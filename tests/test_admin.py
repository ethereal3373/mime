"""
test_admin.py - run as administrator, Mime refuses everything: it could reach windows that
Windows protects from normal programs.

Only does something in an administrator's terminal. GitHub's computer runs it that way on
every push (.github/workflows/checks.yml).
Run:  .venv\\Scripts\\python.exe -m tests.test_admin
"""

import ctypes

from tests.support import checks, server


def test(check):
    if not ctypes.windll.shell32.IsUserAnAdmin():
        print("skipped: this is not an administrator's terminal")
        check("(nothing to test here)", True)
        return
    code, report = server.setup_check()
    windows = next(entry for entry in report["checks"] if entry["check"] == "Windows")
    check("the setup check: not ready, and why", code == 1 and windows["status"] == "FAIL" and "administrator" in windows["found"], windows)
    server.write_config({"allow": [{"program": "test_window.exe"}], "preview": "hotkey_only"})
    process, window = server.open_test_window()
    mime = server.Running()
    try:
        answer = mime.call("list_windows")[2]
        check("no window is listed, though a rule allows one", answer["windows"] == [], answer)
        for tool, arguments in (("click", dict(x=5, y=5)), ("type_text", dict(text="x")), ("screenshot_window", {}), ("move_to_agent_screen", {})):
            error, said, _ = mime.call(tool, window_id=int(window), **arguments)
            check(f"{tool} is refused, and why", error and "administrator" in said, said)
        error, said, _ = mime.call("start_program", program="python.exe", folder=str(server.SCRATCH))
        check("start_program too", error and "administrator" in said, said)
    finally:
        mime.end()
        process.kill()


if __name__ == "__main__":
    checks.run(test)
