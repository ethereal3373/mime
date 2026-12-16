"""
test_claude_code.py - does the plugin do its work inside the real Claude Code?

The real Claude Code program loads this plugin (with the mime.exe built here).
The model's part is played by a small stand-in on this PC, which sends fixed
commands: so no account is needed and nothing is sent over the internet. It
shows that the skill, the start message and the check before commands arrive;
NOT what Claude would choose by itself.

Set MIME_TEST_CLAUDE to the full path of claude.exe if it isn't on the PATH.
You can use the PC normally while it runs.
Run:  .venv\\Scripts\\python.exe -m tests.test_claude_code
"""

import json
import os
import re
import shutil
import subprocess
import sys
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

from tests.support.server import server_running
from tests import test_programs as base
from tests.support import server as rust
from tests.test_programs import PROJECT, PYTHON

CLAUDE = os.environ.get("MIME_TEST_CLAUDE") or shutil.which("claude.exe")
PLUGIN = rust.SCRATCH / "test plugin"
P = str(PROJECT)
MCP = "mcp__plugin_mime_mime__"
# What the stand-in asks for, one after the other: (name, tool, arguments)
PLAN = [
    ("bash", "Bash", {"command": f'"{PYTHON}" win.py', "description": "Run the game"}),
    ("powershell", "PowerShell", {"command": f'& "{PYTHON}" win.py', "description": "Run the game"}),
    ("plain", "Bash", {"command": f'"{PYTHON}" plain.py', "description": "Run a script"}),
    ("marked", "Bash", {"command": f'"{PYTHON}" maybe.py  # mime: ok', "description": "Run a script"}),
    ("start", MCP + "start_program", {"program": PYTHON, "folder": P, "arguments": ["-u", "win.py"]}),
    ("list", MCP + "list_programs", {}),
]


