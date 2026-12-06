"""
make_mcp_json.py - writes .mcp.json, the file that tells Claude Code how to
start the Second Screen server when you open Claude Code in this folder.

It contains absolute paths of THIS computer (your user name), so it is not
put on GitHub (.gitignore); everyone generates their own:

    .venv\\Scripts\\python.exe tools\\make_mcp_json.py

Claude Code asks you once to approve the server the next time you open a
session in this folder.
"""

import json
from pathlib import Path

ROOT = Path(__file__).resolve().parent.parent


def main():
    python = ROOT / ".venv" / "Scripts" / "python.exe"
    if not python.exists():
        raise SystemExit("No .venv found. Create it first (see README).")
    config = {
        "mcpServers": {
            "second-screen": {
                "type": "stdio",
                "command": str(python),
                # -P: never load code from the folder Claude Code was opened in
                "args": ["-P", "-m", "second_screen.server"],
                "env": {"PYTHONPATH": str(ROOT)},
            }
        }
    }
    target = ROOT / ".mcp.json"
    target.write_text(json.dumps(config, indent=2) + "\n", encoding="utf-8")
    print(f"wrote {target}")


if __name__ == "__main__":
    main()
