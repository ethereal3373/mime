"""
test_new_rules.py - security: allow rules that appear between two starts get
noticed (security review, finding 3).

Something other than the user (for example an agent's own file tool) could
add a rule to config.json. Second Screen remembers the rules of its last
start, next to the config file. At the next start, new ones make it play the
"attention" sound and tell the agent to tell the user first.

  - no remembered list yet: every rule counts as new; then it is remembered
  - the same rules again: nothing new
  - a rule added: only that one is new
  - a rule's title filter removed (plain name or full path): counts as new
  - the setup check shows it (NOTE) without changing what is remembered
  - a real server start: list_windows says "TELL THE USER FIRST" with the rule

Uses temporary configs in scratch/, never yours.
Run:  .venv\\Scripts\\python.exe -m tests.test_new_rules
"""

import json
import os
import subprocess
import sys
from pathlib import Path

from second_screen import check
from second_screen.safety import Safety

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-new-rules-config.json"


def write_rules(programs):
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(json.dumps({"allow": [{"program": p} for p in programs]}), encoding="utf-8")


def write_rule_objects(rules):
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(json.dumps({"allow": rules}), encoding="utf-8")


def list_windows_note():
    """Start a real server with the test config, call list_windows, return its note."""
    messages = [
        {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
            "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "t", "version": "0"}}},
        {"jsonrpc": "2.0", "method": "notifications/initialized"},
        {"jsonrpc": "2.0", "id": 2, "method": "tools/call", "params": {"name": "list_windows", "arguments": {}}},
    ]
    env = dict(os.environ, SECOND_SCREEN_CONFIG=str(CONFIG), PYTHONPATH=str(ROOT))
    process = subprocess.Popen([sys.executable, "-P", "-m", "second_screen.server"], cwd=ROOT, env=env,
                               stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                               text=True, encoding="utf-8", creationflags=0x08000000)
    for message in messages:
        process.stdin.write(json.dumps(message) + "\n")
        process.stdin.flush()
        if "id" in message:
            while True:
                answer = json.loads(process.stdout.readline())
                if answer.get("id") == message["id"]:
                    break
    process.stdin.close()
    process.wait(30)
    if answer["result"].get("isError"):   # e.g. BUSY: another session's server leads
        return "ERROR: " + answer["result"]["content"][0]["text"]
    content = answer["result"].get("structuredContent") or json.loads(answer["result"]["content"][0]["text"])
    return content.get("result", content).get("note", "")


def main():
    results = []
    write_rules(["notepad.exe"])
    safety = Safety(CONFIG)
    safety.seen_rules_path().unlink(missing_ok=True)

    results.append(("first start: every rule counts as new",
                    safety.new_rules_since_last_start() == ["notepad.exe"], ""))
    results.append(("same rules again: nothing new", Safety(CONFIG).new_rules_since_last_start() == [], ""))

    # A rule that allows MORE windows than before counts as new - also a full-path
    # rule whose title filter was removed (security re-check, finding 13).
    for program in ("notepad.exe", r"C:\Windows\notepad.exe"):
        write_rule_objects([{"program": program, "title_contains": "test.txt"}])
        Safety(CONFIG).new_rules_since_last_start()
        write_rule_objects([{"program": program}])
        widened = Safety(CONFIG).new_rules_since_last_start()
        kind = "full-path" if "\\" in program else "plain-name"
        results.append((f"{kind} rule with its title filter removed counts as new",
                        len(widened) == 1 and "title" not in widened[0], str(widened)))
    write_rules(["notepad.exe"])
    Safety(CONFIG).new_rules_since_last_start()

    write_rules(["notepad.exe", "mspaint.exe"])
    os.environ["SECOND_SCREEN_CONFIG"] = str(CONFIG)
    status, found, _ = check.check_config()
    results.append(("the setup check shows the new rule", status == "NOTE" and "mspaint.exe" in found, status))
    results.append(("the setup check doesn't change what is remembered",
                    Safety(CONFIG).new_rules_since_last_start(remember=False) == ["mspaint.exe"], ""))

    note = list_windows_note()
    results.append(("server start with a new rule: the agent is told to tell the user",
                    "TELL THE USER FIRST" in note and "mspaint.exe" in note and "notepad.exe" not in note, ""))
    results.append(("after that start the rule is remembered",
                    Safety(CONFIG).new_rules_since_last_start(remember=False) == [], ""))
    note = list_windows_note()
    results.append(("next start without changes: no warning", "TELL THE USER" not in note, ""))

    CONFIG.unlink(missing_ok=True)
    safety.seen_rules_path().unlink(missing_ok=True)
    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    return 0 if results and all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
