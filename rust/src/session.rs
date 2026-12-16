//! session.rs - doing what Claude asks: who may act, and which part of Mime does it.
//!
//! Each Claude Code session starts its own Mime, but only ONE acts at a time (the
//! "lead"). The others answer BUSY, without hotkeys and without touching anything, and
//! the next one takes the lead when the leading one ends.
//!
//! Everything here runs on the worker thread, one request after the other.

use std::sync::{Arc, Mutex, MutexGuard};
use std::time::Duration;

use serde_json::{Map, Value, json};
use windows::Win32::Foundation::HWND;

use crate::actions::{self, ActionError, CHROMIUM_CLASSES};
use crate::config::Preview;
use crate::guard;
use crate::handed;
use crate::hidden::{self, Desktop};
use crate::history;
use crate::hotkeys::{self, Hotkeys, Marker};
use crate::mcp::{Answer, ToolError};
use crate::monitors::{self, Mover};
use crate::paths;
use crate::picture;
use crate::play;
use crate::preview;
use crate::programs::Programs;
use crate::projects::{self, Launch};
use crate::record;
use crate::request::{Action, Request, Start};
use crate::safety::{self, Safety};
use crate::shortcuts::{self, For};
use crate::typing;
use crate::updates;
use crate::wait;
use crate::win32;

const BUSY: &str = "BUSY: Mime is in use by another Claude Code session. Finish there (or close that session), then try again.";

pub struct Session {
    marker: Marker,
    safety: Arc<Safety>,
    programs: Arc<Programs>,
    /// None while another session's Mime leads.
    lead: Mutex<Option<Lead>>,
}

/// What only the leading Mime has.
struct Lead {
    hotkeys: Hotkeys,
    /// Moves windows to the agent's screen; the watchdog starts with the first move.
    mover: Mover,
    /// Allow rules that weren't there at the last start.
    new_rules: Vec<String>,
    /// Claude was told that there is a newer Mime (once per session is enough).
    told_update: bool,
}

impl Session {
    pub fn new(marker: Marker, safety: Arc<Safety>, programs: Arc<Programs>) -> Session {
        Session {
            marker,
            safety,
            programs,
            lead: Mutex::new(None),
        }
    }

    fn lead(&self) -> MutexGuard<'_, Option<Lead>> {
        self.lead
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    /// At the start: lead, if nobody else does.
    pub fn begin(&self) {
        if self.lead_if_free(&mut self.lead()).is_none() {
            eprintln!("mime: another session's server leads - waiting (actions answer BUSY)");
        }
    }

    /// Claude Code has closed the conversation.
    pub fn end(&self) {
        self.programs.stop_all("the end of the Claude Code session");
        // Only the lead has windows to put back and hotkeys to end.
        if let Some(lead) = self.lead().as_ref() {
            monitors::restore_all(&paths::state_file(), false);
            lead.hotkeys.stop_listening();
        }
    }

    /// One tool call. Every one passes here, so here it is noted for the user (history.rs).
    pub fn call(&self, tool: &str, arguments: &Map<String, Value>) -> Result<Answer, ToolError> {
        let request = Request::read(tool, arguments)
            .ok_or_else(|| ToolError(format!("Unknown tool: {tool}")))?;
        let place = self.place_of(&request);
        let answer = self.act(&request);
        match &answer {
            Ok(Answer::Text(text)) if text == actions::NOT_MOVED => {} // nothing happened
            Err(error) if error == BUSY => {} // another session's Mime works
            Err(error) => history::note(&request, place, Some(error)),
            Ok(_) => history::note(&request, place, None),
        }
        answer.map_err(ToolError)
    }

