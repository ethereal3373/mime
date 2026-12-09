//! safety.rs - WHICH windows the agent may touch (like mime/safety.py).
//!
//! A window is allowed only if a rule in config.json allows it (the
//! Ctrl+Alt+F11 hotkey comes in step 3), and never if:
//!   - its program is on the BLOCKED list (terminals, File Explorer, Claude...),
//!   - one of its inner parts belongs to a blocked program,
//!   - it contains a file browser (Open/Save dialogs),
//!   - it is one of Office's risky windows (macros, dialogs, sign-in),
//!   - Mime runs as administrator.
//! The stop key comes in step 3 too. The agent can NOT change any of this.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use serde_json::Value;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::Shell::IsUserAnAdmin;

use crate::win32;

/// Programs the agent may never use, whatever the user allows (lower case).
/// The same list as BLOCKED_PROGRAMS in mime/safety.py, with the same reasons.
const BLOCKED_PROGRAMS: &[&str] = &[
    // terminals and script hosts: typing a line runs it
    "cmd.exe", "powershell.exe", "pwsh.exe", "powershell_ise.exe", "windowsterminal.exe", "wt.exe",
    "openconsole.exe", "conhost.exe", "wsl.exe", "wslhost.exe", "bash.exe", "mintty.exe",
    "putty.exe", "python.exe", "pythonw.exe", "py.exe", "pyw.exe",
    "alacritty.exe", "wezterm.exe", "wezterm-gui.exe", "tabby.exe", "hyper.exe", "conemu.exe",
    "conemu64.exe", "cmder.exe", "git-bash.exe", "mshta.exe", "wscript.exe", "cscript.exe",
    // Windows' own control centers: they start programs or change the system
    "explorer.exe", "taskmgr.exe", "regedit.exe", "regedt32.exe", "mmc.exe", "control.exe",
    "rundll32.exe", "systemsettings.exe", "msconfig.exe", "mstsc.exe", "sudo.exe",
    "consent.exe", "credentialuibroker.exe",
    // Start menu, search box and launchers: typing a name there starts that program
    "searchhost.exe", "searchapp.exe", "startmenuexperiencehost.exe", "shellexperiencehost.exe",
    "powertoys.powerlauncher.exe", "microsoft.cmdpal.ui.exe", "everything.exe",
    "flow.launcher.exe", "wox.exe", "keypirinha.exe", "keypirinha-x64.exe", "listary.exe",
    // process tools with a "run new program" command
    "procexp.exe", "procexp64.exe", "systeminformer.exe", "processhacker.exe",
    // remote help: allowing one could hand the PC to someone else
    "quickassist.exe", "msra.exe", "anydesk.exe", "teamviewer.exe", "rustdesk.exe",
    // Claude itself: the agent could answer its own permission prompts
    "claude.exe",
    // editors with a built-in terminal or a "Run" command
    "code.exe", "code - insiders.exe", "cursor.exe", "windsurf.exe", "zed.exe", "devenv.exe",
    "sublime_text.exe", "notepad++.exe", "studio64.exe", "idea64.exe", "pycharm64.exe",
    "webstorm64.exe", "phpstorm64.exe", "rider64.exe", "clion64.exe", "goland64.exe",
    "rubymine64.exe", "datagrip64.exe", "rustrover64.exe",
    // password managers
    "keepass.exe", "keepassxc.exe", "1password.exe", "bitwarden.exe", "dashlane.exe",
    "nordpass.exe", "enpass.exe", "roboform.exe", "proton pass.exe",
];

/// The parts File Explorer is built from; Open/Save dialogs contain them too.
const FILE_BROWSER_CLASSES: &[&str] = &[
    "shelldll_defview", "address band root", "breadcrumb parent",
    "namespacetreecontrol", "shelltabwindowclass", "duiviewwndclassname",
];

/// Office's own windows Mime never uses (docs/office-spike.md).
const OFFICE_RISKY_CLASSES: &[&str] = &["wndclass_desked_gsk", "nuidialog", "basicembeddedbrowser"];
const OFFICE_RISKY_PREFIX: &str = "bosa_sdm_";

pub const ADMIN_REFUSAL: &str = "Mime refuses to work while Claude Code runs as administrator: that would let it reach administrator windows, which Windows normally protects. Start Claude Code normally (not with 'Run as administrator').";

/// True if this program may never be used by the agent ("?" = unknown -> blocked).
pub fn is_blocked_program(program: &str) -> bool {
    let program = program.trim().to_lowercase();
    program.is_empty() || program == "?" || BLOCKED_PROGRAMS.contains(&program.as_str())
}

