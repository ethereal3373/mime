//! actions.rs - what the agent can do, using only the
//! methods that passed the guard in the first experiments (docs/history/):
//!
//!   screenshot  PrintWindow, as PNG bytes (never saved to disk), never half-drawn
//!   click       posted mouse-button messages to the control under the point
//!   scroll      posted scroll-bar or mouse-wheel messages
//!   type_text, press_keys   in typing.rs
//!   move_to_agent_screen / move_back   SetWindowPos, never activating
//!   Word and Excel: the link checks before a click (office.rs)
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
use windows::Win32::UI::WindowsAndMessaging::{LSFW_LOCK, LSFW_UNLOCK, LockSetForegroundWindow};

use crate::guard;
use crate::keys::{self, MouseButton};
use crate::monitors::{self, MoveError, Mover};
use crate::office::{self, OfficeError};
use crate::picture;
use crate::preview;
use crate::request::Point;
use crate::safety::{Refusal, Safety};
use crate::win32;

pub const CHROMIUM_CLASSES: &[&str] = &[
    "Chrome_WidgetWin_0",
    "Chrome_WidgetWin_1",
    "Chrome_RenderWidgetHostHWND",
];

/// Why an action didn't happen. `text()` gives the words Claude gets.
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

pub fn not_possible(text: &str) -> ActionError {
    ActionError::NotPossible(text.into())
}

pub fn is_chromium(hwnd: HWND) -> bool {
    CHROMIUM_CLASSES.contains(&win32::class_name(hwnd).as_str())
}

/// Edit, RichEdit20W, RICHEDIT50W, RichEditD2DPT (Notepad)... all contain "edit".
pub fn is_text_field(hwnd: HWND) -> bool {
    win32::class_name(hwnd).to_lowercase().contains("edit")
}

pub const STUCK: &str = "The program doesn't react right now: it is busy, or stuck. So nothing was done. Try again in a few seconds.";

/// The checks before every action.
pub fn prepare(safety: &Safety, hwnd: HWND, needs_input: bool) -> Result<(), ActionError> {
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
    if needs_input && !win32::reacts(hwnd) {
        return Err(ActionError::Other(STUCK.into()));
    }
    Ok(())
}

/// Window pixels -> screen pixels, refusing points outside the window.
pub fn to_screen(hwnd: HWND, x: i64, y: i64) -> Result<(i32, i32), ActionError> {
    let (left, top, right, bottom) = win32::window_rect(hwnd);
    let (width, height) = ((right - left) as i64, (bottom - top) as i64);
    if !(0 <= x && x < width && 0 <= y && y < height) {
        return Err(ActionError::Other(format!(
            "({x}, {y}) is outside the window ({width} x {height})."
        )));
    }
    Ok((left + x as i32, top + y as i32))
}

/// The control under a window point; refuses Chromium/Electron areas.
fn control_at(hwnd: HWND, sx: i32, sy: i32) -> Result<(HWND, i32, i32), ActionError> {
    let found = win32::deepest_child_at(hwnd, sx, sy);
    if is_chromium(found.0) {
        return Err(not_possible(
            "That point is a Chromium/Electron area; not possible in the background.",
        ));
    }
    Ok(found)
}

const NOT_PREPARED: &str = "This window could not be made ready for background input (Windows refused), so a \
                            click or key there could bring it to the front.";

