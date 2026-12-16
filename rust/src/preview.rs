//! preview.rs - a small window that shows the AGENT's screen, live.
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
//!
//! look.rs says how all of it looks.

use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Instant;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::WindowsAndMessaging::{
    MA_NOACTIVATE, WINDOW_STYLE, WM_CLOSE, WM_DESTROY, WM_DISPLAYCHANGE, WM_DPICHANGED,
    WM_ERASEBKGND, WM_GETMINMAXINFO, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE,
    WM_NCLBUTTONDOWN, WM_PAINT, WM_SIZE, WM_TIMER, WS_EX_DLGMODALFRAME,
};
use windows::core::w;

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
use crate::window;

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

// --- the agent's last action ---------------------------------------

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
        let _ = win32::post_message(hwnd, WM_TIMER, TIMER_ID, 0);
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

// --- showing and hiding ----------------------------------------

struct Setup {
    safety: Arc<Safety>,
    programs: Arc<Programs>,
}

static SETUP: OnceLock<Setup> = OnceLock::new();
static SHOW_HIDE: Mutex<()> = Mutex::new(());

/// Called once by the server: what the preview needs to know.
pub fn set_up(safety: Arc<Safety>, programs: Arc<Programs>) {
    let _ = SETUP.set(Setup { safety, programs });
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
    let (safety, programs) = (Arc::clone(&setup.safety), Arc::clone(&setup.programs));
    let started = std::thread::Builder::new()
        .name("preview".into())
        .spawn(move || run(safety, programs, ready));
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
    fn new(safety: Arc<Safety>, programs: Arc<Programs>, monitor: Option<Monitor>) -> State {
        State {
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
        }
    }

    /// Round corners of a picture.
    fn corner(&self) -> f32 {
        6.0 * self.dpi as f32 / 96.0
    }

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

fn title(monitor: &Option<Monitor>) -> String {
    match monitor {
        Some(monitor) => format!(
            "Mime - agent screen ({})",
            monitor.device.trim_start_matches(['\\', '.'])
        ),
        None => "Mime".into(), // (the virtual screen is optional)
    }
}

/// The window's thread, from opening to closing.
fn run(safety: Arc<Safety>, programs: Arc<Programs>, ready: mpsc::Sender<()>) {
    let monitor = agent_monitor(&safety.settings().agent_monitor);
    let title = title(&monitor);
    let work = place_for_windows();
    let first = RECT {
        left: work.right - 700,
        top: work.bottom - 450,
        ..work
    };
    STATE.with(|state| *state.borrow_mut() = Some(State::new(safety, programs, monitor)));
    let style = (WINDOW_STYLE(0), WS_EX_DLGMODALFRAME); // (no icon in the title bar)
    let class = w!("MimePreview");
    let Some(hwnd) = window::make(class, window_procedure, &title, first, style) else {
        return; // (`ready` goes, so `show` doesn't wait any longer)
    };
    WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
    look::dress(hwnd, false);
    let dpi = look::dpi_of(hwnd);
    with_state(|state| (state.dpi, state.fonts) = (dpi, Fonts::new(dpi)));
    if let Some(place) = with_state(|state| in_the_corner(hwnd, state, work)) {
        window::place(hwnd, place);
    }
    window::show(hwnd);
    look_at_hidden(hwnd); // don't wait for the timer
    set_timer(hwnd);
    let _ = ready.send(());
    window::run_messages();
    STATE.with(|state| state.borrow_mut().take());
}

/// The bottom-right corner of the main screen's free area. The right size for this
/// screen's scaling, so that the agent's whole screen fits exactly.
fn in_the_corner(hwnd: HWND, state: &State, work: RECT) -> RECT {
    let (left, top, right, bottom) = win32::window_rect(hwnd);
    let (inner_width, inner_height) = window::client_size(hwnd);
    let frame = (right - left - inner_width, bottom - top - inner_height);
    let shape = state.monitor.as_ref().map_or(9.0 / 16.0, |monitor| {
        f64::from(monitor.height) / f64::from(monitor.width.max(1))
    });
    let picture = f64::from(state.scaled(PICTURE_WIDTH)) * shape.clamp(0.3, 0.8);
    let width = state.scaled(PICTURE_WIDTH + 2 * EDGE) + frame.0;
    let height = picture.round() as i32 + state.scaled(2 * EDGE + BAR_HEIGHT) + frame.1;
    let (width, height) = (
        width.min(work.right - work.left),
        height.min(work.bottom - work.top),
    );
    let away = state.scaled(16);
    let left = (work.right - width - away).max(work.left);
    let top = (work.bottom - height - away).max(work.top);
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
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
                window::start_timer(hwnd, TIMER_ID, wanted);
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
        let (width, height) = window::client_size(hwnd);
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

/// Draw the strip again, but not the picture above it.
fn repaint_bar(hwnd: HWND) {
    let (width, height) = window::client_size(hwnd);
    if let Some(bar) = with_state(|state| RECT {
        left: 0,
        top: height - state.scaled(BAR_HEIGHT),
        right: width,
        bottom: height,
    }) {
        window::repaint(hwnd, Some(bar));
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

fn show_title(hwnd: HWND) {
    let text = with_state(|state| match &state.hidden {
        Some(view) => format!("Mime - {} on the invisible desktop", view.name),
        None => title(&state.monitor),
    });
    // (outside with_state: Windows calls the window back)
    window::set_title(hwnd, &text.unwrap_or_default());
}

/// What Windows tells the window. The answer is 0 for "done", unless it says otherwise.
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
        }
        WM_TIMER => refresh(hwnd),
        PICTURE_READY => picture_arrived(hwnd),
        WM_PAINT => paint(hwnd),
        WM_ERASEBKGND => return LRESULT(1), // we paint everything: no flicker
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize), // a click must not take the focus
        WM_NCLBUTTONDOWN => return window::frame_pressed(hwnd, wparam, lparam), // nor moving and sizing
        WM_LBUTTONDOWN => pressed(hwnd, window::mouse_place(lparam)),
        WM_LBUTTONUP => {
            with_state(|state| state.pointer.press(None));
            repaint_bar(hwnd);
        }
        WM_MOUSEMOVE => mouse_moved(hwnd, Some(window::mouse_place(lparam))),
        WM_MOUSELEAVE => mouse_moved(hwnd, None),
        WM_GETMINMAXINFO => {
            let smallest = |state: &mut State| (state.scaled(SMALLEST.0), state.scaled(SMALLEST.1));
            if let Some(size) = with_state(smallest) {
                // SAFETY: `lparam` is from this message.
                unsafe { window::limit_size(lparam, size) };
            }
        }
        WM_DPICHANGED => {
            // SAFETY: `wparam` and `lparam` are from this message.
            let dpi = unsafe { window::scaling_changed(hwnd, wparam, lparam) };
            with_state(|state| (state.dpi, state.fonts) = (dpi, Fonts::new(dpi)));
        }
        WM_SIZE => resized(hwnd, wparam.0 == SIZE_MINIMIZED),
        WM_DISPLAYCHANGE => {
            with_state(|state| {
                state.monitor = agent_monitor(&state.safety.settings().agent_monitor);
            });
        }
        WM_DESTROY => {
            window::stop_timer(hwnd, TIMER_ID);
            WINDOW.store(0, Ordering::SeqCst);
            window::quit();
        }
        _ => return window::by_default(hwnd, message, wparam, lparam),
    }
    LRESULT(0)
}

