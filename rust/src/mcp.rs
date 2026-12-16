//! mcp.rs - the small part of MCP (Model Context Protocol) Mime needs
//! (like mime/mcp_stdio.py).
//!
//! How Claude Code talks to the server: one JSON message per line on stdin,
//! one answer per line on stdout ("JSON-RPC 2.0 over stdio"). The server only
//! has to understand: initialize (hello), ping, tools/list and tools/call.
//! Messages without an "id" are notifications and get no answer.
//!
//! Tool calls run on ONE worker thread, one after the other (Windows input
//! tricks need that), so the main thread can still answer pings meanwhile.
//! When the user presses Esc, Claude Code cancels its calls ("notifications/
//! cancelled"): one that still waits for its turn is then never done.

use std::io::{BufRead, Write};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex};

use serde_json::{Map, Value, json};

/// Protocol versions that start with the "initialize" handshake, oldest first.
const PROTOCOL_VERSIONS: &[&str] = &["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"];

const PARSE_ERROR: i64 = -32700;
const INVALID_REQUEST: i64 = -32600;
const METHOD_NOT_FOUND: i64 = -32601;

/// What a tool gives back.
pub enum Answer {
    /// A plain sentence, e.g. "Moved back to where it was."
    Text(String),
    /// A picture: PNG bytes (sent as base64 text, as MCP wants).
    Image(Vec<u8>),
    /// A picture and a sentence about it.
    ImageWithNote(Vec<u8>, String),
    /// Data, e.g. the list of windows (sent as JSON text AND as structured data).
    Data(Value),
}

/// A tool failed in an expected way: the message goes to the agent as it is.
pub struct ToolError(pub String);

/// The server's side of a tool call: given the tool's name and its checked
/// arguments, do it.
pub type Handler = dyn Fn(&str, &Map<String, Value>) -> Result<Answer, ToolError> + Send + Sync;

pub struct Server {
    pub name: String,
    pub version: String,
    pub instructions: String,
    /// The tools as tools/list shows them (name, description, inputSchema...).
    pub tools: Vec<Value>,
    /// For Claude Code's hook, not for Claude, so not in the list: answered at
    /// once, also while a tool is busy.
    pub quick: Box<Quick>,
}

/// Given a name and arguments: the answer (text) if it is such a question.
pub type Quick = dyn Fn(&str, &Value) -> Option<String> + Send + Sync;

/// Python's name for a JSON value's type, so error messages match the
/// Python version's word for word.
fn python_type(value: &Value) -> &'static str {
    match value {
        Value::Null => "NoneType",
        Value::Bool(_) => "bool",
        Value::Number(number) if number.is_f64() => "float",
        Value::Number(_) => "int",
        Value::String(_) => "str",
        Value::Array(_) => "list",
        Value::Object(_) => "dict",
    }
}

/// Check one argument against its (simple) JSON schema; return the value to use.
fn convert(name: &str, value: &Value, schema: &Value) -> Result<Value, ToolError> {
    let options: Vec<&Value> = match schema.get("anyOf").and_then(Value::as_array) {
        Some(list) => list.iter().collect(),
        None => vec![schema],
    };
    for option in &options {
        match option.get("type").and_then(Value::as_str) {
            Some("null") if value.is_null() => return Ok(Value::Null),
            Some("integer") => match value {
                Value::Number(number) => {
                    if let Some(whole) = number.as_i64() {
                        return Ok(json!(whole));
                    }
                    if let Some(real) = number
                        .as_f64()
                        .filter(|real| real.fract() == 0.0 && real.abs() < 9.0e15)
                    {
                        return Ok(json!(real as i64));
                    }
                }
                Value::String(text) => {
                    if let Ok(whole) = text.trim().parse::<i64>() {
                        return Ok(json!(whole));
                    }
                }
                _ => {}
            },
            Some("number") if value.is_number() => return Ok(value.clone()),
            // a list of texts (start_program's arguments)
            Some("array")
                if value
                    .as_array()
                    .is_some_and(|items| items.iter().all(Value::is_string)) =>
            {
                return Ok(value.clone());
            }
            Some("boolean") if value.is_boolean() => return Ok(value.clone()),
            Some("string") => {
                if let Value::String(text) = value {
                    if let Some(allowed) = option.get("enum").and_then(Value::as_array) {
                        if !allowed.iter().any(|choice| choice.as_str() == Some(text)) {
                            let names: Vec<&str> =
                                allowed.iter().filter_map(Value::as_str).collect();
                            return Err(ToolError(format!(
                                "'{name}' must be one of {}",
                                names.join(", ")
                            )));
                        }
                    }
                    return Ok(value.clone());
                }
            }
            _ => {}
        }
    }
    let wanted: Vec<&str> = options
        .iter()
        .map(|option| option.get("type").and_then(Value::as_str).unwrap_or("?"))
        .collect();
    Err(ToolError(format!(
        "'{name}' must be {}, not {}",
        wanted.join(" or "),
        python_type(value)
    )))
}

