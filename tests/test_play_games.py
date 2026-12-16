"""
test_play_games.py - real games on the invisible desktop, seen and played only
through Mime: a 3D Godot game (Vulkan, Direct3D 12, and OpenGL, which can't be
photographed without a helper: test_opengl.py) and a web page in Chrome. Each is skipped if it isn't installed.

Godot is looked for in MIME_TEST_GODOT, then in the folder Godot in your user
folder. You can use the PC normally while it runs.
Run:  .venv\\Scripts\\python.exe -m tests.test_play_games
"""

import os
import re
import shutil
import sys
import tempfile
import time
from pathlib import Path

from tests.support import win32
from tests.support.server import server_running
from tests import test_programs as base
from tests.support import server as rust
from tests.support.picture import count_colour, unpack
from tests.test_programs import PROJECT

ROOT = Path(__file__).resolve().parent.parent
PAGE = """<!doctype html><title>?</title><body style="margin:0;background:#0000ff;height:100vh">
<input id=i style="position:absolute;left:20px;top:150px;width:200px;height:30px;box-sizing:border-box">
<div id=h style="position:absolute;left:300px;top:20px;width:100px;height:100px;background:#ffff00"></div><script>
const n = {keys: 0, held: 0, clicks: 0, doubles: 0, dragged: 0, wheel: 0, hover: 0}; let since = 0, path = [];
const show = () => document.title = "web " + Object.entries(n).map(p => p.join("=")).join(" ") + " text=" + i.value;
addEventListener("keydown", e => { if (e.code == "KeyD" && !e.repeat && e.target != i) { n.keys++; since = e.timeStamp } show() });
addEventListener("keyup", e => { if (e.code == "KeyD" && since) { n.held = Math.round(e.timeStamp - since); since = 0 } show() });
addEventListener("mousedown", () => { n.clicks++; show() }); addEventListener("dblclick", () => { n.doubles++; show() });
addEventListener("mousemove", e => { if (e.buttons) n.dragged++; show() }); addEventListener("wheel", e => { n.wheel += Math.sign(e.deltaY); show() });
h.onmouseenter = () => { n.hover++; show() }; i.oninput = show; show()</script>"""


def godot():
    named = os.environ.get("MIME_TEST_GODOT")
    found = [Path(named)] if named else sorted((Path.home() / "Godot").glob("Godot_v*_win64.exe"))
    return str(found[-1]) if found and found[-1].exists() else None


