//! settings_window.rs - Mime's settings, for the USER (docs/history/settings-window-plan.md).
//!
//! The preview's "Settings" button opens it. It shows what Claude may use and
//! start, with a Remove button for each, and when the preview opens. More can
//! be added without typing: from the open windows, or with Windows' own dialog
//! (pick.rs). Every change counts at once (settings.rs).
//!
//! Only the user can press anything here:
//!   - a click counts only if Windows says it came from a real mouse
//!     (win32::real_click): click messages from other programs are ignored;
//!   - the agent can't use Mime's own windows (safety.rs), and there is no tool
//!     that opens this window or changes a setting.
//!
//! Like the preview, it opens without the keyboard focus and never takes it.
//! While it is closed, the window and its thread are gone completely.

use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{Map, Value, json};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{BeginPaint, EndPaint, InvalidateRect, PAINTSTRUCT};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{SetScrollInfo, SetWindowTheme, WM_MOUSELEAVE};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, GetScrollInfo,
    IDC_ARROW, LoadCursorW, MA_NOACTIVATE, MSG, PostQuitMessage, RegisterClassW, SB_BOTTOM,
    SB_LINEDOWN, SB_LINEUP, SB_PAGEDOWN, SB_PAGEUP, SB_THUMBTRACK, SB_TOP, SB_VERT,
    SCROLLBAR_COMMAND, SCROLLINFO, SIF_ALL, SIF_PAGE, SIF_POS, SIF_RANGE, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SetTimer, SetWindowPos, ShowWindow,
    TranslateMessage, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND, WM_GETMINMAXINFO,
    WM_LBUTTONDOWN, WM_LBUTTONUP, WM_MOUSEACTIVATE, WM_MOUSEMOVE, WM_MOUSEWHEEL, WM_NCLBUTTONDOWN,
    WM_PAINT, WM_SIZE, WM_TIMER, WM_VSCROLL, WNDCLASSW, WS_EX_APPWINDOW, WS_EX_NOACTIVATE,
    WS_OVERLAPPEDWINDOW, WS_VSCROLL,
};
use windows::core::w;

use crate::config::{self, Settings};
use crate::history;
use crate::hotkeys;
use crate::look::{
    self, BUTTON_HEIGHT, Canvas, Fit, Fonts, Glide, LINE, PAGE, PANEL, Pointer, RED, SOFT, SUNKEN,
    TEXT,
};
use crate::monitors::place_for_windows;
use crate::pick::{self, Kind};
use crate::programs::Programs;
use crate::safety::{Safety, Stop};
use crate::settings::{self, Change, List};
use crate::shortcuts::{self, For, Shortcut};
use crate::updates;
use crate::win32;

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
const WHEN: i32 = 52; // in it: the time, then the program
const WHERE: i32 = 130;
const WHAT: i32 = 210; // at its right end
const FOOT: i32 = 40; // the strip at the bottom
const LOOK_AGAIN_MS: u32 = 1000; // Ctrl+Alt+F11 may change the list
const LOOK_AGAIN_TIMER: usize = 1;

// --- what is shown --------------------------------------------------------------------------

/// What a button does.
#[derive(Clone, Debug, PartialEq)]
enum Action {
    Change(Change),
    /// Take back a window allowed with Ctrl+Alt+F11.
    Forget(isize),
    /// Show the open windows to choose from.
    OpenWindows,
    /// Show the keys to choose from.
    ChooseShortcut(For),
    /// Let Claude go on after the user's stop.
    Resume,
    /// Windows' dialog for a project folder or a program.
    Ask(Kind),
    Back,
    /// What Claude did (history.rs).
    History,
    ClearHistory,
    /// Is there a newer Mime? Now, or what is new in it (opens the browser).
    LookForUpdate,
    WhatIsNew(updates::Version),
}

/// Which page is shown.
#[derive(Clone, Copy, Debug, PartialEq)]
enum Page {
    Settings,
    History,
    /// One after a click, e.g. the open windows. It doesn't change by itself.
    Other,
}

