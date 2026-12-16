//! shortcuts.rs - the user's three shortcut keys, and which ones they can be.
//!
//! In config.json (normally chosen in the settings window):
//!
//!     "shortcuts": {"stop": "ctrl+alt+f12", "allow": "ctrl+alt+f11", "preview": "ctrl+alt+f10"}
//!
//! A shortcut needs two of Ctrl, Alt and Shift, so that it doesn't take a key
//! away from other programs (Ctrl+S...). With a letter or a digit, Ctrl+Alt is
//! refused: on many keyboards that is AltGr, which types characters such as @.

use std::sync::RwLock;

use serde_json::{Map, Value};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    HOT_KEY_MODIFIERS, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT,
};

/// What a shortcut is for. The numbers are the ones Windows sends back.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum For {
    Stop = 1,
    Allow = 2,
    Preview = 3,
}

impl For {
    pub const ALL: [For; 3] = [For::Stop, For::Allow, For::Preview];

    /// Its name in config.json.
    pub fn key(self) -> &'static str {
        ["stop", "allow", "preview"][self as usize - 1]
    }

    fn normally(self) -> Shortcut {
        Shortcut {
            ctrl: true,
            alt: true,
            shift: false,
            key: 0x7B - (self as u16 - 1),
        } // F12, F11, F10
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shortcut {
    pub ctrl: bool,
    pub alt: bool,
    pub shift: bool,
    /// Windows' number of the key.
    pub key: u16,
}

const F1: u16 = 0x70;

impl Shortcut {
    /// "ctrl+alt+f12"; an error says why it can't be used.
    pub fn read(text: &str) -> Result<Shortcut, &'static str> {
        let text = text.to_lowercase();
        let parts: Vec<&str> = text.split('+').map(str::trim).collect();
        let (Some(last), before) = (parts.last(), &parts[..parts.len() - 1]) else {
            return Err("is empty");
        };
        if before
            .iter()
            .any(|part| !["ctrl", "alt", "shift"].contains(part))
        {
            return Err("must look like ctrl+alt+f12");
        }
        let has = |name: &str| before.contains(&name);
        let key = match (
            last.strip_prefix('f')
                .and_then(|number| number.parse::<u16>().ok()),
            last.as_bytes(),
        ) {
            (Some(number @ 1..=24), _) => F1 + number - 1,
            (_, [letter @ (b'a'..=b'z' | b'0'..=b'9')]) => letter.to_ascii_uppercase() as u16,
            _ => return Err("needs a key from F1 to F24, a letter or a digit at its end"),
        };
        let shortcut = Shortcut {
            ctrl: has("ctrl"),
            alt: has("alt"),
            shift: has("shift"),
            key,
        };
        if [shortcut.ctrl, shortcut.alt, shortcut.shift]
            .iter()
            .filter(|held| **held)
            .count()
            < 2
        {
            return Err("needs two of ctrl, alt and shift");
        }
        if key < F1 && shortcut.ctrl && shortcut.alt {
            return Err(
                "can't be ctrl+alt with a letter or digit: that is AltGr, which types characters on many keyboards",
            );
        }
        Ok(shortcut)
    }

    /// As RegisterHotKey wants it: exactly these keys, and holding them counts once.
    pub fn for_windows(self) -> (HOT_KEY_MODIFIERS, u32) {
        let one =
            |held: bool, flag: HOT_KEY_MODIFIERS| if held { flag } else { HOT_KEY_MODIFIERS(0) };
        (
            MOD_NOREPEAT
                | one(self.ctrl, MOD_CONTROL)
                | one(self.alt, MOD_ALT)
                | one(self.shift, MOD_SHIFT),
            self.key as u32,
        )
    }

    /// As it stands in config.json.
    pub fn in_file(self) -> String {
        self.to_string().to_lowercase()
    }
}

impl std::fmt::Display for Shortcut {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        for (held, name) in [
            (self.ctrl, "Ctrl+"),
            (self.alt, "Alt+"),
            (self.shift, "Shift+"),
        ] {
            f.write_str(if held { name } else { "" })?;
        }
        if self.key >= F1 {
            write!(f, "F{}", self.key - F1 + 1)
        } else {
            write!(f, "{}", self.key as u8 as char)
        }
    }
}

/// All three. They are always different.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shortcuts([Shortcut; 3]);

