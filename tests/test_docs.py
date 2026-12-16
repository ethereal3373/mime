"""
test_docs.py - the documents fit together, and fit the program. And the tests that need a
real screen, which GitHub can't run, at least use only names that exist.

  - every link from one file of the project to another leads somewhere;
  - the version is the same everywhere;
  - the README and the skills name exactly the tools that Mime has.

Run:  .venv\\Scripts\\python.exe -m tests.test_docs
"""

import ast
import importlib
import json
import re
import subprocess
import sys
import types

from tests.support.checks import Checks
from tests.support.server import ROOT


def anchor(heading):
    """The name GitHub gives a heading, for links like INSTALL.md#uninstall."""
    return re.sub(r"[^\w\- ]", "", heading.strip().lower()).replace(" ", "-")


def missing_names():
    """What the tests and tools ask of our own modules, but isn't there."""
    missing = []
    for file in [*(ROOT / "tests").glob("*.py"), *(ROOT / "tests/support").glob("*.py"), *(ROOT / "tools").glob("*.py")]:
        tree, modules = ast.parse(file.read_text(encoding="utf-8")), {}
        for node in ast.walk(tree):
            if isinstance(node, ast.ImportFrom) and (node.module or "").split(".")[0] == "tests":
                home = importlib.import_module(node.module)
                for name in node.names:
                    try:
                        found = getattr(home, name.name, None) or importlib.import_module(f"{node.module}.{name.name}")
                    except ImportError:
                        missing.append(f"{file.name}: {node.module}.{name.name}")
                        continue
                    if isinstance(found, types.ModuleType):
                        modules[name.asname or name.name] = found
        for node in ast.walk(tree):
            if isinstance(node, ast.Attribute) and isinstance(node.value, ast.Name) and node.value.id in modules \
                    and not hasattr(modules[node.value.id], node.attr):
                missing.append(f"{file.name}:{node.lineno}: {node.value.id}.{node.attr}")
    return missing


def main():
    check = Checks()
    missing = missing_names()
    check("the tests and tools use only names that exist", not missing, missing)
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
