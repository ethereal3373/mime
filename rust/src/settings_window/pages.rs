//! pages.rs - the settings window: what is on each page, and what each button means.
//! Only made here; nothing is drawn and nothing is changed.

use serde_json::{Map, Value, json};

use crate::config::{self, Preview, Settings};
use crate::history;
use crate::hotkeys;
use crate::look::{RED, SOFT, TEXT};
use crate::pick::{self, Kind};
use crate::safety::{Safety, Stop};
use crate::settings::{Change, List};
use crate::shortcuts::{self, For, Shortcut};
use crate::updates;
use crate::win32;

/// What a button does.
#[derive(Clone, Debug, PartialEq)]
pub enum Action {
    Change(Change),
    /// Take back a window allowed with Ctrl+Alt+F11.
    Forget(isize),
    /// Show the open windows to choose from.
    OpenWindows,
    /// Show the keys to choose from.
    ChooseShortcut(For),
    /// Let Claude go on after the user's stop.
    Resume,
    /// Windows' dialog for a project folder or a program.
    Ask(Kind),
    Back,
    /// What Claude did (history.rs).
    History,
    ClearHistory,
    /// Is there a newer Mime? Now, or what is new in it (opens the browser).
    LookForUpdate,
    WhatIsNew(updates::Version),
}

/// Which page is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Page {
    Settings,
    History,
    /// One after a click, e.g. the open windows. It doesn't change by itself.
    Other,
}

