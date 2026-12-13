//! preview.rs - a small window that shows the AGENT's screen, live (like
//! mime/preview.py, and the Activity of mime/actions.py).
//!
//! What you see: the virtual monitor, scaled down to fit the window, refreshed
//! 5 times per second while the agent works, and once per second when it has
//! done nothing for a while. The picture goes straight from the screen into
//! the window (StretchBlt) and is never saved anywhere.
//!
//! While the agent works with a program on the invisible desktop, the preview
//! shows that program's windows instead (always 5 times per second). Another
//! thread takes those pictures: a program that hangs can't block the preview,
//! so the STOP button always works. A button "Open on my screen" then starts a
//! copy of the program for the user to play. Only the user can press it.
//!
//! The "Settings" button opens Mime's settings (settings_window.rs). It and
//! "Open on my screen" only react to a real mouse, never to click messages
//! from another program (win32::real_click).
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
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Instant;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateFontW, CreatePen, CreateSolidBrush, DEFAULT_CHARSET, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_SINGLELINE,
    DT_VCENTER, DeleteDC, DeleteObject, DrawTextW, DRAW_TEXT_FORMAT, Ellipse, EndPaint, FillRect, GetDC,
    GetStockObject, HALFTONE, HBRUSH, HDC, HFONT, HPEN, InvalidateRect, NULL_BRUSH, OUT_DEFAULT_PRECIS,
    PAINTSTRUCT, PS_SOLID, ReleaseDC, SRCCOPY, SelectObject, SetBkMode, SetBrushOrgEx, SetStretchBltMode,
    SetTextColor, StretchBlt, StretchDIBits, TRANSPARENT, DIB_RGB_COLORS,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, IDC_ARROW, KillTimer,
    LoadCursorW, MA_NOACTIVATE, MSG, PostMessageW, PostQuitMessage, RegisterClassW, SetWindowTextW, SPI_GETWORKAREA,
    SW_SHOWNOACTIVATE, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetTimer, ShowWindow, SystemParametersInfoW,
    TranslateMessage, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_ERASEBKGND, WM_LBUTTONDOWN, WM_MOUSEACTIVATE,
    WM_PAINT, WM_SIZE, WM_TIMER, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::monitors::{Monitor, agent_monitor};
use crate::picture::{self, Frame};
use crate::programs::Programs;
use crate::safety::{Safety, Stop};
use crate::win32;

const BAR_HEIGHT: i32 = 40; // the strip at the bottom: status text + stop button
const BUTTON_WIDTH: i32 = 190;
const OPEN_WIDTH: i32 = 150; // "Open on my screen"
const SETTINGS_WIDTH: i32 = 84; // "Settings", at the left end: it never moves
const SAID_SECONDS: f64 = 5.0; // how long its answer stays; meanwhile it can't be pressed again
const CURSOR_SECONDS: f64 = 4.0; // how long the agent's cursor stays visible after an action
const ACTIVE_SECONDS: f64 = 10.0; // after an action: refresh fast for this long
const FAST_INTERVAL_MS: u32 = 200; // 5 pictures per second while the agent works
const SLOW_INTERVAL_MS: u32 = 1000; // otherwise: one picture per second
const SIZE: (i32, i32) = (700, 450);
const TIMER_ID: usize = 1;
const SIZE_MINIMIZED: usize = 1;
const PICTURE_READY: u32 = 0x8000; // WM_APP: the other thread has a new picture
// colours are 0x00BBGGRR
const BACKGROUND: u32 = 0x0020_2020;
const RED: u32 = 0x0030_30D0;
const GREY: u32 = 0x0050_5050;
const BLUE: u32 = 0x00A0_6020;
const WHITE: u32 = 0x00FF_FFFF;
const YELLOW: u32 = 0x0000_D7FF;
const LIGHT_GREY: u32 = 0x00DD_DDDD;

// --- the agent's last action (Python: Activity) ---------------------------------------

struct Latest {
    what: String,
    x: i32,
    y: i32,
    when: Instant,
    /// On the invisible desktop, not on a screen.
    hidden: bool,
}

/// Only the last action and where it happened (screen pixels). Nothing else is kept.
static LATEST: Mutex<Option<Latest>> = Mutex::new(None);
/// The open preview window (0 = none), so an action can wake it.
static WINDOW: AtomicIsize = AtomicIsize::new(0);

