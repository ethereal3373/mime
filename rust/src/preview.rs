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
//!   - a strip with Running/Stopped and a Stop button (same as Ctrl+Alt+F12).
//! look.rs says how all of it looks.

use std::cell::RefCell;
use std::path::PathBuf;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, DIB_RGB_COLORS, EndPaint, GetDC, HALFTONE, HDC, InvalidateRect, PAINTSTRUCT,
    ReleaseDC, SRCCOPY, SetBrushOrgEx, SetStretchBltMode, StretchBlt, StretchDIBits,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, IDC_ARROW,
    KillTimer, LoadCursorW, MA_NOACTIVATE, MSG, PostMessageW, PostQuitMessage, RegisterClassW,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOZORDER, SetTimer, SetWindowPos, SetWindowTextW,
    ShowWindow, TranslateMessage, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_ERASEBKGND, WM_GETMINMAXINFO, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_NCLBUTTONDOWN, WM_PAINT, WM_SIZE, WM_TIMER, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_DLGMODALFRAME,
    WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::hotkeys;
use crate::look::{
    self, Canvas, FAINT, Fit, Fonts, LINE, PAGE, Pointer, RED, SOFT, SUNKEN, TEXT, YELLOW,
};
use crate::monitors::{Monitor, agent_monitor, place_for_windows};
use crate::picture::{self, Frame};
use crate::programs::Programs;
use crate::safety::{Safety, Stop};
use crate::shortcuts::{self, For};
use crate::updates;
use crate::win32;

// Sizes in pixels on a screen without scaling; `scaled` adapts them.
const BAR_HEIGHT: i32 = 40; // the strip at the bottom: what goes on + the buttons
const BUTTON_HEIGHT: i32 = 26;
const STOP_WIDTH: i32 = 128; // the buttons stand at the right end: Stop, Settings, Open
const SETTINGS_WIDTH: i32 = 76;
const OPEN_WIDTH: i32 = 136; // "Open on my screen"
const EDGE: i32 = 12; // around the picture
const GAP: i32 = 6; // between two buttons
const PICTURE_WIDTH: i32 = 672; // at the start; as high as the agent's screen then needs
const SMALLEST: (i32, i32) = (400, 240);
const SAID_SECONDS: f64 = 5.0; // how long its answer stays; meanwhile it can't be pressed again
const CURSOR_SECONDS: f64 = 4.0; // how long the agent's cursor stays visible after an action
const FADE_SECONDS: f64 = 0.8; // the last part of that
const ACTIVE_SECONDS: f64 = 10.0; // after an action: refresh fast for this long
const FAST_INTERVAL_MS: u32 = 200; // 5 pictures per second while the agent works
const SLOW_INTERVAL_MS: u32 = 1000; // otherwise: one picture per second
const TIMER_ID: usize = 1;
const SIZE_MINIMIZED: usize = 1;
const PICTURE_READY: u32 = 0x8000; // WM_APP: the other thread has a new picture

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
    remember(
        Latest {
            what: what.into(),
            x,
            y,
            when: Instant::now(),
            hidden: false,
        },
        0,
    );
}

/// The same for a program on the invisible desktop: the preview shows it now.
pub fn record_hidden(program: u64, what: &str, x: i32, y: i32) {
    remember(
        Latest {
            what: what.into(),
            x,
            y,
            when: Instant::now(),
            hidden: true,
        },
        program,
    );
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
    LATEST
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_ref()
        .map(|latest| latest.when.elapsed().as_secs_f64())
}

/// The last action, as it is drawn.
struct Point {
    what: String,
    x: i32,
    y: i32,
    /// On the invisible desktop, not on a screen.
    hidden: bool,
    /// How long ago.
    seconds: f64,
}

