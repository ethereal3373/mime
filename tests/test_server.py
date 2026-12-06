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
import sys
import time
from pathlib import Path

from mcp import ClientSession
from mcp.client.stdio import stdio_client, StdioServerParameters

ROOT = Path(__file__).resolve().parent.parent
CONFIG = ROOT / "scratch" / "test-config.json"
EXPECTED_TOOLS = {"list_windows", "screenshot_window", "click", "type_text", "scroll", "press_keys"}


def text_of(result):
    return " ".join(getattr(part, "text", "") for part in result.content)


async def run():
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(json.dumps({"allow": [{"program": "notepad.exe", "title_contains": "test.txt"}]}),
                      encoding="utf-8")
    params = StdioServerParameters(
        command=sys.executable, args=["-m", "second_screen.server"], cwd=str(ROOT),
        env={**os.environ, "SECOND_SCREEN_CONFIG": str(CONFIG)})
    results = []

    async with stdio_client(params) as (read, write):
        async with ClientSession(read, write) as session:
            await session.initialize()
            tools = {tool.name for tool in (await session.list_tools()).tools}
            results.append(("all 6 tools offered", tools == EXPECTED_TOOLS, ", ".join(sorted(tools))))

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
    return results


def main():
    results = asyncio.run(run())
    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    return 0 if results and all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
