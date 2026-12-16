//! win32.rs - the Windows functions that several parts of Mime need, each wrapped
//! so that calling it is safe.
//!
//! A "window handle" (HWND) is Windows' number for one window. Mime passes it
//! to Claude as `window_id`.

use windows::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, HWND, LPARAM, POINT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Threading::{
    OpenProcess, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION, QueryFullProcessImageNameW,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CWP_SKIPINVISIBLE, CWP_SKIPTRANSPARENT, ChildWindowFromPointEx, EnumChildWindows, EnumWindows,
    GA_ROOT, GA_ROOTOWNER, GUITHREADINFO, GetAncestor, GetClassNameW, GetForegroundWindow,
    GetGUIThreadInfo, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IsChild, IsIconic,
    IsWindow, IsWindowVisible, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW,
};
use windows::core::{BOOL, PWSTR};

/// Real pixel coordinates even on monitors with scaling (125 %, 150 %...).
/// Without it Windows gives Mime shrunken sizes there.
pub fn use_real_pixels() {
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext,
    };
    // SAFETY: only sets how this program counts pixels.
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
}

/// A window's handle as a plain number, the way Claude sees it.
pub fn id_of(hwnd: HWND) -> i64 {
    hwnd.0 as isize as i64
}

/// The other way round: Claude's number as a window's handle.
pub fn window_of(id: i64) -> HWND {
    HWND(id as isize as *mut std::ffi::c_void)
}

/// A window's inside, without the frame and the title bar: where it begins in the
/// window's picture, and its size (x, y, width, height).
pub fn inside(hwnd: HWND) -> (i32, i32, i32, i32) {
    let (mut size, mut corner) = (RECT::default(), POINT::default());
    // SAFETY: fills in our own struct.
    let _ = unsafe { windows::Win32::UI::WindowsAndMessaging::GetClientRect(hwnd, &mut size) };
    // SAFETY: fills in our own struct.
    let _ = unsafe { ClientToScreen(hwnd, &mut corner) };
    let (left, top, _, _) = window_rect(hwnd);
    (corner.x - left, corner.y - top, size.right, size.bottom)
}

/// A window's title (or a control's text).
pub fn window_text(hwnd: HWND) -> String {
    let mut buffer = [0u16; 512];
    // SAFETY: writes into our own array, and knows how long it is.
    let length = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// The window's class: the kind of window, e.g. "Notepad" or "EXCEL7".
pub fn class_name(hwnd: HWND) -> String {
    let mut buffer = [0u16; 256];
    // SAFETY: writes into our own array, and knows how long it is.
    let length = unsafe { GetClassNameW(hwnd, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length.max(0) as usize])
}

/// The id of the process (running program) that owns a window.
pub fn process_id(hwnd: HWND) -> u32 {
    let mut pid = 0u32;
    // SAFETY: a place for the number.
    unsafe { GetWindowThreadProcessId(hwnd, Some(&mut pid)) };
    pid
}

/// Full program path of a process, e.g. `C:\Windows\System32\notepad.exe`,
/// or "?" if Windows won't tell.
pub fn process_path(pid: u32) -> String {
    // SAFETY: the handle is closed before the end, and the path goes into our own array, whose
    // length is in `size`.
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
        if ok {
            String::from_utf16_lossy(&buffer[..size as usize])
        } else {
            "?".into()
        }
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
    // SAFETY: fills in our own struct.
    let _ = unsafe { GetWindowRect(hwnd, &mut rect) };
    (rect.left, rect.top, rect.right, rect.bottom)
}

pub fn is_window(hwnd: HWND) -> bool {
    // SAFETY: only a window handle; Windows checks it.
    unsafe { IsWindow(Some(hwnd)) }.as_bool()
}

pub fn is_minimized(hwnd: HWND) -> bool {
    // SAFETY: only a window handle; Windows checks it.
    unsafe { IsIconic(hwnd) }.as_bool()
}

/// True if this is a top-level window (not a part inside another window).
pub fn is_top_level(hwnd: HWND) -> bool {
    // SAFETY: only a window handle; Windows checks it.
    let root = unsafe { GetAncestor(hwnd, GA_ROOT) };
    root == hwnd
}

/// Windows calls this once per window found; it adds the window to the list
/// that `list` points to. Returning TRUE means "go on".
unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
    // SAFETY: `list` is the Vec that this file gave to EnumWindows or EnumChildWindows; nobody
    // else touches it meanwhile.
    let found = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
    found.push(hwnd);
    BOOL(1)
}

/// All visible top-level windows, front to back.
pub fn top_level_windows() -> Vec<HWND> {
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: `collect` gets our own list, and only during this call.
    let _ = unsafe { EnumWindows(Some(collect), LPARAM(&mut found as *mut _ as isize)) };
    // SAFETY: only a window handle; Windows checks it.
    found.retain(|&hwnd| unsafe { IsWindowVisible(hwnd) }.as_bool());
    found
}

