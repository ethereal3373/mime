//! actions.rs - what the agent can do (like mime/actions.py), using only the
//! methods that passed the guard in Stage 1 (docs/stage-1-summary.md):
//!
//!   screenshot  PrintWindow, as PNG bytes (never saved to disk)
//!   click       posted mouse-button messages to the control under the point
//!   scroll      posted scroll-bar or mouse-wheel messages
//!   (typing and keys: Rust step 6; Word and Excel: Rust step 8)
//!
//! Every action:
//!   1. asks safety.check(): window allowed? stop key not pressed?
//!   2. refuses what can't be done in the background (minimized windows,
//!      Chromium/Electron windows...). There is NO fallback to real input.
//!   3. runs inside the guard (guard.rs). If the guard sees the action break
//!      a rule (fake input, the target coming to the front), everything is
//!      STOPPED, exactly as if the user had pressed the stop key.
//!
//! x, y are pixels from the window's top-left corner, as in its screenshot.

use std::thread::sleep;
use std::time::Duration;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Threading::{AttachThreadInput, GetCurrentThreadId};
use windows::Win32::UI::Input::KeyboardAndMouse::SetActiveWindow;
use windows::Win32::UI::WindowsAndMessaging::{MSG, PM_NOREMOVE, PeekMessageW};

use crate::guard;
use crate::picture;
use crate::safety::{Refusal, Safety};
use crate::win32;

pub const CHROMIUM_CLASSES: &[&str] = &["Chrome_WidgetWin_0", "Chrome_WidgetWin_1", "Chrome_RenderWidgetHostHWND"];

/// Word's page and Excel's grid: clicking there can open a link, which the
/// Python version checks with Office's own help (mime/office.py). That comes
/// to Rust in step 8; until then Rust doesn't click there at all.
const OFFICE_CLICK_AREAS: &[&str] = &["_WwG", "EXCEL7"];

/// Why an action didn't happen. `text()` gives the words Claude gets, the
/// same as the Python version's.
pub enum ActionError {
    /// The stop key was pressed.
    Stopped(String),
    /// Not one of the windows the user allowed.
    NotAllowed(String),
    /// It can't be done in the background (there is NO real-input fallback).
    NotPossible(String),
    /// The guard caught it breaking a rule: everything is now stopped.
    Violation(String),
    /// Something else, e.g. a point outside the window.
    Other(String),
}

impl ActionError {
    pub fn text(&self) -> String {
        match self {
            ActionError::Stopped(text) | ActionError::Violation(text) => format!("STOPPED: {text}"),
            ActionError::NotAllowed(text) => format!("Not allowed: {text}"),
            ActionError::NotPossible(text) => format!("Not possible in the background: {text}"),
            ActionError::Other(text) => text.clone(),
        }
    }
}

impl From<Refusal> for ActionError {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Stopped(text) => ActionError::Stopped(text),
            Refusal::NotAllowed(text) => ActionError::NotAllowed(text),
        }
    }
}

fn not_possible(text: &str) -> ActionError {
    ActionError::NotPossible(text.into())
}

fn is_chromium(hwnd: HWND) -> bool {
    CHROMIUM_CLASSES.contains(&win32::class_name(hwnd).as_str())
}

/// Edit, RichEdit20W, RICHEDIT50W, RichEditD2DPT (Notepad)... all contain "edit".
fn is_text_field(hwnd: HWND) -> bool {
    win32::class_name(hwnd).to_lowercase().contains("edit")
}

/// The checks before every action (Python: Actions._prepare).
fn prepare(safety: &Safety, hwnd: HWND, needs_input: bool) -> Result<(), ActionError> {
    safety.check(hwnd)?;
    if win32::is_minimized(hwnd) {
        return Err(not_possible(
            "The window is minimized. Minimized windows can't be seen or used in the background; the user must restore it.",
        ));
    }
    if needs_input && is_chromium(hwnd) {
        return Err(not_possible(
            "This is a Chromium/Electron window (Chrome, Edge, VS Code...). They come to the front or ignore \
             background clicks and typing, so this is not possible in the background. Reading and screenshots work.",
        ));
    }
    Ok(())
}

