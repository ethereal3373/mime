//! play.rs - seeing and playing programs on the invisible desktop.
//!
//! The same tools as for the user's windows (screenshot_window, click...), but
//! simpler rules: such a window can't come to the front or get in the user's
//! way, so nothing has to be refused for that reason, and the agent started the
//! program itself. What stays: the stop key, the guard around every action, no
//! real input, and no terminals or Open/Save dialogs.

use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, ShowWindowAsync};

use crate::actions;
use crate::guard;
use crate::handed;
use crate::hidden::Desktop;
use crate::keys::{self, KeyTable, LEFT, MouseButton, Move};
use crate::mcp::Answer;
use crate::picture;
use crate::projects;
use crate::request::Point;
use crate::safety::{self, Safety};
use crate::win32;

/// The checks before every action. A minimized window is opened again: the
/// user can't do it, and nobody sees it.
pub fn prepare(safety: &Safety, hwnd: HWND) -> Result<(), String> {
    if safety.is_stopped() {
        return Err(safety.stopped_refusal());
    }
    if safety.elevated {
        return Err(safety::ADMIN_REFUSAL.into());
    }
    let program = win32::process_name(win32::process_id(hwnd));
    if projects::never_started(std::path::Path::new(&program)) {
        return Err(format!(
            "Not allowed: {program} can start any program, so Mime never uses its windows, not even here."
        ));
    }
    if safety::has_file_browser(hwnd) {
        return Err("Not allowed: this is an Open/Save dialog (or a window with a file browser inside). From there any \
                    program could be started, so Mime never uses it. Test that part of the program another way, e.g. with \
                    an argument for the file's name."
            .into());
    }
    if win32::is_minimized(hwnd) {
        // SAFETY: only a window handle; Windows checks it.
        let _ = unsafe { ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE) };
        sleep(Duration::from_millis(500));
    }
    Ok(())
}

const ONE_COLOUR: &str = "Every pixel of this picture has the same colour. If the program should show more: windows \
drawn with OpenGL can't be photographed here as they are. Give the program Mime's small picture helper (the skill \
run-hidden says how), or start it with Vulkan or Direct3D 12 (Godot: --rendering-driver vulkan). Or it was still \
starting: try again.";

const NOT_HANDED: &str = "Every pixel of this picture has the same colour. The program has Mime's picture helper. If it should show \
more: the helper must be called for every picture the program draws, after drawing and before the buffers are swapped, and \
the program must not be stuck.";

/// What to say with a picture that has a single colour.
pub fn blank_note(hwnd: HWND) -> &'static str {
    if handed::is_ready(win32::process_id(hwnd)) {
        NOT_HANDED
    } else {
        ONE_COLOUR
    }
}

/// A picture of the window, as PNG bytes in memory.
pub fn screenshot(safety: &Safety, desktop: &Desktop, hwnd: HWND) -> Result<Answer, String> {
    prepare(safety, hwnd)?;
    let id = win32::id_of(hwnd); // (a plain number may go to another thread)
    let (pixels, width, height) = desktop
        .run(move || picture::steady_pixels(win32::window_of(id)))?
        .ok_or_else(|| picture::why_not(hwnd, "The picture failed (the window may just have closed). Look again with list_programs."))?;
    let png = picture::encode_png(&pixels, width, height);
    // The frame and title bar are not the program's own drawing: look inside it.
    Ok(if one_colour(&pixels, width, height) {
        Answer::ImageWithNote(png, blank_note(hwnd).into())
    } else {
        Answer::Image(png)
    })
}

/// True if the middle of the picture (without the frame) has a single colour.
pub fn one_colour(pixels: &[u8], width: u32, height: u32) -> bool {
    width >= 100
        && height >= 100
        && picture::one_colour(
            pixels,
            width as i32,
            (20, 60, width as i32 - 20, height as i32 - 20),
        )
}

