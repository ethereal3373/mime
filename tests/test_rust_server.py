"""
test_rust_server.py - the Rust version (rust/target/release/mime.exe) must
answer EXACTLY like the Python version. Both servers are started the way
Claude Code starts them and get the same questions (docs/rust-plan.md).

Through the official MCP client:
  - the handshake works, and both offer the same 8 tools with the same
    descriptions and arguments, and the same instructions;
  - list_windows gives the same windows and note for many configs: empty,
    the Notepad test window, full paths (also with %SystemRoot%), blocked
    programs, Word and Excel, and a rule for every program with a window open.
Raw messages (one JSON line at a time), same answers from both:
  - ping, notifications, a batch, bad JSON, an unknown method, an unknown
    tool, missing or wrong arguments.
A broken config.json: neither server starts.
Safety (Rust step 3), same behaviour from both:
  - one server leads, a second answers BUSY, also a Python and a Rust one
    together (they share the lock); when the lead ends, the other takes over;
  - the stop key (a WM_HOTKEY message to the server's hotkey thread, which is
    what Windows sends; no key is pressed): everything refused afterwards;
  - if another program holds Ctrl+Alt+F12, the server refuses everything;
  - the notice about allow rules that are new since the last start;
  - other windows: "Not allowed" with the same words.
And the Rust version's own tests (`cargo test`), e.g. Ctrl+Alt+F11 and its
guard (quiet = PASS, one fake F24 key-up = FAIL, a rule break stops everything).
The Python guard watches mime.exe through a whole session from outside (a
checker in another language can't share the program's mistakes), and
mime.exe must not contain any function that makes fake input.

The tools other than list_windows aren't ported yet: with an allowed window
they say so. Needs: `cargo build --release` in rust/ (else skipped), and the
Notepad test window (scratch/test.txt).

Run:  .venv\\Scripts\\python.exe -m tests.test_rust_server
"""

import asyncio
import json
import os
import subprocess
import sys
import time
from pathlib import Path

from mcp import ClientSession
from mcp.client.stdio import StdioServerParameters, stdio_client

from mime import win32
from mime.check import server_running
from mime.guard import Guard

ROOT = Path(__file__).resolve().parent.parent
RUST_EXE = ROOT / "rust" / "target" / "release" / "mime.exe"
SCRATCH = ROOT / "scratch"
CONFIG = SCRATCH / "test-rust-config.json"
SERVERS = {"Python": [sys.executable, "-P", "-m", "mime.server"], "Rust": [str(RUST_EXE), "serve"]}
SEEN_RULES = SCRATCH / "test-rust-config.seen-rules.json"   # the servers' memory of the rules


def write_config(data):
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(data if isinstance(data, str) else json.dumps(data), encoding="utf-8")


def forget_seen_rules():
    """So each server sees the rules as new, and both give the same notice."""
    SEEN_RULES.unlink(missing_ok=True)


async def ask_through_mcp(command):
    """Handshake, tools, instructions and list_windows from one server."""
    forget_seen_rules()
    params = StdioServerParameters(command=command[0], args=command[1:], cwd=str(ROOT),
                                   env={**os.environ, "MIME_CONFIG": str(CONFIG)})
    async with stdio_client(params) as (read, write):
        async with ClientSession(read, write) as session:
            hello = await session.initialize()
            tools = [tool.model_dump(exclude_none=True, by_alias=True)
                     for tool in (await session.list_tools()).tools]
            listed = await session.call_tool("list_windows", {})
            data = dict(listed.structured_content)
            others = {}
            for tool in ("screenshot_window", "move_back"):
                answer = await session.call_tool(tool, {"window_id": 1})
                others[tool] = (answer.is_error, " ".join(getattr(p, "text", "") for p in answer.content))
            return {"name": hello.server_info.name, "instructions": hello.instructions,
                    "protocol": hello.protocol_version, "tools": tools, "list": data, "others": others}


def ask_raw(command, lines, answers_expected):
    """Send raw lines, collect the answers (JSON) the server writes back."""
    process = subprocess.run(command, input="".join(line + "\n" for line in lines), cwd=ROOT,
                             capture_output=True, text=True, encoding="utf-8", timeout=30,
                             env={**os.environ, "MIME_CONFIG": str(CONFIG)})
    answers = [json.loads(line) for line in process.stdout.splitlines() if line.strip()]
    answers.sort(key=lambda answer: json.dumps(answer.get("id"), sort_keys=True))
    return answers if len(answers) == answers_expected else answers + ["(wrong number of answers)"]


