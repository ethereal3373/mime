//! picture.rs - a window's picture, as pixels and as PNG bytes. Kept in memory only,
//! never saved to disk (the one exception: handed.rs).
//!
//! PrintWindow asks the window to draw itself into a picture of its own, so
//! it works even when other windows cover it, and the screen isn't touched.

use std::time::{Duration, Instant};

use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateSolidBrush, DCX_CACHE, DCX_WINDOW, DIB_RGB_COLORS, DeleteDC, DeleteObject, FillRect,
    GetDC, GetDCEx, GetDIBits, HALFTONE, HBITMAP, HDC, HGDIOBJ, ReleaseDC, SRCCOPY, SelectObject,
    SetBrushOrgEx, SetStretchBltMode, StretchBlt, StretchDIBits,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};

use crate::handed;
use crate::win32;

pub const NO_REACTION: &str = "The program doesn't react right now: it is busy, or stuck. So there is no picture of it. Try again in a few seconds.";

/// Why a picture failed: the program doesn't react, or else what `otherwise` says.
pub fn why_not(hwnd: HWND, otherwise: &str) -> String {
    let stuck = win32::is_window(hwnd) && !win32::reacts(hwnd);
    if stuck {
        NO_REACTION.into()
    } else {
        otherwise.into()
    }
}

/// Needed for apps drawn with DirectX (Notepad on Windows 11, Office...).
const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

/// How our pixels are laid out: 4 bytes each, the top row first.
pub fn header_of(width: i32, height: i32) -> BITMAPINFO {
    BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width,
            biHeight: -height, // negative = top row first
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        },
        ..Default::default()
    }
}

// --- a picture in memory that Windows can draw into ----------------------------------------------

/// Windows gives everything back by itself when this goes out of use.
struct Surface {
    dc: HDC,
    bitmap: HBITMAP,
    /// What was selected before: Windows wants it back at the end.
    old: HGDIOBJ,
    width: i32,
    height: i32,
}

impl Surface {
    fn new(width: i32, height: i32) -> Option<Surface> {
        if width <= 0 || height <= 0 {
            return None;
        }
        // SAFETY: plain GDI calls with handles made right here. `drop` gives back what is
        // kept, and a failure (a null handle) is checked before anything uses it.
        unsafe {
            let screen = GetDC(None);
            let dc = CreateCompatibleDC(Some(screen));
            let bitmap = CreateCompatibleBitmap(screen, width, height);
            ReleaseDC(None, screen);
            if dc.is_invalid() || bitmap.is_invalid() {
                let _ = DeleteDC(dc);
                let _ = DeleteObject(bitmap.into());
                return None;
            }
            let old = SelectObject(dc, bitmap.into());
            SetStretchBltMode(dc, HALFTONE); // smooth when shrinking
            let _ = SetBrushOrgEx(dc, 0, 0, None); // (HALFTONE needs this after it)
            Some(Surface {
                dc,
                bitmap,
                old,
                width,
                height,
            })
        }
    }

    /// Its pixels: (blue, green, red, 0) each, the top row first.
    fn pixels(&self) -> Vec<u8> {
        let mut pixels = vec![0u8; self.width as usize * self.height as usize * 4];
        // SAFETY: `pixels` has room for exactly what the header describes. GetDIBits wants
        // the bitmap not to be selected meanwhile.
        unsafe {
            SelectObject(self.dc, self.old);
            GetDIBits(
                self.dc,
                self.bitmap,
                0,
                self.height as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut header_of(self.width, self.height),
                DIB_RGB_COLORS,
            );
            SelectObject(self.dc, self.bitmap.into());
        }
        let (all, _) = pixels.as_chunks_mut::<4>();
        all.iter_mut().for_each(|pixel| pixel[3] = 0); // (Windows leaves anything in there)
        pixels
    }

