//! preview.rs - a small window that shows the AGENT's screen, live (like
//! mime/preview.py, and the Activity of mime/actions.py).
//!
//! What you see: the virtual monitor, scaled down to fit the window, refreshed
//! 5 times per second while the agent works, and once per second when it has
//! done nothing for a while. The picture goes straight from the screen into
//! the window (StretchBlt) and is never saved anywhere.
//!
//! It is careful with your work:
//!   - it opens WITHOUT taking the keyboard focus from your app;
//!   - clicking it doesn't take the focus either (WS_EX_NOACTIVATE), so you
//!     can press its stop button while you keep typing elsewhere;
//!   - while it is minimized it stops refreshing: 0% CPU;
//!   - hidden, the window and its thread are gone completely.
//!
//! On top of the picture:
//!   - a yellow ring where the agent last acted (click, typing, scroll, keys),
//!     with what it did, for a few seconds;
//!   - a strip with Running/STOPPED and a red STOP button (same as Ctrl+Alt+F12).

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Instant;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateFontW, CreatePen, CreateSolidBrush, DEFAULT_CHARSET, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE,
    DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, DRAW_TEXT_FORMAT, Ellipse, EndPaint, FillRect, GetDC,
    GetStockObject, HALFTONE, HBRUSH, HDC, HFONT, HPEN, InvalidateRect, NULL_BRUSH, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, PS_SOLID, ReleaseDC, SRCCOPY, SelectObject, SetBkMode, SetBrushOrgEx, SetStretchBltMode,
    SetTextColor, StretchBlt, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, IDC_ARROW, KillTimer,
    LoadCursorW, MA_NOACTIVATE, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SPI_GETWORKAREA,
    SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetTimer, ShowWindow, SystemParametersInfoW,
    TranslateMessage, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_MOUSEACTIVATE,
    WM_PAINT, WM_SIZE, WM_TIMER, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW,
};
use windows::core::{PCWSTR, w};

use crate::monitors::{Monitor, agent_monitor};
use crate::safety::Safety;
use crate::win32;

const BAR_HEIGHT: i32 = 40; // the strip at the bottom: status text + stop button
const BUTTON_WIDTH: i32 = 190;
const CURSOR_SECONDS: f64 = 4.0; // how long the agent's cursor stays visible after an action
const ACTIVE_SECONDS: f64 = 10.0; // after an action: refresh fast for this long
const FAST_INTERVAL_MS: u32 = 200; // 5 pictures per second while the agent works
const SLOW_INTERVAL_MS: u32 = 1000; // otherwise: one picture per second
const SIZE: (i32, i32) = (640, 420);
const TIMER_ID: usize = 1;
const SIZE_MINIMIZED: usize = 1;
// colours are 0x00BBGGRR
const BACKGROUND: u32 = 0x0020_2020;
const RED: u32 = 0x0030_30D0;
const GREY: u32 = 0x0050_5050;
const WHITE: u32 = 0x00FF_FFFF;
const YELLOW: u32 = 0x0000_D7FF;
const LIGHT_GREY: u32 = 0x00DD_DDDD;

// --- the agent's last action (Python: Activity) ---------------------------------------

struct Latest {
    what: String,
    x: i32,
    y: i32,
    when: Instant,
}

/// Only the last action and where it happened (screen pixels). Nothing else is kept.
static LATEST: Mutex<Option<Latest>> = Mutex::new(None);
/// The open preview window (0 = none), so an action can wake it.
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// An action happened at (x, y): the preview draws the agent's cursor there
/// and refreshes fast for a while.
pub fn record(what: &str, x: i32, y: i32) {
    *LATEST.lock().unwrap_or_else(|p| p.into_inner()) = Some(Latest { what: what.into(), x, y, when: Instant::now() });
    let hwnd = window();
    if !hwnd.0.is_null() && win32::is_window(hwnd) {
        let _ = unsafe { PostMessageW(Some(hwnd), WM_TIMER, WPARAM(TIMER_ID), LPARAM(0)) };
    }
}

/// The middle of a window, in screen pixels.
pub fn center_of(hwnd: HWND) -> (i32, i32) {
    let (left, top, right, bottom) = win32::window_rect(hwnd);
    ((left + right) / 2, (top + bottom) / 2)
}

