//! commands.rs - "would this command open a window on the user's screen?"
//!
//! Claude Code asks this before every Bash or PowerShell command (a "hook", see
//! hooks/hooks.json). If the answer is yes, the command doesn't run and Claude
//! is told to use start_program instead. It is a reminder at the right moment,
//! not a wall: Claude can repeat the command with `# mime: ok` at its end when
//! it opens no window after all, or when the user wants it on their screen.
//!
//! It looks only at commands in project folders the user allowed, and only
//! reads files there (and the programs the user listed). Nothing is run, sent
//! or kept. It can't see everything: a script that starts a script that starts
//! a game gets through. When in doubt it says nothing.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::projects::Projects;

const FINE: &str = "mime: ok";

/// Python packages that open windows.
const PYTHON_WINDOWS: &[&str] = &[
    "tkinter",
    "customtkinter",
    "ttkbootstrap",
    "pysimplegui",
    "turtle",
    "pygame",
    "pyglet",
    "arcade",
    "ursina",
    "panda3d",
    "direct",
    "pyray",
    "raylib",
    "glfw",
    "moderngl_window",
    "kivy",
    "pyqt5",
    "pyqt6",
    "pyside2",
    "pyside6",
    "wx",
    "dearpygui",
    "flet",
    "webview",
    "pgzrun",
];
/// Rust packages that open windows.
const CARGO_WINDOWS: &[&str] = &[
    "bevy",
    "macroquad",
    "miniquad",
    "ggez",
    "winit",
    "eframe",
    "iced",
    "raylib",
    "sdl2",
    "sdl3",
    "minifb",
    "piston_window",
    "tauri",
    "slint",
    "gtk",
    "gtk4",
    "fltk",
    "druid",
    "glutin",
    "speedy2d",
    "notan",
    "comfy",
];
/// What a program contains if it opens windows although it is a "console" program.
const WINDOW_CALLS: &[&[u8]] = &[
    b"CreateWindowExW",
    b"CreateWindowExA",
    b"SDL_CreateWindow",
    b"glfwCreateWindow",
];

/// The hook's answer: `{}` (go on) or a refusal with the reason for Claude.
pub fn hook_answer(projects: &Projects, command: &str, folder: &str, tool: &str) -> Value {
    match opens_window(projects, command, folder, tool != "PowerShell") {
        None => json!({}),
        Some(found) => json!({"hookSpecificOutput": {
            "hookEventName": "PreToolUse",
            "permissionDecision": "deny",
            "permissionDecisionReason": format!(
                "Mime: this would open a window on the user's screen ({}). {} If it opens no window, or the user \
                 asked for it on their own screen, repeat the command with `# {FINE}` at the end.",
                found.why, found.instead),
        }}),
    }
}

struct Found {
    why: String,
    instead: String,
}

fn opens_window(projects: &Projects, command: &str, folder: &str, bash: bool) -> Option<Found> {
    if projects.is_empty() || command.contains(FINE) {
        return None;
    }
    let mut look = Look {
        projects,
        bash,
        folder: PathBuf::from(folder),
        known: HashMap::new(),
        no_video: false,
        depth: 0,
    };
    look.command(command)
}

/// What is known so far while reading a command from left to right.
struct Look<'a> {
    projects: &'a Projects,
    bash: bool,
    folder: PathBuf,
    /// Variables set earlier in the same command.
    known: HashMap<String, String>,
    /// SDL_VIDEODRIVER=dummy: pygame and SDL open no window.
    no_video: bool,
    depth: u32,
}

