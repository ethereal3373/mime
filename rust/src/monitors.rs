//! monitors.rs - the agent's own screen: moving windows there and back, and the watchdog.
//!
//!   list_monitors()        every monitor Windows knows (name, position, size)
//!   agent_monitor(wanted)  which one is the AGENT's screen:
//!                            1. "agent_monitor" in config.json, e.g. "\\.\DISPLAY3"
//!                            2. otherwise the monitor of the Virtual Display Driver
//!   Mover::move_to         move a window there WITHOUT activating it
//!   Mover::move_back       put it back exactly where it was
//!   restore_all            put EVERY moved window back (stop / exit / crash)
//!
//! Where windows came from is written to a small state file
//! (%LOCALAPPDATA%\mime\moved-windows.json)
//! the moment they move, so that even after a crash they go back:
//!   - a watchdog (`mime.exe watchdog`, started with the first move) waits
//!     for the server to end, for any reason, and then calls restore_all;
//!   - and the next server start restores anything still listed.
//!
//! The file holds only window numbers, process ids and positions: no titles.
//!
//! SetWindowPos with "no activate, no Z-order change" moves a window without
//! bringing it to the front and without touching the mouse or keyboard.

use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};

use serde_json::{Value, json};
use windows::Win32::Foundation::{CloseHandle, HWND, LPARAM, RECT};
use windows::Win32::Graphics::Gdi::{
    DISPLAY_DEVICEW, EnumDisplayDevicesW, EnumDisplayMonitors, GetMonitorInfoW, HDC, HMONITOR,
    MONITORINFO, MONITORINFOEXW,
};
use windows::Win32::System::Threading::{
    GetExitCodeProcess, INFINITE, OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION,
    PROCESS_SYNCHRONIZE, WaitForSingleObject,
};
use windows::Win32::UI::WindowsAndMessaging::{
    IsZoomed, SWP_ASYNCWINDOWPOS, SWP_NOACTIVATE, SWP_NOOWNERZORDER, SWP_NOZORDER, SetWindowPos,
};
use windows::core::{BOOL, PCWSTR};

use crate::win32;

const MONITORINFOF_PRIMARY: u32 = 1;
const STILL_ACTIVE: u32 = 259;

/// The window can't be moved (in the background).
pub struct MoveError(pub String);

#[derive(Clone)]
pub struct Monitor {
    pub device: String,
    pub adapter: String,
    pub primary: bool,
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    /// The part not covered by the taskbar: (left, top, right, bottom).
    pub work: (i32, i32, i32, i32),
}

fn text_of(wide: &[u16]) -> String {
    let end = wide.iter().position(|&c| c == 0).unwrap_or(wide.len());
    String::from_utf16_lossy(&wide[..end])
}

/// "\\.\DISPLAY2" -> the graphics adapter's name, e.g. "Virtual Display Driver".
fn adapter_name(device: &str) -> String {
    let mut index = 0;
    loop {
        let mut info = DISPLAY_DEVICEW {
            cb: std::mem::size_of::<DISPLAY_DEVICEW>() as u32,
            ..Default::default()
        };
        // SAFETY: fills in our own struct, whose size it says.
        if !unsafe { EnumDisplayDevicesW(PCWSTR::null(), index, &mut info, 0) }.as_bool() {
            return String::new();
        }
        if text_of(&info.DeviceName) == device {
            return text_of(&info.DeviceString);
        }
        index += 1;
    }
}

unsafe extern "system" fn collect_monitor(
    handle: HMONITOR,
    _dc: HDC,
    _rect: *mut RECT,
    list: LPARAM,
) -> BOOL {
    // SAFETY: `list` is the Vec in `list_monitors`; nobody else touches it meanwhile.
    let list = unsafe { &mut *(list.0 as *mut Vec<HMONITOR>) };
    list.push(handle);
    BOOL(1)
}