/// The timer: time for a new picture.
fn refresh(hwnd: HWND) {
    if with_state(|state| state.paused).unwrap_or(true) {
        return; // minimized: a late wake-up does nothing
    }
    look_at_hidden(hwnd);
    window::repaint(hwnd, None);
    set_timer(hwnd);
}

/// The other thread has a new picture of the hidden program.
fn picture_arrived(hwnd: HWND) {
    let other_program = with_state(|state| {
        state.taking = false;
        let new = state.taken.lock().unwrap_or_else(|p| p.into_inner()).take();
        let before = std::mem::replace(&mut state.hidden, new);
        let number = |view: &Option<HiddenView>| view.as_ref().map(|view| view.program);
        if number(&before) != number(&state.hidden) {
            return true;
        }
        // a program that is busy or stuck: its last picture stays
        if let (Some(now), Some(before)) = (&mut state.hidden, before)
            && now.stuck
            && now.frame.is_none()
        {
            now.frame = before.frame;
        }
        false
    });
    if other_program == Some(true) {
        show_title(hwnd);
        set_timer(hwnd);
    }
    window::repaint(hwnd, None);
}

/// The left mouse button went down here.
fn pressed(hwnd: HWND, (x, y): (i32, i32)) {
    let on = with_state(|state| {
        let on = state.button_at(x, y);
        state.pointer.press(on);
        on
    });
    match on.flatten() {
        Some(Button::Open) if win32::real_click() => {
            with_state(|state| open_for_user(state));
        }
        Some(Button::Settings) if win32::real_click() => crate::settings_window::show(),
        // (stopping is never wrong, so it takes any click)
        Some(Button::Stop) => {
            let safety = with_state(|state| Arc::clone(&state.safety));
            if let Some(safety) = safety.filter(|safety| !safety.is_stopped()) {
                safety.stop("with the preview's STOP button");
            }
        }
        _ => {}
    }
    repaint_bar(hwnd);
}

