"""
test_nonsense.py - trying to break mime.exe from outside.

  1. thousands of random and damaged messages: each question gets exactly one answer,
     and Mime still works afterwards;
  2. extreme numbers and texts for every tool, on a real window;
  3. a window that closes in the middle of every kind of action;
  4. a program that is frozen: Mime says so, in a reasonable time;
  5. hours of work in short: memory, handles and drawing objects must not grow;
  6. Claude Code goes away in the middle of an action: Mime ends soon, too.

The numbers are random, but the same at every run.

Run:  .venv\\Scripts\\python.exe tools\\hidden_test.py test_nonsense
      ...with --long: 2800 actions instead of 175, about half an hour
"""

import ctypes
import json
import random
import subprocess
import sys
import threading
import time
from ctypes import wintypes

from tests.support import checks, server, win32

TOOLS = {tool["name"]: tool["inputSchema"]["properties"] for tool in json.loads((server.ROOT / "rust/src/tools.json").read_text(encoding="utf-8"))}
IN_A_WINDOW = [name for name, arguments in TOOLS.items() if "window_id" in arguments]
RULES = {"allow": [{"program": "test_window.exe"}], "preview": "hotkey_only"}


class Conversation(server.Running):
    """Like Running, but a test can send anything, and answers are collected beside."""

    def __init__(self):
        super().__init__()
        self.answers, self.wrong = {}, []
        threading.Thread(target=self.read, daemon=True).start()

    def read(self):
        for line in self.process.stdout:
            try:
                answer = json.loads(line)
                for one in answer if isinstance(answer, list) else [answer]:
                    self.answers.setdefault(json.dumps(one.get("id")), []).append(one)
            except ValueError:
                self.wrong.append(line)

    def send(self, line):
        self.process.stdin.write(line.replace("\n", " ") + "\n")
        self.process.stdin.flush()

    def ask(self, number, tool, arguments, seconds=30):
        """The text of the answer; None: there was none in time."""
        self.send(json.dumps({"jsonrpc": "2.0", "id": number, "method": "tools/call", "params": {"name": tool, "arguments": arguments}}))
        return self.answer(number, seconds)

    def answer(self, number, seconds=30):
        key = json.dumps(number)
        if not server.wait_until(lambda: key in self.answers, seconds):
            return None
        answer = self.answers[key][0]
        content = answer.get("result", {}).get("content", [{}])
        return " ".join(part.get("text", "(a picture)") for part in content) or json.dumps(answer)


def some_value(dice, deep=2):
    kinds = [None, True, False, 0, -1, 1.5, 1e300, 2**31, 2**63, -2**63, 2**70, "", "x", "é😀", "\0", "a" * 5000, "ctrl+s", "up", "still"]
    if deep and dice.random() < 0.2:
        return dice.choice([[some_value(dice, deep - 1) for _ in range(dice.randrange(3))], {dice.choice(["x", "name", "id"]): some_value(dice, deep - 1)}])
    return dice.choice(kinds)


def damaged(dice, text):
    for _ in range(dice.randrange(1, 4)):
        at = dice.randrange(len(text) + 1)
        text = dice.choice([text[:at], text[:at] + dice.choice('{}[]",:\\0é \x01') + text[at:], text[:at] + text[at + 1:], text[at:] + text[:at]])
    return text


def messages(check):
    """No window is allowed here, so nothing can happen to anything."""
    server.write_config({"allow": [], "preview": "hotkey_only"})
    dice, mime = random.Random(1), Conversation()
    asked = set()
    try:
        for number in range(1000, 4000):
            message = {"jsonrpc": "2.0", "id": number, "method": dice.choice(["tools/call", "tools/call", "ping", "tools/list", "initialize", "no/such"])}
            if dice.random() < 0.9:
                name = dice.choice([*TOOLS, "", "fly"])
                arguments = {key: some_value(dice) for key in TOOLS.get(name, ["x"]) if dice.random() < 0.8}
                message["params"] = dice.choice([{"name": name, "arguments": arguments}, {"name": some_value(dice)}, some_value(dice)])
            text = json.dumps(message)
            if dice.random() < 0.4:
                mime.send(damaged(dice, text))
            else:
                asked.add(number)
                mime.send(text)
        all_there = server.wait_until(lambda: all(str(number) in mime.answers for number in asked), 60)
        check(f"{len(asked)} odd questions among 3000 messages: each gets an answer", all_there,
              [number for number in asked if str(number) not in mime.answers][:5])
        check("  ...exactly one", all(len(mime.answers.get(str(number), [])) == 1 for number in asked))
        check("  ...and every line Mime prints is JSON", not mime.wrong, mime.wrong[:3])
        for text in ("[" * 100_000, '{"a":' * 100_000, '"' + "x" * 5_000_000, "\0" * 1000, "﻿{}"):
            mime.send(text)
        check("endless brackets, a text of 5 MB, zeros: it still works", "No windows are allowed" in (mime.ask("after", "list_windows", {}) or ""))
        check("  ...and nothing went wrong inside", not any("Error executing" in json.dumps(answer) for answer in mime.answers.values()),
              [answer for answer in mime.answers.values() if "Error executing" in json.dumps(answer)][:2])
    finally:
        mime.end()


