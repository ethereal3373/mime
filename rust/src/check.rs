//! check.rs - the setup check: is everything in place for Mime? (like
//! mime/check.py)
//!
//!     mime check            plain-language report
//!     mime check --json     the same, for programs (e.g. the install guide)
//!
//! It looks at, in this order:
//! ```text
//!   1. Windows       Windows 10 or 11, 64-bit, not as administrator
//!   2. Program       this mime.exe (the Python version checks Python here;
//!                    the Rust version needs no Python)
//!   3. Config        %LOCALAPPDATA%\mime\config.json readable, and how many
//!                    windows are allowed
//!   4. Agent screen  the virtual screen, if there is one (it is optional)
//!   5. Hotkeys       Ctrl+Alt+F12 / F11 / F10 are free (or held by a running
//!                    Mime, which is fine)
//!   6. Server        the MCP server starts and offers its 16 tools
//! ```
//!
//! It only reads and asks; it changes nothing (apart from creating an empty
//! config.json the very first time, like the server does).
//! Exit code: 0 = ready, 1 = something must be fixed first.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::core::w;

use crate::hotkeys;
use crate::monitors::{agent_monitor, named_monitor};
use crate::paths;
use crate::projects::Projects;
use crate::safety::{self, Safety};
use crate::shortcuts::{For, Shortcuts};

const TOOLS: [&str; 16] = [
    "list_windows",
    "screenshot_window",
    "click",
    "type_text",
    "scroll",
    "press_keys",
    "move_to_agent_screen",
    "move_back",
    "start_program",
    "list_programs",
    "stop_program",
    "hold_keys",
    "move_mouse",
    "drag",
    "wait_for_change",
    "record_window",
];