pub fn list_monitors() -> Vec<Monitor> {
    let mut handles: Vec<HMONITOR> = Vec::new();
    // SAFETY: `collect_monitor` gets our own list, and only during this call.
    let _ = unsafe {
        EnumDisplayMonitors(
            None,
            None,
            Some(collect_monitor),
            LPARAM(&mut handles as *mut _ as isize),
        )
    };
    handles
        .into_iter()
        .filter_map(|handle| {
            let mut info = MONITORINFOEXW::default();
            info.monitorInfo.cbSize = std::mem::size_of::<MONITORINFOEXW>() as u32;
            // SAFETY: the bigger struct begins with the smaller one, and says its own size.
            if !unsafe {
                GetMonitorInfoW(handle, &mut info as *mut MONITORINFOEXW as *mut MONITORINFO)
            }
            .as_bool()
            {
                return None;
            }
            let (m, w) = (info.monitorInfo.rcMonitor, info.monitorInfo.rcWork);
            let device = text_of(&info.szDevice);
            Some(Monitor {
                adapter: adapter_name(&device),
                device,
                primary: info.monitorInfo.dwFlags & MONITORINFOF_PRIMARY != 0,
                x: m.left,
                y: m.top,
                width: m.right - m.left,
                height: m.bottom - m.top,
                work: (w.left, w.top, w.right, w.bottom),
            })
        })
        .collect()
}

/// Where Mime's own windows open: the main screen's free area. The tests name another
/// screen with MIME_WINDOWS_ON (e.g. \\.\DISPLAY2), so they don't open over your work.
pub fn place_for_windows() -> RECT {
    place_on(&std::env::var("MIME_WINDOWS_ON").unwrap_or_default())
}

/// The free area of the screen called `wanted`, else of the main one.
fn place_on(wanted: &str) -> RECT {
    let monitors = list_monitors();
    let named = monitors
        .iter()
        .find(|m| !wanted.is_empty() && m.device.eq_ignore_ascii_case(wanted));
    let (left, top, right, bottom) = named
        .or(monitors.iter().find(|m| m.primary))
        .map_or((0, 0, 1280, 720), |m| m.work);
    RECT {
        left,
        top,
        right,
        bottom,
    }
}

/// The agent's screen: the one called `wanted` ("agent_monitor" in config.json), or
/// with "" the virtual one. None if it isn't there.
pub fn agent_monitor(wanted: &str) -> Option<Monitor> {
    list_monitors().into_iter().find(|monitor| {
        if wanted.is_empty() {
            monitor.adapter.to_lowercase().contains("virtual display")
        } else {
            monitor.device.to_lowercase() == wanted.to_lowercase()
        }
    })
}

/// The monitor that holds the centre of `rect`.
fn monitor_of(rect: (i32, i32, i32, i32)) -> Option<Monitor> {
    let (cx, cy) = ((rect.0 + rect.2) / 2, (rect.1 + rect.3) / 2);
    list_monitors()
        .into_iter()
        .find(|m| m.x <= cx && cx < m.x + m.width && m.y <= cy && cy < m.y + m.height)
}

// --- the state file -------------------------------------

/// The windows that are on the agent's screen now (their numbers).
pub fn moved_windows(path: &Path) -> Vec<i64> {
    let windows = windows_of(&read_state(path));
    let numbers = windows.iter().filter_map(|entry| entry["hwnd"].as_i64());
    numbers.collect()
}

fn read_state(path: &Path) -> Value {
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| serde_json::from_str::<Value>(&text).ok())
        .filter(|state| state["windows"].is_array())
        .unwrap_or_else(|| json!({"owner_pid": 0, "windows": []}))
}

/// All-or-nothing: written to a temporary file first, then renamed over the
/// old one, so there is never a half-written file.
fn write_state(path: &Path, state: &Value) {
    if let Some(folder) = path.parent() {
        let _ = std::fs::create_dir_all(folder);
    }
    let temporary = path.with_extension("tmp");
    if std::fs::write(&temporary, state.to_string()).is_ok() {
        let _ = std::fs::rename(&temporary, path);
    }
}

