//! programs.rs - the programs the agent started on the invisible desktop:
//! start, list, stop. hidden.rs does the Windows part; projects.rs decides
//! what may be started.
//!
//! Everything ends when the agent says so, on the stop key, when Claude Code
//! closes, and (by Windows itself) if Mime crashes. When the last program has
//! ended, Mime also removes the invisible desktop and the small permission.

use std::collections::VecDeque;
use std::io::Read;
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use serde_json::{Value, json};
use windows::Win32::Foundation::{HANDLE, HWND};

use crate::handed;
use crate::hidden::{self, Desktop, Order, Started};
use crate::projects::Launch;
use crate::win32;

/// More at once is probably a mistake (a program started again and again).
const MOST_RUNNING: usize = 8;
/// Ended programs stay in the list for a while, so the agent can see why.
const ENDED_REMEMBERED: usize = 10;
/// Only the last part of what a program prints is kept, in memory.
const OUTPUT_KEPT: usize = 8000;
const WM_CLOSE: u32 = 0x0010;

struct Program {
    id: u64,
    name: String,
    folder: String,
    chromium: bool,
    /// For the user's own copy ("Open on my screen").
    launch: Launch,
    play_arguments: Vec<String>,
    started: Instant,
    /// None once the program and everything it started have ended.
    running: Option<Arc<Started>>,
    exit_code: Option<u32>,
    ended_by: &'static str,
    output: Arc<Mutex<VecDeque<u8>>>,
}

#[derive(Default)]
struct State {
    last_id: u64,
    /// Shared with an action that is under way: it goes when both let go.
    desktop: Option<Arc<Desktop>>,
    programs: Vec<Program>,
}

/// A program for the preview.
pub struct Shown {
    pub id: u64,
    pub name: String,
    pub desktop: Arc<Desktop>,
    pub windows: Vec<i64>,
}

#[derive(Default)]
pub struct Programs {
    state: Mutex<State>,
}

impl Programs {
    fn state(&self) -> MutexGuard<'_, State> {
        self.state
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// Start a program; gives its number. `refused` is asked while nothing else
    /// can start or stop programs, so none slips through as the user stops Mime
    /// or removes its folder.
    pub fn start(
        self: &Arc<Self>,
        launch: &Launch,
        arguments: &[String],
        play_arguments: &[String],
        refused: impl Fn() -> Option<String>,
    ) -> Result<u64, String> {
        let mut state = self.state();
        if let Some(why) = refused() {
            return Err(why);
        }
        if state
            .programs
            .iter()
            .filter(|program| program.running.is_some())
            .count()
            >= MOST_RUNNING
        {
            return Err(format!(
                "{MOST_RUNNING} programs are already running. Stop one first (stop_program)."
            ));
        }
        let result = self.start_now(&mut state, launch, arguments, play_arguments);
        if result.is_err() {
            state.tidy_up(); // if nothing runs: no desktop and no permission left behind
        }
        result
    }

    fn start_now(
        self: &Arc<Self>,
        state: &mut State,
        launch: &Launch,
        arguments: &[String],
        play_arguments: &[String],
    ) -> Result<u64, String> {
        if state.desktop.is_none() {
            state.desktop = Some(Arc::new(Desktop::create()?));
        }
        let desktop = state.desktop.as_ref().expect("made above");
        let (reader, writer) = std::io::pipe().map_err(|error| error.to_string())?;
        let nothing = std::fs::File::open("NUL").map_err(|error| error.to_string())?;
        let started = Arc::new(hidden::start(
            desktop,
            &Order {
                program: &launch.program,
                arguments,
                folder: &launch.folder,
                chromium: launch.chromium,
                variable: handed::variable(),
                input: HANDLE(nothing.as_raw_handle()),
                output: HANDLE(writer.as_raw_handle()),
            },
        )?);
        drop(writer); // now only the program holds it: reading ends when it does

        state.last_id += 1;
        let id = state.last_id;
        if let Err(error) = self.watch_for_end(id, Arc::clone(&started)) {
            started.job.end();
            return Err(error.to_string());
        }
        let output = keep_output(reader);

        // (Should it have ended already, `ended` waits for us to let go of the state.)
        state.programs.push(Program {
            id,
            name: name_of(&launch.program),
            folder: launch.folder.display().to_string(),
            chromium: launch.chromium,
            launch: launch.clone(),
            play_arguments: play_arguments.to_vec(),
            started: Instant::now(),
            running: Some(started),
            exit_code: None,
            ended_by: "itself",
            output,
        });
        Ok(id)
    }

    /// A thread that waits (0% CPU) until the program and all it started have ended.
    fn watch_for_end(self: &Arc<Self>, id: u64, started: Arc<Started>) -> std::io::Result<()> {
        let programs = Arc::clone(self);
        let thread = std::thread::Builder::new()
            .name("program end".into())
            .stack_size(64 * 1024);
        thread.spawn(move || {
            started.job.wait_until_empty();
            programs.ended(id, &started);
        })?;
        Ok(())
    }

