//! handed.rs - pictures that a hidden program hands over itself.
//!
//! Windows drawn with OpenGL (and some with older Direct3D) can't be
//! photographed on the invisible desktop: there the graphics driver doesn't give
//! their pictures to Windows at all (docs/opengl-pictures.md). But Claude builds
//! these programs, so it can add a small helper to them (skills/run-hidden/).
//!
//! They talk through three small files in a folder of their own, named in the
//! environment variable MIME_PICTURES, which only programs started by Mime get:
//!
//!     <process id>.ready     made by the program at its start: "I have the helper"
//!     <process id>.want      made by Mime: "please"
//!     <process id>.picture   made by the program: one line of text
//!                            "MIME <width> <height> RGBA up" (or "down": the top
//!                            row first), then 4 bytes for each pixel
//!
//! Mime asks only when the window's own picture is blank. It deletes a picture as
//! soon as it has read it, and the folder after the last program has ended.

use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant};

const VARIABLE: &str = "MIME_PICTURES";
const NAME: &str = "mime-pictures-";
/// A program that draws at all answers within a few of its pictures.
const PATIENCE: Duration = Duration::from_secs(1);
/// Wider or higher is no window.
const MOST_PIXELS: usize = 8192;

static FOLDER: Mutex<Option<PathBuf>> = Mutex::new(None);
/// One question at a time (the preview asks too).
static ASKING: Mutex<()> = Mutex::new(());

fn folder() -> Option<PathBuf> {
    FOLDER.lock().unwrap_or_else(|p| p.into_inner()).clone()
}

/// For a program that starts now: the variable's name and its value. None if
/// the folder can't be made (then it just runs without).
pub fn variable() -> Option<(&'static str, PathBuf)> {
    let mut folder = FOLDER.lock().unwrap_or_else(|p| p.into_inner());
    if folder.is_none() {
        let new = std::env::temp_dir().join(format!("{NAME}{}", std::process::id()));
        std::fs::create_dir_all(&new).ok()?;
        *folder = Some(new);
    }
    folder.clone().map(|folder| (VARIABLE, folder))
}

/// Nothing runs any more.
pub fn tidy_up() {
    if let Some(folder) = FOLDER.lock().unwrap_or_else(|p| p.into_inner()).take() {
        let _ = std::fs::remove_dir_all(folder);
    }
}

/// At the start: folders that a crash left behind.
pub fn remove_leftovers() {
    let Ok(entries) = std::fs::read_dir(std::env::temp_dir()) else {
        return;
    };
    for entry in entries.flatten() {
        let name = entry.file_name();
        let Some(pid) = name
            .to_str()
            .and_then(|name| name.strip_prefix(NAME))
            .and_then(|pid| pid.parse().ok())
        else {
            continue;
        };
        if !crate::win32::process_name(pid)
            .to_lowercase()
            .starts_with("mime")
        {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// Has this program the helper?
pub fn is_ready(pid: u32) -> bool {
    folder().is_some_and(|folder| folder.join(format!("{pid}.ready")).exists())
}

/// A handed-over picture: 4 bytes a pixel (blue, green, red, 0), the top row first.
#[derive(Debug, PartialEq)]
pub struct Picture {
    pub pixels: Vec<u8>,
    pub width: i32,
    pub height: i32,
}

/// Ask the program for its picture. None if it doesn't answer in time.
pub fn ask(pid: u32) -> Option<Picture> {
    let _one = ASKING.lock().unwrap_or_else(|p| p.into_inner());
    let folder = folder()?;
    let (want, file) = (
        folder.join(format!("{pid}.want")),
        folder.join(format!("{pid}.picture")),
    );
    let _ = std::fs::remove_file(&file); // (one that came too late for the last question)
    std::fs::write(&want, "").ok()?;
    let until = Instant::now() + PATIENCE;
    let mut data = None;
    while data.is_none() && Instant::now() < until {
        std::thread::sleep(Duration::from_millis(4));
        data = read_file(&file).filter(|data| !data.is_empty());
    }
    let _ = std::fs::remove_file(&want);
    let _ = std::fs::remove_file(&file);
    read(&data?)
}

/// Never more than the biggest picture: a faulty program must not fill the memory.
fn read_file(file: &Path) -> Option<Vec<u8>> {
    const MOST: u64 = (MOST_PIXELS * MOST_PIXELS * 4) as u64 + 100; // (and its first line)
    let mut data = Vec::new();
    let file = std::fs::File::open(file).ok()?;
    file.take(MOST).read_to_end(&mut data).ok()?;
    Some(data)
}

fn read(data: &[u8]) -> Option<Picture> {
    let end = data.iter().take(100).position(|&byte| byte == b'\n')?;
    let words: Vec<&str> = std::str::from_utf8(&data[..end])
        .ok()?
        .split_whitespace()
        .collect();
    let ["MIME", width, height, "RGBA", order @ ("up" | "down")] = words[..] else {
        return None;
    };
    let (width, height): (usize, usize) = (width.parse().ok()?, height.parse().ok()?);
    let pixels = &data[end + 1..];
    if width == 0
        || height == 0
        || width > MOST_PIXELS
        || height > MOST_PIXELS
        || pixels.len() != width * height * 4
    {
        return None;
    }
    let rows = pixels.chunks_exact(width * 4);
    let rows: Vec<&[u8]> = if order == "up" {
        rows.rev().collect()
    } else {
        rows.collect()
    };
    let mut result = Vec::with_capacity(pixels.len());
    for pixel in rows.into_iter().flat_map(|row| row.as_chunks::<4>().0) {
        result.extend_from_slice(&[pixel[2], pixel[1], pixel[0], 0]);
    }
    Some(Picture {
        pixels: result,
        width: width as i32,
        height: height as i32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_read_and_anything_else_is_not() {
        let two_rows = [&[1u8, 2, 3, 255][..], &[4, 5, 6, 255]].concat();
        let picture = |head: &str, pixels: &[u8]| read(&[head.as_bytes(), pixels].concat());
        let (first, second) = ([3u8, 2, 1, 0], [6u8, 5, 4, 0]);
        assert_eq!(
            picture("MIME 1 2 RGBA down\n", &two_rows).unwrap().pixels,
            [first, second].concat()
        );
        assert_eq!(
            picture("MIME 1 2 RGBA up\n", &two_rows).unwrap().pixels,
            [second, first].concat()
        );
        for head in [
            "",
            "MIME 1 2 RGBA down",
            "MIME 1 3 RGBA down\n",
            "MIME 2 2 RGBA down\n",
            "MIME 0 0 RGBA down\n",
            "MIME -1 2 RGBA down\n",
            "MIME 1 2 RGB down\n",
            "PNG 1 2 RGBA down\n",
            "MIME 99999999999 99999999999 RGBA up\n",
        ] {
            assert_eq!(picture(head, &two_rows), None, "{head:?}");
        }
        assert_eq!(read(&[]), None);
    }

    #[test]
    fn nonsense() {
        let mut random = crate::nonsense::Random::new(13);
        const PIECES: &[&str] = &[
            "MIME ",
            "1 ",
            "2 ",
            "0 ",
            "8192 ",
            "9999999999999999999999 ",
            "-1 ",
            "RGBA ",
            "up",
            "down",
            "\n",
            "\0",
            "é",
        ];
        for _ in 0..50_000 {
            let head = random.text(PIECES, 7);
            let data = [head.as_bytes(), &random.bytes(40)].concat();
            if let Some(picture) = read(&data) {
                assert_eq!(
                    picture.pixels.len(),
                    (picture.width * picture.height * 4) as usize
                );
            }
        }
    }
}
