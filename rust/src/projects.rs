//! projects.rs - WHAT the agent may start on the invisible desktop.
//!
//! Two lists in config.json, both empty unless the USER fills them in:
//!
//!   "project_folders":  ["C:\\Users\\me\\my-game"]
//!       programs inside these folders may be started, and every program gets
//!       one of these folders (or a folder inside one) as its working folder;
//!   "project_programs": ["C:\\Godot\\Godot.exe",
//!                        {"program": "C:\\...\\chrome.exe", "chromium": true}]
//!       programs from elsewhere that projects need, by FULL path. "chromium":
//!       built on Chrome (Electron too): needs a weaker protection (hidden.rs).
//!
//! This limits what the agent can START. It can't limit what a started program
//! does: like any program, it can reach the user's files and the internet.
//! Links are followed when the lists are read, so swapping an allowed folder for
//! a link to another place later changes nothing.

use std::path::{Path, PathBuf};

use serde_json::{Map, Value};

use crate::config;
use crate::safety;
use crate::shortcuts::{self, For};

/// Python and its launchers are blocked as WINDOWS (typing there runs code),
/// but a project may well be a Python program. Other blocked programs
/// (terminals, File Explorer, Claude...) are never started.
const INTERPRETERS: &[&str] = &["python.exe", "pythonw.exe", "py.exe", "pyw.exe"];

/// What the user does to allow more, in the words for Claude.
pub fn how_to_add() -> String {
    format!(
        "{} opens Mime's preview, there \"Settings\"",
        shortcuts::of(For::Preview)
    )
}
const AFTERWARDS: &str = "It counts at once, then try again. You can't do that yourself.";

pub fn no_folder() -> String {
    format!(
        "No project folder is allowed yet. Ask the user to add this project's folder: {}, \"Add a folder\". {AFTERWARDS}",
        how_to_add()
    )
}

#[derive(Default, Debug)]
pub struct Projects {
    folders: Vec<PathBuf>,
    programs: Vec<(PathBuf, bool)>, // (full path, chromium)
    /// Entries that were left out, and why (for the log and `mime check`).
    pub ignored: Vec<String>,
}

/// A checked request: these exact files, with all links followed.
#[derive(Debug, Clone)]
pub struct Launch {
    pub program: PathBuf,
    pub folder: PathBuf,
    pub chromium: bool,
}

/// The real, full path with links followed, written the normal way ("C:\...").
fn real_path(path: &Path) -> Result<PathBuf, String> {
    let real =
        std::fs::canonicalize(path).map_err(|_| format!("{} doesn't exist", path.display()))?;
    let text = real.to_string_lossy();
    match text.strip_prefix(r"\\?\") {
        Some(rest) if !rest.starts_with("UNC\\") => Ok(PathBuf::from(rest)),
        _ => Err(format!("{} is not on a drive of this PC", path.display())),
    }
}

/// True if `path` is `folder` or inside it (both real paths; case ignored).
fn is_within(path: &Path, folder: &Path) -> bool {
    let (path, folder) = (
        path.to_string_lossy().to_lowercase(),
        folder.to_string_lossy().to_lowercase(),
    );
    let folder = folder.trim_end_matches('\\');
    path.trim_end_matches('\\') == folder || path.starts_with(&format!("{folder}\\"))
}

pub fn never_started(program: &Path) -> bool {
    let name = program
        .file_name()
        .map(|name| name.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    safety::is_blocked_program(&name) && !INTERPRETERS.contains(&name.as_str())
}

/// Folders that hold far more than one project can't be project folders.
fn too_broad(folder: &Path) -> bool {
    if folder.parent().is_none() {
        return true; // a whole drive
    }
    let place =
        |name: &str| std::env::var_os(name).and_then(|value| real_path(Path::new(&value)).ok());
    let holds = ["USERPROFILE", "APPDATA", "LOCALAPPDATA"]
        .iter()
        .filter_map(|name| place(name))
        .any(|own| is_within(&own, folder));
    let inside = ["SystemRoot", "ProgramFiles", "ProgramFiles(x86)"]
        .iter()
        .filter_map(|name| place(name))
        .any(|system| is_within(folder, &system) || is_within(&system, folder));
    holds || inside || real_path(&crate::paths::app_dir()).is_ok_and(|own| is_within(folder, &own))
}

fn list<'a>(config: &'a Map<String, Value>, key: &str) -> Result<&'a [Value], String> {
    match config.get(key) {
        None => Ok(&[]),
        Some(Value::Array(items)) => Ok(items),
        Some(_) => Err(format!("\"{key}\" in config.json must be a list [ ... ]")),
    }
}