def extremes(check):
    server.write_config(RULES)
    process, window = server.open_test_window()
    dice, mime = random.Random(2), Conversation()
    numbers = [0, 1, -1, 639, 640, 2**31 - 1, 2**31, -2**31, 2**63 - 1, -2**63]
    texts = ["", "a", "\r\n\t", "\0x", "é😀" * 50, "x" * 100_000, "ctrl", "ctrl+", "++", "shift+ctrl+shift+a"]
    silent, broken, count = [], [], 0
    try:
        for tool in IN_A_WINDOW:
            for _ in range(25):
                arguments = {"window_id": int(window)}
                for key, about in TOOLS[tool].items():
                    kind = json.dumps(about)
                    if key == "window_id" or dice.random() < 0.2:
                        continue
                    if key == "seconds":
                        arguments[key] = dice.choice([0, -1, 0.05, 0.2, 1e300, 5e-324])
                    elif "enum" in kind:
                        arguments[key] = dice.choice(about.get("enum") or ["?"])
                    elif "integer" in kind:
                        arguments[key] = dice.choice(numbers)
                    elif "number" in kind:
                        arguments[key] = dice.choice([0, 0.1, -1, 1e300])
                    elif "boolean" in kind:
                        arguments[key] = dice.random() < 0.5
                    else:
                        arguments[key] = dice.choice(texts)
                count += 1
                said = mime.ask(f"{tool} {count}", tool, arguments, 40)
                if said is None:
                    silent.append((tool, str(arguments)[:200]))
                elif "Error executing" in said or "STOPPED" in said:
                    broken.append((tool, str(arguments)[:200], said[:200]))
        check(f"{count} calls with extreme numbers and texts: each gets an answer", not silent, silent[:3])
        check("  ...and none breaks anything", not broken and win32.user32.IsWindow(window), broken[:3])
    finally:
        mime.end()
        process.kill()


def vanishing_windows(check):
    server.write_config(RULES)
    dice, mime = random.Random(3), Conversation()
    wrong, count = [], 0
    try:
        for tool, arguments in (("screenshot_window", {}), ("click", dict(x=320, y=240)), ("type_text", dict(text="x" * 2000, replace_all=True)),
                                ("press_keys", dict(keys="ctrl+a")), ("scroll", dict(x=320, y=240, amount=20)), ("move_to_agent_screen", {}),
                                ("wait_for_change", dict(seconds=5)), ("wait_for_change", dict(seconds=5, until="still")),
                                ("record_window", dict(seconds=1, pictures=9))):
            for _ in range(4):
                process, window = server.open_test_window()
                count += 1
                mime.send(json.dumps({"jsonrpc": "2.0", "id": count, "method": "tools/call",
                                      "params": {"name": tool, "arguments": {"window_id": int(window), **arguments}}}))
                time.sleep(dice.choice([0, 0.01, 0.05, 0.2, 0.4]))
                process.kill()
                said = mime.answer(count, 20)
                if said is None or "Error executing" in said or "STOPPED" in said:
                    wrong.append((tool, said))
        check(f"a window closes in the middle of an action ({count} times): always a sensible answer", not wrong, wrong[:4])
        check("  ...and the next question works", (mime.ask("after", "list_windows", {}) or "").startswith("{"))
    finally:
        mime.end()


def frozen(check):
    server.write_config(RULES)
    process, window = server.open_test_window()
    mime = Conversation()
    try:
        mime.ask("before", "screenshot_window", {"window_id": int(window)})
        server.freeze(process.pid)
        for tool, arguments in (("screenshot_window", {}), ("type_text", dict(text="x")), ("click", dict(x=320, y=240)), ("press_keys", dict(keys="a")),
                                ("wait_for_change", dict(seconds=3)), ("record_window", {}), ("move_to_agent_screen", {}), ("list_windows", None)):
            began = time.time()
            said = mime.ask(f"frozen {tool}", tool, {} if arguments is None else {"window_id": int(window), **arguments}, 30)
            took = time.time() - began
            check(f"a frozen program, {tool}: an answer in {took:.0f} s", said and took < 15 and "Error executing" not in said, (took, said))
        server.freeze(process.pid, False)
        time.sleep(0.5)
        said = mime.ask("again", "screenshot_window", {"window_id": int(window)})
        check("  ...it goes on: everything works again", said == "(a picture)", said)
    finally:
        mime.end()
        process.kill()


