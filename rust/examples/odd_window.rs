//! odd_window.rs - a window that looks, to Mime, like one it must refuse to use.
//! ONLY for the tests (tests/test_allow_rules.py); not part of mime.exe.
//!
//! What Windows tells about a window is its class, its parts and its program. So
//! this makes a window with any class name and any part in it. Copied under another
//! name, it also stands for another program.
//!
//!     odd_window <title> <class> [<class of a part inside>]
//!     odd_window --inside <window number>     a part inside ANOTHER program's window
//!
//! Build:  cargo build --release --example odd_window

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetMessageW, MSG, PostQuitMessage,
    RegisterClassW, SW_SHOWNOACTIVATE, ShowWindow, WINDOW_EX_STYLE, WINDOW_STYLE, WM_DESTROY,
    WNDCLASSW, WS_CHILD, WS_OVERLAPPEDWINDOW, WS_VISIBLE,
};
use windows::core::{HSTRING, PCWSTR};

unsafe extern "system" fn on_message(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_DESTROY {
        // SAFETY: only asks this thread's own message loop to end.
        unsafe { PostQuitMessage(0) };
        return LRESULT(0);
    }
    // SAFETY: passes on exactly what Windows gave us.
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

/// A window of this class; `inside`: as a part of that window.
fn window(class: &str, title: &str, inside: Option<HWND>) -> HWND {
    let (class, title) = (HSTRING::from(class), HSTRING::from(title));
    let style = match inside {
        Some(_) => WS_CHILD | WS_VISIBLE,
        None => WINDOW_STYLE(WS_OVERLAPPEDWINDOW.0),
    };
    // SAFETY: the texts live until the calls return, and on_message has the
    // signature Windows expects.
    unsafe {
        let module = GetModuleHandleW(None).expect("module");
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: module.into(),
            lpszClassName: PCWSTR(class.as_ptr()),
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            &class,
            &title,
            style,
            60,
            60,
            320,
            200,
            inside,
            None,
            Some(module.into()),
            None,
        )
        .expect("window");
        if inside.is_none() {
            let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE); // never comes to the front
        }
        hwnd
    }
}

fn main() {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
        ["--inside", number] => {
            let number: isize = number.parse().expect("a window number");
            window("MimeOddPart", "", Some(HWND(number as *mut _)));
        }
        [title, class] => {
            window(class, title, None);
        }
        [title, class, part] => {
            let outside = window(class, title, None);
            window(part, "", Some(outside));
        }
        _ => panic!("see the top of rust/examples/odd_window.rs"),
    }
    println!("ready");
    let mut message = MSG::default();
    // SAFETY: the plain message loop of every Windows program.
    while unsafe { GetMessageW(&mut message, None, 0, 0) }.0 > 0 {
        // SAFETY: the message was just filled in by GetMessageW.
        unsafe { DispatchMessageW(&message) };
    }
}
