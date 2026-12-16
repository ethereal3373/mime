"""
test_opengl.py - hidden programs that draw with OpenGL, seen through the small
helper they hand their pictures over with (skills/run-hidden/mime_picture.*).

  1. without the helper: blank, and Mime says what to do;
  2. with it: the right colours at the right places, also
     after a click, when waiting for a change, and in the preview;
  3. a program that doesn't hand over: Mime waits a second, not longer;
  4. nothing is left on the disk, and started in another way the helper does nothing;
  5. a Godot game with its OpenGL renderer (if Godot is installed).

The test's own program draws through Windows' opengl32.dll: no package needed.
You can use the PC normally while it runs.
Run:  .venv\\Scripts\\python.exe -m tests.test_opengl
"""

import os
import shutil
import subprocess
import sys
import tempfile
import time
from pathlib import Path

from tests.support.picture import capture_pixels
from tests.support.server import server_running
from tests import test_programs as base
from tests.support import server as rust
from tests.support.picture import unpack
from tests.test_play_games import godot
from tests.test_programs import PROJECT, PYTHON
from tests.test_watch import press_preview_key, previews

HELPERS = rust.ROOT / "skills" / "run-hidden"
# Four quarters: red, green / blue, yellow. A click makes the first one white. "silent": it stops handing over.
PROGRAM = '''
import ctypes as C, sys, time, tkinter as tk
help = "helper" in sys.argv
if help: import mime_picture
u, g, gl = C.windll.user32, C.windll.gdi32, C.windll.opengl32
for f, r, a in ((u.GetDC, C.c_void_p, [C.c_void_p]), (gl.wglCreateContext, C.c_void_p, [C.c_void_p]), (gl.wglMakeCurrent, C.c_int, [C.c_void_p] * 2),
                (g.ChoosePixelFormat, C.c_int, [C.c_void_p] * 2), (g.SetPixelFormat, C.c_int, [C.c_void_p, C.c_int, C.c_void_p]),
                (g.SwapBuffers, C.c_int, [C.c_void_p]), (gl.glClearColor, None, [C.c_float] * 4)):
    f.restype, f.argtypes = r, a
root = tk.Tk(); root.title("Mime test OpenGL"); root.geometry("400x300")
field = tk.Frame(root, bg="#303030"); field.pack(fill="both", expand=True); root.update()
first = [(1.0, 0.0, 0.0)]
def click(_): first[0] = (1.0, 1.0, 1.0)
field.bind("<Button-1>", click)
dc = u.GetDC(field.winfo_id())
form = (C.c_ubyte * 40)(40, 0, 1, 0, 0x25, 0, 0, 0, 0, 32)      # PFD_DRAW_TO_WINDOW | SUPPORT_OPENGL | DOUBLEBUFFER, 32 bits
g.SetPixelFormat(dc, g.ChoosePixelFormat(dc, form), form)
print("context", gl.wglMakeCurrent(dc, gl.wglCreateContext(dc)), flush=True)
drawn = 0
while True:
    try: root.update(); w, h = field.winfo_width(), field.winfo_height()
    except tk.TclError: break
    gl.glViewport(0, 0, w, h); gl.glEnable(0x0C11)               # GL_SCISSOR_TEST
    for x, y, colour in ((0, 1, first[0]), (1, 1, (0.0, 1.0, 0.0)), (0, 0, (0.0, 0.0, 1.0)), (1, 0, (1.0, 1.0, 0.0))):
        gl.glScissor(x * w // 2, y * h // 2, w - w // 2, h - h // 2); gl.glClearColor(*colour, 1.0); gl.glClear(0x4000)
    gl.glDisable(0x0C11)
    if help and "silent" not in sys.argv: mime_picture.hand_over()
    g.SwapBuffers(dc); drawn += 1
    if drawn == 1: print("drawing", flush=True)
    time.sleep(0.01)
'''
RED, GREEN, BLUE, YELLOW, WHITE = (255, 0, 0), (0, 255, 0), (0, 0, 255), (255, 255, 0), (255, 255, 255)