/// ALL windows inside `parent`, at any depth.
pub fn child_windows(parent: HWND) -> Vec<HWND> {
    let mut found: Vec<HWND> = Vec::new();
    // SAFETY: `collect` gets our own list, and only during this call.
    let _ = unsafe {
        EnumChildWindows(
            Some(parent),
            Some(collect),
            LPARAM(&mut found as *mut _ as isize),
        )
    };
    found
}

// --- for actions ------------------------------------------------

pub const WM_VSCROLL: u32 = 0x0115;
pub const WM_MOUSEWHEEL: u32 = 0x020A;
pub const SB_LINEUP: usize = 0;
pub const SB_LINEDOWN: usize = 1;
pub const WHEEL_DELTA: i32 = 120;

/// Pack two 16-bit coordinates into one number (low = x, high = y).
pub fn make_lparam(x: i32, y: i32) -> isize {
    (((y & 0xFFFF) << 16) | (x & 0xFFFF)) as isize
}

/// The innermost visible child window of `top` under a screen point, and the
/// point relative to that child. Unlike WindowFromPoint this ignores any
/// OTHER window covering the point on screen: it only looks inside `top`.
pub fn deepest_child_at(top: HWND, screen_x: i32, screen_y: i32) -> (HWND, i32, i32) {
    let mut current = top;
    loop {
        let mut point = POINT {
            x: screen_x,
            y: screen_y,
        };
        // SAFETY: fills in our own struct.
        let _ = unsafe { ScreenToClient(current, &mut point) };
        // SAFETY: a window handle and numbers; Windows checks them.
        let child = unsafe {
            ChildWindowFromPointEx(current, point, CWP_SKIPINVISIBLE | CWP_SKIPTRANSPARENT)
        };
        if child.0.is_null() || child == current {
            return (current, point.x, point.y);
        }
        current = child;
    }
}

/// True if this kind of control gets a special message for a double click.
pub fn wants_double_clicks(hwnd: HWND) -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{CS_DBLCLKS, GCL_STYLE, GetClassLongPtrW};
    // SAFETY: only a window handle; Windows checks it.
    let style = unsafe { GetClassLongPtrW(hwnd, GCL_STYLE) };
    style & CS_DBLCLKS.0 as usize != 0
}

/// PostMessage: put a message in the window's queue and return at once.
/// If Windows refuses because the app runs as administrator (we don't),
/// says so.
pub fn post_message(hwnd: HWND, message: u32, wparam: usize, lparam: isize) -> Result<(), String> {
    // SAFETY: what Mime posts are numbers, never pointers.
    match unsafe { PostMessageW(Some(hwnd), message, WPARAM(wparam), LPARAM(lparam)) } {
        Ok(()) => Ok(()),
        Err(error) if error.code() == ERROR_ACCESS_DENIED.to_hresult() => {
            Err("Windows blocked the message (the app probably runs as administrator)".into())
        }
        Err(error) => Err(format!(
            "PostMessage failed (Windows error {})",
            error.code().0 & 0xFFFF
        )),
    }
}

/// Did the click message that is being handled come from a real mouse (or touch
/// screen, pen, touchpad)? Windows knows: messages another program sent come
/// back as "unknown", input made by a program as "injected" (docs/history/settings-window-plan.md).
/// Only for Mime's own buttons that give the agent more; STOP takes any click.
pub fn real_click() -> bool {
    use windows::Win32::UI::Input::{
        GetCurrentInputMessageSource, IMO_HARDWARE, INPUT_MESSAGE_SOURCE,
    };
    if cfg!(feature = "fake-clicks-for-tests") {
        return true;
    }
    let mut source = INPUT_MESSAGE_SOURCE::default();
    // SAFETY: fills in our own struct.
    unsafe { GetCurrentInputMessageSource(&mut source) }.is_ok() && source.originId == IMO_HARDWARE
}

// --- which program started this one ----------------------------------------------------

/// When a process started, in Windows' own count. With the process id it names
/// one process for good: Windows uses the numbers again.
pub fn started_at(pid: u32) -> Option<u64> {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::GetProcessTimes;
    // SAFETY: the handle is closed below.
    let handle = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.ok()?;
    let (mut start, mut end, mut kernel, mut user) = Default::default();
    let asked: windows::core::Result<()> =
        // SAFETY: an open handle, and places for its four answers.
        unsafe { GetProcessTimes(handle, &mut start, &mut end, &mut kernel, &mut user) };
    // SAFETY: ours, and used by nobody after this.
    let _ = unsafe { CloseHandle(handle) };
    asked.ok()?;
    let number =
        |time: FILETIME| u64::from(time.dwHighDateTime) << 32 | u64::from(time.dwLowDateTime);
    (number(end) == 0).then(|| number(start)) // (an end: only a handle keeps it in the list)
}

