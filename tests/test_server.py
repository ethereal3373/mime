"""
test_server.py - starts the MCP server exactly the way Claude Code does
(a separate process, talking over stdin/stdout) and calls every tool.

Uses scratch/test-config.json (Notepad windows with "test.txt" in the title),
so the Notepad test window (scratch/test.txt) must be open.

Run:  .venv\\Scripts\\python.exe -m tests.test_server
"""

import asyncio
import json
import os
import subprocess
import sys
import time
from pathlib import Path

from mcp import ClientSession
from second_screen import win32
from second_screen.monitors import agent_monitor, list_monitors, monitor_of
from second_screen.safety import Safety
from mcp.client.stdio import stdio_client, StdioServerParameters

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-config.json"
EXPECTED_TOOLS = {"list_windows", "screenshot_window", "click", "type_text", "scroll", "press_keys",
                  "move_to_agent_screen", "move_back"}


def text_of(result):
    return " ".join(getattr(part, "text", "") for part in result.content)


def wait_until(condition, seconds):
    end = time.time() + seconds
    while time.time() < end and not condition():
        time.sleep(0.1)
    return condition()


def prepare():
    """Test config; the 'agent screen' is the real monitor the window is NOT on."""
    rule = {"program": "notepad.exe", "title_contains": "test.txt"}
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(json.dumps({"allow": [rule]}), encoding="utf-8")
    hwnd = next(h for h in Safety(CONFIG).allowed_windows() if win32.class_name(h) == "Notepad")
    if agent_monitor(CONFIG) is None:       # no virtual monitor: use the other real one
        home = monitor_of(win32.window_rect(hwnd))
        other = next(m for m in list_monitors() if m["device"] != home["device"])
        CONFIG.write_text(json.dumps({"allow": [rule], "agent_monitor": other["device"]}), encoding="utf-8")
    print("agent screen:", agent_monitor(CONFIG)["adapter"], agent_monitor(CONFIG)["device"])
    return hwnd, win32.window_rect(hwnd)


async def run(hwnd, original):
    params = StdioServerParameters(
        command=sys.executable, args=["-m", "second_screen.server"], cwd=str(ROOT),
        env={**os.environ, "SECOND_SCREEN_CONFIG": str(CONFIG)})
    results = []

    async with stdio_client(params) as (read, write):
        async with ClientSession(read, write) as session:
            await session.initialize()
            tools = {tool.name for tool in (await session.list_tools()).tools}
            results.append(("all 8 tools offered", tools == EXPECTED_TOOLS, ", ".join(sorted(tools))))

            listed = await session.call_tool("list_windows", {})
            data = listed.structured_content or json.loads(text_of(listed))
            if "result" in data and "windows" not in data:
                data = data["result"]
            windows = data["windows"]
            results.append(("list_windows: 1 Notepad", len(windows) == 1, data.get("note", "")))
            if not windows:
                return results
            window = windows[0]
            wid = window["window_id"]

            shot = await session.call_tool("screenshot_window", {"window_id": wid})
            image = next((p for p in shot.content if getattr(p, "type", "") == "image"), None)
            results.append(("screenshot_window returns a PNG image",
                            image is not None and image.mime_type == "image/png", ""))

            def passed(result):
                return not result.is_error and "guard: PASS" in text_of(result)

            r = await session.call_tool("press_keys", {"window_id": wid, "keys": "ctrl+end"})
            results.append(("press_keys ctrl+end", passed(r), text_of(r)[:90]))
            r = await session.call_tool("type_text", {"window_id": wid,
                                                      "text": f"\n[server test {time.strftime('%H:%M:%S')}]"})
            results.append(("type_text", passed(r), text_of(r)[:90]))
            x, y = window["width"] // 2, window["height"] // 2
            r = await session.call_tool("click", {"window_id": wid, "x": x, "y": y})
            results.append(("click", passed(r), text_of(r)[:90]))
            r = await session.call_tool("scroll", {"window_id": wid, "x": x, "y": y, "direction": "up"})
            results.append(("scroll", passed(r), text_of(r)[:90]))
            r = await session.call_tool("press_keys", {"window_id": wid, "keys": "ctrl+s"})
            results.append(("press_keys ctrl+s", passed(r), text_of(r)[:90]))

            r = await session.call_tool("press_keys", {"window_id": wid, "keys": "alt+f4"})
            results.append(("alt+f4 -> 'not possible in the background' error",
                            r.is_error and "Not possible in the background" in text_of(r), text_of(r)[:90]))
            r = await session.call_tool("click", {"window_id": 65548, "x": 1, "y": 1})
            results.append(("other window -> 'not allowed' error",
                            r.is_error and "Not allowed" in text_of(r), text_of(r)[:90]))

            # Stage 3: the agent's screen
            r = await session.call_tool("move_to_agent_screen", {"window_id": wid})
            results.append(("move_to_agent_screen", passed(r) and win32.window_rect(hwnd) != original,
                            text_of(r)[:90]))
            on_agent = monitor_of(win32.window_rect(hwnd))["device"] == agent_monitor(CONFIG)["device"]
            results.append(("window is on the agent screen", on_agent, ""))
            r = await session.call_tool("type_text", {"window_id": wid, "text": " (typed on the agent screen)"})
            results.append(("type_text while on the agent screen", passed(r), ""))
            shot = await session.call_tool("screenshot_window", {"window_id": wid})
            results.append(("screenshot while on the agent screen",
                            any(getattr(p, "type", "") == "image" for p in shot.content), ""))
            r = await session.call_tool("move_back", {"window_id": wid})
            results.append(("move_back to the exact place", passed(r) and win32.window_rect(hwnd) == original,
                            text_of(r)[:90]))
            r = await session.call_tool("move_to_agent_screen", {"window_id": wid})
            moved_again = passed(r)
    # the session is over: the server ended normally and must have put the window back
    results.append(("window back after the server ends",
                    moved_again and wait_until(lambda: win32.window_rect(hwnd) == original, 5), ""))
    return results


def hard_kill_test(hwnd, original):
    """Start the server, move the window, then kill the server's whole process tree."""
    server = subprocess.Popen([sys.executable, "-m", "second_screen.server"], cwd=ROOT,
                              stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                              env={**os.environ, "SECOND_SCREEN_CONFIG": str(CONFIG)},
                              text=True, encoding="utf-8")

    def request(number, method, params):
        server.stdin.write(json.dumps({"jsonrpc": "2.0", "id": number, "method": method,
                                       "params": params}) + "\n")
        server.stdin.flush()
        return json.loads(server.stdout.readline())

    request(1, "initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                              "clientInfo": {"name": "test", "version": "0"}})
    server.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
    server.stdin.flush()
    request(2, "tools/call", {"name": "move_to_agent_screen", "arguments": {"window_id": int(hwnd)}})
    away = win32.window_rect(hwnd) != original
    subprocess.run(["taskkill", "/F", "/T", "/PID", str(server.pid)], capture_output=True)
    back = wait_until(lambda: win32.window_rect(hwnd) == original, 5)
    return [("server killed hard: watchdog puts the window back", away and back,
             f"away={away} back={back}")]


def main():
    hwnd, original = prepare()
    results = asyncio.run(run(hwnd, original)) + hard_kill_test(hwnd, original)
    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    return 0 if results and all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