// --- sending input --------------------------------------------------------------------------

/// A game looks at its keys and buttons once per picture it draws, so even a
/// short press lasts a few of them.
const SHORT_PRESS: Duration = Duration::from_millis(100);
/// A held key starts repeating, as on a real keyboard.
const REPEAT_AFTER: Duration = Duration::from_millis(500);
const REPEAT_EVERY: Duration = Duration::from_millis(33);
/// While the mouse is dragged: one message per picture of a 60 Hz game.
const MOUSE_EVERY: Duration = Duration::from_millis(16);
pub const LONGEST: f64 = 10.0;

const WM_CHAR: u32 = 0x0102;
const WM_MOUSEMOVE: u32 = 0x0200;
const CHROMIUM_PAGE: &str = "Chrome_RenderWidgetHostHWND";

/// Make the window the active one inside its own program, so one of its controls
/// gets the keys. Needed for a second program, and after a minimized window was
/// opened again. (If one of its own dialogs is active, that stays so.)
fn activate(hwnd: HWND) -> Result<(), String> {
    let thread = win32::thread_id(hwnd);
    let active = win32::active_window_of_thread(thread)
        .is_some_and(|w| w == hwnd || win32::root_owner(w) == hwnd);
    if active && win32::focus_of_thread(thread).is_some() {
        return Ok(());
    }
    let table = KeyTable::share(hwnd)?;
    table.activate(hwnd);
    if win32::focus_of_thread(thread).is_none() {
        table.focus(hwnd);
    }
    drop(table);
    sleep(Duration::from_millis(50)); // some programs now choose the control themselves
    Ok(())
}

/// Run `action` on the invisible desktop, inside the guard. The answer ends
/// with the guard's line, like every action's.
fn guarded(
    safety: &Safety,
    desktop: &Desktop,
    hwnd: HWND,
    action: impl FnOnce(HWND) -> Result<String, String> + Send,
) -> Result<Answer, String> {
    prepare(safety, hwnd)?;
    if !win32::reacts(hwnd) {
        return Err(actions::STUCK.into());
    }
    let id = win32::id_of(hwnd); // (a plain number may go to another thread)
    let (result, report) = guard::watch(win32::process_id(hwnd), || {
        desktop.run(move || {
            let hwnd = win32::window_of(id);
            activate(hwnd)?;
            action(hwnd)
        })
    })
    .map_err(|error| format!("The guard could not start ({error}), so nothing was done."))?;
    let report = report.of_hidden_program();
    let violations = report.tool_violations();
    if !violations.is_empty() {
        safety.stop_by_guard(); // this also ends the program
        return Err(format!(
            "STOPPED: The guard caught this action breaking the rules ({}). Everything is STOPPED.",
            violations.join("; ")
        ));
    }
    Ok(Answer::Text(format!("{} {}", result??, report.summary())))
}

/// Wait while a key or button is held. An error if the user stopped Mime or the
/// window closed meanwhile.
fn hold(
    safety: &Safety,
    hwnd: HWND,
    time: Duration,
    mut meanwhile: impl FnMut(Duration),
) -> Result<(), String> {
    let started = Instant::now();
    while started.elapsed() < time {
        if safety.is_stopped() {
            return Err(safety.stopped_refusal());
        }
        if !win32::is_window(hwnd) {
            return Err(
                "The window closed while the key or button was held. list_programs shows why."
                    .into(),
            );
        }
        sleep(Duration::from_millis(5).min(time.saturating_sub(started.elapsed())));
        meanwhile(started.elapsed());
    }
    Ok(())
}

/// Window pixels -> screen pixels, refusing points outside the window.
fn to_screen(hwnd: HWND, (x, y): Point) -> Result<(i32, i32), String> {
    actions::to_screen(hwnd, x, y).map_err(|error| error.text())
}

