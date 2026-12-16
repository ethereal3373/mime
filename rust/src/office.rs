//! office.rs - typing in Microsoft Word and Excel (docs/history/office-spike.md).
//!
//! Word and Excel react to background clicks and scrolling like any other app,
//! but typing needs special handling:
//!
//!   Excel  Characters sent to the grid ('EXCEL7') start editing the cell. Excel
//!          then treats a hidden cell editor ('EXCEL6') as having the keyboard,
//!          and Enter (or Tab) must go THERE to finish the edit. Window messages
//!          only, like the rest of Mime.
//!
//!   Word   A Word window in the background ignores every keyboard message. So
//!          Mime asks Word itself to type, through Office's automation
//!          interface, with ONE narrow request: "type this text where this
//!          window's cursor is". Windows hands over the object of exactly one
//!          window (AccessibleObjectFromWindow on the allowed window's page), so
//!          Mime can only ever reach that document. Nothing else of the
//!          interface is used: no macros, no files, no other documents.
//!
//! Also here: the link checks before a click (Excel: is there a link under the
//! point? Word: does a plain click open links in this Word?).

use std::thread::sleep;
use std::time::Duration;

use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize, DISPATCH_FLAGS, DISPATCH_METHOD,
    DISPATCH_PROPERTYGET, DISPPARAMS, EXCEPINFO, IDispatch,
};
use windows::Win32::System::Variant::{VARIANT, VariantClear};
use windows::Win32::UI::Accessibility::AccessibleObjectFromWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::IsWindowEnabled;
use windows::core::{BSTR, GUID, Interface, PCWSTR};

use crate::keys::{self, Move};
use crate::win32;

pub const WORD_PAGE: &str = "_WwG";
pub const WORD_MAIN: &str = "OpusApp";
pub const EXCEL_GRID: &str = "EXCEL7";
pub const EXCEL_EDITOR: &str = "EXCEL6";
pub const EXCEL_MAIN: &str = "XLMAIN";
const WM_CHAR: u32 = 0x0102;

/// Word or Excel could not do it (busy, a pop-up open, ...). The text is
/// meant for the agent.
pub struct OfficeError(pub String);

#[derive(Clone, Copy, PartialEq)]
pub enum Kind {
    Word,
    Excel,
}

/// Word, Excel or neither, from the main window's class.
pub fn kind_of(top: HWND) -> Option<Kind> {
    match win32::class_name(top).as_str() {
        WORD_MAIN => Some(Kind::Word),
        EXCEL_MAIN => Some(Kind::Excel),
        _ => None,
    }
}

/// The visible child window of `top` with this class, if any.
pub fn visible_child(top: HWND, name: &str) -> Option<HWND> {
    win32::child_windows(top)
        .into_iter()
        .find(|&child| win32::class_name(child) == name && win32::is_visible(child))
}

/// A pop-up of the app (sign-in, a message...) disables its main window;
/// then nothing can be done until the user closes it.
fn check_not_blocked(top: HWND) -> Result<(), OfficeError> {
    // SAFETY: only a window handle; Windows checks it.
    if unsafe { IsWindowEnabled(top) }.as_bool() {
        return Ok(());
    }
    Err(OfficeError(
        "Office is showing a pop-up for this window (for example a sign-in or a message), so it can't be used right now. \
         Ask the user to look at the app and close the pop-up; Mime never touches it."
            .into(),
    ))
}

/// The control the app itself treats as having the keyboard. This is the
/// app's own bookkeeping, not the real focus: it doesn't move anything.
fn keyboard_control(top: HWND) -> Option<HWND> {
    win32::focus_of_thread(win32::thread_id(top))
}

fn is_cell_editor(control: Option<HWND>) -> bool {
    control.is_some_and(|control| win32::class_name(control) == EXCEL_EDITOR)
}

// --- Excel: window messages ----------------------------------------------------------

