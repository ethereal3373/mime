//! actions.rs - what the agent can do (like mime/actions.py), using only the
//! methods that passed the guard in Stage 1 (docs/stage-1-summary.md):
//!
//!   screenshot  PrintWindow, as PNG bytes (never saved to disk), never half-drawn
//!   click       posted mouse-button messages to the control under the point
//!   scroll      posted scroll-bar or mouse-wheel messages
//!   type_text   EM_REPLACESEL into a text field (Windows copies the text in)
//!   press_keys  posted key messages; with Ctrl/Shift the target's thread
//!               briefly *believes* they are held down (shared key state)
//!   move_to_agent_screen / move_back   SetWindowPos, never activating
//!   Word and Excel: typing and the link checks (office.rs)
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
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardState, MAPVK_VK_TO_VSC, MapVirtualKeyW, SetActiveWindow, SetKeyboardState,
};
use windows::Win32::UI::WindowsAndMessaging::{
    LSFW_LOCK, LSFW_UNLOCK, LockSetForegroundWindow, MSG, PM_NOREMOVE, PeekMessageW,
};

use crate::guard;
use crate::monitors::{self, MoveError, Mover};
use crate::office::{self, Kind, OfficeError};
use crate::picture;
use crate::preview;
use crate::safety::{Refusal, Safety};
use crate::win32;