impl Look<'_> {
    fn command(&mut self, text: &str) -> Option<Found> {
        self.depth += 1;
        let found = if self.depth > 4 {
            None
        } else {
            parts(text, self.bash)
                .into_iter()
                .find_map(|words| self.part(words))
        };
        self.depth -= 1;
        found
    }

    /// One simple command, e.g. `cd game` or `"C:\Godot.exe" --path .`.
    fn part(&mut self, words: Vec<String>) -> Option<Found> {
        // PowerShell: $name = "value"
        if let [name, equals, value, ..] = &words[..] {
            if let (Some(name), "=") = (name.strip_prefix('$'), equals.as_str()) {
                let value = self.filled_in(value);
                self.remember(name, value);
                return None;
            }
        }
        // ...or $name="value", without spaces
        if let Some((name, value)) = words[0]
            .strip_prefix('$')
            .and_then(|word| word.split_once('='))
            .filter(|_| !self.bash)
        {
            let value = self.filled_in(if value.is_empty() {
                words.get(1).map_or("", String::as_str)
            } else {
                value
            });
            self.remember(name, value);
            return None;
        }
        let mut words: Vec<String> = words.iter().map(|word| self.filled_in(word)).collect();
        loop {
            let first = words.first()?.clone();
            let name = stem(&first);
            let rest = words[1..].to_vec();
            match name.as_str() {
                "cd" | "pushd" | "chdir" | "set-location" | "sl" => {
                    let target = rest
                        .iter()
                        .find(|word| !word.starts_with('-') && !word.eq_ignore_ascii_case("/d"))?;
                    self.folder = self.place(target);
                    return None;
                }
                "do" | "then" | "else" | "if" | "while" | "!" | "{" | "}" | "time" | "nohup"
                | "exec" | "command" | "env" | "winpty" | "export" | "call" | "." => words = rest,
                "timeout" => {
                    words = rest
                        .into_iter()
                        .skip_while(|word| {
                            word.starts_with(['-', '/'])
                                || word.starts_with(|c: char| c.is_ascii_digit())
                        })
                        .collect()
                }
                "uv" | "poetry" | "pipenv" if rest.first().is_some_and(|word| word == "run") => {
                    words = rest[1..]
                        .iter()
                        .skip_while(|word| word.starts_with('-'))
                        .cloned()
                        .collect();
                    if words.first().is_some_and(|word| word.ends_with(".py")) {
                        words.insert(0, "python".into());
                    }
                }
                "npx" => {
                    words = rest
                        .into_iter()
                        .skip_while(|word| word.starts_with('-'))
                        .collect()
                }
                "cmd" => return self.command(&after(&rest, &["/c", "//c", "/k", "//k"])?),
                "bash" | "sh" => return self.command(&after(&rest, &["-c", "-lc"])?),
                "powershell" | "pwsh" => {
                    let inner = after(&rest, &["-command", "-c"])?;
                    let before = std::mem::replace(&mut self.bash, false);
                    let found = self.command(&inner);
                    self.bash = before;
                    return found;
                }
                "start" | "start-process" | "saps" | "invoke-item" | "ii" | "explorer" => {
                    words = opened(rest);
                    let target = words.first()?.to_lowercase();
                    let page = target.starts_with("http://")
                        || target.starts_with("https://")
                        || [".html", ".htm"].iter().any(|kind| target.ends_with(kind));
                    if page {
                        return self.inside(&words).then(|| Found {
                            why: "a page in the user's browser".into(),
                            instead: "Start Chrome or Edge with start_program instead, with --app=<address> and its own \
                                      --user-data-dir (see the skill run-hidden)."
                                .into(),
                        });
                    }
                }
                _ => match first.split_once('=') {
                    // NAME=value before the program
                    Some((name, value))
                        if !name.is_empty()
                            && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') =>
                    {
                        self.remember(name, value.to_string());
                        words = rest;
                    }
                    _ => return self.program(&first, &name, &rest),
                },
            }
        }
    }

    fn remember(&mut self, name: &str, value: String) {
        let name = name.to_lowercase();
        let name = name.strip_prefix("env:").unwrap_or(&name);
        self.no_video |= name == "sdl_videodriver" && value == "dummy";
        self.known.insert(name.into(), value);
    }

    /// $NAME, ${NAME}, $env:NAME and %NAME% replaced, if known.
    fn filled_in(&self, word: &str) -> String {
        let mut text = String::new();
        let mut rest = word;
        while let Some(at) = rest.find(['$', '%']) {
            text.push_str(&rest[..at]);
            let (sign, after) = (&rest[at..at + 1], &rest[at + 1..]);
            let braces = sign == "$" && after.starts_with('{');
            let body = if braces { &after[1..] } else { after };
            let body_name = body.strip_prefix("env:").unwrap_or(body);
            let length = body_name
                .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
                .unwrap_or(body_name.len());
            let (name, mut tail) = body_name.split_at(length);
            let closed = match (sign, braces) {
                ("%", _) => tail.strip_prefix('%'),
                (_, true) => tail.strip_prefix('}'),
                _ => Some(tail),
            };
            let value = self
                .known
                .get(&name.to_lowercase())
                .cloned()
                .or_else(|| match name {
                    "" => None,
                    "HOME" => std::env::var("USERPROFILE").ok(),
                    _ => std::env::var(name).ok(),
                });
            match (closed, value) {
                (Some(end), Some(value)) => {
                    text.push_str(&value);
                    tail = end;
                    rest = tail;
                }
                _ => {
                    text.push_str(sign);
                    rest = after;
                }
            }
        }
        text + rest
    }

    /// A word as a place on the disk, seen from the current folder.
    fn place(&self, word: &str) -> PathBuf {
        let mut text = word.replace('/', "\\");
        if let Some(rest) = text.strip_prefix("~\\") {
            text = format!(
                "{}\\{rest}",
                std::env::var("USERPROFILE").unwrap_or_default()
            );
        }
        // Git Bash writes C:\ as /c/
        let letters: Vec<char> = text.chars().take(3).collect();
        if self.bash
            && letters.len() >= 2
            && letters[0] == '\\'
            && letters[1].is_ascii_alphabetic()
            && letters.get(2).is_none_or(|c| *c == '\\')
        {
            text = format!("{}:\\{}", letters[1], text.get(3..).unwrap_or_default());
        }
        self.folder.join(text)
    }

    /// Is this about a project the user allowed?
    fn inside(&self, words: &[String]) -> bool {
        self.projects.holds(&self.folder)
            || words.iter().any(|word| {
                word.contains(['/', '\\'])
                    && self
                        .projects
                        .holds(&self.place(word.trim_start_matches("file:///")))
            })
    }

    fn program(&self, first: &str, name: &str, arguments: &[String]) -> Option<Found> {
        let mut all = vec![first.to_string()];
        all.extend_from_slice(arguments);
        if !self.inside(&all) {
            return None;
        }
        let has = |wanted: &[&str]| {
            arguments
                .iter()
                .any(|word| wanted.contains(&word.to_lowercase().as_str()))
        };
        let listed = self.projects.listed(first);

        if name.contains("godot") {
            let quiet = has(&["--headless", "--version", "--help", "-h"]);
            return (!quiet).then(|| {
                self.start_it(
                    "Godot",
                    listed.as_ref().map(|(path, _)| path.as_path()),
                    arguments,
                    &[],
                    "For exports and scripts that need no window, add --headless.",
                )
            });
        }
        if is_python(name) {
            let script = self.python_script(arguments)?;
            let package = if self.no_video {
                None
            } else {
                imports_windows(&script)
            }?;
            let path = listed
                .map(|(path, _)| path)
                .or_else(|| self.projects.listed("python.exe").map(|(path, _)| path));
            return Some(self.start_it(
                &format!("{} uses {package}", file_name(&script)),
                path.as_deref(),
                arguments,
                &["-u"],
                "",
            ));
        }
        match (name, arguments.first().map(String::as_str)) {
            ("cargo", Some("run" | "r")) => {
                let package = mentions(&self.folder, "Cargo.toml", |text| {
                    text.lines().map(str::trim).find_map(|line| {
                        let name = line
                            .split(['=', '.', ' '])
                            .next()
                            .unwrap_or_default()
                            .trim_matches('"');
                        CARGO_WINDOWS
                            .iter()
                            .find(|package| **package == name)
                            .map(|package| package.to_string())
                    })
                })?;
                return Some(self.build_first(
                    &format!("the project uses {package}"),
                    "cargo build",
                    "target\\debug",
                ));
            }
            ("dotnet", Some("run" | "watch")) => {
                let kind = project_file(&self.folder, "csproj")?;
                return Some(self.build_first(
                    &format!("{kind} project"),
                    "dotnet build",
                    "bin\\Debug",
                ));
            }
            ("npm" | "pnpm" | "yarn", Some(_)) => {
                let starts = has(&["start", "dev"]) && !has(&["install", "add", "i"]);
                let electron = starts
                    && mentions(&self.folder, "package.json", |text| {
                        text.contains("\"electron\"").then(|| "electron".into())
                    })
                    .is_some();
                return electron.then(|| self.electron());
            }
            ("electron", _) => return Some(self.electron()),
            _ => {}
        }
        if let Some((path, chromium)) = &listed {
            if *chromium {
                let quiet = arguments
                    .iter()
                    .any(|word| word.starts_with("--headless") || word == "--version");
                return (!quiet)
                    .then(|| self.start_it(&file_name(path), Some(path), arguments, &[], ""));
            }
        }
        // A program by its path, e.g. ./build/game.exe (asked for its version, it only prints)
        if arguments.len() == 1 && has(&["--version", "--help", "-h", "/?"]) {
            return None;
        }
        let path = match listed {
            Some((path, _)) => path,
            None => [self.place(first), self.place(&format!("{first}.exe"))]
                .into_iter()
                .find(|path| {
                    path.extension()
                        .is_some_and(|kind| kind.eq_ignore_ascii_case("exe"))
                        && path.is_file()
                        && self.projects.holds(path)
                })?,
        };
        is_window_program(&path)
            .then(|| self.start_it(&file_name(&path), Some(&path), arguments, &[], ""))
    }

    /// The script python runs: `game.py`, or `-m game`. None for -c, pytest...
    fn python_script(&self, arguments: &[String]) -> Option<PathBuf> {
        let mut words = arguments.iter();
        while let Some(word) = words.next() {
            match word.as_str() {
                "-c" | "-" => return None,
                "-m" => {
                    let module = self.folder.join(words.next()?.replace('.', "\\"));
                    return [module.with_extension("py"), module.join("__main__.py")]
                        .into_iter()
                        .find(|path| path.is_file());
                }
                "-X" | "-W" => {
                    words.next();
                }
                option if option.starts_with('-') => {}
                script => {
                    let path = self.place(script);
                    return if path.is_dir() {
                        Some(path.join("__main__.py"))
                    } else {
                        Some(path)
                    }
                    .filter(|path| path.is_file());
                }
            }
        }
        None
    }

    fn start_it(
        &self,
        why: &str,
        program: Option<&Path>,
        arguments: &[String],
        extra: &[&str],
        more: &str,
    ) -> Found {
        let folder = if self.projects.holds(&self.folder) {
            self.folder.display().to_string()
        } else {
            "<the project's folder>".into()
        };
        let mut words: Vec<&str> = extra
            .iter()
            .copied()
            .filter(|word| !arguments.iter().any(|own| own == word))
            .collect();
        words.extend(arguments.iter().map(String::as_str));
        let program = program.map_or_else(
            || "<its full path; the user must have listed it in \"project_programs\">".to_string(),
            |path| path.display().to_string(),
        );
        let example = json!({"program": program, "folder": folder, "arguments": words});
        Found {
            why: why.into(),
            instead: format!("Use Mime's start_program instead, e.g. {example}. {more}")
                .trim_end()
                .into(),
        }
    }

    fn build_first(&self, why: &str, build: &str, place: &str) -> Found {
        Found {
            why: why.into(),
            instead: format!(
                "Run `{build}` here, then start the .exe it made (in {place}) with Mime's start_program."
            ),
        }
    }

    fn electron(&self) -> Found {
        Found {
            why: "an Electron app".into(),
            instead: "Start node_modules\\electron\\dist\\electron.exe with Mime's start_program and the arguments [\".\"]. The \
                      user must have listed it in \"project_programs\" as {\"program\": ..., \"chromium\": true}."
                .into(),
        }
    }
}

