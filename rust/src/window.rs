//! window.rs - what Mime's own two windows (preview and settings) have in common:
//! opening without the keyboard focus, never taking it, and repainting.
//!
//! All of it is for the thread that made the window: Windows wants that.

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Threading::GetCurrentThreadId;
use windows::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW,
    HCBT_ACTIVATE, HWND_NOTOPMOST, HWND_TOPMOST, IDC_ARROW, KillTimer, LoadCursorW, MINMAXINFO,
    MSG, PostQuitMessage, RegisterClassW, SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SWP_NOZORDER, SetTimer, SetWindowPos, SetWindowTextW, SetWindowsHookExW,
    ShowWindow, TranslateMessage, UnhookWindowsHookEx, WH_CBT, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_NCLBUTTONDOWN, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, PCWSTR};

use crate::look::Canvas;

/// The function Windows calls for everything that happens to a window.
pub type Procedure = unsafe extern "system" fn(HWND, u32, WPARAM, LPARAM) -> LRESULT;

/// Make a window, not shown yet. It never gets the keyboard focus by itself.
pub fn make(
    class: PCWSTR,
    procedure: Procedure,
    title: &str,
    place: RECT,
    more: (WINDOW_STYLE, WINDOW_EX_STYLE),
) -> Option<HWND> {
    let title = HSTRING::from(title);
    // SAFETY: `class` is a constant of the caller, `title` lives until the end, and
    // `procedure` has the signature Windows expects.
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(procedure),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class,
            ..Default::default()
        }); // (a second time it just fails: the class is there already)
        CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_APPWINDOW | more.1,
            class,
            &title,
            WS_OVERLAPPEDWINDOW | more.0,
            place.left,
            place.top,
            place.right - place.left,
            place.bottom - place.top,
            None,
            None,
            Some(instance.into()),
            None,
        )
        .ok()
    }
}

/// Show it, without taking the focus.
pub fn show(hwnd: HWND) {
    // SAFETY: only a window handle; Windows checks it.
    let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
}

/// In front of the other windows, also of the program the user works in, without
/// taking the focus. (A program in the background can't simply put its window in
/// front of the active one: Windows keeps it behind. A window "always on top" goes
/// in front of all, though, so it becomes one for a moment, and then an ordinary
/// window again: it stays in front, but the next window the user clicks covers it.)
pub fn raise(hwnd: HWND) {
    let flags = SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE;
    // SAFETY: only a window handle; Windows checks it.
    unsafe {
        let _ = SetWindowPos(hwnd, Some(HWND_TOPMOST), 0, 0, 0, 0, flags);
        let _ = SetWindowPos(hwnd, Some(HWND_NOTOPMOST), 0, 0, 0, 0, flags);
    }
}

/// Is all of the window inside `area`?
pub fn is_inside(hwnd: HWND, area: RECT) -> bool {
    let (left, top, right, bottom) = crate::win32::window_rect(hwnd);
    area.left <= left && area.top <= top && right <= area.right && bottom <= area.bottom
}

pub fn place(hwnd: HWND, place: RECT) {
    let (width, height) = (place.right - place.left, place.bottom - place.top);
    let flags = SWP_NOACTIVATE | SWP_NOZORDER;
    // SAFETY: only a window handle and numbers; Windows checks them.
    let _ = unsafe { SetWindowPos(hwnd, None, place.left, place.top, width, height, flags) };
}

/// The size of the inside: (width, height).
pub fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut client = RECT::default();
    // SAFETY: fills in our own struct.
    let _ = unsafe { GetClientRect(hwnd, &mut client) };
    (client.right, client.bottom)
}

pub fn set_title(hwnd: HWND, title: &str) {
    // SAFETY: the text lives until the call returns.
    let _ = unsafe { SetWindowTextW(hwnd, &HSTRING::from(title)) };
}

/// Ask for a WM_TIMER every `milliseconds`. The same `id` again replaces the old one.
pub fn start_timer(hwnd: HWND, id: usize, milliseconds: u32) {
    // SAFETY: without a function of our own, Windows only sends messages.
    unsafe { SetTimer(Some(hwnd), id, milliseconds, None) };
}

pub fn stop_timer(hwnd: HWND, id: usize) {
    // SAFETY: only a window handle and a number; Windows checks them.
    let _ = unsafe { KillTimer(Some(hwnd), id) };
}