/// Send Enter/Tab to the cell editor if a cell is being edited (else to the grid).
fn excel_finish(top: HWND, grid: HWND, vk: u32) {
    sleep(Duration::from_millis(250)); // let Excel handle the characters first
    let control = match keyboard_control(top) {
        Some(editor) if is_cell_editor(Some(editor)) => editor,
        _ => grid,
    };
    // (if the program is gone, the next question to it says so)
    let _ = keys::post(control, vk, Move::Down);
    let _ = keys::post(control, vk, Move::Up);
    sleep(Duration::from_millis(250));
}

/// Type into the selected cell. A tab finishes the cell and moves right, a
/// new line finishes it and moves down. At the end, an open edit is always
/// finished with Enter: while a cell is being edited Excel is stuck.
pub fn excel_type(top: HWND, grid: HWND, text: &str) -> Result<(), OfficeError> {
    check_not_blocked(top)?;
    let text = text.replace("\r\n", "\n").replace('\r', "\n");
    let mut pending = false; // characters typed since the last Enter/Tab
    for ch in text.chars() {
        if ch == '\n' || ch == '\t' {
            excel_finish(top, grid, if ch == '\n' { keys::ENTER } else { keys::TAB });
            pending = false;
        } else {
            let _ = win32::post_message(grid, WM_CHAR, ch as usize, 1);
            pending = true;
            sleep(Duration::from_millis(10));
        }
    }
    if pending {
        excel_finish(top, grid, keys::ENTER);
    }
    sleep(Duration::from_millis(200));
    if is_cell_editor(keyboard_control(top)) {
        return Err(OfficeError(
            "Excel did not finish editing the cell. Ask the user to look at it.".into(),
        ));
    }
    Ok(())
}

/// Enter (or Tab) in Excel: finishes an open cell edit, else moves the selection.
pub fn excel_enter(top: HWND, grid: HWND, vk: u32) -> Result<(), OfficeError> {
    check_not_blocked(top)?;
    excel_finish(top, grid, vk);
    Ok(())
}

// --- Office's automation interface: a minimal late-bound object ----------------------

/// The same memory layout as Windows' VARIANT (24 bytes), filled by hand.
#[repr(C)]
#[derive(Default)]
struct Variant {
    kind: u16,
    reserved: [u16; 3],
    value: [u64; 2],
}

const VT_EMPTY: u16 = 0;
const VT_I4: u16 = 3;
const VT_R8: u16 = 5;
const VT_BSTR: u16 = 8;
const VT_DISPATCH: u16 = 9;
const VT_BOOL: u16 = 11;
const RPC_E_CALL_REJECTED: i32 = 0x8001_0001_u32 as i32;
const OBJID_NATIVEOM: i32 = 0xFFFF_FFF0_u32 as i32; // "the app's own object for this window"

/// An argument for a request.
pub enum Arg<'a> {
    Int(i32),
    Text(&'a str),
}

/// What a request answered.
pub enum Value {
    Nothing,
    Int(i32),
    Bool(bool),
    Number(f64),
    Text(String),
    Object(Dispatch),
    Other,
}

impl Value {
    fn object(self) -> Option<Dispatch> {
        match self {
            Value::Object(object) => Some(object),
            _ => None,
        }
    }
    fn int(&self) -> Option<i32> {
        match self {
            Value::Int(number) => Some(*number),
            _ => None,
        }
    }
    /// Is there something (not empty, not 0, not false)?
    fn is_truthy(&self) -> bool {
        match self {
            Value::Nothing => false,
            Value::Int(number) => *number != 0,
            Value::Bool(flag) => *flag,
            Value::Number(number) => *number != 0.0,
            Value::Text(text) => !text.is_empty(),
            Value::Object(_) | Value::Other => true,
        }
    }
}

/// The arguments of a request, as Office wants them: the last one first.
struct Arguments {
    list: Vec<Variant>,
    /// `list` points to these texts. They are freed together, after the request.
    _texts: Vec<BSTR>,
}

