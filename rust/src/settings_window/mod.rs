//! settings_window - Mime's settings, for the USER.
//!
//! The preview's button "Settings" opens it. It shows what config.json allows, and
//! why an entry doesn't count. Every change counts at once (settings.rs).
//!
//!   pages.rs    what is on each page
//!   drawing.rs  how it looks
//!   this file   the window, and what a click does
//!
//! Only the user can press anything here:
//!   - a click counts only if Windows says it came from a real mouse
//!     (win32::real_click): click messages from other programs are ignored;
//!   - the agent can't use Mime's own windows (safety.rs), and there is no tool
//!     that opens this window or changes a setting.
//!
//! Like the preview, it opens without the keyboard focus and never takes it. It
//! always comes up in front of the user's windows and on the main screen, also
//! when it is open already (behind other windows, or moved to another screen).
//! While it is closed, the window and its thread are gone completely.

mod drawing;
mod pages;

use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock, mpsc};
use std::time::Duration;

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::UI::Controls::{SetScrollInfo, SetWindowTheme, WM_MOUSELEAVE};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    GetScrollInfo, MA_NOACTIVATE, SB_BOTTOM, SB_LINEDOWN, SB_LINEUP, SB_PAGEDOWN, SB_PAGEUP,
    SB_THUMBTRACK, SB_TOP, SB_VERT, SCROLLBAR_COMMAND, SCROLLINFO, SIF_ALL, SIF_PAGE, SIF_POS,
    SIF_RANGE, SW_SHOWNORMAL, WINDOW_EX_STYLE, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_GETMINMAXINFO, WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL,
    WM_NCLBUTTONDOWN, WM_PAINT, WM_SIZE, WM_TIMER, WM_VSCROLL, WS_VSCROLL,
};
use windows::core::{HSTRING, w};

use crate::history;
use crate::hotkeys;
use crate::look::{self, BUTTON_HEIGHT, Fit, Fonts, Glide, Pointer};
use crate::monitors::place_for_windows;
use crate::pick;
use crate::programs::Programs;
use crate::safety::Safety;
use crate::settings::{self, Change};
use crate::shortcuts::{self, For, Shortcut};
use crate::updates;
use crate::win32;
use crate::window;

use pages::{Action, Card, Page, Row};

// Sizes in pixels on a screen without scaling; `scaled` adapts them.
const WIDTH: i32 = 640;
const HEIGHT: (i32, i32) = (400, 940); // as high as the page needs, within these
const SMALLEST: (i32, i32) = (520, 320);
const WIDEST: i32 = 720; // a wider window gets more margin, not longer lines
const EDGE: i32 = 20; // beside the cards
const GAP: i32 = 10; // between two cards
const INSIDE: i32 = 16; // beside a card's text
const TITLE: i32 = 58; // "Settings"
const HEADER: i32 = 56; // a card's title and what it is about
const ENTRY: i32 = 48;
const HINT: i32 = 40;
const DONE: i32 = 32; // one line of the history
const FOOT: i32 = 40; // the strip at the bottom
const LOOK_AGAIN_MS: u32 = 1000; // Ctrl+Alt+F11 may change the list
const LOOK_AGAIN_TIMER: usize = 1;
/// Asks the window's own thread to come up again (`show`).
const COME_UP: u32 = 0x8001; // WM_APP + 1

// --- showing and hiding ----------------------------------------------------------------------

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static SETUP: OnceLock<(Arc<Safety>, Arc<Programs>)> = OnceLock::new();
static SHOW_HIDE: Mutex<()> = Mutex::new(());

/// Called once by the server.
pub fn set_up(safety: Arc<Safety>, programs: Arc<Programs>) {
    let _ = SETUP.set((safety, programs));
}

fn open_window() -> Option<HWND> {
    let hwnd = HWND(WINDOW.load(Ordering::SeqCst) as *mut std::ffi::c_void);
    (!hwnd.0.is_null() && win32::is_window(hwnd)).then_some(hwnd)
}