def quarters(png):
    """The colours in the middle of the four quarters of the window's inside."""
    width, height, colour = unpack(png)
    inside = (400, 300)                                              # (the size the program asked for)
    left, top = (width - 400) // 2, height - 300 - (width - 400) // 2   # the frame is as thick below as at the sides
    return [tuple(colour(left + inside[0] * x // 4, top + inside[1] * y // 4)) for y in (1, 3) for x in (1, 3)]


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
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {str(detail)[:700]}"), flush=True)

    shutil.rmtree(PROJECT, ignore_errors=True)
    PROJECT.mkdir(parents=True)
    (PROJECT / "game.py").write_text(PROGRAM, encoding="utf-8")
    shutil.copy(HELPERS / "mime_picture.py", PROJECT)
    engine = godot()
    base.config(project_programs=[program for program in (PYTHON, engine) if program], preview="hotkey_only")
    left_over = Path(tempfile.gettempdir()) / "mime-pictures-999999"     # as after a crash
    left_over.mkdir(exist_ok=True)
    mime = rust.Running("Rust")
    folder = Path(tempfile.gettempdir()) / f"mime-pictures-{mime.process.pid}"

    def start(program, *arguments, place=PROJECT):
        error, text, data = mime.call("start_program", program=program, folder=str(place), arguments=list(arguments))
        assert not error and data["windows"], text
        time.sleep(1)
        return data["program_id"], data["windows"][0]["window_id"]

    def look(window):
        """(png, what Mime says with it, seconds it took)"""
        import base64
        began = time.monotonic()
        content = mime.request("tools/call", {"name": "screenshot_window", "arguments": {"window_id": window}})["result"]["content"]
        picture = next(base64.b64decode(part["data"]) for part in content if part["type"] == "image")
        return picture, " ".join(part["text"] for part in content if part["type"] == "text"), time.monotonic() - began

    try:
        mime.call("list_windows")
        check("a folder left by a crash is removed at the start", not left_over.exists())

        # --- without the helper ----------------------------------------------------------------------
        number, window = start(PYTHON, "-u", "game.py")
        output = mime.call("list_programs")[2]["programs"][-1]["output"]
        check("(the test program really draws with OpenGL)", "context 1" in output and "drawing" in output, output)
        png, note, _ = look(window)
        if note:
            check("without the helper: blank, and Mime says what helps", "picture helper (the skill run-hidden" in note, note)
        else:
            check("without the helper: this PC shows OpenGL anyway", quarters(png) == [RED, GREEN, BLUE, YELLOW], quarters(png))
        mime.call("stop_program", program_id=number)

        # --- with it -------------------------------------------------------------------------------------
        number, window = start(PYTHON, "-u", "game.py", "helper")
        png, note, took = look(window)
        check("with the helper: every colour in its place", quarters(png) == [RED, GREEN, BLUE, YELLOW] and not note, (quarters(png), note))
        check("  ...and quickly", took < 0.6, took)
        mime.call("click", window_id=window, x=100, y=100)
        error, text, _ = mime.call("wait_for_change", window_id=window, seconds=10)
        result = look(window)
        check("a click, then waiting for the change", not error and quarters(result[0])[0] == WHITE, (text, quarters(result[0])))
        press_preview_key(mime)
        time.sleep(1.5)
        pixels, width, height = capture_pixels(previews(mime)[0])
        seen = {tuple(pixels[i + 2 - k] for k in range(3)) for i in range(0, len(pixels), 4 * 37)}
        check("the user sees it in the preview", {GREEN, BLUE, YELLOW} <= seen, len(seen))
        press_preview_key(mime)
        files = [file.name for file in folder.iterdir()]
        check("no picture stays on the disk", files and not any(name.endswith((".picture", ".new", ".want")) for name in files), files)
        mime.call("stop_program", program_id=number)
        rust.wait_until(lambda: not folder.exists(), 5)
        check("  ...and after the last program its folder is gone", not folder.exists())

        # --- one that doesn't hand over ---------------------------------------------------------------------
        number, window = start(PYTHON, "-u", "game.py", "helper", "silent")
        png, note, took = look(window)
        check("a program that never hands over: Mime says so, and doesn't wait long", "has Mime's picture helper" in note and took < 8, (note, took))
        mime.call("stop_program", program_id=number)

        # --- in another way ---------------------------------------------------------------------------------------
        without = subprocess.run([PYTHON, "-c", "import mime_picture; mime_picture.hand_over(); print('fine')"], cwd=PROJECT,
                                 capture_output=True, text=True, env={key: value for key, value in os.environ.items() if key != "MIME_PICTURES"})
        check("started without Mime, the helper does nothing", without.stdout.strip() == "fine", without)

        # --- Godot ---------------------------------------------------------------------------------------------------
        if not engine:
            print("OK   skipped: Godot is not installed")
        else:
            game = PROJECT / "godot game"
            shutil.copytree(rust.ROOT / "tests" / "games" / "godot", game)
            shutil.copy(HELPERS / "mime_picture.gd", game)
            with open(game / "project.godot", "a", encoding="utf-8") as file:
                file.write('\n[autoload]\n\nMimePicture="*res://mime_picture.gd"\n')
            number, window = start(engine, "--rendering-driver", "opengl3", "--audio-driver", "Dummy", place=game)
            time.sleep(2)
            png, note, took = look(window)
            width, height, colour = unpack(png)
            shades = {tuple(colour(x, y)) for x in range(20, width - 20, 10) for y in range(60, height - 20, 10)}
            check("Godot with OpenGL: the game can be seen", not note and len(shades) > 1, (note, len(shades)))
            mime.call("hold_keys", window_id=window, keys="d", seconds=1)
            check("  ...and that it goes on", look(window)[0] != png)
            if "--picture" in sys.argv:
                (rust.SCRATCH / "opengl-godot.png").write_bytes(look(window)[0])
            output = mime.call("list_programs")[2]["programs"][-1]["output"]
            check("  ...without an error from the helper", "mime_picture" not in output, output)
            mime.call("stop_program", program_id=number)
    finally:
        mime.end()
        time.sleep(0.5)
    check("at the end nothing is left", not folder.exists())
    shutil.rmtree(PROJECT, ignore_errors=True)
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