    /// Nothing of program `id` runs any more.
    fn ended(&self, id: u64, started: &Started) {
        let mut state = self.state();
        if let Some(program) = state.programs.iter_mut().find(|program| program.id == id) {
            program.exit_code = Some(started.exit_code());
            program.running = None;
        }
        let ended = state
            .programs
            .iter()
            .filter(|program| program.running.is_none())
            .count();
        let mut forget = ended.saturating_sub(ENDED_REMEMBERED); // the oldest come first
        state.programs.retain(|program| {
            let old = program.running.is_none() && forget > 0;
            forget -= usize::from(old);
            !old
        });
        state.tidy_up();
    }

    fn running(&self, id: u64) -> Option<Arc<Started>> {
        self.state()
            .programs
            .iter()
            .find(|program| program.id == id)
            .and_then(|program| program.running.clone())
    }

    pub fn process_ids(&self, id: u64) -> Vec<u32> {
        self.running(id)
            .map(|started| started.job.process_ids())
            .unwrap_or_default()
    }

    /// The desktop a window is on, if it is a visible window of a program that
    /// runs here. Anything else (the user's windows above all): None.
    /// Also says which program's it is.
    pub fn desktop_of(&self, hwnd: HWND) -> Option<(Arc<Desktop>, u64)> {
        let state = self.state();
        let desktop = state
            .desktop
            .as_ref()
            .filter(|desktop| desktop.windows().contains(&hwnd))?;
        let pid = win32::process_id(hwnd);
        let owner = state.programs.iter().find(|program| {
            program
                .running
                .as_ref()
                .is_some_and(|started| started.job.process_ids().contains(&pid))
        })?;
        Some((Arc::clone(desktop), owner.id))
    }

    pub fn any_running(&self) -> bool {
        self.state()
            .programs
            .iter()
            .any(|program| program.running.is_some())
    }

    /// What the preview can show: program `wanted`, or else the newest one that
    /// has a window. Its windows are numbers (window_ids), front to back.
    pub fn to_show(&self, wanted: u64) -> Option<Shown> {
        let state = self.state();
        let desktop = state.desktop.as_ref()?;
        let mut candidates: Vec<&Program> = state
            .programs
            .iter()
            .rev()
            .filter(|program| program.running.is_some())
            .collect();
        candidates.sort_by_key(|program| program.id != wanted); // (the others stay newest first)
        candidates.into_iter().find_map(|program| {
            let windows: Vec<i64> = state
                .windows(program.id)
                .into_iter()
                .map(win32::id_of)
                .collect();
            (!windows.is_empty()).then(|| Shown {
                id: program.id,
                name: program.name.clone(),
                desktop: Arc::clone(desktop),
                windows,
            })
        })
    }