fn windows_of(state: &Value) -> Vec<Value> {
    state["windows"].as_array().cloned().unwrap_or_default()
}

pub fn process_alive(pid: u32) -> bool {
    // SAFETY: the handle is closed below.
    let Ok(handle) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else {
        return false;
    };
    let mut code = 0u32;
    // SAFETY: an open handle and a place for the number.
    let _ = unsafe { GetExitCodeProcess(handle, &mut code) };
    // SAFETY: ours, and used by nobody after this.
    let _ = unsafe { CloseHandle(handle) };
    code == STILL_ACTIVE
}

/// Without activating it. A window that doesn't react moves later, when it does again:
/// the stop key must never have to wait for a stuck program.
fn set_position(hwnd: HWND, x: i32, y: i32, width: i32, height: i32) -> bool {
    let mut flags = SWP_NOZORDER | SWP_NOACTIVATE | SWP_NOOWNERZORDER;
    if !win32::reacts(hwnd) {
        flags |= SWP_ASYNCWINDOWPOS;
    }
    // SAFETY: a window handle and numbers; Windows checks them.
    unsafe { SetWindowPos(hwnd, None, x, y, width, height, flags) }.is_ok()
}

/// Move one recorded window back. False if the window is gone.
fn put_back(entry: &Value) -> bool {
    let hwnd = HWND(entry["hwnd"].as_i64().unwrap_or(0) as isize as *mut std::ffi::c_void);
    let pid = entry["pid"].as_u64().unwrap_or(0) as u32;
    if !win32::is_window(hwnd) || win32::process_id(hwnd) != pid {
        return false; // closed, or the number now belongs to another window
    }
    let rect: Vec<i32> = entry["rect"]
        .as_array()
        .map(|r| {
            r.iter()
                .filter_map(Value::as_i64)
                .map(|v| v as i32)
                .collect()
        })
        .unwrap_or_default();
    let [left, top, right, bottom] = rect[..] else {
        return false;
    };
    set_position(hwnd, left, top, right - left, bottom - top)
}

/// Only one thread at a time reads, changes and writes the state file.
static STATE_FILE: Mutex<()> = Mutex::new(());

/// Put back the windows of this server that `may_stay` says no to.
pub fn restore_unless(path: &Path, may_stay: impl Fn(HWND) -> bool) -> usize {
    let _one = STATE_FILE.lock().unwrap_or_else(|p| p.into_inner());
    let mut state = read_state(path);
    if state["owner_pid"].as_u64() != Some(u64::from(std::process::id())) {
        return 0;
    }
    let (stay, go): (Vec<Value>, Vec<Value>) = windows_of(&state)
        .into_iter()
        .partition(|entry| may_stay(win32::window_of(entry["hwnd"].as_i64().unwrap_or(0))));
    if go.is_empty() {
        return 0;
    }
    let restored = go.iter().filter(|entry| put_back(entry)).count();
    state["windows"] = json!(stay);
    write_state(path, &state);
    restored
}

/// Put every recorded window back; returns how many. only_if_owner_dead:
/// leave them if the server that moved them still runs (it owns them).
pub fn restore_all(path: &Path, only_if_owner_dead: bool) -> usize {
    let _one = STATE_FILE.lock().unwrap_or_else(|p| p.into_inner());
    let state = read_state(path);
    let windows = windows_of(&state);
    if windows.is_empty() {
        return 0;
    }
    let owner = state["owner_pid"].as_u64().unwrap_or(0) as u32;
    if only_if_owner_dead && owner != 0 && process_alive(owner) {
        return 0;
    }
    let restored = windows.iter().filter(|entry| put_back(entry)).count();
    write_state(path, &json!({"owner_pid": owner, "windows": []}));
    restored
}

