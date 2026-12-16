//! wait.rs - wait_for_change: wait until a window changes, or stops changing.
//!
//! Instead of picture after picture, Claude asks once and gets an answer when
//! there is something to see. Mime only looks (PrintWindow, as for a screenshot),
//! two to five times a second, and compares the pixels itself.
//!
//! "Changed" means: different from the LAST PICTURE CLAUDE GOT of that window. So
//! what happens between a click and the start of the wait is not missed.
//!
//! The title bar's colours don't count: Windows changes them whenever the user
//! clicks into or out of the window. Its text does.

use std::sync::Mutex;
use std::thread::sleep;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{GetWindowInfo, WINDOWINFO};

use crate::mcp::{self, Answer};
use crate::safety::Safety;
use crate::{look, picture, play, win32};

/// The pixels (4 bytes each, the fourth is 0), width and height.
pub type Pixels = (Vec<u8>, u32, u32);

pub const DEFAULT_SECONDS: f64 = 30.0;
const LONGEST: f64 = 60.0;
/// So long the window must look the same to count as still.
const STILL: Duration = Duration::from_secs(1);
/// A change must still be there after this time.
const SECOND_LOOK: Duration = Duration::from_millis(100);
/// The pause between two looks: 20 times as long as a look takes (so about 5 % of
/// one processor core at most), within these two.
const PAUSE: (Duration, Duration) = (Duration::from_millis(200), Duration::from_millis(500));

/// The window to wait for: what differs between the user's windows and those on
/// the invisible desktop.
pub struct Window<'a> {
    pub hwnd: HWND,
    pub hidden: bool,
    /// May it (still) be used? The same checks as before a screenshot.
    pub check: &'a dyn Fn() -> Result<(), String>,
    /// The windows of the same program that Claude may use.
    pub family: &'a dyn Fn() -> Vec<HWND>,
    pub take: &'a dyn Fn() -> Option<Pixels>,
}

impl Window<'_> {
    /// Claude gets this picture now.
    pub fn remember(&self, answer: &Answer) {
        if let Answer::Image(png) | Answer::ImageWithNote(png, _) = answer {
            remember(self.hwnd, png, &(self.family)());
        }
    }
}

#[derive(Debug, PartialEq)]
pub struct Wish {
    pub until_still: bool,
    pub seconds: f64,
    /// Only this part counts: x, y, width, height.
    pub part: [Option<i64>; 4],
}

// --- what Claude saw last ---------------------------------------------------------------------

/// The last picture Claude got, as the PNG it got (small), and which windows its
/// program had then. Only of one window, and only in memory.
struct Seen {
    window: i64,
    png: Vec<u8>,
    title: String,
    family: Vec<i64>,
}

static SEEN: Mutex<Option<Seen>> = Mutex::new(None);

/// Claude gets this picture now.
pub fn remember(hwnd: HWND, png: &[u8], family: &[HWND]) {
    let seen = Seen {
        window: win32::id_of(hwnd),
        png: png.to_vec(),
        title: win32::window_text(hwnd),
        family: family.iter().map(|&other| win32::id_of(other)).collect(),
    };
    *SEEN.lock().unwrap_or_else(|p| p.into_inner()) = Some(seen);
}

fn last_seen(hwnd: HWND) -> Option<(Pixels, String, Vec<i64>)> {
    let seen = SEEN.lock().unwrap_or_else(|p| p.into_inner());
    let seen = seen
        .as_ref()
        .filter(|seen| seen.window == win32::id_of(hwnd))?;
    Some((
        picture::decode_png(&seen.png)?,
        seen.title.clone(),
        seen.family.clone(),
    ))
}

// --- comparing --------------------------------------------------------------------------------

#[derive(Debug, PartialEq, Clone, Copy)]
pub struct Area {
    pub x: usize,
    pub y: usize,
    pub width: usize,
    pub height: usize,
}

#[derive(Debug, PartialEq)]
pub enum Change {
    /// The window has another size now.
    Size,
    /// All the pixels that differ lie in here.
    Inside(Area),
}

