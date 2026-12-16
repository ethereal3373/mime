"""
test_launcher.py - Rust step 11: bin/mime.cmd, the plugin's launcher.

mime.exe is attached to each GitHub release; the launcher downloads it once
and checks its SHA-256 fingerprint before every start. This test uses a
pretend release on this PC (a file:// address), a copy of the launcher with
that address and the fingerprint of the mime.exe built here, and a stand-in
AppData folder. Paths with a space in them, like many user names.

It needs no hands-off: no window is touched (the server only lists its tools).

Checks:
  1. the first start downloads mime.exe, and the server answers through the
     launcher exactly as Claude Code starts it (cmd.exe /d /c "...mime.cmd")
  2. nothing but the server's own messages on the normal output
  3. older downloaded versions are removed
  4. the next start uses the downloaded file (the release can be gone)
  5. ending cmd.exe (as Claude Code does) ends mime.exe too
  6. words are passed on (mime.cmd --version), and so is the exit code
  7. a changed mime.exe is deleted and NOT started
  8. a download that doesn't match is deleted and NOT started
  9. a failed download gives a clear message
 10. started in a folder with its own "curl" and "certutil" (Claude Code
     starts it in the folder you opened), it still uses Windows' own
 11. the real bin/mime.cmd differs from the test copy only in those lines,
     and has Windows line endings (needed by cmd.exe)

Run:  .venv\\Scripts\\python.exe -m tests.test_launcher
"""

import hashlib
import json
import os
import shutil
import subprocess
import sys
import time
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "rust" / "target" / "release" / "mime.exe"
LAUNCHER = ROOT / "bin" / "mime.cmd"
PLACE = ROOT / "scratch" / "launcher test"
VERSION = "9.9.9-test"


def prepare():
    """The pretend release, the launcher copy and the stand-in AppData folder."""
    shutil.rmtree(PLACE, ignore_errors=True)
    release, plugin, appdata = PLACE / "release", PLACE / "plugin root" / "bin", PLACE / "app data"
    for folder in (release, plugin, appdata):
        folder.mkdir(parents=True)
    shutil.copy(EXE, release / "mime.exe")
    fingerprint = hashlib.sha256(EXE.read_bytes()).hexdigest()
    text = LAUNCHER.read_bytes().decode("ascii")
    for line, new in ((f'set "VERSION=', f'set "VERSION={VERSION}"'),
                      ('set "SHA256=', f'set "SHA256={fingerprint}"'),
                      # (a "%" must be written "%%" in a batch file; GitHub's address has none)
                      ('set "URL=', f'set "URL={(release / "mime.exe").as_uri().replace("%", "%%")}"')):
        start = text.index(line)
        text = text[:start] + new + text[text.index("\r\n", start):]
    (plugin / "mime.cmd").write_bytes(text.encode("ascii"))
    return release, plugin / "mime.cmd", appdata


def start(launcher, appdata, words=(), stdin=b""):
    """Run the launcher as Claude Code does: (exit code, normal output, error output)."""
    environment = {**os.environ, "LOCALAPPDATA": str(appdata)}
    environment.pop("MIME_CONFIG", None)
    process = subprocess.run(["cmd.exe", "/d", "/c", str(launcher), *words], input=stdin,
                             capture_output=True, env=environment, timeout=60)
    return process.returncode, process.stdout.decode("utf-8", "replace"), process.stderr.decode("utf-8", "replace")


