//! nonsense.rs - only for the tests: random input for everything that reads something
//! from outside (Claude's messages, command lines, config.json, files of other programs).
//!
//! The numbers are random, but the same at every run, so a failure can be repeated.
//! Whatever goes in, nothing may panic, and what comes out must make sense.

use std::path::Path;

use serde_json::{Map, Value, json};

use crate::config::Settings;
use crate::request::Request;
use crate::safety::is_blocked_program;
use crate::{keys, mcp, server, wait};

/// A small random generator ("xorshift"): good enough for this, and no library.
pub struct Random(u64);

impl Random {
    pub fn new(seed: u64) -> Random {
        Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) | 1)
    }

    /// 0 to `end` - 1
    pub fn below(&mut self, end: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0 % end as u64) as usize
    }

    pub fn one<'a, T>(&mut self, choices: &'a [T]) -> &'a T {
        &choices[self.below(choices.len())]
    }

    /// Up to `most` of these pieces in a row.
    pub fn text(&mut self, pieces: &[&str], most: usize) -> String {
        (0..self.below(most + 1))
            .map(|_| *self.one(pieces))
            .collect()
    }

    pub fn bytes(&mut self, most: usize) -> Vec<u8> {
        (0..self.below(most + 1))
            .map(|_| self.below(256) as u8)
            .collect()
    }

    /// Any JSON value; `deep`: how many lists and objects inside each other at most.
    fn json(&mut self, deep: usize) -> Value {
        match self.below(if deep == 0 { 9 } else { 11 }) {
            0 => Value::Null,
            1 => json!(true),
            2 => json!(false),
            3 => json!(self.below(2000) as i64 - 1000),
            4 => json!(*self.one(&[i64::MAX, i64::MIN, -1, 0])),
            5 => json!(u64::MAX),
            6 => json!(*self.one(&[0.5, -0.5, 1e300, -1e300, 3.0, 9.1e15])),
            7 | 8 => json!(self.text(WORDS, 4)),
            9 => (0..self.below(4)).map(|_| self.json(deep - 1)).collect(),
            _ => {
                let mut object = Map::new();
                for _ in 0..self.below(4) {
                    object.insert((*self.one(WORDS)).into(), self.json(deep - 1));
                }
                object.into()
            }
        }
    }
}

const WORDS: &[&str] = &[
    "program",
    "title_contains",
    "allow",
    "cmd.exe",
    "notepad.exe",
    "C:\\",
    "/",
    "\\",
    "%",
    "%PATH%",
    "..",
    ".",
    " ",
    "\"",
    "\0",
    "\n",
    "é",
    "😀",
    "ctrl",
    "+",
    "shift",
    "s",
    "f12",
    "window_id",
    "x",
    "y",
    "still",
    "left",
    "-",
    "0",
    "\u{feff}",
    "CMD.EXE ",
];

#[test]
fn settings_never_allow_more_than_they_say() {
    let mut random = Random::new(1);
    const KEYS: &[&str] = &[
        "allow",
        "project_folders",
        "project_programs",
        "shortcuts",
        "preview",
        "agent_monitor",
        "sounds",
        "look_for_updates",
    ];
    for _ in 0..20_000 {
        let mut data = Map::new();
        for _ in 0..random.below(4) {
            let mut value = random.json(3);
            if random.below(2) == 0 {
                // most of the time, something that nearly makes sense
                let rule =
                    json!({"program": random.text(WORDS, 3), "title_contains": random.json(1)});
                value = json!([rule, random.json(1)]);
            }
            data.insert((*random.one(KEYS)).into(), value);
        }
        let text = Value::Object(data).to_string();
        let Ok(settings) = Settings::from_text(&text) else {
            continue;
        };
        for rule in &settings.rules {
            assert!(
                !rule.program.is_empty() && !is_blocked_program(&rule.program),
                "{text}"
            );
        }
        // Cut off anywhere, a file is either broken or allows no more than before.
        let places: Vec<usize> = text.char_indices().map(|(at, _)| at).collect();
        if let Ok(cut) = Settings::from_text(&text[..*random.one(&places)]) {
            assert!(cut.rules.len() <= settings.rules.len(), "{text}");
        }
    }
}