/// What differs between two pictures, if anything. `dpi`: the window's scaling.
pub fn difference(old: &Pixels, new: &Pixels, part: Option<Area>, dpi: i32) -> Option<Change> {
    if (old.1, old.2) != (new.1, new.2) {
        return Some(Change::Size);
    }
    let all = Area {
        x: 0,
        y: 0,
        width: old.1 as usize,
        height: old.2 as usize,
    };
    let part = part.unwrap_or(all);
    // (The window may have become smaller since the part was measured.)
    let part_right = (part.x + part.width).min(all.width);
    if part.x >= part_right {
        return None;
    }
    let (mut left, mut right, mut top, mut bottom) = (usize::MAX, 0, usize::MAX, 0);
    for y in part.y..(part.y + part.height).min(all.height) {
        let row = (y * all.width + part.x) * 4..(y * all.width + part_right) * 4;
        let (old, new) = (&old.0[row.clone()], &new.0[row]);
        if old == new {
            continue; // (the usual case, and fast)
        }
        let differs =
            |index: &usize| old[index * 4..index * 4 + 4] != new[index * 4..index * 4 + 4];
        let (Some(first), Some(last)) = (
            (0..old.len() / 4).find(differs),
            (0..old.len() / 4).rev().find(differs),
        ) else {
            continue;
        };
        (left, right) = (left.min(part.x + first), right.max(part.x + last));
        (top, bottom) = (top.min(y), y);
    }
    if left > right {
        return None;
    }
    let found = Area {
        x: left,
        y: top,
        width: right - left + 1,
        height: bottom - top + 1,
    };
    (!is_text_cursor(found, dpi)).then_some(Change::Inside(found))
}

/// The window without its frame and title bar, in window pixels.
pub fn inner_area(hwnd: HWND) -> Option<Area> {
    let mut info = WINDOWINFO {
        cbSize: std::mem::size_of::<WINDOWINFO>() as u32,
        ..Default::default()
    };
    // SAFETY: fills in our own struct, whose size it says.
    unsafe { GetWindowInfo(hwnd, &mut info) }.ok()?;
    let (all, inner) = (info.rcWindow, info.rcClient);
    let length = |from: i32, to: i32| usize::try_from(to - from).ok().filter(|&length| length > 0);
    Some(Area {
        x: usize::try_from(inner.left - all.left).ok()?,
        y: usize::try_from(inner.top - all.top).ok()?,
        width: length(inner.left, inner.right)?,
        height: length(inner.top, inner.bottom)?,
    })
}

/// The blinking line in a text field: very narrow, and much higher than wide.
fn is_text_cursor(area: Area, dpi: i32) -> bool {
    let inch = dpi.max(96) as usize;
    area.width <= (3 * inch).div_ceil(96) && area.height <= inch && area.height >= 3 * area.width
}

// --- waiting ----------------------------------------------------------------------------------

/// Pause between two looks; ends early if the user stops Mime or cancels the call.
pub fn nap(safety: &Safety, time: Duration) {
    let started = Instant::now();
    while started.elapsed() < time && !safety.is_stopped() && !mcp::call_is_over() {
        sleep(Duration::from_millis(25).min(time.saturating_sub(started.elapsed())));
    }
}

pub fn part_of(
    part: &[Option<i64>; 4],
    (_, width, height): &Pixels,
) -> Result<Option<Area>, String> {
    match *part {
        [None, None, None, None] => Ok(None),
        [Some(x), Some(y), Some(w), Some(h)] => {
            let inside = |start: i64, length: i64, all: u32| {
                start >= 0
                    && length >= 1
                    && start
                        .checked_add(length)
                        .is_some_and(|end| end <= i64::from(all))
            };
            if !inside(x, w, *width) || !inside(y, h, *height) {
                return Err(format!(
                    "That part is not inside the window ({width} x {height})."
                ));
            }
            Ok(Some(Area {
                x: x as usize,
                y: y as usize,
                width: w as usize,
                height: h as usize,
            }))
        }
        _ => {
            Err("To watch only a part of the window, give all four: x, y, width and height.".into())
        }
    }
}

