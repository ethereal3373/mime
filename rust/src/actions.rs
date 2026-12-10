//! actions.rs - what the agent can do (like mime/actions.py). Rust step 4
//! adds the frame every action runs in; the actions themselves come next
//! (screenshot, click and scroll in step 5, typing and keys in step 6...).
//!
//! Every action runs inside the guard (guard.rs). If the guard sees the
//! action break a rule (fake input, or the target coming to the front),
//! everything is STOPPED, exactly as if the user had pressed the stop key.

#![allow(dead_code)] // the first actions that use this arrive in Rust step 5

use windows::Win32::Foundation::HWND;

use crate::guard;
use crate::safety::Safety;
use crate::win32;

/// Why an action didn't happen, in the words Claude gets.
pub enum ActionError {
    /// It can't be done in the background (there is NO real-input fallback).
    NotPossible(String),
    /// The guard caught it breaking a rule: everything is now stopped.
    Violation(String),
    /// Something else, e.g. a point outside the window.
    Other(String),
}

/// Run `action` on `hwnd` inside the guard. Returns its result and the
/// guard's summary line, which ends the answer Claude gets.
pub fn guarded<T>(safety: &Safety, hwnd: HWND, action: impl FnOnce() -> T) -> Result<(T, String), ActionError> {
    let target_pid = win32::process_id(hwnd);
    let (result, report) = guard::watch(target_pid, action)
        .map_err(|error| ActionError::Other(format!("The guard could not start ({error}), so this action was not checked.")))?;
    let violations = report.tool_violations();
    if !violations.is_empty() {
        safety.stop("because the guard caught a rule break");
        return Err(ActionError::Violation(format!(
            "The guard caught this action breaking the rules ({}). Everything is STOPPED.",
            violations.join("; ")
        )));
    }
    Ok((result, report.summary()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_rule_break_stops_everything() {
        let safety = Safety::load(Path::new("no-such-config.json")).expect("no file = no rules");
        let desktop = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow() };

        let fine = guarded(&safety, desktop, || 7);
        assert!(matches!(&fine, Ok((7, summary)) if summary.starts_with("guard: PASS")));
        assert!(!safety.is_stopped());

        let broken = guarded(&safety, desktop, crate::guard::tests::send_harmless_f24_release);
        match broken {
            Err(ActionError::Violation(text)) => assert_eq!(
                text,
                "The guard caught this action breaking the rules (1 fake keyboard event(s)). Everything is STOPPED."
            ),
            _ => panic!("the fake key was not caught"),
        }
        assert!(safety.is_stopped(), "a rule break must stop everything");
    }
}
