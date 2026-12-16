//! commands - "would this command open a window on the user's screen?"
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
//!
//!   shell.rs   splits a command line into commands and words
//!   files.rs   does a script, project or program open windows?
//!   this file  goes through the commands, and answers

mod files;
mod shell;

use std::collections::HashMap;
use std::path::{Path, PathBuf};

use serde_json::{Value, json};

use crate::projects::Projects;

const FINE: &str = "mime: ok";
/// Commands in commands in commands (`cmd /c bash -c ...`) are followed this deep.
const DEEPEST: u32 = 4;

/// The hook's answer: `{}` (go on) or a refusal with the reason for Claude.
pub fn hook_answer(projects: &Projects, command: &str, folder: &str, tool: &str) -> Value {
    let Some(found) = opens_window(projects, command, folder, tool != "PowerShell") else {
        return json!({});
    };
    let reason = format!(
        "Mime: this would open a window on the user's screen ({}). {} If it opens no window, or the user \
         asked for it on their own screen, repeat the command with `# {FINE}` at the end.",
        found.why, found.instead
    );
    json!({"hookSpecificOutput": {
        "hookEventName": "PreToolUse",
        "permissionDecision": "deny",
        "permissionDecisionReason": reason,
    }})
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
    look.command_line(command)
}

/// What is known so far while reading a command line from left to right.
struct Look<'a> {
    projects: &'a Projects,
    bash: bool,
    folder: PathBuf,
    /// Variables set earlier in the same command line.
    known: HashMap<String, String>,
    /// SDL_VIDEODRIVER=dummy: pygame and SDL open no window.
    no_video: bool,
    depth: u32,
}

/// What one word at the beginning of a command means.
enum Step {
    /// Nothing is started here.
    Done,
    /// Only a prefix (`time`, `NAME=value`): the rest is the command.
    GoOn(Vec<String>),
    /// This is the answer.
    Answer(Option<Found>),
}

