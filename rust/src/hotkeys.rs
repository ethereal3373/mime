//! hotkeys.rs - the user's keys, and "only one server acts at a time"
//! (like HotkeyThread in mime/safety.py and the lead in mime/check.py).
//!
//! Hotkeys: Ctrl+Alt+F12 stops everything, Ctrl+Alt+F11 allows (or removes)
//! the window in front, Ctrl+Alt+F10 shows/hides the preview (preview.rs).
//! The user can choose others (shortcuts.rs), also while Mime runs.
//! RegisterHotKey asks Windows to tell Mime when exactly these keys are
//! pressed. It is NOT a keyboard hook: Mime never sees any other key. While
//! waiting, the thread sleeps inside GetMessageW and uses no CPU.
//!
//! The lead: each Claude Code session starts its own server, but only ONE may
//! act. They agree through a named lock ("mutex") that Windows keeps:
//! "Local\MimeServer", the same name as the Python version, so a Python and
//! a Rust server never both act. Windows frees it when the server ends, even
//! by a crash.

use std::sync::{Arc, Mutex, mpsc};

use windows::Win32::Foundation::{HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId, WaitForSingleObject};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PM_NOREMOVE, PeekMessageW, PostThreadMessageW, WM_HOTKEY, WM_QUIT,
};
use windows::core::w;

use crate::safety::Safety;
use crate::shortcuts::{self, For, Shortcut};

/// To the listening thread: there is a Wish.
const SWITCH: u32 = 0x8001; // WM_APP + 1

/// The named lock. A handle is only a number, so it can be passed between
/// threads; Windows itself keeps track of which thread owns the lock.
pub struct Marker(HANDLE);
unsafe impl Send for Marker {}
unsafe impl Sync for Marker {}

impl Marker {
    /// Called at start: the lock exists while any Mime server runs (`mime
    /// check` looks for it). Nobody owns it yet.
    pub fn create() -> Marker {
        Marker(unsafe { CreateMutexW(None, false, w!("Local\\MimeServer")) }.unwrap_or_default())
    }

    /// True if this server now leads (or already did). Always call it from
    /// the same thread: the lock belongs to the thread that took it. A lock
    /// left behind by a crashed server ("abandoned") counts as free.
    pub fn try_take_lead(&self) -> bool {
        if self.0.is_invalid() {
            return false;
        }
        let result = unsafe { WaitForSingleObject(self.0, 0) };
        result == WAIT_OBJECT_0 || result == WAIT_ABANDONED
    }
}

/// The running hotkey thread; dropping it does nothing, `stop_listening` ends it.
pub struct Hotkeys {
    thread_id: u32,
}

impl Hotkeys {
    /// Register the keys and start listening. Waits (at most 5 s) until the
    /// keys are registered, so the log line after it is right.
    pub fn start(safety: Arc<Safety>) -> Hotkeys {
        let (ready, registered) = mpsc::channel();
        let _ = std::thread::Builder::new()
            .name("hotkeys".into())
            .spawn(move || listen(safety, ready));
        Hotkeys {
            thread_id: registered
                .recv_timeout(std::time::Duration::from_secs(5))
                .unwrap_or(0),
        }
    }

    pub fn stop_listening(&self) {
        if self.thread_id != 0 {
            let _ = unsafe {
                PostThreadMessageW(
                    self.thread_id,
                    WM_QUIT,
                    Default::default(),
                    Default::default(),
                )
            };
        }
    }
}

/// Another shortcut for one of the three, while Mime runs.
struct Wish {
    what: For,
    shortcut: Shortcut,
    answer: mpsc::Sender<Result<(), String>>,
}

/// What the listening thread and the settings window share.
struct Shared {
    thread_id: u32,
    /// Which of the three Windows gave to Mime.
    works: [bool; 3],
    wish: Option<Wish>,
}

static SHARED: Mutex<Shared> = Mutex::new(Shared {
    thread_id: 0,
    works: [false; 3],
    wish: None,
});

fn shared() -> std::sync::MutexGuard<'static, Shared> {
    SHARED.lock().unwrap_or_else(|p| p.into_inner())
}

/// Did Windows give this shortcut to Mime? (Not if another program has it.)
pub fn works(what: For) -> bool {
    shared().works[what as usize - 1]
}

