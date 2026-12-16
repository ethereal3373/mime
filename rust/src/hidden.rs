//! hidden.rs - the invisible desktop, and starting a program on it.
//!
//! Windows can hold several "desktops"; only one is shown. Mime makes another
//! one, never shows it, and starts the agent's programs there: their windows
//! can't appear on the user's screens or take the focus, and the user's mouse
//! and keyboard don't reach them. docs/history/hidden-desktop-spike.md has the tests.
//!
//! One thing IS shared by all desktops: a program there could lock the user's
//! mouse in a box (ClipCursor). Windows gives that right, and the right to open
//! the user's normal desktop, to a "sign-in session" badge. So programs start
//! WITHOUT that badge, and everything they start lacks it too. Such programs
//! only start while the user's own account has a small entry in the permissions
//! of the "window station" (what all desktops share): `allow_bare_account`.
//! Mime adds it with the first program and removes it after the last one. It
//! doesn't include locking the mouse, needs no admin rights, and signing out
//! clears it in any case.
//!
//! Programs built on Chrome don't start without the badge (their own sandbox
//! fails). They get a weaker protection: a handle to the window station that
//! lacks the right. It covers the program itself, not always what it starts.

use std::ffi::OsString;
use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU32, Ordering};

use windows::Win32::Foundation::{
    CloseHandle, HANDLE, HANDLE_FLAG_INHERIT, HLOCAL, HWND, LPARAM, LocalFree, SetHandleInformation,
};
use windows::Win32::Security::Authorization::{
    ConvertSecurityDescriptorToStringSecurityDescriptorW, ConvertSidToStringSidW,
    ConvertStringSecurityDescriptorToSecurityDescriptorW,
};
use windows::Win32::Security::{
    CREATE_RESTRICTED_TOKEN_FLAGS, CreateRestrictedToken, DACL_SECURITY_INFORMATION,
    GetTokenInformation, GetUserObjectSecurity, PSECURITY_DESCRIPTOR, PSID, SECURITY_ATTRIBUTES,
    SID_AND_ATTRIBUTES, SetUserObjectSecurity, TOKEN_ASSIGN_PRIMARY, TOKEN_DUPLICATE, TOKEN_GROUPS,
    TOKEN_INFORMATION_CLASS, TOKEN_QUERY, TOKEN_USER, TokenGroups, TokenUser,
};
use windows::Win32::System::IO::{CreateIoCompletionPort, GetQueuedCompletionStatus, OVERLAPPED};
use windows::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    JOB_OBJECT_UILIMIT_DESKTOP, JOB_OBJECT_UILIMIT_DISPLAYSETTINGS, JOB_OBJECT_UILIMIT_EXITWINDOWS,
    JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS, JOBOBJECT_ASSOCIATE_COMPLETION_PORT,
    JOBOBJECT_BASIC_UI_RESTRICTIONS, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOBOBJECTINFOCLASS,
    JobObjectAssociateCompletionPortInformation, JobObjectBasicProcessIdList,
    JobObjectBasicUIRestrictions, JobObjectExtendedLimitInformation, QueryInformationJobObject,
    SetInformationJobObject, TerminateJobObject,
};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CloseWindowStation, CreateDesktopW, EnumDesktopWindows, GetProcessWindowStation,
    HDESK, HWINSTA, OpenWindowStationW, SetThreadDesktop,
};
use windows::Win32::System::Threading::{
    CREATE_BREAKAWAY_FROM_JOB, CREATE_NO_WINDOW, CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT,
    CreateProcessAsUserW, CreateProcessW, DeleteProcThreadAttributeList,
    EXTENDED_STARTUPINFO_PRESENT, GetCurrentProcess, GetExitCodeProcess,
    InitializeProcThreadAttributeList, LPPROC_THREAD_ATTRIBUTE_LIST, OpenProcessToken,
    PROC_THREAD_ATTRIBUTE_HANDLE_LIST, PROCESS_INFORMATION, ResumeThread, STARTF_USESTDHANDLES,
    STARTUPINFOEXW, STARTUPINFOW, TerminateProcess, UpdateProcThreadAttribute,
};
use windows::core::{BOOL, HSTRING, PCWSTR, PWSTR, w};

use crate::win32;