pub const CHROMIUM_CLASSES: &[&str] = &[
    "Chrome_WidgetWin_0",
    "Chrome_WidgetWin_1",
    "Chrome_RenderWidgetHostHWND",
];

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
    x: i64,
    y: i64,
    button: &str,
    double: bool,
) -> Result<String, ActionError> {
    prepare(safety, hwnd, true)?;
    let (sx, sy) = to_screen(hwnd, x, y)?;
    let (control, cx, cy) = control_at(hwnd, sx, sy)?;
    refuse_office_link(hwnd, control, sx, sy)?;
    let (down, up, flag) = match button {
        "left" => (
            win32::WM_LBUTTONDOWN,
            win32::WM_LBUTTONUP,
            win32::MK_LBUTTON,
        ),
        "right" => (
            win32::WM_RBUTTONDOWN,
            win32::WM_RBUTTONUP,
            win32::MK_RBUTTON,
        ),
        _ => {
            return Err(ActionError::Other(
                "button must be 'left' or 'right'".into(),
            ));
        }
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
    let what = if double {
        "double-click".to_string()
    } else {
        format!("{button} click")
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
    x: i64,
    y: i64,
    direction: &str,
    amount: i64,
) -> Result<String, ActionError> {
    prepare(safety, hwnd, true)?;
    if direction != "up" && direction != "down" {
        return Err(ActionError::Other(
            "direction must be 'up' or 'down'".into(),
        ));
    }
    let amount = amount.clamp(1, 50);
    let (sx, sy) = to_screen(hwnd, x, y)?;
    let (control, _, _) = control_at(hwnd, sx, sy)?;
    let down = direction == "down";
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

// --- typing and keys (Rust step 6) -------------------------------------------------

impl From<OfficeError> for ActionError {
    fn from(OfficeError(text): OfficeError) -> ActionError {
        not_possible(&text)
    }
}

/// Clicking a link in Excel opens it and Office's warning comes to the front
/// (docs/office-spike.md), so links are never clicked. Word opens a link only
/// on Ctrl+click, unless the person changed that setting.
fn refuse_office_link(hwnd: HWND, control: HWND, sx: i32, sy: i32) -> Result<(), ActionError> {
    let class = win32::class_name(control);
    if class == office::WORD_PAGE && office::word_plain_click_opens_links(control)? {
        return Err(not_possible(office::WORD_LINK_SETTING_REFUSAL));
    }
    if class == office::EXCEL_GRID && office::link_at(hwnd, control, sx, sy)? {
        return Err(not_possible(office::LINK_REFUSAL));
    }
    Ok(())
}

/// Word: Word types the text itself. Excel: characters into the selected
/// cell, Enter/Tab to its cell editor (see office.rs).
fn type_in_office(
    safety: &Safety,
    hwnd: HWND,
    kind: Kind,
    text: &str,
    point: Option<(i64, i64)>,
    replace_all: bool,
) -> Result<String, ActionError> {
    let (wanted, place) = match kind {
        Kind::Word => (office::WORD_PAGE, "Word's page"),
        Kind::Excel => (office::EXCEL_GRID, "Excel's grid of cells"),
    };
    if kind == Kind::Word && replace_all {
        return Err(not_possible(
            "replace_all is not available in Word. Click where the text should go and type there.",
        ));
    }
    let mut caret = None;
    let target = match point {
        Some((x, y)) => {
            let (sx, sy) = to_screen(hwnd, x, y)?;
            let (target, cx, cy) = win32::deepest_child_at(hwnd, sx, sy);
            let class = win32::class_name(target);
            if class != wanted {
                return Err(not_possible(&format!(
                    "({x}, {y}) is not on {place} (it is a '{class}'). Give a point on {place}, or leave x and y out to type where the cursor is."
                )));
            }
            refuse_office_link(hwnd, target, sx, sy)?; // typing there clicks first
            caret = Some((win32::make_lparam(cx, cy), (sx, sy)));
            target
        }
        None => office::visible_child(hwnd, wanted)
            .ok_or_else(|| not_possible(&format!("Can't find {place} in this window.")))?,
    };
    let (typed, guard) = guarded_input(safety, hwnd, || -> Result<i32, OfficeError> {
        if let Some((point, _)) = caret {
            // click first: puts the cursor / selects the cell
            let _ = win32::post_message(target, win32::WM_LBUTTONDOWN, win32::MK_LBUTTON, point);
            let _ = win32::post_message(target, win32::WM_LBUTTONUP, 0, point);
            sleep(Duration::from_millis(300));
        }
        match kind {
            Kind::Word => office::word_type(hwnd, target, text),
            Kind::Excel => office::excel_type(hwnd, target, text).map(|_| 0),
        }
    })?;
    let moved = typed?;
    let (x, y) = caret.map_or_else(|| preview::center_of(target), |(_, spot)| spot);
    preview::record("type", x, y);
    let sent = text.chars().count();
    Ok(match kind {
        Kind::Word => format!(
            "Word typed {moved} characters at its cursor ({sent} sent; a new line starts a new paragraph). {guard}"
        ),
        Kind::Excel => format!(
            "Typed {sent} characters into Excel's selected cell; every edit was finished with Enter (a tab moves right, a new line moves down). {guard}"
        ),
    })
}

/// The control that has the keyboard focus inside hwnd's program, if it's
/// inside hwnd (Python: Actions._focused_control).
fn focused_control(hwnd: HWND) -> Option<HWND> {
    win32::focus_of_thread(win32::thread_id(hwnd)).filter(|&focus| win32::is_inside(focus, hwnd))
}

/// Type `text` into a text field: the one at x, y if given, else the focused
/// one, else the only one. EM_REPLACESEL: Windows copies the text into the
/// field at the caret, as if pasted, without the clipboard and without keys.
pub fn type_text(
    safety: &Safety,
    hwnd: HWND,
    text: &str,
    point: Option<(i64, i64)>,
    replace_all: bool,
) -> Result<String, ActionError> {
    prepare(safety, hwnd, true)?;
    if let Some(kind) = office::kind_of(hwnd) {
        return type_in_office(safety, hwnd, kind, text, point, replace_all);
    }
    let mut caret = None;
    let field = match point {
        Some((x, y)) => {
            let (sx, sy) = to_screen(hwnd, x, y)?;
            let (field, cx, cy) = win32::deepest_child_at(hwnd, sx, sy);
            if !is_text_field(field) {
                return Err(not_possible(&format!(
                    "The control at ({x}, {y}) is a '{}', not a text field. Typing into it is not possible in the background.",
                    win32::class_name(field)
                )));
            }
            caret = Some((win32::make_lparam(cx, cy), (sx, sy)));
            field
        }
        None => match focused_control(hwnd).filter(|&focus| is_text_field(focus)) {
            Some(focus) => focus,
            None => {
                let fields: Vec<HWND> = win32::child_windows(hwnd)
                    .into_iter()
                    .filter(|&child| is_text_field(child) && win32::is_visible(child))
                    .collect();
                if fields.len() != 1 {
                    return Err(not_possible(&format!(
                        "Can't tell which text field to type into ({} found). Give x and y of the field.",
                        fields.len()
                    )));
                }
                fields[0]
            }
        },
    };
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let (length, guard) = guarded_input(safety, hwnd, || -> Result<usize, ActionError> {
        if let Some((point, _)) = caret {
            // put the caret where the agent pointed
            win32::post_message(field, win32::WM_LBUTTONDOWN, win32::MK_LBUTTON, point)
                .map_err(ActionError::Other)?;
            win32::post_message(field, win32::WM_LBUTTONUP, 0, point)
                .map_err(ActionError::Other)?;
            sleep(Duration::from_millis(200));
        }
        if replace_all {
            win32::send_message(field, win32::EM_SETSEL, 0, -1);
        }
        if win32::send_message(field, win32::EM_REPLACESEL, 1, wide.as_ptr() as isize).is_none() {
            return Err(not_possible("The app did not answer (it may be frozen)."));
        }
        sleep(Duration::from_millis(200));
        Ok(win32::send_message(field, win32::WM_GETTEXTLENGTH, 0, 0).unwrap_or(0))
    })?;
    let length = length?;
    let (x, y) = caret.map_or_else(|| preview::center_of(field), |(_, spot)| spot);
    preview::record("type", x, y);
    Ok(format!(
        "Typed {} characters into a '{}' field (field now holds {length} characters). {guard}",
        text.chars().count(),
        win32::class_name(field)
    ))
}

const VK_SHIFT: u8 = 0x10;
const VK_CONTROL: u8 = 0x11;
/// Keys that have the "extended" flag on a real keyboard (arrows, Home, Delete...).
pub const EXTENDED_KEYS: &[u32] = &[0x2D, 0x2E, 0x24, 0x23, 0x21, 0x22, 0x25, 0x26, 0x27, 0x28];

/// The keys press_keys understands, name -> virtual-key code (as in Python).
pub fn key_code(name: &str) -> Option<u32> {
    let named = match name {
        "enter" | "return" => 0x0D,
        "tab" => 0x09,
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

/// keys like "enter", "f2", "ctrl+s", "ctrl+shift+z". No Alt, no Windows key.
/// Posted key messages; with Ctrl/Shift, the target's thread briefly
/// *believes* they are held down (a shared key-state table), nothing more.
pub fn press_keys(
    safety: &Safety,
    hwnd: HWND,
    keys: &str,
    point: Option<(i64, i64)>,
) -> Result<String, ActionError> {
    prepare(safety, hwnd, true)?;
    let parts: Vec<String> = keys
        .split('+')
        .map(|part| part.trim().to_lowercase())
        .filter(|part| !part.is_empty())
        .collect();
    let Some((key, modifiers)) = parts.split_last() else {
        return Err(ActionError::Other("no keys given".into()));
    };
    for modifier in modifiers {
        if ["alt", "win", "windows", "meta"].contains(&modifier.as_str()) {
            return Err(not_possible(&format!(
                "'{modifier}' shortcuts are not possible in the background (Alt opens menus and can bring the app to the front)."
            )));
        }
        if !["ctrl", "control", "shift"].contains(&modifier.as_str()) {
            return Err(ActionError::Other(format!("unknown modifier '{modifier}'")));
        }
    }
    let vk = key_code(key).ok_or_else(|| ActionError::Other(format!("unknown key '{key}'")))?;
    let held: Vec<u8> = modifiers
        .iter()
        .map(|m| if m == "shift" { VK_SHIFT } else { VK_CONTROL })
        .collect();
    match office::kind_of(hwnd) {
        Some(Kind::Word) => {
            return Err(not_possible(
                "Word ignores keys sent in the background. Use type_text for text, and click the buttons on the ribbon \
                 or the title bar (Save, Undo...) for commands.",
            ));
        }
        Some(Kind::Excel) if !held.is_empty() => {
            return Err(not_possible(
                "Excel ignores Ctrl and Shift shortcuts sent in the background. Click the buttons on the ribbon or the \
                 title bar (Save, Undo...) instead.",
            ));
        }
        Some(Kind::Excel) if vk == office::VK_RETURN || vk == office::VK_TAB => {
            if let Some(grid) = office::visible_child(hwnd, office::EXCEL_GRID) {
                let (done, guard) =
                    guarded_input(safety, hwnd, || office::excel_enter(hwnd, grid, vk))?;
                done?;
                let (x, y) = preview::center_of(grid);
                preview::record(keys, x, y);
                return Ok(format!(
                    "Pressed {keys} in Excel (it finishes a cell edit, if one is open). {guard}"
                ));
            }
        }
        _ => {}
    }

    let target = match point {
        Some((x, y)) => {
            let (sx, sy) = to_screen(hwnd, x, y)?;
            win32::deepest_child_at(hwnd, sx, sy).0
        }
        None => focused_control(hwnd).unwrap_or(hwnd),
    };
    if is_chromium(target) {
        return Err(not_possible(
            "That is a Chromium/Electron area; not possible in the background.",
        ));
    }
    let scan = unsafe { MapVirtualKeyW(vk, MAPVK_VK_TO_VSC) };
    let extended = if EXTENDED_KEYS.contains(&vk) {
        1 << 24
    } else {
        0
    };
    let down = (1 | (scan << 16) | extended) as isize;
    let up = down | (1 << 30) | (1u32 << 31) as isize;

    let (sent, guard) = guarded_input(safety, hwnd, || -> Result<(), ActionError> {
        let post = |message| {
            win32::post_message(
                target,
                message,
                vk as usize,
                if message == win32::WM_KEYDOWN {
                    down
                } else {
                    up
                },
            )
            .map_err(ActionError::Other)
        };
        if held.is_empty() {
            post(win32::WM_KEYDOWN)?;
            post(win32::WM_KEYUP)?;
            sleep(Duration::from_millis(300));
            return Ok(());
        }
        // Share the "which keys are down" table with the TARGET's thread only,
        // mark Ctrl/Shift as down, post the key, wait, put everything back.
        let their_thread = win32::thread_id(hwnd);
        let our_thread = unsafe { GetCurrentThreadId() };
        if !unsafe { AttachThreadInput(our_thread, their_thread, true) }.as_bool() {
            return Err(not_possible("Could not share the key state with the app."));
        }
        let result = (|| {
            let mut saved = [0u8; 256];
            unsafe { GetKeyboardState(&mut saved) }
                .map_err(|e| ActionError::Other(e.to_string()))?;
            let mut changed = saved;
            for &code in &held {
                changed[code as usize] = 0x80;
            }
            let _ = unsafe { SetKeyboardState(&changed) };
            let posted = post(win32::WM_KEYDOWN).and_then(|_| post(win32::WM_KEYUP));
            sleep(Duration::from_millis(600)); // the app handles it while the keys "are down"
            let _ = unsafe { SetKeyboardState(&saved) };
            posted
        })();
        let _ = unsafe { AttachThreadInput(our_thread, their_thread, false) };
        result
    })?;
    sent?;
    let (x, y) = preview::center_of(target);
    preview::record(keys, x, y);
    Ok(format!(
        "Pressed {keys} in a '{}' control. {guard}",
        win32::class_name(target)
    ))
}

// --- the agent's screen (Rust step 7) ------------------------------------------------------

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
    let Some(monitor) = monitors::agent_monitor(&safety.config_path) else {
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
    fn key_names_like_python() {
        assert_eq!(key_code("enter"), Some(0x0D));
        assert_eq!(key_code("f1"), Some(0x70));
        assert_eq!(key_code("f12"), Some(0x7B));
        assert_eq!(key_code("f13"), None);
        assert_eq!(key_code("a"), Some(0x41));
        assert_eq!(key_code("7"), Some(0x37));
        assert_eq!(key_code("pagedown"), Some(0x22));
        assert_eq!(key_code("ab"), None);
        assert_eq!(key_code("é"), None);
    }

    #[test]
    fn windows_not_allowed_are_refused_before_anything_happens() {
        let safety = Safety::load(Path::new("no-such-config.json")).expect("no file = no rules");
        let desktop = unsafe { windows::Win32::UI::WindowsAndMessaging::GetDesktopWindow() };
        for result in [
            click(&safety, desktop, 1, 1, "left", false),
            scroll(&safety, desktop, 1, 1, "down", 3),
        ] {
            assert!(matches!(result, Err(ActionError::NotAllowed(_))));
        }
        assert!(matches!(
            screenshot(&safety, desktop),
            Err(ActionError::NotAllowed(_))
        ));
    }
}