impl Look<'_> {
    fn command_line(&mut self, text: &str) -> Option<Found> {
        if self.depth == DEEPEST {
            return None;
        }
        self.depth += 1;
        let commands = shell::commands(text, self.bash);
        let found = commands.into_iter().find_map(|words| self.command(words));
        self.depth -= 1;
        found
    }

    /// One simple command, e.g. `cd game` or `"C:\Godot.exe" --path .`.
    fn command(&mut self, words: Vec<String>) -> Option<Found> {
        if self.sets_variable(&words) {
            return None;
        }
        let mut words: Vec<String> = words.iter().map(|word| self.filled_in(word)).collect();
        loop {
            let (first, rest) = words.split_first()?;
            match self.step(first, rest) {
                Step::Done => return None,
                Step::GoOn(rest) => words = rest,
                Step::Answer(found) => return found,
            }
        }
    }

    /// PowerShell: `$name = "value"` or `$name="value"`.
    fn sets_variable(&mut self, words: &[String]) -> bool {
        let Some(name) = words.first().and_then(|word| word.strip_prefix('$')) else {
            return false;
        };
        let (name, value) = match (name.split_once('='), words) {
            (None, [_, equals, value, ..]) if equals == "=" => (name, value.as_str()),
            (Some((name, "")), [_, value, ..]) if !self.bash => (name, value.as_str()),
            (Some((name, value)), _) if !self.bash => (name, value),
            _ => return false,
        };
        let value = self.filled_in(value);
        self.remember(name, value);
        true
    }

    fn step(&mut self, first: &str, rest: &[String]) -> Step {
        let without_options = |words: &[String]| -> Vec<String> {
            let is_option = |word: &&String| word.starts_with('-');
            words.iter().skip_while(is_option).cloned().collect()
        };
        match stem(first).as_str() {
            "cd" | "pushd" | "chdir" | "set-location" | "sl" => {
                let is_option =
                    |word: &str| word.starts_with('-') || word.eq_ignore_ascii_case("/d");
                if let Some(target) = rest.iter().find(|word| !is_option(word)) {
                    self.folder = self.place(target);
                }
                Step::Done
            }
            "do" | "then" | "else" | "if" | "while" | "!" | "{" | "}" | "time" | "nohup"
            | "exec" | "command" | "env" | "winpty" | "export" | "call" | "." => {
                Step::GoOn(rest.to_vec())
            }
            "timeout" => {
                let is_time = |word: &&String| {
                    word.starts_with(|c: char| c == '-' || c == '/' || c.is_ascii_digit())
                };
                Step::GoOn(rest.iter().skip_while(is_time).cloned().collect())
            }
            "npx" => Step::GoOn(without_options(rest)),
            "uv" | "poetry" | "pipenv" if rest.first().is_some_and(|word| word == "run") => {
                let mut words = without_options(&rest[1..]);
                if words.first().is_some_and(|word| word.ends_with(".py")) {
                    words.insert(0, "python".into());
                }
                Step::GoOn(words)
            }
            "cmd" => self.inner(rest, &["/c", "//c", "/k", "//k"], self.bash),
            "bash" | "sh" => self.inner(rest, &["-c", "-lc"], self.bash),
            "powershell" | "pwsh" => self.inner(rest, &["-command", "-c"], false),
            "start" | "start-process" | "saps" | "invoke-item" | "ii" | "explorer" => {
                let words = shell::opened(rest);
                match words.first() {
                    None => Step::Done,
                    Some(target) if is_web_page(target) => {
                        Step::Answer(self.inside(&words).then(web_page))
                    }
                    Some(_) => Step::GoOn(words),
                }
            }
            name => match first.split_once('=') {
                // NAME=value before the program
                Some((variable, value)) if is_variable(variable) => {
                    self.remember(variable, value.to_string());
                    Step::GoOn(rest.to_vec())
                }
                _ => Step::Answer(self.program(first, name, rest)),
            },
        }
    }

    /// A command line inside this one, after one of these options.
    fn inner(&mut self, words: &[String], options: &[&str], bash: bool) -> Step {
        let Some(text) = shell::after(words, options) else {
            return Step::Done;
        };
        let before = std::mem::replace(&mut self.bash, bash);
        let found = self.command_line(&text);
        self.bash = before;
        Step::Answer(found)
    }

    // --- variables and places -----------------------------------------------------------------

    fn remember(&mut self, name: &str, value: String) {
        let name = name.to_lowercase();
        let name = name.strip_prefix("env:").unwrap_or(&name);
        self.no_video |= name == "sdl_videodriver" && value == "dummy";
        self.known.insert(name.into(), value);
    }

    fn value_of(&self, name: &str) -> Option<String> {
        if let Some(value) = self.known.get(&name.to_lowercase()) {
            return Some(value.clone());
        }
        match name {
            "" => None,
            "HOME" => std::env::var("USERPROFILE").ok(),
            _ => std::env::var(name).ok(),
        }
    }

    /// $NAME, ${NAME}, $env:NAME and %NAME% replaced, if known.
    fn filled_in(&self, word: &str) -> String {
        let mut text = String::new();
        let mut rest = word;
        while let Some(at) = rest.find(['$', '%']) {
            text.push_str(&rest[..at]);
            let (sign, after) = rest[at..].split_at(1);
            let found = variable_name(sign, after)
                .and_then(|(name, end)| Some((self.value_of(name)?, end)));
            match found {
                Some((value, end)) => {
                    text.push_str(&value);
                    rest = end;
                }
                None => {
                    text.push_str(sign);
                    rest = after;
                }
            }
        }
        text + rest
    }

    /// A word as a place on the disk, seen from the current folder.
    fn place(&self, word: &str) -> PathBuf {
        let text = word.replace('/', "\\");
        if let Some(rest) = text.strip_prefix("~\\") {
            let home = std::env::var("USERPROFILE").unwrap_or_default();
            return PathBuf::from(home).join(rest);
        }
        // Git Bash writes C:\ as /c/
        let mut letters = text.chars();
        if let (true, Some('\\'), Some(drive), None | Some('\\')) =
            (self.bash, letters.next(), letters.next(), letters.next())
            && drive.is_ascii_alphabetic()
        {
            return PathBuf::from(format!("{drive}:\\{}", letters.as_str()));
        }
        self.folder.join(text)
    }

    /// Is this about a project the user allowed?
    fn inside(&self, words: &[String]) -> bool {
        let is_there = |word: &String| {
            let place = word.trim_start_matches("file:///");
            word.contains(['/', '\\']) && self.projects.holds(&self.place(place))
        };
        self.projects.holds(&self.folder) || words.iter().any(is_there)
    }

    // --- programs ----------------------------------------------------------------------------------

    fn program(&self, first: &str, name: &str, arguments: &[String]) -> Option<Found> {
        if !self.inside(&[first.to_string()]) && !self.inside(arguments) {
            return None;
        }
        let listed = self.projects.listed(first);
        if name.contains("godot") {
            return self.godot(listed.map(|(path, _)| path).as_deref(), arguments);
        }
        if is_python(name) {
            return self.python(listed.map(|(path, _)| path), arguments);
        }
        match (name, arguments.first().map(String::as_str)) {
            ("cargo", Some("run" | "r")) => {
                let why = format!("the project uses {}", files::cargo_windows(&self.folder)?);
                return Some(build_first(&why, "cargo build", "target\\debug"));
            }
            ("dotnet", Some("run" | "watch")) => {
                let why = format!("{} project", files::dotnet_windows(&self.folder)?);
                return Some(build_first(&why, "dotnet build", "bin\\Debug"));
            }
            ("npm" | "pnpm" | "yarn", Some(_)) => {
                let starts =
                    has(arguments, &["start", "dev"]) && !has(arguments, &["install", "add", "i"]);
                return (starts && files::uses_electron(&self.folder)).then(electron);
            }
            ("electron", _) => return Some(electron()),
            _ => {}
        }
        self.exe(first, listed, arguments)
    }

    fn godot(&self, path: Option<&Path>, arguments: &[String]) -> Option<Found> {
        if has(arguments, &["--headless", "--version", "--help", "-h"]) {
            return None;
        }
        let mut found = self.start_it("Godot", path, arguments);
        found.instead += " For exports and scripts that need no window, add --headless.";
        Some(found)
    }

    fn python(&self, path: Option<PathBuf>, arguments: &[String]) -> Option<Found> {
        let script = self.python_script(arguments)?;
        if self.no_video {
            return None;
        }
        let package = files::python_windows(&script)?;
        let why = format!("{} uses {package}", file_name(&script));
        let path = path.or_else(|| Some(self.projects.listed("python.exe")?.0));
        // (-u: what it prints arrives at once)
        let mut with_u = arguments.to_vec();
        if !arguments.iter().any(|word| word == "-u") {
            with_u.insert(0, "-u".into());
        }
        Some(self.start_it(&why, path.as_deref(), &with_u))
    }

    /// The script python runs: `game.py`, or `-m game`. None for -c, pytest...
    fn python_script(&self, arguments: &[String]) -> Option<PathBuf> {
        let mut words = arguments.iter();
        while let Some(word) = words.next() {
            let choices = match word.as_str() {
                "-c" | "-" => return None,
                "-X" | "-W" => {
                    words.next();
                    continue;
                }
                "-m" => {
                    let module = self.folder.join(words.next()?.replace('.', "\\"));
                    [module.with_extension("py"), module.join("__main__.py")]
                }
                option if option.starts_with('-') => continue,
                script => [self.place(script), self.place(script).join("__main__.py")],
            };
            return choices.into_iter().find(|path| path.is_file());
        }
        None
    }

    /// A program by its path, e.g. ./build/game.exe, or one the user listed.
    fn exe(
        &self,
        first: &str,
        listed: Option<(PathBuf, bool)>,
        arguments: &[String],
    ) -> Option<Found> {
        let only_prints = ["--version", "--help", "-h", "/?"];
        if arguments.len() == 1 && has(arguments, &only_prints) {
            return None;
        }
        let path = match listed {
            Some((path, true)) => {
                // (built on Chrome)
                let quiet = arguments.iter().any(|word| word.starts_with("--headless"));
                let found = || self.start_it(&file_name(&path), Some(&path), arguments);
                return (!quiet).then(found);
            }
            Some((path, false)) => path,
            None => {
                let choices = [self.place(first), self.place(&format!("{first}.exe"))];
                choices.into_iter().find(|path| {
                    let kind = path.extension().unwrap_or_default();
                    kind.eq_ignore_ascii_case("exe") && path.is_file() && self.projects.holds(path)
                })?
            }
        };
        files::is_window_program(&path)
            .then(|| self.start_it(&file_name(&path), Some(&path), arguments))
    }

    /// "Use start_program", with an example for exactly this.
    fn start_it(&self, why: &str, program: Option<&Path>, arguments: &[String]) -> Found {
        let folder = match self.projects.holds(&self.folder) {
            true => self.folder.display().to_string(),
            false => "<the project's folder>".into(),
        };
        let program = match program {
            Some(path) => path.display().to_string(),
            None => "<its full path; the user must have listed it in \"project_programs\">".into(),
        };
        let example = json!({"program": program, "folder": folder, "arguments": arguments});
        Found {
            why: why.into(),
            instead: format!("Use Mime's start_program instead, e.g. {example}."),
        }
    }
}

