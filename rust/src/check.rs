//! check.rs - the setup check: is everything in place for Mime?
//!
//!     mime check            plain-language report
//!     mime check --json     the same, for programs (e.g. the install guide)
//!
//! It only reads and asks; it changes nothing (apart from creating an empty
//! config.json the very first time, like the server does).
//! Exit code: 0 = ready, 1 = something must be fixed first.

use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::mpsc;
use std::time::Duration;

use serde_json::{Value, json};
use windows::Wdk::System::SystemServices::RtlGetVersion;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::SystemInformation::OSVERSIONINFOW;
use windows::Win32::System::Threading::{OpenMutexW, SYNCHRONIZATION_SYNCHRONIZE};
use windows::core::w;

use crate::hotkeys;
use crate::monitors::agent_monitor;
use crate::paths;
use crate::safety::{self, Safety};
use crate::server;
use crate::shortcuts::{For, Shortcuts};

#[derive(Clone, Copy, Debug, PartialEq)]
enum Status {
    Ok,
    /// Worth knowing; Mime works.
    Note,
    /// Mime can't work until this is fixed.
    Fail,
}

impl Status {
    fn word(self) -> &'static str {
        match self {
            Status::Ok => "OK",
            Status::Note => "NOTE",
            Status::Fail => "FAIL",
        }
    }
}

/// What one check found, and what to do about it.
struct Outcome {
    status: Status,
    found: String,
    todo: String,
}

fn ok(found: impl Into<String>) -> Outcome {
    Outcome {
        status: Status::Ok,
        found: found.into(),
        todo: String::new(),
    }
}

fn note(found: impl Into<String>, todo: impl Into<String>) -> Outcome {
    Outcome {
        status: Status::Note,
        found: found.into(),
        todo: todo.into(),
    }
}

fn fail(found: impl Into<String>, todo: impl Into<String>) -> Outcome {
    Outcome {
        status: Status::Fail,
        found: found.into(),
        todo: todo.into(),
    }
}

/// True while any Mime server runs (the "Local\MimeServer" lock exists).
pub fn server_running() -> bool {
    // SAFETY: the handle is closed right here and used nowhere else.
    unsafe {
        OpenMutexW(SYNCHRONIZATION_SYNCHRONIZE, false, w!("Local\\MimeServer"))
            .map(|handle| CloseHandle(handle))
            .is_ok()
    }
}

// --- 1: Windows 10 or 11, 64-bit, not as administrator ------------------------------------------

/// Windows' real build number (the usual way gives programs an old one).
fn windows_build() -> u32 {
    let mut info = OSVERSIONINFOW {
        dwOSVersionInfoSize: std::mem::size_of::<OSVERSIONINFOW>() as u32,
        ..Default::default()
    };
    // SAFETY: fills in our own struct, whose size it was told.
    let _ = unsafe { RtlGetVersion(&mut info) };
    info.dwBuildNumber
}

fn check_windows() -> Outcome {
    let build = windows_build();
    // (the first is set for a 32-bit program on a 64-bit Windows)
    let processor = ["PROCESSOR_ARCHITEW6432", "PROCESSOR_ARCHITECTURE"]
        .iter()
        .filter_map(|name| std::env::var(name).ok())
        .find(|value| !value.is_empty())
        .unwrap_or_default();
    let name = if build >= 22000 {
        "Windows 11"
    } else {
        "Windows 10"
    };
    let found = format!("{name} (build {build}), {processor}");
    if !["AMD64", "ARM64"].contains(&processor.to_uppercase().as_str()) {
        return fail(found, "A 64-bit Windows is needed.");
    }
    if safety::running_as_admin() {
        return fail(
            format!("{found}, running as administrator"),
            "Start Claude Code (and this check) normally, not with 'Run as administrator'. Mime refuses to work as administrator.",
        );
    }
    if build < 19041 {
        return note(found, "Older than Windows 10 2004: not tested.");
    }
    ok(found)
}