/// The last action, if it was recent.
fn agent_point() -> Option<Point> {
    let latest = LATEST.lock().unwrap_or_else(|p| p.into_inner());
    let Latest {
        what,
        x,
        y,
        when,
        hidden,
    } = latest.as_ref()?;
    let seconds = when.elapsed().as_secs_f64();
    (seconds <= CURSOR_SECONDS).then(|| Point {
        what: what.clone(),
        x: *x,
        y: *y,
        hidden: *hidden,
        seconds,
    })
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
    let _ = SETUP.set(Setup {
        config_path,
        safety,
        programs,
    });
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
    let (config_path, safety, programs) = (
        setup.config_path.clone(),
        Arc::clone(&setup.safety),
        Arc::clone(&setup.programs),
    );
    let started = std::thread::Builder::new()
        .name("preview".into())
        .spawn(move || run(config_path, safety, programs, ready));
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

/// The preview's shortcut (normally Ctrl+Alt+F10).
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
    /// The buttons as last drawn. "Open on my screen" is there only with a hidden program.
    buttons: Vec<(Button, RECT)>,
    /// What came of "Open on my screen".
    said: Arc<Mutex<Option<(String, Instant)>>>,
    pointer: Pointer<Button>,
    dpi: i32,
    fonts: Fonts,
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Button {
    Stop,
    Settings,
    Open,
}

impl State {
    fn scaled(&self, length: i32) -> i32 {
        length * self.dpi / 96
    }

    /// The room for the picture, in a window of this size.
    fn picture_room(&self, width: i32, height: i32) -> RECT {
        let edge = self.scaled(EDGE);
        let bottom = height - self.scaled(BAR_HEIGHT) - edge;
        RECT {
            left: edge,
            top: edge,
            right: (width - edge).max(edge + 1),
            bottom: bottom.max(edge + 1),
        }
    }

    fn button_at(&self, x: i32, y: i32) -> Option<Button> {
        self.buttons
            .iter()
            .find(|(_, b)| b.left <= x && x < b.right && b.top <= y && y < b.bottom)
            .map(|(button, _)| *button)
    }

    /// The next step of the transitions. True if one goes on.
    fn step(&mut self) -> bool {
        let seconds = self.pointer.seconds();
        let more = self.pointer.step(seconds);
        if !more {
            self.pointer.rest();
        }
        more
    }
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
    /// None: all its windows are minimized, or (then `stuck`) don't react.
    frame: Option<Frame>,
    stuck: bool,
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().collect()
}

fn title(monitor: &Option<Monitor>) -> String {
    match monitor {
        Some(monitor) => format!(
            "Mime - agent screen ({})",
            monitor.device.trim_start_matches(['\\', '.'])
        ),
        None => "Mime".into(), // (the virtual screen is optional)
    }
}

fn run(
    config_path: PathBuf,
    safety: Arc<Safety>,
    programs: Arc<Programs>,
    ready: mpsc::Sender<()>,
) {
    let monitor = agent_monitor(&config_path);
    let window_title: Vec<u16> = wide(&title(&monitor))
        .into_iter()
        .chain(std::iter::once(0))
        .collect();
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
                buttons: Vec::new(),
                said: Arc::default(),
                pointer: Pointer::new(),
                dpi: 96,
                fonts: Fonts::new(96),
            })
        });
        // bottom-right corner of the main screen's free area
        let work = place_for_windows();
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_APPWINDOW | WS_EX_DLGMODALFRAME, // (the last: no icon in the title bar)
            w!("MimePreview"),
            PCWSTR(window_title.as_ptr()),
            WS_OVERLAPPEDWINDOW,
            work.right - 700,
            work.bottom - 450,
            700,
            450,
            None,
            None,
            Some(instance.into()),
            None,
        ) else {
            let _ = ready.send(());
            return;
        };
        WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
        look::dress(hwnd, false);
        // The right size for this screen's scaling, so that the agent's whole screen fits exactly.
        let (left, top, right, bottom) = win32::window_rect(hwnd);
        let client = client_size(hwnd);
        let size = with_state(|state| {
            (state.dpi, state.fonts) = (look::dpi_of(hwnd), Fonts::new(look::dpi_of(hwnd)));
            let shape = state.monitor.as_ref().map_or(9.0 / 16.0, |m| {
                f64::from(m.height) / f64::from(m.width.max(1))
            });
            let picture =
                (f64::from(state.scaled(PICTURE_WIDTH)) * shape.clamp(0.3, 0.8)).round() as i32;
            (
                state.scaled(PICTURE_WIDTH + 2 * EDGE),
                picture + state.scaled(2 * EDGE + BAR_HEIGHT),
                state.scaled(16),
            )
        });
        if let Some((width, height, away)) = size {
            let width = (width + right - left - client.0).min(work.right - work.left);
            let height = (height + bottom - top - client.1).min(work.bottom - work.top);
            let _ = SetWindowPos(
                hwnd,
                None,
                (work.right - width - away).max(work.left),
                (work.bottom - height - away).max(work.top),
                width,
                height,
                SWP_NOACTIVATE | SWP_NOZORDER,
            );
        }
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
        let (width, height) = client_size(hwnd);
        let room = state.picture_room(width, height);
        let fit = (room.right - room.left, room.bottom - room.top);
        let (programs, taken, window_id) = (
            Arc::clone(&state.programs),
            Arc::clone(&state.taken),
            win32::id_of(hwnd),
        );
        let thread = std::thread::Builder::new()
            .name("preview picture".into())
            .stack_size(128 * 1024);
        state.taking = thread
            .spawn(move || {
                let view = programs.to_show(followed).map(|shown| {
                    let frame = shown.desktop.run(|| {
                        let windows: Vec<HWND> = shown
                            .windows
                            .iter()
                            .map(|&id| win32::window_of(id))
                            .collect();
                        let stuck = windows
                            .iter()
                            .any(|&hwnd| !win32::is_minimized(hwnd) && !win32::reacts(hwnd));
                        (picture::compose(&windows, fit, PAGE), stuck)
                    });
                    let (frame, stuck) = frame.unwrap_or((None, false));
                    HiddenView {
                        program: shown.id,
                        name: shown.name,
                        frame,
                        stuck,
                    }
                });
                *taken.lock().unwrap_or_else(|p| p.into_inner()) = view;
                let _ = win32::post_message(win32::window_of(window_id), PICTURE_READY, 0, 0);
            })
            .is_ok();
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
    let (programs, said, program) = (
        Arc::clone(&state.programs),
        Arc::clone(&state.said),
        view.program,
    );
    let _ = std::thread::Builder::new()
        .name("open for user".into())
        .spawn(move || {
            let text = match programs.open_for_user(program) {
                Ok(()) => "Opened: this copy is yours".into(),
                Err(error) => error,
            };
            say(&said, text);
        });
}