type Buttons = Vec<(&'static str, Action)>;

/// One category, or one page after a click.
#[derive(Clone, Debug, Default, PartialEq)]
struct Card {
    heading: &'static str,
    about: &'static str,
    /// Something needs the user's attention: a red dot before the heading.
    alert: bool,
    /// At the right end of the heading.
    buttons: Buttons,
    /// The same place, for the preview: (text, what it sets, chosen now)
    choice: Vec<(&'static str, &'static str, bool)>,
    rows: Vec<Row>,
}

#[derive(Clone, Debug, PartialEq)]
enum Row {
    Hint(String),
    /// A longer text, with as many lines as it needs, and its colour.
    Text(String, u32),
    /// Its buttons stand at the right end.
    Entry {
        name: String,
        note: String,
        warning: bool,
        buttons: Buttons,
    },
    /// Buttons of their own, from the left.
    Buttons(Buttons),
    /// One line of the history: when, the program, its window, what, and whether it wasn't done.
    Done {
        when: String,
        program: String,
        title: String,
        what: String,
        problem: bool,
    },
}

/// The first card while Mime is stopped.
fn stopped_card(why: Stop) -> Option<Card> {
    let card = |heading, text: &str, buttons| {
        Some(Card {
            heading,
            alert: true,
            buttons,
            rows: vec![Row::Text(text.into(), SOFT)],
            ..Default::default()
        })
    };
    match why {
        Stop::No => None,
        Stop::ByUser => card(
            "Mime is stopped",
            "You pressed stop. Claude can do nothing with Mime until you resume. Programs that ran hidden have ended, and moved \
             windows are back.",
            vec![("Resume", Action::Resume)],
        ),
        Stop::ByGuard => card(
            "Mime stopped itself",
            "An action broke one of Mime's rules, so it stopped everything. Claude was told which one. This can't be resumed: \
             restart Claude Code to go on.",
            vec![],
        ),
        Stop::NoStopKey => card(
            "Mime is stopped",
            &format!(
                "Another program uses Mime's stop key, {}, and without one Mime does nothing. Choose another one, then Claude \
                      can go on at once.",
                shortcuts::of(For::Stop)
            ),
            vec![("Choose another...", Action::ChooseShortcut(For::Stop))],
        ),
    }
}

/// The whole page, from the settings that count now.
fn cards(safety: &Safety) -> Vec<Card> {
    if let Some(error) = &safety.settings().unreadable {
        return vec![Card {
            heading: "The settings file can't be read",
            alert: true,
            rows: vec![Row::Text(format!("Nothing is allowed. {error}"), RED)],
            ..Default::default()
        }];
    }
    let data = config::parse(&safety.settings_text()).unwrap_or_default();
    let shown = |list: List| -> Vec<Row> {
        let entries = data
            .get(list.key())
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        entries
            .into_iter()
            .map(|entry| {
                let (name, note) = describe(list, &entry);
                let problem = problem_of(list, &entry, &name);
                Row::Entry {
                    name,
                    warning: problem.is_some(),
                    note: problem.unwrap_or(note),
                    buttons: vec![("Remove", Action::Change(Change::Remove(list, entry)))],
                }
            })
            .collect()
    };
    let card = |heading, about, mut rows: Vec<Row>, nothing: &str, add: (&'static str, Action)| {
        if rows.is_empty() {
            rows.push(Row::Hint(nothing.into()));
        }
        Card {
            heading,
            about,
            rows,
            buttons: vec![add],
            ..Default::default()
        }
    };
    let mut apps = shown(List::Apps);
    apps.extend(
        safety
            .hotkey_windows()
            .into_iter()
            .map(|(number, program)| Row::Entry {
                name: program,
                note: format!(
                    "until Claude Code restarts, only the window \"{}\"",
                    win32::window_text(win32::window_of(number as i64))
                ),
                warning: false,
                buttons: vec![("Remove", Action::Forget(number))],
            }),
    );
    let now = data
        .get("preview")
        .and_then(Value::as_str)
        .unwrap_or("when_used")
        .to_lowercase();
    let mut all: Vec<Card> = stopped_card(safety.why_stopped()).into_iter().collect();
    all.extend([
        card(
            "Apps",
            "What Claude may use",
            apps,
            &format!(
                "None. ({} allows just the window in front.)",
                shortcuts::of(For::Allow)
            ),
            ("Allow an open window...", Action::OpenWindows),
        ),
        card(
            "Project folders",
            "Programs in them may run, hidden",
            shown(List::Folders),
            "None.",
            ("Add a folder...", Action::Ask(Kind::Folder)),
        ),
        card(
            "Programs",
            "From elsewhere, needed by those projects",
            shown(List::Programs),
            "None.",
            ("Add a program...", Action::Ask(Kind::Program)),
        ),
        Card {
            heading: "Preview",
            about: "When it opens",
            choice: [
                ("When used", "when_used"),
                ("At the start", "at_start"),
                ("Only by its shortcut", "hotkey_only"),
            ]
            .map(|(text, mode)| (text, mode, now == mode))
            .to_vec(),
            ..Default::default()
        },
        Card {
            heading: "Shortcut keys",
            about: "They work in every program",
            rows: shortcut_rows(),
            ..Default::default()
        },
        sounds_card(safety.settings().silent),
        updates_card(safety),
    ]);
    all
}

fn shortcut_rows() -> Vec<Row> {
    For::ALL
        .map(|what| {
            let does = match what {
                For::Stop => "Stops everything Claude does with Mime",
                For::Allow => "Allows the window in front, or takes that back",
                For::Preview => "Shows or hides the preview",
            };
            let works = hotkeys::works(what);
            Row::Entry {
                name: shortcuts::of(what).to_string(),
                note: if works {
                    does.into()
                } else {
                    "Doesn't work: another program uses these keys".into()
                },
                warning: !works,
                buttons: vec![("Change", Action::ChooseShortcut(what))],
            }
        })
        .into()
}

/// The page to choose other keys, by mouse like everything here: Mime's windows
/// never get the keyboard. Only what is free now.
fn shortcut_page(what: For) -> Vec<Card> {
    const KEYS: [&str; 12] = [
        "F1", "F2", "F3", "F4", "F5", "F6", "F7", "F8", "F9", "F10", "F11", "F12",
    ];
    let mut page = vec![Card {
        heading: match what {
            For::Stop => "Which keys should stop Claude?",
            For::Allow => "Which keys should allow the window in front?",
            For::Preview => "Which keys should show or hide the preview?",
        },
        buttons: vec![("Back", Action::Back)],
        rows: vec![Row::Text(
            format!(
                "Now: {}. What other programs use isn't offered.",
                shortcuts::of(what)
            ),
            SOFT,
        )],
        ..Default::default()
    }];
    for (heading, held) in [
        ("Ctrl + Alt +", "ctrl+alt"),
        ("Ctrl + Shift +", "ctrl+shift"),
        ("Ctrl + Alt + Shift +", "ctrl+alt+shift"),
    ] {
        let free: Buttons = KEYS
            .iter()
            .filter_map(|key| {
                let shortcut = Shortcut::read(&format!("{held}+{key}"))
                    .ok()
                    .filter(|shortcut| hotkeys::is_free(*shortcut))?;
                Some((*key, Action::Change(Change::Shortcut(what, shortcut))))
            })
            .collect();
        if !free.is_empty() {
            page.push(Card {
                heading,
                rows: free
                    .chunks(6)
                    .map(|some| Row::Buttons(some.to_vec()))
                    .collect(),
                ..Default::default()
            });
        }
    }
    page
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

/// One line only. The sounds: for the keys, and at a start with rules that are new.
fn sounds_card(silent: bool) -> Card {
    let (about, button) = if silent {
        ("Off", "Turn on")
    } else {
        ("On, for the keys and for new rules", "Turn off")
    };
    Card {
        heading: "Sounds",
        about,
        buttons: vec![(button, Action::Change(Change::Sounds(silent)))],
        ..Default::default()
    }
}

/// Off until the user turns it on: nothing else in Mime uses the internet.
fn updates_card(safety: &Safety) -> Card {
    let this = updates::Version::this_one();
    if !safety.settings().look_for_updates {
        return Card {
            heading: "Updates",
            about: "Off: Mime doesn't use the internet",
            buttons: vec![("Turn on", Action::Change(Change::Updates(true)))],
            rows: vec![Row::Text(
                format!(
                    "This is version {this}. Turned on, Mime asks GitHub once a day whether there is a newer one. It \
                                          sends nothing about you and installs nothing."
                ),
                SOFT,
            )],
            ..Default::default()
        };
    }
    let known = updates::known();
    let row = match known.newer() {
        _ if known.asking => Row::Hint("Asking GitHub...".into()),
        Some(newest) => Row::Entry {
            name: format!("Version {newest} is out. You have {this}."),
            note: "To update, ask Claude: \"Update the Mime plugin\"".into(),
            warning: false,
            buttons: vec![("What's new", Action::WhatIsNew(newest))],
        },
        None if known.failed => {
            Row::Hint("GitHub couldn't be reached. Mime tries again later.".into())
        }
        None if known.newest.is_some() => Row::Hint(format!("This is the newest version, {this}.")),
        None => Row::Hint(format!("This is version {this}.")),
    };
    Card {
        heading: "Updates",
        about: "On: Mime asks GitHub once a day",
        buttons: vec![
            ("Look now", Action::LookForUpdate),
            ("Turn off", Action::Change(Change::Updates(false))),
        ],
        rows: vec![row],
        ..Default::default()
    }
}

/// What Claude did, the newest first.
fn history_page() -> Vec<Card> {
    let today = history::now();
    let (mut now, mut before) = (Vec::new(), Vec::new());
    for entry in history::entries() {
        let time = entry.time;
        let is_today = (time.year, time.month, time.day) == (today.year, today.month, today.day);
        let clock = format!("{:02}:{:02}", time.hour, time.minute);
        let what = match entry.problem {
            Some(problem) => format!("{}: {problem}", entry.words()),
            None => entry.words(),
        };
        let row = Row::Done {
            when: if is_today {
                clock
            } else {
                format!("{}/{} {clock}", time.day, time.month)
            },
            program: if entry.by_user {
                what.clone()
            } else {
                entry.place.program.trim_end_matches(".exe").to_string()
            },
            title: entry.place.title,
            what: if entry.by_user { String::new() } else { what },
            problem: entry.problem.is_some(),
        };
        if is_today {
            now.push(row)
        } else {
            before.push(row)
        }
    }
    if now.is_empty() && before.is_empty() {
        now.push(Row::Hint(
            "Nothing yet. What Claude does with Mime appears here.".into(),
        ));
    }
    [("Today", now), ("Earlier", before)]
        .into_iter()
        .filter(|(_, rows)| !rows.is_empty())
        .map(|(heading, rows)| Card {
            heading,
            rows,
            ..Default::default()
        })
        .collect()
}

/// The page to choose an open window. A snapshot: nothing moves under the mouse.
fn window_page(safety: &Safety) -> Vec<Card> {
    let windows = pick::open_windows(safety);
    let mut rows = Vec::new();
    if windows.is_empty() {
        rows.push(Row::Text("There is no open window that could be allowed. Open the app first, then come back. Terminals, File Explorer, \
                             password managers, apps from the Microsoft Store and some others can never be allowed.".into(), SOFT));
    }
    for window in windows {
        let add = |title: &str| {
            Action::Change(Change::Add(
                List::Apps,
                json!({"program": window.program, "title_contains": title}),
            ))
        };
        let name = window.program.rsplit('\\').next().unwrap_or_default();
        rows.push(Row::Entry {
            note: format!(
                "{name}{}",
                if window.look_only {
                    " - Claude can look at it, but not click or type"
                } else {
                    ""
                }
            ),
            warning: false,
            buttons: vec![
                ("Only this title", add(&window.title)),
                ("All its windows", add("")),
            ],
            name: window.title,
        });
    }
    vec![Card {
        heading: "Which app may Claude use?",
        about: "The windows that are open now",
        buttons: vec![("Back", Action::Back)],
        rows,
        ..Default::default()
    }]
}

/// The page after Windows' dialog: what was chosen, and what allowing it means.
fn confirm_page(kind: Kind, path: String) -> Vec<Card> {
    let chrome = kind == Kind::Program && pick::is_built_on_chrome(std::path::Path::new(&path));
    let (heading, list, entry, meaning) = match kind {
        Kind::Folder => (
            "Allow this project folder?",
            List::Folders,
            json!(path),
            "Claude may start programs in this folder and in every folder inside it. You won't see their windows, but like \
                          any program they can read and change your files and use the internet.",
        ),
        Kind::Program if chrome => (
            "Allow this program?",
            List::Programs,
            json!({"program": path, "chromium": true}),
            "Claude may start it for your projects. It is built on Chrome, so it runs with a weaker protection: \
                                     it could reach programs on your own desktop.",
        ),
        Kind::Program => (
            "Allow this program?",
            List::Programs,
            json!(path),
            "Claude may start it for your projects. You won't see its window, but like any program it can read and change \
                           your files and use the internet.",
        ),
    };
    let problem = problem_of(list, &entry, &path);
    let mut rows = vec![Row::Text(path, TEXT)]; // (all of it: the user decides about exactly this)
    match problem {
        Some(problem) => {
            rows.push(Row::Text(
                problem.replace("Not used: ", "This can't be allowed: "),
                RED,
            ));
            rows.push(Row::Buttons(vec![("Back", Action::Back)]));
        }
        None => {
            rows.push(Row::Text(meaning.into(), SOFT));
            rows.push(Row::Buttons(vec![
                ("Allow", Action::Change(Change::Add(list, entry))),
                ("Back", Action::Back),
            ]));
        }
    }
    vec![Card {
        heading,
        rows,
        ..Default::default()
    }]
}

/// (name, what it means) of one entry in the file.
fn describe(list: List, entry: &Value) -> (String, String) {
    let text = |key: &str| {
        entry
            .get(key)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let path = || entry.as_str().unwrap_or_default().to_string();
    match list {
        List::Apps => {
            let title = text("title_contains");
            let note = if title.is_empty() {
                "every window".into()
            } else {
                format!("only windows with \"{title}\" in their title")
            };
            (text("program"), note)
        }
        List::Folders => (path(), "with every folder inside it".into()),
        List::Programs if entry.is_object() => {
            let weaker = entry
                .get("chromium")
                .and_then(Value::as_bool)
                .unwrap_or(false);
            (
                text("program"),
                if weaker {
                    "built on Chrome: runs with a weaker protection"
                } else {
                    "only this exact program"
                }
                .into(),
            )
        }
        List::Programs => (path(), "only this exact program".into()),
    }
}

/// Why an entry doesn't count, if so (for example: its folder is gone). Its name
/// stands above it already, so here it is just "it".
fn problem_of(list: List, entry: &Value, name: &str) -> Option<String> {
    let alone = Map::from_iter([(list.key().to_string(), Value::Array(vec![entry.clone()]))]);
    let problem = match Settings::from_map(&alone) {
        Ok(settings) => settings.problems.into_iter().next()?,
        Err(error) => error,
    };
    let short = problem
        .replace("the project folder ", "")
        .replace("the project program ", "")
        .replace(name, "it");
    Some(format!("Not used: {short}"))
}

// --- showing and hiding ----------------------------------------------------------------------

static WINDOW: AtomicIsize = AtomicIsize::new(0);
static SETUP: OnceLock<(Arc<Safety>, Arc<Programs>)> = OnceLock::new();
static SHOW_HIDE: Mutex<()> = Mutex::new(());

/// Called once by the server.
pub fn set_up(safety: Arc<Safety>, programs: Arc<Programs>) {
    let _ = SETUP.set((safety, programs));
}

fn window() -> Option<HWND> {
    let hwnd = HWND(WINDOW.load(Ordering::SeqCst) as *mut std::ffi::c_void);
    (!hwnd.0.is_null() && win32::is_window(hwnd)).then_some(hwnd)
}

/// Open the window in its own thread. If it is open, show it above the others.
pub fn show() {
    let _lock = SHOW_HIDE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(hwnd) = window() {
        let _ = unsafe { ShowWindow(hwnd, SW_SHOWNOACTIVATE) };
        let _ = unsafe {
            SetWindowPos(
                hwnd,
                None,
                0,
                0,
                0,
                0,
                SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE,
            )
        };
        return;
    }
    let Some((safety, programs)) = SETUP.get().cloned() else {
        return;
    };
    let (ready, opened) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new()
        .name("settings".into())
        .spawn(move || run(safety, programs, ready));
    if started.is_ok() {
        let _ = opened.recv_timeout(std::time::Duration::from_secs(5));
    }
}

pub fn hide() {
    let _lock = SHOW_HIDE.lock().unwrap_or_else(|p| p.into_inner());
    if let Some(hwnd) = window() {
        let _ = win32::post_message(hwnd, WM_CLOSE, 0, 0);
    }
}

// --- the window -------------------------------------------------------------------------------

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
    fn scaled(&self, length: i32) -> i32 {
        length * self.dpi / 96
    }

    /// (left, right) of the cards in a window this wide.
    fn column(&self, width: i32) -> (i32, i32) {
        let card = (width - 2 * self.scaled(EDGE))
            .min(self.scaled(WIDEST))
            .max(1);
        let left = (width - card) / 2;
        (left, left + card)
    }

    fn row_height(&self, row: &Row, card_width: i32) -> i32 {
        match row {
            Row::Hint(_) => self.scaled(HINT),
            Row::Text(text, _) => {
                look::size_of_text(
                    text,
                    self.fonts.normal,
                    Fit::Lines,
                    card_width - 2 * self.scaled(INSIDE),
                )
                .1 + self.scaled(14)
            }
            Row::Entry { .. } => self.scaled(ENTRY),
            Row::Buttons(_) => self.scaled(BUTTON_HEIGHT + 22),
            Row::Done { .. } => self.scaled(DONE),
        }
    }

    fn header_height(&self, card: &Card) -> i32 {
        self.scaled(if card.about.is_empty() {
            HEADER - 10
        } else {
            HEADER
        })
    }

    fn card_height(&self, card: &Card, card_width: i32) -> i32 {
        // (a text at the end gets some room below)
        let below = if matches!(card.rows.last(), Some(Row::Text(..))) {
            self.scaled(6)
        } else {
            0
        };
        self.header_height(card)
            + card
                .rows
                .iter()
                .map(|row| self.row_height(row, card_width))
                .sum::<i32>()
            + below
    }

    fn content_height(&self, width: i32) -> i32 {
        let (left, right) = self.column(width);
        let cards = self
            .cards
            .iter()
            .map(|card| self.card_height(card, right - left) + self.scaled(GAP))
            .sum::<i32>();
        self.scaled(TITLE) + cards + self.scaled(EDGE - GAP)
    }

    fn turn_to(&mut self, shown: Page, page: Vec<Card>) {
        (self.cards, self.shown, self.scroll, self.said) = (page, shown, 0, None);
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
            Page::Settings => cards(&self.safety),
            Page::History => history_page(),
            Page::Other => return false,
        };
        let changed = now != self.cards;
        if !changed {
            return false;
        }
        let before = self.content_height(width);
        self.cards = now;
        // New entries come in at the top: what the user reads further down stays where it is.
        if self.shown == Page::History && self.scroll > 0 {
            self.scroll += self.content_height(width) - before;
        }
        if let Some(place) = chosen(&self.cards) {
            self.choice.to(place);
        }
        changed
    }

    /// The button at x, y, as last drawn.
    fn button_at(&self, x: i32, y: i32) -> Option<&Button> {
        self.buttons
            .iter()
            .find(|Button { area: b, .. }| b.left <= x && x < b.right && b.top <= y && y < b.bottom)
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
    cards
        .iter()
        .find(|card| !card.choice.is_empty())?
        .choice
        .iter()
        .position(|(.., chosen)| *chosen)
        .map(|place| place as f32)
}

fn run(safety: Arc<Safety>, programs: Arc<Programs>, ready: std::sync::mpsc::Sender<()>) {
    unsafe {
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(window_procedure),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("MimeSettings"),
            ..Default::default()
        };
        RegisterClassW(&class); // a second time just fails: the class is already there
        let work = place_for_windows();
        let Ok(hwnd) = CreateWindowExW(
            WS_EX_NOACTIVATE | WS_EX_APPWINDOW,
            w!("MimeSettings"),
            w!("Mime settings"),
            WS_OVERLAPPEDWINDOW | WS_VSCROLL,
            work.left,
            work.top,
            WIDTH,
            HEIGHT.1,
            None,
            None,
            Some(instance.into()),
            None,
        ) else {
            let _ = ready.send(());
            return;
        };
        look::dress(hwnd, true); // (the page shows its title itself)
        let _ = SetWindowTheme(hwnd, w!("DarkMode_Explorer"), None); // the scroll bar
        let (dpi, cards) = (look::dpi_of(hwnd), cards(&safety));
        let state = State {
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
        };
        // in the middle of the main screen's free area
        let (left, top, right, bottom) = win32::window_rect(hwnd);
        let client = client_size(hwnd);
        let width = state.scaled(WIDTH).min(work.right - work.left);
        let inner_height =
            state.content_height(width - (right - left - client.0)) + state.scaled(FOOT);
        let height = (inner_height + (bottom - top - client.1))
            .clamp(state.scaled(HEIGHT.0), state.scaled(HEIGHT.1))
            .min(work.bottom - work.top);
        STATE.with(|place| *place.borrow_mut() = Some(state));
        let _ = SetWindowPos(
            hwnd,
            None,
            (work.left + work.right - width) / 2,
            (work.top + work.bottom - height) / 2,
            width,
            height,
            SWP_NOACTIVATE | SWP_NOZORDER,
        );
        WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
        set_scroll_bar(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE); // show, but don't take the focus
        SetTimer(Some(hwnd), LOOK_AGAIN_TIMER, LOOK_AGAIN_MS, None);
        let _ = ready.send(());
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
    STATE.with(|state| state.borrow_mut().take());
}

fn client_size(hwnd: HWND) -> (i32, i32) {
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(hwnd, &mut client) };
    (client.right, client.bottom)
}

/// Tell Windows how long the list is (without need, there is no scroll bar),
/// and repaint. Outside with_state, because Windows calls the window back.
fn set_scroll_bar(hwnd: HWND) {
    let (width, height) = client_size(hwnd);
    let info = with_state(|state| {
        let page = (height - state.scaled(FOOT)).max(1);
        let content = state.content_height(width);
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
        unsafe { SetScrollInfo(hwnd, SB_VERT, &info, true) };
        let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
    }
}

fn scroll_to(hwnd: HWND, place: impl FnOnce(&State) -> i32) {
    with_state(|state| state.scroll = place(state));
    set_scroll_bar(hwnd);
}

/// The user clicked at x, y.
fn clicked(hwnd: HWND, x: i32, y: i32) {
    let hit = with_state(|state| {
        let action = state.button_at(x, y)?.action.clone();
        state.pointer.press(Some(action.clone()));
        Some((
            action,
            Arc::clone(&state.safety),
            Arc::clone(&state.programs),
        ))
    });
    let Some(Some((action, safety, programs))) = hit else {
        return;
    };
    let said = match &action {
        Action::Change(Change::Shortcut(what, new)) => {
            match change_shortcut(&safety, &programs, *what, *new) {
                Ok(()) => (format!("{new} counts from now on."), true),
                Err(error) => (error, false),
            }
        }
        Action::ChooseShortcut(what) => return turn_to(hwnd, Page::Other, shortcut_page(*what)),
        Action::Change(change) => match settings::change(&safety, &programs, change) {
            Ok(()) if matches!(change, Change::Updates(_)) => {
                if matches!(change, Change::Updates(true)) {
                    updates::look_now(&safety)
                } else {
                    updates::forget(&safety)
                }
                ("Saved.".to_string(), true)
            }
            Ok(()) if matches!(change, Change::Preview(_) | Change::Sounds(_)) => {
                ("Saved.".to_string(), true)
            }
            Ok(()) if matches!(change, Change::Add(..)) => {
                ("Added. It counts from now on.".to_string(), true)
            }
            Ok(()) => ("Removed. It counts from now on.".to_string(), true),
            Err(error) => (error, false),
        },
        Action::Forget(number) => {
            safety.forget_window(*number);
            settings::send_back(&safety);
            ("Removed. It counts from now on.".to_string(), true)
        }
        Action::OpenWindows => {
            let page = window_page(&safety);
            return turn_to(hwnd, Page::Other, page);
        }
        Action::History => return turn_to(hwnd, Page::History, history_page()),
        Action::ClearHistory => {
            history::clear();
            return turn_to(hwnd, Page::History, history_page());
        }
        Action::Ask(kind) => match pick::ask(hwnd, *kind) {
            Ok(Some(path)) => {
                let page = confirm_page(*kind, path);
                return turn_to(hwnd, Page::Other, page);
            }
            Ok(None) => ("Nothing was chosen.".to_string(), true),
            Err(error) => (error, false),
        },
        Action::LookForUpdate => {
            updates::look_now(&safety);
            ("Asking GitHub.".to_string(), true)
        }
        Action::WhatIsNew(version) => {
            open_page(&format!(
                "https://github.com/ethereal3373/mime/releases/tag/v{version}"
            ));
            ("Opened in your browser.".to_string(), true)
        }
        Action::Resume => match safety.resume() {
            Ok(()) => ("Resumed. Claude can go on.".to_string(), true),
            Err(error) => (error, false),
        },
        Action::Back if with_state(|state| state.shown) == Some(Page::History) => {
            return turn_to(hwnd, Page::Settings, cards(&safety));
        }
        Action::Back => ("Nothing was changed.".to_string(), true),
    };
    let width = client_size(hwnd).0;
    with_state(|state| {
        state.say(said);
        state.look_again(width);
    });
    set_scroll_bar(hwnd);
    look::start_transition(hwnd);
}

/// One of Mime's own pages on GitHub, in the user's browser. (Not in the tests.)
fn open_page(address: &str) {
    use windows::Win32::UI::Shell::ShellExecuteW;
    if !cfg!(feature = "fake-clicks-for-tests") {
        let address = windows::core::HSTRING::from(address);
        unsafe {
            ShellExecuteW(
                None,
                w!("open"),
                &address,
                None,
                None,
                windows::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL,
            )
        };
    }
}

/// Show another page.
fn turn_to(hwnd: HWND, shown: Page, page: Vec<Card>) {
    with_state(|state| state.turn_to(shown, page));
    set_scroll_bar(hwnd);
    look::start_transition(hwnd);
}

/// The mouse is at `place` now (None: not in the window).
fn mouse_moved(hwnd: HWND, place: Option<(i32, i32)>) {
    let changed = with_state(|state| {
        state.mouse = place;
        match place {
            Some((x, y)) => {
                let on = state.button_at(x, y).map(|button| button.action.clone());
                state.pointer.moved(hwnd, on)
            }
            None => state.pointer.left(),
        }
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

unsafe extern "system" fn window_procedure(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1), // we paint everything: no flicker
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize), // a click must not take the focus
        WM_NCLBUTTONDOWN => look::frame_pressed(hwnd, wparam, lparam), // nor moving and sizing
        WM_LBUTTONDOWN => {
            if win32::real_click() {
                let (x, y) = place_of(lparam);
                clicked(hwnd, x, y);
            }
            LRESULT(0)
        }
        WM_LBUTTONUP => {
            with_state(|state| state.pointer.press(None));
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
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
        WM_TIMER if wparam.0 == look::TRANSITION_TIMER => {
            if with_state(State::step) != Some(true) {
                look::rest(hwnd);
            }
            let _ = unsafe { InvalidateRect(Some(hwnd), None, false) };
            LRESULT(0)
        }
        WM_TIMER => {
            let width = client_size(hwnd).0;
            if with_state(|state| state.look_again(width)) == Some(true) {
                set_scroll_bar(hwnd);
            }
            LRESULT(0)
        }
        WM_GETMINMAXINFO => {
            let size = with_state(|state| (state.scaled(SMALLEST.0), state.scaled(SMALLEST.1)));
            if let Some((width, height)) = size {
                unsafe { look::smallest(lparam, width, height) };
            }
            LRESULT(0)
        }
        WM_SIZE => {
            set_scroll_bar(hwnd);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let turned = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            scroll_to(hwnd, |state| {
                state.scroll - turned * state.scaled(96) / win32::WHEEL_DELTA
            });
            LRESULT(0)
        }
        WM_VSCROLL => {
            let mut info = SCROLLINFO {
                cbSize: size_of::<SCROLLINFO>() as u32,
                fMask: SIF_ALL,
                ..Default::default()
            };
            let _ = unsafe { GetScrollInfo(hwnd, SB_VERT, &mut info) };
            scroll_to(hwnd, |state| {
                match SCROLLBAR_COMMAND((wparam.0 & 0xFFFF) as i32) {
                    SB_LINEUP => state.scroll - state.scaled(32),
                    SB_LINEDOWN => state.scroll + state.scaled(32),
                    SB_PAGEUP => state.scroll - info.nPage as i32,
                    SB_PAGEDOWN => state.scroll + info.nPage as i32,
                    SB_THUMBTRACK => info.nTrackPos,
                    SB_TOP => 0,
                    SB_BOTTOM => info.nMax,
                    _ => state.scroll,
                }
            });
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
        WM_DESTROY => {
            WINDOW.store(0, Ordering::SeqCst);
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

// --- drawing ------------------------------------------------------------------------------------

fn paint(hwnd: HWND) {
    let (width, height) = client_size(hwnd);
    let mouse = with_state(|state| unsafe {
        let mut job = PAINTSTRUCT::default();
        let window_dc = BeginPaint(hwnd, &mut job);
        if let Some(mut canvas) = Canvas::new(
            window_dc,
            RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            },
        ) {
            draw(state, &mut canvas, width, height);
            canvas.copy_to(window_dc);
        }
        let _ = EndPaint(hwnd, &job);
        state.mouse
    });
    // After scrolling or on a new page, the mouse can be on another button without having moved.
    if let Some(Some(place)) = mouse {
        mouse_moved(hwnd, Some(place));
    }
}

fn draw(state: &mut State, canvas: &mut Canvas, width: i32, height: i32) {
    let dpi = state.dpi;
    let s = |length: i32| length * dpi / 96;
    let scale = dpi as f32 / 96.0;
    let foot = height - s(FOOT);
    let fonts = &state.fonts;
    let mut buttons: Vec<Button> = Vec::new();
    canvas.fill(
        RECT {
            left: 0,
            top: 0,
            right: width,
            bottom: height,
        },
        PAGE,
    );

    // Buttons in a row, starting at `left`.
    let mut press = |canvas: &mut Canvas, row: &Buttons, mut left: i32, middle: i32| {
        for (text, action) in row {
            let top = middle - s(BUTTON_HEIGHT) / 2;
            let area = RECT {
                left,
                top,
                right: left + look::button_width(text, fonts, dpi),
                bottom: top + s(BUTTON_HEIGHT),
            };
            let kind = match *text {
                "Allow" | "Resume" => look::Kind::Primary,
                "Remove" => look::Kind::Remove,
                _ => look::Kind::Normal,
            };
            let (hover, pressed) = state.pointer.on(action);
            look::button(canvas, text, area, kind, hover, pressed, PANEL, fonts, dpi);
            buttons.push(Button {
                text,
                area,
                action: action.clone(),
            });
            left = area.right + s(8);
        }
    };
    let width_of = |row: &Buttons| {
        row.iter()
            .map(|(text, _)| look::button_width(text, fonts, dpi) + s(8))
            .sum::<i32>()
            - s(8)
    };

    let (left, right) = state.column(width);
    let mut top = -state.scroll;
    let (title, beside) = match state.shown {
        Page::Settings => ("Settings", vec![("History", Action::History)]),
        Page::History => (
            "History",
            vec![("Clear", Action::ClearHistory), ("Back", Action::Back)],
        ),
        Page::Other => ("Settings", vec![]),
    };
    canvas.text(
        title,
        RECT {
            left,
            top: top + s(8),
            right,
            bottom: top + s(TITLE - 4),
        },
        fonts.title,
        TEXT,
        Fit::Left,
    );
    if !beside.is_empty() {
        press(
            canvas,
            &beside,
            right - s(INSIDE) - width_of(&beside),
            top + s(TITLE + 4) / 2,
        );
    }
    top += s(TITLE);
    let mut choice_places = Vec::new();
    for card in &state.cards {
        let bottom = top + state.card_height(card, right - left);
        canvas.panel(
            RECT {
                left,
                top,
                right,
                bottom,
            },
            6.0 * scale,
            PANEL,
            LINE,
            look::thin(dpi) as f32,
        );
        let (text_left, text_right) = (left + s(INSIDE), right - s(INSIDE));
        // its heading
        let header = state.header_height(card);
        let middle = top + header / 2;
        let mut words = RECT {
            left: text_left,
            top,
            right: text_right,
            bottom: top + header,
        };
        if !card.buttons.is_empty() {
            let from = text_right - width_of(&card.buttons);
            press(canvas, &card.buttons, from, middle);
            words.right = from - s(12);
        }
        if !card.choice.is_empty() {
            let widths: Vec<i32> = card
                .choice
                .iter()
                .map(|(text, ..)| look::size_of_text(text, fonts.normal, Fit::Center, 0).0 + s(24))
                .collect();
            let from = text_right - widths.iter().sum::<i32>() - s(4);
            let (track_top, track_bottom) = (
                middle - s(BUTTON_HEIGHT) / 2 - s(2),
                middle + s(BUTTON_HEIGHT) / 2 + s(2),
            );
            canvas.panel(
                RECT {
                    left: from,
                    top: track_top,
                    right: text_right,
                    bottom: track_bottom,
                },
                5.0 * scale,
                SUNKEN,
                LINE,
                look::thin(dpi) as f32,
            );
            let mut place = from + s(2);
            for ((text, mode, _), width) in card.choice.iter().zip(widths) {
                let area = RECT {
                    left: place,
                    top: track_top + s(2),
                    right: place + width,
                    bottom: track_bottom - s(2),
                };
                choice_places.push((*text, area, Action::Change(Change::Preview(mode))));
                place += width;
            }
            words.right = from - s(12);
        }
        if card.alert {
            canvas.ring(text_left + s(4), middle, 3.5 * scale, 4.0 * scale, RED, 1.0);
            words.left += s(18);
        }
        if card.about.is_empty() {
            canvas.text(card.heading, words, fonts.strong, TEXT, Fit::Left);
        } else {
            canvas.text(
                card.heading,
                RECT {
                    top: top + s(9),
                    bottom: top + s(29),
                    ..words
                },
                fonts.strong,
                TEXT,
                Fit::Left,
            );
            canvas.text(
                card.about,
                RECT {
                    top: top + s(28),
                    bottom: top + s(46),
                    ..words
                },
                fonts.small,
                SOFT,
                Fit::Left,
            );
        }
        // what is in it
        let mut row_top = top + header;
        for (number, row) in card.rows.iter().enumerate() {
            let row_bottom = row_top + state.row_height(row, right - left);
            let area = RECT {
                left: text_left,
                top: row_top,
                right: text_right,
                bottom: row_bottom,
            };
            if number == 0 || matches!(row, Row::Entry { .. }) {
                canvas.fill(
                    RECT {
                        bottom: row_top + look::thin(dpi),
                        ..area
                    },
                    LINE,
                );
            }
            match row {
                Row::Hint(text) => canvas.text(text, area, fonts.normal, SOFT, Fit::Left),
                Row::Text(text, color) => canvas.text(
                    text,
                    RECT {
                        top: row_top + s(10),
                        ..area
                    },
                    fonts.normal,
                    *color,
                    Fit::Lines,
                ),
                Row::Buttons(row) => press(canvas, row, text_left, (row_top + row_bottom) / 2),
                Row::Done {
                    when,
                    program,
                    title,
                    what,
                    problem,
                } => {
                    // (a date needs more room than a time alone)
                    let program_left = text_left
                        + look::size_of_text(when, fonts.small, Fit::Center, 0)
                            .0
                            .max(s(WHEN - 12))
                        + s(12);
                    let what_left = if what.is_empty() {
                        text_right
                    } else {
                        text_right - s(WHAT)
                    };
                    let title_left = if title.is_empty() {
                        what_left
                    } else {
                        program_left + s(WHERE)
                    };
                    canvas.text(when, area, fonts.small, SOFT, Fit::Left);
                    canvas.text(
                        program,
                        RECT {
                            left: program_left,
                            right: title_left - s(8),
                            ..area
                        },
                        fonts.normal,
                        TEXT,
                        Fit::Left,
                    );
                    canvas.text(
                        title,
                        RECT {
                            left: title_left,
                            right: what_left - s(8),
                            ..area
                        },
                        fonts.small,
                        SOFT,
                        Fit::Left,
                    );
                    canvas.text(
                        what,
                        RECT {
                            left: what_left,
                            ..area
                        },
                        fonts.small,
                        if *problem { RED } else { TEXT },
                        Fit::Left,
                    );
                }
                Row::Entry {
                    name,
                    note,
                    warning,
                    buttons: row,
                } => {
                    let from = text_right - width_of(row);
                    press(canvas, row, from, (row_top + row_bottom) / 2);
                    let area = RECT {
                        right: from - s(12),
                        ..area
                    };
                    let name = look::short_path(name, fonts.normal, area.right - area.left);
                    canvas.text(
                        &name,
                        RECT {
                            top: row_top + s(6),
                            bottom: row_top + s(25),
                            ..area
                        },
                        fonts.normal,
                        TEXT,
                        Fit::Left,
                    );
                    canvas.text(
                        note,
                        RECT {
                            top: row_top + s(24),
                            bottom: row_top + s(42),
                            ..area
                        },
                        fonts.small,
                        if *warning { RED } else { SOFT },
                        Fit::Left,
                    );
                }
            }
            row_top = row_bottom;
        }
        top = bottom + s(GAP);
    }
    // The choice: what is chosen slides from one part to the next.
    if !choice_places.is_empty() {
        let at = state
            .choice
            .value()
            .clamp(0.0, (choice_places.len() - 1) as f32);
        let (from, to) = (
            choice_places[at.floor() as usize].1,
            choice_places[at.ceil() as usize].1,
        );
        let between = |a: i32, b: i32| a + ((b - a) as f32 * at.fract()).round() as i32;
        let thumb = RECT {
            left: between(from.left, to.left),
            right: between(from.right, to.right),
            ..from
        };
        canvas.panel(
            thumb,
            4.0 * scale,
            0x343434,
            0x4C4C4C,
            look::thin(dpi) as f32,
        );
        for (number, (text, area, action)) in choice_places.into_iter().enumerate() {
            let (hover, _) = state.pointer.on(&action);
            let near = 1.0 - (at - number as f32).abs().min(1.0);
            canvas.text(
                text,
                area,
                fonts.normal,
                look::mix(SOFT, 0xDCDCDC, near.max(hover * 0.7)),
                Fit::Center,
            );
            buttons.push(Button { text, area, action });
        }
    }
    if state.page.value() < 1.0 {
        canvas.fade(
            RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: foot,
            },
            PAGE,
            1.0 - state.page.value(),
        );
    }
    // The strip at the bottom covers what is scrolled behind it, buttons too.
    canvas.fill(
        RECT {
            left: 0,
            top: foot,
            right: width,
            bottom: height,
        },
        PAGE,
    );
    canvas.fill(
        RECT {
            left: 0,
            top: foot,
            right: width,
            bottom: foot + look::thin(dpi),
        },
        LINE,
    );
    for button in &mut buttons {
        button.area.bottom = button.area.bottom.min(foot);
    }
    buttons.retain(|button| button.area.top < button.area.bottom && button.area.bottom > 0);
    let place = RECT {
        left,
        top: foot + s(1),
        right,
        bottom: height,
    };
    let visible = |color: u32| look::mix(PAGE, color, state.answer.value());
    match &state.said {
        Some((text, worked)) => {
            let color = visible(if *worked { TEXT } else { RED });
            let needed = look::size_of_text(text, fonts.small, Fit::Lines, right - left).1;
            if needed > s(20) {
                canvas.text(
                    text,
                    RECT {
                        top: place.top + s(4),
                        ..place
                    },
                    fonts.small,
                    color,
                    Fit::Lines,
                );
            } else {
                canvas.text(text, place, fonts.small, color, Fit::Left);
            }
        }
        None if state.shown == Page::History => canvas.text(
            "Kept only until Claude Code closes. What Claude typed is never kept.",
            place,
            fonts.small,
            SOFT,
            Fit::Left,
        ),
        None => canvas.text(
            "Only your own clicks count here. Claude can't use this window.",
            place,
            fonts.small,
            SOFT,
            Fit::Left,
        ),
    }
    if cfg!(feature = "fake-clicks-for-tests") {
        show_rows_to_the_tests(&state.cards);
    }
    if buttons != state.buttons {
        tell_the_tests(&buttons);
        state.buttons = buttons;
    }
}

/// The tests' own build writes down where its buttons are, so the tests don't
/// have to know the layout. The real mime.exe never does.
fn tell_the_tests(buttons: &[Button]) {
    if !cfg!(feature = "fake-clicks-for-tests") {
        return;
    }
    if let Ok(file) = std::env::var("MIME_TEST_BUTTONS") {
        let list: Vec<Value> = buttons
            .iter()
            .map(|Button { text, area: a, .. }| {
                json!([text, (a.left + a.right) / 2, (a.top + a.bottom) / 2])
            })
            .collect();
        let _ = std::fs::write(file, Value::Array(list).to_string());
    }
}

/// The same for what the page says: only the tests' own build.
fn show_rows_to_the_tests(cards: &[Card]) {
    let write = |variable: &str, rows: Vec<Value>| {
        if let Ok(file) = std::env::var(variable) {
            let _ = std::fs::write(file, Value::Array(rows).to_string());
        }
    };
    let rows = || {
        cards
            .iter()
            .flat_map(|card| card.rows.iter().map(move |row| (card.heading, row)))
    };
    write(
        "MIME_TEST_HISTORY",
        rows()
            .filter_map(|(_, row)| match row {
                Row::Done {
                    when,
                    program,
                    title,
                    what,
                    problem,
                } => Some(json!([when, program, title, what, problem])),
                _ => None,
            })
            .collect(),
    );
    write(
        "MIME_TEST_ROWS",
        rows()
            .filter_map(|(heading, row)| match row {
                Row::Hint(text) | Row::Text(text, _) => Some(json!([heading, text, ""])),
                Row::Entry { name, note, .. } => Some(json!([heading, name, note])),
                _ => None,
            })
            .collect(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_list_shows_every_entry_and_why_one_is_not_used() {
        let file =
            std::env::temp_dir().join(format!("mime-settings-list-{}.json", std::process::id()));
        std::fs::write(&file, json!({
            "allow": [{"program": "notepad.exe", "title_contains": "notes.txt"}, {"program": "winword.exe"}, {"program": "cmd.exe"}],
            "project_folders": ["C:\\no-such-folder-here"],
            "project_programs": [{"program": "C:\\no-such-program.exe", "chromium": true}],
            "preview": "at_start",
        }).to_string()).unwrap();
        let safety = Safety::load(&file).unwrap();
        let found = cards(&safety);
        let _ = std::fs::remove_file(&file);
        let entries: Vec<(&str, &str, bool)> = found
            .iter()
            .filter(|card| card.heading != "Shortcut keys")
            .flat_map(|card| &card.rows)
            .filter_map(|row| match row {
                Row::Entry {
                    name,
                    note,
                    warning,
                    ..
                } => Some((name.as_str(), note.as_str(), *warning)),
                _ => None,
            })
            .collect();
        assert_eq!(entries.len(), 5);
        assert_eq!(
            entries[0],
            (
                "notepad.exe",
                "only windows with \"notes.txt\" in their title",
                false
            )
        );
        assert_eq!(entries[1], ("winword.exe", "every window", false));
        for (entry, why) in entries[2..].iter().zip([
            "it can never be allowed",
            "it doesn't exist",
            "it doesn't exist",
        ]) {
            assert!(
                entry.2 && entry.1.starts_with("Not used: ") && entry.1.contains(why),
                "{entry:?}"
            );
        }
        assert_eq!(chosen(&found), Some(1.0));
    }

    /// The tests' own build accepts faked clicks. The real one never may.
    #[test]
    fn a_click_that_windows_does_not_know_is_not_real() {
        assert_eq!(win32::real_click(), cfg!(feature = "fake-clicks-for-tests"));
    }
}
