"""
measure_usage.py - how much the computer pays for Second Screen.

Starts the server the way the Claude Code plugin does (through uv, in its
own environment), then measures:

  start      - time until it answers "hello" (MCP initialize), and until the
               first list_windows (that one also takes the lead, the hotkeys
               and starts the watchdog)
  idle       - CPU and memory of every process while it waits (uv, launcher,
               server, watchdog)
  actions    - time and server CPU per action, median of a few rounds, on
               the Notepad test window (scratch\\test.txt). Harmless actions
               only: nothing is typed (an empty text), keys are ctrl+end/home
  watchdog   - that it starts only with the first move to the agent screen
  leak       - memory after 30 screenshots compared with before
  preview    - CPU while the preview window is open (a second server start
               with "preview": "at_start")

Needs: the Notepad test window open, and no other Second Screen server
running (the hotkeys must be free). Uses configs in scratch\\, never yours.

    .venv\\Scripts\\python.exe tools\\measure_usage.py
    .venv\\Scripts\\python.exe tools\\measure_usage.py --idle-seconds 60 --json scratch\\usage.json
"""

import argparse
import ctypes
import json
import os
import shutil
import statistics
import subprocess
import sys
import time
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from measure_idle import (PROCESS_QUERY_LIMITED_INFORMATION, PROCESS_VM_READ, child_pids,  # noqa: E402
                          cpu_seconds, kernel32, memory_mb)
from measure_server import watchdog_pid  # noqa: E402

ROOT = Path(__file__).resolve().parent.parent
SCRATCH = ROOT / "scratch"


class Process:
    """One process we keep an eye on (handle stays open while we measure)."""

    def __init__(self, pid, label):
        self.pid, self.label = pid, label
        self.handle = kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION | PROCESS_VM_READ, False, pid)
        if not self.handle:
            raise SystemExit(f"Cannot open process {pid} ({label}).")

    def cpu(self):
        return cpu_seconds(self.handle)

    def memory(self):
        return memory_mb(self.handle)


def process_tree(pid):
    """pid and all its descendants, top first."""
    found, todo = [], [pid]
    while todo:
        current = todo.pop(0)
        found.append(current)
        todo.extend(child_pids(current))
    return found


def exe_name(pid):
    buffer = ctypes.create_unicode_buffer(1024)
    size = ctypes.c_ulong(1024)
    handle = kernel32.OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, False, pid)
    try:
        if handle and ctypes.windll.kernel32.QueryFullProcessImageNameW(handle, 0, buffer, ctypes.byref(size)):
            return buffer.value.rsplit("\\", 1)[-1]
        return "?"
    finally:
        if handle:
            kernel32.CloseHandle(handle)


class Server:
    """A Second Screen server started like the plugin starts it."""

    def __init__(self, config, environment):
        uv = shutil.which("uv") or str(Path(os.environ["LOCALAPPDATA"]) / "Microsoft/WinGet/Links/uv.exe")
        env = dict(os.environ, SECOND_SCREEN_CONFIG=str(config), PYTHONPATH=str(ROOT),
                   UV_PROJECT_ENVIRONMENT=str(environment))
        command = [uv, "run", "--project", str(ROOT), "--frozen", "--exact", "--quiet",
                   "python", "-P", "-m", "second_screen.server"]
        self.started = time.perf_counter()
        self.process = subprocess.Popen(command, cwd=SCRATCH, env=env, stdin=subprocess.PIPE,
                                        stdout=subprocess.PIPE, stderr=subprocess.DEVNULL,
                                        text=True, encoding="utf-8", creationflags=0x08000000)
        self.next_id = 0

    def request(self, method, params=None):
        self.next_id += 1
        message = {"jsonrpc": "2.0", "id": self.next_id, "method": method, "params": params or {}}
        self.process.stdin.write(json.dumps(message) + "\n")
        self.process.stdin.flush()
        while True:
            line = self.process.stdout.readline()
            if not line:
                raise SystemExit(f"The server ended while answering {method}.")
            answer = json.loads(line)
            if answer.get("id") == self.next_id:
                return answer

    def notify(self, method):
        self.process.stdin.write(json.dumps({"jsonrpc": "2.0", "method": method}) + "\n")
        self.process.stdin.flush()

    def call(self, tool, **arguments):
        answer = self.request("tools/call", {"name": tool, "arguments": arguments})
        result = answer["result"]
        if result.get("isError"):
            raise SystemExit(f"{tool} failed: {result['content'][0]['text'][:200]}")
        return result

    def hello(self):
        self.request("initialize", {"protocolVersion": "2025-06-18", "capabilities": {},
                                    "clientInfo": {"name": "measure-usage", "version": "0"}})
        self.notify("notifications/initialized")
        return time.perf_counter() - self.started

    def processes(self):
        """uv, launcher(s) and the real server: the whole tree, labelled."""
        return [Process(pid, exe_name(pid)) for pid in process_tree(self.process.pid)]

    def stop(self):
        self.process.stdin.close()
        try:
            self.process.wait(15)
        except subprocess.TimeoutExpired:
            self.process.kill()


def windows_of(result):
    content = result.get("structuredContent") or json.loads(result["content"][0]["text"])
    return content.get("result", content)["windows"]


