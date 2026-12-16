//! history.rs - what Claude did with Mime, for the USER to look up (docs/STEP_LOG.md).
//!
//! Every action passes through `call_tool` in server.rs, and that is where it is
//! noted. The settings window shows it on its page "History".
//!
//!   - Only in memory: it is gone when Claude Code closes. Nothing is written to disk.
//!   - What Claude typed is never noted, and no pictures. A single key is only
//!     "pressed a key": Claude could type a password that way. Some apps show
//!     the text as their title (an unsaved note in Notepad): see `title_of`.
//!   - There is no tool for it: Claude can't read, change or clear it.

use std::collections::{HashMap, VecDeque};
use std::sync::Mutex;

use serde_json::{Map, Value};
use windows::Win32::System::SystemInformation::GetLocalTime;

/// More than these are forgotten, the oldest first.
const MOST: usize = 300;
/// The same action again within this time becomes one entry ("3 clicks").
const TOGETHER_SECONDS: u64 = 300;
const LONGEST_TEXT: usize = 120;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Time {
    pub year: u16,
    pub month: u16,
    pub day: u16,
    pub hour: u16,
    pub minute: u16,
}

pub fn now() -> Time {
    let t = unsafe { GetLocalTime() };
    Time {
        year: t.wYear,
        month: t.wMonth,
        day: t.wDay,
        hour: t.wHour,
        minute: t.wMinute,
    }
}

/// Where an action went.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Place {
    pub program: String,
    pub title: String,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub time: Time,
    pub place: Place,
    /// "click", "typed text"...
    pub what: String,
    pub times: u32,
    /// Why it wasn't done, if so: "not allowed", "didn't work"...
    pub problem: Option<&'static str>,
    /// The user did this, not Claude.
    pub by_user: bool,
    at: std::time::Instant,
}

static HISTORY: Mutex<VecDeque<Entry>> = Mutex::new(VecDeque::new());

fn history() -> std::sync::MutexGuard<'static, VecDeque<Entry>> {
    HISTORY.lock().unwrap_or_else(|p| p.into_inner())
}

/// All of it, the newest first.
pub fn entries() -> Vec<Entry> {
    history().iter().rev().cloned().collect()
}

/// Only the user's button calls this.
pub fn clear() {
    history().clear();
}

/// Note a finished action of Claude's. `error`: the answer, if it wasn't done.
pub fn note(tool: &str, arguments: &Map<String, Value>, place: Place, error: Option<&str>) {
    if let Some(what) = what_it_is(tool, arguments) {
        add(&mut history(), entry(place, what, error.map(reason), false));
    }
}

/// The titles that windows had before Claude typed in them the first time.
static TITLES: Mutex<Option<HashMap<i64, String>>> = Mutex::new(None);

/// A window's title for the history. Once Claude has typed in the window, a title
/// that changed since then is left out: it could be what was typed.
/// `tool` is about to be used in it.
pub fn title_of(window: i64, title: String, tool: &str, arguments: &Map<String, Value>) -> String {
    let typing = match tool {
        "type_text" | "hold_keys" => true,
        "press_keys" => {
            key_name(
                arguments
                    .get("keys")
                    .and_then(Value::as_str)
                    .unwrap_or_default(),
            ) == "a key"
        }
        _ => false,
    };
    // ("*" or a dot only says that something isn't saved)
    let plain = |title: &str| {
        title
            .trim_matches(['*', '\u{2022}', '\u{25cf}', ' '])
            .to_string()
    };
    let mut titles = TITLES.lock().unwrap_or_else(|p| p.into_inner());
    let titles = titles.get_or_insert_default();
    if typing {
        titles.entry(window).or_insert_with(|| plain(&title));
    }
    match titles.get(&window) {
        Some(before) if *before != plain(&title) => String::new(),
        _ => title,
    }
}

/// Something the user did: stopped or resumed Mime.
pub fn note_user(what: &str) {
    add(
        &mut history(),
        entry(Place::default(), what.into(), None, true),
    );
}