// --- 2: this program -------------------------------------------------------------------------------

fn check_program() -> Outcome {
    ok(format!("mime.exe {}", env!("CARGO_PKG_VERSION")))
}

// --- 3: the settings ---------------------------------------------------------------------------------

/// The settings, read exactly as the server reads them.
fn load() -> Result<Safety, String> {
    let path = paths::config_path().map_err(|error| error.to_string())?;
    Safety::load(&path)
}

fn check_config() -> Outcome {
    let safety = match load() {
        Ok(safety) => safety,
        Err(error) => {
            return fail(
                format!("{}: {error}", paths::settings_file()),
                "Fix the file, or delete it to get a new empty one.",
            );
        }
    };
    let (settings, shown) = (safety.settings(), paths::real_place(&safety.config_path));
    if !settings.problems.is_empty() {
        return note(
            format!("{shown}: ignored: {}", settings.problems.join("; ")),
            "Correct or remove these entries. (Programs that could start others, such as terminals, File Explorer or \
             Claude Code itself, can never be allowed.)",
        );
    }
    let starting = match settings.projects.counts() {
        (0, _) => String::new(),
        (folders, programs) => format!(
            "; programs may be started in {folders} project folder(s), {programs} program(s) from elsewhere"
        ),
    };
    if settings.rules.is_empty() {
        return note(
            format!("{shown}: no windows allowed yet{starting}"),
            format!(
                "Allow a window with {} while it is in front, or add one in Mime's settings.",
                settings.shortcuts.of(For::Allow)
            ),
        );
    }
    let summary = format!(
        "{shown}: {} rule(s), preview {}{starting}",
        settings.rules.len(),
        settings.preview.in_file()
    );
    let new = safety.new_rules_since_last_start(false);
    if !new.is_empty() {
        return note(
            format!("{summary}; new since Mime last started: {}", new.join("; ")),
            "If you didn't add these rules yourself, remove them. (Right after installing, this lists the apps you named.)",
        );
    }
    ok(summary)
}

// --- 4: the agent's screen, which is optional ---------------------------------------------------------

fn check_agent_screen() -> Outcome {
    let wanted = load()
        .map(|safety| safety.settings().agent_monitor.clone())
        .unwrap_or_default();
    match agent_monitor(&wanted) {
        Some(screen) => ok(format!(
            "{} ({}), {}x{} at ({},{})",
            screen.device,
            if screen.adapter.is_empty() {
                "from config"
            } else {
                &screen.adapter
            },
            screen.width,
            screen.height,
            screen.x,
            screen.y
        )),
        None if !wanted.is_empty() => note(
            format!("The screen named in config.json (agent_monitor) is not there: {wanted}"),
            "Correct or remove that line. Until then Claude works in your apps' windows where they are.",
        ),
        None => note(
            "No virtual screen. Mime works without one.",
            "Games and apps Claude builds run hidden either way. Your own apps stay on your screen while Claude works \
             in them. To give Claude a screen of its own: INSTALL.md, \"The virtual screen\".",
        ),
    }
}

// --- 5: the user's keys ---------------------------------------------------------------------------------

fn check_hotkeys() -> Outcome {
    let keys = load()
        .map(|safety| safety.settings().shortcuts)
        .unwrap_or_default();
    let is_taken = |what: &For| !hotkeys::is_free(keys.of(*what));
    let taken: Vec<For> = For::ALL.into_iter().filter(is_taken).collect();
    if taken.is_empty() {
        return ok(if keys == Shortcuts::default() {
            "Ctrl+Alt+F12, F11 and F10 are free.".to_string()
        } else {
            let [stop, allow, preview] = For::ALL.map(|what| keys.of(what));
            format!("{stop}, {allow} and {preview} are free.")
        });
    }
    if server_running() {
        return ok("Held by Mime itself (a Claude Code session has it running).");
    }
    let names: Vec<String> = taken
        .iter()
        .map(|&what| format!("{} ({})", keys.of(what), what.key()))
        .collect();
    Outcome {
        status: if taken.contains(&For::Stop) { Status::Fail } else { Status::Note },
        found: format!("Used by another program: {}", names.join(", ")),
        todo: "Close the program that uses them, or choose other keys in Mime's settings. Without its stop key, Mime refuses to act.".into(),
    }
}

