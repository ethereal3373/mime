//! settings_window.rs - Mime's settings, for the USER (docs/settings-window-plan.md).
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
//! Like the preview, it opens without the keyboard focus and never takes it.
//! While it is closed, the window and its thread are gone completely.

use std::cell::RefCell;
use std::sync::atomic::{AtomicIsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

use serde_json::{Map, Value, json};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW,
    CreateSolidBrush, DEFAULT_CHARSET, DRAW_TEXT_FORMAT, DT_CENTER, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX,
    DT_PATH_ELLIPSIS, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, HDC,
    HFONT, InvalidateRect, OUT_DEFAULT_PRECIS, PAINTSTRUCT, SRCCOPY, SelectObject, SetBkMode, SetTextColor, TRANSPARENT,
};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::SetScrollInfo;
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DispatchMessageW, GetClientRect, GetMessageW, GetScrollInfo, IDC_ARROW, LoadCursorW,
    MA_NOACTIVATE, MSG, PostQuitMessage, RegisterClassW, SB_BOTTOM, SB_LINEDOWN, SB_LINEUP, SB_PAGEDOWN, SB_PAGEUP,
    SB_THUMBTRACK, SB_TOP, SB_VERT, SCROLLBAR_COMMAND, SCROLLINFO, SIF_ALL, SIF_PAGE, SIF_POS, SIF_RANGE, SPI_GETWORKAREA,
    SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SWP_NOMOVE, SWP_NOSIZE, SWP_NOZORDER, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SetTimer,
    SetWindowPos, ShowWindow, SystemParametersInfoW, TranslateMessage, WM_CLOSE, WM_DESTROY, WM_DPICHANGED, WM_ERASEBKGND,
    WM_LBUTTONDOWN, WM_MOUSEACTIVATE, WM_MOUSEWHEEL, WM_PAINT, WM_SIZE, WM_TIMER, WM_VSCROLL, WNDCLASSW, WS_EX_APPWINDOW,
    WS_EX_NOACTIVATE, WS_OVERLAPPEDWINDOW, WS_VSCROLL,
};
use windows::core::w;

use crate::pick::{self, Kind};
use crate::programs::Programs;
use crate::safety::{self, Safety, Settings, Stop};
use crate::settings::{self, Change, List};
use crate::win32;

// Sizes in pixels on a screen without scaling; `scaled` adapts them.
const SIZE: (i32, i32) = (640, 690);
const EDGE: i32 = 18;
const FOOT: i32 = 46; // the strip at the bottom
const BUTTON_HEIGHT: i32 = 28;
const LOOK_AGAIN_MS: u32 = 1000; // Ctrl+Alt+F11 may change the list

// colours are 0x00BBGGRR
const BACKGROUND: u32 = 0x0020_2020;
const STRIP: u32 = 0x0030_3030;
const GREY: u32 = 0x0050_5050;
const BLUE: u32 = 0x00A0_6020;
const WHITE: u32 = 0x00FF_FFFF;
const SOFT: u32 = 0x00B8_B8B8;
const WARN: u32 = 0x0060_B8FF;

// --- what is shown --------------------------------------------------------------------------

/// What a button does.
#[derive(Clone, Debug, PartialEq)]
enum Action {
    Change(Change),
    /// Take back a window allowed with Ctrl+Alt+F11.
    Forget(isize),
    /// Show the open windows to choose from.
    OpenWindows,
    /// Let Claude go on after the user's stop.
    Resume,
    /// Windows' dialog for a project folder or a program.
    Ask(Kind),
    Back,
}

