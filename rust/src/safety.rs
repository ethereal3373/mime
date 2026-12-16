//! safety.rs - WHICH windows the agent may touch (like mime/safety.py).
//!
//! A window is allowed if a rule in config.json allows it, or if the user
//! pressed Ctrl+Alt+F11 while it was in front; and never if:
//!   - its program is on the BLOCKED list (terminals, File Explorer, Claude...),
//!   - one of its inner parts belongs to a blocked program,
//!   - it contains a file browser (Open/Save dialogs),
//!   - it is one of Office's risky windows (macros, dialogs, sign-in),
//!   - Mime runs as administrator,
//!   - the user pressed the stop key (Ctrl+Alt+F12): then nothing is allowed
//!     until they press Resume in Mime's settings window or restart Claude Code.
//!     Until then it stays stopped, also if Mime itself is ended and started
//!     again. A stop by Mime's own guard can't be resumed.
//! The agent can NOT change any of this: there is no tool for it.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, RwLock};

use serde_json::{Map, Value};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Diagnostics::Debug::MessageBeep;
use windows::Win32::UI::Shell::IsUserAnAdmin;
use windows::Win32::UI::WindowsAndMessaging::{
    GA_ROOT, GetAncestor, GetForegroundWindow, MESSAGEBOX_STYLE,
};

use crate::history;
use crate::projects::Projects;
use crate::shortcuts::{self, For, Shortcuts};
use crate::win32;

/// Programs the agent may never use, whatever the user allows (lower case).
/// The same list as BLOCKED_PROGRAMS in mime/safety.py, with the same reasons.
const BLOCKED_PROGRAMS: &[&str] = &[
    // terminals and script hosts: typing a line runs it
    "cmd.exe",
    "powershell.exe",
    "pwsh.exe",
    "powershell_ise.exe",
    "windowsterminal.exe",
    "wt.exe",
    "openconsole.exe",
    "conhost.exe",
    "wsl.exe",
    "wslhost.exe",
    "bash.exe",
    "mintty.exe",
    "putty.exe",
    "python.exe",
    "pythonw.exe",
    "py.exe",
    "pyw.exe",
    "alacritty.exe",
    "wezterm.exe",
    "wezterm-gui.exe",
    "tabby.exe",
    "hyper.exe",
    "conemu.exe",
    "conemu64.exe",
    "cmder.exe",
    "git-bash.exe",
    "mshta.exe",
    "wscript.exe",
    "cscript.exe",
    // Windows' own control centers: they start programs or change the system
    "explorer.exe",
    "taskmgr.exe",
    "regedit.exe",
    "regedt32.exe",
    "mmc.exe",
    "control.exe",
    "rundll32.exe",
    "systemsettings.exe",
    "msconfig.exe",
    "mstsc.exe",
    "sudo.exe",
    "consent.exe",
    "credentialuibroker.exe",
    // Start menu, search box and launchers: typing a name there starts that program
    "searchhost.exe",
    "searchapp.exe",
    "startmenuexperiencehost.exe",
    "shellexperiencehost.exe",
    "powertoys.powerlauncher.exe",
    "microsoft.cmdpal.ui.exe",
    "everything.exe",
    "flow.launcher.exe",
    "wox.exe",
    "keypirinha.exe",
    "keypirinha-x64.exe",
    "listary.exe",
    // process tools with a "run new program" command
    "procexp.exe",
    "procexp64.exe",
    "systeminformer.exe",
    "processhacker.exe",
    // remote help: allowing one could hand the PC to someone else
    "quickassist.exe",
    "msra.exe",
    "anydesk.exe",
    "teamviewer.exe",
    "rustdesk.exe",
    // Claude itself: the agent could answer its own permission prompts
    "claude.exe",
    // editors with a built-in terminal or a "Run" command
    "code.exe",
    "code - insiders.exe",
    "cursor.exe",
    "windsurf.exe",
    "zed.exe",
    "devenv.exe",
    "sublime_text.exe",
    "notepad++.exe",
    "studio64.exe",
    "idea64.exe",
    "pycharm64.exe",
    "webstorm64.exe",
    "phpstorm64.exe",
    "rider64.exe",
    "clion64.exe",
    "goland64.exe",
    "rubymine64.exe",
    "datagrip64.exe",
    "rustrover64.exe",
    // password managers
    "keepass.exe",
    "keepassxc.exe",
    "1password.exe",
    "bitwarden.exe",
    "dashlane.exe",
    "nordpass.exe",
    "enpass.exe",
    "roboform.exe",
    "proton pass.exe",
];