/// What the user's bare account needs on the window station for programs without
/// the badge to start and draw: "sign out" (0x40: every normal program has it,
/// and the job below blocks it), "read the screen" (0x200) and "read the
/// permissions" (0x20000). NOT "write attributes" (0x10), which locks the mouse.
const BARE_ACCOUNT_RIGHTS: u32 = 0x20240;
/// Every right on the window station except "write attributes".
const STATION_WITHOUT_MOUSE_LOCK: u32 = 0x2037F & !0x10;
const READ_AND_CHANGE_PERMISSIONS: u32 = 0x60000;
const GENERIC_ALL: u32 = 0x1000_0000;
const SE_GROUP_LOGON_ID: u32 = 0xC000_0000;
const ALL_PROGRAMS_ENDED: u32 = 4; // JOB_OBJECT_MSG_ACTIVE_PROCESS_ZERO

/// A Windows handle that is closed when it is no longer used.
pub struct Handle(pub HANDLE);
// SAFETY: a handle is only a number, and Windows lets any thread use it.
unsafe impl Send for Handle {} // a handle is only a number; any thread may use it
// SAFETY: as above.
unsafe impl Sync for Handle {}
impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: ours, and used by nobody after this.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

fn failed(what: &str, error: windows::core::Error) -> String {
    format!("{what} (Windows error {})", error.code().0 & 0xFFFF)
}

/// Text that Windows made for us: copy it, give Windows' copy back.
fn take_text(text: PWSTR) -> String {
    // SAFETY: Windows made this text, with a 0 at its end.
    let copy = unsafe { text.to_string() }.unwrap_or_default();
    // SAFETY: Windows made it with LocalAlloc for us, and the copy is done.
    unsafe { LocalFree(Some(HLOCAL(text.0 as *mut c_void))) };
    copy
}

/// Permissions written as text ("D:(A;;GA;;;SY)...") in Windows' own form.
struct Permissions(PSECURITY_DESCRIPTOR);
impl Permissions {
    fn from_text(text: &str) -> Result<Permissions, String> {
        let mut descriptor = PSECURITY_DESCRIPTOR::default();
        // SAFETY: the text lives until the call returns; `descriptor` is ours to free (see
        // `drop`).
        unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                &HSTRING::from(text),
                1,
                &mut descriptor,
                None,
            )
        }
        .map_err(|error| failed("can't read the permissions text", error))?;
        Ok(Permissions(descriptor))
    }
}
impl Drop for Permissions {
    fn drop(&mut self) {
        // SAFETY: made by Windows with LocalAlloc in `from_text`, and freed only here.
        unsafe { LocalFree(Some(HLOCAL(self.0.0))) };
    }
}

fn permissions_as_text(descriptor: PSECURITY_DESCRIPTOR) -> Result<String, String> {
    let mut text = PWSTR::null();
    // SAFETY: the descriptor is valid (both callers have just got it from Windows); the text is
    // freed by `take_text`.
    unsafe {
        ConvertSecurityDescriptorToStringSecurityDescriptorW(
            descriptor,
            1,
            DACL_SECURITY_INFORMATION,
            &mut text,
            None,
        )
    }
    .map_err(|error| failed("can't write the permissions as text", error))?;
    Ok(take_text(text))
}

// --- who we are ------------------------------------------------------------------------------

/// One answer about a token (a program's "passport"), in memory aligned for any struct.
fn token_information(token: HANDLE, kind: TOKEN_INFORMATION_CLASS) -> Result<Vec<u64>, String> {
    let mut size = 0u32;
    // SAFETY: without a buffer, it only says the size.
    let _ = unsafe { GetTokenInformation(token, kind, None, 0, &mut size) }; // asks only for the size
    let mut data = vec![0u64; (size as usize).div_ceil(8).max(1)];
    // SAFETY: `data` has room for `size` bytes.
    unsafe { GetTokenInformation(token, kind, Some(data.as_mut_ptr().cast()), size, &mut size) }
        .map_err(|error| failed("can't read this program's token", error))?;
    Ok(data)
}

fn sid_text(sid: PSID) -> Result<String, String> {
    let mut text = PWSTR::null();
    // SAFETY: the number is part of a token's data, which the caller still holds; the text is
    // freed by `take_text`.
    unsafe { ConvertSidToStringSidW(sid, &mut text) }
        .map_err(|error| failed("can't read an account number", error))?;
    Ok(take_text(text))
}

