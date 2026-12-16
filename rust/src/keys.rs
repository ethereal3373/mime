//! keys.rs - keys and mouse buttons as Windows' messages know them, and the "which
//! keys are down" table. For the user's windows (typing.rs) and hidden programs (play.rs).
//!
//! Nothing here presses anything on the real keyboard or mouse.

use std::cell::RefCell;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardState, MAPVK_VK_TO_VSC, MapVirtualKeyW, SetActiveWindow, SetFocus, SetKeyboardState,
};
use windows::Win32::UI::WindowsAndMessaging::{MSG, PM_NOREMOVE, PeekMessageW};

use crate::win32;

pub const SHIFT: u32 = 0x10;
pub const CONTROL: u32 = 0x11;
pub const ENTER: u32 = 0x0D;
pub const TAB: u32 = 0x09;

/// Arrows, Home, Delete... have this mark on a real keyboard.
const EXTENDED: &[u32] = &[0x2D, 0x2E, 0x24, 0x23, 0x21, 0x22, 0x25, 0x26, 0x27, 0x28];

/// A key's number, by its name: "enter", "f2", "s". (Not Ctrl, Shift, Alt.)
pub fn code(name: &str) -> Option<u32> {
    let named = match name {
        "enter" | "return" => ENTER,
        "tab" => TAB,
        "escape" | "esc" => 0x1B,
        "backspace" => 0x08,
        "delete" | "del" => 0x2E,
        "insert" => 0x2D,
        "space" => 0x20,
        "home" => 0x24,
        "end" => 0x23,
        "pageup" => 0x21,
        "pagedown" => 0x22,
        "left" => 0x25,
        "up" => 0x26,
        "right" => 0x27,
        "down" => 0x28,
        _ => 0,
    };
    if named != 0 {
        return Some(named);
    }
    if let Some(number) = name.strip_prefix('f').and_then(|n| n.parse::<u32>().ok()) {
        return (1..=12).contains(&number).then_some(0x6F + number);
    }
    let mut letters = name.chars();
    match (letters.next(), letters.next()) {
        (Some(c @ ('0'..='9' | 'a'..='z')), None) => Some(c.to_ascii_uppercase() as u32),
        _ => None,
    }
}

/// "ctrl+shift+s" -> its names in lower case, the last one apart. None: no keys at all.
pub fn split(keys: &str) -> Option<(Vec<String>, String)> {
    let names = keys.split('+').map(|part| part.trim().to_lowercase());
    let mut names: Vec<String> = names.filter(|name| !name.is_empty()).collect();
    let last = names.pop()?;
    Some((names, last))
}

/// What happens to a key.
#[derive(Clone, Copy, PartialEq)]
pub enum Move {
    Down,
    /// Still held: a real keyboard repeats it.
    Again,
    Up,
}

/// Tell a control about a key, as Windows does for a real one.
pub fn post(control: HWND, code: u32, what: Move) -> Result<(), String> {
    const WAS_DOWN: u32 = 1 << 30;
    const GOES_UP: u32 = 1 << 31;
    // SAFETY: only looks up a number.
    let scan = unsafe { MapVirtualKeyW(code, MAPVK_VK_TO_VSC) };
    let extended = u32::from(EXTENDED.contains(&code)) << 24;
    let details = 1 | scan << 16 | extended;
    let (message, details) = match what {
        Move::Down => (win32::WM_KEYDOWN, details),
        Move::Again => (win32::WM_KEYDOWN, details | WAS_DOWN),
        Move::Up => (win32::WM_KEYUP, details | WAS_DOWN | GOES_UP),
    };
    win32::post_message(control, message, code as usize, details as isize)
}

/// A mouse button: its messages, and how it is written in other messages.
pub struct MouseButton {
    pub name: &'static str,
    pub down: u32,
    pub up: u32,
    /// The second click of a double click, for controls that ask for it.
    pub double: u32,
    pub flag: usize,
    /// In the key table.
    pub key: u32,
}

pub const LEFT: MouseButton = MouseButton {
    name: "left",
    down: 0x0201,
    up: 0x0202,
    double: 0x0203,
    flag: 0x0001,
    key: 0x01,
};
pub const RIGHT: MouseButton = MouseButton {
    name: "right",
    down: 0x0204,
    up: 0x0205,
    double: 0x0206,
    flag: 0x0002,
    key: 0x02,
};