fn seconds_since_last_action() -> Option<f64> {
    LATEST.lock().unwrap_or_else(|p| p.into_inner()).as_ref().map(|latest| latest.when.elapsed().as_secs_f64())
}

/// (what, screen x, screen y) of the last action, if recent.
fn agent_point() -> Option<(String, i32, i32)> {
    let latest = LATEST.lock().unwrap_or_else(|p| p.into_inner());
    let latest = latest.as_ref()?;
    (latest.when.elapsed().as_secs_f64() <= CURSOR_SECONDS).then(|| (latest.what.clone(), latest.x, latest.y))
}

fn window() -> HWND {
    HWND(WINDOW.load(Ordering::SeqCst) as *mut std::ffi::c_void)
}

// --- showing and hiding (Python: PreviewControl) ----------------------------------------

struct Setup {
    config_path: PathBuf,
    safety: Arc<Safety>,
}

static SETUP: OnceLock<Setup> = OnceLock::new();
static SHOW_HIDE: Mutex<()> = Mutex::new(());

/// Called once by the server: what the preview needs to know.
pub fn set_up(config_path: PathBuf, safety: Arc<Safety>) {
    let _ = SETUP.set(Setup { config_path, safety });
}

pub fn is_open() -> bool {
    let hwnd = window();
    !hwnd.0.is_null() && win32::is_window(hwnd)
}

/// Open the preview (in its own thread), unless it is open.
pub fn show() {
    let _lock = SHOW_HIDE.lock().unwrap_or_else(|p| p.into_inner());
    let Some(setup) = SETUP.get() else { return };
    if is_open() {
        return;
    }
    let (ready, opened) = mpsc::channel();
    let (config_path, safety) = (setup.config_path.clone(), Arc::clone(&setup.safety));
    let started = std::thread::Builder::new().name("preview".into()).spawn(move || run(config_path, safety, ready));
    if started.is_ok() {
        let _ = opened.recv_timeout(std::time::Duration::from_secs(5));
    }
}

/// Close the preview: the window and its thread end.
pub fn hide() {
    let _lock = SHOW_HIDE.lock().unwrap_or_else(|p| p.into_inner());
    if is_open() {
        let _ = win32::post_message(window(), WM_CLOSE, 0, 0);
    }
}

/// Ctrl+Alt+F10.
pub fn toggle() {
    if is_open() { hide() } else { show() }
}

// --- the window ---------------------------------------------------------------------------

struct State {
    config_path: PathBuf,
    safety: Arc<Safety>,
    monitor: Option<Monitor>,
    timer_ms: Option<u32>,
    paused: bool,
    button: RECT,
    brushes: [(u32, HBRUSH); 3],
    pen: HPEN,
    font: HFONT,
}

thread_local! {
    /// The preview's own data; only its thread (where Windows calls
    /// `window_procedure`) ever touches it.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn title(monitor: &Option<Monitor>) -> String {
    match monitor {
        Some(monitor) => format!("Mime - agent screen ({})", monitor.device.trim_start_matches(['\\', '.'])),
        None => "Mime - no agent screen".into(),
    }
}

fn run(config_path: PathBuf, safety: Arc<Safety>, ready: mpsc::Sender<()>) {
    let monitor = agent_monitor(&config_path);
    let window_title: Vec<u16> = wide(&title(&monitor)).into_iter().chain(std::iter::once(0)).collect();
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_procedure),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("MimePreview"),
            ..Default::default()
        };
        RegisterClassW(&class); // a second time just fails: the class is already there
        STATE.with(|state| {
            *state.borrow_mut() = Some(State {
                config_path,
                safety,
                monitor,
                timer_ms: None,
                paused: false,
                button: RECT::default(),
                brushes: [BACKGROUND, RED, GREY].map(|color| (color, CreateSolidBrush(COLORREF(color)))),
                pen: CreatePen(PS_SOLID, 3, COLORREF(YELLOW)),
                font: CreateFontW(-15, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                                  CLEARTYPE_QUALITY, 0, w!("Segoe UI")),
            })
        });
        // bottom-right corner of the main screen's free area
        let mut work = RECT::default();
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as *mut _),
                                      SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let (width, height) = SIZE;
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_APPWINDOW,
            w!("MimePreview"),
            PCWSTR(window_title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            work.right - width - 16,
            work.bottom - height - 16,
            width,
            height,
            None,
            None,
            Some(instance.into()),
            None,
        ) else {
            let _ = ready.send(());
            return;
        };
        WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE); // show, but don't take the focus
        set_timer(hwnd);
        let _ = ready.send(());
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    STATE.with(|state| state.borrow_mut().take());
}