class StandIn(BaseHTTPRequestHandler):
    """Answers like the model's server: the next step of PLAN each time."""
    plan, requests, answers = PLAN, [], {}

    def log_message(self, *_):
        pass

    def do_POST(self):
        request = json.loads(self.rfile.read(int(self.headers.get("content-length", 0))) or b"{}")
        names = [tool.get("name") for tool in request.get("tools", [])]
        text, use = "ok", None
        if "Bash" in names:                                  # the conversation itself (not a title or such)
            self.requests.append(request)
            for message in request["messages"]:
                for block in message["content"] if isinstance(message["content"], list) else []:
                    if block.get("type") == "tool_result":
                        self.answers[block["tool_use_id"]] = (bool(block.get("is_error")), json.dumps(block["content"], ensure_ascii=False))
            left = [step for step in self.plan if f"toolu_{step[0]}" not in self.answers]
            use = left[0] if left else None
        block = {"type": "tool_use", "id": f"toolu_{use[0]}", "name": use[1], "input": {}} if use else {"type": "text", "text": ""}
        delta = {"type": "input_json_delta", "partial_json": json.dumps(use[2])} if use else {"type": "text_delta", "text": text}
        stop = "tool_use" if use else "end_turn"
        message = {"id": "msg_1", "type": "message", "role": "assistant", "model": request.get("model", "x"), "content": [],
                   "stop_reason": None, "stop_sequence": None, "usage": {"input_tokens": 1, "output_tokens": 1}}
        if request.get("stream"):
            events = [{"type": "message_start", "message": message}, {"type": "content_block_start", "index": 0, "content_block": block},
                      {"type": "content_block_delta", "index": 0, "delta": delta}, {"type": "content_block_stop", "index": 0},
                      {"type": "message_delta", "delta": {"stop_reason": stop, "stop_sequence": None}, "usage": {"output_tokens": 1}},
                      {"type": "message_stop"}]
            body, kind = "".join(f"event: {e['type']}\ndata: {json.dumps(e)}\n\n" for e in events).encode(), "text/event-stream"
        else:
            body, kind = json.dumps({**message, "content": [{"type": "text", "text": text}], "stop_reason": "end_turn"}).encode(), "application/json"
        self.send_response(200)
        self.send_header("content-type", kind)
        self.send_header("content-length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)


def main():
    if not CLAUDE or not rust.RUST_EXE.exists():
        print("OK   skipped: claude.exe not found (set MIME_TEST_CLAUDE) or mime.exe not built")
        return 0
    if server_running():
        print("FAIL another Mime server is running (e.g. Claude Code's own): stop it first")
        return 1
    results = []

    def check(name, ok, detail=""):
        results.append(bool(ok))
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {str(detail)[:900]}"), flush=True)

    shutil.rmtree(PROJECT, ignore_errors=True)
    shutil.rmtree(PLUGIN, ignore_errors=True)
    PROJECT.mkdir(parents=True)
    # win.py notes on which desktop it runs, so a visible start can't go unnoticed.
    (PROJECT / "win.py").write_text(
        "import ctypes, tkinter\nu = ctypes.windll.user32\nname = ctypes.create_unicode_buffer(100)\n"
        "u.GetThreadDesktop.restype = ctypes.c_void_p\n"
        "u.GetUserObjectInformationW(ctypes.c_void_p(u.GetThreadDesktop(ctypes.windll.kernel32.GetCurrentThreadId())), 2, name, 200, None)\n"
        "open('desktops.txt', 'a').write(name.value + '\\n')\n"
        "root = tkinter.Tk(); root.title('Mime test game'); root.after(15000, root.destroy); root.mainloop()\n")
    (PROJECT / "plain.py").write_text("print('plain ' + 'script ran')\n")
    (PROJECT / "maybe.py").write_text("if False:\n    import tkinter\nprint('marked ' + 'script ran')\n")
    for part in (".claude-plugin", "skills", "hooks"):
        shutil.copytree(rust.ROOT / part, PLUGIN / part)
    manifest = PLUGIN / ".claude-plugin" / "plugin.json"
    plugin = json.loads(manifest.read_text(encoding="utf-8"))
    plugin["mcpServers"]["mime"] = {"command": str(rust.RUST_EXE), "args": ["serve"], "env": {"MIME_CONFIG": str(rust.CONFIG)}}
    manifest.write_text(json.dumps(plugin), encoding="utf-8")
    base.config()

    stand_in = ThreadingHTTPServer(("127.0.0.1", 0), StandIn)
    threading.Thread(target=stand_in.serve_forever, daemon=True).start()
    env = {name: value for name, value in os.environ.items() if not name.upper().startswith(("ANTHROPIC", "CLAUDE"))}
    env |= {"ANTHROPIC_BASE_URL": f"http://127.0.0.1:{stand_in.server_port}", "ANTHROPIC_API_KEY": "not-a-real-key",
            "CLAUDE_CODE_DISABLE_NONESSENTIAL_TRAFFIC": "1", "CLAUDE_CONFIG_DIR": str(PLUGIN / "claude settings"),
            "CLAUDE_CODE_USE_POWERSHELL_TOOL": "1"}
    words = ([CLAUDE, "-p", "Run the game", "--plugin-dir", str(PLUGIN), "--setting-sources", "project",
                          "--output-format", "stream-json", "--verbose", "--allowedTools", MCP[:-2] + ",Bash,PowerShell"])

    def session():
        return subprocess.run(words, cwd=PROJECT, env=env, capture_output=True, text=True, encoding="utf-8", timeout=150,
                              stdin=subprocess.DEVNULL)

    run = session()
    lines = [json.loads(line) for line in run.stdout.splitlines() if line.startswith("{")]
    start = next((line for line in lines if line.get("subtype") == "init"), {})
    check("Claude Code loads the plugin and Mime connects",
          any(server["name"] == "plugin:mime:mime" and server["status"] in ("connected", "cached") for server in start.get("mcp_servers", [])),
          (start.get("mcp_servers"), run.stdout[-600:], run.stderr[-600:]))
    check("both skills are there", {"mime:mime", "mime:run-hidden"} <= set(start.get("skills", [])), start.get("skills"))
    told = json.dumps(StandIn.requests[0], ensure_ascii=False) if StandIn.requests else ""
    check("the start message arrives, with the allowed folder", "never start it" in told and "start_program" in told
          and json.dumps(P)[1:-1] in told, told[-600:])
    check("  ...and what the skill is for", "WITHOUT its window opening" in told)
    none = (None, "(no answer)")
    for step, shell in (("bash", "Bash"), ("powershell", "PowerShell")):
        error, text = StandIn.answers.get(f"toolu_{step}", none)
        check(f"{shell}: a command that would open a window is refused, with the reason", error and "Mime: this would open" in text
              and "start_program" in text, (error, text))
    for step, printed in (("plain", "plain script ran"), ("marked", "marked script ran")):
        error, text = StandIn.answers.get(f"toolu_{step}", none)
        check(f"a {step} command runs as always", error is False and printed in text, (error, text))
    error, text = StandIn.answers.get("toolu_start", none)
    check("start_program, as the refusal says, starts it", error is False and "Mime test game" in text, (error, text))
    seen = (PROJECT / "desktops.txt").read_text().split() if (PROJECT / "desktops.txt").exists() else []
    check("the window program only ever ran on the invisible desktop", len(seen) == 1 and seen[0].startswith("Mime-"), seen)
    check("Claude Code ends normally", run.returncode == 0, (run.returncode, run.stderr[-400:]))

    # Mime can't start: Claude's commands must go on as if it weren't there.
    plugin["mcpServers"]["mime"]["command"] = str(PLUGIN / "missing.exe")
    manifest.write_text(json.dumps(plugin), encoding="utf-8")
    StandIn.plan, StandIn.requests, StandIn.answers = PLAN[2:4], [], {}
    run = session()
    check("if Mime can't start, commands run as always", len(StandIn.answers) == 2 and run.returncode == 0
          and not any(error for error, _ in StandIn.answers.values()), (StandIn.answers, run.stdout[-500:]))

    # The deny rules from INSTALL.md (step 4b), tried on a pretend app's private folder.
    rules = re.findall(r"'(Edit\([^']+\))'", (rust.ROOT / "INSTALL.md").read_text(encoding="utf-8").split("## Step 4b")[1].split("## Step 5")[0])
    private = Path.home() / "AppData" / "Local" / "Packages" / "Claude_mimetest"
    files = {name: private / "LocalCache" / "Local" / name / "config.json" for name in ("mime", "other")}
    try:
        for file in files.values():
            file.parent.mkdir(parents=True, exist_ok=True)
            file.write_text("{}")
        StandIn.plan = [(f"{step}_{name}", step, {"file_path": str(file), **more}) for name, file in files.items() for step, more in (
            ("Read", {}), ("Edit", {"old_string": "{}", "new_string": "changed"}), ("Write", {"content": "changed"}))]
        StandIn.requests, StandIn.answers = [], {}
        words[-1] += ",Read,Edit,Write"
        words.extend(["--add-dir", str(private), "--settings", json.dumps({"permissions": {"deny": rules}})])
        session()
        refused = {name: error for name, (error, _) in StandIn.answers.items()}
        check("INSTALL's two rules keep Claude's file tools off the app's private copy", len(rules) == 2 and files["mime"].read_text() == "{}"
              and refused.get("toolu_Edit_mime") and refused.get("toolu_Write_mime"), (rules, StandIn.answers))
        check("  ...and only off that", files["other"].read_text() == "changed", StandIn.answers)
    finally:
        shutil.rmtree(private, ignore_errors=True)
    stand_in.shutdown()
    shutil.rmtree(PROJECT, ignore_errors=True)
    shutil.rmtree(PLUGIN, ignore_errors=True)
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