/// The parts File Explorer is built from; Open/Save dialogs contain them too.
const FILE_BROWSER_CLASSES: &[&str] = &[
    "shelldll_defview",
    "address band root",
    "breadcrumb parent",
    "namespacetreecontrol",
    "shelltabwindowclass",
    "duiviewwndclassname",
];

/// Office's own windows Mime never uses (docs/office-spike.md).
const OFFICE_RISKY_CLASSES: &[&str] = &["wndclass_desked_gsk", "nuidialog", "basicembeddedbrowser"];
const OFFICE_RISKY_PREFIX: &str = "bosa_sdm_";

pub const FILE_BROWSER_REFUSAL: &str = "This is an Open/Save dialog (or a window with a file browser inside). From there any program could be started, so Mime never uses it. Ask the user to do this step themselves.";

pub const OFFICE_REFUSAL: &str = "This is one of Office's own windows that Mime never uses: the macro editor, a classic Office dialog (Macros, Font, Find and Replace...), Options with the Trust Center, or a sign-in or account pop-up. Macros can start other programs and sign-ins belong to the user. Work in the document and the ribbon instead, or ask the user to do this step themselves.";

fn stopped_by_user() -> String {
    format!(
        "STOPPED by the user (stop key {} or the preview's STOP button). Only the user can let you go on: {} opens Mime's preview, there \"Settings\", then \"Resume\". Tell them, and don't look for another way.",
        shortcuts::of(For::Stop),
        shortcuts::of(For::Preview)
    )
}

/// The user pressed nothing: an action broke a rule (its own answer says which).
pub const GUARD_REFUSAL: &str = "STOPPED by Mime's own guard, not by the user: an earlier action broke one of its rules (its answer says which). Tell the user. It stays stopped until they restart Claude Code.";

fn no_stop_key() -> String {
    format!(
        "STOPPED: another program on this PC uses Mime's stop key ({}), and without its stop key Mime does nothing. Tell the user: they can choose another one in Mime's settings ({} opens the preview, there \"Settings\", \"Shortcut keys\"). It counts at once.",
        shortcuts::of(For::Stop),
        shortcuts::of(For::Preview)
    )
}

/// Why Mime is stopped. A higher number is never replaced by a lower one.
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
#[repr(u8)]
pub enum Stop {
    /// It isn't.
    No = 0,
    /// The stop key or the STOP button: only this one can be resumed.
    ByUser = 1,
    /// An action broke a rule.
    ByGuard = 2,
    /// The stop key couldn't be registered.
    NoStopKey = 3,
}

/// The short sounds Windows plays (MessageBeep). They never take the focus.
const BEEP_OK: u32 = 0x00;
const BEEP_STOP: u32 = 0x10;
const BEEP_ATTENTION: u32 = 0x30;
const BEEP_REMOVED: u32 = 0x40;

/// Why an action on a window is refused (the words Claude gets).
pub enum Refusal {
    Stopped(String),
    NotAllowed(String),
}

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
    win32::child_windows(hwnd).into_iter().any(|child| {
        FILE_BROWSER_CLASSES.contains(&win32::class_name(child).to_lowercase().as_str())
    })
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

/// Mime's own windows: the preview and the settings.
pub fn is_mimes_own(hwnd: HWND) -> bool {
    win32::process_id(hwnd) == std::process::id()
        || ["MimePreview", "MimeSettings"].contains(&win32::class_name(hwnd).as_str())
}

pub fn running_as_admin() -> bool {
    unsafe { IsUserAnAdmin() }.as_bool()
}

// --- comparing program paths the Windows way ---------------------------------------