/// Open the window in its own thread, in front of the others, on the main screen.
/// If it is open, it comes up there again.
pub fn show() {
    let _lock = SHOW_HIDE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(hwnd) = open_window() {
        // (its own thread does it: that one knows how big the page is)
        let _ = win32::post_message(hwnd, COME_UP, 0, 0);
        return;
    }
    let Some((safety, programs)) = SETUP.get().cloned() else {
        return;
    };
    let (ready, opened) = mpsc::channel();
    let started = std::thread::Builder::new()
        .name("settings".into())
        .spawn(move || run(safety, programs, ready));
    if started.is_ok() {
        let _ = opened.recv_timeout(Duration::from_secs(5));
    }
}

pub fn hide() {
    let _lock = SHOW_HIDE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(hwnd) = open_window() {
        let _ = win32::post_message(hwnd, WM_CLOSE, 0, 0);
    }
}

// --- what the window knows ---------------------------------------------------------------------

/// A button exactly as it was last drawn: a click means what the user saw.
#[derive(Clone, PartialEq)]
struct Button {
    text: &'static str,
    area: RECT,
    action: Action,
}

struct State {
    safety: Arc<Safety>,
    programs: Arc<Programs>,
    cards: Vec<Card>,
    shown: Page,
    buttons: Vec<Button>,
    scroll: i32,
    /// What came of the last click, and whether it worked.
    said: Option<(String, bool)>,
    dpi: i32,
    fonts: Fonts,
    /// Where the mouse is, if it is in the window, and on which button.
    mouse: Option<(i32, i32)>,
    pointer: Pointer<Action>,
    /// The transitions: the chosen part of the choice, a new page, a new answer.
    choice: Glide,
    page: Glide,
    answer: Glide,
}

thread_local! {
    /// Only this window's thread ever touches it.
    static STATE: RefCell<Option<State>> = const { RefCell::new(None) };
}

fn with_state<T>(action: impl FnOnce(&mut State) -> T) -> Option<T> {
    STATE.with(|state| state.borrow_mut().as_mut().map(action))
}

impl State {
    fn new(safety: Arc<Safety>, programs: Arc<Programs>, dpi: i32) -> State {
        let cards = pages::settings(&safety);
        State {
            choice: Glide::at(chosen(&cards).unwrap_or(0.0)),
            cards,
            shown: Page::Settings,
            safety,
            programs,
            buttons: Vec::new(),
            scroll: 0,
            said: None,
            dpi,
            fonts: Fonts::new(dpi),
            mouse: None,
            pointer: Pointer::new(),
            page: Glide::at(1.0),
            answer: Glide::at(1.0),
        }
    }

    fn scaled(&self, length: i32) -> i32 {
        length * self.dpi / 96
    }

    /// (left, right) of the cards in a window this wide.
    fn column(&self, width: i32) -> (i32, i32) {
        let room = width - 2 * self.scaled(EDGE);
        let card = room.min(self.scaled(WIDEST)).max(1);
        let left = (width - card) / 2;
        (left, left + card)
    }

    fn row_height(&self, row: &Row, card_width: i32) -> i32 {
        match row {
            Row::Hint(_) => self.scaled(HINT),
            Row::Text(text, _) => {
                let width = card_width - 2 * self.scaled(INSIDE);
                let size = look::size_of_text(text, self.fonts.normal, Fit::Lines, width);
                size.1 + self.scaled(14)
            }
            Row::Entry { .. } => self.scaled(ENTRY),
            Row::Buttons(_) => self.scaled(BUTTON_HEIGHT + 22),
            Row::Done { .. } => self.scaled(DONE),
        }
    }

    fn header_height(&self, card: &Card) -> i32 {
        let is_short = card.about.is_empty();
        self.scaled(if is_short { HEADER - 10 } else { HEADER })
    }

    fn card_height(&self, card: &Card, card_width: i32) -> i32 {
        let rows = card.rows.iter().map(|row| self.row_height(row, card_width));
        // (a text at the end gets some room below)
        let ends_with_text = matches!(card.rows.last(), Some(Row::Text(..)));
        let below = if ends_with_text { self.scaled(6) } else { 0 };
        self.header_height(card) + rows.sum::<i32>() + below
    }

    fn turn_to(&mut self, shown: Page, cards: Vec<Card>) {
        (self.cards, self.shown, self.scroll, self.said) = (cards, shown, 0, None);
        self.page = Glide::at(0.0);
        self.page.to(1.0);
    }