/// Fast while the agent works, else slow.
fn wanted_interval() -> u32 {
    match seconds_since_last_action() {
        Some(seconds) if seconds < ACTIVE_SECONDS => FAST_INTERVAL_MS,
        _ => SLOW_INTERVAL_MS,
    }
}

/// (Re)start the refresh timer if its interval should change.
fn set_timer(hwnd: HWND) {
    let wanted = wanted_interval();
    STATE.with(|state| {
        if let Some(state) = state.borrow_mut().as_mut() {
            if state.timer_ms != Some(wanted) {
                unsafe { SetTimer(Some(hwnd), TIMER_ID, wanted, None) }; // same id: replaces the old timer
                state.timer_ms = Some(wanted);
            }
        }
    });
}

fn with_state<T>(action: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with(|state| state.borrow_mut().as_mut().map(action))
}

unsafe extern "system" fn window_procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_TIMER => {
            if with_state(|state| state.paused).unwrap_or(true) {
                return LRESULT(0); // minimized: a late wake-up does nothing
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) }; // "please repaint"
            set_timer(hwnd);
            LRESULT(0)
        }
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1), // we paint everything: no flicker
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize), // a click must not take the focus
        WM_LBUTTONDOWN => {
            let (x, y) = ((lparam.0 & 0xFFFF) as i32, ((lparam.0 >> 16) & 0xFFFF) as i32);
            let pressed = with_state(|state| {
                let b = state.button;
                (b.left <= x && x < b.right && b.top <= y && y < b.bottom && !state.safety.is_stopped())
                    .then(|| Arc::clone(&state.safety))
            })
            .flatten();
            if let Some(safety) = pressed {
                safety.stop("with the preview's STOP button");
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            }
            LRESULT(0)
        }
        WM_SIZE => {
            let minimized = wparam.0 == SIZE_MINIMIZED;
            let was_paused = with_state(|state| state.paused).unwrap_or(false);
            if minimized && !was_paused {
                let _ = unsafe { KillTimer(Some(hwnd), TIMER_ID) }; // nothing to show: no work at all
                with_state(|state| state.timer_ms = None);
            }
            with_state(|state| state.paused = minimized);
            if !minimized && was_paused {
                set_timer(hwnd);
            }
            LRESULT(0)
        }
        WM_DISPLAYCHANGE => {
            // monitors changed: look again
            with_state(|state| state.monitor = agent_monitor(&state.config_path));
            LRESULT(0)
        }
        WM_DESTROY => {
            let _ = unsafe { KillTimer(Some(hwnd), TIMER_ID) };
            WINDOW.store(0, Ordering::SeqCst);
            with_state(|state| unsafe {
                // give the drawing tools back
                for (_, brush) in state.brushes {
                    let _ = DeleteObject(brush.into());
                }
                let _ = DeleteObject(state.pen.into());
                let _ = DeleteObject(state.font.into());
            });
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn draw_text(dc: HDC, text: &str, mut area: RECT, format: DRAW_TEXT_FORMAT) {
    let mut text = wide(text);
    unsafe { DrawTextW(dc, &mut text, &mut area, format) };
}

fn paint(hwnd: HWND) {
    with_state(|state| unsafe {
        let mut paint = PAINTSTRUCT::default();
        let window_dc = BeginPaint(hwnd, &mut paint);
        let mut client = RECT::default();
        let _ = GetClientRect(hwnd, &mut client);
        let (width, height) = (client.right, client.bottom);
        if width <= 0 || height <= 0 {
            let _ = EndPaint(hwnd, &paint);
            return;
        }
        // Draw into an invisible buffer first, then copy it in one go (no flicker).
        let buffer_dc = CreateCompatibleDC(Some(window_dc));
        let bitmap = CreateCompatibleBitmap(window_dc, width, height);
        let old_bitmap = SelectObject(buffer_dc, bitmap.into());
        let old_font = SelectObject(buffer_dc, state.font.into());
        let brush = |color: u32| state.brushes.iter().find(|(c, _)| *c == color).map(|(_, b)| *b).unwrap_or_default();
        FillRect(buffer_dc, &client, brush(BACKGROUND));
        SetBkMode(buffer_dc, TRANSPARENT); // transparent text background
        let picture = RECT { left: 0, top: 0, right: width, bottom: (height - BAR_HEIGHT).max(1) };
        match &state.monitor {
            Some(m) => {
                let scale = (picture.right as f64 / m.width as f64).min(picture.bottom as f64 / m.height as f64);
                let (w, h) = ((m.width as f64 * scale) as i32, (m.height as f64 * scale) as i32);
                let (x, y) = ((picture.right - w) / 2, (picture.bottom - h) / 2);
                let screen_dc = GetDC(None); // the whole desktop, all monitors
                SetStretchBltMode(buffer_dc, HALFTONE); // smooth when shrinking
                let _ = SetBrushOrgEx(buffer_dc, 0, 0, None);
                let _ = StretchBlt(buffer_dc, x, y, w, h, Some(screen_dc), m.x, m.y, m.width, m.height, SRCCOPY);
                ReleaseDC(None, screen_dc);
                draw_agent_cursor(state, buffer_dc, m, scale, x, y);
            }
            None => {
                SetTextColor(buffer_dc, COLORREF(LIGHT_GREY));
                draw_text(buffer_dc, "No agent screen (virtual monitor not found)", picture,
                          DT_CENTER | DT_VCENTER | DT_SINGLELINE);
            }
        }
        draw_bar(state, buffer_dc, width, height, brush(RED), brush(GREY));
        let _ = BitBlt(window_dc, 0, 0, width, height, Some(buffer_dc), 0, 0, SRCCOPY);
        SelectObject(buffer_dc, old_font);
        SelectObject(buffer_dc, old_bitmap);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(buffer_dc);
        let _ = EndPaint(hwnd, &paint);
    });
}

fn draw_agent_cursor(state: &State, dc: HDC, m: &Monitor, scale: f64, offset_x: i32, offset_y: i32) {
    let Some((what, sx, sy)) = agent_point() else { return };
    if !(m.x <= sx && sx < m.x + m.width && m.y <= sy && sy < m.y + m.height) {
        return; // not on the agent screen
    }
    let x = offset_x + ((sx - m.x) as f64 * scale) as i32;
    let y = offset_y + ((sy - m.y) as f64 * scale) as i32;
    unsafe {
        let old_pen = SelectObject(dc, state.pen.into());
        let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
        let _ = Ellipse(dc, x - 11, y - 11, x + 12, y + 12); // a yellow ring...
        let _ = Ellipse(dc, x - 2, y - 2, x + 3, y + 3); // ...with a dot in the middle
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        SetTextColor(dc, COLORREF(YELLOW));
    }
    let label = RECT { left: x + 16, top: y - 10, right: x + 216, bottom: y + 12 };
    draw_text(dc, &what, label, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS);
}

fn draw_bar(state: &mut State, dc: HDC, width: i32, height: i32, red: HBRUSH, grey: HBRUSH) {
    let stopped = state.safety.is_stopped();
    let top = height - BAR_HEIGHT;
    let button = RECT { left: width - BUTTON_WIDTH - 6, top: top + 5, right: width - 6, bottom: height - 5 };
    state.button = button;
    unsafe {
        FillRect(dc, &button, if stopped { grey } else { red });
        SetTextColor(dc, COLORREF(WHITE));
    }
    draw_text(dc, if stopped { "STOPPED" } else { "STOP  (Ctrl+Alt+F12)" }, button,
              DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    let status = if stopped {
        "STOPPED - the agent can do nothing until the tool restarts".to_string()
    } else {
        match agent_point() {
            Some((what, _, _)) => format!("Running - last action: {what}"),
            None => "Running - agent idle".into(),
        }
    };
    let text = RECT { left: 10, top, right: button.left - 10, bottom: height };
    draw_text(dc, &status, text, DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS);
}


#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_like_python() {
        assert_eq!(title(&None), "Mime - no agent screen");
        let monitor = Monitor {
            device: r"\\.\DISPLAY5".into(),
            adapter: String::new(),
            primary: false,
            x: 0,
            y: 0,
            width: 1,
            height: 1,
            work: (0, 0, 1, 1),
        };
        assert_eq!(title(&Some(monitor)), "Mime - agent screen (DISPLAY5)");
    }
}