/// (status, what was found, what to do). status: OK, NOTE, FAIL.
type Outcome = (&'static str, String, String);

fn ok(found: impl Into<String>) -> Outcome {
    ("OK", found.into(), String::new())
}

/// True while any Mime server runs (the "Local\MimeServer" lock exists).
pub fn server_running() -> bool {
    match unsafe { OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\MimeServer")) } {
        Ok(handle) => {
            let _ = unsafe { CloseHandle(handle) };
            true
        }
        Err(_) => false,
    }
}

fn check_windows() -> Outcome {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    let _ = unsafe { RtlGetVersion(&mut info) }; // the real version (not the one Windows pretends)
    let build = info.dwBuildNumber;
    let name = if build >= 22000 {
        "Windows 11"
    } else {
        "Windows 10"
    };
    // like Python's platform.machine()
    let bits = std::env::var("PROCESSOR_ARCHITEW6432")
        .ok()
        .filter(|value| !value.is_empty())
        .or_else(|| std::env::var("PROCESSOR_ARCHITECTURE").ok())
        .unwrap_or_default();
    if !["AMD64", "ARM64"].contains(&bits.to_uppercase().as_str()) {
        return (
            "FAIL",
            format!("{name} (build {build}), {bits}"),
            "A 64-bit Windows is needed.".into(),
        );
    }
    if safety::running_as_admin() {
        return (
            "FAIL",
            format!("{name} (build {build}), {bits}, running as administrator"),
            "Start Claude Code (and this check) normally, not with 'Run as administrator'. Mime refuses to work as administrator."
                .into(),
        );
    }
    if build < 19041 {
        return (
            "NOTE",
            format!("{name} (build {build}), {bits}"),
            "Older than Windows 10 2004: not tested.".into(),
        );
    }
    ok(format!("{name} (build {build}), {bits}"))
}

fn check_program() -> Outcome {
    ok(format!(
        "mime.exe {} (Rust version, needs no Python)",
        env!("CARGO_PKG_VERSION")
    ))
}

/// Python's str() of a JSON value (how the Python version shows odd values).
fn python_str(value: &Value) -> String {
    match value {
        Value::String(text) => text.clone(),
        Value::Bool(true) => "True".into(),
        Value::Bool(false) => "False".into(),
        Value::Null => "None".into(),
        other => other.to_string(),
    }
}

fn check_config() -> Outcome {
    let read = paths::config_path()
        .map_err(|error| error.to_string())
        .and_then(|path| {
            std::fs::read_to_string(&path)
                .map(|text| (path, text))
                .map_err(|error| error.to_string())
        })
        .and_then(|(path, text)| {
            serde_json::from_str::<Value>(&text)
                .map(|data| (path, data))
                .map_err(|e| e.to_string())
        });
    let (path, data) = match read {
        Ok(found) => found,
        Err(error) => {
            return (
                "FAIL",
                format!("config.json can't be read: {error}"),
                "Fix the file, or delete it to get a new empty one.".into(),
            );
        }
    };
    let shown = paths::real_place(&path);
    let (Some(config), empty) = (data.as_object(), Vec::new()) else {
        return (
            "FAIL",
            format!("{shown}: this is not a settings file (it must be {{...}})"),
            "Fix the file, or delete it to get a new empty one.".into(),
        );
    };
    let rules = config
        .get("allow")
        .and_then(Value::as_array)
        .unwrap_or(&empty);
    let preview = config
        .get("preview")
        .map(python_str)
        .unwrap_or_else(|| "when_used".into());
    if !["when_used", "at_start", "hotkey_only"].contains(&preview.as_str()) {
        return (
            "FAIL",
            format!("{shown}: preview is '{preview}'"),
            "Use when_used, at_start or hotkey_only.".into(),
        );
    }
    let names: Vec<String> = rules
        .iter()
        .map(|rule| {
            rule.get("program")
                .map(python_str)
                .unwrap_or_default()
                .trim()
                .to_string()
        })
        .filter(|name| !name.is_empty())
        .map(|name| {
            if name.contains('\\') || name.contains('/') {
                let full = safety::normal_path(&name);
                full.rsplit(['\\', '/'])
                    .next()
                    .unwrap_or_default()
                    .to_string()
            } else {
                name.to_lowercase()
            }
        })
        .collect();
    let blocked: BTreeSet<String> = names
        .into_iter()
        .filter(|name| safety::is_blocked_program(name))
        .collect();
    if !blocked.is_empty() {
        return (
            "NOTE",
            format!("{shown}: the rule(s) for {} are ignored", blocked.into_iter().collect::<Vec<_>>().join(", ")),
            "These programs can never be allowed: they could start other programs (terminals, File Explorer, Claude Code itself...). Remove those rules."
                .into(),
        );
    }
    // What may be started on the invisible desktop (nothing is said if unused).
    let projects = match Projects::from_config(config) {
        Ok(projects) => projects,
        Err(error) => {
            return (
                "FAIL",
                format!("{shown}: {error}"),
                "Fix the file, then run this check again.".into(),
            );
        }
    };
    if !projects.ignored.is_empty() {
        return (
            "NOTE",
            format!("{shown}: ignored: {}", projects.ignored.join("; ")),
            "Correct or remove these entries in \"project_folders\" or \"project_programs\"."
                .into(),
        );
    }
    let starting = match projects.counts() {
        (0, _) => String::new(),
        (folders, programs) => format!(
            "; programs may be started in {folders} project folder(s), {programs} program(s) from elsewhere"
        ),
    };
    if rules.is_empty() {
        return (
            "NOTE",
            format!("{shown}: no windows allowed yet{starting}"),
            "Allow a window with Ctrl+Alt+F11 while it is in front, or add a rule to this file."
                .into(),
        );
    }
    let new = match Safety::load(&path) {
        Ok(safety) => safety.new_rules_since_last_start(false),
        Err(error) => {
            return (
                "FAIL",
                format!("The check itself failed: {error}"),
                "Report this on GitHub.".into(),
            );
        }
    };
    if !new.is_empty() {
        return (
            "NOTE",
            format!("{shown}: {} rule(s), preview {preview}{starting}; new since Mime last started: {}", rules.len(), new.join("; ")),
            "If you didn't add these rules yourself, remove them. (Right after installing, this lists the apps you named.)"
                .into(),
        );
    }
    ok(format!(
        "{shown}: {} rule(s), preview {preview}{starting}",
        rules.len()
    ))
}

fn check_agent_screen() -> Outcome {
    let path = paths::config_path().ok();
    // A settings file that can't be read: Python's check fails here too.
    if let Some(text) = path
        .as_ref()
        .and_then(|path| std::fs::read_to_string(path).ok())
    {
        match serde_json::from_str::<Value>(&text) {
            Ok(Value::Object(_)) => {}
            Ok(_) => {
                return (
                    "FAIL",
                    "The check itself failed: the settings file is not {...}".into(),
                    "Report this on GitHub.".into(),
                );
            }
            Err(error) => {
                return (
                    "FAIL",
                    format!("The check itself failed: {error}"),
                    "Report this on GitHub.".into(),
                );
            }
        }
    }
    let named = path
        .as_ref()
        .map(|path| named_monitor(path))
        .unwrap_or_default();
    match path.and_then(|path| agent_monitor(&path)) {
        None if !named.is_empty() => (
            "NOTE",
            format!("The screen named in config.json (agent_monitor) is not there: {named}"),
            "Correct or remove that line. Until then Claude works in your apps' windows where they are.".into(),
        ),
        None => (
            "NOTE",
            "No virtual screen. Mime works without one.".into(),
            "Games and apps Claude builds run hidden either way. Your own apps stay on your screen while Claude works \
             in them. To give Claude a screen of its own: INSTALL.md, \"The virtual screen\"."
                .into(),
        ),
        Some(m) => ok(format!(
            "{} ({}), {}x{} at ({},{})",
            m.device,
            if m.adapter.is_empty() { "from config" } else { &m.adapter },
            m.width,
            m.height,
            m.x,
            m.y
        )),
    }
}

/// The user's keys, and what is wrong with them in config.json.
fn chosen_shortcuts() -> (Shortcuts, Vec<String>) {
    let data = paths::config_path()
        .ok()
        .and_then(|path| safety::read_settings_file(&path).ok())
        .and_then(|text| safety::parse(&text).ok());
    let mut problems = Vec::new();
    (
        Shortcuts::from_config(&data.unwrap_or_default(), &mut problems),
        problems,
    )
}

fn check_hotkeys() -> Outcome {
    let (shortcuts, problems) = chosen_shortcuts();
    let taken: Vec<String> = For::ALL
        .into_iter()
        .zip(["stop", "allow window", "preview"])
        .filter(|(what, _)| !hotkeys::is_free(shortcuts.of(*what)))
        .map(|(what, name)| format!("{} ({name})", shortcuts.of(what)))
        .collect();
    if !problems.is_empty() {
        return (
            "NOTE",
            format!("In config.json, {}", problems.join("; ")),
            "The normal keys count instead. Choose others in Mime's settings.".into(),
        );
    }
    if taken.is_empty() {
        return ok(if shortcuts == Shortcuts::default() {
            "Ctrl+Alt+F12, F11 and F10 are free.".to_string()
        } else {
            format!(
                "{}, {} and {} are free.",
                shortcuts.of(For::Stop),
                shortcuts.of(For::Allow),
                shortcuts.of(For::Preview)
            )
        });
    }
    if server_running() {
        return ok("Held by Mime itself (a Claude Code session has it running).");
    }
    let status = if taken.iter().any(|name| name.contains("stop")) {
        "FAIL"
    } else {
        "NOTE"
    };
    (
        status,
        format!("Used by another program: {}", taken.join(", ")),
        "Close the program that uses them, or choose other keys in Mime's settings. Without its stop key, Mime refuses to act.".into(),
    )
}

/// Start the server like Claude Code does, ask for its tools, end it. Not
/// while another server runs: a second one would, when it ends, put back
/// the windows the first one moved.
fn check_server() -> Outcome {
    if server_running() {
        return ok("Already running in a Claude Code session (not started a second time).");
    }
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let started = std::env::current_exe().and_then(|exe| {
        Command::new(exe)
            .arg("serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
    });
    let mut process = match started {
        Ok(process) => process,
        Err(_) => {
            return (
                "FAIL",
                "The server did not answer (OSError).".into(),
                "Reinstall Mime; if it persists, report it on GitHub.".into(),
            );
        }
    };
    let (lines, answers) = mpsc::channel::<Option<String>>();
    let stdout = process.stdout.take().expect("piped above");
    std::thread::spawn(move || {
        for line in BufReader::new(stdout).lines().map_while(Result::ok) {
            let _ = lines.send(Some(line));
        }
        let _ = lines.send(None); // the server ended (e.g. it could not start)
    });
    let mut stdin = process.stdin.take().expect("piped above");
    enum Trouble {
        Ended,
        Silent(&'static str),
    }
    let mut ask = |number: u64, method: &str, params: Value| -> Result<Value, Trouble> {
        let request = json!({"jsonrpc": "2.0", "id": number, "method": method, "params": params});
        writeln!(stdin, "{request}")
            .and_then(|_| stdin.flush())
            .map_err(|_| Trouble::Silent("OSError"))?;
        loop {
            match answers.recv_timeout(Duration::from_secs(30)) {
                Ok(Some(line)) => {
                    let message: Value =
                        serde_json::from_str(&line).map_err(|_| Trouble::Silent("ValueError"))?;
                    if message.get("id") == Some(&json!(number)) {
                        if number == 1 {
                            // the handshake is complete (as Claude Code says it)
                            let note =
                                json!({"jsonrpc": "2.0", "method": "notifications/initialized"});
                            writeln!(stdin, "{note}")
                                .and_then(|_| stdin.flush())
                                .map_err(|_| Trouble::Silent("OSError"))?;
                        }
                        return Ok(message);
                    }
                }
                Ok(None) => return Err(Trouble::Ended),
                Err(_) => return Err(Trouble::Silent("Empty")),
            }
        }
    };
    let asked = ask(
        1,
        "initialize",
        json!({"protocolVersion": "2025-06-18", "capabilities": {},
                                             "clientInfo": {"name": "mime check", "version": "0"}}),
    )
    .and_then(|_| ask(2, "tools/list", json!({})));
    drop(ask);
    drop(stdin); // the server ends when its input closes
    let outcome = match asked {
        Err(Trouble::Ended) => (
            "FAIL",
            "The server stopped right after starting.".into(),
            "Fix the problems above first (often config.json); if it persists, report it on GitHub.".into(),
        ),
        Err(Trouble::Silent(kind)) => {
            let _ = process.kill();
            ("FAIL", format!("The server did not answer ({kind})."), "Reinstall Mime; if it persists, report it on GitHub.".into())
        }
        Ok(answer) => {
            let offered: BTreeSet<String> = answer["result"]["tools"]
                .as_array()
                .map(|tools| tools.iter().filter_map(|tool| tool["name"].as_str().map(String::from)).collect())
                .unwrap_or_default();
            let missing: Vec<&str> = TOOLS.iter().copied().filter(|tool| !offered.contains(*tool)).collect();
            if missing.is_empty() {
                ok(format!("Starts and offers its {} tools.", TOOLS.len()))
            } else {
                let mut missing = missing;
                missing.sort();
                ("FAIL", format!("The server is missing tools: {}", missing.join(", ")), "Reinstall Mime.".into())
            }
        }
    };
    // wait up to 15 s for it to end, else end it
    for _ in 0..150 {
        if matches!(process.try_wait(), Ok(Some(_))) {
            return outcome;
        }
        std::thread::sleep(Duration::from_millis(100));
    }
    let _ = process.kill();
    outcome
}

/// Python's json.dumps(..., indent=2): every character beyond ASCII written
/// as \uXXXX, so both versions print exactly the same bytes.
fn ascii_json(value: &Value) -> String {
    let text = serde_json::to_string_pretty(value).unwrap_or_default();
    let mut out = String::with_capacity(text.len());
    for ch in text.chars() {
        if ch.is_ascii() {
            out.push(ch);
        } else {
            let mut units = [0u16; 2];
            for unit in ch.encode_utf16(&mut units) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

/// `mime check [--json]`. Exit code 0 = ready, 1 = something to fix first.
pub fn main(arguments: &[String]) -> i32 {
    type Check = fn() -> Outcome;
    let checks: [(&str, Check); 6] = [
        ("Windows", check_windows),
        ("Program", check_program),
        ("Config", check_config),
        ("Agent screen", check_agent_screen),
        ("Hotkeys", check_hotkeys),
        ("Server", check_server),
    ];
    let results: Vec<(&str, Outcome)> = checks
        .iter()
        .map(|(name, check)| (*name, check()))
        .collect();
    let ready = !results.iter().any(|(_, (status, _, _))| *status == "FAIL");
    if arguments.iter().any(|argument| argument == "--json") {
        let checks: Vec<Value> = results
            .iter()
            .map(|(name, (status, found, todo))| json!({"check": name, "status": status, "found": found, "todo": todo}))
            .collect();
        println!("{}", ascii_json(&json!({"ready": ready, "checks": checks})));
    } else {
        println!("Mime - setup check\n");
        for (name, (status, found, todo)) in &results {
            println!("{status:<4} {name:<13} {found}");
            if !todo.is_empty() {
                println!("{:<19}-> {todo}", "");
            }
        }
        let problems = results
            .iter()
            .filter(|(_, (status, _, _))| *status == "FAIL")
            .count();
        println!(
            "\nRESULT: {}",
            if ready {
                "ready".to_string()
            } else {
                format!("not ready ({problems} problem(s) to fix first)")
            }
        );
    }
    if ready { 0 } else { 1 }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_like_python() {
        assert_eq!(
            ascii_json(&json!({"a": "é😀", "b": []})),
            "{\n  \"a\": \"\\u00e9\\ud83d\\ude00\",\n  \"b\": []\n}"
        );
    }

    #[test]
    fn python_str_of_values() {
        assert_eq!(python_str(&json!(true)), "True");
        assert_eq!(python_str(&json!(null)), "None");
        assert_eq!(python_str(&json!("at_start")), "at_start");
        assert_eq!(python_str(&json!(3)), "3");
    }
}