    /// The settings again, with an answer at the bottom.
    fn say(&mut self, said: (String, bool)) {
        if self.shown != Page::Settings {
            (self.shown, self.scroll) = (Page::Settings, 0);
            self.page = Glide::at(0.0);
            self.page.to(1.0);
        }
        self.said = Some(said);
        self.answer = Glide::at(0.0);
        self.answer.to(1.0);
    }

    /// Read the settings (or the history) again. True if something changed.
    /// `width`: of the window.
    fn look_again(&mut self, width: i32) -> bool {
        let now = match self.shown {
            Page::Settings => pages::settings(&self.safety),
            Page::History => pages::history(),
            Page::Other => return false,
        };
        if now == self.cards {
            return false;
        }
        let before = drawing::height_needed(self, width);
        self.cards = now;
        // New entries come in at the top: what the user reads further down stays where it is.
        if self.shown == Page::History && self.scroll > 0 {
            self.scroll += drawing::height_needed(self, width) - before;
        }
        if let Some(place) = chosen(&self.cards) {
            self.choice.to(place);
        }
        true
    }

    /// The button at x, y, as last drawn.
    fn button_at(&self, (x, y): (i32, i32)) -> Option<&Button> {
        let is_there = |area: &RECT| {
            (area.left..area.right).contains(&x) && (area.top..area.bottom).contains(&y)
        };
        self.buttons.iter().find(|button| is_there(&button.area))
    }

    /// The next step of the transitions. True if one goes on.
    fn step(&mut self) -> bool {
        let seconds = self.pointer.seconds();
        let more = [
            self.pointer.step(seconds),
            self.choice.step(seconds),
            self.page.step(seconds),
            self.answer.step(seconds),
        ];
        let more = more.contains(&true);
        if !more {
            self.pointer.rest();
        }
        more
    }
}

/// Which part of the choice is chosen (the first is 0).
fn chosen(cards: &[Card]) -> Option<f32> {
    let card = cards.iter().find(|card| !card.choice.is_empty())?;
    let place = card.choice.iter().position(|(.., chosen)| *chosen)?;
    Some(place as f32)
}

// --- the window -----------------------------------------------------------------------------------

/// The window's thread, from opening to closing.
fn run(safety: Arc<Safety>, programs: Arc<Programs>, ready: mpsc::Sender<()>) {
    let work = place_for_windows();
    let first = RECT {
        right: work.left + WIDTH,
        bottom: work.top + HEIGHT.1,
        ..work
    };
    let class = w!("MimeSettings");
    let style = (WS_VSCROLL, WINDOW_EX_STYLE(0));
    let Some(hwnd) = window::make(class, window_procedure, "Mime settings", first, style) else {
        return; // (`ready` goes, so `show` doesn't wait any longer)
    };
    look::dress(hwnd, true); // (the page shows its title itself)
    // SAFETY: only a window of ours and a constant text.
    let _ = unsafe { SetWindowTheme(hwnd, w!("DarkMode_Explorer"), None) }; // the scroll bar
    let state = State::new(safety, programs, look::dpi_of(hwnd));
    let place = in_the_middle(hwnd, &state, work);
    STATE.with(|place| *place.borrow_mut() = Some(state));
    window::place(hwnd, place);
    WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
    set_scroll_bar(hwnd);
    window::show(hwnd);
    window::raise(hwnd);
    window::start_timer(hwnd, LOOK_AGAIN_TIMER, LOOK_AGAIN_MS);
    let _ = ready.send(());
    window::run_messages();
    STATE.with(|state| state.borrow_mut().take());
}

/// Up again, though open already: shown (also if it was minimized), in front, and
/// back in the middle of the main screen if it isn't all on that screen.
fn come_up(hwnd: HWND) {
    window::show(hwnd);
    let work = place_for_windows();
    if !window::is_inside(hwnd, work) {
        // Twice: on a screen with other scaling, the window changes size on the way.
        for _ in 0..2 {
            if let Some(place) = with_state(|state| in_the_middle(hwnd, state, work)) {
                window::place(hwnd, place);
            }
        }
    }
    window::raise(hwnd);
}

