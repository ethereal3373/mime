//! guard.rs - proves that an action did not touch the user's cursor, keyboard
//! or front window (like mime/guard.py).
//!
//!     let (result, report) = guard::watch(target, || do_the_action());
//!     if !report.tool_violations().is_empty() { ... }   // broke the rules: stop
//!
//! While the action runs, it watches:
//!   1. "injected" mouse/keyboard events: made by a program, never by hands.
//!      Any during an action = the TOOL broke the rules. Only that flag is
//!      looked at; which key it was is never read.
//!   2. front-window changes, and the program of the new front window. The
//!      target's own program coming to the front = the TOOL did it. Another
//!      program coming to the front = maybe the USER (only reported).
//!   3. cursor position before and after (only reported).
//!
//! The watchers are Windows "hooks". They live on a helper thread with its
//! own message loop, only while one action runs, then they are removed.

use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Mutex, mpsc};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::Accessibility::{HWINEVENTHOOK, SetWinEventHook, UnhookWinEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, DispatchMessageW, EVENT_SYSTEM_FOREGROUND, GetCursorPos, GetMessageW,
    KBDLLHOOKSTRUCT, LLKHF_INJECTED, LLMHF_INJECTED, MSG, MSLLHOOKSTRUCT, PostThreadMessageW,
    SetWindowsHookExW, TranslateMessage, UnhookWindowsHookEx, WH_KEYBOARD_LL, WH_MOUSE_LL,
    WINEVENT_OUTOFCONTEXT, WM_QUIT,
};

use crate::win32;

/// Wait a moment after the action, for late events.
const SETTLE: Duration = Duration::from_millis(300);

// What the watchers count. Windows calls the watchers as plain functions, so
// the counts live here; ONE_AT_A_TIME makes sure only one guard counts.
static INJECTED_MOUSE: AtomicU32 = AtomicU32::new(0);
static INJECTED_KEYS: AtomicU32 = AtomicU32::new(0);
static FOREGROUND_CHANGES: Mutex<Vec<(isize, u32)>> = Mutex::new(Vec::new());
static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