// --- reading a command line ------------------------------------------------------------------

/// The simple commands in a command line, each as its words. Quotes are
/// removed; comments, redirections and here-documents (text, not commands)
/// are left out.
fn parts(text: &str, bash: bool) -> Vec<Vec<String>> {
    let letters: Vec<char> = text.chars().collect();
    let mut all: Vec<Vec<String>> = vec![Vec::new()];
    let mut word: Option<String> = None;
    let mut here_documents: Vec<String> = Vec::new();
    let mut at = 0;
    fn end_word(word: &mut Option<String>, all: &mut [Vec<String>]) {
        if let (Some(word), Some(last)) = (word.take(), all.last_mut()) {
            last.push(word);
        }
    }
    while at < letters.len() {
        let letter = letters[at];
        let next = letters.get(at + 1).copied();
        at += 1;
        match letter {
            // PowerShell's here-string: @' ... '@
            '@' if !bash && word.is_none() && matches!(next, Some('\'' | '"')) => {
                let close = ['\n', next.unwrap_or('"'), '@'];
                let end = (at..letters.len())
                    .find(|&i| letters[i..].starts_with(&close))
                    .unwrap_or(letters.len());
                word = Some(letters[(at + 1).min(end)..end].iter().collect());
                at = (end + 3).min(letters.len());
            }
            '\'' | '"' => {
                let word = word.get_or_insert_default();
                while at < letters.len() && letters[at] != letter {
                    let escape = if bash { '\\' } else { '`' };
                    if letter == '"'
                        && letters[at] == escape
                        && matches!(letters.get(at + 1), Some('"' | '$' | '\\' | '`'))
                    {
                        at += 1;
                    }
                    word.push(letters[at]);
                    at += 1;
                }
                at += 1;
            }
            '\\' if bash
                && matches!(next, Some(' ' | '"' | '\'' | '\\' | '(' | ')' | '&' | '\n')) =>
            {
                if next != Some('\n') {
                    word.get_or_insert_default().extend(next);
                }
                at += 1;
            }
            '`' if !bash && next == Some('\n') => at += 1,
            '#' if word.is_none() => {
                while at < letters.len() && letters[at] != '\n' {
                    at += 1;
                }
            }
            '<' if bash && next == Some('<') && letters.get(at + 1) != Some(&'<') => {
                end_word(&mut word, &mut all);
                at += 1;
                while matches!(letters.get(at), Some('-' | ' ' | '\'' | '"' | '\\')) {
                    at += 1;
                }
                let start = at;
                while letters
                    .get(at)
                    .is_some_and(|c| c.is_alphanumeric() || *c == '_')
                {
                    at += 1;
                }
                here_documents.push(letters[start..at].iter().collect());
                if matches!(letters.get(at), Some('\'' | '"')) {
                    at += 1;
                }
            }
            '<' | '>' => {
                end_word(&mut word, &mut all);
                if letters.get(at) == Some(&'&') {
                    at += 1; // 2>&1
                }
            }
            '\n' => {
                end_word(&mut word, &mut all);
                for end in here_documents.drain(..) {
                    while at < letters.len() {
                        let stop = (at..letters.len())
                            .find(|&i| letters[i] == '\n')
                            .unwrap_or(letters.len());
                        let line: String = letters[at..stop].iter().collect();
                        at = (stop + 1).min(letters.len());
                        if line.trim() == end {
                            break;
                        }
                    }
                }
                all.push(Vec::new());
            }
            '&' if next == Some('>') => {} // &> file
            ';' | '|' | '&' | '(' | ')' => {
                end_word(&mut word, &mut all);
                all.push(Vec::new());
            }
            letter if letter.is_whitespace() => end_word(&mut word, &mut all),
            letter => word.get_or_insert_default().push(letter),
        }
    }
    end_word(&mut word, &mut all);
    all.retain(|words| !words.is_empty());
    all
}

