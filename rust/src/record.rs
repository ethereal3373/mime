//! record.rs - record_window: a short recording of a window, as ONE picture.
//!
//! A single picture doesn't show whether a jump looks right. Claude can't watch a
//! video, but it can read a sheet: the pictures side by side, each with its number
//! and its time. Mime takes them in the same way as a screenshot. Each is made
//! small at once, and nothing is ever written to disk.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::RECT;
use windows::Win32::Graphics::Gdi::{
    DIB_RGB_COLORS, GetDC, HALFTONE, ReleaseDC, SRCCOPY, SetBrushOrgEx, SetStretchBltMode,
    StretchDIBits,
};

use crate::look::{Canvas, Fit, Fonts, PAGE, TEXT};
use crate::mcp::{self, Answer};
use crate::safety::Safety;
use crate::wait::{self, Pixels, Window};
use crate::{look, picture, play, win32};

pub const DEFAULT_SECONDS: f64 = 2.0;
pub const DEFAULT_PICTURES: i64 = 9;
pub const DEFAULT_KEYS_SECONDS: f64 = 0.1;
const LONGEST: f64 = 10.0;
const MOST_PICTURES: i64 = 16;
const MOST_PER_SECOND: f64 = 20.0;
/// The sheet is at most this big: bigger pictures are made smaller before Claude sees them.
const SHEET: (i32, i32) = (1500, 1200);
const GAP: i32 = 8;
const LABEL: i32 = 22;

#[derive(Debug, PartialEq)]
pub struct Wish {
    pub seconds: f64,
    pub pictures: i64,
    /// Only this part of the window: x, y, width, height.
    pub part: [Option<i64>; 4],
    /// Pressed right after the first picture, and how long they are held.
    pub keys: Option<String>,
    pub keys_seconds: f64,
}

impl Wish {
    /// The time between two pictures.
    fn pause(&self) -> Result<f64, String> {
        if !(self.seconds > 0.0 && self.seconds <= LONGEST) {
            return Err(format!(
                "seconds must be more than 0 and at most {LONGEST}."
            ));
        }
        if !(2..=MOST_PICTURES).contains(&self.pictures) {
            return Err(format!(
                "pictures must be at least 2 and at most {MOST_PICTURES}."
            ));
        }
        let pause = self.seconds / (self.pictures - 1) as f64;
        if pause < 0.999 / MOST_PER_SECOND {
            return Err(format!(
                "That is more than {MOST_PER_SECOND} pictures a second. Ask for fewer pictures or more seconds."
            ));
        }
        Ok(pause)
    }
}

// --- the sheet ----------------------------------------------------------------------------------

/// How the pictures lie on the sheet.
#[derive(Debug, PartialEq, Clone, Copy)]
struct Grid {
    columns: i32,
    /// The room for one picture, without its label.
    width: i32,
    height: i32,
}

/// As many columns as make the pictures biggest (never bigger than they are). When
/// several are as good, the sheet that is the least long.
fn grid(pictures: i32, width: i32, height: i32) -> Grid {
    let with = |columns: i32| {
        let rows = (pictures + columns - 1) / columns;
        let (most_width, most_height) = (
            (SHEET.0 - GAP) / columns - GAP,
            (SHEET.1 - GAP) / rows - GAP - LABEL,
        );
        let scale = (most_width as f64 / width as f64)
            .min(most_height as f64 / height as f64)
            .min(1.0);
        let grid = Grid {
            columns,
            width: ((width as f64 * scale) as i32).max(1),
            height: ((height as f64 * scale) as i32).max(1),
        };
        (
            scale,
            (columns * grid.width).max(rows * (grid.height + LABEL)),
            grid,
        )
    };
    let mut best = with(1);
    for columns in 2..=pictures {
        let next = with(columns);
        if next.0 > best.0 || (next.0 == best.0 && next.1 < best.1) {
            best = next;
        }
    }
    best.2
}

struct Sheet {
    canvas: Canvas,
    fonts: Fonts,
    grid: Grid,
    size: (i32, i32),
}

impl Sheet {
    fn new(grid: Grid, pictures: i32) -> Option<Sheet> {
        let rows = (pictures + grid.columns - 1) / grid.columns;
        let size = (
            GAP + grid.columns * (grid.width.max(90) + GAP),
            GAP + rows * (grid.height + LABEL + GAP),
        );
        let area = RECT {
            left: 0,
            top: 0,
            right: size.0,
            bottom: size.1,
        };
        let screen = unsafe { GetDC(None) };
        let canvas = Canvas::new(screen, area);
        unsafe { ReleaseDC(None, screen) };
        let mut canvas = canvas?;
        canvas.fill(area, PAGE);
        Some(Sheet {
            canvas,
            fonts: Fonts::new(96),
            grid,
            size,
        })
    }