pub fn is_office_risky(hwnd: HWND) -> bool {
    let name = win32::class_name(hwnd).to_lowercase();
    OFFICE_RISKY_CLASSES.contains(&name.as_str()) || name.starts_with(OFFICE_RISKY_PREFIX)
}

pub fn has_file_browser(hwnd: HWND) -> bool {
    win32::child_windows(hwnd)
        .into_iter()
        .any(|child| FILE_BROWSER_CLASSES.contains(&win32::class_name(child).to_lowercase().as_str()))
}

/// The first blocked program that owns one of the window's INNER parts, if any
/// (Settings, for example, sits inside a frame of another program).
pub fn blocked_inner_program(hwnd: HWND) -> Option<String> {
    let mut seen = HashSet::from([win32::process_id(hwnd)]);
    for child in win32::child_windows(hwnd) {
        let pid = win32::process_id(child);
        if seen.insert(pid) {
            let program = win32::process_name(pid).to_lowercase();
            if is_blocked_program(&program) {
                return Some(program);
            }
        }
    }
    None
}

fn running_as_admin() -> bool {
    unsafe { IsUserAnAdmin() }.as_bool()
}

// --- comparing program paths the Windows way ---------------------------------------

/// Replace %NAME%, ${NAME} and $NAME with the environment variable's value,
/// like Python's os.path.expandvars on Windows. Unknown names stay as they are.
fn expand_vars(text: &str) -> String {
    let chars: Vec<char> = text.chars().collect();
    let mut out = String::new();
    let mut i = 0;
    let is_name = |c: char| c.is_ascii_alphanumeric() || c == '_' || c == '-';
    while i < chars.len() {
        let c = chars[i];
        if c == '%' {
            if let Some(end) = chars[i + 1..].iter().position(|&d| d == '%') {
                let name: String = chars[i + 1..i + 1 + end].iter().collect();
                match std::env::var(&name) {
                    Ok(value) if !name.is_empty() => out.push_str(&value),
                    _ => out.push_str(&format!("%{name}%")),
                }
                i += end + 2;
                continue;
            }
        } else if c == '$' && i + 1 < chars.len() {
            if chars[i + 1] == '{' {
                if let Some(end) = chars[i + 2..].iter().position(|&d| d == '}') {
                    let name: String = chars[i + 2..i + 2 + end].iter().collect();
                    match std::env::var(&name) {
                        Ok(value) => out.push_str(&value),
                        Err(_) => out.push_str(&format!("${{{name}}}")),
                    }
                    i += end + 3;
                    continue;
                }
            } else if is_name(chars[i + 1]) {
                let length = chars[i + 1..].iter().take_while(|&&d| is_name(d)).count();
                let name: String = chars[i + 1..i + 1 + length].iter().collect();
                match std::env::var(&name) {
                    Ok(value) => out.push_str(&value),
                    Err(_) => out.push_str(&format!("${name}")),
                }
                i += length + 1;
                continue;
            }
        }
        out.push(c);
        i += 1;
    }
    out
}

/// Lower case, one kind of slash, no "." or ".." or doubled slashes, variables
/// expanded: two paths that name the same file come out equal.
pub fn normal_path(path: &str) -> String {
    let text = expand_vars(path).replace('/', "\\");
    let (prefix, rest) = if let Some(rest) = text.strip_prefix("\\\\") {
        ("\\\\".to_string(), rest.to_string())
    } else if text.len() >= 2 && text.as_bytes()[1] == b':' {
        let drive = text[..2].to_string();
        let rest = text[2..].to_string();
        let rooted = rest.starts_with('\\');
        (if rooted { drive + "\\" } else { drive }, rest)
    } else if text.starts_with('\\') {
        ("\\".to_string(), text.clone())
    } else {
        (String::new(), text.clone())
    };
    let mut parts: Vec<&str> = Vec::new();
    for part in rest.split('\\') {
        match part {
            "" | "." => {}
            ".." if parts.last().is_some_and(|&last| last != "..") => {
                parts.pop();
            }
            ".." if !prefix.ends_with('\\') => parts.push(".."),
            ".." => {}
            other => parts.push(other),
        }
    }
    let joined = prefix + &parts.join("\\");
    let joined = if joined.is_empty() { ".".to_string() } else { joined };
    joined.to_lowercase()
}

// --- the rules from config.json ---------------------------------------------------------

struct Rule {
    program: String,        // lower-case file name, e.g. "notepad.exe"
    path: String,           // normalized full path, or "" if the rule names only the file
    title_contains: String, // lower case; "" = any title
}

/// Python's str() of a JSON value, so odd rules are read exactly as before.
fn python_text(value: Option<&Value>) -> String {
    match value {
        None => String::new(),
        Some(Value::String(text)) => text.clone(),
        Some(Value::Null) => "None".into(),
        Some(Value::Bool(true)) => "True".into(),
        Some(Value::Bool(false)) => "False".into(),
        Some(other) => other.to_string(),
    }
}