    /// Wait until the program shows a window with a title or has ended, at most
    /// `limit` (games often open the window first and name it a moment later).
    pub fn wait_for_window(&self, id: u64, limit: Duration) {
        let until = Instant::now() + limit;
        let named = || {
            self.state()
                .windows(id)
                .into_iter()
                .any(|hwnd| !win32::window_text(hwnd).is_empty())
        };
        while Instant::now() < until && self.running(id).is_some() && !named() {
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    /// The user pressed "Open on my screen": start a copy of their own there. A
    /// window can't move from one desktop to another, so it starts from the
    /// beginning, next to the hidden one. Only the preview calls this; there is no
    /// tool for it.
    pub fn open_for_user(&self, id: u64) -> Result<(), String> {
        let (launch, arguments) = {
            let state = self.state();
            let program = state
                .programs
                .iter()
                .find(|program| program.id == id)
                .ok_or("The program is gone.")?;
            (program.launch.clone(), program.play_arguments.clone())
        };
        if launch.chromium {
            // Such a program would only tell the hidden one to open another window.
            self.end(id, "the user, who opened it on their own screen")?;
        }
        hidden::open_for_user(&launch.program, &arguments, &launch.folder)
    }

    /// True once program `id` (or every program) has ended.
    fn wait_for_end(&self, id: Option<u64>, limit: Duration) -> bool {
        let until = Instant::now() + limit;
        loop {
            let runs = self
                .state()
                .programs
                .iter()
                .any(|p| p.running.is_some() && id.is_none_or(|id| p.id == id));
            if !runs || Instant::now() >= until {
                return !runs;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    /// Ask the program's windows to close, give it 2 seconds, then end it and
    /// everything it started.
    pub fn stop(&self, id: u64) -> Result<String, String> {
        self.end(id, "stop_program")
    }

    fn end(&self, id: u64, by: &'static str) -> Result<String, String> {
        let had_windows = {
            let mut state = self.state();
            let windows = state.windows(id);
            let program = state
                .programs
                .iter_mut()
                .find(|program| program.id == id)
                .ok_or_else(|| {
                    format!("There is no program {id}. list_programs shows the ones you started.")
                })?;
            if program.running.is_none() {
                return Ok("It had already ended.".into());
            }
            program.ended_by = by;
            for hwnd in &windows {
                let _ = win32::post_message(*hwnd, WM_CLOSE, 0, 0);
            }
            !windows.is_empty()
        };
        if had_windows && self.wait_for_end(Some(id), Duration::from_secs(2)) {
            return Ok("Stopped: it closed by itself, with everything it had started.".into());
        }
        if let Some(started) = self.running(id) {
            started.job.end();
        }
        if self.wait_for_end(Some(id), Duration::from_secs(5)) {
            Ok("Stopped: it was ended, with everything it had started.".into())
        } else {
            Err("Windows has not ended the program yet. Look again with list_programs.".into())
        }
    }

    /// End everything at once (the stop key, or Claude Code closed).
    pub fn stop_all(&self, by: &'static str) {
        for program in &mut self.state().programs {
            if let Some(started) = &program.running {
                started.job.end();
                program.ended_by = by;
            }
        }
        if !self.wait_for_end(None, Duration::from_secs(5)) {
            eprintln!("mime: some programs on the invisible desktop have not ended yet");
        }
    }

    /// End the programs the user no longer allows (a removed project folder).
    pub fn end_unless(&self, allowed: impl Fn(&Launch) -> bool, by: &'static str) {
        let mut ending = Vec::new();
        for program in &mut self.state().programs {
            if let Some(started) = program
                .running
                .as_ref()
                .filter(|_| !allowed(&program.launch))
            {
                started.job.end();
                program.ended_by = by;
                ending.push(program.id);
            }
        }
        for id in ending {
            if !self.wait_for_end(Some(id), Duration::from_secs(5)) {
                eprintln!("mime: program {id} is no longer allowed, but has not ended yet");
            }
        }
    }

    /// The visible windows of one program.
    pub fn windows(&self, id: u64) -> Vec<HWND> {
        self.state().windows(id)
    }

    /// One program, or all of them, as Claude gets them.
    pub fn describe(&self, only: Option<u64>) -> Vec<Value> {
        let state = self.state();
        let wanted = state
            .programs
            .iter()
            .filter(|program| only.is_none_or(|id| program.id == id));
        wanted
            .map(|program| {
                let mut about = json!({
                    "program_id": program.id,
                    "program": program.name,
                    "folder": program.folder,
                    "status": if program.running.is_some() { "running" } else { "ended" },
                    "started_seconds_ago": program.started.elapsed().as_secs(),
                });
                match program.exit_code {
                    None => {
                        let windows: Vec<Value> = state.windows(program.id).into_iter().map(|hwnd| {
                            let (left, top, right, bottom) = win32::window_rect(hwnd);
                            json!({"window_id": win32::id_of(hwnd), "title": win32::window_text(hwnd),
                                   "width": right - left, "height": bottom - top})
                        }).collect();
                        about["windows"] = json!(windows);
                    }
                    Some(code) => {
                        about["exit_code"] = json!(code as i32);
                        about["ended_by"] = json!(program.ended_by);
                    }
                }
                if program.chromium {
                    about["protection"] = json!("weaker (built on Chrome)");
                }
                let output: Vec<u8> = program.output.lock().unwrap_or_else(|p| p.into_inner()).iter().copied().collect();
                about["output"] = json!(String::from_utf8_lossy(&output));
                about
            })
            .collect()
    }
}

impl State {
    /// The visible windows of one program (and of what it started).
    fn windows(&self, id: u64) -> Vec<HWND> {
        let program = self.programs.iter().find(|program| program.id == id);
        let (Some(desktop), Some(started)) = (
            &self.desktop,
            program.and_then(|program| program.running.as_ref()),
        ) else {
            return Vec::new();
        };
        let own = started.job.process_ids();
        desktop
            .windows()
            .into_iter()
            .filter(|&hwnd| own.contains(&win32::process_id(hwnd)))
            .collect()
    }

    /// Nothing running: remove the desktop and the permission.
    fn tidy_up(&mut self) {
        let running: Vec<&Program> = self
            .programs
            .iter()
            .filter(|program| program.running.is_some())
            .collect();
        let (any, any_without_badge) = (
            !running.is_empty(),
            running.iter().any(|program| !program.chromium),
        );
        if !any {
            self.desktop = None;
            handed::tidy_up();
        }
        if !any_without_badge && let Err(error) = hidden::remove_bare_account() {
            eprintln!(
                "mime: can't remove the temporary permission: {error} (signing out removes it)"
            );
        }
    }
}

fn name_of(program: &Path) -> String {
    let name = program.file_name().unwrap_or_default();
    name.to_string_lossy().into_owned()
}

/// A thread that keeps the last part of what a program prints, until it ends.
fn keep_output(mut reader: std::io::PipeReader) -> Arc<Mutex<VecDeque<u8>>> {
    let output = Arc::new(Mutex::new(VecDeque::new()));
    let kept = Arc::clone(&output);
    let thread = std::thread::Builder::new()
        .name("program output".into())
        .stack_size(64 * 1024);
    // (without the thread, the program runs all the same; its words are just lost)
    let _ = thread.spawn(move || {
        let mut part = [0u8; 4096];
        while let Ok(count @ 1..) = reader.read(&mut part) {
            let mut kept = kept.lock().unwrap_or_else(|p| p.into_inner());
            kept.extend(&part[..count]);
            let too_many = kept.len().saturating_sub(OUTPUT_KEPT);
            kept.drain(..too_many);
        }
    });
    output
}