/// Replace %NAME%, ${NAME} and $NAME with the environment variable's value,
/// like Python's os.path.expandvars on Windows. Unknown names stay as they are.
pub fn expand_vars(text: &str) -> String {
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
    let joined = if joined.is_empty() {
        ".".to_string()
    } else {
        joined
    };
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

/// (process id, program) of a window. Windows reuses window numbers after a
/// window closes, so a number alone could later point to an unrelated window.
fn window_identity(hwnd: HWND) -> (u32, String) {
    let pid = win32::process_id(hwnd);
    (pid, win32::process_name(pid).to_lowercase())
}

/// Everything config.json allows. It never changes: a change makes a new one
/// and swaps it in, so nobody ever sees half a change.
#[derive(Default)]
pub struct Settings {
    rules: Vec<Rule>,
    /// What the agent may start on the invisible desktop (projects.rs).
    pub projects: Projects,
    /// The user's keys for stop, allow and preview.
    pub shortcuts: Shortcuts,
    /// May Mime ask once a day whether there is a newer version? (updates.rs)
    pub look_for_updates: bool,
    /// No sounds ("sounds": false in the file).
    pub silent: bool,
    /// Entries that were left out, and why.
    pub problems: Vec<String>,
    /// The file couldn't be read (then nothing is allowed).
    pub unreadable: Option<String>,
}

/// The file's text; "" if there is no file.
pub fn read_settings_file(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        read => read.map_err(|error| error.to_string()),
    }
}

pub fn parse(text: &str) -> Result<Map<String, Value>, String> {
    if text.is_empty() {
        return Ok(Map::new());
    }
    match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        Ok(Value::Object(data)) => Ok(data),
        Ok(_) => Err("config.json must be a JSON object { ... }".into()),
        Err(error) => Err(format!("config.json is not valid JSON: {error}")),
    }
}

impl Settings {
    pub fn from_text(text: &str) -> Result<Settings, String> {
        Settings::from_map(&parse(text)?)
    }

    pub fn from_map(data: &Map<String, Value>) -> Result<Settings, String> {
        let projects = Projects::from_config(data)?;
        let mut settings = Settings {
            problems: projects.ignored.clone(),
            projects,
            ..Default::default()
        };
        settings.shortcuts = Shortcuts::from_config(data, &mut settings.problems);
        settings.look_for_updates = data.get("look_for_updates") == Some(&Value::Bool(true)); // anything else: off
        settings.silent = data.get("sounds") == Some(&Value::Bool(false)); // anything else: they are on
        let rules = match data.get("allow") {
            None => Vec::new(),
            Some(Value::Array(rules)) => rules.clone(),
            Some(_) => return Err("\"allow\" in config.json must be a list [ ... ]".into()),
        };
        for rule in &rules {
            let rule = rule
                .as_object()
                .ok_or("each rule in \"allow\" must be an object { ... }")?;
            let program = python_text(rule.get("program")).trim().to_string();
            if program.is_empty() {
                settings
                    .problems
                    .push("a rule in \"allow\" names no program".into());
                continue;
            }
            let path = if program.contains('\\') || program.contains('/') {
                normal_path(&program)
            } else {
                String::new()
            };
            let name = if path.is_empty() {
                program.to_lowercase()
            } else {
                path.rsplit('\\').next().unwrap_or_default().to_string()
            };
            if is_blocked_program(&name) {
                settings.problems.push(format!(
                    "{name} can never be allowed (it could start other programs)"
                ));
                continue;
            }
            let title_contains = python_text(rule.get("title_contains")).to_lowercase();
            settings.rules.push(Rule {
                program: name,
                path,
                title_contains,
            });
        }
        Ok(settings)
    }

    /// For the log: what was left out.
    fn print_problems(&self) {
        for problem in &self.problems {
            eprintln!("mime: ignored in config.json: {problem}");
        }
    }
}