// --- moving --------------------------------------------------------------------------------

pub struct Mover {
    pub state_file: PathBuf,
    /// Start the watchdog just before the first window is moved. Until then
    /// there is nothing to put back, so most sessions never need it.
    watchdog_on_first_move: bool,
    watchdog_started: AtomicBool,
}

impl Mover {
    pub fn new(state_file: PathBuf, watchdog_on_first_move: bool) -> Mover {
        Mover {
            state_file,
            watchdog_on_first_move,
            watchdog_started: AtomicBool::new(false),
        }
    }

    fn state(&self) -> Value {
        let mut state = read_state(&self.state_file);
        state["owner_pid"] = json!(std::process::id());
        state
    }

    fn is_moved(&self, hwnd: HWND) -> bool {
        windows_of(&read_state(&self.state_file))
            .iter()
            .any(|entry| entry["hwnd"].as_i64() == Some(win32::id_of(hwnd)))
    }

    pub fn move_to(&self, hwnd: HWND, monitor: &Monitor) -> Result<String, MoveError> {
        if win32::is_minimized(hwnd) {
            return Err(MoveError(
                "The window is minimized. Restoring it would bring it to the front, so moving it is not possible in the background.".into(),
            ));
        }
        let rect = win32::window_rect(hwnd);
        let current = monitor_of(rect);
        if current.as_ref().is_some_and(|c| c.device == monitor.device) {
            return Ok("The window is already on that screen.".into());
        }
        let (left, top, right, bottom) = monitor.work;
        let (x, y, width, height);
        // SAFETY: only a window handle; Windows checks it.
        let zoomed = unsafe { IsZoomed(hwnd) }.as_bool();
        if let Some(current) = current.as_ref().filter(|_| zoomed) {
            // A maximized window is moved WITHOUT un-maximizing it (that would
            // bring it to the front): the same place over the edges of the new
            // screen's work area, and that area's size.
            let work = current.work;
            x = left + rect.0 - work.0;
            y = top + rect.1 - work.1;
            width = (right - left) + (rect.2 - rect.0) - (work.2 - work.0);
            height = (bottom - top) + (rect.3 - rect.1) - (work.3 - work.1);
        } else {
            width = (rect.2 - rect.0).min(right - left);
            height = (rect.3 - rect.1).min(bottom - top);
            // keep the same distance from the screen's top-left corner, if it fits
            let (offset_x, offset_y) = current
                .as_ref()
                .map_or((0, 0), |c| (rect.0 - c.work.0, rect.1 - c.work.1));
            x = left + offset_x.min((right - left) - width).max(0);
            y = top + offset_y.min((bottom - top) - height).max(0);
        }

        // Crash safety, part 1: the watchdog runs before any window leaves its place.
        self.ensure_watchdog();
        let _one = STATE_FILE.lock().unwrap_or_else(|p| p.into_inner());
        // Part 2: write down where it was BEFORE moving it.
        let mut state = self.state();
        if !self.is_moved(hwnd) {
            let mut windows = windows_of(&state);
            windows.push(
                json!({"hwnd": win32::id_of(hwnd), "pid": win32::process_id(hwnd),
                                "rect": [rect.0, rect.1, rect.2, rect.3]}),
            );
            state["windows"] = json!(windows);
        }
        write_state(&self.state_file, &state);
        if !set_position(hwnd, x, y, width, height) {
            return Err(MoveError(
                "Windows refused to move this window (it may run as administrator).".into(),
            ));
        }
        Ok(format!("Moved to {}.", monitor.device))
    }