pub type Buttons = Vec<(&'static str, Action)>;

/// One category, or one page after a click.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Card {
    pub heading: &'static str,
    pub about: &'static str,
    /// Something needs the user's attention: a red dot before the heading.
    pub alert: bool,
    /// At the right end of the heading.
    pub buttons: Buttons,
    /// The same place, for the preview: (text, what it sets, chosen now)
    pub choice: Vec<(&'static str, Preview, bool)>,
    pub rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Row {
    Hint(String),
    /// A longer text, with as many lines as it needs, and its colour.
    Text(String, u32),
    /// Its buttons stand at the right end.
    Entry {
        name: String,
        note: String,
        warning: bool,
        buttons: Buttons,
    },
    /// Buttons of their own, from the left.
    Buttons(Buttons),
    /// One line of the history: when, the program, its window, what, and whether it wasn't done.
    Done {
        when: String,
        program: String,
        title: String,
        what: String,
        problem: bool,
    },
}

/// The first card while Mime is stopped.
fn stopped_card(why: Stop) -> Option<Card> {
    let card = |heading, text: &str, buttons| {
        Some(Card {
            heading,
            alert: true,
            buttons,
            rows: vec![Row::Text(text.into(), SOFT)],
            ..Default::default()
        })
    };
    match why {
        Stop::No => None,
        Stop::ByUser => card(
            "Mime is stopped",
            "You pressed stop. Claude can do nothing with Mime until you resume. Programs that ran hidden have ended, and moved \
             windows are back.",
            vec![("Resume", Action::Resume)],
        ),
        Stop::ByGuard => card(
            "Mime stopped itself",
            "An action broke one of Mime's rules, so it stopped everything. Claude was told which one. This can't be resumed: \
             restart Claude Code to go on.",
            vec![],
        ),
        Stop::NoStopKey => card(
            "Mime is stopped",
            &format!(
                "Another program uses Mime's stop key, {}, and without one Mime does nothing. Choose another one, then Claude \
                      can go on at once.",
                shortcuts::of(For::Stop)
            ),
            vec![("Choose another...", Action::ChooseShortcut(For::Stop))],
        ),
    }
}

/// The whole page, from the settings that count now.
pub fn settings(safety: &Safety) -> Vec<Card> {
    let settings = safety.settings();
    if let Some(error) = &settings.unreadable {
        return vec![Card {
            heading: "The settings file can't be read",
            alert: true,
            rows: vec![Row::Text(format!("Nothing is allowed. {error}"), RED)],
            ..Default::default()
        }];
    }
    let data = config::parse(&safety.settings_text()).unwrap_or_default();
    let mut all: Vec<Card> = stopped_card(safety.why_stopped()).into_iter().collect();
    all.push(apps_card(safety, &data));
    all.push(Card {
        heading: "Project folders",
        about: "Programs in them may run, hidden",
        rows: entries(&data, List::Folders, "None."),
        buttons: vec![("Add a folder...", Action::Ask(Kind::Folder))],
        ..Default::default()
    });
    all.push(Card {
        heading: "Programs",
        about: "From elsewhere, needed by those projects",
        rows: entries(&data, List::Programs, "None."),
        buttons: vec![("Add a program...", Action::Ask(Kind::Program))],
        ..Default::default()
    });
    all.push(Card {
        heading: "Preview",
        about: "When it opens",
        choice: Preview::ALL
            .map(|choice| (words_for(choice), choice, choice == settings.preview))
            .to_vec(),
        ..Default::default()
    });
    all.push(Card {
        heading: "Shortcut keys",
        about: "They work in every program",
        rows: shortcut_rows(),
        ..Default::default()
    });
    all.push(sounds_card(settings.silent));
    all.push(updates_card(safety));
    all
}

fn words_for(choice: Preview) -> &'static str {
    match choice {
        Preview::WhenUsed => "When used",
        Preview::AtStart => "At the start",
        Preview::ByShortcut => "Only by its shortcut",
    }
}

/// One list of the file, with a button to remove each entry. `nothing`: said if it is empty.
fn entries(data: &Map<String, Value>, list: List, nothing: &str) -> Vec<Row> {
    let entries = data.get(list.key()).and_then(Value::as_array);
    let entries = entries.cloned().unwrap_or_default();
    if entries.is_empty() {
        return vec![Row::Hint(nothing.into())];
    }
    let row = |entry: Value| {
        let (name, note) = describe(list, &entry);
        let problem = problem_of(list, &entry, &name);
        Row::Entry {
            name,
            warning: problem.is_some(),
            note: problem.unwrap_or(note),
            buttons: vec![("Remove", Action::Change(Change::Remove(list, entry)))],
        }
    };
    entries.into_iter().map(row).collect()
}

/// The apps from the file, and the windows allowed with the shortcut.
fn apps_card(safety: &Safety, data: &Map<String, Value>) -> Card {
    let by_shortcut = safety
        .hotkey_windows()
        .into_iter()
        .map(|(number, program)| {
            let title = win32::window_text(win32::window_of(number as i64));
            Row::Entry {
                name: program,
                note: format!("until Claude Code restarts, only the window \"{title}\""),
                warning: false,
                buttons: vec![("Remove", Action::Forget(number))],
            }
        });
    let mut rows: Vec<Row> = by_shortcut.collect();
    let keys = shortcuts::of(For::Allow);
    let nothing = format!("None. ({keys} allows just the window in front.)");
    let from_file = entries(data, List::Apps, &nothing);
    if rows.is_empty() || !matches!(from_file[..], [Row::Hint(_)]) {
        rows.splice(0..0, from_file);
    }
    Card {
        heading: "Apps",
        about: "What Claude may use",
        rows,
        buttons: vec![("Allow an open window...", Action::OpenWindows)],
        ..Default::default()
    }
}

fn shortcut_rows() -> Vec<Row> {
    For::ALL
        .map(|what| {
            let does = match what {
                For::Stop => "Stops everything Claude does with Mime",
                For::Allow => "Allows the window in front, or takes that back",
                For::Preview => "Shows or hides the preview",
            };
            let works = hotkeys::works(what);
            Row::Entry {
                name: shortcuts::of(what).to_string(),
                note: if works {
                    does.into()
                } else {
                    "Doesn't work: another program uses these keys".into()
                },
                warning: !works,
                buttons: vec![("Change", Action::ChooseShortcut(what))],
            }
        })
        .into()
}

/// The page to choose other keys, by mouse like everything here: Mime's windows
/// never get the keyboard. Only what is free now.
pub fn shortcut(what: For) -> Vec<Card> {
    const KEYS: [&str; 12] = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    ];
    let mut page = vec![Card {
        heading: match what {
            For::Stop => "Which keys should stop Claude?",
            For::Allow => "Which keys should allow the window in front?",
            For::Preview => "Which keys should show or hide the preview?",
        },
        buttons: vec![("Back", Action::Back)],
        rows: vec![Row::Text(
            format!(
                "Now: {}. What other programs use isn't offered.",
                shortcuts::of(what)
            ),
            SOFT,
        )],
        ..Default::default()
    }];
    for (heading, held) in [
        ("Ctrl + Alt +", "ctrl+alt"),
        ("Ctrl + Shift +", "ctrl+shift"),
        ("Ctrl + Alt + Shift +", "ctrl+alt+shift"),
    ] {
        let free: Buttons = KEYS
            .iter()
            .filter_map(|key| {
                let shortcut = Shortcut::read(&format!("{held}+{key}"))
                    .ok()
                    .filter(|shortcut| hotkeys::is_free(*shortcut))?;
                Some((*key, Action::Change(Change::Shortcut(what, shortcut))))
            })
            .collect();
        if !free.is_empty() {
            page.push(Card {
                heading,
                rows: free
                    .chunks(6)
                    .map(|some| Row::Buttons(some.to_vec()))
                    .collect(),
                ..Default::default()
            });
        }
    }
    page
}