const FAILED: &str = "The picture failed (the window may just have closed).";

pub fn wait(safety: &Safety, window: &Window, wish: &Wish) -> Result<Answer, String> {
    if !(wish.seconds > 0.0 && wish.seconds <= LONGEST) {
        return Err(format!(
            "seconds must be more than 0 and at most {LONGEST}."
        ));
    }
    let started = Instant::now();
    (window.check)()?;
    let first = first_picture(safety, window, started, wish)?;
    let mut waiting = Waiting::new(safety, window, wish, started, first)?;
    loop {
        if let Some(answer) = waiting.window_news()? {
            return Ok(answer);
        }
        let look_started = Instant::now();
        let found = match (window.take)() {
            Some(now) if wish.until_still => waiting.is_still(now),
            Some(now) => waiting.has_changed(now),
            None => waiting.no_picture(),
        };
        let cost = look_started.elapsed();
        if let Some(answer) = found.or_else(|| waiting.time_is_up()) {
            return Ok(answer);
        }
        waiting.looks += 1;
        let pause = (cost * 20).clamp(PAUSE.0, PAUSE.1);
        nap(safety, pause.min(waiting.time_left()));
    }
}

/// A program that is loading often doesn't react at first: that is worth waiting for.
fn first_picture(
    safety: &Safety,
    window: &Window,
    started: Instant,
    wish: &Wish,
) -> Result<Pixels, String> {
    loop {
        if let Some(first) = picture::steady(window.take) {
            return Ok(first);
        }
        if safety.is_stopped() {
            return Err(safety.stopped_refusal());
        }
        let why = picture::why_not(window.hwnd, FAILED);
        if why == FAILED || mcp::call_is_over() || started.elapsed().as_secs_f64() >= wish.seconds {
            return Err(why);
        }
        nap(safety, PAUSE.0);
    }
}

/// A wait under way.
struct Waiting<'a> {
    safety: &'a Safety,
    window: &'a Window<'a>,
    wish: &'a Wish,
    started: Instant,
    /// Only this part counts.
    part: Option<Area>,
    dpi: i32,
    /// Claude had a picture of this window before.
    known: bool,
    /// The title and the program's windows (their numbers) Claude knows.
    title: String,
    family: Vec<i64>,
    /// What the next look is compared with, and since when it has looked like that.
    reference: Pixels,
    since: Instant,
    /// How often Mime has looked, without the look that is going on.
    looks: u32,
}

