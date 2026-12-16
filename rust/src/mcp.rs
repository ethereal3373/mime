//! mcp.rs - the small part of MCP (Model Context Protocol) Mime needs.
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

/// What a JSON value is, for an error message.
fn kind_of(value: &Value) -> &'static str {
    match value {
        Value::Null => "null",
        Value::Bool(_) => "true or false",
        Value::Number(number) if number.is_f64() => "a fraction",
        Value::Number(_) => "a number",
        Value::String(_) => "a text",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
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
                    if let Some(allowed) = option.get("enum").and_then(Value::as_array)
                        && !allowed.iter().any(|choice| choice.as_str() == Some(text))
                    {
                        let names: Vec<&str> = allowed.iter().filter_map(Value::as_str).collect();
                        return Err(ToolError(format!(
                            "'{name}' must be one of {}",
                            names.join(", ")
                        )));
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
        kind_of(value)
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

    fn answer(&self, id: Value, result: Value) {
        self.send(json!({"jsonrpc": "2.0", "id": id, "result": result}));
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
        let invalid = |id: Value| output.error(id, INVALID_REQUEST, "Invalid request");
        let Some(message) = message.as_object() else {
            return invalid(Value::Null);
        };
        let id = message.get("id").cloned();
        let Some(method) = message.get("method").and_then(Value::as_str) else {
            // (an answer to us needs none, though we never ask anything)
            if !message.contains_key("result") && !message.contains_key("error") {
                invalid(id.unwrap_or(Value::Null));
            }
            return;
        };
        let params = message.get("params").filter(|params| params.is_object());
        let params = params.cloned().unwrap_or(json!({}));
        let Some(id) = id else {
            if method == "notifications/cancelled" {
                cancel(&params["requestId"]);
            }
            return; // a notification: nothing to answer
        };
        match method {
            "initialize" => output.answer(id, self.hello(&params)),
            "ping" => output.answer(id, json!({})),
            "tools/list" => output.answer(id, json!({"tools": self.tools})),
            "tools/call" => match self.quick_answer(&params) {
                Some(text) => {
                    output.answer(id, json!({"content": [{"type": "text", "text": text}]}));
                }
                None => {
                    unfinished_calls().push((id.clone(), false));
                    let _ = calls.send((id, params));
                }
            },
            other => output.error(id, METHOD_NOT_FOUND, &format!("Method not found: {other}")),
        }
    }

    fn hello(&self, params: &Value) -> Value {
        let asked = params["protocolVersion"].as_str().unwrap_or_default();
        let newest = PROTOCOL_VERSIONS[PROTOCOL_VERSIONS.len() - 1];
        let known = PROTOCOL_VERSIONS.contains(&asked);
        json!({
            "protocolVersion": if known { asked } else { newest },
            "capabilities": {"tools": {"listChanged": false}},
            "serverInfo": {"name": self.name, "version": self.version},
            "instructions": self.instructions,
        })
    }

    /// The answer, if this is a question of Claude Code's hook. (If that fails, the hook
    /// must not stand in the way: "{}" means "go on".)
    fn quick_answer(&self, params: &Value) -> Option<String> {
        let name = params["name"].as_str().unwrap_or_default();
        let ask = || (self.quick)(name, &params["arguments"]);
        std::panic::catch_unwind(std::panic::AssertUnwindSafe(ask))
            .unwrap_or_else(|_| Some("{}".into()))
    }
}

/// The user pressed Esc: the call with this id shouldn't be done any more.
fn cancel(id: &Value) {
    for (call, cancelled) in unfinished_calls().iter_mut() {
        *cancelled |= call == id;
    }
}

/// Run one tool call (on the worker thread) and turn its answer into MCP's form.
fn call(tools: &[Value], handler: &Handler, params: &Value) -> Value {
    let name = params["name"].as_str().unwrap_or("None");
    let run = || {
        let tool = tools.iter().find(|tool| tool["name"] == name);
        let tool = tool.ok_or_else(|| ToolError(format!("Unknown tool: {name}")))?;
        handler(
            name,
            &checked(name, &tool["inputSchema"], &params["arguments"])?,
        )
    };
    let outcome = std::panic::catch_unwind(std::panic::AssertUnwindSafe(run));
    outcome.map_or_else(
        |panic| {
            // A bug: say so, keep serving.
            let reason = panic
                .downcast_ref::<&str>()
                .map(|text| text.to_string())
                .or_else(|| panic.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "unexpected error".into());
            eprintln!("mime: {name} failed: {reason}");
            in_mcps_form(Err(ToolError(format!(
                "Error executing tool {name}: {reason}"
            ))))
        },
        in_mcps_form,
    )
}

/// The arguments the tool knows, each of the right kind.
pub fn checked(
    name: &str,
    schema: &Value,
    arguments: &Value,
) -> Result<Map<String, Value>, ToolError> {
    let nothing = Map::new();
    let arguments = match arguments {
        Value::Null => &nothing,
        Value::Object(arguments) => arguments,
        _ => return Err(ToolError("The arguments must be an object.".into())),
    };
    let required = schema["required"].as_array().map_or(&[][..], Vec::as_slice);
    let missing: Vec<&str> = required
        .iter()
        .filter_map(Value::as_str)
        .filter(|key| !arguments.contains_key(*key))
        .collect();
    if !missing.is_empty() {
        let missing = missing.join(", ");
        return Err(ToolError(format!(
            "Missing argument(s) for {name}: {missing}"
        )));
    }
    let known = schema["properties"].as_object().unwrap_or(&nothing);
    let mut values = Map::new();
    for (key, property) in known {
        if let Some(value) = arguments.get(key) {
            values.insert(key.clone(), convert(key, value, property)?);
        }
    }
    Ok(values)
}

fn in_mcps_form(answer: Result<Answer, ToolError>) -> Value {
    let picture =
        |png: &[u8]| json!({"type": "image", "data": base64(png), "mimeType": "image/png"});
    let words = |text: &str| json!({"type": "text", "text": text});
    match answer {
        Ok(Answer::Image(png)) => json!({"content": [picture(&png)]}),
        Ok(Answer::ImageWithNote(png, note)) => json!({"content": [picture(&png), words(&note)]}),
        Ok(Answer::Text(text)) => {
            json!({"content": [words(&text)], "structuredContent": {"result": text}})
        }
        Ok(Answer::Data(data)) => {
            let text = serde_json::to_string_pretty(&data).unwrap_or_default();
            json!({"content": [words(&text)], "structuredContent": data})
        }
        Err(ToolError(text)) => json!({"content": [words(&text)], "isError": true}),
    }
}

/// Bytes -> base64 text (the standard alphabet, with "=" at the end).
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
    fn base64_of_every_length() {
        assert_eq!(super::base64(b""), "");
        assert_eq!(super::base64(b"M"), "TQ==");
        assert_eq!(super::base64(b"Ma"), "TWE=");
        assert_eq!(super::base64(b"Man"), "TWFu");
        assert_eq!(super::base64(&[0xFB, 0xFF]), "+/8=");
    }
}