/// Shared by the threads (tool calls and hotkeys): everything that can change
/// while Mime runs is behind a lock or is an atomic (safe across threads) flag.
pub struct Safety {
    pub config_path: PathBuf,
    /// What counts now. Read it with settings().
    now: RwLock<Arc<Settings>>,
    /// The file's text these settings came from. Held while they change.
    loaded: Mutex<String>,
    pub elevated: bool,
    /// A `Stop`. Only resume() ever clears it.
    stopped: AtomicU8,
    /// Windows allowed with Ctrl+Alt+F11: window number -> (process id, program).
    hotkey_allowed: Mutex<HashMap<isize, (u32, String)>>,
    /// What happened when the hotkeys were registered (for the log).
    pub hotkey_status: Mutex<String>,
    /// Things to do when stopped (put moved windows back).
    on_stop: Mutex<Vec<Box<dyn Fn() + Send>>>,
}

impl Safety {
    /// Read config.json. A broken file is an error: the server then doesn't start.
    pub fn load(config_path: &Path) -> Result<Safety, String> {
        let elevated = running_as_admin();
        if elevated {
            eprintln!("mime: runs as administrator -> refusing all actions");
        }
        let text = read_settings_file(config_path)?;
        let settings = Settings::from_text(&text)?;
        settings.print_problems();
        shortcuts::set(settings.shortcuts);
        Ok(Safety {
            config_path: config_path.to_path_buf(),
            now: RwLock::new(Arc::new(settings)),
            loaded: Mutex::new(text),
            elevated,
            stopped: AtomicU8::new(Stop::No as u8),
            hotkey_allowed: Mutex::new(HashMap::new()),
            hotkey_status: Mutex::new("not started".into()),
            on_stop: Mutex::new(Vec::new()),
        })
    }

    /// What counts right now. Ask again for every decision: it can change.
    pub fn settings(&self) -> Arc<Settings> {
        Arc::clone(&self.now.read().unwrap_or_else(|p| p.into_inner()))
    }

    fn set(&self, settings: Settings) {
        shortcuts::set(settings.shortcuts);
        *self.now.write().unwrap_or_else(|p| p.into_inner()) = Arc::new(settings);
    }

    /// The text these settings came from (for the settings window).
    pub fn settings_text(&self) -> String {
        self.loaded
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .clone()
    }

    /// For settings.rs: `make` gets the text of the last read file, and gives
    /// the new text and settings (None: nothing changes). One at a time.
    pub fn replace_settings(
        &self,
        make: impl FnOnce(&str) -> Result<Option<(String, Settings)>, String>,
    ) -> Result<(), String> {
        let mut loaded = self.loaded.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((text, settings)) = make(&loaded)? {
            self.set(settings);
            *loaded = text;
        }
        Ok(())
    }

    /// Read the file again, for a server that takes over from another session's:
    /// the user may have changed settings there. If it can't be read, nothing is
    /// allowed (the old settings may hold something the user removed).
    pub fn reload(&self) {
        let mut loaded = self.loaded.lock().unwrap_or_else(|p| p.into_inner());
        let read = read_settings_file(&self.config_path).and_then(|text| {
            if text == *loaded {
                Ok(None)
            } else {
                Settings::from_text(&text).map(|settings| Some((text, settings)))
            }
        });
        match read {
            Ok(None) => {}
            Ok(Some((text, settings))) => {
                settings.print_problems();
                self.set(settings);
                *loaded = text;
            }
            Err(error) => {
                eprintln!("mime: the settings can't be read, so nothing is allowed: {error}");
                self.set(Settings {
                    unreadable: Some(error),
                    ..Default::default()
                });
            }
        }
    }

    pub fn rule_count(&self) -> usize {
        self.settings().rules.len()
    }

