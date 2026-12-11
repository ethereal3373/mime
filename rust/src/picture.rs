//! picture.rs - a window's picture as PNG bytes (like capture_pixels and
//! encode_png in mime/actions.py). Kept in memory only, never saved to disk.
//!
//! PrintWindow asks the window to draw itself into a picture of its own, so
//! it works even when other windows cover it, and the screen isn't touched.

use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Gdi::{
    BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleBitmap, CreateCompatibleDC, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, GetDC, GetDIBits, ReleaseDC, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};

use crate::win32;

/// Needed for apps drawn with DirectX (Notepad on Windows 11, Office...).
const PW_RENDERFULLCONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);

/// The window's pixels: (blue, green, red, unused) 4 bytes each, row by row
/// from the top, plus width and height. None if PrintWindow failed.
pub fn capture_pixels(hwnd: HWND) -> Option<(Vec<u8>, u32, u32)> {
    let (left, top, right, bottom) = win32::window_rect(hwnd);
    let (width, height) = (right - left, bottom - top);
    if width <= 0 || height <= 0 {
        return None;
    }
    let mut pixels = vec![0u8; width as usize * height as usize * 4];
    unsafe {
        let screen = GetDC(None);
        let memory = CreateCompatibleDC(Some(screen));
        let bitmap = CreateCompatibleBitmap(screen, width, height);
        let old = SelectObject(memory, bitmap.into());
        let printed = PrintWindow(hwnd, memory, PW_RENDERFULLCONTENT).as_bool();
        if printed {
            let mut header = BITMAPINFO {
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
            };
            GetDIBits(memory, bitmap, 0, height as u32, Some(pixels.as_mut_ptr().cast()), &mut header, DIB_RGB_COLORS);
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
    settle(|| capture_pixels(hwnd), SETTLE_TRIES)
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
                crc = if crc & 1 != 0 { (crc >> 1) ^ 0xEDB8_8320 } else { crc >> 1 };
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
        for pixel in row.chunks_exact(4) {
            rows.extend_from_slice(&[pixel[2], pixel[1], pixel[0]]);
        }
    }
    let mut header = Vec::with_capacity(13);
    header.extend_from_slice(&width.to_be_bytes());
    header.extend_from_slice(&height.to_be_bytes());
    header.extend_from_slice(&[8, 2, 0, 0, 0]); // 8 bits, RGB, standard settings

    let mut png = b"\x89PNG\r\n\x1a\n".to_vec();
    chunk(&mut png, b"IHDR", &header);
    chunk(&mut png, b"IDAT", &miniz_oxide::deflate::compress_to_vec_zlib(&rows, 6));
    chunk(&mut png, b"IEND", b"");
    png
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
        let rows = miniz_oxide::inflate::decompress_to_vec_zlib(&png[41..41 + data_length]).unwrap();
        assert_eq!(rows, vec![0, 3, 2, 1, 30, 20, 10]);
    }
}