fn our_token() -> Result<Handle, String> {
    let mut token = HANDLE::default();
    // SAFETY: our own process, and a place for the handle.
    unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_DUPLICATE | TOKEN_QUERY | TOKEN_ASSIGN_PRIMARY,
            &mut token,
        )
    }
    .map_err(|error| failed("can't open this program's token", error))?;
    Ok(Handle(token))
}

/// The user's account number, e.g. "S-1-5-21-...".
fn account() -> Result<String, String> {
    let data = token_information(our_token()?.0, TokenUser)?;
    // SAFETY: for TokenUser, Windows filled `data` with this struct; u64 memory is aligned for it,
    // and it lives until the end.
    sid_text(unsafe { &*(data.as_ptr() as *const TOKEN_USER) }.User.Sid)
}

/// Our token minus the sign-in session badge, and the badge's number.
fn token_without_badge() -> Result<(Handle, String), String> {
    let ours = our_token()?;
    let data = token_information(ours.0, TokenGroups)?;
    let groups = data.as_ptr().cast::<TOKEN_GROUPS>();
    // The struct declares a list of ONE group, but as many follow as it says. So the list
    // is reached without a reference to the struct, which would only cover the first.
    // SAFETY: for TokenGroups, Windows filled `data` with this struct and as many groups as it
    // says; `data` lives until the end.
    let groups = unsafe {
        let first = (&raw const (*groups).Groups).cast::<SID_AND_ATTRIBUTES>();
        std::slice::from_raw_parts(first, (*groups).GroupCount as usize)
    };
    let badge = groups
        .iter()
        .find(|group| group.Attributes & SE_GROUP_LOGON_ID == SE_GROUP_LOGON_ID)
        .ok_or("this Windows session has no sign-in badge")?
        .Sid;
    let without = [SID_AND_ATTRIBUTES {
        Sid: badge,
        Attributes: 0,
    }];
    let mut token = HANDLE::default();
    // SAFETY: the token is open, and `without` points into `data`, which lives until the end.
    unsafe {
        CreateRestrictedToken(
            ours.0,
            CREATE_RESTRICTED_TOKEN_FLAGS(0),
            Some(&without),
            None,
            None,
            &mut token,
        )
    }
    .map_err(|error| failed("can't make a token without the sign-in badge", error))?;
    Ok((Handle(token), sid_text(badge)?))
}

// --- the small entry on the window station -------------------------------------------------------

fn station_permissions() -> Result<String, String> {
    let station =
        // SAFETY: asks for nothing but a handle, which must not be closed.
        unsafe { GetProcessWindowStation() }.map_err(|error| failed("no window station", error))?;
    let (wanted, mut size) = (DACL_SECURITY_INFORMATION.0, 0u32);
    // SAFETY: without a buffer, it only says the size.
    let _ = unsafe { GetUserObjectSecurity(HANDLE(station.0), &wanted, None, 0, &mut size) };
    let mut data = vec![0u64; (size as usize).div_ceil(8).max(1)];
    let descriptor = PSECURITY_DESCRIPTOR(data.as_mut_ptr().cast());
    // SAFETY: `data` has room for `size` bytes.
    unsafe {
        GetUserObjectSecurity(
            HANDLE(station.0),
            &wanted,
            Some(descriptor),
            size,
            &mut size,
        )
    }
    .map_err(|error| failed("can't read the window station's permissions", error))?;
    permissions_as_text(descriptor)
}

fn set_station_permissions(text: &str) -> Result<(), String> {
    let permissions = Permissions::from_text(text)?;
    // SAFETY: a constant name; the handle is closed below.
    let station = unsafe { OpenWindowStationW(w!("WinSta0"), false, READ_AND_CHANGE_PERMISSIONS) }
        .map_err(|error| failed("can't open the window station", error))?;
    // SAFETY: an open handle, and a descriptor that lives until the end.
    let result = unsafe {
        SetUserObjectSecurity(HANDLE(station.0), &DACL_SECURITY_INFORMATION, permissions.0)
    };
    // SAFETY: opened above, and not used after this.
    let _ = unsafe { CloseWindowStation(station) };
    result.map_err(|error| failed("can't change the window station's permissions", error))
}