/// In the middle of the main screen's free area, as high as the page needs.
fn in_the_middle(hwnd: HWND, state: &State, work: RECT) -> RECT {
    let (left, top, right, bottom) = win32::window_rect(hwnd);
    let (inner_width, inner_height) = window::client_size(hwnd);
    let frame = (right - left - inner_width, bottom - top - inner_height);
    let width = state.scaled(WIDTH).min(work.right - work.left);
    let needed = drawing::height_needed(state, width - frame.0) + state.scaled(FOOT) + frame.1;
    let height = needed
        .clamp(state.scaled(HEIGHT.0), state.scaled(HEIGHT.1))
        .min(work.bottom - work.top);
    let left = (work.left + work.right - width) / 2;
    let top = (work.top + work.bottom - height) / 2;
    RECT {
        left,
        top,
        right: left + width,
        bottom: top + height,
    }
}

/// Tell Windows how long the list is (without need, there is no scroll bar),
/// and repaint. Outside with_state, because Windows calls the window back.
fn set_scroll_bar(hwnd: HWND) {
    let (width, height) = window::client_size(hwnd);
    let info = with_state(|state| {
        let page = (height - state.scaled(FOOT)).max(1);
        let content = drawing::height_needed(state, width);
        state.scroll = state.scroll.clamp(0, (content - page).max(0));
        SCROLLINFO {
            cbSize: size_of::<SCROLLINFO>() as u32,
            fMask: SIF_RANGE | SIF_PAGE | SIF_POS,
            nMax: content - 1,
            nPage: page as u32,
            nPos: state.scroll,
            ..Default::default()
        }
    });
    if let Some(info) = info {
        // SAFETY: our own struct, whose size it says.
        unsafe { SetScrollInfo(hwnd, SB_VERT, &info, true) };
        window::repaint(hwnd, None);
    }
}

fn scroll_to(hwnd: HWND, place: impl FnOnce(&State) -> i32) {
    with_state(|state| state.scroll = place(state));
    set_scroll_bar(hwnd);
}

/// The scroll bar was used.
fn scrolled(hwnd: HWND, command: SCROLLBAR_COMMAND) {
    let mut info = SCROLLINFO {
        cbSize: size_of::<SCROLLINFO>() as u32,
        fMask: SIF_ALL,
        ..Default::default()
    };
    // SAFETY: fills in our own struct, whose size it says.
    let _ = unsafe { GetScrollInfo(hwnd, SB_VERT, &mut info) };
    scroll_to(hwnd, |state| match command {
        SB_LINEUP => state.scroll - state.scaled(32),
        SB_LINEDOWN => state.scroll + state.scaled(32),
        SB_PAGEUP => state.scroll - info.nPage as i32,
        SB_PAGEDOWN => state.scroll + info.nPage as i32,
        SB_THUMBTRACK => info.nTrackPos,
        SB_TOP => 0,
        SB_BOTTOM => info.nMax,
        _ => state.scroll,
    });
}

/// What Windows tells the window. The answer is 0 for "done", unless it says otherwise.
unsafe extern "system" fn window_procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_PAINT => paint(hwnd),
        WM_ERASEBKGND => return LRESULT(1), // we paint everything: no flicker
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize), // a click must not take the focus
        WM_NCLBUTTONDOWN => return window::frame_pressed(hwnd, wparam, lparam), // nor moving and sizing
        WM_LBUTTONDOWN if win32::real_click() => clicked(hwnd, window::mouse_place(lparam)),
        WM_LBUTTONUP => {
            with_state(|state| state.pointer.press(None));
            window::repaint(hwnd, None);
        }
        WM_MOUSEMOVE => mouse_moved(hwnd, Some(window::mouse_place(lparam))),
        WM_MOUSELEAVE => mouse_moved(hwnd, None),
        WM_TIMER if wparam.0 == look::TRANSITION_TIMER => {
            if with_state(State::step) != Some(true) {
                look::rest(hwnd);
            }
            window::repaint(hwnd, None);
        }
        WM_TIMER => {
            let width = window::client_size(hwnd).0;
            if with_state(|state| state.look_again(width)) == Some(true) {
                set_scroll_bar(hwnd);
            }
        }
        WM_GETMINMAXINFO => {
            let smallest = |state: &mut State| (state.scaled(SMALLEST.0), state.scaled(SMALLEST.1));
            if let Some(size) = with_state(smallest) {
                // SAFETY: `lparam` is from this message.
                unsafe { window::limit_size(lparam, size) };
            }
        }
        WM_SIZE => set_scroll_bar(hwnd),
        WM_MOUSEWHEEL => {
            let turned = i32::from(((wparam.0 >> 16) & 0xFFFF) as i16);
            scroll_to(hwnd, |state| {
                state.scroll - turned * state.scaled(96) / win32::WHEEL_DELTA
            });
        }
        WM_VSCROLL => scrolled(hwnd, SCROLLBAR_COMMAND((wparam.0 & 0xFFFF) as i32)),
        WM_DPICHANGED => {
            // SAFETY: `wparam` and `lparam` are from this message.
            let dpi = unsafe { window::scaling_changed(hwnd, wparam, lparam) };
            with_state(|state| (state.dpi, state.fonts) = (dpi, Fonts::new(dpi)));
            set_scroll_bar(hwnd);
        }
        COME_UP => come_up(hwnd),
        WM_DESTROY => {
            WINDOW.store(0, Ordering::SeqCst);
            window::quit();
        }
        WM_LBUTTONDOWN => {} // not from a real mouse
        _ => return window::by_default(hwnd, message, wparam, lparam),
    }
    LRESULT(0)
}