/// Make `hwnd` its own program's active window WITHOUT bringing it forward
/// (since 0.9.1).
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
    keys::make_message_queue();
    // SAFETY: thread numbers and a window handle; Windows checks them. What is attached or locked
    // is undone right here, whatever happens in between.
    unsafe {
        let our_thread = GetCurrentThreadId();
        // A program started by the app in front may take the front ONCE, and
        // Claude's own app may have started Claude Code (which started Mime)
        // while in front. So the front is locked for these few milliseconds:
        // that only works while Mime holds the right, and gives it up; without
        // it the lock simply fails and this step is quiet anyway.
        let locked = LockSetForegroundWindow(LSFW_LOCK).is_ok();
        let attached = AttachThreadInput(our_thread, their_thread, true).as_bool();
        if attached {
            let _ = SetActiveWindow(hwnd);
            let _ = AttachThreadInput(our_thread, their_thread, false);
        }
        if locked {
            let _ = LockSetForegroundWindow(LSFW_UNLOCK);
        }
        if !attached {
            return Err(not_possible(NOT_PREPARED));
        }
    }
    sleep(Duration::from_millis(50));
    if win32::foreground_window() != front {
        safety.stop_by_guard(); // (a rule break, not the user's stop)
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
pub fn guarded_input<T>(
    safety: &Safety,
    hwnd: HWND,
    action: impl FnOnce() -> T,
) -> Result<(T, String), ActionError> {
    make_active_quietly(safety, hwnd)?;
    guarded(safety, hwnd, action)
}

/// Run `action` on `hwnd` inside the guard. Returns its result and the
/// guard's summary line, which ends the answer Claude gets.
pub fn guarded<T>(
    safety: &Safety,
    hwnd: HWND,
    action: impl FnOnce() -> T,
) -> Result<(T, String), ActionError> {
    let target_pid = win32::process_id(hwnd);
    let (result, report) = guard::watch(target_pid, action).map_err(|error| {
        ActionError::Other(format!(
            "The guard could not start ({error}), so this action was not checked."
        ))
    })?;
    let violations = report.tool_violations();
    if !violations.is_empty() {
        safety.stop_by_guard();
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
    let (pixels, width, height) = picture::steady_pixels(hwnd).ok_or_else(|| {
        not_possible(&picture::why_not(
            hwnd,
            "PrintWindow failed for this window.",
        ))
    })?;
    Ok(picture::encode_png(&pixels, width, height))
}

pub fn click(
    safety: &Safety,
    hwnd: HWND,
    (x, y): Point,
    right: bool,
    double: bool,
) -> Result<String, ActionError> {
    prepare(safety, hwnd, true)?;
    let (sx, sy) = to_screen(hwnd, x, y)?;
    let (control, cx, cy) = control_at(hwnd, sx, sy)?;
    refuse_office_link(hwnd, control, sx, sy)?;
    let button = MouseButton::choose(right);
    let point = win32::make_lparam(cx, cy);
    let (sent, guard) = guarded_input(safety, hwnd, || -> Result<(), String> {
        win32::post_message(control, button.down, button.flag, point)?;
        win32::post_message(control, button.up, 0, point)?;
        if double {
            win32::post_message(control, button.double, button.flag, point)?;
            win32::post_message(control, button.up, 0, point)?;
        }
        sleep(Duration::from_millis(200));
        Ok(())
    })?;
    sent.map_err(ActionError::Other)?;
    let what = if double {
        "double-click".to_string()
    } else {
        format!("{} click", button.name)
    };
    preview::record(&what, sx, sy);
    Ok(format!(
        "{what} sent to a '{}' control at ({x}, {y}). {guard}",
        win32::class_name(control)
    ))
}

/// amount = number of wheel notches (1-50).
pub fn scroll(
    safety: &Safety,
    hwnd: HWND,
    (x, y): Point,
    down: bool,
    amount: i64,
) -> Result<String, ActionError> {
    prepare(safety, hwnd, true)?;
    let amount = amount.clamp(1, 50);
    let (sx, sy) = to_screen(hwnd, x, y)?;
    let (control, _, _) = control_at(hwnd, sx, sy)?;
    let direction = if down { "down" } else { "up" };
    let (sent, guard) = guarded_input(safety, hwnd, || -> Result<(), String> {
        if is_text_field(control) {
            // text fields: scroll-bar messages (tested in Notepad)
            let code = if down {
                win32::SB_LINEDOWN
            } else {
                win32::SB_LINEUP
            };
            for _ in 0..amount * 3 {
                win32::post_message(control, win32::WM_VSCROLL, code, 0)?;
            }
        } else {
            // lists etc.: mouse wheel (tested in Explorer)
            let delta = if down {
                -win32::WHEEL_DELTA
            } else {
                win32::WHEEL_DELTA
            };
            for _ in 0..amount {
                win32::post_message(
                    control,
                    win32::WM_MOUSEWHEEL,
                    ((delta & 0xFFFF) as usize) << 16,
                    win32::make_lparam(sx, sy),
                )?;
                sleep(Duration::from_millis(30));
            }
        }
        sleep(Duration::from_millis(200));
        Ok(())
    })?;
    sent.map_err(ActionError::Other)?;
    preview::record(&format!("scroll {direction}"), sx, sy);
    Ok(format!(
        "Scrolled {direction} by {amount} in a '{}' control. {guard}",
        win32::class_name(control)
    ))
}

// --- Word and Excel ----------------------------------------------------

impl From<OfficeError> for ActionError {
    fn from(OfficeError(text): OfficeError) -> ActionError {
        not_possible(&text)
    }
}

/// Clicking a link in Excel opens it and Office's warning comes to the front
/// (docs/history/office-spike.md), so links are never clicked. Word opens a link only
/// on Ctrl+click, unless the person changed that setting.
pub fn refuse_office_link(hwnd: HWND, control: HWND, sx: i32, sy: i32) -> Result<(), ActionError> {
    let class = win32::class_name(control);
    if class == office::WORD_PAGE && office::word_plain_click_opens_links(control)? {
        return Err(not_possible(office::WORD_LINK_SETTING_REFUSAL));
    }
    if class == office::EXCEL_GRID && office::link_at(hwnd, control, sx, sy)? {
        return Err(not_possible(office::LINK_REFUSAL));
    }
    Ok(())
}

// --- the agent's screen ------------------------------------------------------

/// The virtual screen is optional: without it, Claude works in the window where it is.
pub const NOT_MOVED: &str = "Not moved: there is no agent screen here (the virtual screen is optional). That is fine: go on with the \
    window where it is, all other tools work there. The user may be using it, so tell them once which window you work in.";

/// Move the window to the agent's screen without activating it (SetWindowPos).
/// The window isn't made active first: moving needs no keyboard focus.
pub fn move_to_agent_screen(
    safety: &Safety,
    mover: &Mover,
    hwnd: HWND,
) -> Result<String, ActionError> {
    safety.check(hwnd)?;
    let Some(monitor) = monitors::agent_monitor(&safety.settings().agent_monitor) else {
        return Ok(NOT_MOVED.into()); // not an error: Claude would stop there
    };
    let (moved, guard) = guarded(safety, hwnd, || mover.move_to(hwnd, &monitor))?;
    if safety.is_stopped() || !safety.knows(hwnd) {
        mover.move_back(hwnd); // the user stopped Mime or removed the app just now
        safety.check(hwnd)?;
    }
    let message = moved.map_err(|MoveError(text)| not_possible(&text))?;
    Ok(format!("{message} {guard}"))
}

/// Put a window Mime moved back where it was.
pub fn move_back(safety: &Safety, mover: &Mover, hwnd: HWND) -> Result<String, ActionError> {
    safety.check(hwnd)?;
    let (message, guard) = guarded(safety, hwnd, || mover.move_back(hwnd))?;
    Ok(format!("{message} {guard}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn a_rule_break_stops_everything() {
        let safety = Safety::load(Path::new("no-such-config.json")).expect("no file = no rules");
        // SAFETY: nothing but numbers go in and out.
        let desktop = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow() };

        let fine = guarded(&safety, desktop, || 7);
        assert!(matches!(&fine, Ok((7, summary)) if summary.starts_with("guard: PASS")));
        assert!(!safety.is_stopped());

        let broken = guarded(
            &safety,
            desktop,
            crate::guard::tests::send_harmless_f24_release,
        );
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
        // SAFETY: nothing but numbers go in and out.
        let desktop = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow() };
        for result in [
            click(&safety, desktop, (1, 1), false, false),
            scroll(&safety, desktop, (1, 1), true, 3),
        ] {
            assert!(matches!(result, Err(ActionError::NotAllowed(_))));
        }
        assert!(matches!(
            screenshot(&safety, desktop),
            Err(ActionError::NotAllowed(_))
        ));
    }
}