fn recently_said(state: &State) -> Option<String> {
    let said = state.said.lock().unwrap_or_else(|p| p.into_inner());
    said.as_ref()
        .filter(|(_, when)| when.elapsed().as_secs_f64() < SAID_SECONDS)
        .map(|(text, _)| text.clone())
}

fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut client) };
    (client.right, client.bottom)
}

/// Draw the strip again, but not the picture above it.
fn repaint_bar(hwnd: HWND) {
    let (width, height) = client_size(hwnd);
    if let Some(bar) = with_state(|state| RECT {
        left: 0,
        top: height - state.scaled(BAR_HEIGHT),
        right: width,
        bottom: height,
    }) {
        let _ = unsafe { InvalidateRect(Some(hwnd), Some(&bar), false) };
    }
}

/// The mouse is on this button now.
fn mouse_moved(hwnd: HWND, place: Option<(i32, i32)>) {
    let changed = with_state(|state| match place {
        Some((x, y)) => {
            let on = state.button_at(x, y);
            state.pointer.moved(hwnd, on)
        }
        None => state.pointer.left(),
    });
    if changed == Some(true) {
        look::start_transition(hwnd);
    }
}

fn place_of(lparam: LPARAM) -> (i32, i32) {
    (
        (lparam.0 & 0xFFFF) as i16 as i32,
        ((lparam.0 >> 16) & 0xFFFF) as i16 as i32,
    )
}

fn show_title(hwnd: HWND) {
    let text = with_state(|state| match &state.hidden {
        Some(view) => format!("Mime - {} on the invisible desktop", view.name),
        None => title(&state.monitor),
    });
    let text = HSTRING::from(text.unwrap_or_default());
    let _ = unsafe { SetWindowTextW(hwnd, &text) }; // (outside with_state: Windows calls us back)
}