/// One line only. The sounds: for the keys, and at a start with rules that are new.
fn sounds_card(silent: bool) -> Card {
    let (about, button) = if silent {
        ("Off", "Turn on")
    } else {
        ("On, for the keys and for new rules", "Turn off")
    };
    Card {
        heading: "Sounds",
        about,
        buttons: vec![(button, Action::Change(Change::Sounds(silent)))],
        ..Default::default()
    }
}

/// Off until the user turns it on: nothing else in Mime uses the internet.
fn updates_card(safety: &Safety) -> Card {
    let this = updates::Version::this_one();
    if !safety.settings().look_for_updates {
        return Card {
            heading: "Updates",
            about: "Off: Mime doesn't use the internet",
            buttons: vec![("Turn on", Action::Change(Change::Updates(true)))],
            rows: vec![Row::Text(
                format!(
                    "This is version {this}. Turned on, Mime asks GitHub once a day whether there is a newer one. It \
                                          sends nothing about you and installs nothing."
                ),
                SOFT,
            )],
            ..Default::default()
        };
    }
    let known = updates::known();
    let row = match known.newer() {
        _ if known.asking => Row::Hint("Asking GitHub...".into()),
        Some(newest) => Row::Entry {
            name: format!("Version {newest} is out. You have {this}."),
            note: "To update, ask Claude: \"Update the Mime plugin\"".into(),
            warning: false,
            buttons: vec![("What's new", Action::WhatIsNew(newest))],
        },
        None if known.failed => {
            Row::Hint("GitHub couldn't be reached. Mime tries again later.".into())
        }
        None if known.newest.is_some() => Row::Hint(format!("This is the newest version, {this}.")),
        None => Row::Hint(format!("This is version {this}.")),
    };
    Card {
        heading: "Updates",
        about: "On: Mime asks GitHub once a day",
        buttons: vec![
            ("Look now", Action::LookForUpdate),
            ("Turn off", Action::Change(Change::Updates(false))),
        ],
        rows: vec![row],
        ..Default::default()
    }
}

/// What Claude did, the newest first.
pub fn history() -> Vec<Card> {
    let today = history::now();
    let (mut now, mut before) = (Vec::new(), Vec::new());
    for entry in history::entries() {
        let time = entry.time;
        let is_today = (time.year, time.month, time.day) == (today.year, today.month, today.day);
        let clock = format!("{:02}:{:02}", time.hour, time.minute);
        let what = match entry.problem {
            Some(problem) => format!("{}: {problem}", entry.words()),
            None => entry.words(),
        };
        let row = Row::Done {
            when: if is_today {
                clock
            } else {
                format!("{}/{} {clock}", time.day, time.month)
            },
            program: if entry.by_user {
                what.clone()
            } else {
                entry.place.program.trim_end_matches(".exe").to_string()
            },
            title: entry.place.title,
            what: if entry.by_user { String::new() } else { what },
            problem: entry.problem.is_some(),
        };
        if is_today {
            now.push(row)
        } else {
            before.push(row)
        }
    }
    if now.is_empty() && before.is_empty() {
        now.push(Row::Hint(
            "Nothing yet. What Claude does with Mime appears here.".into(),
        ));
    }
    [("Today", now), ("Earlier", before)]
        .into_iter()
        .filter(|(_, rows)| !rows.is_empty())
        .map(|(heading, rows)| Card {
            heading,
            rows,
            ..Default::default()
        })
        .collect()
}

/// The page to choose an open window. A snapshot: nothing moves under the mouse.
pub fn open_windows(safety: &Safety) -> Vec<Card> {
    let windows = pick::open_windows(safety);
    let mut rows = Vec::new();
    if windows.is_empty() {
        rows.push(Row::Text("There is no open window that could be allowed. Open the app first, then come back. Terminals, File Explorer, \
                             password managers, apps from the Microsoft Store and some others can never be allowed.".into(), SOFT));
    }
    for window in windows {
        let add = |title: &str| {
            Action::Change(Change::Add(
                List::Apps,
                json!({"program": window.program, "title_contains": title}),
            ))
        };
        let name = window.program.rsplit('\\').next().unwrap_or_default();
        rows.push(Row::Entry {
            note: format!(
                "{name}{}",
                if window.look_only {
                    " - Claude can look at it, but not click or type"
                } else {
                    ""
                }
            ),
            warning: false,
            buttons: vec![
                ("Only this title", add(&window.title)),
                ("All its windows", add("")),
            ],
            name: window.title,
        });
    }
    vec![Card {
        heading: "Which app may Claude use?",
        about: "The windows that are open now",
        buttons: vec![("Back", Action::Back)],
        rows,
        ..Default::default()
    }]
}

