//! config.rs - the settings file, config.json: what is in it, and what that means.
//!
//! Every part of Mime asks `Settings`. Nothing else reads the file's entries, so
//! they can't mean one thing here and another there. settings.rs changes the file.
//!
//! An entry that is wrong never makes Mime allow MORE than the user meant: a wrong
//! rule is left out, and the setup check says so.

use std::collections::BTreeSet;
use std::path::Path;

use serde_json::{Map, Value};

use crate::projects::Projects;
use crate::safety::is_blocked_program;
use crate::shortcuts::Shortcuts;

/// Which windows a rule allows.
pub struct Rule {
    /// The program's file name in lower case, e.g. "notepad.exe".
    pub program: String,
    /// Its full path, as `normal_path` writes it; "" if the rule names only the file.
    pub path: String,
    /// In lower case; "" = any title.
    pub title_contains: String,
}

impl Rule {
    /// From an entry of "allow"; an error says what is wrong with it.
    fn read(entry: &Map<String, Value>) -> Result<Rule, String> {
        let program = match entry.get("program") {
            Some(Value::String(text)) if !text.trim().is_empty() => text.trim(),
            _ => return Err("a rule in \"allow\" names no program".into()),
        };
        let title_contains = match entry.get("title_contains") {
            None => String::new(),
            Some(Value::String(text)) => text.to_lowercase(),
            // (not "any title": the user meant to limit it)
            Some(_) => {
                return Err(format!(
                    "the rule for {program}: title_contains must be a text in \"\""
                ));
            }
        };
        let path = if program.contains(['\\', '/']) {
            normal_path(program)
        } else {
            String::new()
        };
        let name = match path.rsplit('\\').next() {
            Some(name) if !name.is_empty() => name.to_string(),
            _ => program.to_lowercase(),
        };
        if is_blocked_program(&name) {
            return Err(format!(
                "{name} can never be allowed (it could start other programs)"
            ));
        }
        Ok(Rule {
            program: name,
            path,
            title_contains,
        })
    }

    /// For people: "notepad.exe (title contains "notes")".
    pub fn describe(&self) -> String {
        let program = if self.path.is_empty() {
            &self.program
        } else {
            &self.path
        };
        if self.title_contains.is_empty() {
            program.clone()
        } else {
            format!("{program} (title contains \"{}\")", self.title_contains)
        }
    }
}

/// When the preview opens by itself.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Preview {
    /// When a window goes to the agent's screen.
    #[default]
    WhenUsed,
    AtStart,
    /// Never: only with its shortcut.
    ByShortcut,
}

impl Preview {
    pub const ALL: [Preview; 3] = [Preview::WhenUsed, Preview::AtStart, Preview::ByShortcut];

    /// As written in the file.
    pub fn in_file(self) -> &'static str {
        match self {
            Preview::WhenUsed => "when_used",
            Preview::AtStart => "at_start",
            Preview::ByShortcut => "hotkey_only",
        }
    }
}

/// Everything in config.json. It never changes: a change makes a new one and swaps
/// it in, so nobody ever sees half a change.
#[derive(Default)]
pub struct Settings {
    pub rules: Vec<Rule>,
    /// What the agent may start on the invisible desktop (projects.rs).
    pub projects: Projects,
    /// The user's keys for stop, allow and preview.
    pub shortcuts: Shortcuts,
    pub preview: Preview,
    /// The agent's own screen, e.g. "\\\\.\\DISPLAY3"; "" = the virtual one, if there is one.
    pub agent_monitor: String,
    /// May Mime ask once a day whether there is a newer version? (updates.rs)
    pub look_for_updates: bool,
    /// No sounds.
    pub silent: bool,
    /// Entries that were left out, and why.
    pub problems: Vec<String>,
    /// The file couldn't be read (then nothing is allowed).
    pub unreadable: Option<String>,
}

/// The file's text; "" if there is no file.
pub fn read_file(path: &Path) -> Result<String, String> {
    match std::fs::read_to_string(path) {
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(String::new()),
        read => read.map_err(|error| error.to_string()),
    }
}

/// The file's entries. (Some editors, and Windows PowerShell, put an invisible mark
/// at the beginning of a text file.)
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
        let mut problems = projects.ignored.clone();
        let shortcuts = Shortcuts::from_config(data, &mut problems);
        let entries = match data.get("allow") {
            None => &Vec::new(),
            Some(Value::Array(entries)) => entries,
            Some(_) => return Err("\"allow\" in config.json must be a list [ ... ]".into()),
        };
        let mut rules = Vec::new();
        for entry in entries {
            let entry = entry
                .as_object()
                .ok_or("each rule in \"allow\" must be an object { ... }")?;
            match Rule::read(entry) {
                Ok(rule) => rules.push(rule),
                Err(problem) => problems.push(problem),
            }
        }
        let preview = read_preview(data.get("preview")).unwrap_or_else(|problem| {
            problems.push(problem);
            Preview::default()
        });
        let agent_monitor = match data.get("agent_monitor") {
            None => String::new(),
            Some(Value::String(name)) => name.trim().to_string(),
            Some(_) => {
                problems.push("agent_monitor must be a text in \"\"".into());
                String::new()
            }
        };
        Ok(Settings {
            rules,
            projects,
            shortcuts,
            preview,
            agent_monitor,
            look_for_updates: data.get("look_for_updates") == Some(&Value::Bool(true)), // anything else: off
            silent: data.get("sounds") == Some(&Value::Bool(false)), // anything else: they are on
            problems,
            unreadable: None,
        })
    }

    /// Everything that is allowed, as short descriptions.
    pub fn descriptions(&self) -> BTreeSet<String> {
        let rules = self.rules.iter().map(Rule::describe);
        rules.chain(self.projects.descriptions()).collect()
    }

    /// For the log: what was left out.
    pub fn print_problems(&self) {
        for problem in &self.problems {
            eprintln!("mime: ignored in config.json: {problem}");
        }
    }
}

