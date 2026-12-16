//! hotkeys.rs - the user's keys, and "only one server acts at a time".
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
//! "Local\MimeServer". Windows frees it when the server ends, even by a crash.

use std::sync::{Arc, Mutex, mpsc};

use windows::Win32::Foundation::{HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId, WaitForSingleObject};
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, UnregisterHotKey};
use windows::Win32::UI::WindowsAndMessaging::{
    GetMessageW, MSG, PostThreadMessageW, WM_HOTKEY, WM_QUIT,
};
use windows::core::w;

use crate::keys;
use crate::safety::Safety;
use crate::shortcuts::{self, For, Shortcut};

/// To the listening thread: there is a Wish.
const SWITCH: u32 = 0x8001; // WM_APP + 1

/// The named lock. A handle is only a number, so it can be passed between
/// threads; Windows itself keeps track of which thread owns the lock.
pub struct Marker(HANDLE);
// SAFETY: a handle is only a number, and Windows lets any thread use it.
unsafe impl Send for Marker {}
// SAFETY: as above.
unsafe impl Sync for Marker {}

impl Marker {
    /// Called at start: the lock exists while any Mime server runs (`mime
    /// check` looks for it). Nobody owns it yet.
    pub fn create() -> Marker {
        // SAFETY: a constant name.
        Marker(unsafe { CreateMutexW(None, false, w!("Local\\MimeServer")) }.unwrap_or_default())
    }

    /// True if this server now leads (or already did). Always call it from
    /// the same thread: the lock belongs to the thread that took it. A lock
    /// left behind by a crashed server ("abandoned") counts as free.
    pub fn try_take_lead(&self) -> bool {
        if self.0.is_invalid() {
            return false;
        }
        // SAFETY: an open handle (checked above), and no waiting.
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
            // SAFETY: only numbers.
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
    // SAFETY: only numbers. The wish itself is in SHARED.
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
        give_back(TRY);
    }
    free
}

fn register(id: i32, shortcut: Shortcut) -> bool {
    let (held, key) = shortcut.for_windows();
    // SAFETY: only numbers; without a window, the messages come to this thread.
    unsafe { RegisterHotKey(None, id, held, key) }.is_ok()
}

fn give_back(id: i32) {
    // SAFETY: only a number: a shortcut this thread doesn't have is just an error.
    let _ = unsafe { UnregisterHotKey(None, id) };
}

/// Ask Windows for the user's three shortcuts. Gives which of them Mime has now.
fn register_all(safety: &Safety) -> [bool; 3] {
    let shortcuts = safety.settings().shortcuts;
    let works = For::ALL.map(|what| register(what as i32, shortcuts.of(what)));
    let taken = For::ALL.into_iter().zip(works).filter(|(_, works)| !works);
    let problems: Vec<String> = taken
        .map(|(what, _)| {
            let (keys, name) = (shortcuts.of(what), what.key());
            format!("{keys} ({name}) is already used by another program")
        })
        .collect();
    let [stop, allow, preview] = For::ALL.map(|what| shortcuts.of(what));
    safety.set_hotkey_status(if problems.is_empty() {
        format!("{stop} = stop, {allow} = allow/remove front window, {preview} = show/hide preview")
    } else {
        problems.join("; ")
    });
    if !works[For::Stop as usize - 1] {
        // Without a working stop key the tool must not act at all.
        safety.refuse_everything();
        eprintln!("mime: stop hotkey unavailable -> refusing all actions");
    }
    works
}

/// The thread that waits for the shortcuts. Only it can register them.
fn listen(safety: Arc<Safety>, ready: mpsc::Sender<u32>) {
    let works = register_all(&safety);
    // Windows sends back a number: 1, 2 or 3, or 10 more after a switch (so the
    // new shortcut can be taken before the old one is given back).
    let mut numbers = For::ALL.map(|what| what as i32);
    keys::make_message_queue(); // (so nothing posted from now on is lost)
    // SAFETY: nothing but numbers go in and out.
    let thread_id = unsafe { GetCurrentThreadId() };
    *shared() = Shared {
        thread_id,
        works,
        wish: None,
    };
    let _ = ready.send(thread_id);

    let mut message = MSG::default();
    // SAFETY: fills in our own struct.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        match (message.message, message.wParam.0 as i32 % 10) {
            (SWITCH, _) => {
                let wish = shared().wish.take();
                if let Some(wish) = wish {
                    let number = &mut numbers[wish.what as usize - 1];
                    let _ = wish.answer.send(switch_now(number, &wish));
                }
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
        give_back(number);
    }
}

/// `number`: what Windows calls the shortcut of now; then, that of the new one.
fn switch_now(number: &mut i32, wish: &Wish) -> Result<(), String> {
    let other = if *number < 10 {
        *number + 10
    } else {
        *number - 10
    };
    let shortcut = wish.shortcut;
    if !register(other, shortcut) {
        return Err(format!(
            "Another program uses {shortcut}. Nothing was changed."
        ));
    }
    give_back(*number);
    *number = other;
    shared().works[wish.what as usize - 1] = true;
    Ok(())
}