/// The page after Windows' dialog: what was chosen, and what allowing it means.
pub fn confirm(kind: Kind, path: String) -> Vec<Card> {
    let chrome = kind == Kind::Program && pick::is_built_on_chrome(std::path::Path::new(&path));
    let (heading, list, entry, meaning) = match kind {
        Kind::Folder => (
            "Allow this project folder?",
            List::Folders,
            json!(path),
            "Claude may start programs in this folder and in every folder inside it. You won't see their windows, but like \
                          any program they can read and change your files and use the internet.",
        ),
        Kind::Program if chrome => (
            "Allow this program?",
            List::Programs,
            json!({"program": path, "chromium": true}),
            "Claude may start it for your projects. It is built on Chrome, so it runs with a weaker protection: \
                                     it could reach programs on your own desktop.",
        ),
        Kind::Program => (
            "Allow this program?",
            List::Programs,
            json!(path),
            "Claude may start it for your projects. You won't see its window, but like any program it can read and change \
                           your files and use the internet.",
        ),
    };
    let problem = problem_of(list, &entry, &path);
    let mut rows = vec![Row::Text(path, TEXT)]; // (all of it: the user decides about exactly this)
    match problem {
        Some(problem) => {
            rows.push(Row::Text(
                problem.replace("Not used: ", "This can't be allowed: "),
                RED,
            ));
            rows.push(Row::Buttons(vec![("Back", Action::Back)]));
        }
        None => {
            rows.push(Row::Text(meaning.into(), SOFT));
            rows.push(Row::Buttons(vec![
                ("Allow", Action::Change(Change::Add(list, entry))),
                ("Back", Action::Back),
            ]));
        }
    }
    vec![Card {
        heading,
        rows,
        ..Default::default()
    }]
}

/// (name, what it means) of one entry in the file.
fn describe(list: List, entry: &Value) -> (String, String) {
    let text = |key: &str| {
        entry
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let path = || entry.as_str().unwrap_or_default().to_string();
    match list {
        List::Apps => {
            let title = text("title_contains");
            let note = if title.is_empty() {
                "every window".into()
            } else {
                format!("only windows with \"{title}\" in their title")
            };
            (text("program"), note)
        }
        List::Folders => (path(), "with every folder inside it".into()),
        List::Programs if entry.is_object() => {
            let weaker = entry
                .get("chromium")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            (
                text("program"),
                if weaker {
                    "built on Chrome: runs with a weaker protection"
                } else {
                    "only this exact program"
                }
                .into(),
            )
        }
        List::Programs => (path(), "only this exact program".into()),
    }
}

/// Why an entry doesn't count, if so (for example: its folder is gone). Its name
/// stands above it already, so here it is just "it".
fn problem_of(list: List, entry: &Value, name: &str) -> Option<String> {
    let alone = Map::from_iter([(list.key().to_string(), Value::Array(vec![entry.clone()]))]);
    let problem = match Settings::from_map(&alone) {
        Ok(settings) => settings.problems.into_iter().next()?,
        Err(error) => error,
    };
    let short = problem
        .replace("the project folder ", "")
        .replace("the project program ", "")
        .replace(name, "it");
    Some(format!("Not used: {short}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_list_shows_every_entry_and_why_one_is_not_used() {
        let file =
            std::env::temp_dir().join(format!("mime-settings-list-{}.json", std::process::id()));
        std::fs::write(&file, json!({
            "allow": [{"program": "notepad.exe", "title_contains": "notes.txt"}, {"program": "winword.exe"}, {"program": "cmd.exe"}],
            "project_folders": ["C:\\no-such-folder-here"],
            "project_programs": [{"program": "C:\\no-such-program.exe", "chromium": true}],
            "preview": "at_start",
        }).to_string()).unwrap();
        let safety = Safety::load(&file).unwrap();
        let found = settings(&safety);
        let _ = std::fs::remove_file(&file);
        let entries: Vec<(&str, &str, bool)> = found
            .iter()
            .filter(|card| card.heading != "Shortcut keys")
            .flat_map(|card| &card.rows)
            .filter_map(|row| match row {
                Row::Entry {
                    name,
                    note,
                    warning,
                    ..
                } => Some((name.as_str(), note.as_str(), *warning)),
                _ => None,
            })
            .collect();
        assert_eq!(entries.len(), 5);
        assert_eq!(
            entries[0],
            (
                "notepad.exe",
                "only windows with \"notes.txt\" in their title",
                false
            )
        );
        assert_eq!(entries[1], ("winword.exe", "every window", false));
        for (entry, why) in entries[2..].iter().zip([
            "it can never be allowed",
            "it doesn't exist",
            "it doesn't exist",
        ]) {
            assert!(
                entry.2 && entry.1.starts_with("Not used: ") && entry.1.contains(why),
                "{entry:?}"
            );
        }
        assert_eq!(super::super::chosen(&found), Some(1.0));
    }
}