pub struct Safety {
    pub config_path: PathBuf,
    rules: Vec<Rule>,
    pub elevated: bool,
}

impl Safety {
    /// Read config.json. A broken file is an error: the server then doesn't start.
    pub fn load(config_path: &Path) -> Result<Safety, String> {
        let elevated = running_as_admin();
        if elevated {
            eprintln!("mime: runs as administrator -> refusing all actions");
        }
        let mut safety = Safety { config_path: config_path.to_path_buf(), rules: Vec::new(), elevated };
        if !config_path.exists() {
            return Ok(safety);
        }
        let text = std::fs::read_to_string(config_path).map_err(|error| error.to_string())?;
        let data: Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|error| format!("config.json is not valid JSON: {error}"))?;
        let data = data.as_object().ok_or("config.json must be a JSON object { ... }")?;
        let rules = match data.get("allow") {
            None => Vec::new(),
            Some(Value::Array(rules)) => rules.clone(),
            Some(_) => return Err("\"allow\" in config.json must be a list [ ... ]".into()),
        };
        for rule in &rules {
            let rule = rule.as_object().ok_or("each rule in \"allow\" must be an object { ... }")?;
            let program = python_text(rule.get("program")).trim().to_string();
            if program.is_empty() {
                continue; // a rule must at least name the program
            }
            let path = if program.contains('\\') || program.contains('/') { normal_path(&program) } else { String::new() };
            let name = if path.is_empty() {
                program.to_lowercase()
            } else {
                path.rsplit('\\').next().unwrap_or_default().to_string()
            };
            if is_blocked_program(&name) {
                eprintln!("mime: the rule for {name} is ignored - that program can never be allowed (it could start other programs)");
                continue;
            }
            let title_contains = python_text(rule.get("title_contains")).to_lowercase();
            safety.rules.push(Rule { program: name, path, title_contains });
        }
        Ok(safety)
    }

    pub fn rule_count(&self) -> usize {
        self.rules.len()
    }

    fn matches_rule(&self, hwnd: HWND, program: &str, pid: u32) -> bool {
        if self.rules.is_empty() {
            return false;
        }
        let title = win32::window_text(hwnd).to_lowercase();
        let mut full_path: Option<String> = None;
        for rule in &self.rules {
            if rule.program != program || !title.contains(&rule.title_contains) {
                continue;
            }
            if rule.path.is_empty() {
                return true;
            }
            let path = full_path.get_or_insert_with(|| normal_path(&win32::process_path(pid)));
            if *path == rule.path {
                return true;
            }
        }
        false
    }

    pub fn is_allowed(&self, hwnd: HWND) -> bool {
        if self.elevated || hwnd.0.is_null() || !win32::is_window(hwnd) || !win32::is_top_level(hwnd) {
            return false;
        }
        let pid = win32::process_id(hwnd);
        let program = win32::process_name(pid).to_lowercase();
        if is_blocked_program(&program) || is_office_risky(hwnd) {
            return false; // never, whatever the user allowed
        }
        // Only for windows that passed so far (this looks at every inner window):
        self.matches_rule(hwnd, &program, pid)
            && blocked_inner_program(hwnd).is_none()
            && !has_file_browser(hwnd)
    }

    /// All currently allowed top-level windows, front to back.
    pub fn allowed_windows(&self) -> Vec<HWND> {
        win32::top_level_windows().into_iter().filter(|&hwnd| self.is_allowed(hwnd)).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_compare_the_windows_way() {
        assert_eq!(normal_path(r"C:\Windows\System32\NOTEPAD.EXE"), r"c:\windows\system32\notepad.exe");
        assert_eq!(normal_path("C:/Windows//System32/./x/../notepad.exe"), r"c:\windows\system32\notepad.exe");
        assert_eq!(normal_path(r"C:\..\Windows"), r"c:\windows");
        // SAFETY: tests run in one process; nothing else reads this variable.
        unsafe { std::env::set_var("MIME_TEST_DIR", r"D:\Tools") };
        assert_eq!(normal_path(r"%MIME_TEST_DIR%\app.exe"), r"d:\tools\app.exe");
        assert_eq!(normal_path(r"%NOT_SET_ANYWHERE%\app.exe"), r"%not_set_anywhere%\app.exe");
    }

    #[test]
    fn blocked_programs() {
        assert!(is_blocked_program("CMD.EXE"));
        assert!(is_blocked_program(" explorer.exe "));
        assert!(is_blocked_program("?"));
        assert!(is_blocked_program(""));
        assert!(!is_blocked_program("notepad.exe"));
    }
}
