"""
test_rust_server.py - the Rust version (rust/target/release/mime.exe) must
answer EXACTLY like the Python version. Both servers are started the way
Claude Code starts them and get the same questions (docs/rust-plan.md).

Through the official MCP client:
  - the handshake works, and both offer the same 8 tools with the same
    descriptions and arguments, and the same instructions (the Rust version
    has 6 more tools and says more, for programs on the invisible desktop: test_programs.py, test_play.py);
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

Actions (Rust step 5): screenshots of Notepad (drawn with DirectX) and of a
test window (the same picture, pixel by pixel); click and scroll in the test
window (the same answers, guard PASS); a minimized window (the same refusal).
Each server is watched from outside by the Python guard: no fake input, and
the window, made active inside its program first, never in front.

The test window (rust/examples/test_window.rs) is a plain Windows text box
the test opens in the background, fresh for each server: never active inside
its own program, the case that used to jump to the front at the first click
(fixed in v0.9.1). Notepad can't be put back into that state on demand.

Typing and keys (Rust step 6) on the same fresh windows: the same answers,
the same text in the field afterwards, the same refusals (Alt, unknown keys,
not a text field). Moving windows to the agent screen and back (Rust step 7):
the same answers; the windows go back on exit, on the stop key, after a hard
kill (the watchdog) and at the next start after a crash. Word and Excel (Rust
step 8) on the Office test windows: the same typing, keys, refusals and link
checks, with the documents read back. The preview (Rust step 9): the same
window, opened at the same moments, the yellow ring, Ctrl+Alt+F10, its STOP
button. `mime check` (Rust step 10): the same report in many situations, and
the old "second-screen" settings folder moved the same way. Needs: Rust (else
skipped) and the Notepad test window (scratch/test.txt).

Run:  .venv\\Scripts\\python.exe -m tests.test_rust_server
"""

import asyncio
import base64
import ctypes
import ctypes.wintypes
import json
import os
import struct
import subprocess
import sys
import time
import zlib
from pathlib import Path

from mcp import ClientSession
from mcp.client.stdio import StdioServerParameters, stdio_client

from tests.support import win32
from tests.support.server import server_running
from tests.support.guard import Guard

ROOT = Path(__file__).resolve().parent.parent
RUST_EXE = ROOT / "rust" / "target" / "release" / "mime.exe"
SCRATCH = ROOT / "scratch"
CONFIG = SCRATCH / "test-rust-config.json"
# A build only for tests: it accepts click messages on the buttons that take only
# real clicks in the real program (rust/Cargo.toml, fake-clicks-for-tests).
TEST_EXE = ROOT / "rust" / "target" / "for-tests" / "release" / "mime.exe"
SERVERS = {"Python": [sys.executable, "-P", "-m", "mime.server"], "Rust": [str(RUST_EXE), "serve"]}
SEEN_RULES = SCRATCH / "test-rust-config.seen-rules.json"   # the servers' memory of the rules
STOP_FILE = CONFIG.with_suffix(".stopped.json")


def write_config(data):
    CONFIG.parent.mkdir(exist_ok=True)
    CONFIG.write_text(data if isinstance(data, str) else json.dumps(data), encoding="utf-8")


# The Rust preview's strip (rust/src/preview.rs): how far each button's middle is from
# the right end, and the strip's from the bottom.
PREVIEW_BUTTONS = {"Stop": 12 + 64, "Settings": 12 + 128 + 6 + 38, "Open": 12 + 128 + 6 + 76 + 6 + 68}
PREVIEW_EDGE, PREVIEW_BAR = 12, 40


def preview_button(hwnd, name):
    """Where a button of the Rust version's preview is, as x, y in the window."""
    from tests.support.server import client_size
    width, height = client_size(hwnd)
    dpi = win32.user32.GetDpiForWindow(hwnd)
    return width - PREVIEW_BUTTONS[name] * dpi // 96, height - PREVIEW_BAR // 2 * dpi // 96


def spot_in_rust_preview(hwnd, monitor, sx, sy):
    """Where a point of the agent's screen is in the Rust version's preview."""
    from tests.support.server import client_size
    width, height = client_size(hwnd)
    dpi = win32.user32.GetDpiForWindow(hwnd)
    edge, bar = PREVIEW_EDGE * dpi // 96, PREVIEW_BAR * dpi // 96
    room = (width - 2 * edge, height - bar - 2 * edge)
    scale = min(room[0] / monitor["width"], room[1] / monitor["height"])
    x0 = edge + (room[0] - round(monitor["width"] * scale)) // 2
    y0 = edge + (room[1] - round(monitor["height"] * scale)) // 2
    return x0 + int((sx - monitor["x"]) * scale), y0 + int((sy - monitor["y"]) * scale)


def in_pythons_words(text):
    """The Rust version names its settings window, which the Python version doesn't
    have. For the comparisons: the same sentence in Python's words."""
    return text.replace('for good: Ctrl+Alt+F10 opens Mime\'s preview, there "Settings")', "a rule in config.json)")