impl<'a> Waiting<'a> {
    fn new(
        safety: &'a Safety,
        window: &'a Window,
        wish: &'a Wish,
        started: Instant,
        first: Pixels,
    ) -> Result<Waiting<'a>, String> {
        let part = part_of(&wish.part, &first)?;
        let seen = last_seen(window.hwnd);
        let known = seen.is_some();
        let (last_picture, title, family) = seen.unwrap_or_else(|| {
            let family = (window.family)().into_iter().map(win32::id_of).collect();
            (first.clone(), win32::window_text(window.hwnd), family)
        });
        Ok(Waiting {
            safety,
            window,
            wish,
            started,
            part,
            dpi: look::dpi_of(window.hwnd),
            known,
            title,
            family,
            reference: if wish.until_still {
                first
            } else {
                last_picture
            },
            since: Instant::now(),
            looks: 0,
        })
    }

    fn after(&self) -> String {
        format!("after {:.1} seconds", self.started.elapsed().as_secs_f64())
    }

    fn time_left(&self) -> Duration {
        Duration::from_secs_f64(self.wish.seconds).saturating_sub(self.started.elapsed())
    }

    /// The picture and a sentence about it. Claude has seen it then.
    fn answer(&self, pixels: &Pixels, note: String) -> Answer {
        let png = picture::encode_png(&pixels.0, pixels.1, pixels.2);
        let note = match self.is_blank(pixels) {
            true => format!("{note} {}", play::blank_note(self.window.hwnd)),
            false => note,
        };
        let answer = Answer::ImageWithNote(png, note);
        self.window.remember(&answer);
        answer
    }

    fn is_blank(&self, pixels: &Pixels) -> bool {
        self.window.hidden && play::one_colour(&pixels.0, pixels.1, pixels.2)
    }

    /// What ends every wait: the window closed, or its program opened another one. An
    /// error if the user stopped Mime, cancelled, or no longer allows the window.
    fn window_news(&self) -> Result<Option<Answer>, String> {
        let window = self.window;
        if self.safety.is_stopped() {
            return Err(self.safety.stopped_refusal());
        }
        if mcp::call_is_over() {
            return Err("Cancelled.".into());
        }
        if !win32::is_window(window.hwnd) {
            let more = match window.hidden {
                true => " list_programs shows whether the program ended, and what it printed.",
                false => "",
            };
            let text = format!("The window closed {}.{more}", self.after());
            return Ok(Some(Answer::Text(text)));
        }
        (window.check)()?;
        let is_new = |&hwnd: &HWND| {
            hwnd != window.hwnd
                && !self.family.contains(&win32::id_of(hwnd))
                && !win32::window_text(hwnd).is_empty()
        };
        let Some(new) = (window.family)().into_iter().find(is_new) else {
            return Ok(None);
        };
        remember_family(window);
        Ok(Some(Answer::Text(format!(
            "The program opened another window {}: window_id {}, title {:?}. Look at it with screenshot_window.",
            self.after(),
            win32::id_of(new),
            win32::window_text(new)
        ))))
    }

    fn difference_to(&self, now: &Pixels) -> Option<Change> {
        let part = self.part.or_else(|| inner_area(self.window.hwnd));
        difference(&self.reference, now, part, self.dpi)
    }

    /// until="still": has it looked the same long enough?
    fn is_still(&mut self, now: Pixels) -> Option<Answer> {
        if self.difference_to(&now).is_some() {
            (self.reference, self.since) = (now, Instant::now());
            return None;
        }
        (self.since.elapsed() >= STILL).then(|| {
            let note = format!(
                "It has looked the same for a second now ({}).",
                self.after()
            );
            self.answer(&now, note)
        })
    }

    /// until="change": does it look different from Claude's last picture?
    fn has_changed(&mut self, now: Pixels) -> Option<Answer> {
        self.what_changed(&now)?;
        // Perhaps it is in the middle of something, or just closing: only what is still
        // there a moment later counts.
        let when = match self.looks {
            0 => "before this wait began (compared with your last picture)".into(),
            _ => self.after(),
        };
        nap(self.safety, SECOND_LOOK);
        let steady = picture::steady(self.window.take)?;
        let gone = !win32::is_window(self.window.hwnd);
        if gone || self.safety.is_stopped() || mcp::call_is_over() {
            return None; // (window_news says so)
        }
        let what = self.what_changed(&steady)?;
        Some(self.answer(&steady, format!("{what}, {when}.")))
    }

    fn what_changed(&self, now: &Pixels) -> Option<String> {
        if self.part.is_none() {
            let title = win32::window_text(self.window.hwnd);
            if title != self.title {
                return Some(format!("The window's title changed to {title:?}"));
            }
        }
        Some(match self.difference_to(now)? {
            Change::Size => "The window's size changed".into(),
            Change::Inside(area) => {
                let (right, bottom) = (area.x + area.width, area.y + area.height);
                let (left, top) = (area.x, area.y);
                format!("It changed, within x {left} to {right}, y {top} to {bottom}")
            }
        })
    }

    /// No picture: the program is busy, or the window is just closing.
    fn no_picture(&mut self) -> Option<Answer> {
        self.since = Instant::now(); // (that isn't "looks the same")
        let is_busy = || picture::why_not(self.window.hwnd, FAILED) != FAILED;
        (self.time_left().is_zero() && is_busy()).then(|| {
            let note = format!("{} This is how it looked before.", picture::NO_REACTION);
            self.answer(&self.reference, note)
        })
    }

    fn time_is_up(&self) -> Option<Answer> {
        if !self.time_left().is_zero() {
            return None;
        }
        let seconds = self.wish.seconds;
        if self.wish.until_still {
            let note = format!(
                "It was still changing after {seconds} seconds; this is how it looked last. If something in it always moves, watch only the part you need."
            );
            return Some(self.answer(&self.reference, note));
        }
        let note =
            format!("Nothing changed in {seconds} seconds. Wait again, or look for what it needs.");
        // Claude has this picture already; but it should hear it if it is blank.
        if self.known && !self.is_blank(&self.reference) {
            return Some(Answer::Text(note));
        }
        Some(self.answer(&self.reference, note))
    }
}