/// Use another shortcut from now on; only the thread that listens can do that.
/// The old one is given back only when the new one works, so there is always a
/// stop key. An error says why nothing changed.
pub fn switch(what: For, shortcut: Shortcut) -> Result<(), String> {
    let (answer, done) = mpsc::channel();
    let thread_id = {
        let mut shared = shared();
        shared.wish = Some(Wish {
            what,
            shortcut,
            answer,
        });
        shared.thread_id
    };
    unsafe { PostThreadMessageW(thread_id, SWITCH, Default::default(), Default::default()) }
        .map_err(|_| "Mime isn't listening to shortcuts now.".to_string())?;
    done.recv_timeout(std::time::Duration::from_secs(5))
        .unwrap_or_else(|_| Err("Windows didn't answer. Try again.".into()))
}

/// Could Mime have this one? (Tried out and given back at once.)
pub fn is_free(shortcut: Shortcut) -> bool {
    const TRY: i32 = 0xA000;
    let free = register(TRY, shortcut);
    if free {
        let _ = unsafe { UnregisterHotKey(None, TRY) };
    }
    free
}

fn register(id: i32, shortcut: Shortcut) -> bool {
    let (held, key) = shortcut.for_windows();
    unsafe { RegisterHotKey(None, id, held, key) }.is_ok()
}

fn listen(safety: Arc<Safety>, ready: mpsc::Sender<u32>) {
    let shortcuts = safety.settings().shortcuts;
    // Windows sends back a number: 1, 2 or 3, or 10 more after a switch (so the
    // new shortcut can be taken before the old one is given back).
    let mut numbers = For::ALL.map(|what| what as i32);
    let works = For::ALL.map(|what| register(what as i32, shortcuts.of(what)));
    let problems: Vec<String> = For::ALL
        .iter()
        .zip(["stop", "allow window", "preview"])
        .filter(|(what, _)| !works[**what as usize - 1])
        .map(|(what, name)| {
            format!(
                "{} ({name}) is already used by another program",
                shortcuts.of(*what)
            )
        })
        .collect();
    let all = format!(
        "{} = stop, {} = allow/remove front window, {} = show/hide preview",
        shortcuts.of(For::Stop),
        shortcuts.of(For::Allow),
        shortcuts.of(For::Preview)
    );
    *safety
        .hotkey_status
        .lock()
        .unwrap_or_else(|p| p.into_inner()) = if problems.is_empty() {
        all
    } else {
        problems.join("; ")
    };
    if !works[For::Stop as usize - 1] {
        // Without a working stop key the tool must not act at all.
        safety.refuse_everything();
        eprintln!("mime: stop hotkey unavailable -> refusing all actions");
    }
    let mut message = MSG::default();
    // (this makes the thread's message queue, so nothing posted from now on is lost)
    let _ = unsafe { PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE) };
    let thread_id = unsafe { GetCurrentThreadId() };
    *shared() = Shared {
        thread_id,
        works,
        wish: None,
    };
    let _ = ready.send(thread_id);

    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        match (message.message, message.wParam.0 as i32 % 10) {
            (SWITCH, _) => {
                let Some(Wish {
                    what,
                    shortcut,
                    answer,
                }) = shared().wish.take()
                else {
                    continue;
                };
                let number = &mut numbers[what as usize - 1];
                let other = if *number < 10 {
                    *number + 10
                } else {
                    *number - 10
                };
                let result = if register(other, shortcut) {
                    let _ = unsafe { UnregisterHotKey(None, *number) };
                    *number = other;
                    shared().works[what as usize - 1] = true;
                    Ok(())
                } else {
                    Err(format!(
                        "Another program uses {shortcut}. Nothing was changed."
                    ))
                };
                let _ = answer.send(result);
            }
            (WM_HOTKEY, 1) => safety.stop(&format!("by the user ({})", shortcuts::of(For::Stop))),
            (WM_HOTKEY, 2) => {
                safety.toggle_front_window();
                crate::settings::send_back(&safety); // (if that took a window back)
            }
            (WM_HOTKEY, 3) => crate::preview::toggle(),
            _ => {}
        }
    }
    for number in numbers {
        let _ = unsafe { UnregisterHotKey(None, number) };
    }
}
