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

Rust step 2: the tools other than list_windows aren't ported yet; the test
checks they say so. Needs: `cargo build --release` in rust/ (else skipped),
and the Notepad test window (scratch/test.txt) for the Notepad configs.

Run:  .venv\\Scripts\\python.exe -m tests.test_rust_server
"""

import asyncio
import json
import os
import subprocess
import sys
from pathlib import Path

from mcp import ClientSession
from mcp.client.stdio import StdioServerParameters, stdio_client

from mime import win32

ROOT = Path(__file__).resolve().parent.parent
RUST_EXE = ROOT / "rust" / "target" / "release" / "mime.exe"
SCRATCH = ROOT / "scratch"
CONFIG = SCRATCH / "test-rust-config.json"
SERVERS = {"Python": [sys.executable, "-P", "-m", "mime.server"], "Rust": [str(RUST_EXE), "serve"]}
NEW_RULES = " TELL THE USER FIRST"   # Python-only so far: the "new rules" notice (Rust step 3)


def write_config(data):
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(data if isinstance(data, str) else json.dumps(data), encoding="utf-8")


async def ask_through_mcp(command):
    """Handshake, tools, instructions and list_windows from one server."""
    params = StdioServerParameters(command=command[0], args=command[1:], cwd=str(ROOT),
                                   env={**os.environ, "MIME_CONFIG": str(CONFIG)})
    async with stdio_client(params) as (read, write):
        async with ClientSession(read, write) as session:
            hello = await session.initialize()
            tools = [tool.model_dump(exclude_none=True, by_alias=True)
                     for tool in (await session.list_tools()).tools]
            listed = await session.call_tool("list_windows", {})
            data = dict(listed.structured_content)
            data["note"] = data["note"].split(NEW_RULES)[0]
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


def main():
    if not RUST_EXE.exists():
        print("OK   skipped: rust/target/release/mime.exe is not built (cargo build --release in rust/)")
        return 0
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
    check("Rust: tools not ported yet say so (error, not a crash)",
          all(error and "isn't in the Rust version" in text for error, text in rust["others"].values()),
          str(rust["others"]))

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

    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {detail}"))
    return 0 if all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