/// Have Windows ask for all of it (or only `area`) to be painted again soon.
pub fn repaint(hwnd: HWND, area: Option<RECT>) {
    let area = area.as_ref().map(|area| area as *const RECT);
    // SAFETY: `area` points to our own copy, which lives until the end.
    let _ = unsafe { InvalidateRect(Some(hwnd), area, false) };
}

/// WM_PAINT: `draw` gets the part that Windows wants to have painted, and says which part
/// it will paint. Then it draws there; the window shows it in one go.
pub fn paint(hwnd: HWND, part: impl FnOnce(RECT) -> RECT, draw: impl FnOnce(&mut Canvas, RECT)) {
    let mut job = PAINTSTRUCT::default();
    // SAFETY: BeginPaint and EndPaint belong together, with the same `job`.
    unsafe {
        let dc = BeginPaint(hwnd, &mut job);
        let area = part(job.rcPaint);
        if let Some(mut canvas) = Canvas::new(dc, area) {
            draw(&mut canvas, area);
            canvas.copy_to(dc);
        }
        let _ = EndPaint(hwnd, &job);
    }
}

/// Handle the window's messages until it is gone (`quit`).
pub fn run_messages() {
    let mut message = MSG::default();
    // SAFETY: the plain message loop of every Windows program.
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

/// End `run_messages`.
pub fn quit() {
    // SAFETY: only puts a message in this thread's own queue.
    unsafe { PostQuitMessage(0) };
}

/// What Windows does with a message by itself.
pub fn by_default(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    // SAFETY: a message that Windows sent us is passed on as it is.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// Where the mouse is, in the window. `lparam`: of a mouse message.
pub fn mouse_place(lparam: LPARAM) -> (i32, i32) {
    let low = (lparam.0 & 0xFFFF) as i16;
    let high = ((lparam.0 >> 16) & 0xFFFF) as i16;
    (i32::from(low), i32::from(high))
}

/// WM_GETMINMAXINFO: the user can't make the window smaller than this.
///
/// # Safety
/// `lparam` must come from that message.
pub unsafe fn limit_size(lparam: LPARAM, (width, height): (i32, i32)) {
    // SAFETY: for this message it points to a struct that we may change.
    let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
    info.ptMinTrackSize = POINT {
        x: width,
        y: height,
    };
}

/// WM_DPICHANGED: the window is on a screen with another scaling now. Takes the place
/// that Windows suggests, and gives the new scaling (96 = 100 %).
///
/// # Safety
/// `lparam` must come from that message.
pub unsafe fn scaling_changed(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> i32 {
    // SAFETY: for this message it points to the suggested place.
    place(hwnd, unsafe { *(lparam.0 as *const RECT) });
    ((wparam.0 & 0xFFFF) as i32).max(96)
}

/// WM_NCLBUTTONDOWN: the user takes the title bar or an edge with the mouse.
/// Windows moves and sizes the window as always, but it would also make it the
/// active one, and the keyboard must stay with the program the user works in.
/// So Windows asks first (a "hook", only for this thread and only until the
/// mouse button is up), and the answer is no. The taskbar and Alt+Tab still work.
pub fn frame_pressed(hwnd: HWND, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    raise(hwnd);
    // SAFETY: the hook is for this thread only, and gone before this function ends.
    let hook = unsafe { SetWindowsHookExW(WH_CBT, Some(refuse_focus), None, GetCurrentThreadId()) };
    let answer = by_default(hwnd, WM_NCLBUTTONDOWN, wparam, lparam); // until the button is up
    if let Ok(hook) = hook {
        // SAFETY: the one set above, and only once.
        let _ = unsafe { UnhookWindowsHookEx(hook) };
    }
    answer
}

unsafe extern "system" fn refuse_focus(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HCBT_ACTIVATE as i32 {
        return LRESULT(1); // no
    }
    // SAFETY: passes on exactly what Windows gave us.
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_mouse_can_be_left_of_the_window() {
        assert_eq!(mouse_place(LPARAM(0x0014_000A)), (10, 20));
        // -3 and -1, as while a button is held and the mouse leaves the window
        assert_eq!(mouse_place(LPARAM(0xFFFF_FFFD)), (-3, -1));
    }
}