impl Projects {
    pub fn from_config(config: &Map<String, Value>) -> Result<Projects, String> {
        let mut projects = Projects::default();
        for item in list(config, "project_folders")? {
            let text = item
                .as_str()
                .ok_or("each entry in \"project_folders\" must be a folder in quotes")?;
            let path = PathBuf::from(config::expand_variables(text.trim()));
            if !path.is_absolute() {
                projects
                    .ignored
                    .push(format!("the project folder \"{text}\" is not a full path"));
                continue;
            }
            match real_path(&path) {
                Err(why) => projects.ignored.push(format!("the project folder {why}")),
                Ok(real) if !real.is_dir() => projects
                    .ignored
                    .push(format!("{} is not a folder", real.display())),
                Ok(real) if too_broad(&real) => projects.ignored.push(format!(
                    "{} is too broad for a project folder (name the project's own folder)",
                    real.display()
                )),
                Ok(real) => projects.folders.push(real),
            }
        }
        for item in list(config, "project_programs")? {
            let (text, chromium) = match item {
                Value::String(text) => (text.as_str(), false),
                Value::Object(entry) => (
                    entry.get("program").and_then(Value::as_str)
                        .ok_or("an entry { ... } in \"project_programs\" needs a \"program\"")?,
                    entry.get("chromium").and_then(Value::as_bool).unwrap_or(false),
                ),
                _ => return Err("each entry in \"project_programs\" must be a full path in quotes, or { \"program\": ... }".into()),
            };
            let path = PathBuf::from(config::expand_variables(text.trim()));
            if !path.is_absolute() {
                projects
                    .ignored
                    .push(format!("the project program \"{text}\" is not a full path"));
                continue;
            }
            match real_path(&path) {
                Err(why) => projects.ignored.push(format!("the project program {why}")),
                Ok(real) if !real.is_file() => projects
                    .ignored
                    .push(format!("{} is not a program", real.display())),
                Ok(real) if never_started(&real) => projects.ignored.push(format!(
                    "{} can never be started (it could start anything)",
                    real.display()
                )),
                Ok(real) => projects.programs.push((real, chromium)),
            }
        }
        Ok(projects)
    }

    pub fn is_empty(&self) -> bool {
        self.folders.is_empty()
    }

    /// Is this place (it need not exist) a project folder or inside one?
    pub fn holds(&self, place: &Path) -> bool {
        // the part that exists, with links followed
        place
            .ancestors()
            .find_map(|part| real_path(part).ok())
            .is_some_and(|real| self.folders.iter().any(|folder| is_within(&real, folder)))
    }

    /// Is a request that was checked earlier still allowed now?
    pub fn allows(&self, launch: &Launch) -> bool {
        let inside = |place: &Path| self.folders.iter().any(|folder| is_within(place, folder));
        let same =
            |path: &Path| is_within(path, &launch.program) && is_within(&launch.program, path);
        let listed = self.programs.iter().find(|(path, _)| same(path));
        inside(&launch.folder)
            && match listed {
                Some((_, chromium)) => *chromium == launch.chromium,
                None => inside(&launch.program) && !launch.chromium,
            }
    }

    /// A program the user listed, by its path or just its name ("godot").
    pub fn listed(&self, word: &str) -> Option<(PathBuf, bool)> {
        let name = word.replace('/', "\\").to_lowercase();
        let name = name
            .rsplit('\\')
            .next()
            .unwrap_or_default()
            .trim_end_matches(".exe")
            .to_string();
        let own_name = |path: &Path| {
            path.file_stem()
                .unwrap_or_default()
                .to_string_lossy()
                .to_lowercase()
        };
        self.programs
            .iter()
            .find(|(path, _)| !name.is_empty() && own_name(path) == name)
            .cloned()
    }

    pub fn counts(&self) -> (usize, usize) {
        (self.folders.len(), self.programs.len())
    }

    /// One sentence for Claude: what may be started now. At most a few of each,
    /// so that it stays short.
    pub fn summary(&self) -> String {
        const MOST: usize = 3;
        const LONGEST: usize = 100;
        if self.folders.is_empty() {
            return "The user allowed no project folder yet: before you start such a program, ask them to add it (the skill says how).".into();
        }
        let short = |paths: Vec<&PathBuf>| {
            let more = paths.len().saturating_sub(MOST);
            let mut names: Vec<String> = paths
                .into_iter()
                .take(MOST)
                .map(|path| path.display().to_string())
                .map(|name| {
                    if name.chars().count() > LONGEST {
                        format!("{}...", name.chars().take(LONGEST).collect::<String>())
                    } else {
                        name
                    }
                })
                .collect();
            if more > 0 {
                names.push(format!("and {more} more"));
            }
            names.join(", ")
        };
        let mut text = format!(
            "It works in these project folders: {}.",
            short(self.folders.iter().collect())
        );
        if !self.programs.is_empty() {
            text.push_str(&format!(
                " And with these programs from elsewhere: {}.",
                short(self.programs.iter().map(|(path, _)| path).collect())
            ));
        }
        text
    }

    /// Short descriptions, for the "new since the last start" notice.
    pub fn descriptions(&self) -> Vec<String> {
        let folders = self
            .folders
            .iter()
            .map(|folder| format!("starting programs in the folder {}", folder.display()));
        let programs = self
            .programs
            .iter()
            .map(|(program, _)| format!("starting the program {}", program.display()));
        folders.chain(programs).collect()
    }

