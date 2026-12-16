//! picture.rs - a window's picture as PNG bytes (like capture_pixels and
//! encode_png in mime/actions.py). Kept in memory only, never saved to disk
//! (the one exception: handed.rs).
//!
//! PrintWindow asks the window to draw itself into a picture of its own, so
//! it works even when other windows cover it, and the screen isn't touched.

use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateSolidBrush, DIB_RGB_COLORS, DeleteDC, DeleteObject, FillRect, GetDC, GetDIBits, HALFTONE,
    HBITMAP, HDC, ReleaseDC, SRCCOPY, SelectObject, SetBrushOrgEx, SetStretchBltMode, StretchBlt,
    StretchDIBits,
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

/// Some windows in one small picture, for the preview.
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
    let (full_width, full_height) = (
        windows.iter().map(|(_, rect)| rect.2).max()? - x,
        windows.iter().map(|(_, rect)| rect.3).max()? - y,
    );
    let scale = (fit.0 as f64 / full_width as f64)
        .min(fit.1 as f64 / full_height as f64)
        .min(1.0);
    let small = |length: i32| ((length as f64 * scale) as i32).max(1);
    let (width, height) = (small(full_width), small(full_height));
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    unsafe {
        let screen = GetDC(None);
        let (result, memory) = (
            CreateCompatibleDC(Some(screen)),
            CreateCompatibleDC(Some(screen)),
        );
        let result_bitmap = CreateCompatibleBitmap(screen, width, height);
        let old_result = SelectObject(result, result_bitmap.into());
        let brush = CreateSolidBrush(COLORREF(background));
        FillRect(
            result,
            &RECT {
                left: 0,
                top: 0,
                right: width,
                bottom: height,
            },
            brush,
        );
        let _ = DeleteObject(brush.into());
        SetStretchBltMode(result, HALFTONE); // smooth when shrinking
        let _ = SetBrushOrgEx(result, 0, 0, None);
        for &(hwnd, (left, top, right, bottom)) in windows.iter().rev() {
            let bitmap = CreateCompatibleBitmap(screen, right - left, bottom - top);
            let old = SelectObject(memory, bitmap.into());
            if print(hwnd, memory, bitmap, right - left, bottom - top) {
                let place = |length: i32| (length as f64 * scale) as i32;
                let _ = StretchBlt(
                    result,
                    place(left - x),
                    place(top - y),
                    small(right - left),
                    small(bottom - top),
                    Some(memory),
                    0,
                    0,
                    right - left,
                    bottom - top,
                    SRCCOPY,
                );
            }
            SelectObject(memory, old);
            let _ = DeleteObject(bitmap.into());
        }
        SelectObject(result, old_result); // (GetDIBits wants the bitmap free)
        GetDIBits(
            result,
            result_bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut header_of(width, height),
            DIB_RGB_COLORS,
        );
        let _ = DeleteObject(result_bitmap.into());
        let _ = DeleteDC(memory);
        let _ = DeleteDC(result);
        ReleaseDC(None, screen);
    }
    Some(Frame {
        pixels,
        width,
        height,
        x,
        y,
        scale,
    })
}

/// Have the window draw itself into our picture. If the inside stays blank and
/// its program can hand over its picture (handed.rs), that one is put there.
fn print(hwnd: HWND, memory: HDC, bitmap: HBITMAP, width: i32, height: i32) -> bool {
    if !unsafe { PrintWindow(hwnd, memory, PW_RENDERFULLCONTENT) }.as_bool() {
        return false;
    }
    let pid = win32::process_id(hwnd);
    if !handed::is_ready(pid) {
        return true;
    }
    let (left, top, inside_width, inside_height) = win32::inside(hwnd);
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    unsafe {
        GetDIBits(
            memory,
            bitmap,
            0,
            height as u32,
            Some(pixels.as_mut_ptr().cast()),
            &mut header_of(width, height),
            DIB_RGB_COLORS,
        )
    };
    if inside_width < 1
        || inside_height < 1
        || !one_colour(
            &pixels,
            width,
            (left, top, left + inside_width, top + inside_height),
        )
    {
        return true;
    }
    if let Some(picture) = handed::ask(pid) {
        unsafe {
            SetStretchBltMode(memory, HALFTONE);
            let _ = SetBrushOrgEx(memory, 0, 0, None);
            StretchDIBits(
                memory,
                left,
                top,
                inside_width,
                inside_height,
                0,
                0,
                picture.width,
                picture.height,
                Some(picture.pixels.as_ptr().cast()),
                &header_of(picture.width, picture.height),
                DIB_RGB_COLORS,
                SRCCOPY,
            );
        }
    }
    true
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

/// The window's pixels: (blue, green, red, unused) 4 bytes each, row by row
/// from the top, plus width and height. None if PrintWindow failed
/// or the window doesn't react.
pub fn capture_pixels(hwnd: HWND) -> Option<(Vec<u8>, u32, u32)> {
    let (left, top, right, bottom) = win32::window_rect(hwnd);
    let (width, height) = (right - left, bottom - top);
    if width <= 0 || height <= 0 || !win32::reacts(hwnd) {
        return None;
    }
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, bitmap.into());
        let printed = print(hwnd, memory, bitmap, width, height);
        if printed {
            let mut header = header_of(width, height);
            GetDIBits(
                memory,
                bitmap,
                0,
                height as u32,
                Some(pixels.as_mut_ptr().cast()),
                &mut header,
                DIB_RGB_COLORS,
            );
        }
        SelectObject(memory, old);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(memory);
        ReleaseDC(None, screen);
        if !printed {
            return None;
        }
    }
    Some((pixels, width as u32, height as u32))
}

/// The window's pixels like capture_pixels, but never a half-drawn picture.
/// Now and then PrintWindow returns a window only partly drawn (about 1 in 6
/// for a text box with 200 lines, found in Rust step 12; the Python version
/// has it too). So: pictures until two in a row are the same, at most
/// SETTLE_TRIES; if none match, the one seen most often.
pub fn steady_pixels(hwnd: HWND) -> Option<(Vec<u8>, u32, u32)> {
    steady(&|| capture_pixels(hwnd))
}

/// The same for pictures taken in another way.
pub fn steady<T: PartialEq>(take: &dyn Fn() -> Option<T>) -> Option<T> {
    settle(take, SETTLE_TRIES)
}

/// The window's pixels with a 0 in each unused fourth byte, so two pictures can
/// simply be compared.
pub fn comparable_pixels(hwnd: HWND) -> Option<(Vec<u8>, u32, u32)> {
    let (mut pixels, width, height) = capture_pixels(hwnd)?;
    pixels
        .as_chunks_mut::<4>()
        .0
        .iter_mut()
        .for_each(|pixel| pixel[3] = 0);
    Some((pixels, width, height))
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