    /// Put pixels (as `pixels` gives them) into a place, stretched to its size.
    fn put(&self, place: Place, pixels: &[u8], width: i32, height: i32) {
        assert!(pixels.len() >= width as usize * height as usize * 4);
        // SAFETY: `pixels` holds everything the header describes (checked above).
        unsafe {
            StretchDIBits(
                self.dc,
                place.x,
                place.y,
                place.width,
                place.height,
                0,
                0,
                width,
                height,
                Some(pixels.as_ptr().cast()),
                &header_of(width, height),
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    }

    /// Copy all of another one into a place, stretched to its size.
    fn put_surface(&self, place: Place, other: &Surface) {
        // SAFETY: both stay alive during the call.
        unsafe {
            let _ = StretchBlt(
                self.dc,
                place.x,
                place.y,
                place.width,
                place.height,
                Some(other.dc),
                0,
                0,
                other.width,
                other.height,
                SRCCOPY,
            );
        }
    }

    fn fill(&self, color: u32) {
        let all = RECT {
            left: 0,
            top: 0,
            right: self.width,
            bottom: self.height,
        };
        // SAFETY: the brush is made and deleted right here.
        unsafe {
            let brush = CreateSolidBrush(COLORREF(color));
            FillRect(self.dc, &all, brush);
            let _ = DeleteObject(brush.into());
        }
    }
}

impl Drop for Surface {
    fn drop(&mut self) {
        // SAFETY: made in `new`, given back only here.
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteObject(self.bitmap.into());
            let _ = DeleteDC(self.dc);
        }
    }
}

/// A part of a picture.
#[derive(Clone, Copy)]
struct Place {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

// --- the picture of one window --------------------------------------------------------------------

/// How often a picture is taken again until it is proven complete, and for how long.
const PROOF_TRIES: usize = 8;
const PROOF_TIME: Duration = Duration::from_millis(150);

/// The window as it looks now. None if it doesn't react or can't be photographed.
///
/// Windows has two ways, each with a flaw:
///   - PrintWindow with "full content" sees everything, but it copies the window WHILE
///     the program draws it. Of a text box with 200 lines, more than half of the
///     pictures were cut off somewhere (measured 2026-12-16), often twice at the same line.
///   - A plain copy of the window is always complete, but it has no title bar, and it is
///     blank where a program draws with DirectX.
///
/// So both are taken: where they agree, the picture is proven complete.
fn photograph(hwnd: HWND) -> Option<Surface> {
    let (left, top, right, bottom) = win32::window_rect(hwnd);
    if !win32::reacts(hwnd) {
        return None;
    }
    let (full, plain) = (
        Surface::new(right - left, bottom - top)?,
        Surface::new(right - left, bottom - top)?,
    );
    let (x, y, width, height) = win32::inside(hwnd);
    let inside = Place {
        x,
        y,
        width,
        height,
    };
    let started = Instant::now();
    for attempt in 1.. {
        // SAFETY: draws the window into our own surface.
        if !unsafe { PrintWindow(hwnd, full.dc, PW_RENDERFULLCONTENT) }.as_bool() {
            return None;
        }
        if width < 1 || height < 1 || attempt == PROOF_TRIES || started.elapsed() > PROOF_TIME {
            break;
        }
        copy_plainly(hwnd, &plain);
        let pixels = plain.pixels();
        if same_inside(&full.pixels(), &pixels, full.width, inside) {
            break; // proven
        }
        if one_colour(&pixels, full.width, (x, y, x + width, y + height)) {
            break; // drawn with DirectX: nothing to compare with
        }
    }
    hand_over(hwnd, &full, inside);
    Some(full)
}

/// Copy what Windows keeps of the window, without asking its program.
fn copy_plainly(hwnd: HWND, to: &Surface) {
    // SAFETY: the window's DC is given back right after the copy.
    unsafe {
        let window = GetDCEx(Some(hwnd), None, DCX_WINDOW | DCX_CACHE);
        let _ = BitBlt(
            to.dc,
            0,
            0,
            to.width,
            to.height,
            Some(window),
            0,
            0,
            SRCCOPY,
        );
        ReleaseDC(Some(hwnd), window);
    }
}

/// Are two pictures of the same size equal inside the window's frame?
fn same_inside(one: &[u8], other: &[u8], width: i32, inside: Place) -> bool {
    (inside.y..inside.y + inside.height).all(|y| {
        let at = |x: i32| (y * width + x) as usize * 4;
        let row = at(inside.x)..at(inside.x + inside.width);
        one.get(row.clone()) == other.get(row)
    })
}

/// If the inside stayed blank and the program can hand over its picture
/// (handed.rs), that one is put there.
fn hand_over(hwnd: HWND, surface: &Surface, inside: Place) {
    let pid = win32::process_id(hwnd);
    let Place {
        x,
        y,
        width,
        height,
    } = inside;
    if width < 1 || height < 1 || !handed::is_ready(pid) {
        return;
    }
    if one_colour(
        &surface.pixels(),
        surface.width,
        (x, y, x + width, y + height),
    ) && let Some(picture) = handed::ask(pid)
    {
        surface.put(inside, &picture.pixels, picture.width, picture.height);
    }
}

/// True if this part of the picture (left, top, right, bottom) has a single colour.
pub fn one_colour(pixels: &[u8], width: i32, part: (i32, i32, i32, i32)) -> bool {
    let at = |x: i32, y: i32| {
        let place = (y * width + x) as usize * 4;
        pixels.get(place..place + 3)
    };
    let first = at(part.0, part.1);
    (part.1..part.3).all(|y| (part.0..part.2).all(|x| at(x, y) == first))
}

// --- several windows, for the preview ---------------------------------------------------------------

/// Some windows in one small picture.
pub struct Frame {
    pub pixels: Vec<u8>,
    pub width: i32,
    pub height: i32,
    /// The screen position of its top-left corner, and how much it was shrunk.
    pub x: i32,
    pub y: i32,
    pub scale: f64,
}

/// The windows (front to back) as they lie over each other, e.g. a game and its
/// error message, shrunk to fit. None if all of them are minimized.
pub fn compose(windows: &[HWND], fit: (i32, i32), background: u32) -> Option<Frame> {
    let windows: Vec<(HWND, (i32, i32, i32, i32))> = windows
        .iter()
        .filter(|&&hwnd| !win32::is_minimized(hwnd) && win32::reacts(hwnd))
        .map(|&hwnd| (hwnd, win32::window_rect(hwnd)))
        .filter(|(_, (left, top, right, bottom))| right > left && bottom > top)
        .collect();
    let x = windows.iter().map(|(_, rect)| rect.0).min()?;
    let y = windows.iter().map(|(_, rect)| rect.1).min()?;
    let full_width = windows.iter().map(|(_, rect)| rect.2).max()? - x;
    let full_height = windows.iter().map(|(_, rect)| rect.3).max()? - y;
    let scale = (fit.0 as f64 / full_width as f64)
        .min(fit.1 as f64 / full_height as f64)
        .min(1.0);
    let scaled = |length: i32| (length as f64 * scale) as i32;
    let result = Surface::new(scaled(full_width).max(1), scaled(full_height).max(1))?;
    result.fill(background);
    for &(hwnd, (left, top, ..)) in windows.iter().rev() {
        if let Some(picture) = photograph(hwnd) {
            let place = Place {
                x: scaled(left - x),
                y: scaled(top - y),
                width: scaled(picture.width).max(1),
                height: scaled(picture.height).max(1),
            };
            result.put_surface(place, &picture);
        }
    }
    let (pixels, width, height) = (result.pixels(), result.width, result.height);
    Some(Frame {
        pixels,
        width,
        height,
        x,
        y,
        scale,
    })
}

// --- pictures to look at and to compare ---------------------------------------------------------------

/// The window's pixels (blue, green, red, 0), row by row from the top, plus width and
/// height. None if it doesn't react or can't be photographed.
pub fn pixels_of(hwnd: HWND) -> Option<(Vec<u8>, u32, u32)> {
    let picture = photograph(hwnd)?;
    Some((
        picture.pixels(),
        picture.width as u32,
        picture.height as u32,
    ))
}

/// The same, taken until two in a row are equal: for windows that `photograph` can't
/// prove complete, and not in the middle of a movement that is about to end.
pub fn steady_pixels(hwnd: HWND) -> Option<(Vec<u8>, u32, u32)> {
    steady(&|| pixels_of(hwnd))
}

/// The same for pictures taken in another way.
pub fn steady<T: PartialEq>(take: &dyn Fn() -> Option<T>) -> Option<T> {
    settle(take, SETTLE_TRIES)
}

/// How many pictures steady_pixels takes at most.
const SETTLE_TRIES: usize = 5;

/// Take things until two in a row are equal (that one), at most `tries`;
/// otherwise the one seen most often (the later one when as often).
/// None if taking failed.
fn settle<T: PartialEq>(mut take: impl FnMut() -> Option<T>, tries: usize) -> Option<T> {
    let mut seen: Vec<T> = Vec::new();
    for _ in 0..tries {
        let next = take()?;
        if seen.last() == Some(&next) {
            return Some(next);
        }
        seen.push(next);
    }
    let count = |item: &T| seen.iter().filter(|other| *other == item).count();
    let best = (0..seen.len()).max_by_key(|&index| (count(&seen[index]), index))?;
    Some(seen.swap_remove(best))
}

/// The PNG checksum (CRC-32), the same one Python's zlib.crc32 computes.
fn crc32(parts: &[&[u8]]) -> u32 {
    let mut crc = 0xFFFF_FFFFu32;
    for part in parts {
        for &byte in *part {
            crc ^= byte as u32;
            for _ in 0..8 {
                crc = if crc & 1 != 0 {
                    (crc >> 1) ^ 0xEDB8_8320
                } else {
                    crc >> 1
                };
            }
        }
    }
    !crc
}

fn chunk(png: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    png.extend_from_slice(&(data.len() as u32).to_be_bytes());
    png.extend_from_slice(kind);
    png.extend_from_slice(data);
    png.extend_from_slice(&crc32(&[kind, data]).to_be_bytes());
}

/// Raw 32-bit BGRA pixels -> PNG bytes (8-bit RGB, no transparency), the same
/// layout as the Python version makes.
pub fn encode_png(bgra: &[u8], width: u32, height: u32) -> Vec<u8> {
    let stride = width as usize * 3;
    let mut rows = Vec::with_capacity((stride + 1) * height as usize);
    for row in bgra.chunks_exact(width as usize * 4) {
        rows.push(0); // "filter type 0": the row as it is
        for pixel in row.as_chunks::<4>().0 {
            rows.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
        }
    }
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]); // 8 bits, RGB, standard settings

    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut png, b"IHDR", &header);
    chunk(
        &mut png,
        b"IDAT",
        &miniz_oxide::deflate::compress_to_vec_zlib(&rows, 6),
    );
    chunk(&mut png, b"IEND", b"");
    png
}

