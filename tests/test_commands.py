"""
test_commands.py - the check before Claude's commands: "would this open a
window on the user's screen?" (check_command; Claude Code's hook asks it, see
hooks/hooks.json). Only the Rust version has it.

Nothing in the lists below is run: the server only reads the commands.
You can use the PC normally while it runs.
Run:  .venv\\Scripts\\python.exe -m tests.test_commands
"""

import json
import os
import shutil
import subprocess
import sys
import time

from tests.support.server import server_running
from tests import test_programs as base
from tests.support import server as rust
from tests.test_programs import PROJECT, PYTHON

CSC = r"C:\Windows\Microsoft.NET\Framework64\v4.0.30319\csc.exe"
P = str(PROJECT)
BASH_P = "/" + P[0].lower() + P[2:].replace("\\", "/")            # the way Git Bash writes it
FILES = {
    "main.py": "import sys\nfrom game import play\nplay()\n",
    "game.py": "import random, pygame as pg\ndef play(): pass\n",
    "tool.py": "import json, sys\nprint('tkinter is not used here')\n",
    "tk.py": "from tkinter import ttk\n",
    "pack/__init__.py": "", "pack/__main__.py": "from . import window\n", "pack/window.py": "import pyglet\n",
    "project.godot": "", "index.html": "<title>x</title>",
    "rustgame/Cargo.toml": "[package]\nname = \"g\"\n[dependencies]\nbevy = \"0.15\"\n",
    "rusttool/Cargo.toml": "[package]\nname = \"t\"\n[dependencies]\nserde = \"1\"\n",
    "cs/g.csproj": "<Project><PropertyGroup><UseWindowsForms>true</UseWindowsForms></PropertyGroup></Project>",
    "cstool/t.csproj": "<Project><PropertyGroup><OutputType>Exe</OutputType></PropertyGroup></Project>",
    "app/package.json": '{"devDependencies": {"electron": "^30"}}', "web/package.json": '{"devDependencies": {"vite": "^5"}}',
}


