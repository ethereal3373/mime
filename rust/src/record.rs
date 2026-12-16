//! record.rs - record_window: a short recording of a window, as ONE picture.
//!
//! A single picture doesn't show whether a jump looks right. Claude can't watch a
//! video, but it can read a sheet: the pictures side by side, each with its number
//! and its time. Mime takes them in the same way as a screenshot. Each is made
//! small at once, and nothing is ever written to disk.

use std::sync::atomic::{AtomicBool, Ordering};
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
const LONGEST: f64 = 10.0;
const MOST_PICTURES: i64 = 16;
const MOST_PER_SECOND: f64 = 20.0;
/// The sheet is at most this big: bigger pictures are made smaller before Claude sees them.
const SHEET: (i32, i32) = (1500, 1200);
const GAP: i32 = 8;
const LABEL: i32 = 22;

pub struct Wish {
    pub seconds: f64,
    pub pictures: i64,
    /// Only this part of the window: x, y, width, height.
    pub part: [Option<i64>; 4],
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

/// Presses the keys; gives the sentence about it, or why it didn't work.
type Press<'a> = &'a (dyn Fn() -> Result<Answer, String> + Sync);

/// Record, and (if wanted) hold keys for some seconds from the first picture on.
pub fn record_with(
    safety: &Safety,
    window: &Window,
    wish: &Wish,
    keys: Option<(f64, Press)>,
) -> Result<Answer, String> {
    let (started, over) = (AtomicBool::new(false), AtomicBool::new(false));
    let Some((held, press)) = keys else {
        return record(safety, window, wish, &started);
    };
    if !(held > 0.0 && held <= wish.seconds) {
        return Err("keys_seconds must be more than 0, and not longer than the recording.".into());
    }
    std::thread::scope(|scope| {
        // Another thread presses them, so that the pictures go on meanwhile.
        let pressing = scope.spawn(|| {
            while !started.load(Ordering::SeqCst) {
                if over.load(Ordering::SeqCst) {
                    return None; // (it never began)
                }
                std::thread::sleep(Duration::from_millis(2));
            }
            Some(press())
        });
        let recorded = record(safety, window, wish, &started);
        over.store(true, Ordering::SeqCst);
        let pressed = pressing
            .join()
            .unwrap_or_else(|_| Some(Err("Pressing the keys failed unexpectedly.".into())));
        match (recorded?, pressed) {
            (_, Some(Err(error))) => Err(error),
            (Answer::ImageWithNote(sheet, note), Some(Ok(Answer::Text(about)))) => {
                Ok(Answer::ImageWithNote(sheet, format!("{note} {about}")))
            }
            (answer, _) => Ok(answer),
        }
    })
}

/// `started` becomes true after the first picture.
fn record(
    safety: &Safety,
    window: &Window,
    wish: &Wish,
    started: &AtomicBool,
) -> Result<Answer, String> {
    let pause = wish.pause()?;
    (window.check)()?;
    const FAILED: &str = "The picture failed (the window may just have closed).";
    let first = (window.take)().ok_or_else(|| picture::why_not(window.hwnd, FAILED))?;
    let begin = Instant::now();
    started.store(true, Ordering::SeqCst);
    let part = wait::part_of(&wish.part, &first)?;
    let size = part.map_or((first.1 as i32, first.2 as i32), |part| {
        (part.width as i32, part.height as i32)
    });
    let mut sheet = Sheet::new(
        grid(wish.pictures as i32, size.0, size.1),
        wish.pictures as i32,
    )
    .ok_or("There is not enough memory for the recording.")?;
    let dpi = look::dpi_of(window.hwnd);
    let (mut last, mut taken, mut changed_last, mut time) = (first, 1, None, 0.0);
    let show = |sheet: &mut Sheet, number: i32, time: f64, pixels: &Pixels| {
        let label = format!("{}   {time:.2} s", number + 1);
        // (a window that got smaller meanwhile: what is left of the part, or all of it)
        let fits = part.filter(|part| {
            part.x + part.width <= pixels.1 as usize && part.y + part.height <= pixels.2 as usize
        });
        match fits {
            Some(part) => sheet.add(number, &label, &cut(pixels, part)),
            None => sheet.add(number, &label, pixels),
        }
    };
    show(&mut sheet, 0, 0.0, &last);
    let mut ended = None;
    for number in 1..wish.pictures {
        let next = begin + Duration::from_secs_f64(pause * number as f64);
        wait::nap(safety, next.saturating_duration_since(Instant::now()));
        if safety.is_stopped() {
            return Err(safety.stopped_refusal());
        }
        if mcp::call_is_over() {
            return Err("Cancelled.".into());
        }
        if !win32::is_window(window.hwnd) {
            ended = Some(format!(
                "The window closed after {:.1} seconds.",
                begin.elapsed().as_secs_f64()
            ));
            break;
        }
        (window.check)()?;
        let now = begin.elapsed().as_secs_f64();
        let Some(pixels) = (window.take)() else {
            ended = Some(
                picture::why_not(window.hwnd, "The window closed, or a picture failed.")
                    .replace(" Try again in a few seconds.", ""),
            );
            break;
        };
        if wait::difference(
            &last,
            &pixels,
            part.or_else(|| wait::inner_area(window.hwnd)),
            dpi,
        )
        .is_some()
        {
            changed_last = Some((taken + 1, now));
        }
        show(&mut sheet, taken, now, &pixels);
        (last, taken, time) = (pixels, taken + 1, now);
    }
    let mut note = format!(
        "{taken} pictures in {time:.1} seconds, from left to right and from top to bottom. Each has its number and its time."
    );
    if let Some(why) = ended {
        note = format!("{note} The recording ended early: {why}");
    }
    match changed_last {
        None if taken > 1 => note += " Nothing changed in that time.",
        Some((number, time)) if number < taken => {
            note += &format!(" Nothing changed after picture {number} ({time:.2} s).")
        }
        _ => {}
    }
    if window.hidden && play::one_colour(&last.0, last.1, last.2) {
        note = format!("{note} {}", play::blank_note(window.hwnd));
    }
    if part.is_none() {
        // the next wait_for_change compares with what the window looked like at the end
        wait::remember(
            window.hwnd,
            &picture::encode_png(&last.0, last.1, last.2),
            &(window.family)(),
        );
    }
    Ok(Answer::ImageWithNote(sheet.png(taken), note))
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