/// Our entry exactly the way Windows writes it.
fn bare_account_entry() -> Result<String, String> {
    let alone = Permissions::from_text(&format!(
        "D:(A;NP;{BARE_ACCOUNT_RIGHTS:#x};;;{})",
        account()?
    ))?;
    Ok(permissions_as_text(alone.0)?
        .trim_start_matches("D:")
        .to_string())
}

/// Add the entry (if it isn't there yet).
fn allow_bare_account() -> Result<(), String> {
    let (now, entry) = (station_permissions()?, bare_account_entry()?);
    if now.contains(&entry) {
        Ok(())
    } else {
        set_station_permissions(&(now + &entry))
    }
}

/// Remove the entry, and only the entry: changes others made meanwhile stay.
/// True if there was one. Also called at start and by the watchdog, for an
/// entry left behind by a crash.
pub fn remove_bare_account() -> Result<bool, String> {
    let (now, entry) = (station_permissions()?, bare_account_entry()?);
    if !now.contains(&entry) {
        return Ok(false);
    }
    set_station_permissions(&now.replace(&entry, ""))?;
    Ok(true)
}

// --- the desktop ------------------------------------------------------------------------------------

/// The invisible desktop. It exists while at least one program runs there.
pub struct Desktop {
    handle: HDESK,
    name: String,
}
// SAFETY: like Handle: a number, which any thread may use.
unsafe impl Send for Desktop {} // like Handle
// SAFETY: as above.
unsafe impl Sync for Desktop {}

impl Desktop {
    pub fn create() -> Result<Desktop, String> {
        static COUNT: AtomicU32 = AtomicU32::new(0);
        // A new name every time: asking for a name that still exists would join
        // the OLD desktop, with its old permissions.
        let name = format!(
            "Mime-{}-{}",
            std::process::id(),
            COUNT.fetch_add(1, Ordering::SeqCst)
        );
        let (_, badge) = token_without_badge()?;
        let permissions = Permissions::from_text(&format!(
            "D:(A;;GA;;;{})(A;;GA;;;SY)(A;;GA;;;{badge})",
            account()?
        ))?;
        let attributes = SECURITY_ATTRIBUTES {
            nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
            lpSecurityDescriptor: permissions.0.0,
            bInheritHandle: BOOL(0),
        };
        // SAFETY: the name and the permissions live until the call returns.
        let handle = unsafe {
            CreateDesktopW(
                &HSTRING::from(&name),
                PCWSTR::null(),
                None,
                Default::default(),
                GENERIC_ALL,
                Some(&attributes),
            )
        }
        .map_err(|error| failed("Windows could not make the invisible desktop", error))?;
        Ok(Desktop { handle, name })
    }

    /// Do something that Windows only allows ON that desktop (taking pictures,
    /// sharing a program's key table). A short-lived helper thread goes there;
    /// Mime's other threads, and what the user sees, stay where they are.
    pub fn run<T: Send>(&self, action: impl FnOnce() -> T + Send) -> Result<T, String> {
        std::thread::scope(|scope| {
            let helper = scope.spawn(|| {
                // SAFETY: a new thread without any window, and a desktop that lives longer than it
                // (`scope`).
                unsafe { SetThreadDesktop(self.handle) }
                    .map_err(|error| failed("can't go to the invisible desktop", error))?;
                Ok(action())
            });
            helper.join().unwrap_or_else(|_| {
                Err("an action on the invisible desktop failed unexpectedly".into())
            })
        })
    }

    /// The visible top-level windows there, except the small input indicator that
    /// Windows itself adds to programs on a separate desktop ("UAC Input Indicator").
    pub fn windows(&self) -> Vec<HWND> {
        unsafe extern "system" fn collect(hwnd: HWND, list: LPARAM) -> BOOL {
            // SAFETY: `list` is the Vec below; nobody else touches it meanwhile.
            unsafe { &mut *(list.0 as *mut Vec<HWND>) }.push(hwnd);
            BOOL(1)
        }
        let mut found: Vec<HWND> = Vec::new();
        // SAFETY: `collect` gets our own list, and only during this call.
        let _ = unsafe {
            EnumDesktopWindows(
                Some(self.handle),
                Some(collect),
                LPARAM(&mut found as *mut _ as isize),
            )
        };
        found
            .retain(|&hwnd| win32::is_visible(hwnd) && !win32::class_name(hwnd).starts_with("UAC"));
        found
    }
}