fn build_first(why: &str, build: &str, place: &str) -> Found {
    Found {
        why: why.into(),
        instead: format!(
            "Run `{build}` here, then start the .exe it made (in {place}) with Mime's start_program."
        ),
    }
}

fn electron() -> Found {
    Found {
        why: "an Electron app".into(),
        instead: "Start node_modules\\electron\\dist\\electron.exe with Mime's start_program and the arguments [\".\"]. The \
                  user must have listed it in \"project_programs\" as {\"program\": ..., \"chromium\": true}."
            .into(),
    }
}

fn web_page() -> Found {
    Found {
        why: "a page in the user's browser".into(),
        instead:
            "Start Chrome or Edge with start_program instead, with --app=<address> and its own \
                  --user-data-dir (see the skill run-hidden)."
                .into(),
    }
}

fn is_web_page(target: &str) -> bool {
    let target = target.to_lowercase();
    let begins = ["http://", "https://"]
        .iter()
        .any(|kind| target.starts_with(kind));
    begins || [".html", ".htm"].iter().any(|kind| target.ends_with(kind))
}

/// Is one of these among the arguments?
fn has(arguments: &[String], wanted: &[&str]) -> bool {
    let is_wanted = |word: &String| wanted.contains(&word.to_lowercase().as_str());
    arguments.iter().any(is_wanted)
}