fn entry(place: Place, what: String, problem: Option<&'static str>, by_user: bool) -> Entry {
    let short = |text: String| match text.char_indices().nth(LONGEST_TEXT) {
        Some((end, _)) => format!("{}...", &text[..end]),
        None => text,
    };
    let place = Place {
        program: short(place.program),
        title: short(place.title),
    };
    Entry {
        time: now(),
        place,
        what,
        times: 1,
        problem,
        by_user,
        at: std::time::Instant::now(),
    }
}

fn add(history: &mut VecDeque<Entry>, new: Entry) {
    if let Some(last) = history.back_mut() {
        let same = (&last.place, &last.what, last.problem, last.by_user)
            == (&new.place, &new.what, new.problem, new.by_user);
        if same && new.at.duration_since(last.at).as_secs() < TOGETHER_SECONDS {
            (last.times, last.time, last.at) = (last.times + 1, new.time, new.at);
            return;
        }
    }
    history.push_back(new);
    while history.len() > MOST {
        history.pop_front();
    }
}

/// The kind of action in words. None: not worth an entry (the two lists).
/// Nothing Claude wrote itself may get in here, except the names in `key_name`.
fn what_it_is(tool: &str, arguments: &Map<String, Value>) -> Option<String> {
    let text = |key: &str| {
        arguments
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
    };
    let words = match tool {
        "screenshot_window" => "looked at it",
        "wait_for_change" => "waited for a change",
        "record_window" => "recorded it for a moment",
        "click" => match (
            arguments
                .get("double")
                .and_then(Value::as_bool)
                .unwrap_or(false),
            text("button") == "right",
        ) {
            (true, _) => "double click",
            (false, true) => "right click",
            _ => "click",
        },
        "type_text" => "typed text",
        "press_keys" => return Some(format!("pressed {}", key_name(text("keys")))),
        "hold_keys" => "held keys",
        "scroll" => "scrolled",
        "move_mouse" => "pointed at something",
        "drag" => "dragged",
        "move_to_agent_screen" => "moved it to its own screen",
        "move_back" => "moved it back",
        "start_program" => "started",
        "stop_program" => "stopped",
        _ => return None,
    };
    Some(words.into())
}

/// "ctrl+s" -> "Ctrl+S", "enter" -> "Enter". Everything that could be a letter of
/// a text, or that isn't a key at all -> "a key".
fn key_name(keys: &str) -> String {
    let keys = keys.to_lowercase();
    let parts: Vec<&str> = keys.split('+').map(str::trim).collect();
    let (Some(last), ctrl) = (parts.last(), parts[..parts.len() - 1].contains(&"ctrl")) else {
        return "a key".into();
    };
    let shift = parts[..parts.len() - 1].contains(&"shift");
    let others = parts[..parts.len() - 1]
        .iter()
        .any(|part| !["ctrl", "shift"].contains(part));
    const NAMED: [(&str, &str); 14] = [
        ("enter", "Enter"),
        ("tab", "Tab"),
        ("esc", "Esc"),
        ("escape", "Esc"),
        ("backspace", "Backspace"),
        ("delete", "Delete"),
        ("home", "Home"),
        ("end", "End"),
        ("pageup", "Page Up"),
        ("pagedown", "Page Down"),
        ("left", "Left"),
        ("right", "Right"),
        ("up", "Up"),
        ("down", "Down"),
    ];
    let function_key = last
        .strip_prefix('f')
        .and_then(|number| number.parse::<u8>().ok())
        .filter(|number| (1..=24).contains(number));
    let mut letters = last.chars();
    let name = match (
        NAMED.iter().find(|(key, _)| key == last),
        function_key,
        letters.next(),
        letters.next(),
    ) {
        _ if others => return "a key".into(),
        (Some((_, name)), ..) => name.to_string(),
        (_, Some(number), ..) => format!("F{number}"),
        (.., Some(letter), None) if ctrl && letter.is_ascii_alphanumeric() => {
            letter.to_uppercase().to_string()
        }
        _ => return "a key".into(),
    };
    format!(
        "{}{}{name}",
        if ctrl { "Ctrl+" } else { "" },
        if shift { "Shift+" } else { "" }
    )
}

