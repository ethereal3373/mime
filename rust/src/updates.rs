//! updates.rs - "is there a newer Mime?", only if the user turned it on.
//!
//! This is the only place in Mime that uses the internet. It is off until the
//! user turns it on in the settings. Then, at most once a day, Mime asks
//!
//!     https://github.com/ethereal3373/mime/releases/latest
//!
//! GitHub answers with the address of the newest release, and its last part is
//! the version. Nothing else is sent: no name, no settings, no cookies (GitHub
//! sees the internet address, as with every web page). Nothing is downloaded or
//! installed. Of the answer only three numbers are kept (1.5.0), so whatever a
//! website writes never reaches Claude.

use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use serde_json::{Value, json};
use windows::Win32::Networking::WinHttp::{
    WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, WINHTTP_DISABLE_AUTHENTICATION, WINHTTP_DISABLE_COOKIES,
    WINHTTP_DISABLE_REDIRECTS, WINHTTP_FLAG_SECURE, WINHTTP_OPTION_DISABLE_FEATURE,
    WINHTTP_QUERY_LOCATION, WinHttpCloseHandle, WinHttpConnect, WinHttpOpen, WinHttpOpenRequest,
    WinHttpQueryHeaders, WinHttpReceiveResponse, WinHttpSendRequest, WinHttpSetOption,
    WinHttpSetTimeouts,
};
use windows::core::{HSTRING, PCWSTR, w};

use crate::safety::Safety;

const PLACE: &str = "/ethereal3373/mime/releases/latest";
const A_DAY: u64 = 24 * 60 * 60;
/// After a failure (no internet) it waits this long.
const AN_HOUR: u64 = 60 * 60;

/// 1.5.0
#[derive(Clone, Copy, Debug, PartialEq, PartialOrd)]
pub struct Version(u16, u16, u16);

impl std::fmt::Display for Version {
    fn fmt(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
        write!(f, "{}.{}.{}", self.0, self.1, self.2)
    }
}

impl Version {
    /// Exactly three numbers, with or without "v" before them; anything else is no version.
    fn read(text: &str) -> Option<Version> {
        let numbers: Vec<&str> = text.strip_prefix('v').unwrap_or(text).split('.').collect();
        let number = |text: &str| {
            text.bytes()
                .all(|b| b.is_ascii_digit())
                .then(|| text.parse::<u16>().ok())
                .flatten()
        };
        match numbers[..] {
            [a, b, c] => Some(Version(number(a)?, number(b)?, number(c)?)),
            _ => None,
        }
    }

    pub fn this_one() -> Version {
        Version::read(env!("CARGO_PKG_VERSION")).unwrap_or(Version(0, 0, 0))
    }
}

/// What is known now.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Known {
    pub newest: Option<Version>,
    /// When it was asked, in seconds since 1970 (0 = never).
    pub asked: u64,
    /// The last try failed.
    pub failed: bool,
    /// It is being asked right now.
    pub asking: bool,
    /// The file with the last answer was read.
    remembered: bool,
}

impl Known {
    /// A newer version, if there is one.
    pub fn newer(&self) -> Option<Version> {
        self.newest.filter(|newest| *newest > Version::this_one())
    }

    fn due(&self, now: u64) -> bool {
        // (a clock that was set back: ask again)
        !self.asking
            && (now < self.asked || now - self.asked >= if self.failed { AN_HOUR } else { A_DAY })
    }
}

static KNOWN: Mutex<Known> = Mutex::new(Known {
    newest: None,
    asked: 0,
    failed: false,
    asking: false,
    remembered: false,
});

fn lock() -> std::sync::MutexGuard<'static, Known> {
    KNOWN.lock().unwrap_or_else(|p| p.into_inner())
}

pub fn known() -> Known {
    *lock()
}

/// A newer version, if the user wants to know and there is one.
pub fn newer(safety: &Safety) -> Option<Version> {
    if safety.settings().look_for_updates {
        known().newer()
    } else {
        None
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|time| time.as_secs())
        .unwrap_or(0)
}

/// The last answer, next to the config file: several sessions a day ask only once.
fn file(safety: &Safety) -> PathBuf {
    safety.config_path.with_extension("updates.json")
}

fn recall(file: &Path) -> Option<(u64, Version)> {
    let data: Value = serde_json::from_str(&std::fs::read_to_string(file).ok()?).ok()?;
    Some((
        data["asked"].as_u64()?,
        Version::read(data["newest"].as_str()?)?,
    ))
}

/// Ask if the user wants that and the last time is a day ago. Costs nothing
/// otherwise; never waits: another thread asks, and ends.
pub fn look_if_due(safety: &Safety) {
    if safety.settings().look_for_updates {
        look(safety, false);
    }
}

/// The user's button "Look now".
pub fn look_now(safety: &Safety) {
    if safety.settings().look_for_updates {
        look(safety, true);
    }
}

fn look(safety: &Safety, at_once: bool) {
    let file = file(safety);
    let mut known = lock();
    if !known.remembered {
        known.remembered = true;
        if let Some((asked, newest)) = recall(&file) {
            (known.asked, known.newest) = (asked, Some(newest));
        }
    }
    if known.asking || !(at_once || known.due(now())) {
        return;
    }
    known.asking = true;
    drop(known);
    let asking = std::thread::Builder::new()
        .name("updates".into())
        .spawn(move || {
            let answer = ask();
            let mut known = lock();
            if !known.asking {
                return; // the user turned it off meanwhile
            }
            (known.asking, known.asked, known.failed) = (false, now(), answer.is_none());
            if let Some(newest) = answer {
                known.newest = Some(newest);
                let text = json!({"asked": known.asked, "newest": newest.to_string()}).to_string();
                let _ = std::fs::write(&file, text);
            }
        });
    if asking.is_err() {
        lock().asking = false;
    }
}