/// A PNG made by encode_png (no others) -> its pixels, as comparable_pixels gives them.
pub fn decode_png(png: &[u8]) -> Option<(Vec<u8>, u32, u32)> {
    let number = |at: usize| Some(u32::from_be_bytes(png.get(at..at + 4)?.try_into().ok()?));
    let (width, height, length) = (number(16)?, number(20)?, number(33)? as usize);
    let rows = miniz_oxide::inflate::decompress_to_vec_zlib(png.get(41..41 + length)?).ok()?;
    let mut pixels = Vec::with_capacity(width as usize * height as usize * 4);
    for row in rows.chunks_exact(width as usize * 3 + 1) {
        for pixel in row[1..].as_chunks::<3>().0 {
            pixels.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 0]);
        }
    }
    (pixels.len() == width as usize * height as usize * 4).then_some((pixels, width, height))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settle_waits_for_two_alike() {
        // half-drawn (1, 2) first, then the whole picture (3) twice
        let mut pictures = vec![1, 2, 3, 3, 9].into_iter();
        assert_eq!(settle(|| pictures.next(), 5), Some(3));
        let mut changing = vec![1, 2, 1, 3, 4].into_iter(); // never two alike: the most frequent
        assert_eq!(settle(|| changing.next(), 5), Some(1));
        let mut ties = vec![1, 2, 3].into_iter(); // all once: the latest
        assert_eq!(settle(|| ties.next(), 3), Some(3));
        let mut failing = vec![Some(1), None].into_iter();
        assert_eq!(settle(|| failing.next().flatten(), 5), None);
    }

    #[test]
    fn only_the_inside_is_compared() {
        // 4 x 3 pixels; the inside is the two in the middle
        let inside = Place {
            x: 1,
            y: 1,
            width: 2,
            height: 1,
        };
        let one = vec![7u8; 4 * 3 * 4];
        let mut other = one.clone();
        other[0] = 9; // the frame: not compared
        assert!(same_inside(&one, &other, 4, inside));
        other[(4 + 2) * 4] = 9;
        assert!(!same_inside(&one, &other, 4, inside));
        // a window that got smaller meanwhile: not equal, and no crash
        assert!(!same_inside(&one, &one[..20], 4, inside));
    }

    #[test]
    fn a_surface_keeps_what_is_put_into_it() {
        let surface = Surface::new(3, 2).unwrap();
        surface.fill(0x0000_FF00); // green, the Windows way (0x00BBGGRR)
        surface.put(
            Place {
                x: 1,
                y: 0,
                width: 1,
                height: 1,
            },
            &[10, 20, 30, 0],
            1,
            1,
        );
        let pixels = surface.pixels();
        assert_eq!(pixels[..12], [0, 255, 0, 0, 10, 20, 30, 0, 0, 255, 0, 0]);
        assert_eq!(pixels, surface.pixels(), "reading changes nothing");
        assert!(Surface::new(0, 5).is_none() && Surface::new(5, -1).is_none());
    }

    #[test]
    fn crc_matches_zlib() {
        // zlib.crc32(b"IEND") == 0xAE426082, the end of every PNG file
        assert_eq!(crc32(&[b"IEND"]), 0xAE42_6082);
    }

    #[test]
    fn a_two_pixel_png_unpacks_to_the_same_colours() {
        let bgra = [1, 2, 3, 0, 10, 20, 30, 0]; // two pixels, blue-green-red order
        let png = encode_png(&bgra, 2, 1);
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        let data_length = u32::from_be_bytes(png[33..37].try_into().unwrap()) as usize;
        let rows =
            miniz_oxide::inflate::decompress_to_vec_zlib(&png[41..41 + data_length]).unwrap();
        assert_eq!(rows, vec![0, 3, 2, 1, 30, 20, 10]);
        assert_eq!(decode_png(&png), Some((bgra.to_vec(), 2, 1)));
        assert_eq!(decode_png(&png[..45]), None);
    }
}