RAW = [
    ('{"jsonrpc":"2.0","id":1,"method":"ping"}', 1),
    ('{"jsonrpc":"2.0","method":"notifications/initialized"}', 0),
    ('[{"jsonrpc":"2.0","id":"a","method":"ping"},{"jsonrpc":"2.0","id":"b","method":"ping"}]', 2),
    ('this is not JSON', 1),
    ('{"jsonrpc":"2.0","id":2}', 1),
    ('{"jsonrpc":"2.0","id":3,"method":"resources/list"}', 1),
    ('{"jsonrpc":"2.0","id":4,"method":"initialize","params":{"protocolVersion":"1999-01-01"}}', 1),
    ('{"jsonrpc":"2.0","id":5,"method":"tools/call","params":{"name":"fly"}}', 1),
    ('{"jsonrpc":"2.0","id":6,"method":"tools/call"}', 1),
    ('{"jsonrpc":"2.0","id":7,"method":"tools/call","params":{"name":"click","arguments":{"window_id":1}}}', 1),
    ('{"jsonrpc":"2.0","id":8,"method":"tools/call","params":{"name":"click","arguments":{"window_id":"x","x":1,"y":2}}}', 1),
    ('{"jsonrpc":"2.0","id":9,"method":"tools/call","params":{"name":"click","arguments":{"window_id":1,"x":1.5,"y":2}}}', 1),
    ('{"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"scroll","arguments":{"window_id":1,"x":1,"y":2,"direction":"sideways"}}}', 1),
    ('{"jsonrpc":"2.0","id":11,"method":"tools/call","params":{"name":"type_text","arguments":{"window_id":1,"text":5}}}', 1),
    ('{"jsonrpc":"2.0","id":12,"method":"tools/call","params":{"name":"click","arguments":[1,2]}}', 1),
    ('{"jsonrpc":"2.0","id":13,"method":"tools/call","params":{"name":"press_keys","arguments":{"window_id":1,"keys":"enter","x":null,"y":true}}}', 1),
]


NEEDS_NOTEPAD = {"the Notepad test window", "Notepad by full path", "Notepad by a path with a variable"}


def configs():
    """(name, config) pairs to compare list_windows on."""
    programs = sorted({win32.process_name(win32.thread_and_process(h)[1]).lower()
                       for h in win32.top_level_windows()} - {"?"})
    # Notepad's real path (on Windows 11 the Store app, not System32), also
    # written with a variable (%ProgramFiles%), other letter case and "/":
    notepads = [win32.process_path(win32.thread_and_process(h)[1]) for h in win32.top_level_windows()
                if win32.class_name(h) == "Notepad"]
    real = notepads[0] if notepads else r"C:\Windows\System32\notepad.exe"
    variable = "ProgramFiles" if "WindowsApps" in real else "SystemRoot"
    prefix = os.environ.get(variable, "")
    with_variable = (f"%{variable}%" + real[len(prefix):] if prefix and real.lower().startswith(prefix.lower())
                     else real).upper().replace("\\", "/")
    yield "empty allow-list", {"allow": []}
    yield "no allow-list at all", {"preview": "when_used"}
    yield "the Notepad test window", {"allow": [{"program": "notepad.exe", "title_contains": "test.txt"}]}
    yield "Notepad by full path", {"allow": [{"program": real}]}
    yield "Notepad by a path with a variable", {"allow": [{"program": with_variable}]}
    yield "Notepad by a wrong path", {"allow": [{"program": r"C:\Elsewhere\notepad.exe"}]}
    yield "Notepad, title not matching", {"allow": [{"program": "notepad.exe", "title_contains": "no such title"}]}
    yield "blocked programs only", {"allow": [{"program": p} for p in ("cmd.exe", "explorer.exe", "claude.exe")]}
    yield "Word and Excel", {"allow": [{"program": "winword.exe"}, {"program": "EXCEL.EXE"}]}
    yield f"every program with a window open ({len(programs)})", {"allow": [{"program": p} for p in programs]}
    yield "odd rules", {"allow": [{"program": ""}, {"title_contains": "x"}, {"program": 5}, {"program": None}]}


