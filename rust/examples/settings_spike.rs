//! settings_spike.rs - step 1 of docs/settings-window-plan.md: a small window
//! to try the risky parts of the settings window. Not part of Mime.
//!
//!   1. Does a real click count, and a faked one not?
//!   2. Does Windows' folder dialog work from a window that never takes the
//!      focus, and what does Mime's own focus check (guard.rs) say then?
//!   3. Does only a real click on "Allow" accept the chosen folder?
//!
//! Start: settings_spike.exe <file for the results>. It changes nothing on the
//! PC: the chosen folder is only shown. It closes by itself after an hour.

#![allow(dead_code)] // only a part of win32.rs and guard.rs is used here

#[path = "../src/guard.rs"]
mod guard;
#[path = "../src/win32.rs"]
mod win32;

use std::cell::RefCell;
use std::io::Write;
use std::sync::OnceLock;
use std::time::Duration;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::{CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext};
use windows::Win32::UI::Input::{GetCurrentInputMessageSource, IMO_HARDWARE, INPUT_MESSAGE_SOURCE};
use windows::Win32::UI::Shell::{FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, SIGDN_FILESYSPATH};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

static RESULTS: OnceLock<String> = OnceLock::new();
const BUTTONS: [&str; 3] = ["1. Click me once", "2. Choose a folder...", "3. Allow this folder"];

struct State {
    said: String,
    chosen: Option<String>,
}

thread_local! {
    static STATE: RefCell<State> = RefCell::new(State { said: "Press the buttons from top to bottom.".into(), chosen: None });
}

fn log(line: &str) {
    if let Some(Ok(mut file)) = RESULTS.get().map(|path| std::fs::OpenOptions::new().create(true).append(true).open(path)) {
        let _ = writeln!(file, "{line}");
    }
}

/// The program in front now: only its name, never a window title.
fn front() -> String {
    win32::process_name(win32::process_id(unsafe { GetForegroundWindow() }))
}

fn button(number: usize) -> RECT {
    let top = 20 + number as i32 * 60;
    RECT { left: 20, top, right: 300, bottom: top + 44 }
}

fn say(hwnd: HWND, text: String) {
    STATE.with(|state| state.borrow_mut().said = text);
    let _ = unsafe { InvalidateRect(Some(hwnd), None, true) };
}

/// Windows' own "choose a folder" dialog. None: cancelled.
fn choose_folder(owner: HWND) -> windows::core::Result<String> {
    unsafe {
        let dialog: IFileOpenDialog = CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(dialog.GetOptions()? | FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM)?;
        dialog.SetTitle(w!("Mime test: choose any folder"))?;
        dialog.Show(Some(owner))?;
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let text = name.to_string().unwrap_or_default();
        CoTaskMemFree(Some(name.0 as *const _));
        Ok(text)
    }
}

fn clicked(hwnd: HWND, number: usize) {
    let mut source = INPUT_MESSAGE_SOURCE::default();
    let known = unsafe { GetCurrentInputMessageSource(&mut source) }.is_ok();
    let real = known && source.originId == IMO_HARDWARE;
    log(&format!("button {} device {} origin {} real {real} front {}", number + 1, source.deviceType.0, source.originId.0, front()));
    if !real {
        say(hwnd, "A faked click was ignored. Press the buttons from top to bottom.".into());
        return;
    }
    match number {
        0 => say(hwnd, "Your click counted. Now button 2.".into()),
        1 => {
            // Mime's focus check, as if Claude worked in another program meanwhile.
            let other = win32::process_id(unsafe { GetShellWindow() });
            let watcher = std::thread::spawn(move || guard::watch(other, || std::thread::sleep(Duration::from_secs(3))));
            let before = front();
            std::thread::spawn(|| {
                std::thread::sleep(Duration::from_secs(2));
                log(&format!("dialog open, front {}", front()));
            });
            let answer = choose_folder(hwnd);
            std::thread::spawn(move || {
                let said = watcher.join().ok().and_then(Result::ok).map(|(_, report)| report.summary());
                log(&format!("focus check: {}", said.unwrap_or_else(|| "did not run".into())));
            });
            match answer {
                Ok(folder) => {
                    // only how the folder looks is written down, not its name
                    let real = std::path::Path::new(&folder).is_dir();
                    log(&format!("folder chosen: exists {real}, full path {}; front before {before}, after {}",
                                 std::path::Path::new(&folder).is_absolute(), front()));
                    STATE.with(|state| state.borrow_mut().chosen = Some(folder.clone()));
                    say(hwnd, format!("Chosen, not allowed yet: {folder}\nNow button 3."));
                }
                Err(error) => {
                    log(&format!("no folder: {:#x}", error.code().0));
                    say(hwnd, "No folder was chosen. Press button 2 again.".into());
                }
            }
        }
        _ => {
            let chosen = STATE.with(|state| state.borrow().chosen.clone());
            log(&format!("allow: {}", if chosen.is_some() { "accepted" } else { "nothing chosen yet" }));
            say(hwnd, match chosen {
                Some(_) => "All done, thank you! You can close this window.".into(),
                None => "First choose a folder with button 2.".into(),
            });
        }
    }
}