impl Drop for Desktop {
    fn drop(&mut self) {
        // SAFETY: opened in `create`. No thread of ours is there any more: `run` waits for its
        // helper.
        let _ = unsafe { CloseDesktop(self.handle) };
    }
}

// --- the job: a program and everything it starts ------------------------------------------------------

/// A Windows "job". If Mime ends for ANY reason, Windows closes it and with it
/// ends every program inside.
pub struct Job {
    job: Handle,
    port: Handle,
}

impl Job {
    /// `chromium`: without the limits on screen resolution, system settings,
    /// other desktops and signing out (Chrome's own sandbox fails with them).
    fn create(chromium: bool) -> Result<Job, String> {
        let problem = |error| failed("Windows could not make the program's job", error);
        // SAFETY: no name and no permissions: nothing to point at.
        let job = Handle(unsafe { CreateJobObjectW(None, PCWSTR::null()) }.map_err(problem)?);
        let no_file = HANDLE(-1isize as *mut c_void);
        // SAFETY: this value means 'not for a file', as documented.
        let port = Handle(unsafe { CreateIoCompletionPort(no_file, None, 0, 1) }.map_err(problem)?);
        let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
        limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
        set(&job, JobObjectExtendedLimitInformation, &limits).map_err(problem)?;
        if !chromium {
            let ui = JOBOBJECT_BASIC_UI_RESTRICTIONS {
                UIRestrictionsClass: JOB_OBJECT_UILIMIT_SYSTEMPARAMETERS
                    | JOB_OBJECT_UILIMIT_DISPLAYSETTINGS
                    | JOB_OBJECT_UILIMIT_DESKTOP
                    | JOB_OBJECT_UILIMIT_EXITWINDOWS,
            };
            set(&job, JobObjectBasicUIRestrictions, &ui).map_err(problem)?;
        }
        let notify = JOBOBJECT_ASSOCIATE_COMPLETION_PORT {
            CompletionKey: std::ptr::null_mut(),
            CompletionPort: port.0,
        };
        set(&job, JobObjectAssociateCompletionPortInformation, &notify).map_err(problem)?;
        Ok(Job { job, port })
    }

    /// The process ids of everything still running in the job.
    pub fn process_ids(&self) -> Vec<u32> {
        let mut data = vec![0usize; 1 + 1024]; // two counts (32 bits each), then the ids
        let size = (data.len() * size_of::<usize>()) as u32;
        // (more than 1024 programs: Windows says so, and still gives the first ones)
        // SAFETY: `data` has room for `size` bytes, and memory for numbers of this size.
        let _ = unsafe {
            QueryInformationJobObject(
                Some(self.job.0),
                JobObjectBasicProcessIdList,
                data.as_mut_ptr().cast(),
                size,
                None,
            )
        };
        let count = (data[0] >> 32) & 0xFFFF_FFFF;
        data[1..]
            .iter()
            .take(count)
            .map(|&pid| pid as u32)
            .collect()
    }

    /// End everything in the job now.
    pub fn end(&self) {
        // SAFETY: an open job of ours.
        let _ = unsafe { TerminateJobObject(self.job.0, 1) };
    }

    /// Sleep (0% CPU) until nothing runs in the job any more.
    pub fn wait_until_empty(&self) {
        loop {
            let (mut message, mut key, mut extra) =
                (0u32, 0usize, std::ptr::null_mut::<OVERLAPPED>());
            // SAFETY: an open port, and places for its three answers. The last one is never looked
            // into.
            let told = unsafe {
                GetQueuedCompletionStatus(self.port.0, &mut message, &mut key, &mut extra, 60_000)
            }
            .is_ok();
            // (Windows doesn't promise to tell, so once a minute Mime looks itself)
            if (told && message == ALL_PROGRAMS_ENDED) || (!told && self.process_ids().is_empty()) {
                return;
            }
        }
    }
}

fn set<T>(job: &Handle, kind: JOBOBJECTINFOCLASS, value: &T) -> windows::core::Result<()> {
    // SAFETY: the callers give the struct that belongs to `kind`, and its size is taken from its
    // type.
    unsafe {
        SetInformationJobObject(
            job.0,
            kind,
            (value as *const T).cast(),
            size_of::<T>() as u32,
        )
    }
}