def build_for_tests():
    """Bring TEST_EXE up to date with the code (under a second if it is)."""
    cargo = Path.home() / ".cargo" / "bin" / "cargo.exe"
    done = cargo.exists() and subprocess.run(
        [str(cargo), "build", "--release", "--features", "fake-clicks-for-tests", "--target-dir", "target/for-tests"],
        cwd=ROOT / "rust", capture_output=True).returncode == 0
    return done and TEST_EXE.exists()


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
            data["note"] = in_pythons_words(data["note"])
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

    def __init__(self, who, keep_stop=False):
        self.who = who
        if not keep_stop:                        # (else a stop in an earlier test would still count)
            STOP_FILE.unlink(missing_ok=True)
        self.process = subprocess.Popen({**SERVERS, "Rust for tests": [str(TEST_EXE), "serve"]}[who], cwd=ROOT, stdin=subprocess.PIPE, stdout=subprocess.PIPE,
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

    def picture(self, window_id):
        """screenshot_window's PNG bytes (in memory only), or its error text."""
        result = self.request("tools/call", {"name": "screenshot_window",
                                             "arguments": {"window_id": window_id}})["result"]
        content = result["content"][0]
        return base64.b64decode(content["data"]) if content["type"] == "image" else content["text"]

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


def cursor_position():
    point = (ctypes.c_long * 2)()
    win32.user32.GetCursorPos(point)
    return tuple(point)


def unpack_png(png):
    """(width, height, pixel rows) of a PNG made by Mime; None if it isn't one."""
    if not isinstance(png, bytes) or not png.startswith(b"\x89PNG\r\n\x1a\n"):
        return None
    position, chunks = 8, {}
    while position < len(png):
        length, kind = struct.unpack(">I4s", png[position:position + 8])
        data = png[position + 8:position + 8 + length]
        if zlib.crc32(kind + data) != struct.unpack(">I", png[position + 8 + length:position + 12 + length])[0]:
            return None
        chunks[kind] = chunks.get(kind, b"") + data
        position += 12 + length
    width, height = struct.unpack(">II", chunks[b"IHDR"][:8])
    return width, height, zlib.decompress(chunks[b"IDAT"])


CARGO = Path(os.environ.get("USERPROFILE", "")) / ".cargo" / "bin" / "cargo.exe"
TEST_WINDOW = ROOT / "rust" / "target" / "release" / "examples" / "test_window.exe"


def active_inside_its_program(window):
    """True if 'window' is its own program's active window (GetGUIThreadInfo)."""
    from mime.guard import _GUITHREADINFO
    info = _GUITHREADINFO()
    info.cbSize = ctypes.sizeof(info)
    win32.user32.GetGUIThreadInfo(win32.thread_and_process(window)[0], ctypes.byref(info))
    return info.hwndActive == window


def open_test_window():
    """Start a fresh test window (rust/examples/test_window.rs) without it
    coming to the front: never active inside its own program, the case that
    used to jump forward at the first click. Returns (process, window)."""
    subprocess.run([CARGO, "build", "--release", "--quiet", "--example", "test_window"], cwd=ROOT / "rust",
                   check=True)
    startup = subprocess.STARTUPINFO()
    startup.dwFlags |= subprocess.STARTF_USESHOWWINDOW
    startup.wShowWindow = 4                                  # SW_SHOWNOACTIVATE
    process = subprocess.Popen([str(TEST_WINDOW)], startupinfo=startup)
    for _ in range(50):
        time.sleep(0.1)
        found = [h for h in win32.top_level_windows() if win32.class_name(h) == "MimeTestWindow"
                 and win32.thread_and_process(h)[1] == process.pid]
        if found:
            # Let it finish drawing: two pictures in a row the same (up to 3 s).
            # (A fixed wait was sometimes too short on a busy PC.)
            from tests.support.picture import capture_pixels
            time.sleep(0.3)
            previous = None
            for _ in range(15):
                picture = capture_pixels(found[0])[0]
                if picture == previous:
                    break
                previous = picture
                time.sleep(0.2)
            return process, found[0]
    process.kill()
    raise RuntimeError("the test window did not open")


def action_checks(check):
    """Screenshots, clicks and scrolling: the same answers from both, and from
    outside: no fake input, the target never in front."""
    write_config({"allow": [{"program": "notepad.exe", "title_contains": "test.txt"},
                            {"program": "test_window.exe"}]})

    # Screenshots of Notepad (drawn with DirectX: the hard case).
    notepad = next((h for h in win32.top_level_windows() if win32.class_name(h) == "Notepad"
                    and "test.txt" in win32.window_text(h)), None)
    pictures = {}
    for who in ("Rust", "Python"):
        server = Running(who)
        try:
            pictures[who] = server.picture(int(notepad or 0))
        finally:
            server.end()
    python_png, rust_png = unpack_png(pictures["Python"]), unpack_png(pictures["Rust"])
    left, top, right, bottom = win32.window_rect(notepad or 0)
    check("screenshot of Notepad: Rust makes a correct PNG (checksums, size)", rust_png is not None
          and rust_png[:2] == (right - left, bottom - top), str(pictures["Rust"])[:100])
    if python_png and rust_png:
        rows_p, rows_r = python_png[2], rust_png[2]
        different = sum(a != b for a, b in zip(rows_p, rows_r)) if len(rows_p) == len(rows_r) else -1
        check("  ...the same picture as Python's (pixel by pixel)",
              python_png[:2] == rust_png[:2] and 0 <= different <= len(rows_p) // 100,
              f"{different} different bytes of {len(rows_p)}")

    # Clicks and scrolling: each server gets its own FRESH test window (not
    # active inside its program), watched from outside.
    calls = [("click", dict(x=320, y=240)),
             ("click", dict(x=320, y=240, double=True)),
             ("scroll", dict(x=320, y=240, direction="down", amount=2)),
             ("scroll", dict(x=320, y=240, direction="up", amount=2)),
             ("scroll", dict(x=320, y=240, amount=0)),                # becomes 1
             ("click", dict(x=645, y=5)),                             # outside the 640 x 480 window
             ("click", dict(x=-1, y=5)),
             # typing and keys (Rust step 6)
             ("press_keys", dict(keys="ctrl+end")),                   # Ctrl held via the shared key state
             ("type_text", dict(text="\nTyped by Mime: héllo ✓")),  # the focused field, a new line
             ("type_text", dict(text="[here]", x=100, y=60)),        # at a point
             ("press_keys", dict(keys="home")),
             ("press_keys", dict(keys="shift+end")),                  # selects the line
             ("type_text", dict(text="Line replaced")),               # replaces the selection
             ("press_keys", dict(keys="enter", x=320, y=240)),
             ("type_text", dict(text="x", x=320, y=10)),              # the title bar: not a text field
             ("press_keys", dict(keys="alt+f4")),                     # refused before anything happens
             ("press_keys", dict(keys="ctrl+q+s")),
             ("press_keys", dict(keys="f13")),
             ("press_keys", dict(keys=" + ")),
             ("type_text", dict(text="All new", replace_all=True)),
             ("type_text", dict(text="!", x=645, y=5))]
    answers, outside, fresh, active_after, in_front, texts = {}, {}, {}, {}, {}, {}
    for who in ("Rust", "Python"):
        process, window = open_test_window()
        try:
            fresh[who] = not active_inside_its_program(window)
            with Guard(window) as outside[who]:
                server = Running(who)
                try:
                    answers[who] = [server.call(tool, window_id=int(window), **arguments)[:2]
                                    for tool, arguments in calls]
                finally:
                    server.end()
            active_after[who] = active_inside_its_program(window)
            texts[who] = win32.control_text(win32.child_windows(window)[0])
            in_front[who] = win32.user32.GetForegroundWindow() == window
        finally:
            process.kill()
            time.sleep(0.3)
    # The same picture from both: of the SAME window, one right after the other.
    # About 1 picture in 6 of this window comes out half-drawn, in BOTH versions
    # (Windows' PrintWindow while the text box repaints; found in Rust step 12).
    # So each version takes 3 and keeps the one seen most often; up to 5 tries.
    # A real difference between the versions would never match.
    process, window = open_test_window()
    try:
        for attempt in range(5):
            pictures = {}
            for who in ("Rust", "Python"):          # one server at a time (a second would be BUSY)
                server = Running(who)
                try:
                    taken = [unpack_png(server.picture(int(window))) for _ in range(3)]
                    pictures[who] = max(taken, key=taken.count)
                finally:
                    server.end()
            if pictures["Python"] is not None and pictures["Python"] == pictures["Rust"]:
                break
    finally:
        process.kill()
        time.sleep(0.3)
    check(f"screenshot of the test window: the same picture from both (try {attempt + 1})",
          pictures["Python"] is not None and pictures["Python"] == pictures["Rust"])
    # Rust never gives a half-drawn picture (it takes them until two in a row
    # match; added in Rust step 12). 20 screenshots, 0.3 s apart, as an agent
    # would take them; the Python version gives several half-drawn ones here.
    process, window = open_test_window()
    server = Running("Rust")
    try:
        shots = []
        for _ in range(20):
            shots.append(server.picture(int(window)))
            time.sleep(0.3)
    finally:
        server.end()
        process.kill()
        time.sleep(0.3)
    whole, count = max(((shot, shots.count(shot)) for shot in shots), key=lambda pair: pair[1])
    check("Rust screenshots are never half-drawn (20 taken, 0.3 s apart)",
          isinstance(whole, bytes) and count == 20, f"{20 - count} of 20 differ from the whole picture")
    def without_notes(answer):
        """The guard's notes are about the USER (cursor moved, another window in
        front), so they depend on what you do during the test: set aside."""
        error, text = answer
        return error, text.split(" - note: ")[0]

    for (tool, arguments), python_answer, rust_answer in zip(calls, answers["Python"], answers["Rust"]):
        check(f"{tool} {arguments}: same answer", without_notes(python_answer) == without_notes(rust_answer),
              f"\n       Python: {python_answer}\n       Rust:   {rust_answer}")
    passed = [without_notes(answer)[1] for answer in answers["Rust"] if not answer[0]]
    check("  ...and every Rust action ends with 'guard: PASS'", len(passed) == 13 and all(
        text.endswith("guard: PASS (no fake input, target did not come to the front)") for text in passed),
        str(passed)[:200])
    check("after typing and keys, both test windows hold the same text", texts["Python"] == texts["Rust"] == "All new",
          f"Python {texts['Python']!r} / Rust {texts['Rust']!r}"[:200])
    for who in ("Rust", "Python"):
        # The outside guard also sees Windows' "came to the front" announcement
        # while Mime makes the window active (none did: checked right here).
        check(f"{who}: a fresh window, made active quietly: never in front, no fake input",
              fresh[who] and active_after[who] and not in_front[who]
              and not outside[who].watcher.injected_mouse and not outside[who].watcher.injected_keys,
              f"fresh {fresh[who]}, active after {active_after[who]}, in front {in_front[who]}; "
              + outside[who].summary())

    # Typing into Notepad (Windows 11's text control, the real target that used
    # to jump forward): each server adds a line at the end; watched from outside.
    if notepad:
        field = next((c for c in win32.child_windows(notepad) if "edit" in win32.class_name(c).lower()), None)
        typed = {}
        for who in ("Rust", "Python"):
            marker = f"[{who} test {time.strftime('%H:%M:%S')}]"
            with Guard(notepad) as watching:
                server = Running(who)
                try:
                    keys = server.call("press_keys", window_id=int(notepad), keys="ctrl+end")[:2]
                    text = server.call("type_text", window_id=int(notepad), text="\n" + marker)[:2]
                finally:
                    server.end()
            typed[who] = (keys, text, marker in (win32.control_text(field) or ""),
                          watching.watcher.injected_mouse + watching.watcher.injected_keys,
                          win32.user32.GetForegroundWindow() == notepad)
        for who, (keys, text, arrived, fake, front) in typed.items():
            check(f"Notepad, {who}: Ctrl+End and typing pass the guard, the text arrives, never in front",
                  "guard: PASS" in keys[1] and "guard: PASS" in text[1] and arrived and not fake and not front,
                  f"{keys} {text} arrived={arrived} fake={fake} front={front}"[:200])

    # Minimized: neither can see or use it.
    process, window = open_test_window()
    try:
        win32.user32.ShowWindow(window, 7)                   # SW_SHOWMINNOACTIVE
        time.sleep(0.5)
        minimized = {}
        for who in ("Rust", "Python"):
            server = Running(who)
            try:
                minimized[who] = (server.picture(int(window)),
                                  server.call("click", window_id=int(window), x=5, y=5)[:2],
                                  server.call("move_to_agent_screen", window_id=int(window))[:2])
            finally:
                server.end()
    finally:
        process.kill()
    check("minimized window: the same refusal from both", minimized["Python"] == minimized["Rust"]
          and str(minimized["Rust"][0]).startswith("Not possible in the background: The window is minimized"),
          f"{minimized['Python']} / {minimized['Rust']}")


def without_user_notes(answer):
    """The guard's notes are about the USER (cursor moved, another window in
    front), so they depend on what you do during the test: set aside."""
    error, text = answer[:2]
    return error, text.split(" - note: ")[0]


def wait_until(condition, seconds):
    end = time.time() + seconds
    while time.time() < end and not condition():
        time.sleep(0.1)
    return condition()


def mime_exe_processes():
    """How many mime.exe processes run (servers and watchdogs)."""
    listing = subprocess.run(["tasklist", "/FI", "IMAGENAME eq mime.exe", "/FO", "CSV", "/NH"],
                             capture_output=True).stdout.decode("latin-1")   # (Windows' own language)
    return listing.lower().count('"mime.exe"')


def moving_checks(check):
    """The agent's screen (Rust step 7): moving there and back, the same answers
    from both; and the windows go back on exit, on the stop key, after a hard
    kill (the watchdog), and at the next start after a crash."""
    from tests.support.monitors import agent_monitor, monitor_of
    from mime.paths import STATE_FILE
    write_config({"allow": [{"program": "test_window.exe"}]})
    agent = agent_monitor(CONFIG)
    if agent is None:
        check("moving windows: skipped, no agent screen (the virtual monitor is not installed)", True)
        return
    write_config({"allow": [{"program": "test_window.exe"}], "agent_monitor": agent["device"]})

    def on_agent_screen(window):
        where = monitor_of(win32.window_rect(window))
        return bool(where) and where["device"] == agent["device"]

    calls = ["move_back", "move_to_agent_screen", "move_to_agent_screen", "type_text", "move_back", "move_back"]
    answers, seen = {}, {}
    for who in ("Rust", "Python"):
        process, window = open_test_window()
        try:
            original = win32.window_rect(window)
            with Guard(window) as outside:
                server = Running(who)
                try:
                    answers[who], places, exact = [], [], []
                    for tool in calls:
                        arguments = {"text": "typed on the agent screen"} if tool == "type_text" else {}
                        answers[who].append(server.call(tool, window_id=int(window), **arguments)[:2])
                        places.append(on_agent_screen(window))
                        exact.append(win32.window_rect(window) == original)
                    picture = None
                    server.call("move_to_agent_screen", window_id=int(window))
                    picture = unpack_png(server.picture(int(window)))
                finally:
                    server.end()                     # ends normally: must put the window back
                back_on_exit = wait_until(lambda: win32.window_rect(window) == original, 5)
            seen[who] = dict(places=places, back_exactly=exact[4], back_on_exit=back_on_exit,
                             picture=picture is not None, front=win32.user32.GetForegroundWindow() == window,
                             fake=outside.watcher.injected_mouse + outside.watcher.injected_keys,
                             original=original)
        finally:
            process.kill()
            time.sleep(0.3)
    for tool, python_answer, rust_answer in zip(calls, answers["Python"], answers["Rust"]):
        check(f"{tool}: same answer", without_user_notes(python_answer) == without_user_notes(rust_answer),
              f"\n       Python: {python_answer}\n       Rust:   {rust_answer}")
    check("  ...the Rust answers: not moved, moved, already there, typed, moved back, not moved",
          [without_user_notes(a)[1].split(" guard:")[0] for a in answers["Rust"][:3]] ==
          ["This window was not moved by Mime.", f"Moved to {agent['device']}.", "The window is already on that screen."]
          and without_user_notes(answers["Rust"][4])[1].startswith("Moved back to where it was.")
          and all("guard: PASS" in a[1] for a in answers["Rust"]), str(answers["Rust"])[:300])
    for who in ("Rust", "Python"):
        places = seen[who]["places"]
        check(f"{who}: on the agent screen after moving, back exactly after move_back; a picture there; "
              "back when the server ends; never in front, no fake input",
              places == [False, True, True, True, False, False] and seen[who]["back_exactly"] and seen[who]["picture"]
              and seen[who]["back_on_exit"] and not seen[who]["front"] and not seen[who]["fake"], str(seen[who]))

    # The stop key, and a hard kill of the server's whole process tree (the watchdog).
    for who in ("Rust", "Python"):
        process, window = open_test_window()
        try:
            original = win32.window_rect(window)
            server = Running(who)
            try:
                server.call("move_to_agent_screen", window_id=int(window))
                away = on_agent_screen(window)
                server.press_stop_key()
                back = wait_until(lambda: win32.window_rect(window) == original, 5)
            finally:
                server.end()
            check(f"{who}: the stop key puts the moved window back", away and back, f"away={away} back={back}")

            server = Running(who)
            server.call("move_to_agent_screen", window_id=int(window))
            away = on_agent_screen(window)
            subprocess.run(["taskkill", "/F", "/T", "/PID", str(server.process.pid)], capture_output=True)
            back = wait_until(lambda: win32.window_rect(window) == original, 5)
            check(f"{who}: server killed hard: the watchdog puts the window back", away and back,
                  f"away={away} back={back}")
        finally:
            process.kill()
            time.sleep(0.3)
    check("  ...and no Rust watchdog is left running afterwards",
          wait_until(lambda: mime_exe_processes() == 0, 5), f"{mime_exe_processes()} mime.exe running")

    # Left over by a crash with no watchdog (e.g. the PC lost power): the next
    # start puts it back. Here: moved by hand, listed under a process that ended.
    process, window = open_test_window()
    try:
        original = win32.window_rect(window)
        gone = subprocess.Popen(["cmd", "/c", "exit"])
        gone.wait()
        x, y = agent["work"][0] + 50, agent["work"][1] + 50
        win32.user32.SetWindowPos(window, None, x, y, 0, 0, 0x0001 | 0x0004 | 0x0010)  # NOSIZE|NOZORDER|NOACTIVATE
        STATE_FILE.write_text(json.dumps({"owner_pid": gone.pid, "windows": [
            {"hwnd": int(window), "pid": win32.thread_and_process(window)[1], "rect": list(original)}]}),
            encoding="utf-8")
        server = Running("Rust")
        try:
            server.call("list_windows")
        finally:
            server.end()
        check("Rust: at start, a window left by a crashed earlier run goes back",
              wait_until(lambda: win32.window_rect(window) == original, 3), str(win32.window_rect(window)))
    finally:
        process.kill()


def office_checks(check):
    """Word and Excel (Rust step 8), on the Office test windows (scratch/office-
    test.docx and .xlsx, opened by spike/office_test.py): the same typing, keys,
    refusals and link checks from both, results read back from the documents,
    each app watched from outside."""
    from tests.test_office_typing import (excel_active, excel_cell, excel_cell_at, find, office_installed,
                                          point_where, word_caret_to_start, word_text)
    from mime import office
    from mime.office import Apartment, window_object
    if not office_installed():
        check("Word and Excel: skipped, Microsoft Office is not installed", True)
        return
    word_top, excel_top = find("OpusApp"), find("XLMAIN")
    check("Word and Excel: the Office test windows are open", word_top and excel_top,
          "run spike\\office_test.py once to open them")
    if not (word_top and excel_top):
        return
    write_config({"allow": [{"program": "winword.exe", "title_contains": "office-test"},
                            {"program": "excel.exe", "title_contains": "office-test"}]})
    page = office.visible_child(word_top, office.WORD_PAGE)
    grid = office.visible_child(excel_top, office.EXCEL_GRID)
    target = r"C:\Windows\System32\notepad.exe"

    def word_session(server):
        left, top = win32.window_rect(word_top)[:2]
        pl, pt, pr, pb = win32.window_rect(page)
        px, py = (pl + pr) // 2 - left, pt + int((pb - pt) * 0.45) - top
        steps, facts = [], {}
        before = word_text(page)
        word_caret_to_start(page)
        steps.append(server.call("type_text", window_id=int(word_top), text="Mime-test àé"))
        steps.append(server.call("type_text", window_id=int(word_top), text="\nline two"))
        middle = word_text(page)   # (counted now: the point below may land inside an earlier line)
        word_caret_to_start(page)
        steps.append(server.call("type_text", window_id=int(word_top), text="[at-a-point]", x=px, y=py))
        after = word_text(page)
        facts["typed"] = (middle.count("Mime-test àé\rline two") - before.count("Mime-test àé\rline two"),
                          after.count("[at-a-point]") - middle.count("[at-a-point]"))
        steps.append(server.call("type_text", window_id=int(word_top), text="x", replace_all=True))
        steps.append(server.call("type_text", window_id=int(word_top), text="x", x=10, y=5))
        steps.append(server.call("press_keys", window_id=int(word_top), keys="ctrl+s"))
        steps.append(server.call("press_keys", window_id=int(word_top), keys="enter"))
        steps.append(server.call("click", window_id=int(word_top), x=px, y=py))   # the link setting is checked
        return steps, facts

    def excel_session(server):
        left, top = win32.window_rect(excel_top)[:2]
        steps, facts = [], {}
        excel_cell(grid, "J40", select=True, clear=True)
        steps.append(server.call("type_text", window_id=int(excel_top), text="42"))
        facts["J40"], facts["after 42"] = excel_cell(grid, "J40"), excel_active(grid)
        for address in ("J41", "K41", "J42", "K42"):
            excel_cell(grid, address, clear=True)
        excel_cell(grid, "J41", select=True)
        steps.append(server.call("type_text", window_id=int(excel_top), text="a\tb\nc"))
        facts["a b c"] = [excel_cell(grid, a) for a in ("J41", "K41", "J42", "K42")]
        excel_cell(grid, "J45", select=True)
        steps.append(server.call("press_keys", window_id=int(excel_top), keys="down"))
        steps.append(server.call("press_keys", window_id=int(excel_top), keys="enter"))
        steps.append(server.call("press_keys", window_id=int(excel_top), keys="tab"))
        facts["keys"] = excel_active(grid)
        steps.append(server.call("press_keys", window_id=int(excel_top), keys="ctrl+s"))
        steps.append(server.call("type_text", window_id=int(excel_top), text="x", x=10, y=5))
        # a point on the grid
        gl, gt, gr, gb = win32.window_rect(grid)
        sx, sy = gl + int((gr - gl) * 0.35), gt + int((gb - gt) * 0.4)
        excel_cell(grid, "A1", select=True)
        address = excel_cell_at(grid, sx, sy)
        excel_cell(grid, address, clear=True)
        steps.append(server.call("type_text", window_id=int(excel_top), text="7", x=sx - left, y=sy - top))
        facts["at a point"] = excel_cell(grid, address)
        excel_cell(grid, address, clear=True)
        # a cell with a link (to Notepad), removed again
        with Apartment(), window_object(grid) as window, window.get("VisibleRange") as visible:
            link_address = f"$M${visible.get('Row') + 3}"
        with Apartment(), window_object(grid) as window, window.get("ActiveSheet") as sheet, \
                sheet.get("Range", link_address) as cell, sheet.get("Hyperlinks") as links:
            cell.call("ClearContents")
            added = links.call("Add", cell, target)
            if added:
                added.release()
        point = point_where(grid, lambda found: found.get("Address") == link_address)
        windows_before = {h for h in win32.top_level_windows() if win32.user32.IsWindowVisible(h)}
        if point:
            steps.append(server.call("click", window_id=int(excel_top), x=point[0] - left, y=point[1] - top))
            steps.append(server.call("type_text", window_id=int(excel_top), text="x",
                                     x=point[0] - left, y=point[1] - top))
        time.sleep(1)
        facts["no new windows"] = not ({h for h in win32.top_level_windows()
                                        if win32.user32.IsWindowVisible(h)} - windows_before)
        with Apartment(), window_object(grid) as window, window.get("ActiveSheet") as sheet, \
                sheet.get("Range", link_address) as cell:
            with cell.get("Hyperlinks") as links:
                links.call("Delete")
            cell.call("ClearContents")
        if point:
            steps.append(server.call("click", window_id=int(excel_top), x=point[0] - left, y=point[1] - top))
        facts["link point found"] = bool(point)
        for address in ("J40", "J41", "K41", "J42", "K42"):
            excel_cell(grid, address, clear=True)
        return steps, facts

    answers, facts, watched = {}, {}, {}
    for app, top, session in (("Word", word_top, word_session), ("Excel", excel_top, excel_session)):
        for who in ("Rust", "Python"):
            with Guard(top) as outside:
                server = Running(who)
                try:
                    answers[app, who], facts[app, who] = session(server)
                finally:
                    server.end()
            watched[app, who] = (outside.watcher.injected_mouse + outside.watcher.injected_keys,
                                 win32.user32.GetForegroundWindow() == top, outside.summary())
        for number, (python_answer, rust_answer) in enumerate(zip(answers[app, "Python"], answers[app, "Rust"])):
            check(f"{app} call {number + 1}: same answer ({without_user_notes(rust_answer)[1][:60]}...)",
                  without_user_notes(python_answer) == without_user_notes(rust_answer),
                  f"\n       Python: {python_answer[:2]}\n       Rust:   {rust_answer[:2]}")
        check(f"{app}: the documents changed the same way with both", facts[app, "Python"] == facts[app, "Rust"],
              f"Python {facts[app, 'Python']} / Rust {facts[app, 'Rust']}")
        for who in ("Rust", "Python"):
            fake, front, summary = watched[app, who]
            check(f"{app}, {who}: never in front, no fake input", not fake and not front, summary)

    # An Office pop-up (a sign-in, a message) disables the main window: the
    # test does that itself to the Excel test window for a moment.
    blocked = {}
    for who in ("Rust", "Python"):
        server = Running(who)
        try:
            win32.user32.EnableWindow(excel_top, False)
            try:
                blocked[who] = [without_user_notes(server.call("type_text", window_id=int(excel_top), text="1")),
                                without_user_notes(server.call("press_keys", window_id=int(excel_top), keys="enter"))]
            finally:
                win32.user32.EnableWindow(excel_top, True)
        finally:
            server.end()
    check("Excel behind an Office pop-up: the same refusal from both", blocked["Python"] == blocked["Rust"]
          and all("showing a pop-up" in text for _, text in blocked["Rust"]), str(blocked)[:300])

    word, excel = facts["Word", "Rust"], facts["Excel", "Rust"]
    rust_word = [without_user_notes(a)[1] for a in answers["Word", "Rust"]]
    rust_excel = [without_user_notes(a)[1] for a in answers["Excel", "Rust"]]
    check("Rust, Word: typed at the cursor and at a point; refusals for replace_all, a point off the page, keys; "
          "a click passes the link-setting check",
          word["typed"] == (1, 1) and rust_word[0].startswith("Word typed 12 characters")
          and "not available in Word" in rust_word[3] and "not on Word's page" in rust_word[4]
          and rust_word[5].startswith("Not possible in the background: Word ignores keys")
          and "guard: PASS" in rust_word[7], f"{word} {rust_word}"[:400])
    check("Rust, Excel: 42, tab and new line, arrows/Enter/Tab, at a point; Ctrl refused; links refused",
          excel["J40"] == 42 and excel["after 42"] == "$J$41" and excel["a b c"][:2] == ["a", "b"]
          and "c" in excel["a b c"][2:] and excel["keys"] == "$K$47" and excel["at a point"] == 7
          and excel["link point found"] and excel["no new windows"]
          and "Excel ignores Ctrl" in rust_excel[5] and "holds a link" in rust_excel[8]
          and "holds a link" in rust_excel[9] and "guard: PASS" in rust_excel[10], f"{excel} {rust_excel}"[:500])


def preview_checks(check):
    """The preview (Rust step 9): opened at the same moments by both versions,
    never taking the focus; the yellow ring; Ctrl+Alt+F10; its STOP button; gone
    when the server ends. (Since the redesign the two no longer look the same.)"""
    from tests.support.monitors import agent_monitor
    from mime.preview import BAR_HEIGHT, BUTTON_WIDTH
    from tests.support.picture import capture_pixels
    from tests.support.server import client_size, spot_in_preview, yellow_near
    write_config({"allow": [{"program": "test_window.exe"}]})
    agent = agent_monitor(CONFIG)
    if agent is None:
        check("the preview: skipped, no agent screen (the virtual monitor is not installed)", True)
        return

    def previews(server):
        pids = process_tree(server.process.pid)
        return [h for h in win32.top_level_windows()
                if win32.class_name(h) == "MimePreview" and win32.thread_and_process(h)[1] in pids]

    def press_preview_key(server):
        """What Windows does on Ctrl+Alt+F10: WM_HOTKEY id 3 to the hotkey thread."""
        for thread in threads_of(process_tree(server.process.pid)):
            win32.user32.PostThreadMessageW(thread, win32.WM_HOTKEY, 3, 0)
        time.sleep(1.0)

    def strip(hwnd):
        """The bottom strip's pixels."""
        pixels, width, height = capture_pixels(hwnd)
        cw, ch = client_size(hwnd)
        left, top = win32.window_rect(hwnd)[:2]
        origin = ctypes.wintypes.POINT(0, 0)
        win32.user32.ClientToScreen(hwnd, ctypes.byref(origin))
        dx, dy = origin.x - left, origin.y - top
        return b"".join(bytes(pixels[((dy + y) * width + dx) * 4:((dy + y) * width + dx + cw) * 4])
                        for y in range(ch - BAR_HEIGHT, ch))

    seen = {}
    for who in ("Rust", "Python"):
        facts = {}
        write_config({"allow": [{"program": "test_window.exe"}], "agent_monitor": agent["device"],
                      "preview": "when_used"})
        process, window = open_test_window()
        try:
            original = win32.window_rect(window)
            front = win32.user32.GetForegroundWindow()
            with Guard(window) as outside:
                server = Running(who)
                try:
                    server.call("list_windows")
                    facts["none at start"] = previews(server) == []
                    server.call("move_to_agent_screen", window_id=int(window))
                    time.sleep(1.0)
                    found = previews(server)
                    facts["opens on move"] = len(found) == 1
                    if found:
                        hwnd = found[0]
                        facts["title"] = win32.window_text(hwnd)
                        facts["place"] = win32.window_rect(hwnd)
                        facts["focus kept"] = win32.user32.GetForegroundWindow() == front
                        left, top, right, bottom = win32.window_rect(window)
                        cx, cy = (right - left) // 2, (bottom - top) // 2
                        answer = server.call("click", window_id=int(window), x=cx, y=cy)
                        time.sleep(0.6)
                        facts["click passed"] = "guard: PASS" in answer[1]
                        facts["yellow ring"] = yellow_near(hwnd, *(spot_in_rust_preview if who == "Rust" else spot_in_preview)(hwnd, agent, left + cx, top + cy))
                        facts["bar"] = strip(hwnd)
                        press_preview_key(server)
                        facts["F10 hides"] = previews(server) == []
                        press_preview_key(server)
                        found = previews(server)
                        facts["F10 shows"] = len(found) == 1
                        if found:
                            hwnd = found[0]
                            width, height = client_size(hwnd)
                            button = (preview_button(hwnd, "Stop") if who == "Rust"
                                      else (width - 6 - BUTTON_WIDTH // 2, height - BAR_HEIGHT // 2))
                            win32.post_message(hwnd, win32.WM_LBUTTONDOWN, 1, win32.make_lparam(*button))
                            time.sleep(0.8)
                            answer = server.call("click", window_id=int(window), x=cx, y=cy)
                            facts["STOP refuses"] = answer[0] and answer[1].startswith("STOPPED")
                            facts["STOP puts back"] = wait_until(lambda: win32.window_rect(window) == original, 3)
                            facts["stopped bar"] = strip(hwnd)
                        facts["focus kept at the end"] = win32.user32.GetForegroundWindow() == front
                finally:
                    server.end()
                    time.sleep(0.5)
                facts["gone at the end"] = previews(server) == []
            facts["outside guard"] = (not outside.watcher.injected_mouse and not outside.watcher.injected_keys,
                                      outside.summary())
        finally:
            process.kill()
            time.sleep(0.3)
        # when it opens: "at_start" and "hotkey_only"
        for mode in ("at_start", "hotkey_only"):
            write_config({"allow": [{"program": "test_window.exe"}], "agent_monitor": agent["device"],
                          "preview": mode})
            process, window = open_test_window()
            try:
                server = Running(who)
                try:
                    server.call("list_windows")
                    time.sleep(1.0)
                    at_start = len(previews(server))
                    server.call("move_to_agent_screen", window_id=int(window))
                    time.sleep(1.0)
                    facts[mode] = (at_start, len(previews(server)))
                finally:
                    server.end()
            finally:
                process.kill()
                time.sleep(0.3)
        seen[who] = facts

    rust, python = seen["Rust"], seen["Python"]
    for who, facts in seen.items():
        check(f"{who} preview: none at start, opens on the first move, focus kept, the click passes",
              facts["none at start"] and facts["opens on move"] and facts["focus kept"] and facts.get("click passed"),
              str({k: v for k, v in facts.items() if "bar" not in k})[:300])
        check(f"{who} preview: the yellow ring where the agent clicked", facts.get("yellow ring", 0) > 20,
              f"{facts.get('yellow ring')} yellow pixels")
        check(f"{who} preview: Ctrl+Alt+F10 hides it and shows it again", facts.get("F10 hides") and facts.get("F10 shows"))
        check(f"{who} preview: STOP refuses the next action and puts the window back; gone at the end",
              facts.get("STOP refuses") and facts.get("STOP puts back") and facts["gone at the end"]
              and facts["focus kept at the end"])
        check(f"{who} preview: no fake input (outside guard)", facts["outside guard"][0], facts["outside guard"][1])
        check(f"{who} preview: 'at_start' opens it at the start, 'hotkey_only' never by itself",
              facts["at_start"] == (1, 1) and facts["hotkey_only"] == (0, 0), f"{facts['at_start']} {facts['hotkey_only']}")
    check("the preview: the same title from both", rust.get("title") == python.get("title"), f"{python.get('title')} {python.get('place')} / "
          f"{rust.get('title')} {rust.get('place')}")
    for who, facts in seen.items():
        check(f"{who} preview: the strip shows that it is stopped", facts.get("bar") and facts["bar"] != facts.get("stopped bar"))


def run_check(who, config=None, env=None, text=False):
    """`mime check` of one version: (exit code, its JSON or text)."""
    # The previous check's short test server may still be closing: wait for it,
    # else this check would (rightly) report "already running".
    wait_until(lambda: not server_running(), 10)
    command = ([sys.executable, "-P", "-m", "mime.check"] if who == "Python" else [str(RUST_EXE), "check"])
    environment = {**os.environ, **(env or {})}
    environment.pop("MIME_CONFIG", None)
    if config:
        environment["MIME_CONFIG"] = str(config)
    process = subprocess.run(command + ([] if text else ["--json"]), cwd=ROOT, capture_output=True,
                             timeout=120, env={**environment, "PYTHONPATH": str(ROOT)})
    output = process.stdout.decode("utf-8", "replace")
    if who == "Rust":                  # 7 tools more than the Python version, on purpose
        output = output.replace("offers its 16 tools", "offers its 8 tools")
    return process.returncode, (output if text else json.loads(output))


def without_program_line(report):
    """Everything but check 2 (Python's version / mime.exe's: different on purpose)."""
    return {"ready": report["ready"], "checks": [c for c in report["checks"] if c["check"] not in ("Python", "Program")]}


def check_checks(check):
    """`mime check` (Rust step 10): the same report from both, in many situations;
    and the old "second-screen" settings folder moved to "mime"."""
    notepad_rule = {"program": "notepad.exe", "title_contains": "test.txt"}
    situations = [
        ("one rule", {"allow": [notepad_rule]}),
        ("no rules", {"allow": []}),
        ("a blocked program", {"allow": [{"program": "cmd.exe"}, notepad_rule]}),
        ("a blocked program by full path", {"allow": [{"program": "%WINDIR%\\System32\\WindowsPowerShell\\v1.0\\powershell.exe"}]}),
        ("a wrong preview option", {"allow": [notepad_rule], "preview": "always"}),
        ("preview at_start", {"allow": [notepad_rule], "preview": "at_start"}),
        ("a named agent monitor", {"allow": [notepad_rule], "agent_monitor": "\\\\.\\DISPLAY1"}),
        ("an unknown agent monitor", {"allow": [notepad_rule], "agent_monitor": "\\\\.\\DISPLAY9"}),
        ("accents in a rule", {"allow": [{"program": "notepad.exe", "title_contains": "città"}]}),
    ]
    for name, config in situations:
        write_config(config)
        answers = {}
        for who in ("Python", "Rust"):
            # Every rule counts as new for each. (The check's own short test server
            # remembers the rules when it starts, in both versions.)
            forget_seen_rules()
            answers[who] = run_check(who, CONFIG)
        (python_code, python), (rust_code, rust) = answers["Python"], answers["Rust"]
        different = [(a, b) for a, b in zip(without_program_line(python)["checks"], without_program_line(rust)["checks"])
                     if a != b]
        check(f"mime check, {name}: the same report and exit code ({rust_code})",
              python_code == rust_code and without_program_line(python) == without_program_line(rust),
              f"exit codes {python_code} / {rust_code}; differing (Python, Rust): {different}"[:900])
    # the remembered rules: no "new" note once they were seen
    write_config({"allow": [notepad_rule]})
    forget_seen_rules()
    server = Running("Rust")
    server.call("list_windows")           # the lead remembers the rules
    server.end()
    answers = {who: run_check(who, CONFIG) for who in ("Python", "Rust")}
    check("mime check, rules already seen: the same report, no 'new' note",
          without_program_line(answers["Python"][1]) == without_program_line(answers["Rust"][1])
          and "new since" not in json.dumps(answers["Rust"][1]), str(answers)[:600])
    # a broken settings file: the same verdicts (the JSON error words differ by design)
    write_config("{not json")
    answers = {who: run_check(who, CONFIG) for who in ("Python", "Rust")}
    verdicts = {who: [(c["check"], c["status"], c["found"].split(":")[0]) for c in report["checks"]]
                for who, (code, report) in answers.items()}
    check("mime check, a broken config.json: the same verdicts (FAIL, the server can't start)",
          [v for v in verdicts["Python"] if v[0] != "Python"] == [v for v in verdicts["Rust"] if v[0] != "Program"]
          and answers["Rust"][0] == answers["Python"][0] == 1
          and answers["Rust"][1]["checks"][5]["found"] == "The server stopped right after starting.",
          f"{verdicts}"[:600])
    # with a server running, and with the stop key held by another program
    write_config({"allow": [notepad_rule]})
    server = Running("Rust")
    server.call("list_windows")
    try:
        answers = {who: run_check(who, CONFIG) for who in ("Python", "Rust")}
    finally:
        server.end()
    check("mime check while a server runs: the same report (hotkeys held by Mime, not started twice)",
          without_program_line(answers["Python"][1]) == without_program_line(answers["Rust"][1])
          and answers["Rust"][1]["checks"][5]["found"].startswith("Already running"), str(answers)[:600])
    stop_key = win32.user32.RegisterHotKey(None, 0xA123, 0x0001 | 0x0002 | 0x4000, 0x7B)   # Ctrl+Alt+F12
    try:
        answers = {who: run_check(who, CONFIG) for who in ("Python", "Rust")}
    finally:
        if stop_key:
            win32.user32.UnregisterHotKey(None, 0xA123)
    # (only the Rust version can change its keys, and says so)
    hotkeys = answers["Rust"][1]["checks"][4]
    other_keys = ", or choose other keys in Mime's settings"
    offered, hotkeys["todo"] = other_keys in hotkeys["todo"], hotkeys["todo"].replace(other_keys, "")
    check("mime check, the stop key taken by another program: the same FAIL",
          stop_key and offered and without_program_line(answers["Python"][1]) == without_program_line(answers["Rust"][1])
          and answers["Rust"][1]["checks"][4]["status"] == "FAIL" and answers["Rust"][0] == 1, str(answers)[:600])
    # the plain-text report
    texts = {who: run_check(who, CONFIG, text=True) for who in ("Python", "Rust")}
    drop = lambda report: "\n".join(line for line in report.splitlines()
                                     if not line.startswith(("OK   Python", "OK   Program")))
    import difflib
    differences = [line for line in difflib.ndiff(drop(texts["Python"][1]).splitlines(), drop(texts["Rust"][1]).splitlines())
                   if line[:1] in "+-?"]
    check("mime check, the plain-text report: the same words", not differences
          and texts["Python"][0] == texts["Rust"][0], f"exit codes {texts['Python'][0]} / {texts['Rust'][0]}; "
          + repr(differences)[:600])

    # The old "second-screen" folder, in a stand-in AppData folder per version.
    import shutil
    for case in ("moved", "copied while a file is open", "left alone when 'mime' exists"):
        outcome = {}
        for who in ("Python", "Rust"):
            base = SCRATCH / "legacy-test" / who
            shutil.rmtree(base, ignore_errors=True)
            legacy = base / "second-screen"
            legacy.mkdir(parents=True)
            (legacy / "config.json").write_text(json.dumps({"allow": [notepad_rule]}), encoding="utf-8")
            (legacy / "moved-windows.json").write_text(json.dumps({"owner_pid": 0, "windows": []}), encoding="utf-8")
            if case.startswith("left alone"):
                (base / "mime").mkdir()
                (base / "mime" / "config.json").write_text(json.dumps({"allow": []}), encoding="utf-8")
            held = open(legacy / "moved-windows.json", "rb") if case.startswith("copied") else None
            try:
                code, report = run_check(who, env={"LOCALAPPDATA": str(base)})
            finally:
                if held:
                    held.close()
            new = base / "mime"
            outcome[who] = (sorted(p.name for p in new.iterdir()) if new.exists() else None,
                            legacy.exists(),
                            json.loads((new / "config.json").read_text(encoding="utf-8"))["allow"] if new.exists() else None,
                            report["checks"][2]["status"],
                            report["checks"][2]["found"].replace(str(base), "<AppData>"))
        expected_moved = {"moved": False, "copied while a file is open": True, "left alone when 'mime' exists": True}[case]
        rust = outcome["Rust"]
        check(f"old 'second-screen' folder, {case}: the same result from both",
              outcome["Python"] == outcome["Rust"] and rust[1] == expected_moved
              and rust[2] == ([] if case.startswith("left alone") else [notepad_rule]),
              f"\n       Python: {outcome['Python']}\n       Rust:   {outcome['Rust']}")
    shutil.rmtree(SCRATCH / "legacy-test", ignore_errors=True)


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

    # Other windows, and move_back on an allowed window that wasn't moved.
    answers = {}
    for who in SERVERS:
        server = Running(who)
        try:
            taskbar = win32.user32.FindWindowW("Shell_TrayWnd", None)
            answers[who] = [server.call("click", window_id=65548, x=1, y=1)[:2],
                            server.call("move_back", window_id=int(taskbar or 0))[:2],
                            without_user_notes(server.call("move_back", window_id=int(notepad or 0)))]
        finally:
            server.end()
    check("not allowed: unknown window, the taskbar (same words)", answers["Python"][:2] == answers["Rust"][:2],
          f"{answers['Python'][:2]} / {answers['Rust'][:2]}")
    check("move_back on Notepad (never moved): the same answer", notepad and answers["Python"][2] == answers["Rust"][2]
          and answers["Rust"][2][1].startswith("This window was not moved by Mime."), str(answers)[:200])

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
    check("  ...and Rust names the way to go on", "Resume" in stopped["Rust"][0], stopped["Rust"][0])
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
          and unavailable["Python"]["windows"] == unavailable["Rust"]["windows"] == []
          and all(answer["note"].startswith("STOPPED") for answer in unavailable.values()), str(unavailable)[:400])
    check("  ...and Rust says which key it is", "another program" in unavailable["Rust"]["note"], unavailable["Rust"]["note"])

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
    # (the Rust version then goes on about programs Claude builds: test_programs.py)
    check("same instructions for Claude", rust["instructions"].startswith(python["instructions"]))
    check("same 8 tools, descriptions and arguments (plus 7 new ones in Rust)",
          python["tools"] == rust["tools"][:8] and len(rust["tools"]) == 16,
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
            # (another Notepad window may be open too: that's fine, both must list it)
            check(f"  ...and it found the Notepad test window",
                  sum("test.txt" in window["title"] for window in answers["Rust"]["windows"]) == 1,
                  "is the Notepad test window (scratch/test.txt) open?")

    write_config({"allow": [{"program": "notepad.exe", "title_contains": "test.txt"}]})
    for line, expected in RAW:
        answers = {who: ask_raw(command, [line], expected) for who, command in SERVERS.items()}
        python_answer, rust_answer = answers["Python"], answers["Rust"]
        if '"initialize"' in line:                     # the versions differ on purpose
            for answer in python_answer + rust_answer:
                if isinstance(answer, dict):
                    answer.get("result", {}).get("serverInfo", {}).pop("version", None)
                    answer.get("result", {}).pop("instructions", None)   # compared above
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
    action_checks(check)
    moving_checks(check)
    office_checks(check)
    preview_checks(check)
    check_checks(check)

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
    cargo = CARGO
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
