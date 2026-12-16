//! paths.rs - where Mime keeps its files on this PC (like mime/paths.py).
//!
//!   %LOCALAPPDATA%\mime\config.json          the allow-list (only the user edits it)
//!   %LOCALAPPDATA%\mime\moved-windows.json   which windows are on the agent screen
//!
//! MIME_CONFIG (an environment variable) can point to another config file;
//! the tests use that. Before the project was renamed (v0.8.0) the folder was
//! called "second-screen": it is moved to "mime" once (adopt_legacy_folder).

use std::path::PathBuf;

/// Mime's own folder in the user's AppData.
pub fn app_dir() -> PathBuf {
    base_dir().join("mime")
}

fn base_dir() -> PathBuf {
    PathBuf::from(
        std::env::var_os("LOCALAPPDATA")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .unwrap_or_default(),
    )
}

/// Move the old "second-screen" folder to "mime", once, so an upgraded user
/// keeps their allow-list. Does nothing if "mime" already exists. If moving
/// fails (e.g. an old server still holds a file open), it is copied instead;
/// if that fails too, config_path() starts a new, empty allow-list.
pub fn adopt_legacy_folder() {
    let (legacy, folder) = (base_dir().join("second-screen"), app_dir());
    if folder.exists() || !legacy.is_dir() {
        return;
    }
    if std::fs::rename(&legacy, &folder).is_err() {
        let _ = copy_folder(&legacy, &folder);
    }
}

fn copy_folder(from: &std::path::Path, to: &std::path::Path) -> std::io::Result<()> {
    std::fs::create_dir_all(to)?;
    for entry in std::fs::read_dir(from)? {
        let entry = entry?;
        let target = to.join(entry.file_name());
        if entry.file_type()?.is_dir() {
            copy_folder(&entry.path(), &target)?;
        } else {
            std::fs::copy(entry.path(), target)?;
        }
    }
    Ok(())
}

pub fn state_file() -> PathBuf {
    app_dir().join("moved-windows.json")
}

/// The help text in a new config.json: the Python version's, plus the project lists.
const CONFIG_HELP: &str = "Easier than editing this file: Ctrl+Alt+F10 opens Mime's preview, there press Settings. Only YOU edit this file - the agent cannot. A window is allowed if its program matches AND its title contains the text (leave title_contains empty to allow every window of that program). Example rule: {\"program\": \"notepad.exe\", \"title_contains\": \"notes.txt\"}. program can also be a full path (only that exact file matches). Terminals, File Explorer, Claude Code and similar can never be allowed. You can also allow a window by pressing Ctrl+Alt+F11 while it is in front. preview: when_used (opens when the agent moves a window to its screen), at_start, or hotkey_only. Ctrl+Alt+F10 shows/hides the preview at any time. project_folders: full paths of projects whose programs the agent may start on an invisible desktop, e.g. [\"C:\\\\Users\\\\me\\\\my-game\"]. project_programs: full paths of programs from elsewhere that those projects need, e.g. a game engine or python.exe; for one built on Chrome write {\"program\": \"...\", \"chromium\": true}. shortcuts: other keys, e.g. {\"stop\": \"ctrl+shift+f12\", \"allow\": \"ctrl+shift+f11\", \"preview\": \"ctrl+shift+f10\"}. sounds: false turns Mime's sounds off. look_for_updates: true asks GitHub once a day whether there is a newer Mime. Restart the tool after editing this file.";

/// Where a file really is, for people to find it. The Claude desktop app has its
/// own private copy of folders in AppData: there "%LOCALAPPDATA%\\mime" means
/// a place inside "%LOCALAPPDATA%\\Packages\\Claude_...", which the user's own
/// terminal, Explorer and Notepad only find by its full name.
pub fn real_place(path: &std::path::Path) -> String {
    let real = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let text = real.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => rest.to_string(),
        _ => path.display().to_string(),
    }
}

/// The settings file, the way the user finds it (see real_place).
pub fn settings_file() -> String {
    config_path()
        .map(|path| real_place(&path))
        .unwrap_or_else(|_| "config.json".into())
}

/// The config file to use: MIME_CONFIG if set, else the one in Mime's folder.
/// If that one doesn't exist yet, a new one with an EMPTY allow-list is written.
pub fn config_path() -> std::io::Result<PathBuf> {
    if let Some(chosen) = std::env::var_os("MIME_CONFIG").filter(|value| !value.is_empty()) {
        return Ok(PathBuf::from(chosen));
    }
    let path = app_dir().join("config.json");
    if !path.exists() {
        std::fs::create_dir_all(app_dir())?;
        let fresh = serde_json::json!({"_help": CONFIG_HELP, "preview": "when_used", "allow": [], "project_folders": [], "project_programs": []});
        let text = serde_json::to_string_pretty(&fresh).unwrap_or_default() + "\n";
        std::fs::write(&path, text)?;
    }
    Ok(path)
}
