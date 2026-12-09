//! win32.rs - the small set of Windows functions Mime needs, in one place
//! (like mime/win32.py). Everything else calls these, never Windows directly.
//!
//! A "window handle" (HWND) is Windows' number for one window. Mime passes it
//! to Claude as `window_id`.

use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    EnumChildWindows, EnumWindows, GA_ROOT, GetAncestor, GetClassNameW, GetWindowRect,
    GetWindowTextW, GetWindowThreadProcessId, IsIconic, IsWindow, IsWindowVisible,
};
use windows::core::{BOOL, PWSTR};

/// A window's handle as a plain number, the way Claude sees it.
pub fn id_of(hwnd: HWND) -> i64 {
    hwnd.0 as isize as i64
}

/// A window's title (or a control's text).
pub fn window_text(hwnd: HWND) -> String {
    let mut buffer = [0u16; 512];
    let length = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// The window's class: the kind of window, e.g. "Notepad" or "EXCEL7".
pub fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// The id of the process (running program) that owns a window.
pub fn process_id(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// Full program path of a process, e.g. `C:\Windows\System32\notepad.exe`,
/// or "?" if Windows won't tell.
pub fn process_path(pid: u32) -> String {
    unsafe {
        let Ok(handle) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else {
            return "?".into();
        };
        let mut buffer = [0u16; 1024];
        let mut size = buffer.len() as u32;
        let ok = QueryFullProcessImageNameW(
            handle,
            PROCESS_NAME_WIN32,
            PWSTR(buffer.as_mut_ptr()),
            &mut size,
        )
        .is_ok();
        let _ = CloseHandle(handle);
        if ok { String::from_utf16_lossy(&buffer[..size as usize]) } else { "?".into() }
    }
}

/// Program file name of a process, e.g. "notepad.exe" ("?" if unknown).
pub fn process_name(pid: u32) -> String {
    let path = process_path(pid);
    path.rsplit('\\').next().unwrap_or("?").to_string()
}

/// (left, top, right, bottom) of a window, in screen pixels.
pub fn window_rect(hwnd: HWND) -> (i32, i32, i32, i32) {
    let mut rect = RECT::default();
    let _ = unsafe { GetWindowRect(hwnd, &mut rect) };
    (rect.left, rect.top, rect.right, rect.bottom)
}

pub fn is_window(hwnd: HWND) -> bool {
    unsafe { IsWindow(Some(hwnd)) }.as_bool()
}

pub fn is_minimized(hwnd: HWND) -> bool {
    unsafe { IsIconic(hwnd) }.as_bool()
}

/// True if this is a top-level window (not a part inside another window).
pub fn is_top_level(hwnd: HWND) -> bool {
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    root == hwnd
}

/// Windows calls this once per window found; it adds the window to the list
/// that `list` points to. Returning TRUE means "go on".
unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
    let found = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
    found.push(hwnd);
    BOOL(1)
}

/// All visible top-level windows, front to back.
pub fn top_level_windows() -> Vec<HWND> {
    let mut found: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut found as *mut _ as isize)) };
    found.retain(|&hwnd| unsafe { IsWindowVisible(hwnd) }.as_bool());
    found
}

/// ALL windows inside `parent`, at any depth.
pub fn child_windows(parent: HWND) -> Vec<HWND> {
    let mut found: Vec<HWND> = Vec::new();
    let _ = unsafe { EnumChildWindows(Some(parent), Some(collect), LPARAM(&mut found as *mut _ as isize)) };
    found
}