/// The text after one of these options, e.g. what `cmd /c` runs.
fn after(words: &[String], options: &[&str]) -> Option<String> {
    let at = words
        .iter()
        .position(|word| options.contains(&word.to_lowercase().as_str()))?;
    Some(match &words[at + 1..] {
        [one] => one.clone(),
        more => more
            .iter()
            .map(|word| {
                if word.contains(' ') || word.is_empty() {
                    format!("\"{word}\"")
                } else {
                    word.clone()
                }
            })
            .collect::<Vec<_>>()
            .join(" "),
    })
}

/// What `start` or `Start-Process` opens, with its arguments.
fn opened(words: Vec<String>) -> Vec<String> {
    let mut result = Vec::new();
    let mut words = words.into_iter();
    while let Some(word) = words.next() {
        let lower = word.to_lowercase();
        let named = [
            "-workingdirectory",
            "-windowstyle",
            "-verb",
            "-redirectstandardoutput",
            "-redirectstandarderror",
        ];
        if named.contains(&lower.as_str()) {
            words.next();
        } else if [
            "-filepath",
            "-argumentlist",
            "-args",
            "-passthru",
            "-wait",
            "-nonewwindow",
            "-path",
            "/b",
            "/wait",
            "/min",
            "/max",
            "//b",
        ]
        .contains(&lower.as_str())
            || (word.is_empty() && result.is_empty())
        {
            // an option of start itself, or its empty window title
        } else {
            result.extend(
                word.split(',')
                    .filter(|piece| !piece.is_empty())
                    .map(String::from),
            ); // -ArgumentList a,b
        }
    }
    result
}

