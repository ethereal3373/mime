"""
test_folder_code.py - security: a folder you open in Claude Code must not be
able to run its own code inside Mime (security review, finding 1).

Claude Code starts the server in the folder you opened. Plain `python -m ...`
looks for code in that folder FIRST, so a folder with its own `mime`
package, or a file named like a standard module (json.py), would run inside
the server. `-P` turns that off.

(This is about the Python version. From 1.0.0 the plugin starts mime.exe
through bin/mime.cmd instead; tests/test_launcher.py checks the same for it.)

The test makes such a "bad folder" in scratch/ (fake code that only prints a
message and exits) and checks:
  - the Python server's command has -P
  - control: WITHOUT -P the fake code really would run (so the test can see it)
  - that command, started in the bad folder, runs the REAL server
  - our own helper processes (setup check, watchdog) get -P and find the real
    package, not the fake one

Run:  .venv\\Scripts\\python.exe -m tests.test_folder_code
"""

import json
import os
import shutil
import subprocess
import sys
from pathlib import Path

from mime.monitors import safe_python_args, safe_python_env

ROOT = Path(__file__).resolve().parent.parent
BAD = ROOT / "scratch" / "bad-folder"
CONFIG = ROOT / "scratch" / "test-folder-code-config.json"
FAKE = 'import sys\nsys.exit("FAKE CODE FROM THE OPENED FOLDER RAN")\n'


def make_bad_folder():
    shutil.rmtree(BAD, ignore_errors=True)
    (BAD / "mime").mkdir(parents=True)
    (BAD / "mime" / "__init__.py").write_text(FAKE, encoding="utf-8")
    (BAD / "mime" / "server.py").write_text(FAKE, encoding="utf-8")
    (BAD / "json.py").write_text(FAKE, encoding="utf-8")


# How the Python server is started (by the v0.9 plugin, and by .mcp.json from
# tools/make_mcp_json.py).
PYTHON_SERVER_ARGS = ["-P", "-m", "mime.server"]


def start_and_initialize(python_args):
    """Start the server like the plugin does, in the bad folder. Returns what it said."""
    env = dict(os.environ, PYTHONPATH=str(ROOT), MIME_CONFIG=str(CONFIG))
    process = subprocess.Popen([sys.executable, *python_args], cwd=BAD, env=env,
                               stdin=subprocess.PIPE, stdout=subprocess.PIPE, stderr=subprocess.PIPE,
                               text=True, encoding="utf-8", creationflags=0x08000000)
    request = {"jsonrpc": "2.0", "id": 1, "method": "initialize", "params": {
        "protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}}
    try:
        out, err = process.communicate(json.dumps(request) + "\n", timeout=60)
    except subprocess.TimeoutExpired:
        process.kill()
        out, err = process.communicate()
    return out + err


def main():
    results = []
    make_bad_folder()
    CONFIG.write_text(json.dumps({"allow": []}), encoding="utf-8")

    args = PYTHON_SERVER_ARGS
    results.append(("the Python server's command has -P", args[:1] == ["-P"], " ".join(args)))

    unsafe = start_and_initialize([a for a in args if a != "-P"])
    results.append(("control: without -P the fake code runs", "FAKE CODE" in unsafe, ""))

    safe = start_and_initialize(args)
    results.append(("that command in the bad folder: the real server answers",
                    "FAKE CODE" not in safe and '"serverInfo"' in safe and "mime" in safe, ""))

    probe = ("import json, mime; "
             "print(json.__file__); print(mime.__file__)")
    run = subprocess.run([sys.executable, *safe_python_args(), "-c", probe], cwd=BAD, env=safe_python_env(),
                         capture_output=True, text=True, encoding="utf-8")
    lines = run.stdout.splitlines()
    results.append(("our helper processes: -P, real json and real mime",
                    run.returncode == 0 and len(lines) == 2 and str(BAD) not in run.stdout
                    and Path(lines[1]).resolve().parent.parent == ROOT, f"exit {run.returncode}" + (f" {run.stderr[-300:]}" if run.returncode else "")))

    shutil.rmtree(BAD, ignore_errors=True)
    CONFIG.unlink(missing_ok=True)
    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + (f"  - {detail}" if detail else ""))
    return 0 if results and all(ok for _, ok, _ in results) else 1


if __name__ == "__main__":
    sys.exit(main())