type Buttons = Vec<(&'static str, Action)>;

#[derive(Clone, Debug, PartialEq)]
enum Line {
    Heading(&'static str),
    Hint(String),
    /// A longer text, up to three rows.
    Text(String, u32),
    /// Its buttons stand at the right end.
    Entry { name: String, note: String, warning: bool, buttons: Buttons },
    /// Buttons of their own, from the left.
    Buttons(Buttons),
    /// The preview: (text, what it sets, chosen now)
    Choice(Vec<(&'static str, &'static str, bool)>),
}

/// The first lines while Mime is stopped.
fn stopped_lines(why: Stop) -> Vec<Line> {
    let text = |text: &str| Line::Text(text.into(), SOFT);
    match why {
        Stop::No => Vec::new(),
        Stop::ByUser => vec![
            Line::Heading("Mime is stopped"),
            text("You pressed stop. Claude can do nothing with Mime until you resume. Programs that ran hidden have ended, and moved \
                  windows are back."),
            Line::Buttons(vec![("Resume", Action::Resume)]),
        ],
        Stop::ByGuard => vec![
            Line::Heading("Mime stopped itself"),
            text("An action broke one of Mime's rules, so it stopped everything. Claude was told which one. This can't be resumed: \
                  restart Claude Code to go on."),
        ],
        Stop::NoStopKey => vec![
            Line::Heading("Mime is stopped"),
            text("Another program uses Mime's stop key, Ctrl+Alt+F12, and without it Mime does nothing. Close that program or give it \
                  another key, then restart Claude Code."),
        ],
    }
}

/// The whole list, from the settings that count now.
fn lines(safety: &Safety) -> Vec<Line> {
    if let Some(error) = &safety.settings().unreadable {
        return vec![Line::Heading("The settings file can't be read"), Line::Hint(format!("Nothing is allowed. {error}"))];
    }
    let data = safety::parse(&safety.settings_text()).unwrap_or_default();
    let shown = |list: List| -> Vec<Line> {
        let entries = data.get(list.key()).and_then(Value::as_array).cloned().unwrap_or_default();
        entries.into_iter().map(|entry| {
            let (name, note) = describe(list, &entry);
            let problem = problem_of(list, &entry, &name);
            Line::Entry {
                name,
                warning: problem.is_some(),
                note: problem.unwrap_or(note),
                buttons: vec![("Remove", Action::Change(Change::Remove(list, entry)))],
            }
        }).collect()
    };
    let section = |heading: &'static str, mut entries: Vec<Line>, nothing: &str, add: (&'static str, Action)| {
        if entries.is_empty() {
            entries.push(Line::Hint(nothing.into()));
        }
        entries.insert(0, Line::Heading(heading));
        entries.push(Line::Buttons(vec![add]));
        entries
    };
    let mut apps = shown(List::Apps);
    apps.extend(safety.hotkey_windows().into_iter().map(|(number, program)| Line::Entry {
        name: program,
        note: format!("until Claude Code restarts, only the window \"{}\"", win32::window_text(win32::window_of(number as i64))),
        warning: false,
        buttons: vec![("Remove", Action::Forget(number))],
    }));
    let mut all = stopped_lines(safety.why_stopped());
    all.extend(section("Apps Claude may use", apps, "None. (Ctrl+Alt+F11 allows just the window in front.)",
                          ("+ Allow an open window...", Action::OpenWindows)));
    all.extend(section("Project folders: programs in them may run, hidden", shown(List::Folders), "None.",
                       ("+ Add a folder...", Action::Ask(Kind::Folder))));
    all.extend(section("Programs from elsewhere those projects need", shown(List::Programs), "None.",
                       ("+ Add a program...", Action::Ask(Kind::Program))));
    let now = data.get("preview").and_then(Value::as_str).unwrap_or("when_used").to_lowercase();
    all.push(Line::Heading("The preview opens"));
    all.push(Line::Choice(
        [("When used", "when_used"), ("At the start", "at_start"), ("Only by Ctrl+Alt+F10", "hotkey_only")]
            .map(|(text, mode)| (text, mode, now == mode)).to_vec(),
    ));
    all
}

/// The page to choose an open window. A snapshot: nothing moves under the mouse.
fn window_page(safety: &Safety) -> Vec<Line> {
    let mut page = vec![Line::Heading("Which app may Claude use?")];
    let windows = pick::open_windows(safety);
    if windows.is_empty() {
        page.push(Line::Text("There is no open window that could be allowed. Open the app first, then come back. Terminals, File Explorer, \
                              password managers, apps from the Microsoft Store and some others can never be allowed.".into(), SOFT));
    }
    for window in windows {
        let add = |title: &str| Action::Change(Change::Add(List::Apps, json!({"program": window.program, "title_contains": title})));
        let name = window.program.rsplit('\\').next().unwrap_or_default();
        page.push(Line::Entry {
            note: format!("{name}{}", if window.look_only { " - Claude can look at it, but not click or type" } else { "" }),
            warning: false,
            buttons: vec![("Only this title", add(&window.title)), ("All its windows", add(""))],
            name: window.title,
        });
    }
    page.push(Line::Buttons(vec![("Back", Action::Back)]));
    page
}

/// The page after Windows' dialog: what was chosen, and what allowing it means.
fn confirm_page(kind: Kind, path: String) -> Vec<Line> {
    let chrome = kind == Kind::Program && pick::is_built_on_chrome(std::path::Path::new(&path));
    let (heading, list, entry, meaning) = match kind {
        Kind::Folder => ("Allow this project folder?", List::Folders, json!(path),
                         "Claude may start programs in this folder and in every folder inside it. You won't see their windows, but like \
                          any program they can read and change your files and use the internet."),
        Kind::Program if chrome => ("Allow this program?", List::Programs, json!({"program": path, "chromium": true}),
                                    "Claude may start it for your projects. It is built on Chrome, so it runs with a weaker protection: \
                                     it could reach programs on your own desktop."),
        Kind::Program => ("Allow this program?", List::Programs, json!(path),
                          "Claude may start it for your projects. You won't see its window, but like any program it can read and change \
                           your files and use the internet."),
    };
    let mut page = vec![Line::Heading(heading), Line::Hint(path.clone())];
    match problem_of(list, &entry, &path) {
        Some(problem) => {
            page.push(Line::Text(problem.replace("Not used: ", "This can't be allowed: "), WARN));
            page.push(Line::Buttons(vec![("Back", Action::Back)]));
        }
        None => {
            page.push(Line::Text(meaning.into(), SOFT));
            page.push(Line::Buttons(vec![("Allow", Action::Change(Change::Add(list, entry))), ("Back", Action::Back)]));
        }
    }
    page
}

/// (name, what it means) of one entry in the file.
fn describe(list: List, entry: &Value) -> (String, String) {
    let text = |key: &str| entry.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
    let path = || entry.as_str().unwrap_or_default().to_string();
    match list {
        List::Apps => {
            let title = text("title_contains");
            let note = if title.is_empty() { "every window".into() } else { format!("only windows with \"{title}\" in their title") };
            (text("program"), note)
        }
        List::Folders => (path(), "with every folder inside it".into()),
        List::Programs if entry.is_object() => {
            let weaker = entry.get("chromium").and_then(Value::as_bool).unwrap_or(false);
            (text("program"), if weaker { "built on Chrome: runs with a weaker protection" } else { "only this exact program" }.into())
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
    let short = problem.replace("the project folder ", "").replace("the project program ", "").replace(name, "it");
    Some(format!("Not used: {short}"))
}

/// The height of a line, in unscaled pixels.
fn height_of(line: &Line) -> i32 {
    match line {
        Line::Heading(_) => 44,
        Line::Hint(_) => 28,
        Line::Text(..) => 70,
        Line::Entry { .. } => 48,
        Line::Buttons(_) => 42,
        Line::Choice(_) => 40,
    }
}

/// The width of a button, in unscaled pixels.
fn width_of(button: &str) -> i32 {
    match button.len() {
        ..10 => 84,
        10..17 => 112,
        _ => 190,
    }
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
        let _ = unsafe { SetWindowPos(hwnd, None, 0, 0, 0, 0, SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE) };
        return;
    }
    let Some((safety, programs)) = SETUP.get().cloned() else { return };
    let (ready, opened) = std::sync::mpsc::channel();
    let started = std::thread::Builder::new().name("settings".into()).spawn(move || run(safety, programs, ready));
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

struct State {
    safety: Arc<Safety>,
    programs: Arc<Programs>,
    lines: Vec<Line>,
    /// The list is shown; else one of the other pages, which don't change.
    on_list: bool,
    /// The buttons exactly as they were last drawn: a click means what the user saw.
    buttons: Vec<(RECT, Action)>,
    scroll: i32,
    /// What came of the last click, and whether it worked.
    said: Option<(String, bool)>,
    dpi: i32,
    font: HFONT,
    bold: HFONT,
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

    fn make_fonts(&mut self) {
        self.drop_fonts();
        let font = |size: i32, weight: i32| unsafe {
            CreateFontW(-self.scaled(size), 0, 0, 0, weight, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                        CLEARTYPE_QUALITY, 0, w!("Segoe UI"))
        };
        (self.font, self.bold) = (font(14, 400), font(15, 600));
    }

    fn drop_fonts(&mut self) {
        for font in [&mut self.font, &mut self.bold] {
            if !font.is_invalid() {
                let _ = unsafe { DeleteObject((*font).into()) };
            }
            *font = HFONT::default();
        }
    }

    fn content_height(&self) -> i32 {
        self.lines.iter().map(|line| self.scaled(height_of(line))).sum::<i32>() + self.scaled(EDGE)
    }

    fn turn_to(&mut self, page: Vec<Line>) {
        (self.lines, self.on_list, self.scroll, self.said) = (page, false, 0, None);
    }

    /// Read the settings again. True if something changed.
    fn look_again(&mut self) -> bool {
        if !self.on_list {
            return false;
        }
        let now = lines(&self.safety);
        let changed = now != self.lines;
        self.lines = now;
        changed
    }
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
        let Ok(hwnd) = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_APPWINDOW, w!("MimeSettings"), w!("Mime settings"),
                                       WS_OVERLAPPEDWINDOW | WS_VSCROLL, 0, 0, SIZE.0, SIZE.1, None, None,
                                       Some(instance.into()), None)
        else {
            let _ = ready.send(());
            return;
        };
        let mut state = State {
            lines: lines(&safety),
            on_list: true,
            safety,
            programs,
            buttons: Vec::new(),
            scroll: 0,
            said: None,
            dpi: GetDpiForWindow(hwnd).max(96) as i32,
            font: HFONT::default(),
            bold: HFONT::default(),
        };
        state.make_fonts();
        // in the middle of the main screen's free area
        let mut work = RECT::default();
        let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut work as *mut RECT as *mut _),
                                      SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0));
        let width = state.scaled(SIZE.0).min(work.right - work.left);
        let height = state.scaled(SIZE.1).min(work.bottom - work.top);
        STATE.with(|place| *place.borrow_mut() = Some(state));
        let _ = SetWindowPos(hwnd, None, (work.left + work.right - width) / 2, (work.top + work.bottom - height) / 2,
                             width, height, SWP_NOACTIVATE | SWP_NOZORDER);
        WINDOW.store(hwnd.0 as isize, Ordering::SeqCst);
        set_scroll_bar(hwnd);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE); // show, but don't take the focus
        SetTimer(Some(hwnd), 1, LOOK_AGAIN_MS, None);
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
    let (_, height) = client_size(hwnd);
    let info = with_state(|state| {
        let page = (height - state.scaled(FOOT)).max(1);
        let content = state.content_height();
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
        let on = |b: &RECT| b.left <= x && x < b.right && b.top <= y && y < b.bottom;
        let action = state.buttons.iter().find(|(button, _)| on(button))?.1.clone();
        Some((action, Arc::clone(&state.safety), Arc::clone(&state.programs)))
    });
    let Some(Some((action, safety, programs))) = hit else { return };
    let said = match &action {
        Action::Change(change) => match settings::change(&safety, &programs, change) {
            Ok(()) if matches!(change, Change::Preview(_)) => ("Saved.".to_string(), true),
            Ok(()) if matches!(change, Change::Add(..)) => ("Added. It counts from now on.".to_string(), true),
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
            with_state(|state| state.turn_to(page));
            return set_scroll_bar(hwnd);
        }
        Action::Ask(kind) => match pick::ask(hwnd, *kind) {
            Ok(Some(path)) => {
                let page = confirm_page(*kind, path);
                with_state(|state| state.turn_to(page));
                return set_scroll_bar(hwnd);
            }
            Ok(None) => ("Nothing was chosen.".to_string(), true),
            Err(error) => (error, false),
        },
        Action::Resume => match safety.resume() {
            Ok(()) => ("Resumed. Claude can go on.".to_string(), true),
            Err(error) => (error, false),
        },
        Action::Back => ("Nothing was changed.".to_string(), true),
    };
    with_state(|state| {
        if !state.on_list {
            (state.on_list, state.scroll) = (true, 0);
        }
        state.said = Some(said);
        state.look_again();
    });
    set_scroll_bar(hwnd);
}

