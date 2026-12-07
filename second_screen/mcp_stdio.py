"""
mcp_stdio.py - the small part of MCP (Model Context Protocol) that Second
Screen needs, using only Python's standard library.

How Claude Code talks to the server: one JSON message per line on stdin, one
answer per line on stdout ("JSON-RPC 2.0 over stdio"). The server only has to
understand five requests:

  initialize   - hello: agree on a protocol version, say who we are
  ping         - "are you there?"
  tools/list   - which tools exist, and what arguments they take
  tools/call   - run one tool
  (notifications such as notifications/initialized need no answer)

Why not the official MCP library? It also brings a web server, an HTTP
client, encryption and telemetry: over 600 Python modules, about 1 second of
start-up and most of the server's memory, for features Second Screen never
uses (it has no network at all). This file replaces it. The tests still talk
to the server with the official MCP client, so the two stay compatible.
"""

import base64
import concurrent.futures
import json
import sys
import threading

# Protocol versions that start with the "initialize" handshake, oldest first.
PROTOCOL_VERSIONS = ("2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25")

PARSE_ERROR, INVALID_REQUEST, METHOD_NOT_FOUND, INVALID_PARAMS = -32700, -32600, -32601, -32602


class ToolError(Exception):
    """A tool failed in an expected way: the message goes to the agent as is."""


class Image:
    """A tool result that is a picture (PNG bytes)."""

    def __init__(self, png):
        self.png = png


class _Tool:
    def __init__(self, name, description, properties, required, handler, returns_text):
        self.name, self.handler = name, handler
        self.properties, self.required = properties, required
        self.listing = {"name": name, "description": description,
                        "inputSchema": {"type": "object", "properties": properties, "required": required}}
        if returns_text:       # plain-text tools also describe their {"result": ...} answer
            self.listing["outputSchema"] = {"type": "object", "properties": {"result": {"type": "string"}},
                                            "required": ["result"]}


def _convert(name, value, schema):
    """Check one argument against its (simple) JSON schema; return the Python value."""
    options = schema.get("anyOf", [schema])
    for option in options:
        kind = option.get("type")
        if kind == "null" and value is None:
            return None
        if kind == "integer":
            if isinstance(value, bool):
                continue
            if isinstance(value, int):
                return value
            if isinstance(value, float) and value.is_integer():
                return int(value)
            if isinstance(value, str) and value.strip().lstrip("+-").isdigit():
                return int(value)
        if kind == "boolean" and isinstance(value, bool):
            return value
        if kind == "string" and isinstance(value, str):
            if "enum" in option and value not in option["enum"]:
                raise ToolError(f"'{name}' must be one of {', '.join(option['enum'])}")
            return value
    wanted = " or ".join(o.get("type", "?") for o in options)
    raise ToolError(f"'{name}' must be {wanted}, not {type(value).__name__}")


class StdioServer:
    def __init__(self, name, version, instructions, worker_threads=4):
        self.name, self.version, self.instructions = name, version, instructions
        self.tools = {}
        self._out = None
        self._out_lock = threading.Lock()
        self._calls = concurrent.futures.ThreadPoolExecutor(max_workers=worker_threads,
                                                            thread_name_prefix="mcp-call")

    # --- describing tools ---------------------------------------------------------------
    def tool(self, properties=None, required=(), returns_text=True):
        """Decorator: the function's name and docstring become the tool's name and description."""
        def register(function):
            description = " ".join((function.__doc__ or "").split())
            self.tools[function.__name__] = _Tool(function.__name__, description, properties or {},
                                                  list(required), function, returns_text)
            return function
        return register

    # --- the conversation -------------------------------------------------------------------
    def run(self):
        """Answer messages until stdin closes. Anything printed by mistake goes to stderr,
        so it can never break the conversation on stdout."""
        self._out = sys.stdout.buffer
        sys.stdout = sys.stderr
        try:
            for raw in sys.stdin.buffer:
                if raw.strip():
                    self._receive(raw)
        finally:
            self._calls.shutdown(wait=True, cancel_futures=True)

    def _send(self, message):
        data = json.dumps(message, ensure_ascii=False, separators=(",", ":")).encode("utf-8") + b"\n"
        with self._out_lock:
            self._out.write(data)
            self._out.flush()

    def _error(self, message_id, code, text):
        self._send({"jsonrpc": "2.0", "id": message_id, "error": {"code": code, "message": text}})

    def _receive(self, raw):
        try:
            message = json.loads(raw)
        except ValueError:
            self._error(None, PARSE_ERROR, "Parse error")
            return
        for item in message if isinstance(message, list) else [message]:
            self._handle(item)

    def _handle(self, message):
        if not isinstance(message, dict) or not isinstance(message.get("method"), str):
            if isinstance(message, dict) and ("result" in message or "error" in message):
                return                                   # an answer to us: we never ask anything
            self._error(message.get("id") if isinstance(message, dict) else None,
                        INVALID_REQUEST, "Invalid request")
            return
        method, params = message["method"], message.get("params") or {}
        if "id" not in message:
            return                                       # a notification: nothing to answer
        message_id = message["id"]
        if method == "initialize":
            asked = params.get("protocolVersion")
            self._send({"jsonrpc": "2.0", "id": message_id, "result": {
                "protocolVersion": asked if asked in PROTOCOL_VERSIONS else PROTOCOL_VERSIONS[-1],
                "capabilities": {"tools": {"listChanged": False}},
                "serverInfo": {"name": self.name, "version": self.version},
                "instructions": self.instructions}})
        elif method == "ping":
            self._send({"jsonrpc": "2.0", "id": message_id, "result": {}})
        elif method == "tools/list":
            self._send({"jsonrpc": "2.0", "id": message_id,
                        "result": {"tools": [tool.listing for tool in self.tools.values()]}})
        elif method == "tools/call":
            # Tools can take a while: run them apart, so pings still get answered.
            self._calls.submit(self._call, message_id, params)
        else:
            self._error(message_id, METHOD_NOT_FOUND, f"Method not found: {method}")

    def _call(self, message_id, params):
        name = params.get("name")
        tool = self.tools.get(name)
        try:
            if tool is None:
                raise ToolError(f"Unknown tool: {name}")
            arguments = params.get("arguments") or {}
            if not isinstance(arguments, dict):
                raise ToolError("The arguments must be an object.")
            missing = [key for key in tool.required if key not in arguments]
            if missing:
                raise ToolError(f"Missing argument(s) for {name}: {', '.join(missing)}")
            values = {key: _convert(key, arguments[key], schema)
                      for key, schema in tool.properties.items() if key in arguments}
            result = self._as_content(tool.handler(**values))
        except ToolError as error:
            result = {"content": [{"type": "text", "text": str(error)}], "isError": True}
        except Exception as error:                       # a bug: say so, keep serving
            print(f"second-screen: {name} failed: {type(error).__name__}: {error}", file=sys.stderr)
            result = {"content": [{"type": "text", "text": f"Error executing tool {name}: {error}"}],
                      "isError": True}
        self._send({"jsonrpc": "2.0", "id": message_id, "result": result})

    @staticmethod
    def _as_content(value):
        if isinstance(value, Image):
            return {"content": [{"type": "image", "data": base64.b64encode(value.png).decode("ascii"),
                                 "mimeType": "image/png"}]}
        if isinstance(value, dict):
            return {"content": [{"type": "text", "text": json.dumps(value, indent=2, ensure_ascii=False)}],
                    "structuredContent": value}
        return {"content": [{"type": "text", "text": str(value)}], "structuredContent": {"result": str(value)}}