fn paint(hwnd: HWND) {
    unsafe {
        let mut job = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut job);
        let mut area = RECT::default();
        let _ = GetClientRect(hwnd, &mut area);
        let (back, blue) = (CreateSolidBrush(COLORREF(0x0020_2020)), CreateSolidBrush(COLORREF(0x00A0_6020)));
        FillRect(dc, &area, back);
        let font = CreateFontW(-16, 0, 0, 0, 600, 0, 0, 0, DEFAULT_CHARSET, OUT_DEFAULT_PRECIS, CLIP_DEFAULT_PRECIS,
                               CLEARTYPE_QUALITY, 0, w!("Segoe UI"));
        let old = SelectObject(dc, font.into());
        SetBkMode(dc, TRANSPARENT);
        SetTextColor(dc, COLORREF(0x00FF_FFFF));
        for (number, text) in BUTTONS.iter().enumerate() {
            let mut place = button(number);
            FillRect(dc, &place, blue);
            DrawTextW(dc, &mut text.encode_utf16().collect::<Vec<_>>(), &mut place, DT_CENTER | DT_VCENTER | DT_SINGLELINE);
        }
        let said = STATE.with(|state| state.borrow().said.clone());
        let mut place = RECT { left: 20, top: 205, right: area.right - 20, bottom: area.bottom };
        DrawTextW(dc, &mut said.encode_utf16().collect::<Vec<_>>(), &mut place, DT_WORDBREAK | DT_NOPREFIX | DT_EDITCONTROL);
        SelectObject(dc, old);
        let _ = DeleteObject(font.into());
        let _ = DeleteObject(back.into());
        let _ = DeleteObject(blue.into());
        let _ = EndPaint(hwnd, &job);
    }
}

unsafe extern "system" fn on_message(hwnd: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    match message {
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        WM_MOUSEACTIVATE => LRESULT(MA_NOACTIVATE as isize), // a click must not take the focus
        WM_LBUTTONDOWN => {
            let (x, y) = ((lparam.0 & 0xFFFF) as i16 as i32, ((lparam.0 >> 16) & 0xFFFF) as i16 as i32);
            let hit = (0..BUTTONS.len()).find(|number| {
                let place = button(*number);
                place.left <= x && x < place.right && place.top <= y && y < place.bottom
            });
            if let Some(number) = hit {
                clicked(hwnd, number);
            }
            LRESULT(0)
        }
        WM_TIMER => {
            let _ = unsafe { DestroyWindow(hwnd) };
            LRESULT(0)
        }
        WM_DESTROY => {
            log("closed");
            unsafe { PostQuitMessage(0) };
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
}

fn main() {
    let _ = RESULTS.set(std::env::args().nth(1).expect("settings_spike.exe <file for the results>"));
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let instance = GetModuleHandleW(None).unwrap_or_default();
        let class = WNDCLASSW {
            lpfnWndProc: Some(on_message),
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: w!("MimeSettingsSpike"),
            ..Default::default()
        };
        RegisterClassW(&class);
        let before = front();
        let Ok(hwnd) = CreateWindowExW(WS_EX_NOACTIVATE | WS_EX_APPWINDOW | WS_EX_TOPMOST, w!("MimeSettingsSpike"), w!("Mime test window"),
                                       WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU, 200, 200, 480, 360, None, None, Some(instance.into()), None)
        else {
            return;
        };
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        SetTimer(Some(hwnd), 1, 3_600_000, None);
        log(&format!("window {} front before {before}, after {}", hwnd.0 as isize, front()));
        let mut message = MSG::default();
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}