impl Default for Shortcuts {
    fn default() -> Shortcuts {
        Shortcuts(For::ALL.map(For::normally))
    }
}

impl Shortcuts {
    pub fn of(&self, what: For) -> Shortcut {
        self.0[what as usize - 1]
    }

    pub fn with(mut self, what: For, shortcut: Shortcut) -> Shortcuts {
        self.0[what as usize - 1] = shortcut;
        self
    }

    /// From config.json. What can't be used is named in `problems`, and the
    /// normal keys count instead.
    pub fn from_config(data: &Map<String, Value>, problems: &mut Vec<String>) -> Shortcuts {
        let mut chosen: Vec<Shortcut> = Vec::new();
        for what in For::ALL {
            let wanted = match data.get("shortcuts").and_then(|all| all.get(what.key())) {
                None => what.normally(),
                Some(text) => {
                    Shortcut::read(text.as_str().unwrap_or_default()).unwrap_or_else(|why| {
                        problems.push(format!("the shortcut for \"{}\" {why}", what.key()));
                        what.normally()
                    })
                }
            };
            if !chosen.contains(&wanted) {
                chosen.push(wanted);
                continue;
            }
            problems.push(format!("the shortcut for \"{}\" is used twice", what.key()));
            let free = [what, For::Stop, For::Allow, For::Preview].map(For::normally);
            chosen.push(
                free.into_iter()
                    .find(|other| !chosen.contains(other))
                    .unwrap_or(wanted),
            );
        }
        Shortcuts([chosen[0], chosen[1], chosen[2]])
    }
}

/// What counts now, for all the texts that name a key. Safety sets it.
static NOW: RwLock<Option<Shortcuts>> = RwLock::new(None);

pub fn set(shortcuts: Shortcuts) {
    *NOW.write().unwrap_or_else(|p| p.into_inner()) = Some(shortcuts);
}

/// The shortcut for this, e.g. Ctrl+Alt+F12.
pub fn of(what: For) -> Shortcut {
    NOW.read()
        .unwrap_or_else(|p| p.into_inner())
        .unwrap_or_default()
        .of(what)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn what_can_be_a_shortcut() {
        for (text, name) in [
            ("ctrl+alt+f12", "Ctrl+Alt+F12"),
            ("Shift + CTRL+k", "Ctrl+Shift+K"),
            ("alt+shift+7", "Alt+Shift+7"),
            ("ctrl+alt+shift+f24", "Ctrl+Alt+Shift+F24"),
        ] {
            let shortcut = Shortcut::read(text).unwrap();
            assert_eq!(shortcut.to_string(), name);
            assert_eq!(Shortcut::read(&shortcut.in_file()), Ok(shortcut));
        }
        for text in [
            "",
            "f12",
            "ctrl+f12",
            "ctrl+ctrl+f12",
            "ctrl+alt+q",
            "ctrl+alt+shift+2",
            "ctrl+shift",
            "ctrl+shift+f25",
            "ctrl+shift+f0",
            "ctrl+shift+enter",
            "win+ctrl+f5",
            "ctrl+shift+é",
            "+",
        ] {
            assert!(Shortcut::read(text).is_err(), "{text}");
        }
    }

    #[test]
    fn three_different_ones_whatever_the_file_says() {
        let read = |shortcuts: Value| {
            let mut problems = Vec::new();
            let found = Shortcuts::from_config(
                json!({"shortcuts": shortcuts}).as_object().unwrap(),
                &mut problems,
            );
            (
                For::ALL.map(|what| found.of(what).to_string()),
                problems.len(),
            )
        };
        let normal = ["Ctrl+Alt+F12", "Ctrl+Alt+F11", "Ctrl+Alt+F10"].map(String::from);
        assert_eq!(read(Value::Null), (normal.clone(), 0));
        assert_eq!(
            read(json!({"stop": "ctrl+shift+f9"})),
            (
                ["Ctrl+Shift+F9", "Ctrl+Alt+F11", "Ctrl+Alt+F10"].map(String::from),
                0
            )
        );
        assert_eq!(read(json!({"stop": 5, "allow": "x"})), (normal, 2));
        // the preview's normal key, now for stop: the preview gets another one
        assert_eq!(
            read(json!({"stop": "ctrl+alt+f10"})),
            (
                ["Ctrl+Alt+F10", "Ctrl+Alt+F11", "Ctrl+Alt+F12"].map(String::from),
                1
            )
        );
    }
}