    /// Put a picture in its place, made small.
    fn add(&mut self, number: i32, label: &str, (pixels, width, height): &Pixels) {
        let (width, height) = (*width as i32, *height as i32);
        let left = GAP + number % self.grid.columns * (self.grid.width.max(90) + GAP);
        let top = GAP + number / self.grid.columns * (self.grid.height + LABEL + GAP);
        let label_place = RECT {
            left,
            top,
            right: left + self.grid.width.max(90),
            bottom: top + LABEL,
        };
        self.canvas
            .text(label, label_place, self.fonts.strong, TEXT, Fit::Left);
        let scale =
            (self.grid.width as f64 / width as f64).min(self.grid.height as f64 / height as f64);
        let small = |length: i32| ((length as f64 * scale).round() as i32).max(1);
        unsafe {
            SetStretchBltMode(self.canvas.dc, HALFTONE); // smooth when shrinking
            let _ = SetBrushOrgEx(self.canvas.dc, 0, 0, None);
            StretchDIBits(
                self.canvas.dc,
                left,
                top + LABEL,
                small(width),
                small(height),
                0,
                0,
                width,
                height,
                Some(pixels.as_ptr().cast()),
                &picture::header_of(width, height),
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    }

    /// The sheet as PNG, only as high as the first `pictures` need.
    fn png(&mut self, pictures: i32) -> Vec<u8> {
        let rows = (pictures + self.grid.columns - 1) / self.grid.columns;
        let height = GAP + rows * (self.grid.height + LABEL + GAP);
        let pixels = self.canvas.pixels();
        picture::encode_png(
            &pixels[..(self.size.0 * height * 4) as usize],
            self.size.0 as u32,
            height as u32,
        )
    }
}

/// One part of a picture.
fn cut((pixels, width, _): &Pixels, part: wait::Area) -> Pixels {
    let rows = part.y..part.y + part.height;
    let cut = rows
        .flat_map(|y| {
            &pixels[(y * *width as usize + part.x) * 4
                ..(y * *width as usize + part.x + part.width) * 4]
        })
        .copied()
        .collect();
    (cut, part.width as u32, part.height as u32)
}

// --- recording ------------------------------------------------------------------------------------

/// Holds keys for some seconds in the recorded window; gives the sentence about it.
pub type Press<'a> = &'a (dyn Fn(&str, f64) -> Result<Answer, String> + Sync);

const FAILED: &str = "The picture failed (the window may just have closed).";

/// Record, and (if wanted) press keys right after the first picture.
pub fn record(
    safety: &Safety,
    window: &Window,
    wish: &Wish,
    press: Press,
) -> Result<Answer, String> {
    let pause = wish.pause()?;
    let Some(keys) = &wish.keys else {
        let mut recording = Recording::start(window, wish)?;
        recording.go_on(safety, pause)?;
        return Ok(recording.finish(None));
    };
    let held = wish.keys_seconds;
    if !(held > 0.0 && held <= wish.seconds) {
        return Err("keys_seconds must be more than 0, and not longer than the recording.".into());
    }
    let mut recording = Recording::start(window, wish)?;
    let pressed = std::thread::scope(|scope| {
        // Another thread presses them, so that the pictures go on meanwhile.
        let pressing = scope.spawn(|| press(keys, held));
        recording.go_on(safety, pause)?;
        pressing
            .join()
            .unwrap_or_else(|_| Err("Pressing the keys failed unexpectedly.".into()))
    })?;
    let about = match pressed {
        Answer::Text(about) => Some(about),
        _ => None,
    };
    Ok(recording.finish(about))
}

/// A recording under way. It has at least its first picture.
struct Recording<'a> {
    window: &'a Window<'a>,
    part: Option<wait::Area>,
    pictures: i32,
    sheet: Sheet,
    begin: Instant,
    taken: i32,
    last: Pixels,
    /// When the last one was taken, in seconds.
    time: f64,
    /// The number and time of the last picture that differs from the one before it.
    changed_last: Option<(i32, f64)>,
    ended_early: Option<String>,
}

impl<'a> Recording<'a> {
    fn start(window: &'a Window, wish: &Wish) -> Result<Recording<'a>, String> {
        (window.check)()?;
        let first = (window.take)().ok_or_else(|| picture::why_not(window.hwnd, FAILED))?;
        let begin = Instant::now();
        let part = wait::part_of(&wish.part, &first)?;
        let (width, height) = match part {
            Some(part) => (part.width as i32, part.height as i32),
            None => (first.1 as i32, first.2 as i32),
        };
        let pictures = wish.pictures as i32;
        let sheet = Sheet::new(grid(pictures, width, height), pictures)
            .ok_or("There is not enough memory for the recording.")?;
        let mut recording = Recording {
            window,
            part,
            pictures,
            sheet,
            begin,
            taken: 0,
            last: first.clone(),
            time: 0.0,
            changed_last: None,
            ended_early: None,
        };
        recording.add(first, 0.0);
        Ok(recording)
    }

    /// Put a picture on the sheet.
    fn add(&mut self, pixels: Pixels, time: f64) {
        let label = format!("{}   {time:.2} s", self.taken + 1);
        // (a window that got smaller meanwhile: all that is left of it)
        let fits = self.part.filter(|part| {
            let (right, bottom) = (part.x + part.width, part.y + part.height);
            right <= pixels.1 as usize && bottom <= pixels.2 as usize
        });
        match fits {
            Some(part) => self.sheet.add(self.taken, &label, &cut(&pixels, part)),
            None => self.sheet.add(self.taken, &label, &pixels),
        }
        self.taken += 1;
        let part = self.part.or_else(|| wait::inner_area(self.window.hwnd));
        let dpi = look::dpi_of(self.window.hwnd);
        if wait::difference(&self.last, &pixels, part, dpi).is_some() {
            self.changed_last = Some((self.taken, time));
        }
        (self.last, self.time) = (pixels, time);
    }

    /// The other pictures, one every `pause` seconds. An error if the user stops Mime or
    /// the window may no longer be used.
    fn go_on(&mut self, safety: &Safety, pause: f64) -> Result<(), String> {
        for number in 1..self.pictures {
            let next = self.begin + Duration::from_secs_f64(pause * f64::from(number));
            wait::nap(safety, next.saturating_duration_since(Instant::now()));
            if safety.is_stopped() {
                return Err(safety.stopped_refusal());
            }
            if mcp::call_is_over() {
                return Err("Cancelled.".into());
            }
            let time = self.begin.elapsed().as_secs_f64();
            if !win32::is_window(self.window.hwnd) {
                let why = format!("The window closed after {time:.1} seconds.");
                self.ended_early = Some(why);
                return Ok(());
            }
            (self.window.check)()?;
            let Some(pixels) = (self.window.take)() else {
                let why = picture::why_not(self.window.hwnd, FAILED);
                self.ended_early = Some(why.replace(" Try again in a few seconds.", ""));
                return Ok(());
            };
            self.add(pixels, time);
        }
        Ok(())
    }

    /// The sheet, and what there is to say about it.
    fn finish(mut self, about_keys: Option<String>) -> Answer {
        let mut note = format!(
            "{} pictures in {:.1} seconds, from left to right and from top to bottom. Each has its number and its time.",
            self.taken, self.time
        );
        if let Some(why) = &self.ended_early {
            note += &format!(" The recording ended early: {why}");
        }
        match self.changed_last {
            None if self.taken > 1 => note += " Nothing changed in that time.",
            Some((number, time)) if number < self.taken => {
                note += &format!(" Nothing changed after picture {number} ({time:.2} s).");
            }
            _ => {}
        }
        if self.window.hidden && play::one_colour(&self.last.0, self.last.1, self.last.2) {
            note += &format!(" {}", play::blank_note(self.window.hwnd));
        }
        if let Some(about) = about_keys {
            note += &format!(" {about}");
        }
        if self.part.is_none() {
            // the next wait_for_change compares with what the window looked like at the end
            let png = picture::encode_png(&self.last.0, self.last.1, self.last.2);
            self.window.remember(&Answer::Image(png));
        }
        Answer::ImageWithNote(self.sheet.png(self.taken), note)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_can_be_asked_for() {
        let wish = |seconds, pictures| {
            Wish {
                seconds,
                pictures,
                part: [None; 4],
                keys: None,
                keys_seconds: 0.1,
            }
            .pause()
        };
        assert_eq!(wish(2.0, 9), Ok(0.25));
        assert_eq!(wish(0.5, 11), Ok(0.05), "20 a second are fine");
        for (seconds, pictures) in [
            (0.0, 9),
            (10.1, 9),
            (f64::NAN, 9),
            (2.0, 1),
            (2.0, 17),
            (0.5, 16),
        ] {
            assert!(wish(seconds, pictures).is_err(), "{seconds} {pictures}");
        }
    }

    #[test]
    fn the_pictures_fill_the_sheet() {
        for (width, height) in [(656, 399), (1920, 1080), (400, 900), (3840, 600), (120, 80)] {
            for pictures in 2..=MOST_PICTURES as i32 {
                let grid = grid(pictures, width, height);
                let rows = (pictures + grid.columns - 1) / grid.columns;
                assert!(
                    GAP + grid.columns * (grid.width + GAP) <= SHEET.0
                        && GAP + rows * (grid.height + LABEL + GAP) <= SHEET.1,
                    "{grid:?}"
                );
                assert!(
                    grid.width <= width && grid.height <= height,
                    "never bigger than they are"
                );
            }
        }
        assert_eq!(grid(9, 1920, 1080).columns, 3);
        assert_eq!(
            grid(5, 400, 200),
            Grid {
                columns: 2,
                width: 400,
                height: 200
            },
            "small ones keep their size"
        );
    }

    #[test]
    fn a_part_is_cut_out() {
        let pixels: Pixels = (
            (0..4 * 3).flat_map(|number| [number as u8; 4]).collect(),
            4,
            3,
        );
        let part = cut(
            &pixels,
            wait::Area {
                x: 1,
                y: 1,
                width: 2,
                height: 2,
            },
        );
        assert_eq!(
            part,
            (
                [5u8, 6, 9, 10]
                    .iter()
                    .flat_map(|number| [*number; 4])
                    .collect(),
                2,
                2
            )
        );
    }
}
