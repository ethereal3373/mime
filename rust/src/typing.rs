//! typing.rs - typing and keys in the user's windows (actions.rs has the rest).
//!
//!   type_text   the text is copied into a text field by Windows itself
//!               (EM_REPLACESEL), without the clipboard and without keys
//!   press_keys  posted key messages; with Ctrl or Shift the program briefly
//!               *believes* they are held down (keys.rs)
//!
//! Word and Excel take neither, so they have their own ways (office.rs).

use std::thread::sleep;
use std::time::Duration;

use windows::Win32::Foundation::HWND;

use crate::actions::{self, ActionError, guarded_input, is_chromium, is_text_field, not_possible};
use crate::keys::{self, KeyTable, LEFT, Move};
use crate::office::{self, Kind, OfficeError};
use crate::preview;
use crate::request::Point;
use crate::safety::Safety;
use crate::win32;

/// Where to type: a control, and the point in it to click first (if one was given).
struct Place {
    control: HWND,
    click: Option<Click>,
}

struct Click {
    /// As mouse messages want it.
    at: isize,
    /// The same point on the screen.
    screen: (i32, i32),
}

impl Place {
    /// The control under a point of the window.
    fn at(hwnd: HWND, (x, y): Point) -> Result<Place, ActionError> {
        let screen = actions::to_screen(hwnd, x, y)?;
        let (control, x, y) = win32::deepest_child_at(hwnd, screen.0, screen.1);
        let at = win32::make_lparam(x, y);
        let click = Some(Click { at, screen });
        Ok(Place { control, click })
    }

    fn whole(control: HWND) -> Place {
        Place {
            control,
            click: None,
        }
    }

    /// Put the cursor where Claude pointed (if it did).
    fn click_first(&self, pause: Duration) -> Result<(), String> {
        if let Some(Click { at, .. }) = self.click {
            win32::post_message(self.control, LEFT.down, LEFT.flag, at)?;
            win32::post_message(self.control, LEFT.up, 0, at)?;
            sleep(pause);
        }
        Ok(())
    }

    fn show_in_preview(&self, what: &str) {
        let (x, y) = match &self.click {
            Some(click) => click.screen,
            None => preview::center_of(self.control),
        };
        preview::record(what, x, y);
    }
}

/// The control with the keyboard focus, if it is in this window.
fn focused_control(hwnd: HWND) -> Option<HWND> {
    let focus = win32::focus_of_thread(win32::thread_id(hwnd));
    focus.filter(|&focus| win32::is_inside(focus, hwnd))
}

// --- text ---------------------------------------------------------------------------------

/// Type into a text field: the one at a point if given, else the one with the focus,
/// else the only one.
pub fn type_text(
    safety: &Safety,
    hwnd: HWND,
    text: &str,
    point: Option<Point>,
    replace_all: bool,
) -> Result<String, ActionError> {
    actions::prepare(safety, hwnd, true)?;
    if let Some(kind) = office::kind_of(hwnd) {
        return type_in_office(safety, hwnd, kind, text, point, replace_all);
    }
    let place = text_field(hwnd, point)?;
    let field = place.control;
    let text = text.replace("\r\n", "\n").replace('\n', "\r\n");
    let (length, guard) = guarded_input(safety, hwnd, || -> Result<usize, ActionError> {
        let pause = Duration::from_millis(200);
        place.click_first(pause).map_err(ActionError::Other)?;
        if replace_all {
            win32::send_message(field, win32::EM_SETSEL, 0, -1);
        }
        if !win32::insert_text(field, &text) {
            return Err(not_possible("The app did not answer (it may be frozen)."));
        }
        sleep(pause);
        Ok(win32::send_message(field, win32::WM_GETTEXTLENGTH, 0, 0).unwrap_or(0))
    })?;
    let length = length?;
    place.show_in_preview("type");
    Ok(format!(
        "Typed {} characters into a '{}' field (field now holds {length} characters). {guard}",
        text.chars().count(),
        win32::class_name(field)
    ))
}