/// Why something wasn't done, from the answer Claude got.
fn reason(error: &str) -> &'static str {
    match error {
        _ if error.starts_with("STOPPED") => "Mime was stopped",
        _ if error.starts_with("Not allowed") => "not allowed",
        _ if error.starts_with("Not possible") => "not possible",
        _ if error.starts_with("Cancelled") => "cancelled",
        _ => "didn't work",
    }
}

impl Entry {
    /// "3 clicks", "typed text (2 times)".
    pub fn words(&self) -> String {
        match self.times {
            1 => self.what.clone(),
            times if self.what.ends_with("click") => format!("{times} {}s", self.what),
            times => format!("{} ({times} times)", self.what),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn what(tool: &str, arguments: Value) -> Option<String> {
        what_it_is(tool, arguments.as_object().unwrap())
    }

    #[test]
    fn nothing_typed_is_kept() {
        assert_eq!(
            what("type_text", json!({"text": "secret"})).unwrap(),
            "typed text"
        );
        for keys in [
            "s",
            "S",
            "shift+s",
            "5",
            "space",
            "+",
            "",
            "secret",
            "alt+x",
            "ctrl+secret",
            "secret+enter",
            "ctrl+è",
            "f25",
        ] {
            assert_eq!(key_name(keys), "a key", "{keys}");
        }
        // a wrong argument is Claude's own text too
        assert_eq!(what("click", json!({"button": "secret"})).unwrap(), "click");
    }

    /// Notepad calls an unsaved note after its first line.
    #[test]
    fn a_title_made_of_typed_text_is_left_out() {
        let title = |window, title: &str, tool, keys| {
            title_of(
                window,
                title.into(),
                tool,
                json!({"keys": keys}).as_object().unwrap(),
            )
        };
        assert_eq!(
            title(1, "Untitled - Notepad", "screenshot_window", ""),
            "Untitled - Notepad"
        );
        assert_eq!(
            title(1, "Other note - Notepad", "press_keys", "ctrl+n"),
            "Other note - Notepad"
        ); // (nothing typed yet)
        assert_eq!(
            title(1, "Untitled - Notepad", "type_text", ""),
            "Untitled - Notepad"
        );
        assert_eq!(title(1, "*secret - Notepad", "screenshot_window", ""), "");
        assert_eq!(title(1, "*secret - Notepad", "type_text", ""), "");
        assert_eq!(
            title(1, "*Untitled - Notepad", "click", ""),
            "*Untitled - Notepad"
        );
        assert_eq!(
            title(2, "secret - Notepad", "click", ""),
            "secret - Notepad"
        ); // another window: not Claude's text
        title(3, "Untitled", "press_keys", "s");
        assert_eq!(title(3, "s", "click", ""), "");
    }

    #[test]
    fn shortcuts_have_names() {
        for (keys, name) in [
            ("ctrl+s", "Ctrl+S"),
            ("shift+ctrl+z", "Ctrl+Shift+Z"),
            ("enter", "Enter"),
            ("F5", "F5"),
            ("shift+tab", "Shift+Tab"),
        ] {
            assert_eq!(key_name(keys), name);
        }
        assert_eq!(what("list_windows", json!({})), None);
    }

    #[test]
    fn the_same_again_is_one_entry_and_the_oldest_go() {
        let mut list = VecDeque::new();
        let click = |title: &str| {
            entry(
                Place {
                    program: "a.exe".into(),
                    title: title.into(),
                },
                "click".into(),
                None,
                false,
            )
        };
        (0..3).for_each(|_| add(&mut list, click("one")));
        add(&mut list, click("two"));
        assert_eq!(
            (list.len(), list[0].words(), list[1].words()),
            (2, "3 clicks".into(), "click".into())
        );
        (0..MOST).for_each(|number| add(&mut list, click(&number.to_string())));
        assert_eq!((list.len(), list[0].place.title.as_str()), (MOST, "0"));
        assert!(
            entry(
                Place {
                    program: String::new(),
                    title: "è".repeat(500)
                },
                String::new(),
                None,
                false
            )
            .place
            .title
            .len()
                < 300
        );
    }
}