/// An action happened at (x, y): the preview draws the agent's cursor there
/// and refreshes fast for a while.
pub fn record(what: &str, x: i32, y: i32) {
    remember(Latest { what: what.into(), x, y, when: Instant::now(), hidden: false }, 0);
}

/// The same for a program on the invisible desktop: the preview shows it now.
pub fn record_hidden(program: u64, what: &str, x: i32, y: i32) {
    remember(Latest { what: what.into(), x, y, when: Instant::now(), hidden: true }, program);
}

/// The number of the program on the invisible desktop the agent works with now;
/// 0 = it works on the agent's screen.
static FOLLOWED: AtomicU64 = AtomicU64::new(0);

/// The agent started this program or looked at it: show it.
pub fn follow(program: u64) {
    FOLLOWED.store(program, Ordering::SeqCst);
}

fn remember(latest: Latest, program: u64) {
    *LATEST.lock().unwrap_or_else(|p| p.into_inner()) = Some(latest);
    follow(program);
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

/// (what, screen x, screen y, on the invisible desktop?) of the last action, if recent.
fn agent_point() -> Option<(String, i32, i32, bool)> {
    let latest = LATEST.lock().unwrap_or_else(|p| p.into_inner());
    let latest = latest.as_ref()?;
    (latest.when.elapsed().as_secs_f64() <= CURSOR_SECONDS).then(|| (latest.what.clone(), latest.x, latest.y, latest.hidden))
}

fn window() -> HWND {
    HWND(WINDOW.load(Ordering::SeqCst) as *mut std::ffi::c_void)
}

// --- showing and hiding (Python: PreviewControl) ----------------------------------------

struct Setup {
    config_path: PathBuf,
    safety: Arc<Safety>,
    programs: Arc<Programs>,
}

static SETUP: OnceLock<Setup> = OnceLock::new();
static SHOW_HIDE: Mutex<()> = Mutex::new(());

/// Called once by the server: what the preview needs to know.
pub fn set_up(config_path: PathBuf, safety: Arc<Safety>, programs: Arc<Programs>) {
    let _ = SETUP.set(Setup { config_path, safety, programs });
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
    let (config_path, safety, programs) = (setup.config_path.clone(), Arc::clone(&setup.safety), Arc::clone(&setup.programs));
    let started = std::thread::Builder::new().name("preview".into()).spawn(move || run(config_path, safety, programs, ready));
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
    programs: Arc<Programs>,
    /// The program on the invisible desktop that is shown now, if any.
    hidden: Option<HiddenView>,
    /// The other thread is taking a picture; it leaves it here.
    taking: bool,
    taken: Arc<Mutex<Option<HiddenView>>>,
    monitor: Option<Monitor>,
    timer_ms: Option<u32>,
    paused: bool,
    button: RECT,
    /// "Open on my screen" (empty while no program is shown), and what came of it.
    open_button: RECT,
    settings_button: RECT,
    said: Arc<Mutex<Option<(String, Instant)>>>,
    brushes: [(u32, HBRUSH); 4],
    pen: HPEN,
    font: HFONT,
}

thread_local! {
    /// The preview's own data; only its thread (where Windows calls
    /// `window_procedure`) ever touches it.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

/// A program on the invisible desktop, as the other thread saw it.
struct HiddenView {
    program: u64,
    name: String,
    /// None: all its windows are minimized.
    frame: Option<Frame>,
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

fn run(config_path: PathBuf, safety: Arc<Safety>, programs: Arc<Programs>, ready: mpsc::Sender<()>) {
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
                programs,
                hidden: None,
                taking: false,
                taken: Arc::default(),
                monitor,
                timer_ms: None,
                paused: false,
                button: RECT::default(),
                open_button: RECT::default(),
                settings_button: RECT::default(),
                said: Arc::default(),
                brushes: [BACKGROUND, RED, GREY, BLUE].map(|color| (color, CreateSolidBrush(COLORREF(color)))),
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
        look_at_hidden(hwnd); // don't wait for the timer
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
fn wanted_interval(hidden: bool) -> u32 {
    match seconds_since_last_action() {
        _ if hidden => FAST_INTERVAL_MS, // a game goes on between the agent's actions
        Some(seconds) if seconds < ACTIVE_SECONDS => FAST_INTERVAL_MS,
        _ => SLOW_INTERVAL_MS,
    }
}

/// (Re)start the refresh timer if its interval should change.
fn set_timer(hwnd: HWND) {
    STATE.with(|state| {
        if let Some(state) = state.borrow_mut().as_mut() {
            let wanted = wanted_interval(state.hidden.is_some());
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

/// Should a program on the invisible desktop be shown? Then have the other
/// thread take its picture; PICTURE_READY says when it's there. One at a time.
fn look_at_hidden(hwnd: HWND) {
    let followed = FOLLOWED.load(Ordering::SeqCst);
    let changed = with_state(|state| {
        let wanted = (followed != 0 || state.monitor.is_none()) && state.programs.any_running();
        if !wanted {
            return state.hidden.take().is_some();
        }
        if state.taking {
            return false;
        }
        let mut client = RECT::default();
        let _ = unsafe { GetClientRect(hwnd, &mut client) };
        let fit = (client.right.max(1), (client.bottom - BAR_HEIGHT).max(1));
        let (programs, taken, window_id) = (Arc::clone(&state.programs), Arc::clone(&state.taken), win32::id_of(hwnd));
        let thread = std::thread::Builder::new().name("preview picture".into()).stack_size(128 * 1024);
        state.taking = thread.spawn(move || {
            let view = programs.to_show(followed).map(|shown| {
                let frame = shown.desktop.run(|| {
                    let windows: Vec<HWND> = shown.windows.iter().map(|&id| win32::window_of(id)).collect();
                    picture::compose(&windows, fit, BACKGROUND)
                });
                HiddenView { program: shown.id, name: shown.name, frame: frame.ok().flatten() }
            });
            *taken.lock().unwrap_or_else(|p| p.into_inner()) = view;
            let _ = win32::post_message(win32::window_of(window_id), PICTURE_READY, 0, 0);
        }).is_ok();
        false
    });
    if changed == Some(true) {
        show_title(hwnd);
    }
}

/// The user pressed "Open on my screen". Another thread does it, so that the
/// preview never waits.
fn open_for_user(state: &State) {
    let Some(view) = &state.hidden else { return };
    if state.safety.is_stopped() || recently_said(state).is_some() {
        return;
    }
    let say = |said: &Mutex<Option<(String, Instant)>>, text: String| {
        *said.lock().unwrap_or_else(|p| p.into_inner()) = Some((text, Instant::now()));
    };
    say(&state.said, "Opening a copy for you...".into());
    let (programs, said, program) = (Arc::clone(&state.programs), Arc::clone(&state.said), view.program);
    let _ = std::thread::Builder::new().name("open for user".into()).spawn(move || {
        let text = match programs.open_for_user(program) {
            Ok(()) => "Opened: this copy is yours".into(),
            Err(error) => error,
        };
        say(&said, text);
    });
}

fn recently_said(state: &State) -> Option<String> {
    let said = state.said.lock().unwrap_or_else(|p| p.into_inner());
    said.as_ref().filter(|(_, when)| when.elapsed().as_secs_f64() < SAID_SECONDS).map(|(text, _)| text.clone())
}

fn show_title(hwnd: HWND) {
    let text = with_state(|state| match &state.hidden {
        Some(view) => format!("Mime - {} on the invisible desktop", view.name),
        None => title(&state.monitor),
    });
    let text = HSTRING::from(text.unwrap_or_default());
    let _ = unsafe { SetWindowTextW(hwnd, &text) }; // (outside with_state: Windows calls us back)
}

unsafe extern "system" fn window_procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_TIMER => {
            if with_state(|state| state.paused).unwrap_or(true) {
                return LRESULT(0); // minimized: a late wake-up does nothing
            }
            look_at_hidden(hwnd);
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) }; // "please repaint"
            set_timer(hwnd);
            LRESULT(0)
        }
        PICTURE_READY => {
            let other_program = with_state(|state| {
                let before = state.hidden.as_ref().map(|view| view.program);
                state.taking = false;
                state.hidden = state.taken.lock().unwrap_or_else(|p| p.into_inner()).take();
                before != state.hidden.as_ref().map(|view| view.program)
            });
            if other_program == Some(true) {
                show_title(hwnd);
                set_timer(hwnd);
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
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
            let on = |b: RECT| b.left <= x && x < b.right && b.top <= y && y < b.bottom;
            if win32::real_click() {
                with_state(|state| {
                    if on(state.open_button) {
                        open_for_user(state);
                    }
                });
                if with_state(|state| on(state.settings_button)) == Some(true) {
                    crate::settings_window::show();
                }
            }
            let pressed =
                with_state(|state| (on(state.button) && !state.safety.is_stopped()).then(|| Arc::clone(&state.safety))).flatten();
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
            _ if state.hidden.is_some() => {
                let view = state.hidden.as_ref().expect("just checked");
                match &view.frame {
                    Some(frame) => {
                        let (x, y) = ((picture.right - frame.width) / 2, (picture.bottom - frame.height) / 2);
                        StretchDIBits(buffer_dc, x, y, frame.width, frame.height, 0, 0, frame.width, frame.height,
                                      Some(frame.pixels.as_ptr().cast()), &picture::header_of(frame.width, frame.height),
                                      DIB_RGB_COLORS, SRCCOPY);
                        if let Some((what, sx, sy, true)) = agent_point() {
                            let place = |length: i32| (length as f64 * frame.scale) as i32;
                            draw_ring(state, buffer_dc, &what, x + place(sx - frame.x), y + place(sy - frame.y));
                        }
                    }
                    None => {
                        SetTextColor(buffer_dc, COLORREF(LIGHT_GREY));
                        draw_text(buffer_dc, "The program's window is minimized", picture, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
                    }
                }
            }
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
        draw_bar(state, buffer_dc, width, height, brush(RED), brush(GREY), brush(BLUE));
        let _ = BitBlt(window_dc, 0, 0, width, height, Some(buffer_dc), 0, 0, SRCCOPY);
        SelectObject(buffer_dc, old_font);
        SelectObject(buffer_dc, old_bitmap);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(buffer_dc);
        let _ = EndPaint(hwnd, &paint);
    });
}

fn draw_agent_cursor(state: &State, dc: HDC, m: &Monitor, scale: f64, offset_x: i32, offset_y: i32) {
    let Some((what, sx, sy, false)) = agent_point() else { return };
    if !(m.x <= sx && sx < m.x + m.width && m.y <= sy && sy < m.y + m.height) {
        return; // not on the agent screen
    }
    let x = offset_x + ((sx - m.x) as f64 * scale) as i32;
    let y = offset_y + ((sy - m.y) as f64 * scale) as i32;
    draw_ring(state, dc, &what, x, y);
}

/// Where the agent acted, and what it did.
fn draw_ring(state: &State, dc: HDC, what: &str, x: i32, y: i32) {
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
    draw_text(dc, what, label, DT_LEFT | DT_SINGLELINE | DT_END_ELLIPSIS);
}

fn draw_bar(state: &mut State, dc: HDC, width: i32, height: i32, red: HBRUSH, grey: HBRUSH, blue: HBRUSH) {
    let stopped = state.safety.is_stopped();
    let top = height - BAR_HEIGHT;
    let button = RECT { left: width - BUTTON_WIDTH - 6, top: top + 5, right: width - 6, bottom: height - 5 };
    state.button = button;
    unsafe {
        FillRect(dc, &button, if stopped { grey } else { red });
        SetTextColor(dc, COLORREF(WHITE));
    }
    let settings = RECT { left: 6, right: 6 + SETTINGS_WIDTH, ..button };
    state.settings_button = settings;
    unsafe { FillRect(dc, &settings, grey) };
    draw_text(dc, "Settings", settings, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    draw_text(dc, if stopped { "STOPPED" } else { "STOP  (Ctrl+Alt+F12)" }, button,
              DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    let said = recently_said(state);
    state.open_button = RECT::default();
    let mut status_right = button.left - 10;
    if state.hidden.is_some() && !stopped {
        let open = RECT { left: button.left - OPEN_WIDTH - 6, right: button.left - 6, ..button };
        state.open_button = open;
        status_right = open.left - 10;
        unsafe { FillRect(dc, &open, if said.is_some() { grey } else { blue }) };
        draw_text(dc, "Open on my screen", open, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
    }
    let status = if stopped {
        if state.safety.why_stopped() == Stop::ByUser {
            "STOPPED - Settings has the Resume button"
        } else {
            "STOPPED - restart Claude Code to go on"
        }.to_string()
    } else if let Some(text) = said {
        text
    } else {
        match agent_point() {
            Some((what, .., true)) => format!("Last action: {what}"), // (less room: two buttons)
            Some((what, ..)) => format!("Running - last action: {what}"),
            None => "Running - agent idle".into(),
        }
    };
    let text = RECT { left: settings.right + 10, top, right: status_right, bottom: height };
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