    pub fn move_back(&self, hwnd: HWND) -> String {
        let _one = STATE_FILE.lock().unwrap_or_else(|p| p.into_inner());
        let mut state = self.state();
        let windows = windows_of(&state);
        let Some(entry) = windows
            .iter()
            .find(|entry| entry["hwnd"].as_i64() == Some(win32::id_of(hwnd)))
        else {
            return "This window was not moved by Mime.".into();
        };
        let ok = put_back(entry);
        state["windows"] = json!(
            windows
                .iter()
                .filter(|e| e["hwnd"].as_i64() != Some(win32::id_of(hwnd)))
                .collect::<Vec<_>>()
        );
        write_state(&self.state_file, &state);
        if ok {
            "Moved back to where it was.".into()
        } else {
            "The window no longer exists.".into()
        }
    }
}

// --- the watchdog ------------------------------------------------------------------------------

const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const CREATE_BREAKAWAY_FROM_JOB: u32 = 0x0100_0000;

/// Start `mime.exe watchdog ...` quietly (no window), outside the server's
/// job, so whoever ends the server's job (e.g. Claude Code) doesn't end it.
fn spawn_quietly(arguments: &[String]) -> Option<std::process::Child> {
    let exe = std::env::current_exe().ok()?;
    let command = |flags| {
        Command::new(&exe)
            .arg("watchdog")
            .args(arguments)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(flags)
            .spawn()
    };
    command(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB)
        .or_else(|_| command(CREATE_NO_WINDOW))
        .ok()
}

impl Mover {
    /// For programs on the invisible desktop too: if Mime crashes, Windows ends
    /// them, and the watchdog removes the small permission (hidden.rs).
    pub fn ensure_watchdog(&self) {
        if self.watchdog_on_first_move && !self.watchdog_started.swap(true, Ordering::SeqCst) {
            start_watchdog(&self.state_file);
        }
    }
}

/// Start the watchdog for THIS process: it puts windows back when we end.
/// Through a short-lived middle process, so the watchdog is nobody's child:
/// ending the server's whole process tree can't end it.
fn start_watchdog(state_file: &Path) {
    let arguments = [
        "--spawn".to_string(),
        std::process::id().to_string(),
        state_file.display().to_string(),
    ];
    if let Some(mut middle) = spawn_quietly(&arguments) {
        let _ = middle.wait();
    }
}

/// `mime.exe watchdog <server pid> <state file>`: sleep until that process
/// ends (0% CPU: Windows wakes us), then put every listed window back.
/// `mime.exe watchdog --spawn <pid> <file>`: the middle process.
pub fn watchdog_main(arguments: &[String]) -> i32 {
    if arguments.first().map(String::as_str) == Some("--spawn") {
        spawn_quietly(&arguments[1..]);
        return 0;
    }
    let (Some(pid), Some(state_file)) = (
        arguments.first().and_then(|p| p.parse::<u32>().ok()),
        arguments.get(1),
    ) else {
        return 1;
    };
    // SAFETY: the handle is closed below.
    if let Ok(handle) = unsafe { OpenProcess(PROCESS_SYNCHRONIZE, false, pid) } {
        // SAFETY: open, and closed only here.
        unsafe {
            WaitForSingleObject(handle, INFINITE);
            let _ = CloseHandle(handle);
        }
    }
    restore_all(Path::new(state_file), false);
    let _ = crate::hidden::remove_bare_account();
    0
}

#[cfg(test)]
mod place_tests {
    use super::*;
    use windows::Win32::UI::WindowsAndMessaging::{
        SPI_GETWORKAREA, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
    };

    /// In normal use (no MIME_WINDOWS_ON), Mime's windows open on the main screen, as always.
    #[test]
    fn normally_on_the_main_screen() {
        crate::win32::use_real_pixels();
        let mut main = RECT::default();
        // SAFETY: for this question, the answer is one RECT.
        unsafe {
            SystemParametersInfoW(
                SPI_GETWORKAREA,
                0,
                Some((&mut main as *mut RECT).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
            .unwrap();
        }
        assert_eq!(place_on(""), main);
        assert_eq!(place_on("a screen that isn't there"), main);
    }
}