#[test]
fn every_question_of_claudes_can_be_read_or_is_refused() {
    let mut random = Random::new(2);
    let tools = server::tools();
    for _ in 0..40_000 {
        let tool = random.one(&tools);
        let name = tool["name"].as_str().unwrap();
        let known: Vec<&String> = tool["inputSchema"]["properties"]
            .as_object()
            .unwrap()
            .keys()
            .collect();
        let mut arguments = Map::new();
        for key in known {
            if random.below(4) > 0 {
                arguments.insert(key.clone(), random.json(1));
            }
        }
        arguments.insert("something else".into(), random.json(1));
        match mcp::checked(name, &tool["inputSchema"], &arguments.into()) {
            Ok(checked) => {
                assert!(!checked.contains_key("something else"));
                assert!(
                    Request::read(name, &checked).is_some(),
                    "{name} {checked:?}"
                );
            }
            Err(error) => assert!(!error.0.is_empty()),
        }
    }
}

#[test]
fn names_of_keys() {
    let mut random = Random::new(3);
    for _ in 0..50_000 {
        let text = random.text(WORDS, 6);
        if let Some((held, last)) = keys::split(&text) {
            assert!(
                !last.is_empty() && held.iter().all(|name| !name.contains('+')),
                "{text:?}"
            );
            assert!(
                keys::code(&last).is_none_or(|code| (1..256).contains(&code)),
                "{text:?}"
            );
        }
    }
}

/// The part that is compared comes from the window, the pictures a moment before or after.
#[test]
fn comparing_pictures_of_windows_that_change_their_size() {
    let mut random = Random::new(4);
    for _ in 0..50_000 {
        let picture = |random: &mut Random| {
            let (width, height) = (random.below(6) as u32, random.below(6) as u32);
            let pixels = (0..width * height * 4)
                .map(|_| random.below(2) as u8 * 255)
                .collect();
            (pixels, width, height)
        };
        let old: wait::Pixels = picture(&mut random);
        let new = match random.below(2) {
            0 => picture(&mut random),
            _ => (
                old.0
                    .iter()
                    .map(|&byte| if random.below(8) == 0 { !byte } else { byte })
                    .collect(),
                old.1,
                old.2,
            ),
        };
        let part = (random.below(3) > 0).then(|| wait::Area {
            x: random.below(9),
            y: random.below(9),
            width: random.below(9),
            height: random.below(9),
        });
        if let Some(wait::Change::Inside(area)) = wait::difference(&old, &new, part, 96) {
            assert!(
                area.x + area.width <= old.1 as usize && area.y + area.height <= old.2 as usize
            );
            assert!(old.0 != new.0);
        }
    }
}

/// `Path::new("")` and friends: what is never started stays never started.
#[test]
fn programs_that_can_start_others() {
    let mut random = Random::new(5);
    for _ in 0..20_000 {
        let spaces = random.text(&[" ", "\t"], 2);
        let name: String = "PowerShell.exe"
            .chars()
            .map(|c| {
                if random.below(2) == 0 {
                    c.to_ascii_uppercase()
                } else {
                    c.to_ascii_lowercase()
                }
            })
            .collect();
        assert!(is_blocked_program(&format!("{spaces}{name}{spaces}")));
        let path = format!(
            "C:{}{name}",
            random.text(&["\\", "/", "\\x\\..\\", "\\.\\"], 4) + "\\"
        );
        let settings =
            Settings::from_text(&json!({"allow": [{"program": path}]}).to_string()).unwrap();
        assert!(settings.rules.is_empty(), "{path}");
        assert!(crate::projects::never_started(Path::new(&path)), "{path}");
    }
}