    fn matches_rule(&self, hwnd: HWND, program: &str, pid: u32) -> bool {
        let settings = self.settings();
        if settings.rules.is_empty() {
            return false;
        }
        let title = win32::window_text(hwnd).to_lowercase();
        let mut full_path: Option<String> = None;
        for rule in &settings.rules {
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

    pub fn why_stopped(&self) -> Stop {
        match self.stopped.load(Ordering::SeqCst) {
            0 => Stop::No,
            1 => Stop::ByUser,
            2 => Stop::ByGuard,
            _ => Stop::NoStopKey,
        }
    }

    pub fn is_stopped(&self) -> bool {
        self.why_stopped() != Stop::No
    }

    fn set_stopped(&self, why: Stop) {
        self.stopped.fetch_max(why as u8, Ordering::SeqCst);
    }

    /// The stop key failed to register: without it Mime must not act at all.
    pub fn refuse_everything(&self) {
        self.set_stopped(Stop::NoStopKey);
    }

    /// The user chose another stop key, and it works. (If they had stopped Mime
    /// before, or the guard had, that still counts.)
    pub fn stop_key_works(&self) {
        let was = self.stopped.compare_exchange(
            Stop::NoStopKey as u8,
            Stop::No as u8,
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
        if was.is_ok() {
            self.recall_stop();
        }
    }

    fn hotkey_allowed(&self) -> std::sync::MutexGuard<'_, HashMap<isize, (u32, String)>> {
        self.hotkey_allowed
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    pub fn is_allowed(&self, hwnd: HWND) -> bool {
        if self.is_stopped()
            || self.elevated
            || hwnd.0.is_null()
            || !win32::is_window(hwnd)
            || !win32::is_top_level(hwnd)
        {
            return false;
        }
        let (_, program) = window_identity(hwnd);
        if is_blocked_program(&program) || is_office_risky(hwnd) {
            return false; // never, whatever the user allowed
        }
        if is_mimes_own(hwnd) {
            return false; // its buttons are for the user only
        }
        // Only for windows that passed so far (the last two look at every inner window):
        self.knows(hwnd) && blocked_inner_program(hwnd).is_none() && !has_file_browser(hwnd)
    }

    /// Did the user allow this window, with a rule or with Ctrl+Alt+F11?
    pub fn knows(&self, hwnd: HWND) -> bool {
        let (pid, program) = window_identity(hwnd);
        let mut allowed = false;
        {
            let mut by_hotkey = self.hotkey_allowed();
            if let Some(identity) = by_hotkey.get(&(hwnd.0 as isize)) {
                if *identity == (pid, program.clone()) {
                    allowed = true;
                } else {
                    by_hotkey.remove(&(hwnd.0 as isize)); // the number now belongs to another window
                }
            }
        }
        allowed || self.matches_rule(hwnd, &program, pid)
    }

    /// The windows allowed with Ctrl+Alt+F11 that are still there: (number, program).
    pub fn hotkey_windows(&self) -> Vec<(isize, String)> {
        let mut by_hotkey = self.hotkey_allowed();
        by_hotkey.retain(|&number, identity| {
            window_identity(win32::window_of(number as i64)) == *identity
        });
        let mut found: Vec<(isize, String)> = by_hotkey
            .iter()
            .map(|(number, (_, program))| (*number, program.clone()))
            .collect();
        found.sort_by(|a, b| (&a.1, a.0).cmp(&(&b.1, b.0)));
        found
    }

    /// Take back what Ctrl+Alt+F11 allowed.
    pub fn forget_window(&self, number: isize) {
        self.hotkey_allowed().remove(&number);
    }

    /// May the agent act on this window now? If not, says why.
    pub fn check(&self, hwnd: HWND) -> Result<(), Refusal> {
        if self.is_stopped() {
            return Err(Refusal::Stopped(self.stopped_refusal()));
        }
        if self.elevated {
            return Err(Refusal::NotAllowed(ADMIN_REFUSAL.into()));
        }
        if !self.is_allowed(hwnd) {
            let exists = !hwnd.0.is_null() && win32::is_window(hwnd);
            if exists && has_file_browser(hwnd) {
                return Err(Refusal::NotAllowed(FILE_BROWSER_REFUSAL.into()));
            }
            if exists && is_office_risky(hwnd) {
                return Err(Refusal::NotAllowed(OFFICE_REFUSAL.into()));
            }
            return Err(Refusal::NotAllowed(format!(
                "Window {} is not allowed (or no longer exists). Only the user can allow windows.",
                win32::id_of(hwnd)
            )));
        }
        Ok(())
    }

    /// All currently allowed top-level windows, front to back.
    pub fn allowed_windows(&self) -> Vec<HWND> {
        if self.is_stopped() {
            return Vec::new();
        }
        win32::top_level_windows()
            .into_iter()
            .filter(|&hwnd| self.is_allowed(hwnd))
            .collect()
    }

    // --- what the hotkeys do ------------------------------------------------------------

    /// Ctrl+Alt+F12: refuse everything from now on, until the user resumes.
    pub fn stop(&self, reason: &str) {
        self.set_stopped(Stop::ByUser);
        self.remember_stop();
        match self.why_stopped() {
            Stop::ByGuard => history::note_user("Mime stopped itself"),
            _ => history::note_user("You pressed stop"),
        }
        self.beep(BEEP_STOP);
        eprintln!("mime: STOPPED {reason}");
        for action in self
            .on_stop
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
        {
            action();
        }
    }

    /// Stop because an action broke a rule.
    pub fn stop_by_guard(&self) {
        self.set_stopped(Stop::ByGuard);
        self.stop("because the guard caught a rule break");
    }

    /// The user's Resume button. Nothing else calls this; there is no tool for it.
    pub fn resume(&self) -> Result<(), String> {
        if self.why_stopped() != Stop::ByUser {
            return Err("This stop can't be resumed here. Restart Claude Code.".into());
        }
        match std::fs::remove_file(self.stop_file()) {
            Err(error) if error.kind() != std::io::ErrorKind::NotFound => {
                return Err(format!("Mime can't resume: {error}"));
            }
            _ => {}
        }
        // (not if the guard stopped Mime in this very moment)
        let _ = self.stopped.compare_exchange(
            Stop::ByUser as u8,
            Stop::No as u8,
            Ordering::SeqCst,
            Ordering::SeqCst,
        );
        history::note_user("You pressed Resume");
        self.beep(BEEP_OK);
        eprintln!("mime: resumed by the user");
        Ok(())
    }

    /// Where a stop is remembered, next to the config file.
    fn stop_file(&self) -> PathBuf {
        self.config_path.with_extension("stopped.json")
    }

    /// Claude Code starts Mime again by itself if it was ended. The stop must not
    /// be forgotten then, so it is written down, with the Claude Code it belongs to.
    fn remember_stop(&self) {
        let Some((pid, started)) = win32::host().filter(|_| self.config_path.exists()) else {
            return;
        };
        let text = serde_json::json!({"why": self.why_stopped() as u8, "claude_pid": pid, "claude_started": started}).to_string();
        if let Err(error) = std::fs::write(self.stop_file(), text) {
            eprintln!("mime: can't remember the stop: {error}");
        }
    }

    /// At the start (or when taking over): still stopped? A stop lasts as long as
    /// the Claude Code it happened in. True if so.
    pub fn recall_stop(&self) -> bool {
        let Ok(text) = std::fs::read_to_string(self.stop_file()) else {
            return false;
        };
        let data: Value = serde_json::from_str(&text).unwrap_or_default();
        let pid = data["claude_pid"].as_u64().unwrap_or(0) as u32;
        if data["claude_started"]
            .as_u64()
            .is_none_or(|started| win32::started_at(pid) != Some(started))
        {
            let _ = std::fs::remove_file(self.stop_file());
            return false;
        }
        self.set_stopped(if data["why"] == Stop::ByUser as u8 {
            Stop::ByUser
        } else {
            Stop::ByGuard
        });
        true
    }

    /// What every action answers once Mime is stopped.
    pub fn stopped_refusal(&self) -> String {
        match self.why_stopped() {
            Stop::ByGuard => GUARD_REFUSAL.into(),
            Stop::NoStopKey => no_stop_key(),
            _ => stopped_by_user(),
        }
    }

    /// Run `action` whenever Mime is stopped (the stop key or a rule break).
    pub fn when_stopped(&self, action: impl Fn() + Send + 'static) {
        self.on_stop
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .push(Box::new(action));
    }

    /// Ctrl+Alt+F11: allow the window that is in front now, or remove it again.
    pub fn toggle_front_window(&self) {
        let front = unsafe { GetForegroundWindow() };
        let hwnd = unsafe { GetAncestor(front, GA_ROOT) };
        self.toggle_window(hwnd);
    }

    /// What Ctrl+Alt+F11 does with one window (separate, so the tests can use it).
    pub fn toggle_window(&self, hwnd: HWND) {
        if hwnd.0.is_null() {
            return;
        }
        let identity = window_identity(hwnd);
        let office = is_office_risky(hwnd);
        if self.elevated
            || is_mimes_own(hwnd)
            || is_blocked_program(&identity.1)
            || blocked_inner_program(hwnd).is_some()
            || has_file_browser(hwnd)
            || office
        {
            self.beep(BEEP_STOP); // refused: this window can never be allowed
            let why = if self.elevated {
                "(running as administrator)"
            } else if is_mimes_own(hwnd) {
                "(it is Mime's own: only for the user)"
            } else if office {
                "(it is an Office macro, dialog or sign-in window)"
            } else {
                "(its program could start other programs)"
            };
            eprintln!("mime: that window can't be allowed {why}");
            return;
        }
        let mut by_hotkey = self.hotkey_allowed();
        let key = hwnd.0 as isize;
        if by_hotkey.get(&key) == Some(&identity) {
            by_hotkey.remove(&key);
            self.beep(BEEP_REMOVED);
        } else {
            by_hotkey.insert(key, identity);
            self.beep(BEEP_OK);
        }
    }

    // --- noticing rules nobody expected ----------------------------------------------------

    /// Where the rules of the last start are remembered, next to the config file.
    fn seen_rules_path(&self) -> PathBuf {
        let stem = self
            .config_path
            .file_stem()
            .map(|s| s.to_string_lossy().into_owned())
            .unwrap_or_default();
        self.config_path
            .with_file_name(format!("{stem}.seen-rules.json"))
    }

    /// Everything that is allowed now, as short descriptions.
    pub fn rule_descriptions(&self) -> std::collections::BTreeSet<String> {
        let settings = self.settings();
        settings
            .rules
            .iter()
            .map(|rule| {
                let base = if rule.path.is_empty() {
                    &rule.program
                } else {
                    &rule.path
                };
                if rule.title_contains.is_empty() {
                    base.clone()
                } else {
                    format!("{base} (title contains \"{}\")", rule.title_contains)
                }
            })
            .chain(settings.projects.descriptions())
            .collect()
    }

    /// Allow rules that weren't there at the last start, as short descriptions.
    /// The leading server calls this at start: if the list isn't empty it beeps
    /// and tells the agent to tell the user, so a rule that someone or something
    /// else added gets noticed. No remembered list yet counts as "all new".
    /// remember=false only looks (for the setup check).
    pub fn new_rules_since_last_start(&self, remember: bool) -> Vec<String> {
        let now = self.rule_descriptions();
        let path = self.seen_rules_path();
        let seen: HashSet<String> = std::fs::read_to_string(&path)
            .ok()
            .and_then(|text| serde_json::from_str::<Value>(&text).ok())
            .and_then(|data| data.get("rules").and_then(Value::as_array).cloned())
            .map(|list| {
                list.iter()
                    .filter_map(Value::as_str)
                    .map(String::from)
                    .collect()
            })
            .unwrap_or_default();
        let remembered = serde_json::to_string_pretty(&serde_json::json!({"rules": now}))
            .unwrap_or_default()
            + "\n";
        if remember {
            if let Err(error) = std::fs::write(&path, remembered) {
                eprintln!("mime: can't remember the rules: {error}");
            }
        }
        now.into_iter()
            .filter(|rule| !seen.contains(rule))
            .collect()
    }

    /// Not if the user turned the sounds off (or the tests did, with MIME_SILENT).
    fn beep(&self, kind: u32) {
        if !self.settings().silent && std::env::var_os("MIME_SILENT").is_none() {
            let _ = unsafe { MessageBeep(MESSAGEBOX_STYLE(kind)) };
        }
    }

    pub fn beep_attention(&self) {
        self.beep(BEEP_ATTENTION);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths_compare_the_windows_way() {
        assert_eq!(
            normal_path(r"C:\Windows\System32\NOTEPAD.EXE"),
            r"c:\windows\system32\notepad.exe"
        );
        assert_eq!(
            normal_path("C:/Windows//System32/./x/../notepad.exe"),
            r"c:\windows\system32\notepad.exe"
        );
        assert_eq!(normal_path(r"C:\..\Windows"), r"c:\windows");
        // SAFETY: tests run in one process; nothing else reads this variable.
        unsafe { std::env::set_var("MIME_TEST_DIR", r"D:\Tools") };
        assert_eq!(normal_path(r"%MIME_TEST_DIR%\app.exe"), r"d:\tools\app.exe");
        assert_eq!(
            normal_path(r"%NOT_SET_ANYWHERE%\app.exe"),
            r"%not_set_anywhere%\app.exe"
        );
    }

    /// Ctrl+Alt+F11 and the stop key, on real windows: the Notepad test window
    /// (scratch/test.txt, if open) and the taskbar (File Explorer: blocked).
    #[test]
    fn hotkey_allow_and_stop() {
        use windows::Win32::UI::WindowsAndMessaging::FindWindowW;
        use windows::core::w;
        let safety = Safety::load(Path::new("no-such-config.json")).expect("no file = no rules");
        if let Ok(taskbar) = unsafe { FindWindowW(w!("Shell_TrayWnd"), None) } {
            safety.toggle_window(taskbar); // refused: plays the "refused" sound
            assert!(
                !safety.is_allowed(taskbar),
                "the taskbar (File Explorer) can never be allowed"
            );
        }
        let notepad = win32::top_level_windows().into_iter().find(|&h| {
            win32::class_name(h) == "Notepad" && win32::window_text(h).contains("test.txt")
        });
        let Some(notepad) = notepad else {
            eprintln!("Notepad test window not open: skipping the allow part");
            return;
        };
        assert!(
            !safety.is_allowed(notepad),
            "no rule, no hotkey: not allowed"
        );
        safety.toggle_window(notepad);
        assert!(safety.is_allowed(notepad), "Ctrl+Alt+F11 allows it");
        assert!(safety.check(notepad).is_ok());
        safety.toggle_window(notepad);
        assert!(!safety.is_allowed(notepad), "pressed again: removed");
        safety.toggle_window(notepad);
        safety.refuse_everything(); // what the stop key does (without the sound)
        assert!(
            !safety.is_allowed(notepad),
            "after stop: nothing is allowed"
        );
        assert!(safety.allowed_windows().is_empty());
        assert!(matches!(safety.check(notepad), Err(Refusal::Stopped(_))));
    }

    #[test]
    fn a_stop_outlives_mime_but_not_claude_code() {
        let folder = std::env::temp_dir().join(format!("mime-stop-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let config = folder.join("config.json");
        std::fs::write(&config, "{}").unwrap();
        let start = || {
            let safety = Safety::load(&config).unwrap();
            let recalled = safety.recall_stop();
            (safety, recalled)
        };
        let (first, recalled) = start();
        assert!(!recalled && !first.is_stopped() && first.resume().is_err());
        first.stop("by the test");
        let (second, recalled) = start(); // Mime was ended and started again
        assert!(recalled && second.why_stopped() == Stop::ByUser);
        second.resume().unwrap();
        assert!(!second.is_stopped() && !start().1, "resumed for good");

        second.stop_by_guard();
        assert!(second.resume().is_err() && second.is_stopped());
        second.stop("by the user, afterwards");
        let (third, recalled) = start();
        assert!(
            recalled && third.why_stopped() == Stop::ByGuard,
            "still the guard's stop"
        );
        assert_eq!(third.stopped_refusal(), GUARD_REFUSAL);

        // Claude Code was restarted: the one in the file is gone.
        let file = config.with_extension("stopped.json");
        let text = std::fs::read_to_string(&file).unwrap();
        let (_, started) = win32::host().expect("cargo started this test");
        std::fs::write(
            &file,
            text.replace(&started.to_string(), &(started - 1).to_string()),
        )
        .unwrap();
        assert!(!start().1 && !file.exists());
        std::fs::remove_dir_all(&folder).unwrap();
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