// --- 6: the server starts and offers its tools -----------------------------------------------------------

/// Why a conversation with the server failed.
enum Trouble {
    /// It ended (for example because config.json is broken).
    Ended,
    Silent(&'static str),
}

/// A server started the way Claude Code does it. It ends together with this.
struct Conversation {
    process: Child,
    input: Option<ChildStdin>,
    /// The lines it answers; None once it has ended.
    lines: mpsc::Receiver<Option<String>>,
    asked: u64,
}

impl Conversation {
    fn start() -> std::io::Result<Conversation> {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let mut process = Command::new(std::env::current_exe()?)
            .arg("serve")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()?;
        let (sender, lines) = mpsc::channel();
        let output = process.stdout.take().expect("piped above");
        std::thread::spawn(move || {
            for line in BufReader::new(output).lines().map_while(Result::ok) {
                let _ = sender.send(Some(line));
            }
            let _ = sender.send(None);
        });
        let input = process.stdin.take();
        Ok(Conversation {
            process,
            input,
            lines,
            asked: 0,
        })
    }

    fn send(&mut self, message: &Value) -> Result<(), Trouble> {
        let sent = self
            .input
            .as_mut()
            .map(|input| writeln!(input, "{message}").and_then(|()| input.flush()));
        // (a server that ended says so in `lines`: that is the better answer)
        if !matches!(sent, Some(Ok(())))
            && self.process.try_wait().is_ok_and(|ended| ended.is_none())
        {
            return Err(Trouble::Silent("it takes no messages"));
        }
        Ok(())
    }

    /// Ask, and wait up to 30 seconds for the answer to exactly this question.
    fn ask(&mut self, method: &str, params: Value) -> Result<Value, Trouble> {
        self.asked += 1;
        let number = json!(self.asked);
        self.send(&json!({"jsonrpc": "2.0", "id": number, "method": method, "params": params}))?;
        loop {
            let line = self
                .lines
                .recv_timeout(Duration::from_secs(30))
                .map_err(|_| Trouble::Silent("nothing for 30 seconds"))?
                .ok_or(Trouble::Ended)?;
            let answer: Value =
                serde_json::from_str(&line).map_err(|_| Trouble::Silent("not in JSON"))?;
            if answer["id"] == number {
                return Ok(answer);
            }
        }
    }

