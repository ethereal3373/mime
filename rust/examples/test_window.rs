//! test_window.rs - a plain Windows window with a text box, used ONLY by the
//! tests as a target for clicks and scrolling.
//! It is a separate program, not part of mime.exe.
//!
//! Each test gets a FRESH window: never active inside its own program, which
//! is exactly the case that used to jump to the front at the first click
//! (fixed in v0.9.1, in both versions). Notepad can't be put back into that
//! state on demand; this window starts in it every time.
//!
//! It opens WITHOUT coming to the front (SW_SHOWNOACTIVATE), with 200 lines
//! of text so there is something to scroll, and closes when the test ends it.
//!
//! Build:  cargo build --release --example test_window

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, ES_AUTOVSCROLL, ES_MULTILINE, GW_CHILD,
    GetClientRect, GetMessageW, GetWindow, MSG, MoveWindow, PostQuitMessage, RegisterClassW,
    SW_SHOWNOACTIVATE, SetWindowTextW, ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_DESTROY, WM_SIZE, WNDCLASSW, WS_CHILD, WS_OVERLAPPEDWINDOW, WS_VISIBLE, WS_VSCROLL,
};
use windows::core::{HSTRING, w};

unsafe extern "system" fn on_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SAFETY: `hwnd` is the window this message is for, and what we don't handle is passed on as
    // it is.
    unsafe {
        match message {
            WM_SIZE => {
                // the text box fills the window
                let mut area = Default::default();
                let _ = GetClientRect(hwnd, &mut area);
                if let Ok(text_box) = GetWindow(hwnd, GW_CHILD) {
                    let _ = MoveWindow(text_box, 0, 0, area.right, area.bottom, true);
                }
                LRESULT(0)
            }
            WM_DESTROY => {
                PostQuitMessage(0);
                LRESULT(0)
            }
            _ => DefWindowProcW(hwnd, message, wparam, lparam),
        }
    }
}

fn main() {
    // SAFETY: the plain way to make a window: the class name is a constant, the texts live until
    // each call returns, and on_message has the signature Windows expects.
    unsafe {
        let module = GetModuleHandleW(None).expect("module");
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: module.into(),
            lpszClassName: w!("MimeTestWindow"),
            ..Default::default()
        };
        RegisterClassW(&class);
        // MIME_TEST_WINDOW_AT = "left,top": where it opens (tests/__init__.py)
        let at = std::env::var("MIME_TEST_WINDOW_AT").unwrap_or_default();
        let (left, top) = at
            .split_once(',')
            .and_then(|(x, y)| Some((x.parse().ok()?, y.parse().ok()?)))
            .unwrap_or((200, 200));
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("MimeTestWindow"),
            w!("Mime test window"),
            WS_OVERLAPPEDWINDOW,
            left,
            top,
            640,
            480,
            None,
            None,
            Some(module.into()),
            None,
        )
        .expect("window");
        let text_box = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("EDIT"),
            None,
            WS_CHILD
                | WS_VISIBLE
                | WS_VSCROLL
                | WINDOW_STYLE((ES_MULTILINE | ES_AUTOVSCROLL) as u32),
            0,
            0,
            640,
            480,
            Some(window),
            None,
            Some(module.into()),
            None,
        )
        .expect("text box");
        let lines: Vec<String> = (1..=200)
            .map(|n| format!("Line {n} of the Mime test window."))
            .collect();
        let _ = SetWindowTextW(text_box, &HSTRING::from(lines.join("\r\n")));
        let _ = ShowWindow(window, SW_SHOWNOACTIVATE); // never comes to the front
        on_message(window, WM_SIZE, WPARAM(0), LPARAM(0));

        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