impl Arguments {
    fn new(args: &[Arg]) -> Arguments {
        let (mut list, mut texts) = (Vec::new(), Vec::new());
        for arg in args.iter().rev() {
            let (kind, value) = match arg {
                Arg::Int(number) => (VT_I4, u64::from(*number as u32)),
                Arg::Text(text) => {
                    let text = BSTR::from(*text);
                    let place = text.as_ptr() as u64;
                    texts.push(text); // (the letters stay where they are)
                    (VT_BSTR, place)
                }
            };
            list.push(Variant {
                kind,
                value: [value, 0],
                ..Default::default()
            });
        }
        Arguments {
            list,
            _texts: texts,
        }
    }

    /// Valid as long as `self` is there.
    fn for_office(&mut self) -> DISPPARAMS {
        let list = match self.list.is_empty() {
            true => std::ptr::null_mut(),
            false => self.list.as_mut_ptr().cast(),
        };
        DISPPARAMS {
            rgvarg: list,
            rgdispidNamedArgs: std::ptr::null_mut(),
            cArgs: self.list.len() as u32,
            cNamedArgs: 0,
        }
    }
}

/// Get a property or call a method by name.
pub struct Dispatch(IDispatch);

impl Dispatch {
    /// Office's number for a name.
    fn number_of(&self, name: &str) -> windows::core::Result<i32> {
        let wide: Vec<u16> = name.encode_utf16().chain([0]).collect();
        let names = [PCWSTR(wide.as_ptr())];
        let mut number = 0i32;
        // SAFETY: one name with a 0 at its end, and a place for one number. `wide` lives until the
        // end.
        unsafe {
            self.0
                .GetIDsOfNames(&GUID::zeroed(), names.as_ptr(), 1, 0, &mut number)
        }?;
        Ok(number)
    }

    /// One request. Its answer must be read with `unwrap`, which frees it.
    fn ask(
        &self,
        number: i32,
        flags: DISPATCH_FLAGS,
        arguments: &mut Arguments,
    ) -> windows::core::Result<Variant> {
        let mut result = Variant::default();
        let mut error = EXCEPINFO::default(); // (frees its own texts when dropped)
        // SAFETY: `arguments` lives until the end, and `result` has the layout of a VARIANT (a
        // test checks that).
        unsafe {
            self.0.Invoke(
                number,
                &GUID::zeroed(),
                0,
                flags,
                &arguments.for_office(),
                Some(std::ptr::from_mut(&mut result).cast::<VARIANT>()),
                Some(&mut error),
                None,
            )
        }?;
        Ok(result)
    }

    fn invoke(
        &self,
        name: &str,
        flags: DISPATCH_FLAGS,
        args: &[Arg],
    ) -> Result<Value, OfficeError> {
        let code = |error: &windows::core::Error| error.code().0;
        let number = self.number_of(name).map_err(|error| {
            let code = code(&error);
            OfficeError(format!("Office doesn't know '{name}' (error {code:#x})."))
        })?;
        let mut arguments = Arguments::new(args);
        // Office says "busy" now and then: up to 5 seconds that is worth waiting for.
        for _ in 0..20 {
            match self.ask(number, flags, &mut arguments) {
                Ok(result) => return Ok(unwrap(result)),
                Err(error) if code(&error) == RPC_E_CALL_REJECTED => {
                    sleep(Duration::from_millis(250));
                }
                Err(error) => {
                    let code = code(&error);
                    return Err(OfficeError(format!(
                        "Office could not do '{name}' (error {code:#x})."
                    )));
                }
            }
        }
        Err(OfficeError(
            "Office is busy or showing a pop-up and refused the request. Ask the user to look at the app."
                .into(),
        ))
    }

    pub fn get(&self, name: &str) -> Result<Value, OfficeError> {
        self.invoke(name, DISPATCH_PROPERTYGET | DISPATCH_METHOD, &[])
    }

    pub fn call(&self, name: &str, args: &[Arg]) -> Result<Value, OfficeError> {
        self.invoke(name, DISPATCH_METHOD, args)
    }