    /// The names of the tools it offers.
    fn tools(&mut self) -> Result<BTreeSet<String>, Trouble> {
        let hello = json!({"protocolVersion": "2025-06-18", "capabilities": {}, "clientInfo": {"name": "mime check", "version": "0"}});
        self.ask("initialize", hello)?;
        self.send(&json!({"jsonrpc": "2.0", "method": "notifications/initialized"}))?;
        let answer = self.ask("tools/list", json!({}))?;
        Ok(names_of(
            answer["result"]["tools"]
                .as_array()
                .map_or(&[], Vec::as_slice),
        ))
    }
}

impl Drop for Conversation {
    fn drop(&mut self) {
        self.input = None; // (a server ends when its input closes)
        for _ in 0..150 {
            if matches!(self.process.try_wait(), Ok(Some(_))) {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.process.kill();
    }
}

fn names_of(tools: &[Value]) -> BTreeSet<String> {
    tools
        .iter()
        .filter_map(|tool| tool["name"].as_str().map(String::from))
        .collect()
}

/// Not while another server runs: a second one would, when it ends, put back the
/// windows the first one moved.
fn check_server() -> Outcome {
    if server_running() {
        return ok("Already running in a Claude Code session (not started a second time).");
    }
    const REINSTALL: &str = "Reinstall Mime; if it persists, report it on GitHub.";
    let offered = match Conversation::start() {
        Ok(mut server) => server.tools(),
        Err(error) => return fail(format!("The server can't be started: {error}"), REINSTALL),
    };
    match offered {
        Err(Trouble::Ended) => fail(
            "The server stopped right after starting.",
            "Fix the problems above first (often config.json); if it persists, report it on GitHub.",
        ),
        Err(Trouble::Silent(why)) => fail(format!("The server did not answer ({why})."), REINSTALL),
        Ok(offered) => {
            let wanted = names_of(&server::tools());
            let missing: Vec<&str> = wanted.difference(&offered).map(String::as_str).collect();
            if missing.is_empty() {
                ok(format!("Starts and offers its {} tools.", wanted.len()))
            } else {
                fail(
                    format!("The server is missing tools: {}", missing.join(", ")),
                    REINSTALL,
                )
            }
        }
    }
}

// --- the report -----------------------------------------------------------------------------------------------

/// JSON with every character beyond ASCII written as \uXXXX: Windows PowerShell reads
/// a program's output in an old code page, which would garble "città".
fn ascii_json(value: &Value) -> String {
    let text = serde_json::to_string_pretty(value).unwrap_or_default();
    let mut out = String::with_capacity(text.len());
    for letter in text.chars() {
        if letter.is_ascii() {
            out.push(letter);
        } else {
            for unit in letter.encode_utf16(&mut [0; 2]) {
                out.push_str(&format!("\\u{unit:04x}"));
            }
        }
    }
    out
}

/// `mime check [--json]`. Exit code 0 = ready, 1 = something to fix first.
pub fn main(arguments: &[String]) -> i32 {
    let results = [
        ("Windows", check_windows()),
        ("Program", check_program()),
        ("Config", check_config()),
        ("Agent screen", check_agent_screen()),
        ("Hotkeys", check_hotkeys()),
        ("Server", check_server()),
    ];
    let problems = results
        .iter()
        .filter(|(_, outcome)| outcome.status == Status::Fail)
        .count();
    if arguments.iter().any(|argument| argument == "--json") {
        let checks: Vec<Value> = results
            .iter()
            .map(
                |(
                    name,
                    Outcome {
                        status,
                        found,
                        todo,
                    },
                )| json!({"check": name, "status": status.word(), "found": found, "todo": todo}),
            )
            .collect();
        println!(
            "{}",
            ascii_json(&json!({"ready": problems == 0, "checks": checks}))
        );
        return i32::from(problems > 0);
    }
    println!("Mime - setup check\n");
    for (
        name,
        Outcome {
            status,
            found,
            todo,
        },
    ) in &results
    {
        println!("{:<4} {name:<13} {found}", status.word());
        if !todo.is_empty() {
            println!("{:<19}-> {todo}", "");
        }
    }
    match problems {
        0 => println!("\nRESULT: ready"),
        _ => println!("\nRESULT: not ready ({problems} problem(s) to fix first)"),
    }
    i32::from(problems > 0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_report_survives_any_code_page() {
        let report = ascii_json(&json!({"a": "é😀", "b": []}));
        assert_eq!(
            report,
            "{\n  \"a\": \"\\u00e9\\ud83d\\ude00\",\n  \"b\": []\n}"
        );
        assert_eq!(serde_json::from_str::<Value>(&report).unwrap()["a"], "é😀");
    }

    #[test]
    fn every_tool_is_complete() {
        let tools = server::tools();
        assert_eq!(names_of(&tools).len(), tools.len(), "no name twice");
        for tool in tools {
            let required = tool["inputSchema"]["required"]
                .as_array()
                .expect("which arguments it needs");
            assert!(
                tool["description"]
                    .as_str()
                    .is_some_and(|text| text.len() > 20),
                "{tool}"
            );
            assert!(
                required.iter().all(|name| tool["inputSchema"]["properties"]
                    .get(name.as_str().unwrap())
                    .is_some()),
                "{tool}"
            );
        }
    }
}
