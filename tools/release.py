"""release.py - prepare a release of Mime: build mime.exe and write its
version and fingerprint everywhere they must match.

    python tools/release.py 1.0.0

What it does (only on this PC; it publishes nothing):
  1. writes the version into rust/Cargo.toml, the plugin (plugin.json) and
     the marketplace (marketplace.json, which points at the tag vX.Y.Z)
  2. builds mime.exe (cargo build --release) and checks it says that version
  3. computes mime.exe's SHA-256 fingerprint and writes version and
     fingerprint into bin/mime.cmd (the plugin's launcher, which refuses any
     other file) and INSTALL.md (which checks the same before the setup check)
  4. prints the commands that publish it: commit, tag, push, and the GitHub
     release with THIS mime.exe attached

Attach exactly the file it built: any other build has a different
fingerprint, and every launcher would refuse it.
"""

import hashlib
import re
import subprocess
import sys
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent
EXE = ROOT / "rust" / "target" / "release" / "mime.exe"
CARGO = Path.home() / ".cargo" / "bin" / "cargo.exe"


def replace(path, pattern, new, count=1):
    """Replace `pattern` (a regex) in a file; it must be found exactly `count` times."""
    file = ROOT / path
    text = file.read_text(encoding="utf-8")
    changed, found = re.subn(pattern, new, text)
    if found != count:
        sys.exit(f"release: expected {count} match(es) of {pattern!r} in {path}, found {found}")
    # keep the file's own line endings (bin/mime.cmd must stay CRLF)
    file.write_bytes(changed.encode("utf-8").replace(b"\r\n", b"\n").replace(b"\n", b"\r\n")
                     if b"\r\n" in file.read_bytes() else changed.encode("utf-8"))


def main():
    if len(sys.argv) != 2 or not re.fullmatch(r"\d+\.\d+\.\d+", sys.argv[1]):
        sys.exit("usage: python tools/release.py X.Y.Z")
    version = sys.argv[1]

    replace("rust/Cargo.toml", r'(?m)^version = "[^"]+"', f'version = "{version}"')
    replace(".claude-plugin/plugin.json", r'"version": "[^"]+"', f'"version": "{version}"')
    replace(".claude-plugin/marketplace.json", r'"ref": "v[^"]+"', f'"ref": "v{version}"')

    subprocess.run([str(CARGO), "build", "--release"], cwd=ROOT / "rust", check=True)
    said = subprocess.run([str(EXE), "--version"], capture_output=True, text=True, check=True).stdout.strip()
    if said != f"mime {version} (Rust)":   # (a build for the tests says more)
        sys.exit(f"release: mime.exe says {said!r}, expected version {version}")

    fingerprint = hashlib.sha256(EXE.read_bytes()).hexdigest()
    replace("bin/mime.cmd", r'set "VERSION=[^"]+"', f'set "VERSION={version}"')
    replace("bin/mime.cmd", r'set "SHA256=[0-9a-f]+"', f'set "SHA256={fingerprint}"')
    replace("INSTALL.md", r"\$mimeVersion = '[^']+'", f"$mimeVersion = '{version}'")
    replace("INSTALL.md", r"\$mimeSha256 = '[0-9a-f]+'", f"$mimeSha256 = '{fingerprint}'")
    found = len(re.findall(r"\\mime\\bin\\mime-[\w.-]+\.exe", (ROOT / "INSTALL.md").read_text(encoding="utf-8")))
    replace("INSTALL.md", r"\\mime\\bin\\mime-[\w.-]+\.exe", rf"\\mime\\bin\\mime-{version}.exe", found)

    print(f"""
mime.exe {version}: {EXE.stat().st_size // 1024} KB, SHA-256 {fingerprint}
Written into rust/Cargo.toml, plugin.json, marketplace.json, bin/mime.cmd, INSTALL.md.

To publish (check the changes first, and update docs/STEP_LOG.md):
  git commit -am "Release v{version}"
  git tag v{version}
  git push --follow-tags
  gh release create v{version} "{EXE}" --title "Mime {version}" --notes "..."
""")


if __name__ == "__main__":
    main()
