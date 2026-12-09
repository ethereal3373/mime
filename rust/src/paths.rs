//! paths.rs - where Mime keeps its files on this PC (like mime/paths.py).
//!
//!   %LOCALAPPDATA%\mime\config.json          the allow-list (only the user edits it)
//!   %LOCALAPPDATA%\mime\moved-windows.json   which windows are on the agent screen
//!
//! MIME_CONFIG (an environment variable) can point to another config file;
//! the tests use that. Moving the old "second-screen" folder comes in step 10.

use std::path::PathBuf;

/// Mime's own folder in the user's AppData.
pub fn app_dir() -> PathBuf {
    let base = std::env::var_os("LOCALAPPDATA")
        .or_else(|| std::env::var_os("USERPROFILE"))
        .unwrap_or_default();
    PathBuf::from(base).join("mime")
}

pub fn state_file() -> PathBuf {
    app_dir().join("moved-windows.json")
}

/// The same help text the Python version writes into a new config.json.
const CONFIG_HELP: &str = "Only YOU edit this file - the agent cannot. A window is allowed if its program matches AND its title contains the text (leave title_contains empty to allow every window of that program). Example rule: {\"program\": \"notepad.exe\", \"title_contains\": \"notes.txt\"}. program can also be a full path (only that exact file matches). Terminals, File Explorer, Claude Code and similar can never be allowed. You can also allow a window by pressing Ctrl+Alt+F11 while it is in front. preview: when_used (opens when the agent moves a window to its screen), at_start, or hotkey_only. Ctrl+Alt+F10 shows/hides the preview at any time. Restart the tool after editing this file.";

/// The config file to use: MIME_CONFIG if set, else the one in Mime's folder.
/// If that one doesn't exist yet, a new one with an EMPTY allow-list is written.
pub fn config_path() -> std::io::Result<PathBuf> {
    if let Some(chosen) = std::env::var_os("MIME_CONFIG").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(chosen));
    }
    let path = app_dir().join("config.json");
    if !path.exists() {
        std::fs::create_dir_all(app_dir())?;
        let fresh = serde_json::json!({"_help": CONFIG_HELP, "preview": "when_used", "allow": []});
        let text = serde_json::to_string_pretty(&fresh).unwrap_or_default() + "\n";
        std::fs::write(&path, text)?;
    }
    Ok(path)
}