fn paint(hwnd: HWND) {
    let (width, height) = window::client_size(hwnd);
    let whole = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    let mouse = with_state(|state| {
        window::paint(
            hwnd,
            |_| whole,
            |canvas, _| {
                let buttons = drawing::draw(state, canvas, width, height);
                if cfg!(feature = "fake-clicks-for-tests") {
                    for_tests::show(&state.cards, &buttons);
                }
                state.buttons = buttons;
            },
        );
        state.mouse
    });
    // After scrolling or on a new page, the mouse can be on another button without having moved.
    if let Some(Some(place)) = mouse {
        mouse_moved(hwnd, Some(place));
    }
}

// --- clicks ------------------------------------------------------------------------------------------

/// What a click leads to.
enum Outcome {
    /// Another page.
    Turn(Page, Vec<Card>),
    /// The settings again, with this answer.
    Say(String),
}

/// The user clicked there.
fn clicked(hwnd: HWND, place: (i32, i32)) {
    let hit = with_state(|state| {
        let action = state.button_at(place)?.action.clone();
        state.pointer.press(Some(action.clone()));
        let (safety, programs) = (Arc::clone(&state.safety), Arc::clone(&state.programs));
        Some((action, state.shown, safety, programs))
    });
    let Some((action, shown, safety, programs)) = hit.flatten() else {
        return;
    };
    let (said, worked) = match act(hwnd, action, shown, &safety, &programs) {
        Ok(Outcome::Turn(shown, cards)) => {
            with_state(|state| state.turn_to(shown, cards));
            set_scroll_bar(hwnd);
            look::start_transition(hwnd);
            return;
        }
        Ok(Outcome::Say(text)) => (text, true),
        Err(error) => (error, false),
    };
    let width = window::client_size(hwnd).0;
    with_state(|state| {
        state.say((said, worked));
        state.look_again(width);
    });
    set_scroll_bar(hwnd);
    look::start_transition(hwnd);
}

fn act(
    hwnd: HWND,
    action: Action,
    shown: Page,
    safety: &Safety,
    programs: &Programs,
) -> Result<Outcome, String> {
    let say = |text: &str| Ok(Outcome::Say(text.to_string()));
    match action {
        Action::Change(Change::Shortcut(what, new)) => {
            change_shortcut(safety, programs, what, new)?;
            say(&format!("{new} counts from now on."))
        }
        Action::Change(change) => {
            settings::change(safety, programs, &change)?;
            match change {
                Change::Updates(true) => updates::look_now(safety),
                Change::Updates(false) => updates::forget(safety),
                _ => {}
            }
            say(match change {
                Change::Add(..) => "Added. It counts from now on.",
                Change::Remove(..) => "Removed. It counts from now on.",
                _ => "Saved.",
            })
        }
        Action::Forget(number) => {
            safety.forget_window(number);
            settings::send_back(safety);
            say("Removed. It counts from now on.")
        }
        Action::Resume => {
            safety.resume()?;
            say("Resumed. Claude can go on.")
        }
        Action::ChooseShortcut(what) => Ok(Outcome::Turn(Page::Other, pages::shortcut(what))),
        Action::OpenWindows => Ok(Outcome::Turn(Page::Other, pages::open_windows(safety))),
        Action::Ask(kind) => match pick::ask(hwnd, kind)? {
            Some(path) => Ok(Outcome::Turn(Page::Other, pages::confirm(kind, path))),
            None => say("Nothing was chosen."),
        },
        Action::History => Ok(Outcome::Turn(Page::History, pages::history())),
        Action::ClearHistory => {
            history::clear();
            Ok(Outcome::Turn(Page::History, pages::history()))
        }
        Action::LookForUpdate => {
            updates::look_now(safety);
            say("Asking GitHub.")
        }
        Action::WhatIsNew(version) => {
            open_in_browser(&format!(
                "https://github.com/ethereal3373/mime/releases/tag/v{version}"
            ));
            say("Opened in your browser.")
        }
        Action::Back if shown == Page::History => {
            Ok(Outcome::Turn(Page::Settings, pages::settings(safety)))
        }
        Action::Back => say("Nothing was changed."),
    }
}