/// Window pixels -> screen pixels, refusing points outside the window.
fn to_screen(hwnd: HWND, x: i64, y: i64) -> Result<(i32, i32), ActionError> {
    let (left, top, right, bottom) = win32::window_rect(hwnd);
    let (width, height) = ((right - left) as i64, (bottom - top) as i64);
    if !(0 <= x && x < width && 0 <= y && y < height) {
        return Err(ActionError::Other(format!("({x}, {y}) is outside the window ({width} x {height}).")));
    }
    Ok((left + x as i32, top + y as i32))
}

/// The control under a window point; refuses Chromium/Electron areas.
fn control_at(hwnd: HWND, sx: i32, sy: i32) -> Result<(HWND, i32, i32), ActionError> {
    let found = win32::deepest_child_at(hwnd, sx, sy);
    if is_chromium(found.0) {
        return Err(not_possible("That point is a Chromium/Electron area; not possible in the background."));
    }
    Ok(found)
}

const NOT_PREPARED: &str = "This window could not be made ready for background input (Windows refused), so a \
                            click or key there could bring it to the front.";

/// Make `hwnd` its own program's active window WITHOUT bringing it forward
/// (Python: Actions._make_active_quietly, since v0.9.1).
///
/// Each program remembers which of its windows is "active"; when the user
/// switches to another program, that is cleared. A click (or key) into a
/// text field makes the field take the keyboard focus, which activates its
/// window - and a program activating itself is allowed to take the front.
/// So Mime does the activating first, on the program's behalf: it shares the
/// program's input state for a moment (AttachThreadInput) and calls
/// SetActiveWindow. Mime itself has no right to the front, so Windows keeps
/// the window in the background (measured: docs/STEP_LOG.md, v0.9.1).
///
/// Windows then announces "a window came to the front" although none did,
/// so this runs BEFORE the guard starts, with its own check: if the front
/// window changed anyway, everything stops.
fn make_active_quietly(safety: &Safety, hwnd: HWND) -> Result<(), ActionError> {
    let their_thread = win32::thread_id(hwnd);
    let active_here = || match win32::active_window_of_thread(their_thread) {
        // the window itself, or one of its own dialogs, is active
        Some(active) => active == hwnd || win32::root_owner(active) == hwnd,
        None => false,
    };
    if active_here() {
        return Ok(());
    }
    let front = win32::foreground_window();
    unsafe {
        // AttachThreadInput needs our thread to have a message queue; this creates one.
        let mut message = MSG::default();
        let _ = PeekMessageW(&mut message, None, 0, 0, PM_NOREMOVE);
        let our_thread = GetCurrentThreadId();
        if !AttachThreadInput(our_thread, their_thread, true).as_bool() {
            return Err(not_possible(NOT_PREPARED));
        }
        let _ = SetActiveWindow(hwnd);
        let _ = AttachThreadInput(our_thread, their_thread, false);
    }
    sleep(Duration::from_millis(50));
    if win32::foreground_window() != front {
        safety.stop("because preparing a window brought it to the front");
        return Err(ActionError::Violation(
            "Preparing the window for background input brought it to the front. Everything is STOPPED.".into(),
        ));
    }
    if !active_here() {
        return Err(not_possible(NOT_PREPARED));
    }
    Ok(())
}