/// While it is minimized there is nothing to show, so it does no work at all.
fn resized(hwnd: HWND, minimized: bool) {
    let was_paused = with_state(|state| std::mem::replace(&mut state.paused, minimized));
    let was_paused = was_paused.unwrap_or(false);
    if minimized {
        if !was_paused {
            window::stop_timer(hwnd, TIMER_ID);
            with_state(|state| state.timer_ms = None);
        }
        return;
    }
    if was_paused {
        set_timer(hwnd);
    }
    window::repaint(hwnd, None); // everything has a new place
}

fn paint(hwnd: HWND) {
    let (width, height) = window::client_size(hwnd);
    let whole = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    with_state(|state| {
        let bar = RECT {
            top: height - state.scaled(BAR_HEIGHT),
            ..whole
        };
        // Only what Windows asks for: while a button lights up, that is the strip alone.
        let part = |asked: RECT| if asked.top >= bar.top { bar } else { whole };
        window::paint(hwnd, part, |canvas, area| {
            canvas.fill(area, PAGE);
            if area.top < bar.top {
                draw_picture(state, canvas, state.picture_room(width, height));
            }
            draw_bar(state, canvas, bar);
        });
    });
}

/// A place of this size in the middle of `room`.
fn middle_of(room: RECT, (width, height): (i32, i32)) -> RECT {
    let left = room.left + (room.right - room.left - width) / 2;
    let top = room.top + (room.bottom - room.top - height) / 2;
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

/// The agent's screen or its hidden program, in the middle of `room`.
fn draw_picture(state: &State, canvas: &mut Canvas, room: RECT) {
    match (&state.hidden, &state.monitor) {
        (Some(view), _) => match &view.frame {
            Some(frame) => draw_hidden(state, canvas, room, frame),
            None if view.stuck => {
                draw_words(
                    state,
                    canvas,
                    room,
                    "The program doesn't react right now",
                    "",
                );
            }
            None => draw_words(state, canvas, room, "The program's window is minimized", ""),
        },
        (None, Some(monitor)) => draw_screen(state, canvas, room, monitor),
        // no virtual screen: only hidden programs are shown here
        (None, None) => {
            let hint = "Programs Claude runs hidden appear here";
            draw_words(state, canvas, room, "Nothing to show yet", hint);
        }
    }
}

/// No picture, but words: one or two lines.
fn draw_words(state: &State, canvas: &mut Canvas, room: RECT, text: &str, hint: &str) {
    let thin = look::thin(state.dpi) as f32;
    canvas.panel(room, state.corner(), SUNKEN, LINE, thin);
    if hint.is_empty() {
        canvas.text(text, room, state.fonts.normal, SOFT, Fit::Center);
        return;
    }
    let (middle, line) = ((room.top + room.bottom) / 2, state.scaled(22));
    let above = RECT {
        top: middle - line,
        bottom: middle,
        ..room
    };
    let below = RECT {
        top: middle,
        bottom: middle + line,
        ..room
    };
    canvas.text(text, above, state.fonts.normal, TEXT, Fit::Center);
    canvas.text(hint, below, state.fonts.small, SOFT, Fit::Center);
}

fn draw_hidden(state: &State, canvas: &mut Canvas, room: RECT, frame: &Frame) {
    let place = middle_of(room, (frame.width, frame.height));
    canvas.picture(place, &frame.pixels, frame.width, frame.height);
    canvas.frame(
        place,
        state.corner(),
        PAGE,
        LINE,
        look::thin(state.dpi) as f32,
    );
    if let Some(point) = agent_point().filter(|point| point.hidden) {
        let at = |length: i32| (f64::from(length) * frame.scale) as i32;
        let x = place.left + at(point.x - frame.x);
        let y = place.top + at(point.y - frame.y);
        draw_ring(state, canvas, &point, x, y, room);
    }
}

fn draw_screen(state: &State, canvas: &mut Canvas, room: RECT, screen: &Monitor) {
    let (width, height) = (f64::from(screen.width), f64::from(screen.height));
    let fit =
        (f64::from(room.right - room.left) / width).min(f64::from(room.bottom - room.top) / height);
    let size = ((width * fit).round() as i32, (height * fit).round() as i32);
    let place = middle_of(room, size);
    let source = RECT {
        left: screen.x,
        top: screen.y,
        right: screen.x + screen.width,
        bottom: screen.y + screen.height,
    };
    canvas.copy_of_screen(place, source);
    canvas.frame(
        place,
        state.corner(),
        PAGE,
        LINE,
        look::thin(state.dpi) as f32,
    );
    let is_there = |point: &Point| {
        !point.hidden
            && (source.left..source.right).contains(&point.x)
            && (source.top..source.bottom).contains(&point.y)
    };
    if let Some(point) = agent_point().filter(is_there) {
        let at = |length: i32| (f64::from(length) * fit) as i32;
        let x = place.left + at(point.x - screen.x);
        let y = place.top + at(point.y - screen.y);
        draw_ring(state, canvas, &point, x, y, room);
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
    let line = RECT {
        bottom: bar.top + look::thin(state.dpi),
        ..bar
    };
    canvas.fill(line, LINE);
    let why = state.safety.why_stopped();
    let said = recently_said(state);
    state.buttons = place_buttons(state, bar, why);
    for (button, place) in &state.buttons {
        draw_button(state, canvas, *button, *place, why, said.is_some());
    }
    let left_end = state.buttons.iter().map(|(_, place)| place.left).min();
    let room = RECT {
        left: bar.left + state.scaled(EDGE + 2),
        right: left_end.unwrap_or(bar.right) - state.scaled(GAP),
        ..bar
    };
    if room.right - room.left >= state.scaled(24) {
        draw_status(state, canvas, room, why, said); // (else the buttons are more important)
    }
}

fn stop_text() -> String {
    format!("Stop  {}", shortcuts::of(For::Stop))
}

/// From the right: Stop, Settings, and only with a hidden program "Open on my screen".
fn place_buttons(state: &State, bar: RECT, why: Stop) -> Vec<(Button, RECT)> {
    // (longer keys need more room)
    let needed = look::button_width(&stop_text(), &state.fonts, state.dpi);
    let stop_width = state.scaled(STOP_WIDTH).max(needed);
    let mut widths = vec![
        (Button::Stop, stop_width),
        (Button::Settings, state.scaled(SETTINGS_WIDTH)),
    ];
    if state.hidden.is_some() && why == Stop::No {
        widths.push((Button::Open, state.scaled(OPEN_WIDTH)));
    }
    let height = state.scaled(BUTTON_HEIGHT);
    let top = bar.top + (bar.bottom - bar.top - height + 1) / 2;
    let mut right = bar.right - state.scaled(EDGE);
    let place = |(button, width)| {
        let place = RECT {
            left: right - width,
            top,
            right,
            bottom: top + height,
        };
        right = place.left - state.scaled(GAP);
        (button, place)
    };
    widths.into_iter().map(place).collect()
}

/// `busy`: "Open on my screen" was just pressed.
fn draw_button(
    state: &State,
    canvas: &mut Canvas,
    button: Button,
    place: RECT,
    why: Stop,
    busy: bool,
) {
    let stop = stop_text();
    let (text, kind) = match button {
        Button::Stop if why != Stop::No => ("Stopped", look::Kind::Off),
        Button::Stop => (stop.as_str(), look::Kind::Stop),
        // (there the user finds Resume)
        Button::Settings if [Stop::ByUser, Stop::NoStopKey].contains(&why) => {
            ("Settings", look::Kind::Primary)
        }
        Button::Settings => ("Settings", look::Kind::Quiet),
        Button::Open if busy => ("Open on my screen", look::Kind::Off),
        Button::Open => ("Open on my screen", look::Kind::Normal),
    };
    let (hover, pressed) = state.pointer.on(&button);
    look::button(
        canvas,
        text,
        place,
        kind,
        hover,
        pressed,
        PAGE,
        &state.fonts,
        state.dpi,
    );
}

/// The words in the strip: (strong, the rest). `said`: the answer to a button.
fn status(state: &State, why: Stop, said: Option<String>) -> (&'static str, String) {
    let taken = |what| {
        let keys = shortcuts::of(what);
        format!("{keys} is taken: choose another in Settings")
    };
    match why {
        Stop::ByUser => return ("Stopped", "Resume is in Settings".into()),
        Stop::ByGuard => return ("Stopped", "Restart Claude Code to go on".into()),
        Stop::NoStopKey => return ("Stopped", taken(For::Stop)),
        Stop::No => {}
    }
    if let Some(text) = said {
        return ("", text);
    }
    let detail = if let Some(point) = agent_point() {
        format!("Last action: {}", point.what)
    } else if !hotkeys::works(For::Preview) {
        taken(For::Preview)
    } else if let Some(version) = updates::newer(&state.safety) {
        format!("Version {version} is out: see Settings")
    } else {
        "Agent idle".into()
    };
    ("Running", detail)
}

fn draw_status(state: &State, canvas: &mut Canvas, room: RECT, why: Stop, said: Option<String>) {
    let working = seconds_since_last_action().is_some_and(|seconds| seconds < ACTIVE_SECONDS);
    let dot = match why {
        Stop::No if working => TEXT,
        Stop::No => FAINT,
        _ => RED,
    };
    let scale = state.dpi as f32 / 96.0;
    let (x, y) = (room.left + state.scaled(3), (room.top + room.bottom) / 2);
    canvas.ring(x, y, 3.0 * scale, 4.0 * scale, dot, 1.0);
    let mut text = RECT {
        left: room.left + state.scaled(16),
        ..room
    };
    let (head, detail) = status(state, why, said);
    if !head.is_empty() {
        canvas.text(head, text, state.fonts.normal, TEXT, Fit::Left);
        let width = look::size_of_text(head, state.fonts.normal, Fit::Center, 0).0;
        text.left += width + state.scaled(10);
    }
    canvas.text(&detail, text, state.fonts.normal, SOFT, Fit::Left);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn titles() {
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