impl MouseButton {
    pub fn choose(right: bool) -> &'static MouseButton {
        if right { &RIGHT } else { &LEFT }
    }
}

/// The key table of the program that owns a window, shared with this thread for as
/// long as this exists. Many programs ask Windows "is this key down now?"; the answer
/// comes from this table. Only that program sees the change. At the end each key is
/// again as it was before.
pub struct KeyTable {
    ours: u32,
    theirs: u32,
    /// The keys changed here, and how they were.
    before: RefCell<Vec<(u32, u8)>>,
}

impl KeyTable {
    pub fn share(hwnd: HWND) -> Result<KeyTable, String> {
        // SAFETY: only asks for this thread's number.
        let (ours, theirs) = (unsafe { GetCurrentThreadId() }, win32::thread_id(hwnd));
        make_message_queue();
        // SAFETY: two thread numbers; `drop` undoes it.
        if !unsafe { AttachThreadInput(ours, theirs, true) }.as_bool() {
            return Err(
                "Windows did not let Mime share the program's key table (it may just have closed)."
                    .into(),
            );
        }
        let before = RefCell::default();
        Ok(KeyTable {
            ours,
            theirs,
            before,
        })
    }

    /// The program's key `code` (below 256) is down, or up.
    pub fn set(&self, code: u32, down: bool) {
        if let Some(old) = change_key(code, if down { 0x80 } else { 0 }) {
            let mut before = self.before.borrow_mut();
            if before.iter().all(|(known, _)| *known != code) {
                before.push((code, old));
            }
        }
    }

    /// Make a window of that program its active one. It doesn't come to the front.
    pub fn activate(&self, hwnd: HWND) {
        // SAFETY: only a window handle; Windows checks it.
        let _ = unsafe { SetActiveWindow(hwnd) };
    }

    /// Give a window of that program its keyboard focus.
    pub fn focus(&self, hwnd: HWND) {
        // SAFETY: only a window handle; Windows checks it.
        let _ = unsafe { SetFocus(Some(hwnd)) };
    }
}

impl Drop for KeyTable {
    fn drop(&mut self) {
        for (code, old) in self.before.take() {
            change_key(code, old);
        }
        // SAFETY: undoes exactly what `share` did.
        let _ = unsafe { AttachThreadInput(self.ours, self.theirs, false) };
    }
}

/// Change one key in the table this thread uses now. Gives how it was.
fn change_key(code: u32, state: u8) -> Option<u8> {
    let mut keys = [0u8; 256];
    // SAFETY: our own array, with the size Windows expects.
    unsafe { GetKeyboardState(&mut keys) }.ok()?;
    let old = std::mem::replace(keys.get_mut(code as usize)?, state);
    // SAFETY: as above.
    unsafe { SetKeyboardState(&keys) }.ok()?;
    Some(old)
}

/// AttachThreadInput needs this thread to have a message queue. Looking into it
/// creates it.
pub fn make_message_queue() {
    let mut message = MSG::default();
    // SAFETY: fills in our own struct.
    let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names() {
        for (name, wanted) in [
            ("enter", Some(0x0D)),
            ("pagedown", Some(0x22)),
            ("f1", Some(0x70)),
            ("f12", Some(0x7B)),
            ("f13", None),
            ("a", Some(0x41)),
            ("7", Some(0x37)),
            ("ab", None),
            ("é", None),
            ("", None),
            ("ctrl", None),
        ] {
            assert_eq!(code(name), wanted, "{name}");
        }
    }

    #[test]
    fn keys_are_split() {
        let found = |keys: &str| split(keys).map(|(held, last)| (held.join(" "), last));
        assert_eq!(
            found(" Ctrl + Shift+S"),
            Some(("ctrl shift".into(), "s".into()))
        );
        assert_eq!(found("enter"), Some((String::new(), "enter".into())));
        assert_eq!((found(" + "), found("")), (None, None));
    }

    #[test]
    fn a_key_is_again_as_it_was() {
        make_message_queue();
        let before = change_key(SHIFT, 0x80).unwrap();
        assert_eq!(change_key(SHIFT, before), Some(0x80));
        assert_eq!(change_key(SHIFT, before), Some(before));
        assert_eq!(change_key(256, 0), None, "there is no such key");
    }
}