fn is_variable(name: &str) -> bool {
    !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

/// The name of a variable after its sign, and what comes after it. `after`: "NAME/x",
/// "{NAME}/x" or "env:NAME/x" after "$", "NAME%/x" after "%".
fn variable_name<'a>(sign: &str, after: &'a str) -> Option<(&'a str, &'a str)> {
    let in_braces = after.strip_prefix('{').filter(|_| sign == "$");
    let body = in_braces.unwrap_or(after);
    let body = body.strip_prefix("env:").unwrap_or(body);
    let length = body
        .find(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
        .unwrap_or(body.len());
    let (name, rest) = body.split_at(length);
    let rest = match (sign, in_braces) {
        ("%", _) => rest.strip_prefix('%')?,
        (_, Some(_)) => rest.strip_prefix('}')?,
        _ => rest,
    };
    Some((name, rest))
}

/// "C:/Godot/Godot.exe" -> "godot"
fn stem(word: &str) -> String {
    let word = word.to_lowercase();
    let name = word.rsplit(['/', '\\']).next().unwrap_or_default();
    match name {
        "" => word, // ("/": no name at all)
        _ => name.strip_suffix(".exe").unwrap_or(name).to_string(),
    }
}

fn file_name(path: &Path) -> String {
    let name = path.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

fn is_python(name: &str) -> bool {
    let is_version = |c: char| c.is_ascii_digit() || c == '.';
    ["python", "pythonw", "py", "pyw"].contains(&name.trim_end_matches(is_version))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        assert_eq!(stem("C:/Godot/Godot_v4.exe"), "godot_v4");
        assert_eq!(stem("/"), "/");
        assert!(is_python("python3.13") && is_python("py") && !is_python("pytest"));
        assert!(is_web_page("HTTPS://x") && is_web_page("a.HTML") && !is_web_page("a.exe"));
    }

    #[test]
    fn variables_and_places() {
        let look = Look {
            projects: &Projects::default(),
            bash: true,
            folder: PathBuf::from(r"C:\work"),
            known: HashMap::from([("game".to_string(), "a.exe".to_string())]),
            no_video: false,
            depth: 0,
        };
        for (word, wanted) in [
            ("$GAME", "a.exe"),
            ("${game}x", "a.exex"),
            ("$env:GAME/1", "a.exe/1"),
            ("%GAME%", "a.exe"),
            ("100%", "100%"),
            ("$", "$"),
            ("${game", "${game"),
            ("$NOT_SET_ANYWHERE", "$NOT_SET_ANYWHERE"),
            ("è$GAMEè", "èa.exeè"),
        ] {
            assert_eq!(look.filled_in(word), wanted);
        }
        for (word, wanted) in [
            ("game/a.exe", r"C:\work\game\a.exe"),
            ("/c/games/a.exe", r"c:\games\a.exe"),
            ("/c", r"c:\"),
            (r"D:\a.exe", r"D:\a.exe"),
        ] {
            assert_eq!(look.place(word), PathBuf::from(wanted), "{word}");
        }
    }

    #[test]
    fn nonsense() {
        const PIECES: &[&str] = &[
            "cd ",
            "cmd /c ",
            "bash -c ",
            "powershell -c ",
            "start ",
            "timeout 5 ",
            "npx ",
            "uv run ",
            "python ",
            "-m ",
            "godot ",
            "cargo run ",
            "dotnet run ",
            "npm start ",
            "electron ",
            "$x = ",
            "$x",
            "${x",
            "%x%",
            "%",
            "$",
            "NAME=1 ",
            "=",
            "\"",
            "'",
            "/c/",
            "~/",
            "..",
            "\\",
            "a.py ",
            "a.exe ",
            "http://x ",
            "&& ",
            "\n",
            "é",
            " ",
        ];
        let home = std::env::temp_dir().display().to_string();
        let data = json!({"project_folders": [home]});
        let settings = crate::config::Settings::from_text(&data.to_string()).unwrap();
        assert!(!settings.projects.is_empty(), "{:?}", settings.problems);
        let mut random = crate::nonsense::Random::new(11);
        for _ in 0..3_000 {
            let command = random.text(PIECES, 10);
            let tool = *random.one(&["Bash", "PowerShell"]);
            let answer = hook_answer(&settings.projects, &command, &home, tool);
            assert!(answer.is_object(), "{command:?}");
            let fine = format!("{command} # {FINE}");
            assert_eq!(
                hook_answer(&settings.projects, &fine, &home, tool),
                json!({})
            );
        }
    }
}