unsafe extern "system" fn window_procedure(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1), // we paint everything: no flicker
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize), // a click must not take the focus
        WM_LBUTTONDOWN => {
            if win32::real_click() {
                clicked(hwnd, (lparam.0 & 0xFFFF) as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as i16 as i32);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            if with_state(State::look_again) == Some(true) {
                set_scroll_bar(hwnd);
            }
            LRESULT(0)
        }
        WM_SIZE => {
            set_scroll_bar(hwnd);
            LRESULT(0)
        }
        WM_MOUSEWHEEL => {
            let turned = ((wparam.0 >> 16) & 0xFFFF) as i16 as i32;
            scroll_to(hwnd, |state| state.scroll - turned * state.scaled(96) / win32::WHEEL_DELTA);
            LRESULT(0)
        }
        WM_VSCROLL => {
            let mut info = SCROLLINFO { cbSize: size_of::<SCROLLINFO>() as u32, fMask: SIF_ALL, ..Default::default() };
            let _ = unsafe { GetScrollInfo(hwnd, SB_VERT, &mut info) };
            scroll_to(hwnd, |state| match SCROLLBAR_COMMAND((wparam.0 & 0xFFFF) as i32) {
                SB_LINEUP => state.scroll - state.scaled(32),
                SB_LINEDOWN => state.scroll + state.scaled(32),
                SB_PAGEUP => state.scroll - info.nPage as i32,
                SB_PAGEDOWN => state.scroll + info.nPage as i32,
                SB_THUMBTRACK => info.nTrackPos,
                SB_TOP => 0,
                SB_BOTTOM => info.nMax,
                _ => state.scroll,
            });
            LRESULT(0)
        }
        WM_DPICHANGED => {
            // moved to a screen with another scaling: Windows suggests the new place
            with_state(|state| {
                state.dpi = ((wparam.0 & 0xFFFF) as i32).max(96);
                state.make_fonts();
            });
            let place = unsafe { *(lparam.0 as *const RECT) };
            let _ = unsafe {
                SetWindowPos(hwnd, None, place.left, place.top, place.right - place.left, place.bottom - place.top,
                             SWP_NOACTIVATE | SWP_NOZORDER)
            };
            LRESULT(0)
        }
        WM_DESTROY => {
            WINDOW.store(0, Ordering::SeqCst);
            with_state(State::drop_fonts);
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

// --- drawing ------------------------------------------------------------------------------------

fn fill(dc: HDC, area: &RECT, color: u32) {
    unsafe {
        let brush = CreateSolidBrush(COLORREF(color));
        FillRect(dc, area, brush);
        let _ = DeleteObject(brush.into());
    }
}

fn draw_text(dc: HDC, text: &str, mut area: RECT, color: u32, format: DRAW_TEXT_FORMAT) {
    let mut text: Vec<u16> = text.encode_utf16().collect();
    if !text.is_empty() {
        unsafe {
            SetTextColor(dc, COLORREF(color));
            DrawTextW(dc, &mut text, &mut area, format | DT_NOPREFIX);
        }
    }
}

fn paint(hwnd: HWND) {
    let (width, height) = client_size(hwnd);
    with_state(|state| unsafe {
        let mut job = PAINTSTRUCT::default();
        let window_dc = BeginPaint(hwnd, &mut job);
        if width > 0 && height > 0 {
            // Draw into an invisible buffer first, then copy it in one go (no flicker).
            let dc = CreateCompatibleDC(Some(window_dc));
            let bitmap = CreateCompatibleBitmap(window_dc, width, height);
            let old_bitmap = SelectObject(dc, bitmap.into());
            let old_font = SelectObject(dc, state.font.into());
            SetBkMode(dc, TRANSPARENT);
            draw(state, dc, width, height);
            let _ = BitBlt(window_dc, 0, 0, width, height, Some(dc), 0, 0, SRCCOPY);
            SelectObject(dc, old_font);
            SelectObject(dc, old_bitmap);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
        }
        let _ = EndPaint(hwnd, &job);
    });
}

fn draw(state: &mut State, dc: HDC, width: i32, height: i32) {
    let one_line = DT_LEFT | DT_VCENTER | DT_SINGLELINE;
    let in_button = DT_CENTER | DT_VCENTER | DT_SINGLELINE;
    let dpi = state.dpi;
    let s = |length: i32| length * dpi / 96;
    let foot = height - s(FOOT);
    let mut buttons: Vec<(RECT, Action)> = Vec::new();
    // One button at `left`; gives where it ends.
    let mut press = |text: &str, action: &Action, left: i32, top: i32| {
        let button = RECT { left, top, right: left + s(width_of(text)), bottom: top + s(BUTTON_HEIGHT) };
        fill(dc, &button, if ["Allow", "Resume"].contains(&text) { BLUE } else { GREY });
        draw_text(dc, text, button, WHITE, in_button);
        buttons.push((button, action.clone()));
        button.right
    };
    fill(dc, &RECT { left: 0, top: 0, right: width, bottom: height }, BACKGROUND);
    let mut top = -state.scroll;
    for line in &state.lines {
        let bottom = top + s(height_of(line));
        let row = RECT { left: s(EDGE), top, right: width - s(EDGE), bottom };
        match line {
            Line::Heading(text) => {
                unsafe { SelectObject(dc, state.bold.into()) };
                draw_text(dc, text, RECT { top: top + s(14), ..row }, WHITE, one_line | DT_END_ELLIPSIS);
                unsafe { SelectObject(dc, state.font.into()) };
            }
            Line::Hint(text) => draw_text(dc, text, row, SOFT, one_line | DT_END_ELLIPSIS),
            Line::Text(text, color) => draw_text(dc, text, RECT { top: top + s(6), ..row }, *color, DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS),
            Line::Buttons(row_buttons) => {
                let mut left = row.left;
                for (text, action) in row_buttons {
                    left = press(text, action, left, top + s(7)) + s(8);
                }
            }
            Line::Entry { name, note, warning, buttons: row_buttons } => {
                let gaps = s(8) * (row_buttons.len() as i32 - 1);
                let mut left = row.right - gaps - row_buttons.iter().map(|(text, _)| s(width_of(text))).sum::<i32>();
                let text = RECT { right: left - s(12), ..row };
                for (text, action) in row_buttons {
                    left = press(text, action, left, top + s(8)) + s(8);
                }
                let middle = top + s(24);
                let shorten = if name.contains('\\') { DT_PATH_ELLIPSIS } else { DT_END_ELLIPSIS };
                draw_text(dc, name, RECT { top: top + s(3), bottom: middle, ..text }, WHITE, one_line | shorten);
                draw_text(dc, note, RECT { top: middle, bottom: bottom - s(3), ..text }, if *warning { WARN } else { SOFT },
                          one_line | DT_END_ELLIPSIS);
            }
            Line::Choice(_) => {} // below: its buttons are wider and one is marked
        }
        top = bottom;
    }
    let mut top = -state.scroll;
    for line in &state.lines {
        if let Line::Choice(choices) = line {
            let each = (width - 2 * s(EDGE)) / choices.len().max(1) as i32;
            for (number, (text, mode, chosen)) in choices.iter().enumerate() {
                let left = s(EDGE) + number as i32 * each;
                let button = RECT { left, top: top + s(4), right: left + each - s(8), bottom: top + s(34) };
                fill(dc, &button, if *chosen { BLUE } else { GREY });
                draw_text(dc, text, button, WHITE, in_button);
                buttons.push((button, Action::Change(Change::Preview(mode))));
            }
        }
        top += s(height_of(line));
    }
    // The strip at the bottom covers what is scrolled behind it, buttons too.
    fill(dc, &RECT { left: 0, top: foot, right: width, bottom: height }, STRIP);
    for (button, _) in &mut buttons {
        button.bottom = button.bottom.min(foot);
    }
    buttons.retain(|(button, _)| button.top < button.bottom && button.bottom > 0);
    state.buttons = buttons;
    let place = RECT { left: s(EDGE), top: foot + s(4), right: width - s(EDGE), bottom: height - s(3) };
    match &state.said {
        Some((text, true)) => draw_text(dc, text, place, WHITE, one_line | DT_END_ELLIPSIS),
        Some((text, false)) => draw_text(dc, text, place, WARN, DT_LEFT | DT_WORDBREAK | DT_END_ELLIPSIS),
        None => draw_text(dc, "Only your own clicks count here. Claude can't use this window.", place, SOFT,
                          one_line | DT_END_ELLIPSIS),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn the_list_shows_every_entry_and_why_one_is_not_used() {
        let file = std::env::temp_dir().join(format!("mime-settings-list-{}.json", std::process::id()));
        std::fs::write(&file, json!({
            "allow": [{"program": "notepad.exe", "title_contains": "notes.txt"}, {"program": "winword.exe"}, {"program": "cmd.exe"}],
            "project_folders": ["C:\\no-such-folder-here"],
            "project_programs": [{"program": "C:\\no-such-program.exe", "chromium": true}],
            "preview": "at_start",
        }).to_string()).unwrap();
        let safety = Safety::load(&file).unwrap();
        let found = lines(&safety);
        let _ = std::fs::remove_file(&file);
        let entries: Vec<(&str, &str, bool)> = found.iter().filter_map(|line| match line {
            Line::Entry { name, note, warning, .. } => Some((name.as_str(), note.as_str(), *warning)),
            _ => None,
        }).collect();
        assert_eq!(entries.len(), 5);
        assert_eq!(entries[0], ("notepad.exe", "only windows with \"notes.txt\" in their title", false));
        assert_eq!(entries[1], ("winword.exe", "every window", false));
        for (entry, why) in entries[2..].iter().zip(["it can never be allowed", "it doesn't exist", "it doesn't exist"]) {
            assert!(entry.2 && entry.1.starts_with("Not used: ") && entry.1.contains(why), "{entry:?}");
        }
        assert!(matches!(found.last(), Some(Line::Choice(choices)) if choices.iter().map(|c| c.2).eq([false, true, false])));
    }

    /// The tests' own build accepts faked clicks. The real one never may.
    #[test]
    fn a_click_that_windows_does_not_know_is_not_real() {
        assert_eq!(win32::real_click(), cfg!(feature = "fake-clicks-for-tests"));
    }
}