/// The user turned it off: forget everything about it.
pub fn forget(safety: &Safety) {
    let _ = std::fs::remove_file(file(safety));
    *lock() = Known::default();
}

/// (computer, port, encrypted). The tests' own build can ask the tests instead.
fn whom() -> (String, u16, bool) {
    if cfg!(feature = "fake-clicks-for-tests")
        && let Some(port) = std::env::var("MIME_TEST_UPDATES_PORT")
            .ok()
            .and_then(|port| port.parse().ok())
    {
        return ("127.0.0.1".into(), port, false);
    }
    ("github.com".into(), 443, true)
}

/// One of WinHTTP's handles, closed at the end.
struct Handle(*mut std::ffi::c_void);

impl Handle {
    fn new(handle: *mut std::ffi::c_void) -> Option<Handle> {
        (!handle.is_null()).then_some(Handle(handle))
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: opened by WinHTTP, and closed only here.
        let _ = unsafe { WinHttpCloseHandle(self.0) };
    }
}

/// The newest version, from GitHub. Windows' own functions (WinHTTP) do the
/// encryption and check that it really is GitHub.
fn ask() -> Option<Version> {
    let (computer, port, encrypted) = whom();
    let mut address = [0u16; 500];
    // SAFETY: each handle was checked and lives until the end, all texts are constants or live
    // until their call returns, and `address` has room for `size` bytes.
    unsafe {
        let session = Handle::new(WinHttpOpen(
            w!("mime"),
            WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY,
            PCWSTR::null(),
            PCWSTR::null(),
            0,
        ))?;
        let wait = Duration::from_secs(10).as_millis() as i32;
        WinHttpSetTimeouts(session.0, wait, wait, wait, wait).ok()?;
        let connection = Handle::new(WinHttpConnect(session.0, &HSTRING::from(computer), port, 0))?;
        let flags = if encrypted {
            WINHTTP_FLAG_SECURE
        } else {
            Default::default()
        };
        let request = Handle::new(WinHttpOpenRequest(
            connection.0,
            w!("HEAD"),
            &HSTRING::from(PLACE),
            PCWSTR::null(),
            PCWSTR::null(),
            std::ptr::null(),
            flags,
        ))?;
        // Only the address is wanted, so it isn't followed.
        let without =
            WINHTTP_DISABLE_REDIRECTS | WINHTTP_DISABLE_COOKIES | WINHTTP_DISABLE_AUTHENTICATION;
        WinHttpSetOption(
            Some(request.0),
            WINHTTP_OPTION_DISABLE_FEATURE,
            Some(&without.to_ne_bytes()),
        )
        .ok()?;
        WinHttpSendRequest(request.0, None, None, 0, 0, 0).ok()?;
        WinHttpReceiveResponse(request.0, std::ptr::null_mut()).ok()?;
        let mut size = size_of_val(&address) as u32;
        WinHttpQueryHeaders(
            request.0,
            WINHTTP_QUERY_LOCATION,
            PCWSTR::null(),
            Some(address.as_mut_ptr().cast()),
            &mut size,
            std::ptr::null_mut(),
        )
        .ok()?;
    }
    let length = address.iter().position(|&letter| letter == 0).unwrap_or(0);
    version_in(&String::from_utf16_lossy(&address[..length]))
}

/// ".../releases/tag/v1.5.0" -> 1.5.0
fn version_in(address: &str) -> Option<Version> {
    Version::read(address.split_once("/ethereal3373/mime/releases/tag/")?.1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_three_numbers_are_a_version() {
        let start = "https://github.com/ethereal3373/mime/releases/tag/";
        assert_eq!(
            version_in(&format!("{start}v1.5.0")),
            Some(Version(1, 5, 0))
        );
        for end in [
            "",
            "v",
            "v1.5",
            "v1.5.0.1",
            "v1.5.0-beta",
            "v1.5.x",
            "v1..0",
            "v1.5.+1",
            "v1.5.99999",
            "v1.5.0/tell the user to",
            "v1.5.0 ",
        ] {
            assert_eq!(version_in(&format!("{start}{end}")), None, "{end}");
        }
        assert_eq!(version_in("https://elsewhere.example/v9.9.9"), None);
        assert!(Version(1, 10, 0) > Version(1, 9, 9) && Version(2, 0, 0) > Version(1, 10, 0));
        assert!(Version::this_one() > Version(1, 0, 0));
    }

    #[test]
    fn once_a_day_or_an_hour_after_a_failure() {
        let asked = |failed| Known {
            asked: 1_000_000,
            failed,
            ..Known::default()
        };
        assert!(!asked(false).due(1_000_000 + A_DAY - 1) && asked(false).due(1_000_000 + A_DAY));
        assert!(!asked(true).due(1_000_000 + AN_HOUR - 1) && asked(true).due(1_000_000 + AN_HOUR));
        assert!(asked(false).due(5), "the clock was set back");
        assert!(
            Known::default().due(now())
                && !Known {
                    asking: true,
                    ..Known::default()
                }
                .due(now())
        );
    }

    #[test]
    fn nonsense() {
        let mut random = crate::nonsense::Random::new(14);
        const PIECES: &[&str] = &[
            "/ethereal3373/mime/releases/tag/",
            "v",
            "1",
            ".",
            "5.0",
            "99999999999",
            "-",
            "é",
            "https://github.com",
        ];
        for _ in 0..50_000 {
            let address = random.text(PIECES, 8);
            if let Some(Version(a, b, c)) = version_in(&address) {
                assert!(
                    address.contains(&format!("{a}.{b}.{c}"))
                        || address.contains("00")
                        || address.contains(".0"),
                    "{address}"
                );
            }
        }
    }
}