/// "C:/Godot/Godot.exe" -> "godot"
fn stem(word: &str) -> String {
    let name = word
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default()
        .to_lowercase();
    if name.is_empty() {
        word.to_lowercase()
    } else {
        name.strip_suffix(".exe").unwrap_or(&name).to_string()
    }
}

fn file_name(path: &Path) -> String {
    path.file_name()
        .unwrap_or_default()
        .to_string_lossy()
        .into_owned()
}

fn is_python(name: &str) -> bool {
    ["python", "pythonw", "py", "pyw"]
        .contains(&name.trim_end_matches(|c: char| c.is_ascii_digit() || c == '.'))
}

// --- looking into files ------------------------------------------------------------------------

/// The package that opens windows, if this script or the project's own files it
/// imports use one.
fn imports_windows(script: &Path) -> Option<String> {
    let folder = script.parent()?.to_path_buf();
    let mut waiting = vec![script.to_path_buf()];
    let mut seen: HashSet<PathBuf> = HashSet::new();
    while let Some(file) = waiting.pop() {
        if seen.len() >= 60 || !seen.insert(file.clone()) {
            continue;
        }
        let Some(text) = small_text(&file) else {
            continue;
        };
        for line in text.lines().map(str::trim) {
            let mut own_files: Vec<&str> = Vec::new(); // from package import file
            let modules: Vec<&str> = if let Some(list) = line.strip_prefix("import ") {
                list.split(',')
                    .filter_map(|item| item.split_whitespace().next())
                    .collect()
            } else if let Some(from) = line.strip_prefix("from ") {
                let (module, names) = from.split_once(" import ").unwrap_or((from, ""));
                own_files = names
                    .split([',', '(', ')'])
                    .filter_map(|name| name.split_whitespace().next())
                    .collect();
                vec![module.trim()]
            } else {
                continue;
            };
            for module in modules {
                let first = module
                    .trim_start_matches('.')
                    .split('.')
                    .next()
                    .unwrap_or_default()
                    .trim_end_matches(';');
                if PYTHON_WINDOWS.contains(&first.to_lowercase().as_str()) {
                    return Some(first.to_string());
                }
                let near = if module.starts_with('.') {
                    file.parent().unwrap_or(&folder)
                } else {
                    &folder
                };
                let own = near.join(module.trim_start_matches('.').replace('.', "\\"));
                let files = own_files
                    .iter()
                    .map(|name| own.join(name).with_extension("py"));
                waiting.extend(
                    files
                        .chain([own.with_extension("py"), own.join("__init__.py")])
                        .filter(|path| path.is_file()),
                );
            }
        }
    }
    None
}