    /// A property that must be an object.
    fn object(&self, name: &str) -> Result<Dispatch, OfficeError> {
        self.get(name)?
            .object()
            .ok_or_else(|| OfficeError(format!("Office gave no '{name}'.")))
    }
}

/// Read a request's answer, then free it (an object is kept: we own it now).
fn unwrap(mut result: Variant) -> Value {
    let value = match result.kind {
        VT_DISPATCH => {
            let pointer = result.value[0] as *mut std::ffi::c_void;
            return if pointer.is_null() {
                Value::Nothing
            } else {
                // SAFETY: Office gave us this object, with one reference that is ours now.
                Value::Object(Dispatch(unsafe { IDispatch::from_raw(pointer) }))
            };
        }
        VT_BSTR => {
            let pointer = result.value[0] as *const u16;
            if pointer.is_null() {
                Value::Text(String::new())
            } else {
                // a BSTR keeps its length (in bytes) just before the text
                // SAFETY: a text from Office is a BSTR: its length in bytes stands in the 4 bytes
                // before it.
                let length = unsafe { *(pointer as *const u32).offset(-1) } as usize / 2;
                // SAFETY: ...and so many letters are there. The text is freed only below.
                Value::Text(String::from_utf16_lossy(unsafe {
                    std::slice::from_raw_parts(pointer, length)
                }))
            }
        }
        VT_I4 => Value::Int(result.value[0] as u32 as i32),
        VT_BOOL => Value::Bool(result.value[0] as u16 != 0),
        VT_R8 => Value::Number(f64::from_bits(result.value[0])), // e.g. a number in a cell
        VT_EMPTY => Value::Nothing,
        _ => Value::Other,
    };
    // SAFETY: `result` came from a request, so what it points to is ours to free; nobody uses it
    // after this.
    let _ = unsafe { VariantClear(&mut result as *mut Variant as *mut VARIANT) };
    value
}

/// COM needs this on the thread that uses it (cheap, and undone after).
struct Apartment(bool);

impl Apartment {
    fn start() -> Apartment {
        // SAFETY: undone in `drop`, on the same thread: an Apartment never leaves its function.
        Apartment(unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok())
    }
}

impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            // SAFETY: belongs to the successful CoInitializeEx in `start`.
            unsafe { CoUninitialize() };
        }
    }
}

/// Office's own object for exactly this window (Word and Excel: its Window
/// object). Use it inside an Apartment.
fn window_object(control: HWND) -> Result<Dispatch, OfficeError> {
    let mut pointer = std::ptr::null_mut();
    // SAFETY: asks for exactly the interface that `pointer` is for.
    let outcome = unsafe {
        AccessibleObjectFromWindow(
            control,
            OBJID_NATIVEOM as u32,
            &IDispatch::IID,
            &mut pointer,
        )
    };
    match outcome {
        // SAFETY: Windows gave us this object, with one reference that is ours now.
        Ok(()) if !pointer.is_null() => Ok(Dispatch(unsafe { IDispatch::from_raw(pointer) })),
        Ok(()) => Err(OfficeError(
            "Office did not hand over this window's document (error 0x0).".into(),
        )),
        Err(error) => Err(OfficeError(format!(
            "Office did not hand over this window's document (error {:#x}).",
            error.code().0 as u32
        ))),
    }
}

pub const LINK_REFUSAL: &str = "That spot holds a link. Clicking it would open the link, and Office would show a security warning and come to the front, so Mime never clicks links in Excel. Select the cell with the arrow keys instead.";

pub const WORD_LINK_SETTING_REFUSAL: &str = "In this Word, a plain click opens links (the setting \"Use Ctrl+Click to follow hyperlink\" is off), and Office would come to the front. So Mime doesn't click on the page here. Ask the user to switch that setting back on (File > Options > Advanced).";