unsafe extern "system" fn on_mouse(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        let event = unsafe { &*(lparam.0 as *const MSLLHOOKSTRUCT) };
        if event.flags & LLMHF_INJECTED != 0 {
            INJECTED_MOUSE.fetch_add(1, Ordering::SeqCst);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn on_key(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code >= 0 {
        // Only the "made by a program" flag; vkCode (which key) is never read.
        let event = unsafe { &*(lparam.0 as *const KBDLLHOOKSTRUCT) };
        if event.flags.0 & LLKHF_INJECTED.0 != 0 {
            INJECTED_KEYS.fetch_add(1, Ordering::SeqCst);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

unsafe extern "system" fn on_foreground(
    _hook: HWINEVENTHOOK, _event: u32, hwnd: HWND, _object: i32, _child: i32, _thread: u32, _time: u32,
) {
    let pid = if hwnd.0.is_null() { 0 } else { win32::process_id(hwnd) };
    FOREGROUND_CHANGES.lock().unwrap_or_else(|p| p.into_inner()).push((hwnd.0 as isize, pid));
}

/// The helper thread: install the watchers, run a message loop (Windows
/// delivers hook events through it), remove them when told to quit.
fn run_watchers(ready: mpsc::Sender<Result<u32, String>>) {
    unsafe {
        let module = GetModuleHandleW(None).ok().map(|m| m.into());
        let mouse = SetWindowsHookExW(WH_MOUSE_LL, Some(on_mouse), module, 0);
        let keys = SetWindowsHookExW(WH_KEYBOARD_LL, Some(on_key), module, 0);
        let front = SetWinEventHook(EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND, None,
                                    Some(on_foreground), 0, 0, WINEVENT_OUTOFCONTEXT);
        let ok = mouse.is_ok() && keys.is_ok() && !front.is_invalid();
        let _ = ready.send(if ok { Ok(GetCurrentThreadId()) } else { Err("could not install the guard's watchers".into()) });
        if ok {
            let mut message = MSG::default();
            while GetMessageW(&mut message, None, 0, 0).0 > 0 {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        if let Ok(hook) = mouse {
            let _ = UnhookWindowsHookEx(hook);
        }
        if let Ok(hook) = keys {
            let _ = UnhookWindowsHookEx(hook);
        }
        if !front.is_invalid() {
            let _ = UnhookWinEvent(front);
        }
    }
}

fn cursor() -> (i32, i32) {
    let mut point = POINT::default();
    let _ = unsafe { GetCursorPos(&mut point) };
    (point.x, point.y)
}

/// What the guard saw during one action.
pub struct Report {
    targets: Vec<u32>,
    injected_mouse: u32,
    injected_keys: u32,
    foreground_changes: Vec<(isize, u32)>,
    cursor_moved: bool,
}

impl Report {
    /// Programs that only existed once the action ran (start_program).
    pub fn add_targets(&mut self, pids: &[u32]) {
        self.targets.extend(pids);
    }

    /// Rule breaks the tool certainly caused.
    pub fn tool_violations(&self) -> Vec<String> {
        let mut found = Vec::new();
        if self.injected_mouse > 0 {
            found.push(format!("{} fake mouse event(s)", self.injected_mouse));
        }
        if self.injected_keys > 0 {
            found.push(format!("{} fake keyboard event(s)", self.injected_keys));
        }
        let own = self.foreground_changes.iter().filter(|(_, pid)| self.targets.contains(pid)).count();
        if own > 0 {
            found.push(format!("the target's program came to the front {own} time(s)"));
        }
        found
    }

    /// Changes probably made by the user (allowed, only reported).
    pub fn maybe_user(&self) -> Vec<String> {
        let mut found = Vec::new();
        let mut others: Vec<String> = self
            .foreground_changes
            .iter()
            .filter(|(_, pid)| !self.targets.contains(pid))
            .map(|(_, pid)| *pid)
            .collect::<std::collections::BTreeSet<u32>>()
            .into_iter()
            .map(win32::process_name)
            .collect();
        if !others.is_empty() {
            others.sort();
            found.push(format!("another program came to the front ({})", others.join(", ")));
        }
        if self.cursor_moved {
            found.push("the cursor moved (no fake mouse events, so it was the user)".into());
        }
        found
    }

    /// The line that ends every action's answer, word for word as in Python.
    pub fn summary(&self) -> String {
        let violations = self.tool_violations();
        if !violations.is_empty() {
            return format!("guard: FAIL - {}", violations.join("; "));
        }
        let mut text = String::from("guard: PASS (no fake input, target did not come to the front)");
        let notes = self.maybe_user();
        if !notes.is_empty() {
            text.push_str(&format!(" - note: {}", notes.join("; ")));
        }
        text
    }
}

/// Watch one action aimed at a window of the program `target_pid`.
pub fn watch<T>(target_pid: u32, action: impl FnOnce() -> T) -> Result<(T, Report), String> {
    let _only_this_guard = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
    INJECTED_MOUSE.store(0, Ordering::SeqCst);
    INJECTED_KEYS.store(0, Ordering::SeqCst);
    FOREGROUND_CHANGES.lock().unwrap_or_else(|p| p.into_inner()).clear();

    let (ready, started) = mpsc::channel();
    let helper = std::thread::Builder::new()
        .name("guard".into())
        .spawn(move || run_watchers(ready))
        .map_err(|error| error.to_string())?;
    let thread_id = started.recv_timeout(Duration::from_secs(2)).map_err(|_| "the guard did not start".to_string())??;

    let before = cursor();
    let result = action();
    std::thread::sleep(SETTLE);
    let after = cursor();
    let _ = unsafe { PostThreadMessageW(thread_id, WM_QUIT, WPARAM(0), LPARAM(0)) };
    let _ = helper.join();

    let report = Report {
        targets: vec![target_pid],
        injected_mouse: INJECTED_MOUSE.load(Ordering::SeqCst),
        injected_keys: INJECTED_KEYS.load(Ordering::SeqCst),
        foreground_changes: std::mem::take(&mut *FOREGROUND_CHANGES.lock().unwrap_or_else(|p| p.into_inner())),
        cursor_moved: before != after,
    };
    Ok((result, report))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use windows::Win32::UI::Input::KeyboardAndMouse::{
        INPUT, INPUT_0, INPUT_KEYBOARD, KEYBDINPUT, KEYEVENTF_KEYUP, SendInput, VK_F24,
    };

    /// ONE harmless fake key RELEASE of F24 (a key normal keyboards don't
    /// have, never pressed). This test is the only place in the Rust version
    /// that makes fake input, only to prove the alarm rings; it is not part of
    /// mime.exe (tests are built separately).
    pub(crate) fn send_harmless_f24_release() {
        let fake = INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: VK_F24, wScan: 0, dwFlags: KEYEVENTF_KEYUP, time: 0, dwExtraInfo: 0 } },
        };
        let sent = unsafe { SendInput(&[fake], std::mem::size_of::<INPUT>() as i32) };
        assert_eq!(sent, 1, "SendInput failed");
    }

    #[test]
    fn quiet_passes_and_fake_input_fails() {
        let (_, quiet) = watch(0, || std::thread::sleep(Duration::from_millis(500))).expect("guard starts");
        assert!(quiet.tool_violations().is_empty(), "nothing happened, but: {}", quiet.summary());
        assert!(quiet.summary().starts_with("guard: PASS (no fake input, target did not come to the front)"));

        let (_, alarm) = watch(0, send_harmless_f24_release).expect("guard starts");
        assert_eq!(alarm.tool_violations(), vec!["1 fake keyboard event(s)".to_string()]);
        assert_eq!(alarm.summary(), "guard: FAIL - 1 fake keyboard event(s)");
    }

    #[test]
    fn the_targets_program_in_front_is_a_violation() {
        let report = Report { targets: vec![42], injected_mouse: 0, injected_keys: 0,
                              foreground_changes: vec![(1, 42), (2, 42)], cursor_moved: false };
        assert_eq!(report.summary(), "guard: FAIL - the target's program came to the front 2 time(s)");
        let user = Report { targets: vec![42], injected_mouse: 0, injected_keys: 0,
                            foreground_changes: vec![], cursor_moved: true };
        assert_eq!(user.summary(), "guard: PASS (no fake input, target did not come to the front) - note: the cursor moved (no fake mouse events, so it was the user)");
    }
}
