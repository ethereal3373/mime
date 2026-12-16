//! settings.rs - changing config.json while Mime runs (docs/history/settings-window-plan.md).
//!
//! Only the user's own clicks in Mime's settings window lead here: there is NO
//! tool for it. One change at a time:
//!   1. the file must still be what Mime last read. If something else changed
//!      it meanwhile, nothing is saved: its changes may not slip in unseen;
//!   2. a new entry is checked first, by the same code that reads the file;
//!   3. the file is saved: a new file is written and then swapped in, so it is
//!      never half written. Entries Mime doesn't know stay as they are;
//!   4. only then the change counts, at once and without a restart;
//!   5. programs on the invisible desktop that are no longer allowed are ended, and
//!      windows that are no longer allowed come back from the agent's screen.

use std::io::Write;
use std::path::Path;

use serde_json::{Map, Value};

use crate::config::{self, Settings};
use crate::monitors;
use crate::paths;
use crate::programs::Programs;
use crate::safety::Safety;
use crate::shortcuts::{For, Shortcut, Shortcuts};

/// The three lists in config.json.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum List {
    Apps,
    Folders,
    Programs,
}

impl List {
    pub fn key(self) -> &'static str {
        match self {
            List::Apps => "allow",
            List::Folders => "project_folders",
            List::Programs => "project_programs",
        }
    }
}