/// Writes one message per line to stdout. Shared by both threads, so a lock
/// keeps two answers from getting mixed up.
#[derive(Clone)]
struct Output(Arc<Mutex<std::io::Stdout>>);

impl Output {
    fn send(&self, message: Value) {
        let mut line = serde_json::to_vec(&message).unwrap_or_default();
        line.push(b'\n');
        let mut out = self
            .0
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        let _ = out.write_all(&line);
        let _ = out.flush();
    }

    fn error(&self, id: Value, code: i64, text: &str) {
        self.send(json!({"jsonrpc": "2.0", "id": id, "error": {"code": code, "message": text}}));
    }
}

/// The tool calls not finished yet, in order (the first one runs): their id, and
/// whether they were cancelled.
static CALLS: Mutex<Vec<(Value, bool)>> = Mutex::new(Vec::new());
/// Claude Code closed the connection.
static CLOSING: AtomicBool = AtomicBool::new(false);

fn unfinished_calls() -> std::sync::MutexGuard<'static, Vec<(Value, bool)>> {
    CALLS.lock().unwrap_or_else(|p| p.into_inner())
}

/// Nobody waits for the running call's answer any more. Calls that take long ask this.
pub fn call_is_over() -> bool {
    CLOSING.load(Ordering::SeqCst) || first_is_cancelled()
}

fn first_is_cancelled() -> bool {
    unfinished_calls()
        .first()
        .is_some_and(|(_, cancelled)| *cancelled)
}

impl Server {
    /// Answer messages until stdin closes; then wait for the calls still running.
    /// `on_start` runs first, on the worker thread, before any call.
    pub fn run(self, on_start: Box<dyn FnOnce() + Send>, handler: Box<Handler>) {
        let output = Output(Arc::new(Mutex::new(std::io::stdout())));
        let (calls, waiting) = mpsc::channel::<(Value, Value)>();
        let tools = self.tools.clone();
        let worker_output = output.clone();
        let worker = std::thread::Builder::new()
            .name("win32".into())
            .spawn(move || {
                on_start();
                for (id, params) in waiting {
                    // (a cancelled call gets no answer: MCP wants it so)
                    let result = (!first_is_cancelled()).then(|| call(&tools, &*handler, &params));
                    let cancelled = unfinished_calls().remove(0).1;
                    if let (Some(result), false) = (result, cancelled) {
                        worker_output.send(json!({"jsonrpc": "2.0", "id": id, "result": result}));
                    }
                }
            })
            .expect("can't start the worker thread");

        let stdin = std::io::stdin().lock();
        for line in stdin.split(b'\n') {
            let Ok(line) = line else { break };
            if line.iter().all(u8::is_ascii_whitespace) {
                continue;
            }
            match serde_json::from_slice::<Value>(&line) {
                Err(_) => output.error(Value::Null, PARSE_ERROR, "Parse error"),
                Ok(Value::Array(batch)) => batch
                    .into_iter()
                    .for_each(|item| self.handle(item, &output, &calls)),
                Ok(item) => self.handle(item, &output, &calls),
            }
        }
        CLOSING.store(true, Ordering::SeqCst); // a long wait ends now
        drop(calls); // no more calls: the worker ends after the last one
        let _ = worker.join();
    }

    fn handle(&self, message: Value, output: &Output, calls: &mpsc::Sender<(Value, Value)>) {
        let Some(object) = message.as_object() else {
            output.error(Value::Null, INVALID_REQUEST, "Invalid request");
            return;
        };
        let Some(method) = object.get("method").and_then(Value::as_str) else {
            if !(object.contains_key("result") || object.contains_key("error")) {
                output.error(
                    object.get("id").cloned().unwrap_or(Value::Null),
                    INVALID_REQUEST,
                    "Invalid request",
                );
            } // else: an answer to us, but we never ask anything
            return;
        };
        let Some(id) = object.get("id").cloned() else {
            if method == "notifications/cancelled" {
                let wanted = &object.get("params").unwrap_or(&Value::Null)["requestId"];
                unfinished_calls()
                    .iter_mut()
                    .filter(|(id, _)| id == wanted)
                    .for_each(|(_, cancelled)| *cancelled = true);
            }
            return; // a notification: nothing to answer
        };
        let params = object
            .get("params")
            .filter(|params| params.is_object())
            .cloned()
            .unwrap_or(json!({}));
        match method {
            "initialize" => {
                let asked = params
                    .get("protocolVersion")
                    .and_then(Value::as_str)
                    .unwrap_or("");
                let version = if PROTOCOL_VERSIONS.contains(&asked) {
                    asked
                } else {
                    PROTOCOL_VERSIONS[PROTOCOL_VERSIONS.len() - 1]
                };
                output.send(json!({"jsonrpc": "2.0", "id": id, "result": {
                    "protocolVersion": version,
                    "capabilities": {"tools": {"listChanged": false}},
                    "serverInfo": {"name": self.name, "version": self.version},
                    "instructions": self.instructions}}));
            }
            "ping" => output.send(json!({"jsonrpc": "2.0", "id": id, "result": {}})),
            "tools/list" => {
                output.send(json!({"jsonrpc": "2.0", "id": id, "result": {"tools": self.tools}}))
            }
            "tools/call" => {
                let name = params
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                let quick = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                    (self.quick)(name, &params["arguments"])
                }));
                match quick.unwrap_or_else(|_| Some("{}".into())) {
                    Some(text) => output.send(json!({"jsonrpc": "2.0", "id": id, "result": {"content": [{"type": "text", "text": text}]}})),
                    None => {
                        unfinished_calls().push((id.clone(), false));
                        let _ = calls.send((id, params));
                    }
                }
            }
            other => output.error(id, METHOD_NOT_FOUND, &format!("Method not found: {other}")),
        }
    }
}