// --- starting a program -----------------------------------------------------------------------------------

/// One argument the way Windows programs split their command line again.
fn quoted(argument: &str) -> String {
    if !argument.is_empty() && !argument.contains([' ', '\t', '\n', '\u{b}', '"']) {
        return argument.to_string();
    }
    let mut text = String::from("\"");
    let mut slashes = 0;
    for letter in argument.chars() {
        if letter == '\\' {
            slashes += 1;
            continue;
        }
        // slashes before a quote are doubled, plus one for the quote itself
        text.push_str(&"\\".repeat(if letter == '"' {
            slashes * 2 + 1
        } else {
            slashes
        }));
        text.push(letter);
        slashes = 0;
    }
    text + &"\\".repeat(slashes * 2) + "\""
}

/// The list of handles a new program inherits: these and no others (Mime's own
/// conversation with Claude, above all, must not leak into it).
struct OnlyTheseHandles {
    memory: Vec<usize>,
    handles: Box<[HANDLE]>, // Windows keeps pointing at this list
}

impl OnlyTheseHandles {
    fn new(handles: &[HANDLE]) -> windows::core::Result<OnlyTheseHandles> {
        let mut size = 0usize;
        // SAFETY: without a list, it only says the size.
        let _ = unsafe { InitializeProcThreadAttributeList(None, 1, None, &mut size) }; // asks only for the size
        let mut memory = vec![0usize; size.div_ceil(size_of::<usize>())];
        let list = LPPROC_THREAD_ATTRIBUTE_LIST(memory.as_mut_ptr().cast());
        // SAFETY: `memory` has room for `size` bytes, and never moves (it is a Vec's heap memory).
        unsafe { InitializeProcThreadAttributeList(Some(list), 1, None, &mut size) }?;
        let only = OnlyTheseHandles {
            memory,
            handles: handles.into(),
        };
        // SAFETY: the list is ready (above). It keeps pointing at `handles`, which is boxed and
        // lives as long as the list.
        unsafe {
            UpdateProcThreadAttribute(
                list,
                0,
                PROC_THREAD_ATTRIBUTE_HANDLE_LIST as usize,
                Some(only.handles.as_ptr().cast()),
                size_of_val(&*only.handles),
                None,
                None,
            )
        }?;
        Ok(only)
    }

    fn list(&self) -> LPPROC_THREAD_ATTRIBUTE_LIST {
        LPPROC_THREAD_ATTRIBUTE_LIST(self.memory.as_ptr() as *mut c_void)
    }
}

impl Drop for OnlyTheseHandles {
    fn drop(&mut self) {
        // SAFETY: prepared in `new`, and deleted only here.
        unsafe { DeleteProcThreadAttributeList(self.list()) };
    }
}

/// The window station, opened with fewer rights than Mime has itself.
struct Station(HWINSTA);

impl Station {
    /// For a program that inherits it: it can't lock the mouse.
    fn without_mouse_lock() -> windows::core::Result<Station> {
        // SAFETY: a constant name; the handle is closed in `drop`.
        unsafe { OpenWindowStationW(w!("WinSta0"), true, STATION_WITHOUT_MOUSE_LOCK) }.map(Station)
    }
}

impl Drop for Station {
    fn drop(&mut self) {
        // SAFETY: opened in `without_mouse_lock`, and closed only here.
        let _ = unsafe { CloseWindowStation(self.0) };
    }
}

pub struct Started {
    pub job: Job,
    process: Handle,
}

impl Started {
    pub fn exit_code(&self) -> u32 {
        let mut code = 0;
        // SAFETY: an open handle and a place for the number.
        let _ = unsafe { GetExitCodeProcess(self.process.0, &mut code) };
        code
    }
}

fn command_line(program: &Path, arguments: &[String]) -> Vec<u16> {
    let mut line = quoted(&program.to_string_lossy());
    for argument in arguments {
        line.push(' ');
        line.push_str(&quoted(argument));
    }
    line.encode_utf16().chain([0]).collect()
}