HANDSHAKE = "".join(json.dumps(message) + "\n" for message in (
    {"jsonrpc": "2.0", "id": 1, "method": "initialize",
     "params": {"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "test", "version": "0"}}},
    {"jsonrpc": "2.0", "method": "notifications/initialized"},
    {"jsonrpc": "2.0", "id": 2, "method": "tools/list", "params": {}},
)).encode()


def tools_of(output):
    """The tool names in the server's answers; None if anything else was printed."""
    try:
        answers = [json.loads(line) for line in output.splitlines() if line.strip()]
    except ValueError:
        return None
    listed = [a for a in answers if a.get("id") == 2]
    return sorted(tool["name"] for tool in listed[0]["result"]["tools"]) if listed else []


def mime_running():
    """True while the downloaded test mime.exe runs."""
    listing = subprocess.run(["tasklist", "/FI", f"IMAGENAME eq mime-{VERSION}.exe", "/FO", "CSV", "/NH"],
                             capture_output=True).stdout.decode("latin-1")
    return f"mime-{VERSION}.exe".lower() in listing.lower()


def wait_until(condition, seconds):
    end = time.time() + seconds
    while time.time() < end:
        if condition():
            return True
        time.sleep(0.1)
    return condition()


def main():
    if not EXE.exists():
        print("Build mime.exe first: cargo build --release (in rust/)")
        return 1
    results = []
    release, launcher, appdata = prepare()
    downloaded = appdata / "mime" / "bin" / f"mime-{VERSION}.exe"
    old = appdata / "mime" / "bin" / "mime-0.0.1.exe"
    old.parent.mkdir(parents=True)
    old.write_bytes(b"an older version")

    code, output, errors = start(launcher, appdata, stdin=HANDSHAKE)
    tools = tools_of(output)
    results.append(("first start: downloads mime.exe, the server answers with its 16 tools",
                    code == 0 and tools is not None and len(tools) == 16 and downloaded.exists()
                    and "downloading" in errors, f"exit {code}, tools {tools}, errors: {errors[-300:]}"))
    results.append(("only the server's messages on the normal output", tools is not None, output[:300]))
    results.append(("older versions removed, nothing half-downloaded left",
                    not old.exists() and sorted(p.name for p in downloaded.parent.iterdir()) == [downloaded.name],
                    str(list(downloaded.parent.iterdir()))))

    (release / "mime.exe").unlink()                       # the release is gone: no download needed
    code, output, errors = start(launcher, appdata, stdin=HANDSHAKE)
    results.append(("next start: uses the downloaded file, no download",
                    code == 0 and tools_of(output) == tools and "downloading" not in errors, f"exit {code}: {errors[-300:]}"))

    # Claude Code ends the cmd.exe it started (and closes the pipe): mime.exe must end too.
    process = subprocess.Popen(["cmd.exe", "/d", "/c", str(launcher)], stdin=subprocess.PIPE, stdout=subprocess.PIPE,
                               stderr=subprocess.DEVNULL, env={**os.environ, "LOCALAPPDATA": str(appdata)})
    process.stdin.write(HANDSHAKE)
    process.stdin.flush()
    answered = process.stdout.readline().startswith(b"{")
    running_before = mime_running()
    process.kill()
    process.stdin.close()
    process.stdout.close()     # both ends, as when Claude Code ends (its answer may still be unread)
    ended = wait_until(lambda: not mime_running(), 10)
    results.append(("cmd.exe ended by Claude Code: mime.exe ends too", answered and running_before and ended,
                    f"answered {answered}, running before {running_before}, ended {ended}"))

    code, output, errors = start(launcher, appdata, ["--version"])
    code_bad, _, errors_bad = start(launcher, appdata, ["no-such-command"])
    results.append(("words and the exit code are passed on",
                    code == 0 and output.strip().startswith("mime ") and code_bad != 0 and "usage" in errors_bad,
                    f"--version: exit {code} {output!r}; wrong word: exit {code_bad} {errors_bad!r}"))

    def change():                                         # someone changes the file
        try:                                              # (Windows may hold it for a moment after its program has ended)
            with open(downloaded, "ab") as file:
                file.write(b"\0")
            return True
        except PermissionError:
            return False
    assert wait_until(change, 10), "the downloaded file can't be changed"
    code, output, errors = start(launcher, appdata, stdin=HANDSHAKE)
    results.append(("a changed mime.exe: deleted and not started",
                    code == 1 and output == "" and not downloaded.exists() and "NOT started" in errors,
                    f"exit {code}, output {output[:100]!r}, errors {errors!r}"))

    (release / "mime.exe").write_bytes(EXE.read_bytes() + b"\0")   # a release file that doesn't match
    code, output, errors = start(launcher, appdata, stdin=HANDSHAKE)
    results.append(("a download that doesn't match: deleted and not started",
                    code == 1 and output == "" and not any(downloaded.parent.iterdir()) and "does not match" in errors,
                    f"exit {code}, output {output[:100]!r}, left {list(downloaded.parent.iterdir())}, errors {errors!r}"))

    (release / "mime.exe").unlink()
    code, output, errors = start(launcher, appdata, stdin=HANDSHAKE)
    results.append(("a failed download: a clear message",
                    code == 1 and output == "" and "could not download" in errors and not any(downloaded.parent.iterdir()),
                    f"exit {code}, errors {errors!r}"))

    # A folder you open in Claude Code could hold programs named like the ones
    # the launcher uses. They must never run (each would leave a mark).
    bad = PLACE / "opened folder"
    bad.mkdir()
    for name in ("curl", "certutil", "mime", "mime-" + VERSION):
        for kind in (".cmd", ".bat"):
            (bad / (name + kind)).write_bytes(f"@echo ran> \"{bad / 'RAN'}\"\r\n@exit /b 0\r\n".encode())
    shutil.copy(EXE, release / "mime.exe")                # a real download again
    environment = {**os.environ, "LOCALAPPDATA": str(appdata)}
    environment.pop("MIME_CONFIG", None)
    # The worst case: cmd.exe looks in the current folder first. (Claude Code may
    # set NoDefaultCurrentDirectoryInExePath, which turns that off; don't rely on it.)
    environment = {key: value for key, value in environment.items()      # (any spelling)
                   if key.upper() != "NODEFAULTCURRENTDIRECTORYINEXEPATH"}
    process = subprocess.run(["cmd.exe", "/d", "/c", str(launcher)], input=HANDSHAKE, capture_output=True,
                             env=environment, cwd=bad, timeout=60)
    results.append(("in a folder with its own curl and certutil: Windows' own are used",
                    process.returncode == 0 and len(tools_of(process.stdout.decode()) or []) == 16
                    and not (bad / "RAN").exists(), f"exit {process.returncode}, mark {(bad / 'RAN').exists()}"))
    subprocess.run(["cmd.exe", "/d", "/c", "curl --version"], cwd=bad, env=environment, capture_output=True, timeout=30)
    results.append(("  control: called by its bare name, the folder's curl WOULD run", (bad / "RAN").exists(), ""))

    real, test = LAUNCHER.read_bytes(), launcher.read_bytes()
    differing = [(a, b) for a, b in zip(real.split(b"\r\n"), test.split(b"\r\n")) if a != b]
    results.append(("the real launcher: only version, fingerprint and address differ; Windows line endings",
                    len(real.split(b"\r\n")) == len(test.split(b"\r\n")) and all(a.startswith((b'set "VERSION=', b'set "SHA256=', b'set "URL=')) for a, _ in differing)
                    and real.count(b"\n") == real.count(b"\r\n"), str(differing)[:400]))

    shutil.rmtree(PLACE, ignore_errors=True)
    for name, ok, detail in results:
        print(f"{'OK  ' if ok else 'FAIL'} {name}" + ("" if ok else f"  - {detail}"))
    failed = sum(not ok for _, ok, _ in results)
    print(f"\n{len(results) - failed} OK, {failed} FAIL")
    return 1 if failed else 0


if __name__ == "__main__":
    sys.exit(main())