    /// May the agent start this program in this folder? The exact files, or why not.
    pub fn check(&self, program: &str, folder: &str) -> Result<Launch, String> {
        if self.folders.is_empty() {
            return Err(no_folder());
        }
        if !Path::new(folder).is_absolute() {
            return Err("folder must be the full path of the project's folder.".into());
        }
        let folder = real_path(Path::new(folder))?;
        if !folder.is_dir()
            || !self
                .folders
                .iter()
                .any(|allowed| is_within(&folder, allowed))
        {
            return Err(format!(
                "{} is not inside a project folder the user allowed. Only the user can add one: {}, \"Add a folder\". {AFTERWARDS}",
                folder.display(),
                how_to_add()
            ));
        }
        let program = real_path(&folder.join(program))?; // (a full path replaces the folder here)
        if !program.is_file()
            || !program
                .extension()
                .is_some_and(|kind| kind.eq_ignore_ascii_case("exe"))
        {
            return Err(format!(
                "{} is not a program (.exe). For a script, start the program that runs it (for example python.exe) with the script as an argument.",
                program.display()
            ));
        }
        if never_started(&program) {
            return Err(format!(
                "{} can never be started by Mime: it could start anything.",
                program.display()
            ));
        }
        let listed = self
            .programs
            .iter()
            .find(|(allowed, _)| is_within(&program, allowed) && is_within(allowed, &program));
        if listed.is_none()
            && !self
                .folders
                .iter()
                .any(|allowed| is_within(&program, allowed))
        {
            return Err(format!(
                "{} is outside the allowed project folders. Ask the user to add it: {}, \"Add a program\". {AFTERWARDS}",
                program.display(),
                how_to_add()
            ));
        }
        Ok(Launch {
            program,
            folder,
            chromium: listed.is_some_and(|(_, chromium)| *chromium),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn projects(config: Value) -> Result<Projects, String> {
        Projects::from_config(config.as_object().unwrap())
    }

    #[test]
    fn only_what_the_user_listed() {
        let base = std::env::temp_dir().join(format!("mime-projects-{}", std::process::id()));
        let (game, other) = (base.join("game"), base.join("game-2"));
        std::fs::create_dir_all(game.join("bin")).unwrap();
        std::fs::create_dir_all(&other).unwrap();
        for file in [
            game.join("bin/game.exe"),
            game.join("run.bat"),
            game.join("cmd.exe"),
            game.join("python.exe"),
            other.join("other.exe"),
            other.join("engine.exe"),
        ] {
            std::fs::write(file, "").unwrap();
        }
        let text = |path: &Path| path.to_string_lossy().into_owned();
        let (game_text, other_text) = (text(&game), text(&other));

        let none = projects(json!({})).unwrap();
        assert!(
            none.is_empty()
                && none
                    .check("bin/game.exe", &game_text)
                    .unwrap_err()
                    .contains("No project folder")
        );

        let engine = text(&other.join("engine.exe"));
        let allowed = projects(json!({"project_folders": [game_text.to_uppercase()],
                                      "project_programs": [{"program": engine, "chromium": true}]}))
        .unwrap();
        assert_eq!(allowed.counts(), (1, 1), "{:?}", allowed.ignored);
        assert!(!allowed.check("bin/game.exe", &game_text).unwrap().chromium);
        assert!(
            allowed.check("game.exe", &text(&game.join("bin"))).is_ok(),
            "a folder inside the project"
        );
        assert!(
            allowed.check("python.exe", &game_text).is_ok(),
            "Python may run a project"
        );
        assert!(
            allowed.check(&engine, &game_text).unwrap().chromium,
            "a listed program from elsewhere"
        );
        for (program, folder, why) in [
            (
                "bin/game.exe",
                other_text.as_str(),
                "not inside a project folder",
            ), // "game-2" is not inside "game"
            ("..\\game-2\\other.exe", &game_text, "outside the allowed"),
            (
                &text(&other.join("other.exe")),
                &game_text,
                "outside the allowed",
            ),
            ("run.bat", &game_text, "not a program"),
            ("cmd.exe", &game_text, "never be started"),
            ("missing.exe", &game_text, "doesn't exist"),
            ("bin/game.exe", "game", "full path"),
        ] {
            let error = allowed.check(program, folder).expect_err(program);
            assert!(error.contains(why), "{program} in {folder}: {error}");
        }
        std::fs::remove_dir_all(&base).unwrap();
    }

    #[test]
    fn broad_folders_and_bad_entries_are_left_out() {
        let found = projects(json!({"project_folders": ["C:\\", "%USERPROFILE%", "%SystemRoot%\\System32", "C:\\no-such-folder-here", "game"],
                                    "project_programs": ["%SystemRoot%\\System32\\cmd.exe", "godot.exe"]})).unwrap();
        assert_eq!(found.counts(), (0, 0));
        assert_eq!(found.ignored.len(), 7, "{:?}", found.ignored);
        assert!(projects(json!({"project_folders": "C:\\game"})).is_err());
        assert!(projects(json!({"project_folders": [5]})).is_err());
        assert!(projects(json!({"project_programs": [5]})).is_err());
    }
}