/// Claude knows about this program's windows now (its picture stays the old one).
fn remember_family(window: &Window) {
    if let Some(seen) = SEEN
        .lock()
        .unwrap_or_else(|p| p.into_inner())
        .as_mut()
        .filter(|seen| seen.window == win32::id_of(window.hwnd))
    {
        seen.family = (window.family)().into_iter().map(win32::id_of).collect();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A white picture of 200 x 100 with some black areas (x, y, width, height).
    fn white_with(black: &[(usize, usize, usize, usize)]) -> Pixels {
        let mut pixels = [255, 255, 255, 0].repeat(200 * 100);
        for &(left, top, width, height) in black {
            for y in top..top + height {
                pixels[(y * 200 + left) * 4..(y * 200 + left + width) * 4].fill(0);
            }
        }
        (pixels, 200, 100)
    }

    fn inside(x: usize, y: usize, width: usize, height: usize) -> Option<Change> {
        Some(Change::Inside(Area {
            x,
            y,
            width,
            height,
        }))
    }

    #[test]
    fn finds_what_changed() {
        let old = white_with(&[]);
        assert_eq!(difference(&old, &white_with(&[]), None, 96), None);
        assert_eq!(
            difference(&old, &white_with(&[(10, 20, 30, 5)]), None, 96),
            inside(10, 20, 30, 5)
        );
        assert_eq!(
            difference(
                &old,
                &white_with(&[(0, 0, 4, 4), (190, 90, 10, 10)]),
                None,
                96
            ),
            inside(0, 0, 200, 100)
        );
        assert_eq!(
            difference(&old, &(vec![0; 400], 10, 10), None, 96),
            Some(Change::Size)
        );
    }

    #[test]
    fn a_blinking_text_cursor_is_no_change() {
        let old = white_with(&[]);
        assert_eq!(
            difference(&old, &white_with(&[(50, 20, 2, 18)]), None, 96),
            None
        );
        assert_eq!(
            difference(&old, &white_with(&[(50, 20, 4, 27)]), None, 144),
            None
        ); // at 150 %
        assert!(difference(&old, &white_with(&[(50, 20, 4, 27)]), None, 96).is_some());
        assert!(difference(&old, &white_with(&[(50, 20, 3, 3)]), None, 96).is_some()); // a small lamp
        // the cursor and one more thing
        assert!(
            difference(
                &old,
                &white_with(&[(50, 20, 1, 18), (80, 20, 1, 1)]),
                None,
                96
            )
            .is_some()
        );
    }

    #[test]
    fn only_the_chosen_part_counts() {
        let (old, new) = (white_with(&[]), white_with(&[(10, 20, 30, 5)]));
        let part = |x, y, width, height| {
            Some(Area {
                x,
                y,
                width,
                height,
            })
        };
        assert_eq!(difference(&old, &new, part(100, 0, 100, 100), 96), None);
        assert_eq!(
            difference(&old, &new, part(30, 22, 100, 50), 96),
            inside(30, 22, 10, 3)
        );
    }
}