    fn act(&self, request: &Request) -> Result<Answer, String> {
        let mut lead = self.lead();
        let lead = self.lead_if_free(&mut lead).ok_or(BUSY)?;
        updates::look_if_due(&self.safety);
        match request {
            Request::ListWindows => {
                let list = self.list_windows(&lead.new_rules);
                Ok(self.with_update_news(list, lead))
            }
            Request::ListPrograms => Ok(self.with_update_news(self.list_programs(), lead)),
            Request::StartProgram(start) => {
                let about = self.start_program(start, &lead.mover)?;
                Ok(self.with_update_news(about, lead))
            }
            Request::StopProgram(id) => self.programs.stop(*id).map(Answer::Text),
            Request::Window(number, action) => {
                let hwnd = win32::window_of(*number);
                match self.programs.desktop_of(hwnd) {
                    Some((desktop, program)) => {
                        self.in_hidden_window(hwnd, &desktop, program, action)
                    }
                    None => self
                        .in_users_window(hwnd, action, &lead.mover)
                        .map_err(|error| error.text()),
                }
            }
        }
    }

    // --- leading ------------------------------------------------------------------------------

    /// The lead, if this Mime has it or can have it now. (On the worker thread only: the
    /// lock belongs to the thread that takes it.)
    fn lead_if_free<'a>(&self, lead: &'a mut Option<Lead>) -> Option<&'a mut Lead> {
        if lead.is_none() && self.marker.try_take_lead() {
            *lead = Some(self.take_over());
        }
        lead.as_mut()
    }

    fn take_over(&self) -> Lead {
        clean_up_after_a_crash();
        let mover = Mover::new(paths::state_file(), true);
        // The stop key (or a rule break): every program on the invisible desktop
        // ends, and every moved window goes back.
        let programs = Arc::clone(&self.programs);
        self.safety.when_stopped(move || {
            programs.stop_all("the user's stop key");
            monitors::restore_all(&paths::state_file(), false);
        });
        if self.safety.recall_stop() {
            eprintln!("mime: still stopped, as before this start");
        }
        self.safety.reload(); // another session's window may have changed the settings
        let new_rules = self.safety.new_rules_since_last_start(true);
        if !new_rules.is_empty() {
            self.safety.beep_attention(); // (takes no focus)
            let rules = new_rules.join("; ");
            eprintln!("mime: allow rules new since the last start: {rules}");
        }
        let hotkeys = Hotkeys::start(Arc::clone(&self.safety));
        // Without its key the user couldn't get to the settings to choose another
        // one, so then the preview opens too. (As always, it doesn't take the focus.)
        let settings = self.safety.settings();
        if settings.preview == Preview::AtStart || !hotkeys::works(For::Preview) {
            preview::show();
        }
        eprintln!(
            "mime {}: ready. Hotkeys: {}. Config: {} ({} rule(s)).",
            env!("CARGO_PKG_VERSION"),
            self.safety.hotkey_status(),
            paths::real_place(&self.safety.config_path),
            settings.rules.len()
        );
        Lead {
            hotkeys,
            mover,
            new_rules,
            told_update: false,
        }
    }

    // --- in the windows --------------------------------------------------------------------------

    /// A window of a program on the invisible desktop: play.rs.
    fn in_hidden_window(
        &self,
        hwnd: HWND,
        desktop: &Desktop,
        program: u64,
        action: &Action,
    ) -> Result<Answer, String> {
        let safety = &*self.safety;
        let number = win32::id_of(hwnd); // (a plain number may go to another thread)
        let photograph = move || picture::pixels_of(win32::window_of(number));
        let window = wait::Window {
            hwnd,
            hidden: true,
            check: &|| play::prepare(safety, hwnd),
            family: &|| self.programs.windows(program),
            take: &|| desktop.run(photograph).ok().flatten(),
        };
        let in_preview = action.in_preview();
        if in_preview.is_none() {
            preview::follow(program);
        }
        let answer = match action {
            Action::Look => {
                play::screenshot(safety, desktop, hwnd).inspect(|answer| window.remember(answer))
            }
            Action::Wait(wish) => wait::wait(safety, &window, wish),
            Action::Record(wish) => record::record(safety, &window, wish, &|keys, seconds| {
                let hwnd = win32::window_of(number);
                play::keys(safety, desktop, hwnd, keys, None, Some(seconds))
            }),
            Action::Click { at, right, double } => {
                play::click(safety, desktop, hwnd, *at, *right, *double)
            }
            Action::TypeText {
                text,
                at,
                replace_all,
            } => play::type_text(safety, desktop, hwnd, text, *at, *replace_all),
            Action::PressKeys { keys, at } => play::keys(safety, desktop, hwnd, keys, *at, None),
            Action::HoldKeys { keys, seconds } => {
                play::keys(safety, desktop, hwnd, keys, None, Some(*seconds))
            }
            Action::Scroll { at, down, amount } => {
                play::scroll(safety, desktop, hwnd, *at, *down, *amount)
            }
            Action::MoveMouse { at } => play::move_mouse(safety, desktop, hwnd, *at),
            Action::Drag {
                from,
                to,
                right,
                seconds,
            } => play::drag(safety, desktop, hwnd, *from, *to, *right, *seconds),
            Action::MoveToAgentScreen | Action::MoveBack => Err(NEVER_SHOWN.into()),
        }?;
        if let Some((label, spot)) = in_preview {
            let (left, top, _, _) = win32::window_rect(hwnd);
            let (x, y) = match spot {
                Some((x, y)) => (left + x as i32, top + y as i32),
                None => preview::center_of(hwnd),
            };
            preview::record_hidden(program, &label, x, y);
        }
        Ok(answer)
    }

    /// One of the user's own windows: actions.rs. (Or no window at all: it says so.)
    fn in_users_window(
        &self,
        hwnd: HWND,
        action: &Action,
        mover: &Mover,
    ) -> Result<Answer, ActionError> {
        let safety = &*self.safety;
        let window = wait::Window {
            hwnd,
            hidden: false,
            check: &|| actions::prepare(safety, hwnd, false).map_err(|error| error.text()),
            family: &|| safety.allowed_windows_of(win32::process_id(hwnd)),
            take: &|| picture::pixels_of(hwnd),
        };
        let said = match action {
            Action::Look => {
                let answer = Answer::Image(actions::screenshot(safety, hwnd)?);
                window.remember(&answer);
                return Ok(answer);
            }
            Action::Wait(wish) => {
                return wait::wait(safety, &window, wish).map_err(ActionError::Other);
            }
            Action::Record(record::Wish { keys: Some(_), .. }) => {
                return Err(ActionError::Other(NO_KEYS_HERE.into()));
            }
            Action::Record(wish) => {
                return record::record(safety, &window, wish, &|_, _| Err(NO_KEYS_HERE.into()))
                    .map_err(ActionError::Other);
            }
            Action::Click { at, right, double } => {
                actions::click(safety, hwnd, *at, *right, *double)?
            }
            Action::TypeText {
                text,
                at,
                replace_all,
            } => typing::type_text(safety, hwnd, text, *at, *replace_all)?,
            Action::PressKeys { keys, at } => typing::press_keys(safety, hwnd, keys, *at)?,
            Action::Scroll { at, down, amount } => {
                actions::scroll(safety, hwnd, *at, *down, *amount)?
            }
            Action::HoldKeys { .. } | Action::MoveMouse { .. } | Action::Drag { .. } => {
                if safety.is_stopped() {
                    return Err(ActionError::Other(safety.stopped_refusal()));
                }
                return Err(ActionError::NotAllowed(ONLY_HIDDEN.into()));
            }
            Action::MoveBack => actions::move_back(safety, mover, hwnd)?,
            Action::MoveToAgentScreen => {
                let said = actions::move_to_agent_screen(safety, mover, hwnd)?;
                preview::follow(0); // (it shows the agent's screen again)
                if said != actions::NOT_MOVED && safety.settings().preview == Preview::WhenUsed {
                    preview::show(); // so the user can watch
                }
                said
            }
        };
        Ok(Answer::Text(said))
    }

    // --- programs ---------------------------------------------------------------------------------

    /// Start a program on the invisible desktop, inside the guard like every action.
    fn start_program(&self, start: &Start, mover: &Mover) -> Result<Value, String> {
        let (safety, programs) = (&*self.safety, &self.programs);
        if safety.is_stopped() {
            return Err(safety.stopped_refusal());
        }
        if safety.elevated {
            return Err(safety::ADMIN_REFUSAL.into());
        }
        let mut words = start.arguments.iter().chain(&start.play_arguments);
        if words.any(|word| word.contains('\0')) {
            return Err("An argument contains a character Windows doesn't allow.".into());
        }
        let projects = &safety.settings().projects;
        let launch = projects.check(&start.program, &start.folder)?;
        mover.ensure_watchdog(); // it cleans up after a crash, so it runs before anything is started
        const NOBODY_YET: u32 = u32::MAX; // the program doesn't exist yet
        let ((result, processes), report) = guard::watch(NOBODY_YET, || {
            let refused = || self.refused_meanwhile(&launch);
            let result = programs.start(&launch, &start.arguments, &start.play_arguments, refused);
            let mut processes = Vec::new();
            if let Ok(id) = result {
                programs.wait_for_window(id, Duration::from_secs(5));
                processes = programs.process_ids(id);
            }
            (result, processes)
        })
        .map_err(|error| format!("The guard could not start ({error}), so nothing was started."))?;
        let id = result?;
        preview::follow(id);
        let mut report = report.of_hidden_program();
        report.add_targets(&processes);
        let violations = report.tool_violations();
        if !violations.is_empty() {
            safety.stop_by_guard(); // (this also ends the program)
            return Err(format!(
                "The guard caught this action breaking the rules ({}). Everything is STOPPED.",
                violations.join("; ")
            ));
        }
        let mut about = programs.describe(Some(id)).pop().unwrap_or_default();
        let windows = about["windows"].as_array();
        if windows.is_some_and(|windows| !windows.is_empty()) && !preview::is_open() {
            about["tell_the_user"] = json!(format!(
                "They can watch it live: {} opens Mime's preview window, and its button 'Open on my screen' starts a copy for them to play. (Say it once, not every time.)",
                shortcuts::of(For::Preview)
            ));
        }
        about["guard"] = json!(report.summary());
        Ok(about)
    }

    /// Asked in the last moment before a program starts: the user may have pressed stop,
    /// or removed its folder from the settings.
    fn refused_meanwhile(&self, launch: &Launch) -> Option<String> {
        if self.safety.is_stopped() {
            return Some(self.safety.stopped_refusal());
        }
        let allowed = self.safety.settings().projects.allows(launch);
        (!allowed).then(|| "The user has just removed this from Mime's settings.".into())
    }

    /// Without an allowed folder, the note says how to get one.
    fn list_programs(&self) -> Value {
        let settings = self.safety.settings();
        let note = if self.safety.is_stopped() {
            self.safety.stopped_refusal()
        } else if let Some(error) = &settings.unreadable {
            unreadable(error)
        } else if settings.projects.is_empty() {
            projects::no_folder()
        } else {
            format!(
                "These run on the invisible desktop. All of them end when Claude Code closes. {}",
                settings.projects.summary()
            )
        };
        json!({"programs": self.programs.describe(None), "note": note})
    }

    // --- the list of windows ------------------------------------------------------------------------

    fn list_windows(&self, new_rules: &[String]) -> Value {
        let moved = monitors::moved_windows(&paths::state_file());
        let allowed = self.safety.allowed_windows();
        let windows: Vec<Value> = allowed
            .into_iter()
            .map(|hwnd| describe_window(hwnd, &moved))
            .collect();
        let settings = self.safety.settings();
        let mut note = if self.safety.is_stopped() {
            self.safety.stopped_refusal()
        } else if self.safety.elevated {
            safety::ADMIN_REFUSAL.into()
        } else if let Some(error) = &settings.unreadable {
            unreadable(error)
        } else if windows.is_empty() {
            format!(
                "No windows are allowed yet. Ask the user to allow one ({} on that window, or for good: {}).",
                shortcuts::of(For::Allow),
                projects::how_to_add()
            )
        } else {
            "Only these windows can be used.".into()
        };
        let there = settings.descriptions(); // (the user may have removed some since)
        let still_new = new_rules.iter().filter(|rule| there.contains(*rule));
        let still_new: Vec<&str> = still_new.map(String::as_str).collect();
        if !still_new.is_empty() {
            note.push_str(&format!(
                " TELL THE USER FIRST: these allow rules in Mime's config.json are new since its last start: {}. If they didn't add them themselves, they should remove them before you continue.",
                still_new.join("; ")
            ));
        }
        json!({"windows": windows, "note": note})
    }

    /// If the user wants to know about newer versions: Claude tells them, once. The
    /// answer gets one more field for it.
    fn with_update_news(&self, mut answer: Value, lead: &mut Lead) -> Answer {
        if !lead.told_update
            && let Some(newest) = updates::newer(&self.safety)
        {
            answer["newer_mime"] = json!(format!(
                "Mime {newest} is out (this is {}). Tell the user this once. Update only if they ask you to (the skill mime says how).",
                updates::Version::this_one()
            ));
            lead.told_update = true;
        }
        Answer::Data(answer)
    }

    // --- for the user's history -----------------------------------------------------------------------

    /// Where it happens. Asked before it runs: a window may close, a program end.
    fn place_of(&self, request: &Request) -> history::Place {
        match request {
            Request::ListWindows | Request::ListPrograms => history::Place::default(),
            Request::StartProgram(start) => hidden_place(&start.program, &start.folder),
            Request::StopProgram(id) => {
                let about = self.programs.describe(Some(*id)).pop().unwrap_or_default();
                let text = |key: &str| about[key].as_str().unwrap_or_default();
                hidden_place(text("program"), text("folder"))
            }
            Request::Window(number, action) => {
                let hwnd = win32::window_of(*number);
                if !win32::is_window(hwnd) {
                    return history::Place {
                        program: "A window that isn't open".into(),
                        title: String::new(),
                    };
                }
                let title = history::title_of(*number, win32::window_text(hwnd), action);
                let is_hidden = self.programs.desktop_of(hwnd).is_some();
                history::Place {
                    program: win32::process_name(win32::process_id(hwnd)),
                    title: title + if is_hidden { " (hidden)" } else { "" },
                }
            }
        }
    }
}