/// The control that gets the mouse at a point: (control, x and y inside it).
fn control_at(hwnd: HWND, point: Point) -> Result<(HWND, i32, i32), String> {
    let (sx, sy) = to_screen(hwnd, point)?;
    Ok(win32::deepest_child_at(hwnd, sx, sy))
}

/// The control that gets the keys: the one with the focus, or a browser's page.
fn key_target(hwnd: HWND) -> HWND {
    let page = win32::child_windows(hwnd)
        .into_iter()
        .find(|&child| win32::is_visible(child) && win32::class_name(child) == CHROMIUM_PAGE);
    page.or_else(|| {
        win32::focus_of_thread(win32::thread_id(hwnd))
            .filter(|&focus| win32::is_inside(focus, hwnd))
    })
    .unwrap_or(hwnd)
}

/// Press and let go a mouse button. `down`: the message for it.
fn press_button(
    safety: &Safety,
    hwnd: HWND,
    (control, x, y): (HWND, i32, i32),
    button: &MouseButton,
    down: u32,
) -> Result<(), String> {
    let place = win32::make_lparam(x, y);
    let table = KeyTable::share(hwnd)?;
    table.set(button.key, true);
    let result = win32::post_message(control, down, button.flag, place)
        .and_then(|()| hold(safety, hwnd, SHORT_PRESS, |_| ()));
    table.set(button.key, false);
    let up = win32::post_message(control, button.up, 0, place);
    sleep(Duration::from_millis(50)); // the program sees it go up before anything else happens
    result.and(up)
}

pub fn click(
    safety: &Safety,
    desktop: &Desktop,
    hwnd: HWND,
    point: Point,
    right: bool,
    double: bool,
) -> Result<Answer, String> {
    let button = MouseButton::choose(right);
    guarded(safety, desktop, hwnd, |hwnd| {
        let spot = control_at(hwnd, point)?;
        win32::post_message(spot.0, WM_MOUSEMOVE, 0, win32::make_lparam(spot.1, spot.2))?;
        press_button(safety, hwnd, spot, button, button.down)?;
        if double {
            // Windows sends the special message only to controls that ask for it.
            let special = win32::wants_double_clicks(spot.0);
            let second = if special { button.double } else { button.down };
            press_button(safety, hwnd, spot, button, second)?;
        }
        sleep(SHORT_PRESS);
        let (double, (x, y)) = (if double { "double " } else { "" }, point);
        Ok(format!("{double}{} click sent at ({x}, {y}).", button.name))
    })
}

/// The mouse is at a point now (no button down).
pub fn move_mouse(
    safety: &Safety,
    desktop: &Desktop,
    hwnd: HWND,
    point: Point,
) -> Result<Answer, String> {
    guarded(safety, desktop, hwnd, |hwnd| {
        let (control, x, y) = control_at(hwnd, point)?;
        win32::post_message(control, WM_MOUSEMOVE, 0, win32::make_lparam(x, y))?;
        sleep(SHORT_PRESS);
        Ok(format!(
            "The program was told that the mouse is at ({}, {}) now.",
            point.0, point.1
        ))
    })
}