class Running:
    """One server, kept running, spoken to with raw JSON lines (like Claude Code)."""

    def __init__(self, who):
        self.who = who
        self.process = subprocess.Popen(SERVERS[who], cwd=ROOT, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                                        stderr=subprocess.DEVNULL, text=True, encoding="utf-8",
                                        env={**os.environ, "MIME_CONFIG": str(CONFIG)})
        self.next_id = 0
        self.request("initialize", {"protocolVersion": "2025-11-25", "capabilities": {},
                                    "clientInfo": {"name": "test", "version": "0"}})

    def request(self, method, params):
        self.next_id += 1
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": self.next_id, "method": method,
                                             "params": params}) + "\n")
        self.process.stdin.flush()
        return json.loads(self.process.stdout.readline())

    def call(self, tool, **arguments):
        """(is_error, text, structured content) of one tool call."""
        result = self.request("tools/call", {"name": tool, "arguments": arguments})["result"]
        return (bool(result.get("isError")), result["content"][0].get("text", "(a picture)"),
                result.get("structuredContent"))

    def press_stop_key(self):
        """What Windows does when Ctrl+Alt+F12 is pressed: a WM_HOTKEY message (id 1)
        to the thread that registered it. Sent to every thread of the server."""
        for thread in threads_of(process_tree(self.process.pid)):
            win32.user32.PostThreadMessageW(thread, win32.WM_HOTKEY, 1, 0)
        time.sleep(0.5)

    def end(self):
        self.process.stdin.close()
        self.process.wait(10)


def process_tree(pid):
    """pid and its children (the Python server runs behind a small launcher)."""
    found = [pid]
    snapshot = subprocess.run(["powershell", "-NoProfile", "-Command",
                               f"(Get-CimInstance Win32_Process -Filter 'ParentProcessId={pid}').ProcessId"],
                              capture_output=True, text=True).stdout.split()
    return found + [int(child) for child in snapshot if child.isdigit()]


def threads_of(pids):
    """All thread ids of these processes (Toolhelp snapshot)."""
    import ctypes
    from ctypes import wintypes

    class THREADENTRY32(ctypes.Structure):
        _fields_ = [("dwSize", wintypes.DWORD), ("cntUsage", wintypes.DWORD), ("th32ThreadID", wintypes.DWORD),
                    ("th32OwnerProcessID", wintypes.DWORD), ("tpBasePri", wintypes.LONG),
                    ("tpDeltaPri", wintypes.LONG), ("dwFlags", wintypes.DWORD)]
    kernel32 = ctypes.windll.kernel32
    kernel32.CreateToolhelp32Snapshot.restype = wintypes.HANDLE
    snapshot = kernel32.CreateToolhelp32Snapshot(0x4, 0)          # TH32CS_SNAPTHREAD
    entry = THREADENTRY32()
    entry.dwSize = ctypes.sizeof(entry)
    threads = []
    ok = kernel32.Thread32First(snapshot, ctypes.byref(entry))
    while ok:
        if entry.th32OwnerProcessID in pids:
            threads.append(entry.th32ThreadID)
        ok = kernel32.Thread32Next(snapshot, ctypes.byref(entry))
    kernel32.CloseHandle(snapshot)
    return threads


