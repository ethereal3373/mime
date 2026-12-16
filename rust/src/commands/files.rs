//! files.rs - does this script, project or program open windows? Only reads files.

use std::collections::HashSet;
use std::io::Read;
use std::path::{Path, PathBuf};

/// Python packages that open windows.
const PYTHON_WINDOWS: &[&str] = &[
    "tkinter",
    "customtkinter",
    "ttkbootstrap",
    "pysimplegui",
    "turtle",
    "pygame",
    "pyglet",
    "arcade",
    "ursina",
    "panda3d",
    "direct",
    "pyray",
    "raylib",
    "glfw",
    "moderngl_window",
    "kivy",
    "pyqt5",
    "pyqt6",
    "pyside2",
    "pyside6",
    "wx",
    "dearpygui",
    "flet",
    "webview",
    "pgzrun",
];
/// Rust packages that open windows.
const CARGO_WINDOWS: &[&str] = &[
    "bevy",
    "macroquad",
    "miniquad",
    "ggez",
    "winit",
    "eframe",
    "iced",
    "raylib",
    "sdl2",
    "sdl3",
    "minifb",
    "piston_window",
    "tauri",
    "slint",
    "gtk",
    "gtk4",
    "fltk",
    "druid",
    "glutin",
    "speedy2d",
    "notan",
    "comfy",
];
/// What a C# project file says, and what kind of window program it makes.
const DOTNET_WINDOWS: &[(&str, &str)] = &[
    ("usewpf>true", "a WPF"),
    ("usewindowsforms>true", "a Windows Forms"),
    ("monogame", "a MonoGame"),
    ("raylib", "a Raylib"),
    ("avalonia", "an Avalonia"),
    (">winexe<", "a window"),
];
/// What a program contains if it opens windows although it is a "console" program.
const WINDOW_CALLS: &[&[u8]] = &[
    b"CreateWindowExW",
    b"CreateWindowExA",
    b"SDL_CreateWindow",
    b"glfwCreateWindow",
];
/// Bigger files are not source code.
const LONGEST_TEXT: u64 = 1_000_000;
const LARGEST_PROGRAM: u64 = 100_000_000;
/// So many files of a Python project are looked into at most.
const MOST_FILES: usize = 60;

fn small_text(path: &Path) -> Option<String> {
    let about = std::fs::metadata(path).ok()?;
    if !about.is_file() || about.len() >= LONGEST_TEXT {
        return None;
    }
    let bytes = std::fs::read(path).ok()?;
    Some(String::from_utf8_lossy(&bytes).into_owned())
}

/// The text of the file `name`, here or in a folder above (at most 4 up).
fn text_above(folder: &Path, name: &str) -> Option<String> {
    let places = folder.ancestors().take(5).map(|place| place.join(name));
    small_text(&places.into_iter().find(|file| file.is_file())?)
}

// --- Python -----------------------------------------------------------------------------

/// One imported module, and the names taken from it ("from module import names").
struct Import<'a> {
    module: &'a str,
    names: Vec<&'a str>,
}

/// What a line of Python imports.
fn imports(line: &str) -> Vec<Import<'_>> {
    let line = line.trim();
    if let Some(list) = line.strip_prefix("import ") {
        let modules = list.split(',').filter_map(first_word);
        let names = Vec::new;
        return modules
            .map(|module| Import {
                module,
                names: names(),
            })
            .collect();
    }
    let Some(from) = line.strip_prefix("from ") else {
        return Vec::new();
    };
    let (module, names) = from.split_once(" import ").unwrap_or((from, ""));
    vec![Import {
        module: module.trim(),
        names: names
            .split([',', '(', ')'])
            .filter_map(first_word)
            .collect(),
    }]
}

fn first_word(text: &str) -> Option<&str> {
    text.split_whitespace().next()
}

impl Import<'_> {
    /// The package, if it opens windows.
    fn opens_windows(&self) -> Option<&str> {
        let package = self.module.trim_start_matches('.').split('.').next()?;
        let package = package.trim_end_matches(';');
        let known = PYTHON_WINDOWS.contains(&package.to_lowercase().as_str());
        known.then_some(package)
    }

    /// The project's own files it could mean. `file`: where it is written.
    fn own_files(&self, file: &Path, project: &Path) -> Vec<PathBuf> {
        let near = match self.module.starts_with('.') {
            true => file.parent().unwrap_or(project),
            false => project,
        };
        let own = near.join(self.module.trim_start_matches('.').replace('.', "\\"));
        let mut files = vec![own.with_extension("py"), own.join("__init__.py")];
        files.extend(
            self.names
                .iter()
                .map(|name| own.join(name).with_extension("py")),
        );
        files.retain(|path| path.is_file());
        files
    }
}

/// The package that opens windows, if this script or the project's own files it
/// imports use one.
pub fn python_windows(script: &Path) -> Option<String> {
    let project = script.parent()?;
    let mut waiting = vec![script.to_path_buf()];
    let mut seen: HashSet<PathBuf> = HashSet::new();
    while let Some(file) = waiting.pop() {
        if seen.len() >= MOST_FILES || !seen.insert(file.clone()) {
            continue;
        }
        let Some(text) = small_text(&file) else {
            continue;
        };
        for import in text.lines().flat_map(imports) {
            if let Some(package) = import.opens_windows() {
                return Some(package.to_string());
            }
            waiting.extend(import.own_files(&file, project));
        }
    }
    None
}

