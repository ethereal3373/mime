"""
mime - lets an AI agent operate allowed Windows apps in the
BACKGROUND, without ever touching the user's mouse, keyboard or front window.

Modules:
  win32   - the Windows functions we use (no real-input functions on purpose)
  guard   - proves each action didn't touch the user's input or front window
  safety  - allow-list of windows + stop / allow hotkeys
  actions - list, screenshot, click, type, scroll, press keys
  office  - typing in Word and Excel (Word through one narrow Office request)
  server  - the MCP server that exposes the actions to an agent
  mcp_stdio - the small MCP (JSON over stdin/stdout) the server speaks
"""

__version__ = "0.9.0"   # also in pyproject.toml and .claude-plugin/plugin.json
