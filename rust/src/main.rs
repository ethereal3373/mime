//! main.rs - where mime.exe starts.
//!
//! Step 1 of docs/rust-plan.md: for now it only prints its version, to prove
//! that the Rust tools on this PC build a working program. The real server
//! (talking to Claude, listing windows...) comes in step 2.

/// The version written in Cargo.toml, copied in when the program is built.
const VERSION: &str = env!("CARGO_PKG_VERSION");

fn main() {
    // `std::env::args()` are the words after the program's name,
    // e.g. `mime.exe --version`. The first one is the program itself: skip it.
    let words: Vec<String> = std::env::args().skip(1).collect();

    match words.first().map(String::as_str) {
        Some("--version") | None => println!("mime {VERSION} (Rust)"),
        Some(other) => {
            eprintln!("mime: unknown command '{other}'. Try: mime --version");
            std::process::exit(1); // 1 = failed, as in the Python version
        }
    }
}