fn read_preview(value: Option<&Value>) -> Result<Preview, String> {
    let Some(value) = value else {
        return Ok(Preview::default());
    };
    let text = value.as_str().map(|text| text.trim().to_lowercase());
    Preview::ALL
        .into_iter()
        .find(|choice| text.as_deref() == Some(choice.in_file()))
        .ok_or_else(|| {
            format!("preview is {value}: it must be \"when_used\", \"at_start\" or \"hotkey_only\"")
        })
}

// --- comparing program paths the Windows way ---------------------------------------

/// Replace %NAME% with that environment variable's value. Unknown names stay.
pub fn expand_variables(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some((before, after)) = rest.split_once('%') {
        out.push_str(before);
        let Some((name, next)) = after.split_once('%') else {
            return out + "%" + after;
        };
        match std::env::var(name) {
            Ok(value) if !name.is_empty() => out.push_str(&value),
            _ => out.push_str(&format!("%{name}%")),
        }
        rest = next;
    }
    out + rest
}

/// Lower case, one kind of slash, no "." or ".." or doubled slashes, variables
/// expanded: two paths that name the same file come out equal.
pub fn normal_path(path: &str) -> String {
    let text = expand_variables(path).replace('/', "\\");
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

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn settings(data: Value) -> Settings {
        Settings::from_text(&data.to_string()).unwrap()
    }

    fn rules(allow: Value) -> Vec<String> {
        settings(json!({ "allow": allow }))
            .rules
            .iter()
            .map(Rule::describe)
            .collect()
    }

    #[test]
    fn rules_are_read() {
        assert_eq!(
            rules(json!([{"program": " Notepad.EXE "}])),
            ["notepad.exe"]
        );
        assert_eq!(
            rules(json!([{"program": "notepad.exe", "title_contains": "My Notes"}])),
            ["notepad.exe (title contains \"my notes\")"]
        );
        assert_eq!(
            rules(json!([{"program": "C:/Tools/../App/app.exe"}])),
            [r"c:\app\app.exe"]
        );
    }

    #[test]
    fn a_wrong_rule_allows_nothing() {
        for wrong in [
            json!({"program": ""}),
            json!({"program": 5}),
            json!({"program": null}),
            json!({"title_contains": "x"}),
            // a limit that can't be read must not become "every window"
            json!({"program": "notepad.exe", "title_contains": null}),
            json!({"program": "notepad.exe", "title_contains": ["notes"]}),
            json!({"program": "cmd.exe"}),
            json!({"program": r"%WINDIR%\System32\CMD.EXE"}),
        ] {
            let settings = settings(json!({"allow": [wrong, {"program": "good.exe"}]}));
            let left: Vec<String> = settings.rules.iter().map(Rule::describe).collect();
            assert_eq!(
                (left, settings.problems.len()),
                (vec!["good.exe".to_string()], 1),
                "{wrong}"
            );
        }
    }

    #[test]
    fn the_other_settings() {
        let all = settings(
            json!({"preview": "At_Start", "agent_monitor": "X", "look_for_updates": true, "sounds": false}),
        );
        assert_eq!(
            (all.preview, all.agent_monitor.as_str()),
            (Preview::AtStart, "X")
        );
        assert!(all.look_for_updates && all.silent && all.problems.is_empty());
        let none = settings(json!({}));
        assert_eq!(
            (none.preview, none.agent_monitor.as_str()),
            (Preview::WhenUsed, "")
        );
        assert!(!none.look_for_updates && !none.silent && none.problems.is_empty());
        let wrong = settings(
            json!({"preview": "always", "agent_monitor": 3, "look_for_updates": "yes", "sounds": 0}),
        );
        assert_eq!(
            (wrong.preview, wrong.agent_monitor.as_str()),
            (Preview::WhenUsed, "")
        );
        assert!(!wrong.look_for_updates && !wrong.silent && wrong.problems.len() == 2);
    }

    #[test]
    fn files_from_any_editor() {
        assert_eq!(Settings::from_text("").unwrap().rules.len(), 0);
        let marked = "\u{feff}{\"allow\": [{\"program\": \"a.exe\"}]}"; // as PowerShell saves it
        assert_eq!(Settings::from_text(marked).unwrap().rules.len(), 1);
        for broken in [
            "{not json",
            "[1, 2]",
            "{\"allow\": \"a.exe\"}",
            "{\"allow\": [\"a.exe\"]}",
        ] {
            assert!(Settings::from_text(broken).is_err(), "{broken}");
        }
    }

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
        assert_eq!(expand_variables("100% and 5"), "100% and 5");
    }
}
