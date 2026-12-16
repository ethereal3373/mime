//! main.rs - where mime.exe starts.
//!
//!   mime.exe serve       the MCP server (Claude Code starts it this way)
//!   mime.exe check       the setup check (--json for programs)
//!   mime.exe --version   prints the version
//!
//! The parts, each matching a file of the Python version in mime/:
//!   mcp.rs     talking to Claude (MCP)          server.rs  the tools
//!   safety.rs  which windows are allowed        paths.rs   where files live
//!   win32.rs   the Windows functions Mime uses  hotkeys.rs the user's keys, "one server leads"
//!   guard.rs   proves an action broke no rule    actions.rs what the agent can do
//!   picture.rs a window's picture as PNG       check.rs   the setup check
//! New in 1.1.0, not in the Python version (programs the agent builds):
//!   projects.rs what may be started             programs.rs start, list, stop
//!   hidden.rs  the invisible desktop they run on
//!   record.rs  a short recording, as one sheet of pictures
//!   handed.rs  pictures of OpenGL programs, which they hand over themselves
//! And since 1.2.0:
//!   settings.rs changing config.json while Mime runs
//!   settings_window.rs the user's window for that   pick.rs what they can choose there
//!   history.rs what Claude did, for the user    updates.rs "is there a newer Mime?" (off by default)
//!   shortcuts.rs which keys the user's three shortcuts are
//!   look.rs    how Mime's windows look: colours, buttons, transitions

mod actions;
mod check;
mod commands;
mod guard;
mod handed;
mod hidden;
mod history;
mod hotkeys;
mod look;
mod mcp;
mod monitors;
mod office;
mod paths;
mod pick;
mod picture;
mod play;
mod preview;
mod programs;
mod projects;
mod record;
mod safety;
mod server;
mod settings;
mod settings_window;
mod shortcuts;
mod updates;
mod wait;
mod win32;

/// The version written in Cargo.toml, copied in when the program is built.
const VERSION: &str = env!("CARGO_PKG_VERSION");

const USAGE: &str = "usage: mime serve | mime check [--json] | mime --version";

fn main() {
    // The words after the program's name, e.g. `mime.exe serve`.
    let words: Vec<String> = std::env::args().skip(1).collect();

    win32::use_real_pixels(); // before any window code
    let code = match words.first().map(String::as_str) {
        Some("serve") => {
            paths::adopt_legacy_folder(); // before anyone reads config.json or the state file
            server::main()
        }
        Some("check") => {
            paths::adopt_legacy_folder();
            check::main(&words[1..])
        }
        // started by the server itself with the first moved window (monitors.rs)
        Some("watchdog") => monitors::watchdog_main(&words[1..]),
        Some("--version") => {
            println!(
                "mime {VERSION} (Rust){}",
                if cfg!(feature = "fake-clicks-for-tests") {
                    " - ONLY FOR TESTS"
                } else {
                    ""
                }
            );
            0
        }
        None => {
            eprintln!("{USAGE}");
            1
        }
        Some(other) => {
            eprintln!("mime: unknown command '{other}'\n{USAGE}");
            1 // 1 = failed, as in the Python version
        }
    };
    std::process::exit(code);
}