unsafe extern "system" fn window_procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_TIMER if wparam.0 == look::TRANSITION_TIMER => {
            if with_state(State::step) != Some(true) {
                look::rest(hwnd);
            }
            repaint_bar(hwnd);
            LRESULT(0)
        }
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
                state.taking = false;
                let new = state.taken.lock().unwrap_or_else(|p| p.into_inner()).take();
                let before = std::mem::replace(&mut state.hidden, new);
                let other = before.as_ref().map(|view| view.program)
                    != state.hidden.as_ref().map(|view| view.program);
                // a program that is busy or stuck: its last picture stays
                if let (Some(now), Some(before), false) = (&mut state.hidden, before, other) {
                    if now.stuck && now.frame.is_none() {
                        now.frame = before.frame;
                    }
                }
                other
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
        WM_NCLBUTTONDOWN => look::frame_pressed(hwnd, wparam, lparam), // nor moving and sizing
        WM_LBUTTONDOWN => {
            let (x, y) = place_of(lparam);
            let on = with_state(|state| {
                let on = state.button_at(x, y);
                state.pointer.press(on);
                on
            })
            .flatten();
            match on {
                Some(Button::Open) if win32::real_click() => {
                    with_state(|state| open_for_user(state));
                }
                Some(Button::Settings) if win32::real_click() => crate::settings_window::show(),
                Some(Button::Stop) => {
                    let safety = with_state(|state| {
                        (!state.safety.is_stopped()).then(|| Arc::clone(&state.safety))
                    })
                    .flatten();
                    if let Some(safety) = safety {
                        safety.stop("with the preview's STOP button");
                    }
                }
                _ => {}
            }
            repaint_bar(hwnd);
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            with_state(|state| state.pointer.press(None));
            repaint_bar(hwnd);
            LRESULT(0)
        }
        WM_MOUSEMOVE => {
            mouse_moved(hwnd, Some(place_of(lparam)));
            LRESULT(0)
        }
        WM_MOUSELEAVE => {
            mouse_moved(hwnd, None);
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            if let Some((width, height)) =
                with_state(|state| (state.scaled(SMALLEST.0), state.scaled(SMALLEST.1)))
            {
                unsafe { look::smallest(lparam, width, height) };
            }
            LRESULT(0)
        }
        WM_DPICHANGED => {
            // moved to a screen with another scaling: Windows suggests the new place
            with_state(|state| {
                state.dpi = ((wparam.0 & 0xFFFF) as i32).max(96);
                state.fonts = Fonts::new(state.dpi);
            });
            let place = unsafe { *(lparam.0 as *const RECT) };
            let _ = unsafe {
                SetWindowPos(
                    hwnd,
                    None,
                    place.left,
                    place.top,
                    place.right - place.left,
                    place.bottom - place.top,
                    SWP_NOACTIVATE | SWP_NOZORDER,
                )
            };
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
            if !minimized {
                if was_paused {
                    set_timer(hwnd);
                }
                let _ = unsafe { InvalidateRect(Some(hwnd), None, false) }; // everything has a new place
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
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn paint(hwnd: HWND) {
    let (width, height) = client_size(hwnd);
    with_state(|state| unsafe {
        let mut job = PAINTSTRUCT::default();
        let window_dc = BeginPaint(hwnd, &mut job);
        // Only what Windows asks for: while a button lights up, that is the strip alone.
        let bar = RECT {
            left: 0,
            top: height - state.scaled(BAR_HEIGHT),
            right: width,
            bottom: height,
        };
        let only_bar = job.rcPaint.top >= bar.top;
        let area = if only_bar {
            bar
        } else {
            RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            }
        };
        if let Some(mut canvas) = Canvas::new(window_dc, area) {
            canvas.fill(area, PAGE);
            if !only_bar {
                draw_picture(state, &mut canvas, state.picture_room(width, height));
            }
            draw_bar(state, &mut canvas, bar);
            canvas.copy_to(window_dc);
        }
        let _ = EndPaint(hwnd, &job);
    });
}

/// The agent's screen or its hidden program, in the middle of `room`.
fn draw_picture(state: &State, canvas: &mut Canvas, room: RECT) {
    let (room_width, room_height) = (room.right - room.left, room.bottom - room.top);
    let middle = |w: i32, h: i32| {
        let (left, top) = (
            room.left + (room_width - w) / 2,
            room.top + (room_height - h) / 2,
        );
        RECT {
            left,
            top,
            right: left + w,
            bottom: top + h,
        }
    };
    let scale = state.dpi as f32 / 96.0;
    let (radius, thick) = (6.0 * scale, look::thin(state.dpi) as f32);
    let nothing = |canvas: &mut Canvas, text: &str| {
        canvas.panel(room, radius, SUNKEN, LINE, thick);
        canvas.text(text, room, state.fonts.normal, SOFT, Fit::Center);
    };
    match (&state.hidden, &state.monitor) {
        (
            Some(HiddenView {
                frame: Some(frame), ..
            }),
            _,
        ) => {
            let place = middle(frame.width, frame.height);
            unsafe {
                StretchDIBits(
                    canvas.dc,
                    place.left,
                    place.top,
                    frame.width,
                    frame.height,
                    0,
                    0,
                    frame.width,
                    frame.height,
                    Some(frame.pixels.as_ptr().cast()),
                    &picture::header_of(frame.width, frame.height),
                    DIB_RGB_COLORS,
                    SRCCOPY,
                );
            }
            canvas.frame(place, radius, PAGE, LINE, thick);
            if let Some(point @ Point { hidden: true, .. }) = agent_point() {
                let at = |length: i32| (length as f64 * frame.scale) as i32;
                draw_ring(
                    state,
                    canvas,
                    &point,
                    place.left + at(point.x - frame.x),
                    place.top + at(point.y - frame.y),
                    room,
                );
            }
        }
        (Some(view), _) => nothing(
            canvas,
            if view.stuck {
                "The program doesn't react right now"
            } else {
                "The program's window is minimized"
            },
        ),
        (None, Some(m)) => {
            let fit =
                (room_width as f64 / m.width as f64).min(room_height as f64 / m.height as f64);
            let place = middle(
                (m.width as f64 * fit).round() as i32,
                (m.height as f64 * fit).round() as i32,
            );
            unsafe {
                let screen: HDC = GetDC(None); // the whole desktop, all monitors
                SetStretchBltMode(canvas.dc, HALFTONE); // smooth when shrinking
                let _ = SetBrushOrgEx(canvas.dc, 0, 0, None);
                let _ = StretchBlt(
                    canvas.dc,
                    place.left,
                    place.top,
                    place.right - place.left,
                    place.bottom - place.top,
                    Some(screen),
                    m.x,
                    m.y,
                    m.width,
                    m.height,
                    SRCCOPY,
                );
                ReleaseDC(None, screen);
            }
            canvas.frame(place, radius, PAGE, LINE, thick);
            if let Some(point @ Point { hidden: false, .. }) = agent_point() {
                if m.x <= point.x
                    && point.x < m.x + m.width
                    && m.y <= point.y
                    && point.y < m.y + m.height
                {
                    let at = |length: i32| (length as f64 * fit) as i32;
                    draw_ring(
                        state,
                        canvas,
                        &point,
                        place.left + at(point.x - m.x),
                        place.top + at(point.y - m.y),
                        room,
                    );
                }
            }
        }
        (None, None) => {
            // no virtual screen: only hidden programs are shown here
            canvas.panel(room, radius, SUNKEN, LINE, thick);
            let (middle, line) = ((room.top + room.bottom) / 2, (22.0 * scale) as i32);
            canvas.text(
                "Nothing to show yet",
                RECT {
                    top: middle - line,
                    bottom: middle,
                    ..room
                },
                state.fonts.normal,
                TEXT,
                Fit::Center,
            );
            let hint = "Programs Claude runs hidden appear here";
            canvas.text(
                hint,
                RECT {
                    top: middle,
                    bottom: middle + line,
                    ..room
                },
                state.fonts.small,
                SOFT,
                Fit::Center,
            );
        }
    }
}

/// Where the agent acted, and what it did. It fades at the end of its time.
fn draw_ring(state: &State, canvas: &mut Canvas, point: &Point, x: i32, y: i32, room: RECT) {
    let scale = state.dpi as f32 / 96.0;
    let visible = ((CURSOR_SECONDS - point.seconds) / FADE_SECONDS).clamp(0.0, 1.0) as f32;
    canvas.ring(x, y, 12.5 * scale, 1.5 * scale, 0x000000, 0.35 * visible); // so it shows on yellow too
    canvas.ring(x, y, 11.5 * scale, 3.0 * scale, YELLOW, visible); // a yellow ring...
    canvas.ring(x, y, 2.5 * scale, 3.0 * scale, YELLOW, visible); // ...with a dot in the middle
    if visible < 1.0 {
        return; // (its label goes first)
    }
    // What it did, on a small label: readable on any picture, and inside the window.
    let s = |length: i32| state.scaled(length);
    let width = (look::size_of_text(&point.what, state.fonts.small, Fit::Center, 0).0 + s(16))
        .min(s(220))
        .min(room.right - room.left);
    let left = if x + s(18) + width <= room.right {
        x + s(18)
    } else {
        (x - s(18) - width).max(room.left)
    };
    let top = (y - s(11)).clamp(room.top, (room.bottom - s(22)).max(room.top));
    let label = RECT {
        left,
        top,
        right: left + width,
        bottom: top + s(22),
    };
    canvas.panel(
        label,
        4.0 * scale,
        0x1E1E1E,
        0x3A3A3A,
        look::thin(state.dpi) as f32,
    );
    canvas.text(
        &point.what,
        RECT {
            left: left + s(8),
            right: label.right - s(6),
            ..label
        },
        state.fonts.small,
        TEXT,
        Fit::Left,
    );
}

/// The strip: a dot, what goes on, and the buttons.
fn draw_bar(state: &mut State, canvas: &mut Canvas, bar: RECT) {
    let why = state.safety.why_stopped();
    let stopped = why != Stop::No;
    let said = recently_said(state);
    let scale = state.dpi as f32 / 96.0;
    let s = |length: i32| length * state.dpi / 96;
    canvas.fill(
        RECT {
            bottom: bar.top + look::thin(state.dpi),
            ..bar
        },
        LINE,
    );

    // From the right: Stop, Settings, and only with a hidden program "Open on my screen".
    let top = bar.top + (bar.bottom - bar.top - s(BUTTON_HEIGHT) + 1) / 2;
    let mut right = bar.right - s(EDGE);
    let mut next = |width: i32| {
        let place = RECT {
            left: right - s(width),
            top,
            right,
            bottom: top + s(BUTTON_HEIGHT),
        };
        right = place.left - s(GAP);
        place
    };
    let stop = format!("Stop  {}", shortcuts::of(For::Stop));
    // (longer keys need more room)
    let stop_width =
        STOP_WIDTH.max(look::button_width(&stop, &state.fonts, state.dpi) * 96 / state.dpi);
    let mut buttons = vec![
        (Button::Stop, next(stop_width)),
        (Button::Settings, next(SETTINGS_WIDTH)),
    ];
    if state.hidden.is_some() && !stopped {
        buttons.push((Button::Open, next(OPEN_WIDTH)));
    }
    for (button, place) in &buttons {
        let (hover, pressed) = state.pointer.on(button);
        let (text, kind) = match button {
            Button::Stop if stopped => ("Stopped", look::Kind::Off),
            Button::Stop => (stop.as_str(), look::Kind::Stop),
            // (there the user finds Resume)
            Button::Settings => (
                "Settings",
                if [Stop::ByUser, Stop::NoStopKey].contains(&why) {
                    look::Kind::Primary
                } else {
                    look::Kind::Quiet
                },
            ),
            Button::Open => (
                "Open on my screen",
                if said.is_some() {
                    look::Kind::Off
                } else {
                    look::Kind::Normal
                },
            ),
        };
        look::button(
            canvas,
            text,
            *place,
            kind,
            hover,
            pressed,
            PAGE,
            &state.fonts,
            state.dpi,
        );
    }
    state.buttons = buttons;

    let point = agent_point();
    let working = seconds_since_last_action().is_some_and(|seconds| seconds < ACTIVE_SECONDS);
    let (head, detail) = match (why, said, point) {
        (Stop::ByUser, ..) => ("Stopped", "Resume is in Settings".to_string()),
        (Stop::NoStopKey, ..) => (
            "Stopped",
            format!(
                "{} is taken: choose another in Settings",
                shortcuts::of(For::Stop)
            ),
        ),
        (Stop::ByGuard, ..) => ("Stopped", "Restart Claude Code to go on".into()),
        (_, Some(text), _) => ("", text),
        (_, _, Some(point)) => ("Running", format!("Last action: {}", point.what)),
        _ if !hotkeys::works(For::Preview) => (
            "Running",
            format!(
                "{} is taken: choose another in Settings",
                shortcuts::of(For::Preview)
            ),
        ),
        _ => match updates::newer(&state.safety) {
            Some(version) => ("Running", format!("Version {version} is out: see Settings")),
            None => ("Running", "Agent idle".into()),
        },
    };
    let dot = if stopped {
        RED
    } else if working {
        TEXT
    } else {
        FAINT
    };
    let mut text = RECT {
        left: bar.left + s(EDGE + 2),
        right,
        ..bar
    };
    if right - text.left < s(24) {
        return; // a very small window: the buttons are more important
    }
    canvas.ring(
        text.left + s(3),
        (bar.top + bar.bottom) / 2,
        3.0 * scale,
        4.0 * scale,
        dot,
        1.0,
    );
    text.left += s(16);
    if !head.is_empty() {
        canvas.text(head, text, state.fonts.normal, TEXT, Fit::Left);
        text.left += look::size_of_text(head, state.fonts.normal, Fit::Center, 0).0 + s(10);
    }
    canvas.text(&detail, text, state.fonts.normal, SOFT, Fit::Left);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles_like_python() {
        assert_eq!(title(&None), "Mime");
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
