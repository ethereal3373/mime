"""
test_docs.py - the documents fit together, and fit the program.

  - every link from one file of the project to another leads somewhere;
  - the version is the same everywhere;
  - the README and the skills name exactly the tools that Mime has.

Run:  .venv\\Scripts\\python.exe -m tests.test_docs
"""

import json
import re
import subprocess
import sys

from tests.support.checks import Checks
from tests.support.server import ROOT


def anchor(heading):
    """The name GitHub gives a heading, for links like INSTALL.md#uninstall."""
    return re.sub(r"[^\w\- ]", "", heading.strip().lower()).replace(" ", "-")


def main():
    check = Checks()
    files = [ROOT / name for name in subprocess.run(["git", "ls-files", "*.md"], cwd=ROOT, capture_output=True, text=True).stdout.split("\n") if name]
    broken = []
    for file in files:
        text = re.sub(r"```.*?```", "", file.read_text(encoding="utf-8"), flags=re.S)
        for link in re.findall(r"\]\(([^)\s]+)\)", text) + re.findall(r'(?:href|src)="([^"]+)"', text):
            if re.match(r"[a-z]+:", link):
                continue                                         # (another website)
            path, _, place = link.partition("#")
            target = (file.parent / path) if path else file
            names = [anchor(line.lstrip("#")) for line in target.read_text(encoding="utf-8").split("\n") if line.startswith("#")] if place and target.is_file() else []
            if not target.exists() or place and place not in names:
                broken.append(f"{file.relative_to(ROOT)}: {link}")
    check(f"every link in {len(files)} documents leads somewhere", not broken, broken)

    versions = {name: re.search(pattern, (ROOT / name).read_text(encoding="utf-8"))[1] for name, pattern in {
        "rust/Cargo.toml": r'(?m)^version = "([^"]+)"', ".claude-plugin/plugin.json": r'"version": "([^"]+)"',
        ".claude-plugin/marketplace.json": r'"ref": "v([^"]+)"', "bin/mime.cmd": r'set "VERSION=([^"]+)"', "INSTALL.md": r"\$mimeVersion = '([^']+)'"}.items()}
    check("the version is the same everywhere", len(set(versions.values())) == 1, versions)

    tools = {tool["name"] for tool in json.loads((ROOT / "rust/src/tools.json").read_text(encoding="utf-8"))}
    readme = (ROOT / "README.md").read_text(encoding="utf-8")
    named = set(re.findall(r"`([a-z_]+)`", readme[readme.index("## How it works"):])) & {name for name in re.findall(r"`([a-z]+(?:_[a-z]+)+|click|scroll|drag)`", readme)}
    check("the README names every tool", tools <= named and f"with {len(tools)} tools" in readme, tools - named)
    skills = " ".join(path.read_text(encoding="utf-8") for path in (ROOT / "skills").glob("*/SKILL.md"))
    check("the skills explain every tool", all(tool in skills for tool in tools), [tool for tool in tools if tool not in skills])
    return check.finish()


if __name__ == "__main__":
    sys.exit(main())