def frozen_and_hidden(check):
    """The same with a program on the invisible desktop, and then it is stopped."""
    server.write_config({"allow": [], "project_folders": [str(server.EXAMPLES)], "preview": "hotkey_only"})
    mime = Conversation()
    try:
        about = json.loads(mime.ask("start", "start_program", {"program": str(server.EXAMPLES / "test_window.exe"), "folder": str(server.EXAMPLES)}))
        window, pid = about["windows"][0]["window_id"], server.process_tree(mime.process.pid)[1]
        server.freeze(pid)
        for tool, arguments in (("click", dict(x=320, y=240)), ("hold_keys", dict(keys="right", seconds=1)), ("type_text", dict(text="x")),
                                ("drag", dict(from_x=100, from_y=100, to_x=200, to_y=200)), ("screenshot_window", {})):
            began = time.time()
            said = mime.ask(f"hidden {tool}", tool, {"window_id": window, **arguments}, 30)
            check(f"a frozen hidden program, {tool}: Mime says so, in {time.time() - began:.0f} s", said and "doesn't react" in said, said)
        began = time.time()
        said = mime.ask("stop", "stop_program", {"program_id": about["program_id"]}, 30)
        check(f"  ...and it can be stopped, in {time.time() - began:.0f} s", said and server.process_tree(mime.process.pid)[1:] == [], said)
    finally:
        mime.end()


def usage(process):
    """(memory in MB, handles, drawing objects, window objects) of a running program."""
    handle, count, kernel32 = wintypes.HANDLE(int(process._handle)), wintypes.DWORD(), ctypes.windll.kernel32
    kernel32.GetProcessHandleCount(handle, ctypes.byref(count))
    text = subprocess.run(["powershell", "-NoProfile", "-Command", f"(Get-Process -Id {process.pid}).PrivateMemorySize64"], capture_output=True, text=True)
    objects = [ctypes.windll.user32.GetGuiResources(handle, kind) for kind in (0, 1)]
    return int(text.stdout) / 2**20, count.value, *objects


def long_work(check):
    rounds = 400 if "--long" in sys.argv else 25
    server.write_config({**RULES, "preview": "at_start"})
    process, window = server.open_test_window()
    mime = Conversation()
    calls = [("list_windows", {}), ("screenshot_window", {}), ("click", dict(x=320, y=240)), ("type_text", dict(text="All new", replace_all=True)),
             ("press_keys", dict(keys="ctrl+home")), ("record_window", dict(seconds=0.2, pictures=3)), ("wait_for_change", dict(seconds=0.2))]
    try:
        def work(times, name):
            for number in range(times):
                for tool, arguments in calls:
                    arguments = arguments if tool == "list_windows" else {"window_id": int(window), **arguments}
                    said = mime.ask(f"{name} {number} {tool}", tool, arguments)
                    if said is None or "Error" in said or "STOPPED" in said:
                        return tool, said
            return None
        trouble = work(10, "warm up")
        before = usage(mime.process)
        trouble = trouble or work(rounds, "work")
        after = usage(mime.process)
        check(f"{rounds * len(calls)} actions, one after the other, with the preview open: all work", not trouble, trouble)
        check(f"  ...memory stays ({before[0]:.1f} -> {after[0]:.1f} MB)", after[0] < before[0] + 5, (before, after))
        check(f"  ...and so do handles ({before[1]} -> {after[1]}), drawing objects ({before[2]} -> {after[2]}) and window objects",
              after[1] < before[1] + 10 and after[2] < before[2] + 10 and after[3] < before[3] + 5, (before, after))
    finally:
        mime.end()
        process.kill()


def claude_goes_away(check):
    server.write_config(RULES)
    process, window = server.open_test_window()
    mime = Conversation()
    try:
        mime.ask("first", "screenshot_window", {"window_id": int(window)})
        mime.send(json.dumps({"jsonrpc": "2.0", "id": 1, "method": "tools/call",
                              "params": {"name": "wait_for_change", "arguments": {"window_id": int(window), "seconds": 60}}}))
        time.sleep(1)
        began = time.time()
        mime.process.stdin.close()
        try:
            code = mime.process.wait(10)
        except subprocess.TimeoutExpired:
            code = None
        check(f"Claude Code goes away during a long wait: Mime ends after {time.time() - began:.1f} s, normally", code == 0, code)
    finally:
        mime.process.kill()
        process.kill()


def test(check):
    messages(check)
    extremes(check)
    vanishing_windows(check)
    frozen(check)
    frozen_and_hidden(check)
    claude_goes_away(check)
    long_work(check)


if __name__ == "__main__":
    checks.run(test)