/// Run one tool call (on the worker thread) and turn its answer into MCP's form.
fn call(tools: &[Value], handler: &Handler, params: &Value) -> Value {
    let name = params
        .get("name")
        .and_then(Value::as_str)
        .unwrap_or("None")
        .to_string();
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(
        || -> Result<Answer, ToolError> {
            let tool = tools
                .iter()
                .find(|tool| tool["name"] == name.as_str())
                .ok_or_else(|| ToolError(format!("Unknown tool: {name}")))?;
            let empty = json!({});
            let arguments = match params.get("arguments") {
                None | Some(Value::Null) => &empty,
                Some(value) => value,
            };
            let arguments = arguments
                .as_object()
                .ok_or_else(|| ToolError("The arguments must be an object.".into()))?;
            let schema = &tool["inputSchema"];
            let required: Vec<&str> = schema["required"]
                .as_array()
                .map(|list| list.iter().filter_map(Value::as_str).collect())
                .unwrap_or_default();
            let missing: Vec<&str> = required
                .iter()
                .copied()
                .filter(|key| !arguments.contains_key(*key))
                .collect();
            if !missing.is_empty() {
                return Err(ToolError(format!(
                    "Missing argument(s) for {name}: {}",
                    missing.join(", ")
                )));
            }
            let mut values = Map::new();
            if let Some(properties) = schema["properties"].as_object() {
                for (key, property) in properties {
                    if let Some(value) = arguments.get(key) {
                        values.insert(key.clone(), convert(key, value, property)?);
                    }
                }
            }
            handler(&name, &values)
        },
    ));
    match outcome {
        Ok(Ok(Answer::Image(png))) => {
            json!({"content": [{"type": "image", "data": base64(&png), "mimeType": "image/png"}]})
        }
        Ok(Ok(Answer::ImageWithNote(png, note))) => json!({"content": [
            {"type": "image", "data": base64(&png), "mimeType": "image/png"}, {"type": "text", "text": note}]}),
        Ok(Ok(Answer::Text(text))) => {
            json!({"content": [{"type": "text", "text": text}], "structuredContent": {"result": text}})
        }
        Ok(Ok(Answer::Data(data))) => json!({
            "content": [{"type": "text", "text": serde_json::to_string_pretty(&data).unwrap_or_default()}],
            "structuredContent": data}),
        Ok(Err(ToolError(text))) => {
            json!({"content": [{"type": "text", "text": text}], "isError": true})
        }
        Err(panic) => {
            // A bug: say so, keep serving.
            let reason = panic
                .downcast_ref::<&str>()
                .map(|s| s.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unexpected error".into());
            eprintln!("mime: {name} failed: {reason}");
            json!({"content": [{"type": "text", "text": format!("Error executing tool {name}: {reason}")}], "isError": true})
        }
    }
}

/// Bytes -> base64 text (standard alphabet, with "=" padding), as Python's
/// base64.b64encode makes it.
fn base64(bytes: &[u8]) -> String {
    const LETTERS: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for group in bytes.chunks(3) {
        let n = (group[0] as u32) << 16
            | (*group.get(1).unwrap_or(&0) as u32) << 8
            | *group.get(2).unwrap_or(&0) as u32;
        for i in 0..4 {
            text.push(if i <= group.len() {
                LETTERS[(n >> (18 - 6 * i) & 63) as usize] as char
            } else {
                '='
            });
        }
    }
    text
}

#[cfg(test)]
mod tests {
    #[test]
    fn base64_like_python() {
        assert_eq!(super::base64(b""), "");
        assert_eq!(super::base64(b"M"), "TQ==");
        assert_eq!(super::base64(b"Ma"), "TWE=");
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(&[0xFB, 0xFF]), "+/8=");
    }
}