/// Start a program the normal way, on the user's own desktop: as if the user had
/// double-clicked it. Only for the preview's button. It is the user's program
/// then: no limits, and Mime doesn't end it.
pub fn open_for_user(program: &Path, arguments: &[String], folder: &Path) -> Result<(), String> {
    let (name, folder) = (
        HSTRING::from(program.as_os_str()),
        HSTRING::from(folder.as_os_str()),
    );
    let info = STARTUPINFOW {
        cb: size_of::<STARTUPINFOW>() as u32,
        ..Default::default()
    };
    // It should outlive Claude Code, so it leaves Claude Code's job, if there is
    // one that lets it. It inherits none of Mime's handles.
    let start = |flags| {
        let (mut line, mut made) = (
            command_line(program, arguments),
            PROCESS_INFORMATION::default(),
        );
        // SAFETY: everything lives until the call returns, and `line` may be written to.
        unsafe {
            CreateProcessW(
                &name,
                Some(PWSTR(line.as_mut_ptr())),
                None,
                None,
                false,
                flags,
                None,
                &folder,
                &info,
                &mut made,
            )
        }
        .map(|_| (Handle(made.hProcess), Handle(made.hThread))) // (closed right away: not needed)
    };
    start(CREATE_NO_WINDOW | CREATE_BREAKAWAY_FROM_JOB)
        .or_else(|_| start(CREATE_NO_WINDOW))
        .map(|_| ())
        .map_err(|error| failed("Windows could not start the program", error))
}

/// What to start, all checked already (projects.rs).
pub struct Order<'a> {
    pub program: &'a Path,
    pub arguments: &'a [String],
    pub folder: &'a Path,
    pub chromium: bool,
    /// One more environment variable for it.
    pub variable: Option<(&'static str, PathBuf)>,
    /// They become the program's stdin, and its stdout and stderr.
    pub input: HANDLE,
    pub output: HANDLE,
}