/// Press a button at one point, move to another within `seconds`, let go.
pub fn drag(
    safety: &Safety,
    desktop: &Desktop,
    hwnd: HWND,
    from: Point,
    to: Point,
    right: bool,
    seconds: f64,
) -> Result<Answer, String> {
    let (time, button) = (duration(seconds)?, MouseButton::choose(right));
    guarded(safety, desktop, hwnd, |hwnd| {
        let (start, end) = (to_screen(hwnd, from)?, to_screen(hwnd, to)?);
        // As with a real mouse, the control that got the button gets the whole drag.
        let (control, x, y) = win32::deepest_child_at(hwnd, start.0, start.1);
        let move_to = |part: f64, flag: usize| {
            let way = |length: i32| (f64::from(length) * part).round() as i32;
            let place = win32::make_lparam(x + way(end.0 - start.0), y + way(end.1 - start.1));
            win32::post_message(control, WM_MOUSEMOVE, flag, place).map(|()| place)
        };
        let table = KeyTable::share(hwnd)?;
        let place = move_to(0.0, 0)?;
        table.set(button.key, true);
        win32::post_message(control, button.down, button.flag, place)?;
        let mut last = Duration::ZERO;
        let on_the_way = |elapsed: Duration| {
            if elapsed - last >= MOUSE_EVERY {
                last = elapsed;
                let part = elapsed.as_secs_f64() / time.as_secs_f64();
                let _ = move_to(part.min(1.0), button.flag);
            }
        };
        let result = hold(safety, hwnd, SHORT_PRESS, |_| ())
            .and_then(|()| hold(safety, hwnd, time, on_the_way));
        // Whatever happened, the button goes up again.
        let place = move_to(1.0, button.flag);
        sleep(SHORT_PRESS);
        table.set(button.key, false);
        if let Ok(place) = place {
            let _ = win32::post_message(control, button.up, 0, place);
        }
        drop(table);
        result?;
        sleep(SHORT_PRESS);
        let name = button.name;
        Ok(format!(
            "Dragged from {from:?} to {to:?} with the {name} button, in {seconds} seconds."
        ))
    })
}

/// amount = wheel notches (1-50).
pub fn scroll(
    safety: &Safety,
    desktop: &Desktop,
    hwnd: HWND,
    point: Point,
    down: bool,
    amount: i64,
) -> Result<Answer, String> {
    let amount = amount.clamp(1, 50);
    guarded(safety, desktop, hwnd, |hwnd| {
        let (sx, sy) = to_screen(hwnd, point)?;
        let (control, _, _) = win32::deepest_child_at(hwnd, sx, sy);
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
        sleep(SHORT_PRESS);
        Ok(format!(
            "Scrolled {} by {amount}.",
            if down { "down" } else { "up" }
        ))
    })
}

fn duration(seconds: f64) -> Result<Duration, String> {
    if seconds > 0.0 && seconds <= LONGEST {
        Ok(Duration::from_secs_f64(seconds))
    } else {
        Err(format!(
            "seconds must be more than 0 and at most {LONGEST}."
        ))
    }
}

/// "ctrl+s", "right+space" -> the keys' numbers, Ctrl and Shift first.
fn key_codes(names: &str) -> Result<Vec<u32>, String> {
    let (mut names, last) = keys::split(names).ok_or("no keys given")?;
    names.push(last);
    let mut codes: Vec<u32> = Vec::new();
    for name in names {
        let code = match name.as_str() {
            "shift" => keys::SHIFT,
            "ctrl" | "control" => keys::CONTROL,
            "alt" | "win" | "windows" | "meta" => {
                return Err(format!("'{name}' is not possible in the background."));
            }
            _ => keys::code(&name).ok_or_else(|| format!("unknown key '{name}'"))?,
        };
        if !codes.contains(&code) {
            codes.push(code);
        }
    }
    codes.sort_by_key(|code| ![keys::SHIFT, keys::CONTROL].contains(code)); // (the others keep their order)
    Ok(codes)
}

/// Press keys together, hold them for a while, let go (the last one first).
fn press(
    safety: &Safety,
    hwnd: HWND,
    target: HWND,
    codes: &[u32],
    time: Duration,
) -> Result<(), String> {
    let table = KeyTable::share(hwnd)?;
    let mut result = Ok(());
    for &code in codes {
        table.set(code, true);
        result = result.and(keys::post(target, code, Move::Down));
    }
    // On a real keyboard the last key repeats while it is held.
    let mut next = REPEAT_AFTER;
    let repeat = |elapsed: Duration| {
        if let (true, Some(&last)) = (elapsed >= next, codes.last()) {
            next += REPEAT_EVERY;
            let _ = keys::post(target, last, Move::Again);
        }
    };
    let result = result.and_then(|()| hold(safety, hwnd, time, repeat));
    // Whatever happened, they go up again.
    for &code in codes.iter().rev() {
        table.set(code, false);
        let _ = keys::post(target, code, Move::Up);
    }
    sleep(Duration::from_millis(50)); // still sharing: the program sees them go up
    result
}

