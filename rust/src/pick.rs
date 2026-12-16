//! pick.rs - what the user can choose from in the settings window: their open
//! windows, and a folder or program in Windows' own dialog.
//!
//! Nothing is allowed here. settings_window.rs shows what was chosen, and it
//! only counts after a real click in Mime's own window: another program could
//! fill in a Windows dialog.

use std::path::Path;

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, CoCreateInstance, CoInitializeEx,
    CoTaskMemFree, CoUninitialize,
};
use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
use windows::Win32::UI::Shell::{
    FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog,
    SIGDN_FILESYSPATH,
};
use windows::Win32::UI::WindowsAndMessaging::{
    GWL_EXSTYLE, GetForegroundWindow, GetWindowLongW, SetForegroundWindow, WS_EX_TOOLWINDOW,
};
use windows::core::w;

use crate::actions::CHROMIUM_CLASSES;
use crate::safety::{self, Safety};
use crate::win32;

/// The frame around apps from the Microsoft Store. A rule for it would allow
/// all of them at once, so it is not offered.
const STORE_FRAME: &str = "applicationframehost.exe";

pub struct OpenWindow {
    pub title: String,
    /// What a rule for it names: the full path, or just the file name.
    pub program: String,
    /// Built on Chrome: Claude can look at it, but not click or type.
    pub look_only: bool,
}

/// The user's open windows that could be allowed and aren't yet, front to back.
pub fn open_windows(safety: &Safety) -> Vec<OpenWindow> {
    win32::top_level_windows()
        .into_iter()
        .filter(|&hwnd| !safety.knows(hwnd))
        .filter_map(offer)
        .collect()
}

fn offer(hwnd: HWND) -> Option<OpenWindow> {
    let title = win32::window_text(hwnd);
    let path = win32::process_path(win32::process_id(hwnd));
    let name = path.rsplit('\\').next().unwrap_or_default().to_lowercase();
    // SAFETY: only a window handle; Windows checks it.
    let tool = unsafe { GetWindowLongW(hwnd, GWL_EXSTYLE) } as u32 & WS_EX_TOOLWINDOW.0 != 0;
    let never = safety::is_blocked_program(&name)
        || name == STORE_FRAME
        || safety::is_mimes_own(hwnd)
        || safety::is_office_risky(hwnd)
        || safety::has_file_browser(hwnd)
        || safety::blocked_inner_program(hwnd).is_some();
    if title.trim().is_empty() || tool || never || is_cloaked(hwnd) || !only_for_this_test(&title) {
        return None;
    }
    let look_only = CHROMIUM_CLASSES.contains(&win32::class_name(hwnd).as_str());
    Some(OpenWindow {
        title,
        program: program_for_rule(&path),
        look_only,
    })
}

/// Windows keeps some windows invisible although they count as open (apps that
/// sleep, other virtual desktops): the user wouldn't know what they are.
fn is_cloaked(hwnd: HWND) -> bool {
    let mut cloaked = 0u32;
    // SAFETY: this attribute is the 4 bytes of `cloaked`.
    let asked = unsafe {
        DwmGetWindowAttribute(
            hwnd,
            DWMWA_CLOAKED,
            (&mut cloaked as *mut u32).cast(),
            size_of::<u32>() as u32,
        )
    };
    asked.is_ok() && cloaked != 0
}

/// The full path, so that no other program with the same name counts. But if a
/// folder in it carries a version ("app-1.2.3"), the next update would change the
/// path and end the permission: then just the file name.
fn program_for_rule(path: &str) -> String {
    let (folders, name) = path.rsplit_once('\\').unwrap_or(("", path));
    let has_version = |folder: &str| {
        let text = folder.as_bytes();
        text.windows(3)
            .any(|three| three[0].is_ascii_digit() && three[1] == b'.' && three[2].is_ascii_digit())
    };
    if folders.split('\\').any(has_version) {
        name.to_string()
    } else {
        path.to_string()
    }
}

/// Is this program built on Chrome (Electron too)? They ship Chrome's start-up
/// file, next to the program or one folder further in. It then needs the
/// "chromium" mark to run on the invisible desktop (hidden.rs).
pub fn is_built_on_chrome(program: &Path) -> bool {
    let has = |folder: &Path| {
        ["v8_context_snapshot.bin", "snapshot_blob.bin"]
            .iter()
            .any(|file| folder.join(file).is_file())
    };
    let Some(folder) = program.parent() else {
        return false;
    };
    has(folder)
        || std::fs::read_dir(folder).is_ok_and(|inside| {
            inside.flatten().take(500).any(|entry| {
                entry.file_type().is_ok_and(|kind| kind.is_dir()) && has(&entry.path())
            })
        })
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Folder,
    Program,
}

