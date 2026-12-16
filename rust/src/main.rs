//! main.rs - where mime.exe starts.
//!
//!   mime.exe serve       the MCP server (Claude Code starts it this way)
//!   mime.exe check       the setup check (--json for programs)
//!   mime.exe --version   prints the version
//!
//! The parts:
//!
//! | Talking to Claude  |                                                        |
//! |--------------------|--------------------------------------------------------|
//! | mcp                | the protocol: messages in, answers out                 |
//! | server, session    | starting; which session may act, and doing it          |
//! | request            | what Claude asks for, as one typed value               |
//! | commands           | the check before Claude runs a terminal command        |
//!
//! | What is allowed    |                                                        |
//! |--------------------|--------------------------------------------------------|
//! | config             | config.json: what is in it, and what that means        |
//! | settings           | changing it while Mime runs                            |
//! | safety             | which windows may be used, the stop, new rules         |
//! | projects           | which programs may be started                          |
//! | hotkeys, shortcuts | the user's three keys; only one Mime acts at a time    |
//! | guard              | proves that an action broke no rule                    |
//!
//! | Doing things       |                                                        |
//! |--------------------|--------------------------------------------------------|
//! | actions, typing    | in the user's windows                                  |
//! | office             | Word and Excel, which need their own ways              |
//! | keys               | keys and mouse buttons as Windows' messages know them  |
//! | monitors           | to the agent's own screen and back                     |
//! | hidden, programs   | the invisible desktop, and the programs on it          |
//! | play               | pictures and input there                               |
//! | picture, handed    | pictures of windows; those of OpenGL programs          |
//! | wait, record       | waiting for a change; short recordings                 |
//!
//! | For the user       |                                                        |
//! |--------------------|--------------------------------------------------------|
//! | preview            | the window to watch Claude, with the STOP button       |
//! | settings_window, pick | the settings, and what can be chosen there          |
//! | history, updates   | what Claude did; is there a newer Mime?                |
//! | look, window       | how these windows look; what they have in common       |
//! | check              | the setup check                                        |
//!
//! | Windows            |                                                        |
//! |--------------------|--------------------------------------------------------|
//! | win32, paths       | Windows functions many parts need; where files live    |

mod actions;
mod check;
mod commands;
mod config;
mod guard;
mod handed;
mod hidden;
mod history;
mod hotkeys;
mod keys;
mod look;
mod mcp;
mod monitors;
#[cfg(test)]
mod nonsense;
mod office;
mod paths;
mod pick;
mod picture;
mod play;
mod preview;
mod programs;
mod projects;
mod record;
mod request;
mod safety;
mod server;
mod session;
mod settings;
mod settings_window;
mod shortcuts;
mod typing;
mod updates;
mod wait;
mod win32;
mod window;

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
            1
        }
    };
    std::process::exit(code);
}