fn text_field(hwnd: HWND, point: Option<Point>) -> Result<Place, ActionError> {
    if let Some((x, y)) = point {
        let place = Place::at(hwnd, (x, y))?;
        if is_text_field(place.control) {
            return Ok(place);
        }
        let class = win32::class_name(place.control);
        return Err(not_possible(&format!(
            "The control at ({x}, {y}) is a '{class}', not a text field. Typing into it is not possible in the background."
        )));
    }
    if let Some(focus) = focused_control(hwnd).filter(|&focus| is_text_field(focus)) {
        return Ok(Place::whole(focus));
    }
    let mut fields = win32::child_windows(hwnd);
    fields.retain(|&child| is_text_field(child) && win32::is_visible(child));
    match fields[..] {
        [field] => Ok(Place::whole(field)),
        _ => Err(not_possible(&format!(
            "Can't tell which text field to type into ({} found). Give x and y of the field.",
            fields.len()
        ))),
    }
}

/// Word types the text itself. Excel: characters into the selected cell, Enter and
/// Tab to its cell editor.
fn type_in_office(
    safety: &Safety,
    hwnd: HWND,
    kind: Kind,
    text: &str,
    point: Option<Point>,
    replace_all: bool,
) -> Result<String, ActionError> {
    if kind == Kind::Word && replace_all {
        return Err(not_possible(
            "replace_all is not available in Word. Click where the text should go and type there.",
        ));
    }
    let place = office_place(hwnd, kind, point)?;
    let (typed, guard) = guarded_input(safety, hwnd, || -> Result<i32, OfficeError> {
        // (this click chooses the cell; if it fails, Office says so itself)
        let _ = place.click_first(Duration::from_millis(300));
        match kind {
            Kind::Word => office::word_type(hwnd, place.control, text),
            Kind::Excel => office::excel_type(hwnd, place.control, text).map(|()| 0),
        }
    })?;
    let moved = typed?;
    place.show_in_preview("type");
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

/// Word's page or Excel's grid; at the point, if one was given.
fn office_place(hwnd: HWND, kind: Kind, point: Option<Point>) -> Result<Place, ActionError> {
    let (wanted, name) = match kind {
        Kind::Word => (office::WORD_PAGE, "Word's page"),
        Kind::Excel => (office::EXCEL_GRID, "Excel's grid of cells"),
    };
    let Some((x, y)) = point else {
        let control = office::visible_child(hwnd, wanted);
        let missing = || not_possible(&format!("Can't find {name} in this window."));
        return control.map(Place::whole).ok_or_else(missing);
    };
    let place = Place::at(hwnd, (x, y))?;
    let class = win32::class_name(place.control);
    if class != wanted {
        return Err(not_possible(&format!(
            "({x}, {y}) is not on {name} (it is a '{class}'). Give a point on {name}, or leave x and y out to type where the cursor is."
        )));
    }
    if let Some(click) = &place.click {
        let (x, y) = click.screen;
        actions::refuse_office_link(hwnd, place.control, x, y)?; // (typing there clicks first)
    }
    Ok(place)
}

// --- keys -----------------------------------------------------------------------------------

/// Keys like "enter", "f2", "ctrl+s", "ctrl+shift+z". No Alt, no Windows key.
pub fn press_keys(
    safety: &Safety,
    hwnd: HWND,
    keys: &str,
    point: Option<Point>,
) -> Result<String, ActionError> {
    actions::prepare(safety, hwnd, true)?;
    let (held, code) = read_keys(keys)?;
    match office::kind_of(hwnd) {
        Some(Kind::Word) => return Err(not_possible(WORD_IGNORES_KEYS)),
        Some(Kind::Excel) if !held.is_empty() => return Err(not_possible(EXCEL_IGNORES_CTRL)),
        Some(Kind::Excel) if [keys::ENTER, keys::TAB].contains(&code) => {
            if let Some(grid) = office::visible_child(hwnd, office::EXCEL_GRID) {
                return finish_cell(safety, hwnd, grid, keys, code);
            }
        }
        _ => {}
    }
    let place = match point {
        Some(point) => Place::at(hwnd, point)?,
        None => Place::whole(focused_control(hwnd).unwrap_or(hwnd)),
    };
    if is_chromium(place.control) {
        return Err(not_possible(
            "That is a Chromium/Electron area; not possible in the background.",
        ));
    }
    let send = || send_key(hwnd, place.control, &held, code);
    let (sent, guard) = guarded_input(safety, hwnd, send)?;
    sent.map_err(ActionError::Other)?;
    Place::whole(place.control).show_in_preview(keys);
    let class = win32::class_name(place.control);
    Ok(format!("Pressed {keys} in a '{class}' control. {guard}"))
}

const WORD_IGNORES_KEYS: &str = "Word ignores keys sent in the background. Use type_text for text, and click the buttons on the ribbon \
                                 or the title bar (Save, Undo...) for commands.";
const EXCEL_IGNORES_CTRL: &str = "Excel ignores Ctrl and Shift shortcuts sent in the background. Click the buttons on the ribbon or the \
                                  title bar (Save, Undo...) instead.";

/// "ctrl+s" -> the keys to hold (Ctrl, Shift), and the one to press.
fn read_keys(keys: &str) -> Result<(Vec<u32>, u32), ActionError> {
    let other = |text: String| ActionError::Other(text);
    let (held, last) = keys::split(keys).ok_or_else(|| other("no keys given".into()))?;
    let held = held.iter().map(|name| match name.as_str() {
        "ctrl" | "control" => Ok(keys::CONTROL),
        "shift" => Ok(keys::SHIFT),
        "alt" | "win" | "windows" | "meta" => Err(not_possible(&format!(
            "'{name}' shortcuts are not possible in the background (Alt opens menus and can bring the app to the front)."
        ))),
        _ => Err(other(format!("unknown modifier '{name}'"))),
    });
    let held = held.collect::<Result<_, _>>()?;
    let code = keys::code(&last).ok_or_else(|| other(format!("unknown key '{last}'")))?;
    Ok((held, code))
}

fn send_key(hwnd: HWND, control: HWND, held: &[u32], code: u32) -> Result<(), String> {
    if held.is_empty() {
        keys::post(control, code, Move::Down)?;
        keys::post(control, code, Move::Up)?;
        sleep(Duration::from_millis(300));
        return Ok(());
    }
    let table = KeyTable::share(hwnd)?;
    for &key in held {
        table.set(key, true);
    }
    keys::post(control, code, Move::Down)?;
    keys::post(control, code, Move::Up)?;
    sleep(Duration::from_millis(600)); // the app handles it while the keys "are down"
    Ok(())
}

/// Enter or Tab in Excel: it finishes a cell edit, if one is open.
fn finish_cell(
    safety: &Safety,
    hwnd: HWND,
    grid: HWND,
    keys: &str,
    code: u32,
) -> Result<String, ActionError> {
    let enter = || office::excel_enter(hwnd, grid, code);
    let (done, guard) = guarded_input(safety, hwnd, enter)?;
    done?;
    Place::whole(grid).show_in_preview(keys);
    Ok(format!(
        "Pressed {keys} in Excel (it finishes a cell edit, if one is open). {guard}"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_read() {
        let read = |keys: &str| read_keys(keys).map_err(|error| error.text());
        assert_eq!(read("enter"), Ok((vec![], keys::ENTER)));
        assert_eq!(
            read("Ctrl+Shift+z"),
            Ok((vec![keys::CONTROL, keys::SHIFT], 0x5A))
        );
        for (wrong, why) in [
            ("alt+f4", "'alt' shortcuts are not possible"),
            ("win+r", "'win' shortcuts are not possible"),
            ("ctrl+q+s", "unknown modifier 'q'"),
            ("f13", "unknown key 'f13'"),
            ("ctrl", "unknown key 'ctrl'"),
            ("+", "no keys given"),
        ] {
            assert!(read(wrong).unwrap_err().contains(why), "{wrong}");
        }
    }
}
