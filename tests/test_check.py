"""
test_check.py - the setup check (`mime check`): each problem is made on purpose,
and must be reported with what to do about it.

The reports are written down in tests/expected/setup-check.json, without what
differs from PC to PC (Windows' version, screens, the name of the user's folder).

Run:  .venv\\Scripts\\python.exe tools\\hidden_test.py test_check
"""

import json
import shutil

from tests.support import checks, expected, server, win32

RULE = {"program": "notepad.exe", "title_contains": "test.txt"}
SITUATIONS = {
    "one rule": {"allow": [RULE]},
    "no rules": {"allow": []},
    "a blocked program": {"allow": [{"program": "cmd.exe"}, RULE]},
    "a wrong preview option": {"allow": [RULE], "preview": "always"},
    "the preview at the start": {"allow": [RULE], "preview": "at_start"},
    "a screen that isn't there": {"allow": [RULE], "agent_monitor": "\\\\.\\DISPLAY99"},
    "accents in a rule": {"allow": [{"program": "notepad.exe", "title_contains": "città"}]},
    "entries of the wrong kind": {"allow": [{"program": 5}, {"program": "notepad.exe", "title_contains": None}]},
    "a file saved by Windows PowerShell": "\ufeff" + json.dumps({"allow": [RULE]}),
    "a broken file": "{not json",
}


def same_everywhere(report):
    """The report without what only this PC can know."""
    kept = [entry for entry in report["checks"] if entry["check"] not in ("Windows", "Program")]
    for entry in kept:
        if entry["check"] == "Agent screen" and "DISPLAY99" not in entry["found"]:
            entry.update(found="(this PC's screens)", status="", todo="")
        for key in ("found", "todo"):
            entry[key] = entry[key].replace(str(server.ROOT), "<project>")
    return {"ready": report["ready"], "checks": kept}


def one(report, name):
    return next(entry for entry in report["checks"] if entry["check"] == name)


def situations(check):
    reports = {}
    for name, config in SITUATIONS.items():
        server.write_config(config)
        server.forget_seen_rules()                   # (every rule counts as new)
        code, report = server.setup_check()
        reports[name] = {"exit code": code, **same_everywhere(report)}
    expected.same(check, f"{len(reports)} situations: the reports written down", "setup-check", reports)
    check("ready, unless something really prevents it", [name for name, report in reports.items() if not report["ready"]] == ["a broken file"], reports)
    server.write_config(SITUATIONS["one rule"])
    code, text = server.setup_check(text=True)
    check("as text: one line for each of the 6 checks, and the result", code == 0 and text.rstrip().endswith("RESULT: ready")
          and sum(line.startswith(("OK ", "NOTE ", "FAIL ")) for line in text.splitlines()) == 6, text)


def while_mime_runs(check):
    server.write_config({"allow": [RULE], "preview": "hotkey_only"})
    mime = server.Running()
    mime.call("list_windows")
    try:
        _, report = server.setup_check()
    finally:
        mime.end()
    check("the rules were seen: no word about new ones", "new since" not in json.dumps(report), report)
    check("a running Mime has the keys itself: fine", one(report, "Hotkeys")["status"] == "OK", one(report, "Hotkeys"))
    check("  ...and no second one is started", one(report, "Server")["found"].startswith("Already running"), one(report, "Server"))


def taken_stop_key(check):
    taken = win32.user32.RegisterHotKey(None, 0xA123, 0x0001 | 0x0002 | 0x4000, 0x7B)      # Ctrl+Alt+F12
    try:
        code, report = server.setup_check()
    finally:
        if taken:
            win32.user32.UnregisterHotKey(None, 0xA123)
    keys = one(report, "Hotkeys")
    check("another program has the stop key: FAIL, and both ways out", taken and code == 1 and not report["ready"] and keys["status"] == "FAIL"
          and "Ctrl+Alt+F12" in keys["found"] and "Close the program" in keys["todo"] and "choose other keys" in keys["todo"], keys)


def old_folder(check):
    """Until 0.8 Mime was called "second-screen": its settings move along."""
    for case in ("only the old folder", "a file in it is open", "both folders"):
        base = server.SCRATCH / "old folder test"
        shutil.rmtree(base, ignore_errors=True)
        old, new = base / "second-screen", base / "mime"
        old.mkdir(parents=True)
        (old / "config.json").write_text(json.dumps({"allow": [RULE]}), encoding="utf-8")
        (old / "moved-windows.json").write_text(json.dumps({"owner_pid": 0, "windows": []}), encoding="utf-8")
        if case == "both folders":
            new.mkdir()
            (new / "config.json").write_text(json.dumps({"allow": []}), encoding="utf-8")
        held = open(old / "moved-windows.json", "rb") if case == "a file in it is open" else None
        try:
            server.setup_check(config=None, env={"LOCALAPPDATA": str(base)})
        finally:
            if held:
                held.close()
        allow = json.loads((new / "config.json").read_text(encoding="utf-8"))["allow"]
        wanted = {"only the old folder": ([RULE], False), "a file in it is open": ([RULE], True), "both folders": ([], True)}[case]
        check(f"the old settings folder, {case}: {'moved' if not wanted[1] else 'copied' if wanted[0] else 'the new one stays as it is'}",
              (allow, old.exists()) == wanted, (allow, old.exists()))
        shutil.rmtree(base, ignore_errors=True)


def test(check):
    situations(check)
    while_mime_runs(check)
    taken_stop_key(check)
    old_folder(check)


if __name__ == "__main__":
    checks.run(test)