def safety_checks(check):
    """The lead, BUSY, the stop key and the notice: the same behaviour from both."""
    notepad_rule = {"allow": [{"program": "notepad.exe", "title_contains": "test.txt"}]}
    write_config(notepad_rule)
    notepad = next((h for h in win32.top_level_windows() if win32.class_name(h) == "Notepad"
                    and "test.txt" in win32.window_text(h)), None)

    # The lead and BUSY, in every pairing (a Python and a Rust server share the lock).
    for first, second in (("Python", "Python"), ("Python", "Rust"), ("Rust", "Rust"), ("Rust", "Python")):
        lead, waiting = Running(first), Running(second)
        try:
            lead_answer, busy_answer = lead.call("list_windows"), waiting.call("list_windows")
            lead.end()
            time.sleep(0.5)
            taken_over = waiting.call("list_windows")
        finally:
            waiting.end()
        check(f"{first} leads, {second} waits and answers BUSY",
              not lead_answer[0] and busy_answer[0] and busy_answer[1].startswith("BUSY: "), busy_answer[1][:80])
        check(f"  ...and {second} takes over when {first} ends", not taken_over[0], taken_over[1][:80])
        if (first, second) == ("Rust", "Python"):
            python_busy = busy_answer[1]
        if (first, second) == ("Python", "Rust"):
            rust_busy = busy_answer[1]
    check("BUSY: the same words from both", python_busy == rust_busy, f"{python_busy} / {rust_busy}")

    # Other windows, and tools not ported yet (with the allowed Notepad window).
    answers = {}
    for who in SERVERS:
        server = Running(who)
        try:
            taskbar = win32.user32.FindWindowW("Shell_TrayWnd", None)
            answers[who] = [server.call("click", window_id=65548, x=1, y=1)[:2],
                            server.call("move_back", window_id=int(taskbar or 0))[:2],
                            server.call("screenshot_window", window_id=int(notepad or 0))[:2]]
        finally:
            server.end()
    check("not allowed: unknown window, the taskbar (same words)", answers["Python"][:2] == answers["Rust"][:2],
          f"{answers['Python'][:2]} / {answers['Rust'][:2]}")
    error, text = answers["Rust"][2]
    check("Rust: a tool not ported yet says so (allowed window)", notepad and error
          and "isn't in the Rust version" in text, text[:100])

    # The stop key.
    stopped = {}
    for who in SERVERS:
        server = Running(who)
        try:
            before = server.call("list_windows")
            server.press_stop_key()
            after = server.call("list_windows")
            action = server.call("move_back", window_id=int(notepad or 0))
        finally:
            server.end()
        check(f"{who}: the stop key empties the list", len(before[2]["windows"]) == 1
              and after[2]["windows"] == [] and after[2]["note"].startswith("STOPPED by the user"), after[1][:100])
        stopped[who] = (after[2]["note"], action[:2])
    check("after the stop key: the same answers from both", stopped["Python"] == stopped["Rust"],
          f"{stopped['Python']} / {stopped['Rust']}")
    check("  ...and actions answer STOPPED", stopped["Rust"][1][0] and stopped["Rust"][1][1].startswith("STOPPED: "),
          stopped["Rust"][1][1][:80])

    # Another program holds Ctrl+Alt+F12: no stop key, so nothing may happen.
    held = win32.user32.RegisterHotKey(None, 99, 0x0002 | 0x0001 | 0x4000, 0x7B)
    unavailable = {}
    try:
        for who in SERVERS:
            server = Running(who)
            try:
                unavailable[who] = server.call("list_windows")[2]
            finally:
                server.end()
    finally:
        if held:
            win32.user32.UnregisterHotKey(None, 99)
    check("stop key taken by another program: both refuse everything", held
          and unavailable["Python"] == unavailable["Rust"] and unavailable["Rust"]["windows"] == []
          and unavailable["Rust"]["note"].startswith("STOPPED"), str(unavailable)[:200])

    # The notice about new rules: once, then remembered, and Python and Rust share the memory.
    forget_seen_rules()
    notes = []
    for who in ("Rust", "Rust", "Python"):
        server = Running(who)
        try:
            notes.append(server.call("list_windows")[2]["note"])
        finally:
            server.end()
    check("new rules: Rust tells once, then remembers (also for Python)",
          "TELL THE USER FIRST" in notes[0] and "notepad.exe" in notes[0]
          and "TELL THE USER FIRST" not in notes[1] and "TELL THE USER FIRST" not in notes[2], str(notes)[:200])