fn small_text(path: &Path) -> Option<String> {
    let small =
        std::fs::metadata(path).is_ok_and(|about| about.is_file() && about.len() < 1_000_000);
    small
        .then(|| std::fs::read(path).ok())
        .flatten()
        .map(|bytes| String::from_utf8_lossy(&bytes).into_owned())
}

/// Look into the project file `name`, here or in a folder above (at most 4 up).
fn mentions(folder: &Path, name: &str, find: impl Fn(&str) -> Option<String>) -> Option<String> {
    let file = folder
        .ancestors()
        .take(5)
        .map(|place| place.join(name))
        .find(|file| file.is_file())?;
    find(&small_text(&file)?)
}

/// What kind of window program a C# project makes, if any.
fn project_file(folder: &Path, extension: &str) -> Option<String> {
    let files = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|entry| entry.path());
    files
        .filter(|path| path.extension().is_some_and(|kind| kind == extension))
        .find_map(|path| {
            let text = small_text(&path)?.to_lowercase();
            [
                ("usewpf>true", "a WPF"),
                ("usewindowsforms>true", "a Windows Forms"),
                ("monogame", "a MonoGame"),
                ("raylib", "a Raylib"),
                ("avalonia", "an Avalonia"),
                (">winexe<", "a window"),
            ]
            .iter()
            .find(|(sign, _)| text.contains(sign))
            .map(|(_, kind)| kind.to_string())
        })
}