/// The program this Mime works for (Claude Code): the one that started it, not
/// counting cmd.exe, which runs bin/mime.cmd. As (process id, when it started).
pub fn host() -> Option<(u32, u64)> {
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    // SAFETY: the handle is closed below.
    let snapshot = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
    let mut parents = std::collections::HashMap::new();
    let mut entry = PROCESSENTRY32W {
        dwSize: size_of::<PROCESSENTRY32W>() as u32,
        ..Default::default()
    };
    // SAFETY: fills in our own struct, whose size it says.
    let mut more = unsafe { Process32FirstW(snapshot, &mut entry) }.is_ok();
    while more {
        parents.insert(entry.th32ProcessID, entry.th32ParentProcessID);
        // SAFETY: fills in our own struct, whose size it says.
        more = unsafe { Process32NextW(snapshot, &mut entry) }.is_ok();
    }
    // SAFETY: ours, and used by nobody after this.
    let _ = unsafe { CloseHandle(snapshot) };
    let mut pid = std::process::id();
    for _ in 0..8 {
        let child_started = started_at(pid)?;
        pid = *parents.get(&pid)?;
        let started = started_at(pid).filter(|&started| started <= child_started)?; // (else: its number was used again)
        if process_name(pid).to_lowercase() != "cmd.exe" {
            return Some((pid, started));
        }
    }
    None
}

// --- making a window active inside its own program (see actions.rs) --------------

/// The thread that owns a window (its "program", as far as input goes).
pub fn thread_id(hwnd: HWND) -> u32 {
    // SAFETY: without a place for the process, it only gives the thread.
    unsafe { GetWindowThreadProcessId(hwnd, None) }
}

/// The window that is active inside that thread, if any.
pub fn active_window_of_thread(thread: u32) -> Option<HWND> {
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: fills in our own struct, whose size it says.
    unsafe { GetGUIThreadInfo(thread, &mut info) }.ok()?;
    (!info.hwndActive.0.is_null()).then_some(info.hwndActive)
}

/// The top window that owns `hwnd` (for a dialog: the window it belongs to).
pub fn root_owner(hwnd: HWND) -> HWND {
    // SAFETY: only a window handle; Windows checks it.
    unsafe { GetAncestor(hwnd, GA_ROOTOWNER) }
}

pub fn foreground_window() -> HWND {
    // SAFETY: nothing but numbers go in and out.
    unsafe { GetForegroundWindow() }
}

// --- typing and keys --------------------------------------------------

pub const WM_GETTEXTLENGTH: u32 = 0x000E;
pub const WM_KEYDOWN: u32 = 0x0100;
pub const WM_KEYUP: u32 = 0x0101;
pub const EM_SETSEL: u32 = 0x00B1;
const EM_REPLACESEL: u32 = 0x00C2;

/// SendMessage with a time limit (2 s), so a frozen app can't freeze Mime.
/// The window's answer, or None if it didn't answer in time.
pub fn send_message(hwnd: HWND, message: u32, wparam: usize, lparam: isize) -> Option<usize> {
    let mut result = 0usize;
    // SAFETY: `lparam` is a number, or in `insert_text` a text that lives until this returns.
    // Windows hands the other program a copy of it, so it may even answer too late.
    let ok = unsafe {
        SendMessageTimeoutW(
            hwnd,
            message,
            WPARAM(wparam),
            LPARAM(lparam),
            SMTO_ABORTIFHUNG,
            2000,
            Some(&mut result),
        )
    };
    (ok.0 != 0).then_some(result)
}

/// Put text into a text field at its cursor, as if it was pasted. False: the program
/// didn't answer in time.
pub fn insert_text(field: HWND, text: &str) -> bool {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    // (the text lives until the program has answered; Windows copies it over)
    send_message(field, EM_REPLACESEL, 1, wide.as_ptr() as isize).is_some()
}

/// Does the window react at all? Many of Windows' functions wait for the window's
/// program without any limit, so a stuck one would block Mime for good. Ask this
/// before taking its picture, making it active or moving it.
pub fn reacts(hwnd: HWND) -> bool {
    send_message(hwnd, 0, 0, 0).is_some() // WM_NULL: a message that means nothing
}

/// The control that has the keyboard focus inside that thread, if any.
pub fn focus_of_thread(thread: u32) -> Option<HWND> {
    let mut info = GUITHREADINFO {
        cbSize: std::mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: fills in our own struct, whose size it says.
    unsafe { GetGUIThreadInfo(thread, &mut info) }.ok()?;
    (!info.hwndFocus.0.is_null()).then_some(info.hwndFocus)
}

/// True if `child` is `parent` or inside it.
pub fn is_inside(child: HWND, parent: HWND) -> bool {
    // SAFETY: only a window handle; Windows checks it.
    child == parent || unsafe { IsChild(parent, child) }.as_bool()
}

pub fn is_visible(hwnd: HWND) -> bool {
    // SAFETY: only a window handle; Windows checks it.
    unsafe { IsWindowVisible(hwnd) }.as_bool()
}
