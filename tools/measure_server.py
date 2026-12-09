"""
measure_server.py - how much CPU and memory the MCP server uses while idle.

Starts the server like Claude Code does, says hello (MCP "initialize"),
optionally makes it do some work first (list_windows + a screenshot of the
first allowed window), then measures it for N seconds while it waits.

    .venv\\Scripts\\python.exe tools\\measure_server.py --seconds 60
    .venv\\Scripts\\python.exe tools\\measure_server.py --seconds 60 --after-work
    .venv\\Scripts\\python.exe tools\\measure_server.py --seconds 60 --rust    (rust\\target\\release\\mime.exe)
"""

import argparse
import json
import os
import subprocess
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from measure_idle import measure, real_python_pid  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent


def watchdog_pid():
    """The watchdog process (it runs apart from the server, see monitors.py)."""
    command = ("Get-CimInstance Win32_Process | Where-Object { $_.CommandLine -match "
               "'mime.watchdog' -and $_.CommandLine -notmatch '--spawn' } | "
               "Select-Object -First 1 -ExpandProperty ProcessId")
    out = subprocess.run(["powershell", "-NoProfile", "-Command", command],
                         capture_output=True, text=True).stdout.strip()
    return int(out) if out.isdigit() else None


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--seconds", type=int, default=60)
    parser.add_argument("--after-work", action="store_true")
    parser.add_argument("--config", default=str(ROOT / "scratch" / "test-config.json"))
    parser.add_argument("--rust", action="store_true", help="measure the Rust version instead")
    args = parser.parse_args()

    command = ([str(ROOT / "rust" / "target" / "release" / "mime.exe"), "serve"] if args.rust
               else [sys.executable, "-m", "mime.server"])
    server = subprocess.Popen(
        command, cwd=ROOT,
        stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
        env={**os.environ, "MIME_CONFIG": args.config}, text=True, encoding="utf-8")
    next_id = iter(range(1, 1000))

    def request(method, params=None):
        message = {"jsonrpc": "2.0", "id": next(next_id), "method": method, "params": params or {}}
        server.stdin.write(json.dumps(message) + "\n")
        server.stdin.flush()
        return json.loads(server.stdout.readline())

    try:
        request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                               "clientInfo": {"name": "measure", "version": "0"}})
        server.stdin.write(json.dumps({"jsonrpc": "2.0", "method": "notifications/initialized"}) + "\n")
        server.stdin.flush()
        if args.after_work:
            answer = request("tools/call", {"name": "list_windows", "arguments": {}})
            text = answer["result"]["content"][0]["text"]
            windows = json.loads(text).get("windows", [])
            if windows:
                request("tools/call", {"name": "screenshot_window",
                                       "arguments": {"window_id": windows[0]["window_id"]}})
            print(f"did some work first ({len(windows)} allowed window(s), 1 screenshot)")
        result = measure(server.pid if args.rust else real_python_pid(server.pid), args.seconds)
        print(f"server {'after work' if args.after_work else 'just started'}: {result}")
        watchdog = watchdog_pid()
        if watchdog:
            print(f"watchdog: {measure(watchdog, 10, warmup=0)}")
    finally:
        server.stdin.close()
        server.wait(10)


if __name__ == "__main__":
    main()