/// True if an .exe opens windows: Windows' own mark in the file ("GUI
/// program"), or a console program that contains a call to open one.
fn is_window_program(path: &Path) -> bool {
    use std::io::Read;
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut bytes = Vec::new();
    if file.by_ref().take(4096).read_to_end(&mut bytes).is_err() {
        return false;
    }
    let number = |at: usize, length: usize| {
        bytes.get(at..at + length).map(|b| {
            b.iter()
                .rev()
                .fold(0usize, |sum, &byte| sum << 8 | byte as usize)
        })
    };
    let subsystem = number(0x3C, 4).and_then(|header| number(header + 24 + 68, 2));
    match subsystem {
        Some(2) => true,
        Some(3) if file.metadata().is_ok_and(|about| about.len() < 100_000_000) => {
            file.read_to_end(&mut bytes).is_ok()
                && WINDOW_CALLS
                    .iter()
                    .any(|call| bytes.windows(call.len()).any(|part| part == *call))
        }
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn words(text: &str, bash: bool) -> Vec<String> {
        parts(text, bash)
            .into_iter()
            .map(|words| words.join("|"))
            .collect()
    }

    #[test]
    fn command_lines_are_split() {
        assert_eq!(
            words("cd game && ./a.exe --x 2>&1 | head -3; b &", true),
            ["cd|game", "./a.exe|--x|2|1", "head|-3", "b"]
        );
        assert_eq!(
            words(r#""C:/My Games/Godot.exe" --path "a b" # godot"#, true),
            ["C:/My Games/Godot.exe|--path|a b"]
        );
        assert_eq!(
            words(r"C:\\games\\a.exe my\ file", true),
            [r"C:\games\a.exe|my file"]
        );
        assert_eq!(
            words(r#"& "C:\games\a.exe" -x"#, false),
            [r"C:\games\a.exe|-x"]
        );
        assert_eq!(
            words("cat > a.md <<'EOF'\ngodot --path .\nEOF\necho done", true),
            ["cat|a.md", "echo|done"],
            "text is not a command"
        );
        assert_eq!(
            words("git commit -m @'\ngodot.exe\n'@\nls", false),
            ["git|commit|-m|\ngodot.exe", "ls"]
        );
        assert!(words("\"not closed", true).len() == 1 && words("", true).is_empty());
    }

    #[test]
    fn small_helpers() {
        assert_eq!(stem("C:/Godot/Godot_v4.exe"), "godot_v4");
        assert!(is_python("python3.13") && is_python("py") && !is_python("pytest"));
        let list = |text: &str| text.split(' ').map(String::from).collect::<Vec<_>>();
        assert_eq!(
            opened(list("-FilePath a.exe -ArgumentList --x,y -Wait")),
            ["a.exe", "--x", "y"]
        );
        assert_eq!(
            opened(list(" game.exe")),
            ["game.exe"],
            "start \"\" game.exe"
        );
        assert_eq!(
            after(&list("/d /c start a.exe"), &["/c"]).as_deref(),
            Some("start a.exe")
        );
    }
}