/// Windows' own dialog. Ok(None): the user cancelled. This is the one moment
/// Mime has the keyboard: the user just asked for it. Afterwards the program
/// that was in front is in front again.
pub fn ask(owner: HWND, kind: Kind) -> Result<Option<String>, String> {
    if cfg!(feature = "fake-clicks-for-tests")
        && let Ok(answer) = std::env::var(if kind == Kind::Folder {
            "MIME_TEST_FOLDER"
        } else {
            "MIME_TEST_PROGRAM"
        })
    {
        return Ok((!answer.is_empty()).then_some(answer));
    }
    // SAFETY: nothing but numbers go in and out.
    let before = unsafe { GetForegroundWindow() };
    // SAFETY: undone below, on the same thread.
    let started = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }.is_ok();
    let answer = show_dialog(owner, kind);
    if started {
        // SAFETY: belongs to the successful CoInitializeEx above; the dialog is gone.
        unsafe { CoUninitialize() };
    }
    // SAFETY: nothing but numbers go in and out.
    let front = unsafe { GetForegroundWindow() };
    let left_with_us = front.0.is_null() || win32::process_id(front) == std::process::id();
    if left_with_us && win32::is_window(before) && win32::process_id(before) != std::process::id() {
        // SAFETY: only a window handle; Windows checks it.
        let _ = unsafe { SetForegroundWindow(before) };
    }
    const CANCELLED: i32 = 0x8007_04C7_u32 as i32;
    match answer {
        Ok(path) => Ok(Some(path)),
        Err(error) if error.code().0 == CANCELLED => Ok(None),
        Err(error) => Err(format!("Windows could not open its dialog: {error}")),
    }
}

fn show_dialog(owner: HWND, kind: Kind) -> windows::core::Result<String> {
    // SAFETY: COM is started on this thread (by `ask`), all texts are constants, and the chosen
    // path is ours to free once it is copied.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        let options = dialog.GetOptions()? | FOS_FORCEFILESYSTEM | FOS_FILEMUSTEXIST;
        match kind {
            Kind::Folder => {
                dialog.SetOptions(options | FOS_PICKFOLDERS)?;
                dialog.SetTitle(w!("Mime: choose a project folder"))?;
            }
            Kind::Program => {
                dialog.SetOptions(options)?;
                dialog.SetTitle(w!("Mime: choose a program"))?;
                dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                    pszName: w!("Programs"),
                    pszSpec: w!("*.exe"),
                }])?;
            }
        }
        dialog.Show(Some(owner))?;
        let name = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
        let path = name.to_string().unwrap_or_default();
        CoTaskMemFree(Some(name.0 as *const _));
        Ok(path)
    }
}

/// In the tests' own build: only windows with this text in their title are
/// offered, so a test never gets to see the user's windows.
fn only_for_this_test(title: &str) -> bool {
    !cfg!(feature = "fake-clicks-for-tests")
        || std::env::var("MIME_TEST_TITLES").is_ok_and(|text| title.contains(&text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_rule_survives_updates() {
        for (path, rule) in [
            (
                r"C:\Windows\System32\mspaint.exe",
                r"C:\Windows\System32\mspaint.exe",
            ),
            (
                r"C:\Program Files\Microsoft Office\root\Office16\WINWORD.EXE",
                r"C:\Program Files\Microsoft Office\root\Office16\WINWORD.EXE",
            ),
            (
                r"C:\Program Files\WindowsApps\Microsoft.WindowsNotepad_11.2510.14.0_x64__8wekyb3d8bbwe\Notepad\Notepad.exe",
                "Notepad.exe",
            ),
            (
                r"C:\Users\me\AppData\Local\App\app-1.2.3\App.exe",
                "App.exe",
            ),
            (
                r"C:\Godot\Godot_v4.7.2-stable_win64.exe",
                r"C:\Godot\Godot_v4.7.2-stable_win64.exe",
            ),
        ] {
            assert_eq!(program_for_rule(path), rule);
        }
    }

    #[test]
    fn programs_built_on_chrome_are_recognised() {
        let base = std::env::temp_dir().join(format!("mime-pick-{}", std::process::id()));
        let app = base.join("App").join("app.exe");
        std::fs::create_dir_all(base.join("App").join("1.2.3")).unwrap();
        assert!(!is_built_on_chrome(&app));
        std::fs::write(
            base.join("App")
                .join("1.2.3")
                .join("v8_context_snapshot.bin"),
            "",
        )
        .unwrap();
        assert!(
            is_built_on_chrome(&app),
            "one folder further in, like Chrome itself"
        );
        assert!(!is_built_on_chrome(Path::new(
            r"C:\Windows\System32\mspaint.exe"
        )));
        std::fs::remove_dir_all(&base).unwrap();
    }
}