/// Take the new keys from Windows first, then save them. If one of both fails,
/// the old ones stay.
fn change_shortcut(
    safety: &Safety,
    programs: &Programs,
    what: For,
    new: Shortcut,
) -> Result<(), String> {
    let old = shortcuts::of(what);
    hotkeys::switch(what, new)?;
    if let Err(error) = settings::change(safety, programs, &Change::Shortcut(what, new)) {
        let _ = hotkeys::switch(what, old);
        return Err(error);
    }
    if what == For::Stop {
        safety.stop_key_works();
    }
    Ok(())
}

/// One of Mime's own pages on GitHub. (Not in the tests.)
fn open_in_browser(address: &str) {
    if cfg!(feature = "fake-clicks-for-tests") {
        return;
    }
    let address = HSTRING::from(address);
    // SAFETY: the texts live until the call returns.
    unsafe { ShellExecuteW(None, w!("open"), &address, None, None, SW_SHOWNORMAL) };
}

/// The mouse is at `place` now (None: not in the window).
fn mouse_moved(hwnd: HWND, place: Option<(i32, i32)>) {
    let changed = with_state(|state| {
        state.mouse = place;
        let Some(place) = place else {
            return state.pointer.left();
        };
        let on = state.button_at(place).map(|button| button.action.clone());
        state.pointer.moved(hwnd, on)
    });
    if changed == Some(true) {
        look::start_transition(hwnd);
    }
}

/// The tests' own build writes down what is on the page and where its buttons are, so
/// the tests don't have to know the layout. The real mime.exe never does.
mod for_tests {
    use serde_json::{Value, json};

    use super::{Button, Card, Row};

    pub fn show(cards: &[Card], buttons: &[Button]) {
        let place = |button: &Button| {
            let area = button.area;
            let (x, y) = ((area.left + area.right) / 2, (area.top + area.bottom) / 2);
            json!([button.text, x, y])
        };
        write("MIME_TEST_BUTTONS", buttons.iter().map(place).collect());
        let rows = cards.iter().flat_map(|card| &card.rows);
        let history = rows.filter_map(|row| match row {
            Row::Done {
                when,
                program,
                title,
                what,
                problem,
            } => Some(json!([when, program, title, what, problem])),
            _ => None,
        });
        write("MIME_TEST_HISTORY", history.collect());
        let mut rows = Vec::new();
        for card in cards {
            rows.extend(card.rows.iter().filter_map(|row| match row {
                Row::Hint(text) | Row::Text(text, _) => Some(json!([card.heading, text, ""])),
                Row::Entry { name, note, .. } => Some(json!([card.heading, name, note])),
                _ => None,
            }));
        }
        write("MIME_TEST_ROWS", rows);
    }

    /// Into the file that this environment variable names, if it has changed.
    fn write(variable: &str, list: Vec<Value>) {
        let text = Value::Array(list).to_string();
        if let Ok(file) = std::env::var(variable)
            && std::fs::read_to_string(&file).ok().as_ref() != Some(&text)
        {
            let _ = std::fs::write(file, text);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The tests' own build accepts faked clicks. The real one never may.
    #[test]
    fn a_click_that_windows_does_not_know_is_not_real() {
        assert_eq!(win32::real_click(), cfg!(feature = "fake-clicks-for-tests"));
    }
}