def main():
    if not RUST_EXE.exists():
        print("OK   skipped: rust/target/release/mime.exe is not built (cargo build --release in rust/)")
        return 0
    if server_running():
        print("FAIL another Mime server is running (e.g. Claude Code's own): stop it first, "
              "else the test servers only answer BUSY")
        return 1
    results = []

    def check(name, ok, detail=""):
        results.append((name, bool(ok), detail))

    write_config({"allow": []})
    first = {who: asyncio.run(ask_through_mcp(command)) for who, command in SERVERS.items()}
    python, rust = first["Python"], first["Rust"]
    check("both answer the MCP handshake as 'mime'", python["name"] == rust["name"] == "mime")
    check("same protocol version", python["protocol"] == rust["protocol"], f"{python['protocol']} / {rust['protocol']}")
    check("same instructions for Claude", python["instructions"] == rust["instructions"])
    check("same 8 tools, descriptions and arguments", python["tools"] == rust["tools"],
          f"{[t['name'] for t in python['tools']]} / {[t['name'] for t in rust['tools']]}")
    check("same refusal for a window that isn't allowed", python["others"] == rust["others"],
          f"{python['others']} / {rust['others']}")

    for name, config in configs():
        write_config(config)
        answers = {who: asyncio.run(ask_through_mcp(command))["list"] for who, command in SERVERS.items()}
        same = answers["Python"] == answers["Rust"]
        count = len(answers["Python"]["windows"])
        check(f"list_windows, {name}: same answer ({count} window(s))", same,
              f"Python {len(answers['Python']['windows'])}, Rust {len(answers['Rust']['windows'])}")
        if name in NEEDS_NOTEPAD:          # else the comparison proves little
            check(f"  ...and it found the Notepad test window", count == 1,
                  "is the Notepad test window (scratch/test.txt) open?")

    write_config({"allow": [{"program": "notepad.exe", "title_contains": "test.txt"}]})
    for line, expected in RAW:
        answers = {who: ask_raw(command, [line], expected) for who, command in SERVERS.items()}
        python_answer, rust_answer = answers["Python"], answers["Rust"]
        if '"initialize"' in line:                     # the versions differ on purpose
            for answer in python_answer + rust_answer:
                if isinstance(answer, dict):
                    answer.get("result", {}).get("serverInfo", {}).pop("version", None)
        check(f"raw: {line[:70]}", python_answer == rust_answer,
              f"Python {python_answer} / Rust {rust_answer}"[:300])

    for broken in ("{not json", "[1, 2]", '{"allow": "notepad.exe"}', '{"allow": ["notepad.exe"]}'):
        write_config(broken)
        codes = {}
        for who, command in SERVERS.items():
            process = subprocess.run(command, input='{"jsonrpc":"2.0","id":1,"method":"ping"}\n', cwd=ROOT,
                                     capture_output=True, text=True, timeout=30,
                                     env={**os.environ, "MIME_CONFIG": str(CONFIG)})
            codes[who] = (process.returncode, process.stdout.strip())
        check(f"broken config {broken!r}: neither starts", codes["Python"][0] != 0 and codes["Rust"][0] != 0
              and not codes["Python"][1] and not codes["Rust"][1], str(codes))

    safety_checks(check)

    # The Python guard, from outside, watches mime.exe through a whole session.
    write_config({"allow": [{"program": "notepad.exe", "title_contains": "test.txt"}]})
    server = Running("Rust")
    try:
        with Guard(None, target_pid=server.process.pid) as outside:
            for _ in range(3):
                server.call("list_windows")
            server.call("click", window_id=65548, x=1, y=1)
            server.press_stop_key()
            server.call("list_windows")
    finally:
        server.end()
    check("the Python guard watching mime.exe: no fake input, never in front",
          not outside.tool_violations, outside.summary())

    # Fake input must be impossible: mime.exe may not even contain the functions.
    exe = RUST_EXE.read_bytes()
    found = [name for name in (b"SendInput", b"keybd_event", b"mouse_event") if name in exe]
    check("mime.exe contains no fake-input function (SendInput, keybd_event, mouse_event)",
          not found, str(found))
    cargo = Path(os.environ.get("USERPROFILE", "")) / ".cargo" / "bin" / "cargo.exe"
    if cargo.exists():
        process = subprocess.run([str(cargo), "test", "--release", "--quiet"], cwd=ROOT / "rust",
                                 capture_output=True, text=True, timeout=600)
        passed = [line for line in process.stdout.splitlines() if line.startswith("test result: ok")]
        check("the Rust version's own tests pass (cargo test)", process.returncode == 0 and passed,
              (process.stdout + process.stderr)[-300:])

    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {detail}"))
    return 0 if all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