def idle_usage(processes, seconds):
    """CPU seconds used per process while nothing happens, plus memory at the end."""
    before = [p.cpu() for p in processes]
    time.sleep(seconds)
    rows = []
    for process, start in zip(processes, before):
        working_set, private = process.memory()
        rows.append({"process": process.label, "cpu_seconds": round(process.cpu() - start, 3),
                     "working_set_mb": round(working_set, 1), "private_mb": round(private, 1)})
    return rows


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--idle-seconds", type=int, default=30)
    parser.add_argument("--rounds", type=int, default=5)
    parser.add_argument("--json", help="also write the numbers to this file")
    args = parser.parse_args()

    SCRATCH.mkdir(exist_ok=True)
    environment = SCRATCH / "measure-venv"
    rule = {"program": "notepad.exe", "title_contains": "test.txt"}
    config = SCRATCH / "measure-config.json"
    config.write_text(json.dumps({"allow": [rule], "preview": "hotkey_only"}), encoding="utf-8")
    report = {}

    # --- start, idle, actions, leak ------------------------------------------------------
    server = Server(config, environment)
    try:
        report["start_initialize_s"] = round(server.hello(), 2)
        started = time.perf_counter()
        windows = windows_of(server.call("list_windows"))
        report["start_first_list_windows_s"] = round(time.perf_counter() - server.started, 2)
        report["first_list_windows_s"] = round(time.perf_counter() - started, 2)
        if len(windows) != 1:
            raise SystemExit("The Notepad test window (scratch\\test.txt) must be open, exactly once.")
        window = windows[0]
        processes = server.processes()
        watchdog = watchdog_pid()
        if watchdog:
            processes.append(Process(watchdog, "watchdog"))
        time.sleep(3)                                     # let start-up work settle
        report["idle"] = idle_usage(processes, args.idle_seconds)

        real = processes[len(process_tree(server.process.pid)) - 1]   # the deepest = the real server
        x, y = window["width"] // 2, window["height"] // 2
        actions = {
            "list_windows": lambda: server.call("list_windows"),
            "screenshot_window": lambda: server.call("screenshot_window", window_id=window["window_id"]),
            "click": lambda: server.call("click", window_id=window["window_id"], x=x, y=y),
            "type_text (empty)": lambda: server.call("type_text", window_id=window["window_id"], text=""),
            "press_keys ctrl+end": lambda: server.call("press_keys", window_id=window["window_id"],
                                                       keys="ctrl+end"),
            "press_keys home": lambda: server.call("press_keys", window_id=window["window_id"], keys="home"),
            "scroll": lambda: server.call("scroll", window_id=window["window_id"], x=x, y=y,
                                          direction="down", amount=1),
        }
        report["actions"] = []
        for name, action in actions.items():
            times, cpus = [], []
            for _ in range(args.rounds):
                cpu, wall = real.cpu(), time.perf_counter()
                action()
                times.append(time.perf_counter() - wall)
                cpus.append(real.cpu() - cpu)
            report["actions"].append({"action": name, "median_ms": round(statistics.median(times) * 1000),
                                      "median_server_cpu_ms": round(statistics.median(cpus) * 1000)})

        # The watchdog starts only with the first move to the agent screen.
        report["watchdog_before_move"] = bool(watchdog_pid())
        server.call("move_to_agent_screen", window_id=window["window_id"])
        server.call("move_back", window_id=window["window_id"])
        watchdog = watchdog_pid()
        if watchdog:
            time.sleep(2)
            report["watchdog_after_move"] = idle_usage([Process(watchdog, "watchdog")], 5)[0]

        before = real.memory()
        for _ in range(30):
            actions["screenshot_window"]()
        time.sleep(1)
        after = real.memory()
        report["leak_30_screenshots"] = {"private_mb_before": round(before[1], 1),
                                         "private_mb_after": round(after[1], 1)}
    finally:
        server.stop()
    time.sleep(2)

    # --- preview open ------------------------------------------------------------------------
    config.write_text(json.dumps({"allow": [rule], "preview": "at_start"}), encoding="utf-8")
    server = Server(config, environment)
    try:
        server.hello()
        server.call("list_windows")                        # takes the lead -> preview opens
        time.sleep(3)
        real = server.processes()[-1]
        report["preview_open"] = idle_usage([real], min(args.idle_seconds, 20))[0]
    finally:
        server.stop()
    config.unlink(missing_ok=True)

    # --- print --------------------------------------------------------------------------------------
    print(f"start: answers hello after {report['start_initialize_s']} s; first list_windows "
          f"after {report['start_first_list_windows_s']} s ({report['first_list_windows_s']} s for it)")
    print(f"\nidle {args.idle_seconds} s:")
    for row in report["idle"]:
        print(f"  {row['process']:<14} CPU {row['cpu_seconds']:.3f} s   "
              f"{row['working_set_mb']:6.1f} MB working set   {row['private_mb']:6.1f} MB private")
    total_ws = sum(r["working_set_mb"] for r in report["idle"])
    total_private = sum(r["private_mb"] for r in report["idle"])
    print(f"  {'total':<14}                {total_ws:6.1f} MB working set   {total_private:6.1f} MB private")
    print(f"\nactions (median of {args.rounds}):")
    for row in report["actions"]:
        print(f"  {row['action']:<22} {row['median_ms']:5d} ms   server CPU {row['median_server_cpu_ms']:4d} ms")
    leak = report["leak_30_screenshots"]
    print(f"\n30 screenshots: private memory {leak['private_mb_before']} -> {leak['private_mb_after']} MB")
    if "watchdog_before_move" in report:
        w = report.get("watchdog_after_move")
        print(f"watchdog: running before any move: {report['watchdog_before_move']}; after a move: "
              + (f"{w['working_set_mb']} MB working set, {w['private_mb']} MB private" if w else "not running"))
    p = report["preview_open"]
    print(f"preview open {min(args.idle_seconds, 20)} s: CPU {p['cpu_seconds']:.3f} s, "
          f"{p['working_set_mb']} MB working set")
    if args.json:
        Path(args.json).write_text(json.dumps(report, indent=2), encoding="utf-8")


if __name__ == "__main__":
    main()
