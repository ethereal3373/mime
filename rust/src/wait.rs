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
    let (mut left, mut right, mut top, mut bottom) = (usize::MAX, 0, usize::MAX, 0);
    for y in part.y..(part.y + part.height).min(all.height) {
        let row = (y * all.width + part.x) * 4
            ..(y * all.width + (part.x + part.width).min(all.width)) * 4;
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

pub fn wait(safety: &Safety, window: &Window, wish: &Wish) -> Result<Answer, String> {
    if !(wish.seconds > 0.0 && wish.seconds <= LONGEST) {
        return Err(format!(
            "seconds must be more than 0 and at most {LONGEST}."
        ));
    }
    let (started, limit) = (Instant::now(), Duration::from_secs_f64(wish.seconds));
    let after = || format!("after {:.1} seconds", started.elapsed().as_secs_f64());
    (window.check)()?;
    const FAILED: &str = "The picture failed (the window may just have closed).";
    let first = loop {
        if let Some(first) = picture::steady(window.take) {
            break first;
        }
        // A program that is loading often doesn't react at first: that is worth waiting for.
        let why = picture::why_not(window.hwnd, FAILED);
        if why == FAILED || safety.is_stopped() || mcp::call_is_over() || started.elapsed() >= limit
        {
            return Err(if safety.is_stopped() {
                safety.stopped_refusal()
            } else {
                why
            });
        }
        nap(safety, PAUSE.0);
    };
    let wanted_part = part_of(&wish.part, &first)?;
    let seen = last_seen(window.hwnd);
    let known = seen.is_some();
    let (last_picture, title, family) = seen.unwrap_or_else(|| {
        (
            first.clone(),
            win32::window_text(window.hwnd),
            (window.family)().into_iter().map(win32::id_of).collect(),
        )
    });
    // what the next look is compared with, and since when it has looked like that
    let (mut reference, mut since) = (
        if wish.until_still {
            first
        } else {
            last_picture
        },
        Instant::now(),
    );
    let dpi = look::dpi_of(window.hwnd);
    let answer_with = |pixels: &Pixels, mut note: String| {
        let png = picture::encode_png(&pixels.0, pixels.1, pixels.2);
        remember(window.hwnd, &png, &(window.family)());
        if window.hidden && play::one_colour(&pixels.0, pixels.1, pixels.2) {
            note = format!("{note} {}", play::blank_note(window.hwnd));
        }
        Ok(Answer::ImageWithNote(png, note))
    };
    let mut looks = 0;
    loop {
        if safety.is_stopped() {
            return Err(safety.stopped_refusal());
        }
        if mcp::call_is_over() {
            return Err("Cancelled.".into());
        }
        if !win32::is_window(window.hwnd) {
            let why = if window.hidden {
                " list_programs shows whether the program ended, and what it printed."
            } else {
                ""
            };
            return Ok(Answer::Text(format!("The window closed {}.{why}", after())));
        }
        (window.check)()?;
        let is_new = |&hwnd: &HWND| {
            hwnd != window.hwnd
                && !family.contains(&win32::id_of(hwnd))
                && !win32::window_text(hwnd).is_empty()
        };
        if let Some(new) = (window.family)().into_iter().find(is_new) {
            remember_family(window);
            return Ok(Answer::Text(format!(
                "The program opened another window {}: window_id {}, title {:?}. Look at it with screenshot_window.",
                after(),
                win32::id_of(new),
                win32::window_text(new)
            )));
        }
        let look_started = Instant::now();
        let now = (window.take)();
        let cost = look_started.elapsed();
        looks += 1;
        if let Some(now) = now {
            let part = wanted_part.or_else(|| inner_area(window.hwnd));
            let new_title = || {
                (!wish.until_still && wanted_part.is_none())
                    .then(|| win32::window_text(window.hwnd))
                    .filter(|now| *now != title)
            };
            let change = difference(&reference, &now, part, dpi);
            if wish.until_still {
                if change.is_some() {
                    (reference, since) = (now, Instant::now());
                } else if since.elapsed() >= STILL {
                    return answer_with(
                        &now,
                        format!("It has looked the same for a second now ({}).", after()),
                    );
                }
            } else if change.is_some() || new_title().is_some() {
                // Perhaps half drawn, or just closing: only what is still there a moment later counts.
                let when = if looks == 1 {
                    "before this wait began (compared with your last picture)".into()
                } else {
                    after()
                };
                nap(safety, SECOND_LOOK);
                let steady = picture::steady(window.take);
                if let Some(steady) = steady.filter(|_| {
                    win32::is_window(window.hwnd) && !safety.is_stopped() && !mcp::call_is_over()
                }) {
                    let what = match (new_title(), difference(&reference, &steady, part, dpi)) {
                        (Some(title), _) => {
                            Some(format!("The window's title changed to {title:?}"))
                        }
                        (None, Some(Change::Size)) => Some("The window's size changed".to_string()),
                        (
                            None,
                            Some(Change::Inside(Area {
                                x,
                                y,
                                width,
                                height,
                            })),
                        ) => Some(format!(
                            "It changed, within x {x} to {}, y {y} to {}",
                            x + width,
                            y + height
                        )),
                        (None, None) => None,
                    };
                    if let Some(what) = what {
                        return answer_with(&steady, format!("{what}, {when}."));
                    }
                }
            }
        } else {
            since = Instant::now(); // (no picture: that isn't "looks the same")
            if started.elapsed() >= limit && picture::why_not(window.hwnd, FAILED) != FAILED {
                return answer_with(
                    &reference,
                    format!("{} This is how it looked before.", picture::NO_REACTION),
                );
            }
        }
        if started.elapsed() >= limit {
            let seconds = wish.seconds;
            return if wish.until_still {
                answer_with(
                    &reference,
                    format!(
                        "It was still changing after {seconds} seconds; this is how it looked last. If something in it always moves, watch only the part you need."
                    ),
                )
            } else {
                let note = format!(
                    "Nothing changed in {seconds} seconds. Wait again, or look for what it needs."
                );
                // Claude has this picture already; but say it if it is blank
                let blank =
                    window.hidden && play::one_colour(&reference.0, reference.1, reference.2);
                if known && !blank {
                    Ok(Answer::Text(note))
                } else {
                    answer_with(&reference, note)
                }
            };
        }
        nap(
            safety,
            (cost * 20)
                .clamp(PAUSE.0, PAUSE.1)
                .min(limit.saturating_sub(started.elapsed())),
        );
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