/// Word opens a link only with Ctrl+click (unless the person changed that),
/// and Mime never holds Ctrl while clicking. Finding the link under one exact
/// point is not reliable in Word (a link holds its hidden address as text),
/// so Mime checks the setting instead.
pub fn word_plain_click_opens_links(page: HWND) -> Result<bool, OfficeError> {
    let _apartment = Apartment::start();
    let options = window_object(page)?
        .object("Application")?
        .object("Options")?;
    Ok(!options.get("CtrlClickHyperlinkToOpen")?.is_truthy())
}

/// Excel: `found` is what RangeFromPoint returned (a cell, or a shape).
fn has_link(found: &Dispatch) -> Result<bool, OfficeError> {
    let as_cell = || -> Result<bool, OfficeError> {
        if found.object("Hyperlinks")?.get("Count")?.int().unwrap_or(0) > 0 {
            return Ok(true);
        }
        Ok(
            matches!(found.get("Formula")?, Value::Text(formula) if formula.to_uppercase().contains("HYPERLINK(")),
        )
    };
    if let Ok(answer) = as_cell() {
        return Ok(answer);
    }
    // a shape or picture: it has one Hyperlink, or none
    let Ok(link) = found.get("Hyperlink") else {
        return Ok(false);
    };
    let Some(link) = link.object() else {
        return Ok(false);
    };
    Ok(link.get("Address")?.is_truthy() || link.get("SubAddress")?.is_truthy())
}

/// Excel: true if the point is on a cell (or shape) with a link.
pub fn link_at(
    top: HWND,
    control: HWND,
    screen_x: i32,
    screen_y: i32,
) -> Result<bool, OfficeError> {
    check_not_blocked(top)?;
    let _apartment = Apartment::start();
    let window = window_object(control)?;
    match window
        .call("RangeFromPoint", &[Arg::Int(screen_x), Arg::Int(screen_y)])?
        .object()
    {
        Some(found) => has_link(&found),
        None => Ok(false),
    }
}

/// Ask Word to type `text` at this window's cursor. Returns how far the
/// cursor moved (the number of characters Word inserted).
pub fn word_type(top: HWND, page: HWND, text: &str) -> Result<i32, OfficeError> {
    check_not_blocked(top)?;
    let text = text.replace("\r\n", "\n").replace('\n', "\r"); // Word: \r starts a new paragraph
    let _apartment = Apartment::start();
    let selection = window_object(page)?.object("Selection")?;
    let before = selection.get("Start")?.int().unwrap_or(0);
    selection.call("TypeText", &[Arg::Text(&text)])?;
    Ok(selection.get("Start")?.int().unwrap_or(0) - before)
}

#[cfg(test)]
mod tests {
    use super::*;
    use windows::Win32::Foundation::SysAllocString;

    #[test]
    fn our_variant_has_windows_layout() {
        assert_eq!(
            std::mem::size_of::<Variant>(),
            std::mem::size_of::<VARIANT>()
        );
        assert_eq!(
            std::mem::align_of::<Variant>(),
            std::mem::align_of::<VARIANT>()
        );
    }

    #[test]
    fn answers_are_read() {
        let number = Variant {
            kind: VT_I4,
            value: [(-5i32) as u32 as u64, 0],
            ..Default::default()
        };
        assert!(matches!(unwrap(number), Value::Int(-5)));
        let flag = Variant {
            kind: VT_BOOL,
            value: [0xFFFF, 0],
            ..Default::default()
        };
        assert!(matches!(unwrap(flag), Value::Bool(true)));
        let text = BSTR::from("HYPERLINK(");
        let copy = Variant {
            kind: VT_BSTR,
            value: [
                // SAFETY: `text` lives until the end; `unwrap` frees the copy.
                unsafe { SysAllocString(PCWSTR(text.as_ptr())) }.into_raw() as u64,
                0,
            ],
            ..Default::default()
        };
        assert!(matches!(unwrap(copy), Value::Text(t) if t == "HYPERLINK("));
        assert!(!Value::Text(String::new()).is_truthy() && Value::Text("x".into()).is_truthy());
    }
}
