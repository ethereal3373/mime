"""
cli.py - the `second-screen` command.

    second-screen            starts the MCP server (this is what Claude Code runs)
    second-screen check      checks the setup and says what to fix (see check.py)
"""

import sys

USAGE = """usage:
  second-screen            start the MCP server (Claude Code does this for you)
  second-screen check      check the setup: Windows, Python, config, agent screen,
                           hotkeys and the server (add --json for a program-readable answer)"""


def main():
    arguments = sys.argv[1:]
    if arguments and arguments[0] == "check":
        from .check import main as check_main
        sys.exit(check_main(arguments[1:]))
    if arguments and arguments[0] in ("-h", "--help", "help"):
        print(USAGE)
        return
    if arguments:
        sys.exit(f"unknown command: {' '.join(arguments)}\n\n{USAGE}")
    from .server import main as server_main     # imported only here: it sets up the server
    server_main()


if __name__ == "__main__":
    main()