/// Both press_keys (short) and hold_keys. point: the control there gets the keys.
pub fn keys(
    safety: &Safety,
    desktop: &Desktop,
    hwnd: HWND,
    names: &str,
    point: Option<Point>,
    seconds: Option<f64>,
) -> Result<Answer, String> {
    let codes = key_codes(names)?;
    let time = seconds.map_or(Ok(SHORT_PRESS), duration)?;
    guarded(safety, desktop, hwnd, |hwnd| {
        let target = match point {
            Some(point) => control_at(hwnd, point)?.0,
            None => key_target(hwnd),
        };
        press(safety, hwnd, target, &codes, time)?;
        Ok(match seconds {
            Some(seconds) => format!("Held {names} for {seconds} seconds."),
            None => format!("Pressed {names}."),
        })
    })
}

/// Type text as characters, wherever the program's keys go now.
pub fn type_text(
    safety: &Safety,
    desktop: &Desktop,
    hwnd: HWND,
    text: &str,
    point: Option<Point>,
    replace_all: bool,
) -> Result<Answer, String> {
    guarded(safety, desktop, hwnd, |hwnd| {
        if let Some(point) = point {
            let spot = control_at(hwnd, point)?;
            press_button(safety, hwnd, spot, &LEFT, LEFT.down)?; // puts the cursor there
            sleep(SHORT_PRESS);
        }
        let target = key_target(hwnd);
        if replace_all {
            press(
                safety,
                hwnd,
                target,
                &[keys::CONTROL, u32::from(b'A')],
                SHORT_PRESS,
            )?; // Ctrl+A: what is typed replaces it
        }
        let text = text.replace("\r\n", "\n");
        for (count, unit) in text.encode_utf16().enumerate() {
            match unit {
                0x0A => press(
                    safety,
                    hwnd,
                    target,
                    &[keys::ENTER],
                    Duration::from_millis(30),
                )?, // a new line: Enter
                0x09 => press(
                    safety,
                    hwnd,
                    target,
                    &[keys::TAB],
                    Duration::from_millis(30),
                )?, // Tab
                _ => win32::post_message(target, WM_CHAR, unit as usize, 1)?,
            }
            if count % 50 == 49 {
                hold(safety, hwnd, Duration::from_millis(20), |_| ())?; // its queue is not endless
            }
        }
        sleep(Duration::from_millis(200));
        Ok(format!(
            "Typed {} characters. Check with a picture that they are where you want them.",
            text.chars().count()
        ))
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_for_games() {
        assert_eq!(key_codes("Right + space"), Ok(vec![0x27, 0x20]));
        assert_eq!(
            key_codes("s+ctrl"),
            Ok(vec![0x11, 0x53]),
            "Ctrl and Shift go first"
        );
        assert!(key_codes("alt+f4").unwrap_err().contains("not possible"));
        assert!(key_codes("+").is_err() && key_codes("hello").is_err());
        assert!(
            duration(0.0).is_err()
                && duration(10.1).is_err()
                && duration(f64::NAN).is_err()
                && duration(10.0).is_ok()
        );
    }

    #[test]
    fn blank_pictures_are_noticed() {
        let mut pixels = vec![0u8; 200 * 200 * 4];
        pixels[0] = 255; // the frame doesn't count
        assert!(one_colour(&pixels, 200, 200));
        pixels[(100 * 200 + 100) * 4] = 255;
        assert!(!one_colour(&pixels, 200, 200));
        assert!(!one_colour(&pixels, 50, 50), "too small to tell");
    }
}