/// One change. Entries look exactly as they do in the file.
#[derive(Clone, Debug, PartialEq)]
pub enum Change {
    Add(List, Value),
    Remove(List, Value),
    /// "when_used", "at_start" or "hotkey_only"
    Preview(&'static str),
    /// Another shortcut key. (hotkeys.rs has already taken it from Windows.)
    Shortcut(For, Shortcut),
    /// Ask once a day whether there is a newer Mime?
    Updates(bool),
    Sounds(bool),
}

pub const CHANGED_ELSEWHERE: &str = "The settings file was changed outside this window since Mime read it. Nothing was saved. Check the file, then restart Claude Code.";

/// Make one change; an error says why nothing was changed.
pub fn change(safety: &Safety, programs: &Programs, change: &Change) -> Result<(), String> {
    safety.replace_settings(|loaded| {
        if config::read_file(&safety.config_path)? != loaded {
            return Err(CHANGED_ELSEWHERE.into());
        }
        let Some(text) = changed(loaded, change)? else {
            return Ok(None);
        };
        let settings = Settings::from_text(&text)?;
        save(&safety.config_path, &text)?;
        Ok(Some((text, settings)))
    })?;
    // The file was the one Mime knew, plus the user's own change: no need to
    // warn about new rules at the next start.
    safety.new_rules_since_last_start(true);
    let settings = safety.settings();
    programs.end_unless(
        |launch| settings.projects.allows(launch),
        "the user, who removed it from Mime's settings",
    );
    send_back(safety);
    Ok(())
}

/// Windows Claude may no longer use go back from its screen to where they were.
pub fn send_back(safety: &Safety) {
    monitors::restore_unless(&paths::state_file(), |hwnd| safety.knows(hwnd));
}

/// The file's text after the change. None: it already is that way.
fn changed(text: &str, change: &Change) -> Result<Option<String>, String> {
    let mut data = config::parse(text)?;
    match change {
        Change::Add(list, entry) => {
            let alone =
                Map::from_iter([(list.key().to_string(), Value::Array(vec![entry.clone()]))]);
            if let Some(problem) = Settings::from_map(&alone)?.problems.into_iter().next() {
                return Err(format!("This can't be added: {problem}."));
            }
            let entries = data
                .entry(list.key())
                .or_insert_with(|| Value::Array(Vec::new()));
            let entries = entries
                .as_array_mut()
                .ok_or_else(|| format!("\"{}\" is not a list", list.key()))?;
            if entries.contains(entry) {
                return Ok(None);
            }
            entries.push(entry.clone());
        }
        Change::Remove(list, entry) => {
            let Some(entries) = data.get_mut(list.key()).and_then(Value::as_array_mut) else {
                return Ok(None);
            };
            let before = entries.len();
            entries.retain(|other| other != entry);
            if entries.len() == before {
                return Ok(None);
            }
        }
        Change::Preview(mode) => {
            if data.get("preview").and_then(Value::as_str) == Some(mode) {
                return Ok(None);
            }
            data.insert("preview".into(), Value::from(*mode));
        }
        Change::Shortcut(what, shortcut) => {
            let all = Shortcuts::from_config(&data, &mut Vec::new()).with(*what, *shortcut);
            data.insert(
                "shortcuts".into(),
                Value::from_iter(For::ALL.map(|what| (what.key(), all.of(what).in_file()))),
            );
        }
        Change::Updates(on) => {
            data.insert("look_for_updates".into(), Value::from(*on));
        }
        Change::Sounds(on) => {
            data.insert("sounds".into(), Value::from(*on));
        }
    }
    serde_json::to_string_pretty(&data)
        .map(|text| Some(text + "\n"))
        .map_err(|error| error.to_string())
}

/// Write a new file next to the old one, then swap it in.
fn save(path: &Path, text: &str) -> Result<(), String> {
    // (if the file is a link, the file it leads to is changed, not the link)
    let path = std::fs::canonicalize(path).unwrap_or_else(|_| path.to_path_buf());
    let new = path.with_extension("json.new");
    let written = std::fs::File::create(&new)
        .and_then(|mut file| {
            file.write_all(text.as_bytes())
                .and_then(|()| file.sync_all())
        })
        .and_then(|()| std::fs::rename(&new, &path));
    written.map_err(|error| {
        let _ = std::fs::remove_file(&new);
        format!("The settings file can't be saved: {error}. Nothing was changed.")
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::path::PathBuf;
    use std::sync::Arc;

    /// A settings file of its own, in a folder that is removed at the end.
    struct Place(PathBuf);

    impl Place {
        fn new(name: &str, config: &Value) -> Place {
            let place = Place(
                std::env::temp_dir().join(format!("mime-settings-{name}-{}", std::process::id())),
            );
            std::fs::create_dir_all(place.0.join("game")).unwrap();
            std::fs::write(place.file(), config.to_string()).unwrap();
            place
        }
        fn file(&self) -> PathBuf {
            self.0.join("config.json")
        }
        fn game(&self) -> Value {
            json!(self.0.join("game").to_string_lossy())
        }
        fn now(&self) -> Value {
            serde_json::from_str(&std::fs::read_to_string(self.file()).unwrap()).unwrap()
        }
    }

    impl Drop for Place {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn changes_count_at_once_and_are_saved() {
        let place = Place::new(
            "saved",
            &json!({"_help": "text", "own_note": {"b": 1, "a": 2}, "allow": []}),
        );
        let (safety, programs) = (Safety::load(&place.file()).unwrap(), Programs::default());
        let make = |what: &Change| change(&safety, &programs, what);
        assert!(safety.settings().projects.is_empty());

        let notes = json!({"program": "notepad.exe", "title_contains": "notes.txt"});
        make(&Change::Add(List::Apps, notes.clone())).unwrap();
        make(&Change::Add(List::Apps, notes.clone())).unwrap(); // twice: still one
        make(&Change::Add(List::Folders, place.game())).unwrap();
        make(&Change::Preview("at_start")).unwrap();
        assert_eq!(safety.settings().rules.len(), 1);
        assert!(
            safety
                .settings()
                .projects
                .holds(&place.0.join("game/new.txt"))
        );
        assert_eq!(
            place.now(),
            json!({"_help": "text", "own_note": {"b": 1, "a": 2}, "allow": [notes],
                                       "project_folders": [place.game()], "preview": "at_start"})
        );
        let order: Vec<String> = place.now().as_object().unwrap().keys().cloned().collect();
        assert_eq!(
            order,
            ["_help", "own_note", "allow", "project_folders", "preview"],
            "the order stays"
        );
        assert!(
            safety.new_rules_since_last_start(false).is_empty(),
            "the user's own changes are no surprise at the next start"
        );

        make(&Change::Remove(List::Apps, notes)).unwrap();
        make(&Change::Remove(List::Folders, place.game())).unwrap();
        assert!(safety.settings().rules.is_empty() && safety.settings().projects.is_empty());
        assert!(!place.0.join("config.json.new").exists());
    }

    #[test]
    fn sounds_can_be_turned_off_and_on() {
        let place = Place::new("sounds", &json!({"allow": []}));
        let (safety, programs) = (Safety::load(&place.file()).unwrap(), Programs::default());
        assert!(
            !safety.settings().silent,
            "they are on until the user turns them off"
        );
        change(&safety, &programs, &Change::Sounds(false)).unwrap();
        assert!(safety.settings().silent);
        assert_eq!(place.now(), json!({"allow": [], "sounds": false}));
        change(&safety, &programs, &Change::Sounds(true)).unwrap();
        assert!(!safety.settings().silent);
    }

    #[test]
    fn what_can_never_be_allowed_is_not_saved() {
        let place = Place::new(
            "never",
            &json!({"allow": [], "project_folders": ["C:\\no-such-folder-here"]}),
        );
        let (safety, programs) = (Safety::load(&place.file()).unwrap(), Programs::default());
        let before = place.now();
        for (list, entry, why) in [
            (
                List::Apps,
                json!({"program": "cmd.exe"}),
                "never be allowed",
            ),
            (
                List::Apps,
                json!({"program": "%SystemRoot%\\explorer.exe"}),
                "never be allowed",
            ),
            (
                List::Apps,
                json!({"title_contains": "anything"}),
                "names no program",
            ),
            (List::Apps, json!("notepad.exe"), "must be an object"),
            (List::Folders, json!("C:\\"), "too broad"),
            (List::Folders, json!("%USERPROFILE%"), "too broad"),
            (
                List::Programs,
                json!("%SystemRoot%\\System32\\cmd.exe"),
                "never be started",
            ),
        ] {
            let error = change(&safety, &programs, &Change::Add(list, entry.clone()))
                .expect_err("must be refused");
            assert!(error.contains(why), "{entry}: {error}");
        }
        assert_eq!(place.now(), before);
        // an old entry that no longer works doesn't get in the way
        change(
            &safety,
            &programs,
            &Change::Add(List::Folders, place.game()),
        )
        .unwrap();
        change(
            &safety,
            &programs,
            &Change::Remove(List::Folders, json!("C:\\no-such-folder-here")),
        )
        .unwrap();
        assert_eq!(place.now()["project_folders"], json!([place.game()]));
    }

    #[test]
    fn changes_from_elsewhere_never_slip_in() {
        let place = Place::new("elsewhere", &json!({"allow": []}));
        let (safety, programs) = (Safety::load(&place.file()).unwrap(), Programs::default());
        let sneaked = json!({"allow": [{"program": "mspaint.exe"}]});
        std::fs::write(place.file(), sneaked.to_string()).unwrap();
        let result = change(
            &safety,
            &programs,
            &Change::Add(List::Folders, place.game()),
        );
        assert_eq!(result, Err(CHANGED_ELSEWHERE.into()));
        assert_eq!(place.now(), sneaked, "the file is left alone");
        assert!(
            safety.settings().rules.is_empty() && safety.settings().projects.is_empty(),
            "and nothing of it counts"
        );

        // This session's server takes over from another one: the file is read
        // again, and what is new is named, as at every start.
        safety.reload();
        assert_eq!(safety.settings().rules.len(), 1);
        assert_eq!(safety.new_rules_since_last_start(true), ["mspaint.exe"]);
        // Now it can't be read: then nothing is allowed.
        std::fs::write(place.file(), "{ half").unwrap();
        safety.reload();
        assert!(safety.settings().rules.is_empty() && safety.settings().unreadable.is_some());
        assert!(change(&safety, &programs, &Change::Preview("at_start")).is_err());
    }

    #[test]
    fn a_file_that_cannot_be_saved_changes_nothing() {
        let place = Place::new("locked", &json!({"allow": []}));
        let (safety, programs) = (Safety::load(&place.file()).unwrap(), Programs::default());
        // Another program has the file open and lets nobody replace it.
        use std::os::windows::fs::OpenOptionsExt;
        let holder = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(place.file())
            .unwrap(); // 1 = others may read
        let result = change(
            &safety,
            &programs,
            &Change::Add(List::Folders, place.game()),
        );
        assert!(
            result
                .as_ref()
                .is_err_and(|error| error.contains("can't be saved")),
            "{result:?}"
        );
        assert!(safety.settings().projects.is_empty() && place.now() == json!({"allow": []}));
        assert!(!place.0.join("config.json.new").exists());
        drop(holder);
        change(
            &safety,
            &programs,
            &Change::Add(List::Folders, place.game()),
        )
        .unwrap();
    }

    /// A program on the invisible desktop ends when its folder is removed.
    #[test]
    fn programs_from_a_removed_folder_end() {
        let place = Place::new("ends", &json!({}));
        let window =
            Path::new(env!("CARGO_MANIFEST_DIR")).join("target/release/examples/test_window.exe");
        if !window.is_file() {
            eprintln!("the test window is not built: skipping");
            return;
        }
        std::fs::create_dir_all(place.0.join("other")).unwrap();
        let other = json!(place.0.join("other").to_string_lossy());
        let (safety, programs) = (
            Safety::load(&place.file()).unwrap(),
            Arc::new(Programs::default()),
        );
        let mut ids = Vec::new();
        for folder in [place.game(), other.clone()] {
            let folder = folder.as_str().unwrap();
            std::fs::copy(&window, Path::new(folder).join("window.exe")).unwrap();
            change(
                &safety,
                &programs,
                &Change::Add(List::Folders, json!(folder)),
            )
            .unwrap();
            let launch = safety
                .settings()
                .projects
                .check("window.exe", folder)
                .unwrap();
            ids.push(programs.start(&launch, &[], &[], || None).unwrap());
        }
        let status = |id| programs.describe(Some(id))[0]["status"].clone();
        assert_eq!(
            (status(ids[0]), status(ids[1])),
            (json!("running"), json!("running"))
        );
        change(
            &safety,
            &programs,
            &Change::Remove(List::Folders, place.game()),
        )
        .unwrap();
        assert_eq!(
            (status(ids[0]), status(ids[1])),
            (json!("ended"), json!("running")),
            "only the removed one"
        );
        assert!(
            programs.describe(Some(ids[0]))[0]["ended_by"]
                .as_str()
                .unwrap()
                .contains("removed it")
        );

        // Its window, allowed with Ctrl+Alt+F11: it is in the list and can be taken back.
        programs.wait_for_window(ids[1], std::time::Duration::from_secs(5));
        let number = programs.describe(Some(ids[1]))[0]["windows"][0]["window_id"]
            .as_i64()
            .unwrap();
        let window = crate::win32::window_of(number);
        assert!(!safety.knows(window));
        safety.toggle_window(window);
        assert_eq!(
            safety.hotkey_windows(),
            [(number as isize, "window.exe".to_string())]
        );
        // ...and while it is allowed, it may stay on the agent's screen.
        let moved = place.0.join("moved.json");
        std::fs::write(&moved, json!({"owner_pid": std::process::id(),
            "windows": [{"hwnd": number, "pid": crate::win32::process_id(window), "rect": [30, 40, 430, 340]}]}).to_string()).unwrap();
        assert_eq!(
            monitors::restore_unless(&moved, |hwnd| safety.knows(hwnd)),
            0
        );
        safety.forget_window(number as isize);
        assert!(!safety.knows(window) && safety.hotkey_windows().is_empty());
        assert_eq!(
            monitors::restore_unless(&moved, |hwnd| safety.knows(hwnd)),
            1,
            "now it goes back"
        );
        assert_eq!(crate::win32::window_rect(window), (30, 40, 430, 340));
        assert!(
            std::fs::read_to_string(&moved)
                .unwrap()
                .contains("\"windows\":[]")
        );
        programs.stop_all("the test");
        std::thread::sleep(std::time::Duration::from_millis(200)); // Windows lets go of the .exe a moment later
    }
}