/// For actions that send input (click, scroll, typing, keys): first make the
/// window active inside its own program, quietly, then run inside the guard.
pub fn guarded_input<T>(safety: &Safety, hwnd: HWND, action: impl FnOnce() -> T) -> Result<(T, String), ActionError> {
    make_active_quietly(safety, hwnd)?;
    guarded(safety, hwnd, action)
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

/// A picture of the window as PNG bytes, even if other windows cover it.
pub fn screenshot(safety: &Safety, hwnd: HWND) -> Result<Vec<u8>, ActionError> {
    prepare(safety, hwnd, false)?;
    let (pixels, width, height) = picture::capture_pixels(hwnd).ok_or_else(|| not_possible("PrintWindow failed for this window."))?;
    Ok(picture::encode_png(&pixels, width, height))
}

pub fn click(safety: &Safety, hwnd: HWND, x: i64, y: i64, button: &str, double: bool) -> Result<String, ActionError> {
    prepare(safety, hwnd, true)?;
    let (sx, sy) = to_screen(hwnd, x, y)?;
    let (control, cx, cy) = control_at(hwnd, sx, sy)?;
    let class = win32::class_name(control);
    if OFFICE_CLICK_AREAS.contains(&class.as_str()) {
        return Err(ActionError::Other(
            "Clicking inside a Word page or an Excel sheet isn't in the Rust version of Mime yet \
             (see docs/rust-plan.md). Use the released Python version for now."
                .into(),
        ));
    }
    let (down, up, flag) = match button {
        "left" => (win32::WM_LBUTTONDOWN, win32::WM_LBUTTONUP, win32::MK_LBUTTON),
        "right" => (win32::WM_RBUTTONDOWN, win32::WM_RBUTTONUP, win32::MK_RBUTTON),
        _ => return Err(ActionError::Other("button must be 'left' or 'right'".into())),
    };
    let point = win32::make_lparam(cx, cy);
    let (sent, guard) = guarded_input(safety, hwnd, || -> Result<(), String> {
        win32::post_message(control, down, flag, point)?;
        win32::post_message(control, up, 0, point)?;
        if double {
            win32::post_message(control, win32::WM_LBUTTONDBLCLK, flag, point)?;
            win32::post_message(control, up, 0, point)?;
        }
        sleep(Duration::from_millis(200));
        Ok(())
    })?;
    sent.map_err(ActionError::Other)?;
    let what = if double { "double-click".to_string() } else { format!("{button} click") };
    Ok(format!("{what} sent to a '{class}' control at ({x}, {y}). {guard}"))
}

/// amount = number of wheel notches (1-50).
pub fn scroll(safety: &Safety, hwnd: HWND, x: i64, y: i64, direction: &str, amount: i64) -> Result<String, ActionError> {
    prepare(safety, hwnd, true)?;
    if direction != "up" && direction != "down" {
        return Err(ActionError::Other("direction must be 'up' or 'down'".into()));
    }
    let amount = amount.clamp(1, 50);
    let (sx, sy) = to_screen(hwnd, x, y)?;
    let (control, _, _) = control_at(hwnd, sx, sy)?;
    let down = direction == "down";
    let (sent, guard) = guarded_input(safety, hwnd, || -> Result<(), String> {
        if is_text_field(control) {
            // text fields: scroll-bar messages (tested in Notepad)
            let code = if down { win32::SB_LINEDOWN } else { win32::SB_LINEUP };
            for _ in 0..amount * 3 {
                win32::post_message(control, win32::WM_VSCROLL, code, 0)?;
            }
        } else {
            // lists etc.: mouse wheel (tested in Explorer)
            let delta = if down { -win32::WHEEL_DELTA } else { win32::WHEEL_DELTA };
            for _ in 0..amount {
                win32::post_message(control, win32::WM_MOUSEWHEEL, ((delta & 0xFFFF) as usize) << 16, win32::make_lparam(sx, sy))?;
                sleep(Duration::from_millis(30));
            }
        }
        sleep(Duration::from_millis(200));
        Ok(())
    })?;
    sent.map_err(ActionError::Other)?;
    Ok(format!("Scrolled {direction} by {amount} in a '{}' control. {guard}", win32::class_name(control)))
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
            Err(error) => assert_eq!(
                error.text(),
                "STOPPED: The guard caught this action breaking the rules (1 fake keyboard event(s)). Everything is STOPPED."
            ),
            _ => panic!("the fake key was not caught"),
        }
        assert!(safety.is_stopped(), "a rule break must stop everything");
    }

    #[test]
    fn windows_not_allowed_are_refused_before_anything_happens() {
        let safety = Safety::load(Path::new("no-such-config.json")).expect("no file = no rules");
        let desktop = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow() };
        for result in [click(&safety, desktop, 1, 1, "left", false), scroll(&safety, desktop, 1, 1, "down", 3)] {
            assert!(matches!(result, Err(ActionError::NotAllowed(_))));
        }
        assert!(matches!(screenshot(&safety, desktop), Err(ActionError::NotAllowed(_))));
    }
}