/// Mime's own environment variables plus one, the way CreateProcess wants them:
/// "NAME=value", each with a 0 after it and another 0 at the end, sorted by name.
fn environment(variable: &(&'static str, PathBuf)) -> Vec<u16> {
    let mut all: Vec<(String, OsString)> = std::env::vars_os()
        .map(|(name, value)| (name.to_string_lossy().into_owned(), value))
        .collect();
    all.retain(|(name, _)| !name.eq_ignore_ascii_case(variable.0));
    all.push((variable.0.into(), variable.1.clone().into_os_string()));
    all.sort_by_key(|(name, _)| name.to_uppercase());
    let mut block = Vec::new();
    for (name, value) in all {
        block.extend(
            name.encode_utf16()
                .chain(['=' as u16])
                .chain(value.encode_wide())
                .chain([0]),
        );
    }
    block.push(0);
    block
}

/// Start a program on the desktop. For programs without the badge this first
/// adds the entry on the window station; the caller removes it after the last one.
pub fn start(desktop: &Desktop, order: &Order) -> Result<Started, String> {
    let problem = |error| failed("Windows could not start the program", error);
    let job = Job::create(order.chromium)?;
    let station = if order.chromium {
        Some(Station::without_mouse_lock().map_err(problem)?)
    } else {
        allow_bare_account()?;
        None
    };
    let mut handles = vec![order.input, order.output];
    for &handle in &handles {
        // SAFETY: open handles; the caller keeps them.
        unsafe { SetHandleInformation(handle, HANDLE_FLAG_INHERIT.0, HANDLE_FLAG_INHERIT) }
            .map_err(problem)?;
    }
    handles.extend(station.as_ref().map(|station| HANDLE(station.0.0)));
    let only = OnlyTheseHandles::new(&handles).map_err(problem)?;
    let token = match order.chromium {
        true => None,
        false => Some(token_without_badge()?.0),
    };
    let made = create_suspended(desktop, order, &only, token.as_ref()).map_err(problem)?;
    let (process, thread) = (Handle(made.hProcess), Handle(made.hThread));
    // It runs only once it is inside the job.
    // SAFETY: both are open and ours.
    if let Err(error) = unsafe { AssignProcessToJobObject(job.job.0, process.0) } {
        // SAFETY: the process is ours, and has not begun to run.
        let _ = unsafe { TerminateProcess(process.0, 1) };
        return Err(problem(error));
    }
    // SAFETY: the first thread of that process, which we hold.
    unsafe { ResumeThread(thread.0) };
    Ok(Started { job, process })
}

/// The program, stopped before its first step. `token`: None = our own.
fn create_suspended(
    desktop: &Desktop,
    order: &Order,
    only: &OnlyTheseHandles,
    token: Option<&Handle>,
) -> windows::core::Result<PROCESS_INFORMATION> {
    // Windows reads all of these during the call, and may write into the first two.
    let mut line = command_line(order.program, order.arguments);
    let mut desktop_name: Vec<u16> = desktop.name.encode_utf16().chain([0]).collect();
    let variables = order.variable.as_ref().map(environment);
    let program = HSTRING::from(order.program.as_os_str());
    let folder = HSTRING::from(order.folder.as_os_str());
    let info = STARTUPINFOEXW {
        StartupInfo: STARTUPINFOW {
            cb: size_of::<STARTUPINFOEXW>() as u32,
            lpDesktop: PWSTR(desktop_name.as_mut_ptr()),
            dwFlags: STARTF_USESTDHANDLES,
            hStdInput: order.input,
            hStdOutput: order.output,
            hStdError: order.output,
            ..Default::default()
        },
        lpAttributeList: only.list(),
    };
    let flags = CREATE_SUSPENDED
        | CREATE_NO_WINDOW
        | EXTENDED_STARTUPINFO_PRESENT
        | CREATE_UNICODE_ENVIRONMENT;
    let mut made = PROCESS_INFORMATION::default();
    // SAFETY: everything it points to is a variable of this function or of the caller, and lives
    // until the call returns. The two texts it may write to are ours, each with a 0 at its end.
    unsafe {
        CreateProcessAsUserW(
            token.map(|token| token.0),
            &program,
            Some(PWSTR(line.as_mut_ptr())),
            None,
            None,
            true,
            flags,
            variables.as_ref().map(|block| block.as_ptr().cast()),
            &folder,
            std::ptr::from_ref(&info).cast(),
            &mut made,
        )
    }?;
    Ok(made)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arguments_are_quoted_the_windows_way() {
        assert_eq!(quoted("plain"), "plain");
        assert_eq!(quoted(""), "\"\"");
        assert_eq!(quoted("two words"), "\"two words\"");
        assert_eq!(quoted(r"C:\my game\"), "\"C:\\my game\\\\\"");
        assert_eq!(quoted(r#"say "hi""#), r#""say \"hi\"""#);
        assert_eq!(quoted(r#"a\"b"#), r#""a\\\"b""#);
    }

    #[test]
    fn the_permission_entry_comes_and_goes() {
        let before = station_permissions().unwrap();
        let entry = bare_account_entry().unwrap();
        assert!(
            !before.contains(&entry),
            "an entry was already there (is another Mime running programs?)"
        );
        allow_bare_account().unwrap();
        allow_bare_account().unwrap(); // twice: still only one entry
        let during = station_permissions().unwrap();
        let removed = remove_bare_account();
        assert_eq!(during, before.clone() + &entry);
        assert!(removed.unwrap());
        assert_eq!(station_permissions().unwrap(), before, "exactly as before");
        assert!(!remove_bare_account().unwrap());
    }

    /// Windows itself must split our command lines into exactly the arguments we meant.
    #[test]
    fn windows_reads_back_every_command_line() {
        use windows::Win32::UI::Shell::CommandLineToArgvW;
        const PIECES: &[&str] = &[
            "a", " ", "\t", "\"", "\\", "\\\\", "\n", "é", "😀", "--x=", "%PATH%", "&", "^", "'",
        ];
        let mut random = crate::nonsense::Random::new(15);
        for _ in 0..20_000 {
            let arguments: Vec<String> = (0..random.below(4))
                .map(|_| random.text(PIECES, 7))
                .collect();
            let line = command_line(Path::new(r"C:\my games\a.exe"), &arguments);
            let mut count = 0;
            // SAFETY: the line has a 0 at its end; what comes back is freed below, once.
            let found: Vec<String> = unsafe {
                let list = CommandLineToArgvW(PCWSTR(line.as_ptr()), &mut count);
                let texts = std::slice::from_raw_parts(list, count as usize);
                let found = texts.iter().map(|text| text.to_string().unwrap()).collect();
                LocalFree(Some(HLOCAL(list.cast())));
                found
            };
            assert_eq!(found[0], r"C:\my games\a.exe");
            assert_eq!(found[1..], arguments);
        }
    }
}
