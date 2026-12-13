//! hotkeys.rs - the user's keys, and "only one server acts at a time"
//! (like HotkeyThread in mime/safety.py and the lead in mime/check.py).
//!
//! Hotkeys: Ctrl+Alt+F12 stops everything, Ctrl+Alt+F11 allows (or removes)
//! the window in front, Ctrl+Alt+F10 shows/hides the preview (preview.rs).
//! RegisterHotKey asks Windows to tell Mime when exactly these keys are
//! pressed. It is NOT a keyboard hook: Mime never sees any other key. While
//! waiting, the thread sleeps inside GetMessageW and uses no CPU.
//!
//! The lead: each Claude Code session starts its own server, but only ONE may
//! act. They agree through a named lock ("mutex") that Windows keeps:
//! "Local\MimeServer", the same name as the Python version, so a Python and
//! a Rust server never both act. Windows frees it when the server ends, even
//! by a crash.

use std::sync::Arc;
use std::sync::mpsc;

use windows::Win32::Foundation::{HANDLE, WAIT_ABANDONED, WAIT_OBJECT_0};
use windows::Win32::System::Threading::{CreateMutexW, GetCurrentThreadId, WaitForSingleObject};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    MOD_ALT, MOD_CONTROL, MOD_NOREPEAT, RegisterHotKey, UnregisterHotKey, VK_F10, VK_F11, VK_F12,
};
use windows::Win32::UI::WindowsAndMessaging::{GetMessageW, MSG, PostThreadMessageW, WM_HOTKEY, WM_QUIT};
use windows::core::w;

use crate::safety::Safety;

const HOTKEY_STOP: i32 = 1;
const HOTKEY_ALLOW: i32 = 2;
const HOTKEY_PREVIEW: i32 = 3;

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
        let _ = std::thread::Builder::new().name("hotkeys".into()).spawn(move || listen(safety, ready));
        Hotkeys { thread_id: registered.recv_timeout(std::time::Duration::from_secs(5)).unwrap_or(0) }
    }

    pub fn stop_listening(&self) {
        if self.thread_id != 0 {
            let _ = unsafe { PostThreadMessageW(self.thread_id, WM_QUIT, Default::default(), Default::default()) };
        }
    }
}

fn register(id: i32, key: u16) -> bool {
    unsafe { RegisterHotKey(None, id, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, key as u32) }.is_ok()
}

fn listen(safety: Arc<Safety>, ready: mpsc::Sender<u32>) {
    let mut problems: Vec<&str> = Vec::new();
    if !register(HOTKEY_STOP, VK_F12.0) {
        problems.push("Ctrl+Alt+F12 (stop) is already used by another program");
    }
    if !register(HOTKEY_ALLOW, VK_F11.0) {
        problems.push("Ctrl+Alt+F11 (allow window) is already used by another program");
    }
    let mut keys = String::from("Ctrl+Alt+F12 = stop, Ctrl+Alt+F11 = allow/remove front window");
    if register(HOTKEY_PREVIEW, VK_F10.0) {
        keys.push_str(", Ctrl+Alt+F10 = show/hide preview");
    } else {
        problems.push("Ctrl+Alt+F10 (preview) is already used by another program");
    }
    *safety.hotkey_status.lock().unwrap_or_else(|p| p.into_inner()) =
        if problems.is_empty() { keys } else { problems.join("; ") };
    if problems.iter().any(|problem| problem.contains("stop")) {
        // Without a working stop key the tool must not act at all.
        safety.refuse_everything();
        eprintln!("mime: stop hotkey unavailable -> refusing all actions");
    }
    let _ = ready.send(unsafe { GetCurrentThreadId() });

    let mut message = MSG::default();
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        if message.message == WM_HOTKEY {
            match message.wParam.0 as i32 {
                HOTKEY_STOP => safety.stop("by the user (Ctrl+Alt+F12)"),
                HOTKEY_ALLOW => {
                    safety.toggle_front_window();
                    crate::settings::send_back(&safety); // (if that took a window back)
                }
                HOTKEY_PREVIEW => crate::preview::toggle(),
                _ => {}
            }
        }
    }
    for id in [HOTKEY_STOP, HOTKEY_ALLOW, HOTKEY_PREVIEW] {
        let _ = unsafe { UnregisterHotKey(None, id) };
    }
}