// --- other projects ----------------------------------------------------------------------

/// The package in Cargo.toml that opens windows.
pub fn cargo_windows(folder: &Path) -> Option<&'static str> {
    let text = text_above(folder, "Cargo.toml")?;
    text.lines().find_map(|line| {
        let name = line.trim().split(['=', '.', ' ']).next()?.trim_matches('"');
        CARGO_WINDOWS
            .iter()
            .copied()
            .find(|package| *package == name)
    })
}

/// What kind of window program the C# project in this folder makes, e.g. "a WPF".
pub fn dotnet_windows(folder: &Path) -> Option<&'static str> {
    let files = std::fs::read_dir(folder).ok()?.flatten();
    let projects = files
        .map(|entry| entry.path())
        .filter(|path| path.extension().is_some_and(|kind| kind == "csproj"));
    projects.into_iter().find_map(|path| {
        let text = small_text(&path)?.to_lowercase();
        let found = DOTNET_WINDOWS.iter().find(|(sign, _)| text.contains(sign));
        found.map(|(_, kind)| *kind)
    })
}

pub fn uses_electron(folder: &Path) -> bool {
    text_above(folder, "package.json").is_some_and(|text| text.contains("\"electron\""))
}

// --- programs --------------------------------------------------------------------------------

/// True if an .exe opens windows: Windows' own mark in the file ("GUI
/// program"), or a console program that contains a call to open one.
pub fn is_window_program(path: &Path) -> bool {
    let Ok(mut file) = std::fs::File::open(path) else {
        return false;
    };
    let mut bytes = Vec::new();
    if file.by_ref().take(4096).read_to_end(&mut bytes).is_err() {
        return false;
    }
    const WINDOWS: u16 = 2;
    const CONSOLE: u16 = 3;
    match subsystem(&bytes) {
        Some(WINDOWS) => true,
        Some(CONSOLE)
            if file
                .metadata()
                .is_ok_and(|about| about.len() < LARGEST_PROGRAM) =>
        {
            let read = file.read_to_end(&mut bytes);
            let contains = |call: &&[u8]| bytes.windows(call.len()).any(|part| part == *call);
            read.is_ok() && WINDOW_CALLS.iter().any(contains)
        }
        _ => false,
    }
}

/// What kind of program an .exe says it is, from its first bytes.
fn subsystem(bytes: &[u8]) -> Option<u16> {
    const HEADER_PLACE: usize = 0x3C; // there it says where the header begins
    const SUBSYSTEM: usize = 24 + 68; // counted from there
    let place = bytes.get(HEADER_PLACE..HEADER_PLACE + 4)?.try_into().ok()?;
    let at = (u32::from_le_bytes(place) as usize).checked_add(SUBSYSTEM)?;
    let number = bytes.get(at..at.checked_add(2)?)?.try_into().ok()?;
    Some(u16::from_le_bytes(number))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_imports() {
        let found = |line: &str| -> Vec<(String, Vec<String>)> {
            let texts = |names: &[&str]| names.iter().map(|name| name.to_string()).collect();
            let imports = imports(line).into_iter();
            imports
                .map(|import| (import.module.into(), texts(&import.names)))
                .collect()
        };
        let alone = |module: &str| (module.to_string(), Vec::new());
        assert_eq!(
            found("import os, pygame as pg"),
            [alone("os"), alone("pygame")]
        );
        let names = vec!["a".to_string(), "c".to_string()];
        assert_eq!(
            found("  from .game import (a as b, c)"),
            [(".game".to_string(), names)]
        );
        assert!(found("important = 1").is_empty() && found("").is_empty());
        assert_eq!(
            imports("import pygame.locals;")[0].opens_windows(),
            Some("pygame")
        );
        assert_eq!(
            imports("from Tkinter import *")[0].opens_windows(),
            Some("Tkinter")
        );
        assert_eq!(imports("import json")[0].opens_windows(), None);
    }

    #[test]
    fn programs_say_what_they_are() {
        let exe = |kind: u16| {
            let mut bytes = vec![0u8; 400];
            bytes[0x3C..0x40].copy_from_slice(&200u32.to_le_bytes());
            bytes[200 + 92..200 + 94].copy_from_slice(&kind.to_le_bytes());
            bytes
        };
        assert_eq!(subsystem(&exe(2)), Some(2));
        assert_eq!(subsystem(&exe(3)), Some(3));
        // not a program at all, cut off, or lying about where its header is
        assert_eq!(subsystem(b"MZ"), None);
        assert_eq!(subsystem(&exe(2)[..250]), None);
        let mut lying = exe(2);
        lying[0x3C..0x40].copy_from_slice(&u32::MAX.to_le_bytes());
        assert_eq!(subsystem(&lying), None);
    }

    #[test]
    fn nonsense() {
        let mut random = crate::nonsense::Random::new(12);
        const PIECES: &[&str] = &[
            "import ", "from ", ".", "..", ",", "(", ")", " as ", "pygame", "é", ";", " ", "*",
        ];
        for _ in 0..50_000 {
            subsystem(&random.bytes(200));
            let line = random.text(PIECES, 8);
            for import in imports(&line) {
                import.opens_windows();
            }
        }
    }
}