def main():
    if not rust.RUST_EXE.exists():
        print("OK   skipped: rust/target/release/mime.exe is not built (cargo build --release in rust/)")
        return 0
    if server_running():
        print("FAIL another Mime server is running (e.g. Claude Code's own): stop it first")
        return 1
    results = []

    def check(name, ok, detail=""):
        results.append(bool(ok))
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {str(detail)[:600]}"), flush=True)

    shutil.rmtree(PROJECT, ignore_errors=True)
    shutil.copytree(ROOT / "tests" / "games" / "godot", PROJECT)
    (PROJECT / "page.html").write_text(PAGE, encoding="utf-8")
    engine, browser, profile = godot(), base.chrome(), tempfile.mkdtemp()
    base.config(project_programs=[p for p in (engine, browser and {"program": browser, "chromium": True}) if p])
    before, watch = base.permission.read(), base.Watch()
    mime = rust.Running("Rust")

    def start(program, *arguments):
        error, text, data = mime.call("start_program", program=program, folder=str(PROJECT), arguments=list(arguments))
        assert not error and data["windows"], text
        return data["program_id"], data["windows"][0]["window_id"]

    def about(program):
        return next(p for p in mime.call("list_programs")[2]["programs"] if p["program_id"] == program)

    def act(tool, **arguments):
        error, text, _ = mime.call(tool, **arguments)
        return not error and "guard: PASS" in text, text

    try:
        if not engine:
            print("OK   skipped: Godot is not installed")
        for driver in ("vulkan", "d3d12", "opengl3") if engine else ():
            number, window = start(engine, "--rendering-driver", driver, "--audio-driver", "Dummy")
            time.sleep(2.5)

            def numbers():
                """The last line the game printed (one a second), as numbers."""
                line = [line for line in about(number)["output"].splitlines() if line.startswith("t=")][-1]
                return {key: float(value) for key, value in re.findall(r"(\w+)=(-?[\d.]+)", line)}

            result = mime.request("tools/call", {"name": "screenshot_window", "arguments": {"window_id": window}})["result"]
            notes = [part["text"] for part in result["content"] if part["type"] == "text"]
            if driver == "opengl3":
                check("Godot, OpenGL: the picture is blank, and Mime says why and what to do",
                      result["content"][0]["type"] == "image" and notes and "Vulkan" in notes[0] and "helper" in notes[0], notes)
            else:
                first = mime.picture(window)
                width, height, colour = unpack(first)
                shades = {colour(x, y) for x in range(20, width - 20, 10) for y in range(60, height - 20, 10)}
                check(f"Godot, {driver}: the game can be seen", not notes and len(shades) > 1, (notes, len(shades)))
            good, text = act("hold_keys", window_id=window, keys="d", seconds=1.5)
            time.sleep(1.2)
            held = numbers()
            check(f"Godot, {driver}: a key held for 1.5 seconds, and let go", good and 1.4 <= held["held"] <= 1.65 and held["d"] >= 1, (text, held))
            for x in (200, 250, 300):
                mime.call("move_mouse", window_id=window, x=x, y=200)
            good, text = act("click", window_id=window, x=300, y=200)
            time.sleep(1.2)
            after = numbers()
            check(f"Godot, {driver}: one click, and the mouse moving", good and after["clicks"] == 1 and after["looks"] >= 3
                  and after["held"] == held["held"], (text, after))
            if driver != "opengl3":
                check(f"Godot, {driver}: the picture shows that the cube changed", mime.picture(window) != first)
            print(f"     {after['fps']:.0f} pictures a second")
            mime.call("stop_program", program_id=number)

        if not browser:
            print("OK   skipped: no Chrome or Edge")
        else:
            number, window = start(browser, f"--user-data-dir={profile}", "--no-first-run", "--no-default-browser-check", "--mute-audio", "--disable-features=CalculateNativeWinOcclusion",
                                   "--window-size=600,450", f"--app={(PROJECT / 'page.html').as_uri()}")
            state = lambda: next((w["title"] for w in about(number).get("windows", []) if w["title"].startswith("web ")), "")
            rust.wait_until(state, 10)
            time.sleep(1)
            picture = mime.picture(window)
            check("Chrome: the page can be seen", count_colour(picture, (0, 0, 255)) > 1000, count_colour(picture, (0, 0, 255)))
            width, height, colour = unpack(picture)
            top = next(y for y in range(height) if colour(width // 2, y) == (0, 0, 255))
            left = next(x for x in range(width) if colour(x, top + 60) == (0, 0, 255))

            def value(name):
                return int(re.search(rf"\b{name}=(\d+)", state()).group(1))

            def step(name, wanted, tool, **arguments):
                good, text = act(tool, window_id=window, **arguments)
                time.sleep(0.5)
                check(f"Chrome: {name}", good and wanted(), (text, state()))

            step("a click", lambda: value("clicks") == 1, "click", x=left + 200, y=top + 60)
            step("a held key", lambda: value("keys") == 1 and 900 <= value("held") <= 1200, "hold_keys", keys="d", seconds=1)
            step("a double click", lambda: value("doubles") == 1, "click", x=left + 200, y=top + 60, double=True)
            step("a drag", lambda: value("dragged") > 5, "drag", from_x=left + 100, from_y=top + 60, to_x=left + 250, to_y=top + 130)
            step("the wheel", lambda: value("wheel") >= 1, "scroll", x=left + 200, y=top + 60)
            step("the mouse over something", lambda: value("hover") >= 1, "move_mouse", x=left + 350, y=top + 70)
            step("typing in a field", lambda: state().endswith("text=Ciao è 5 €"), "type_text", text="Ciao è 5 €", x=left + 100, y=top + 165)
            step("replacing it", lambda: state().endswith("text=new"), "type_text", text="new", x=left + 100, y=top + 165, replace_all=True)
            mime.call("stop_program", program_id=number)
    finally:
        if mime.process.poll() is None:
            mime.process.kill()
        time.sleep(1)
        watch.done.set()
    names = {win32.process_path(pid).lower() for pid in watch.fronts if base.alive(pid)}
    check("the whole time: the mouse was never locked, no game was in front",
          watch.locked == 0 and not any("godot" in name for name in names), (watch.locked, names))
    check("at the end the permissions are exactly as at the start", base.permission.read() == before)
    shutil.rmtree(PROJECT, ignore_errors=True)
    shutil.rmtree(profile, ignore_errors=True)
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