def commands(godot, chrome):
    """(opens a window?, shell, command)"""
    g, gs = godot.replace("\\", "/"), godot
    yes = [
        ("Bash", f'"{g}" --path .'), ("Bash", f'"{g}" --path . --rendering-driver vulkan &'), ("Bash", "godot --path . 2>&1 | head -5"),
        ("Bash", f'cd "{BASH_P}" && timeout 10 "{g}" --path .'), ("Bash", f'GODOT="{g}"; "$GODOT" --path .'),
        ("Bash", f'export GODOT="{g}"\n${{GODOT}} --path . > log.txt 2>&1 &'), ("Bash", 'cmd //c "start godot.exe --path ."'),
        ("PowerShell", f'& "{gs}" --path .'), ("PowerShell", f'$g = "{gs}"; & $g --path .'),
        ("PowerShell", f'Start-Process -FilePath "{gs}" -ArgumentList "--path",".","--verbose"'),
        ("PowerShell", f'Start-Process "{gs}" -WorkingDirectory . -WindowStyle Minimized'),
        ("Bash", "python main.py"), ("Bash", "python -u ./main.py --level 2"), ("Bash", "py tk.py"), ("Bash", "python -m pack"),
        ("Bash", "echo starting; python3 main.py &"), ("Bash", "uv run main.py"), ("Bash", "nohup pythonw tk.py > /dev/null 2>&1 &"),
        ("PowerShell", "python main.py; if ($?) { echo ok }"), ("PowerShell", "cd pack; cd ..; python .\\tk.py"),
        ("Bash", "./window.exe"), ("Bash", "window"), ("PowerShell", ".\\window.exe -x"), ("PowerShell", "ii .\\window.exe"),
        ("Bash", "./hidden.exe"), ("Bash", 'start "" window.exe'), ("Bash", "start index.html"), ("PowerShell", "Start-Process index.html"),
        ("PowerShell", "start http://localhost:5173"), ("Bash", "explorer.exe index.html"),
        ("Bash", "cd rustgame && cargo run --release"), ("Bash", "cd cs && dotnet run"), ("Bash", "cd app && npm start"),
        ("Bash", "cd app && npx electron ."), ("Bash", 'powershell -NoProfile -Command "python main.py"'),
    ]
    no = [
        ("Bash", f'"{g}" --headless --path . --import'), ("Bash", f'"{g}" --version'), ("Bash", 'ls; git status; grep -rn "godot --path ." .'),
        ("Bash", "git commit -m 'run godot --path . to play'"), ("Bash", "cat > run.md <<'EOF'\ngodot --path .\npython main.py\nEOF\nls"),
        ("PowerShell", "git commit -m @'\npython main.py\n'@"), ("Bash", "# python main.py\nls"),
        ("Bash", "python tool.py"), ("Bash", "python -m pytest"), ("Bash", "python -m py_compile main.py game.py"), ("Bash", 'python -c "import tkinter"'),
        ("Bash", "python missing.py"), ("Bash", "cat main.py"), ("Bash", "SDL_VIDEODRIVER=dummy python main.py"),
        ("PowerShell", "$env:SDL_VIDEODRIVER='dummy'; python main.py"), ("Bash", "pip install pygame"),
        ("Bash", "./console.exe"), ("Bash", "./hidden.exe --version | head -1"), ("PowerShell", ".\\hidden.exe --help"), ("Bash", "cd rustgame && cargo build"), ("Bash", "cd rusttool && cargo run"), ("Bash", "cd cstool && dotnet run"),
        ("Bash", "cd cs && dotnet build"), ("Bash", "cd app && npm install electron"), ("Bash", "cd web && npm run dev"), ("Bash", "cd app && npm run build"),
        ("Bash", "python main.py  # mime: ok"), ("Bash", f'cd "{os.environ["SystemRoot"]}" && notepad.exe'), ("Bash", ""), ("Bash", "'\"$(("),
    ]
    if chrome:
        yes.append(("PowerShell", f'& "{chrome}" --app=http://localhost:8000'))
        no.append(("PowerShell", f'& "{chrome}" --headless=new --screenshot http://localhost:8000'))
    return [(True, *one) for one in yes] + [(False, *one) for one in no]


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
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {str(detail)[:900]}"), flush=True)

    shutil.rmtree(PROJECT, ignore_errors=True)
    for name, text in FILES.items():
        (PROJECT / name).parent.mkdir(parents=True, exist_ok=True)
        (PROJECT / name).write_text(text, encoding="utf-8")
    main_cs = "static class P { static void Main() { } }"
    extern = ('static class P { [System.Runtime.InteropServices.DllImport("user32.dll")] static extern System.IntPtr CreateWindowExW(); '
              "static void Main() { } }")
    for name, kind, text in (("window", "winexe", main_cs), ("console", "exe", main_cs), ("hidden", "exe", extern)):
        (PROJECT / "x.cs").write_text(text)
        subprocess.run([CSC, "/nologo", f"/target:{kind}", f"/out:{PROJECT / (name + '.exe')}", str(PROJECT / "x.cs")],
                       check=True, capture_output=True, creationflags=0x08000000)
    godot = PROJECT.parent / "Godot engine" / "Godot.exe"          # elsewhere; any file will do
    godot.parent.mkdir(exist_ok=True)
    shutil.copy(PROJECT / "window.exe", godot)
    chrome = base.chrome()
    base.config(project_programs=[PYTHON, str(godot)] + ([{"program": chrome, "chromium": True}] if chrome else []))
    mime = rust.Running("Rust")
    try:
        def ask(command, shell="Bash", folder=P):
            result = mime.request("tools/call", {"name": "check_command", "arguments": {
                "command": command, "folder": folder, "tool": shell}})["result"]
            answer = json.loads(result["content"][0]["text"])
            return answer.get("hookSpecificOutput", {})

        wrong = {True: [], False: []}
        slowest, everything = 0, commands(str(godot), chrome)
        for opens, shell, command in everything:
            started = time.perf_counter()
            answer = ask(command, shell)
            slowest = max(slowest, time.perf_counter() - started)
            if (answer.get("permissionDecision") == "deny") != opens:
                wrong[opens].append(f"{shell}: {command}")
        check(f"{sum(o for o, *_ in everything)} commands that open a window are caught", not wrong[True], "\n     ".join(wrong[True]))
        check(f"{sum(not o for o, *_ in everything)} commands that don't are left alone", not wrong[False], "\n     ".join(wrong[False]))
        check("each answer takes less than 50 ms", slowest < 0.05, f"{slowest * 1000:.0f} ms")
        print(f"     slowest answer: {slowest * 1000:.1f} ms")

        reason = ask(f'"{godot}" --path . --verbose').get("permissionDecisionReason", "")
        example = json.loads(reason[reason.index("{"):reason.rindex("}") + 1])
        check("the refusal says what to do instead", "start_program" in reason and "# mime: ok" in reason and example["folder"] == P
              and example["program"] == str(godot) and example["arguments"] == ["--path", ".", "--verbose"], reason)
        reason = ask("python main.py").get("permissionDecisionReason", "")
        example = json.loads(reason[reason.index("{"):reason.rindex("}") + 1])
        check("  ...and names the cause", "main.py uses pygame" in reason and example["program"] == PYTHON
              and example["arguments"] == ["-u", "main.py"], reason)
        error, text, data = mime.call("start_program", **{**example, "arguments": ["-u", "tool.py"]})
        check("  ...in a form start_program accepts", not error and data["exit_code"] == 0, text)

        elsewhere = str(rust.ROOT)
        check("outside the allowed folders it stays silent", ask("python main.py", folder=elsewhere) == {}
              and ask(f'"{godot}" --path .', folder=elsewhere) == {})
        check("  ...unless the command names an allowed one", ask(f'"{godot}" --path "{P}"', folder=elsewhere) != {}
              and ask(f'cd "{P}" && python main.py', folder=elsewhere) != {} and ask(f'python "{P}\\main.py"', folder=elsewhere) != {})
        tools = [tool["name"] for tool in mime.request("tools/list", {})["result"]["tools"]]
        check("Claude doesn't see the check among the tools", "check_command" not in tools and len(tools) == 16, tools)

        # While a tool is busy: the answer comes first.
        (PROJECT / "w.py").write_text("import tkinter\nroot = tkinter.Tk(); root.title('Mime test'); root.mainloop()")
        data = mime.call("start_program", program=PYTHON, folder=P, arguments=["w.py"])[2]
        for number, name, arguments in ((901, "hold_keys", {"window_id": data["windows"][0]["window_id"], "keys": "a", "seconds": 2}),
                                        (902, "check_command", {"command": "ls", "folder": P, "tool": "Bash"})):
            mime.process.stdin.write(json.dumps({"jsonrpc": "2.0", "id": number, "method": "tools/call",
                                                 "params": {"name": name, "arguments": arguments}}) + "\n")
        started = time.perf_counter()
        mime.process.stdin.flush()
        first = json.loads(mime.process.stdout.readline())["id"]
        waited = time.perf_counter() - started
        second = json.loads(mime.process.stdout.readline())["id"]
        check("it answers at once while Mime holds a key for Claude", (first, second) == (902, 901) and waited < 0.2, (first, second, waited))
        mime.end()

        # What Claude is told at the start of a session
        def told():
            """The instructions in the server's first answer."""
            process = subprocess.run([str(rust.RUST_EXE), "serve"], capture_output=True, text=True, encoding="utf-8", timeout=20,
                                     env={**os.environ, "MIME_CONFIG": str(rust.CONFIG)},
                                     input=json.dumps({"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {}}) + "\n")
            return json.loads(process.stdout.splitlines()[0])["result"]["instructions"]

        text = told()
        check("at the start Claude is told what it may run hidden", P in text and str(godot) in text and "start_program" in text
              and len(text.encode()) < 2048, (len(text.encode()), text))
        check("  ...and where the settings file really is", str(rust.CONFIG.resolve()) in text, text)
        long = [PROJECT / (letter * 110) for letter in "abcde"]
        for folder in long:
            folder.mkdir()
        rust.write_config({"allow": [], "project_folders": [str(folder) for folder in long], "project_programs": [PYTHON, str(godot)]})
        text = told()
        check("  ...also with many long folder names it stays short enough (2 KB)", len(text.encode()) < 2048 and "and 2 more" in text
              and str(rust.CONFIG.resolve()) in text, (len(text.encode()), text))
        rust.write_config({"allow": []})
        text = told()
        check("  ...or that the user allowed no folder yet", "no project folder yet" in text, text)
        mime = rust.Running("Rust")
        check("without allowed folders the check says nothing", ask("python main.py") == {})
        mime.end()
    finally:
        if mime.process.poll() is None:
            mime.process.kill()
        time.sleep(0.5)
        shutil.rmtree(godot.parent, ignore_errors=True)
    shutil.rmtree(PROJECT, ignore_errors=True)
    hooks = json.loads((rust.ROOT / "hooks" / "hooks.json").read_text(encoding="utf-8"))["hooks"]["PreToolUse"][0]
    check("hooks.json asks this server's check_command", hooks["hooks"][0]["server"] == "plugin:mime:mime"
          and hooks["hooks"][0]["tool"] == "check_command" and hooks["matcher"] == "Bash|PowerShell")
    return 0 if all(results) else 1


if __name__ == "__main__":
    sys.exit(main())