const NEVER_SHOWN: &str = "This window is on the invisible desktop, which is never shown: it can't be moved to another screen.";
const NO_KEYS_HERE: &str = "keys works only in programs you started with start_program. Use press_keys, and record_window in the same message.";
const ONLY_HIDDEN: &str = "This works only in windows of programs you started with start_program. list_programs shows them.";

fn clean_up_after_a_crash() {
    let windows = monitors::restore_all(&paths::state_file(), true);
    if windows > 0 {
        eprintln!("mime: put {windows} window(s) back after an earlier crash");
    }
    handed::remove_leftovers();
    if hidden::remove_bare_account().unwrap_or(false) {
        eprintln!("mime: removed the temporary permission an earlier crash left behind");
    }
}

fn hidden_place(program: &str, folder: &str) -> history::Place {
    let last_part = |path: &str| {
        let path = path.trim_end_matches(['\\', '/']);
        let name = path.rsplit(['\\', '/']).next();
        name.unwrap_or_default().to_string()
    };
    history::Place {
        program: last_part(program),
        title: format!("{} (hidden)", last_part(folder)),
    }
}

fn describe_window(hwnd: HWND, moved: &[i64]) -> Value {
    let (left, top, right, bottom) = win32::window_rect(hwnd);
    let chromium = CHROMIUM_CLASSES.contains(&win32::class_name(hwnd).as_str());
    json!({
        "window_id": win32::id_of(hwnd),
        "title": win32::window_text(hwnd),
        "program": win32::process_name(win32::process_id(hwnd)),
        "x": left, "y": top, "width": right - left, "height": bottom - top,
        "minimized": win32::is_minimized(hwnd),
        "on_agent_screen": moved.contains(&win32::id_of(hwnd)),
        "input": if chromium { "not possible (Chromium/Electron: read and screenshot only)" } else { "background messages" },
    })
}

/// Nothing is allowed, because the settings file is broken.
fn unreadable(error: &str) -> String {
    format!(
        "Mime can't read its settings file, so nothing is allowed. Tell the user: {} - {error}",
        paths::settings_file()
    )
}
