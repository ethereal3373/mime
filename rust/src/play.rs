//! play.rs - seeing and playing programs on the invisible desktop.
//!
//! The same tools as for the user's windows (screenshot_window, click...), but
//! simpler rules: such a window can't come to the front or get in the user's
//! way, so nothing has to be refused for that reason, and the agent started the
//! program itself. What stays: the stop key, the guard around every action, no
//! real input, and no terminals or Open/Save dialogs.

use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{SW_SHOWNOACTIVATE, ShowWindowAsync};

use crate::hidden::Desktop;
use crate::mcp::Answer;
use crate::picture;
use crate::projects;
use crate::safety::{self, Safety};
use crate::win32;

/// The checks before every action. A minimized window is opened again: the
/// user can't do it, and nobody sees it.
fn prepare(safety: &Safety, hwnd: HWND) -> Result<(), String> {
    if safety.is_stopped() {
        return Err(safety::STOPPED_REFUSAL.into());
    }
    if safety.elevated {
        return Err(safety::ADMIN_REFUSAL.into());
    }
    let program = win32::process_name(win32::process_id(hwnd));
    if projects::never_started(std::path::Path::new(&program)) {
        return Err(format!("Not allowed: {program} can start any program, so Mime never uses its windows, not even here."));
    }
    if safety::has_file_browser(hwnd) {
        return Err("Not allowed: this is an Open/Save dialog (or a window with a file browser inside). From there any \
                    program could be started, so Mime never uses it. Test that part of the program another way, e.g. with \
                    an argument for the file's name."
            .into());
    }
    if win32::is_minimized(hwnd) {
        let _ = unsafe { ShowWindowAsync(hwnd, SW_SHOWNOACTIVATE) };
        std::thread::sleep(std::time::Duration::from_millis(500));
    }
    Ok(())
}

const ONE_COLOUR: &str = "Every pixel of this picture has the same colour. If the program should show more: windows \
drawn with OpenGL can't be photographed here. Start it with Vulkan or Direct3D instead (Godot: --rendering-driver \
vulkan), or let it save its own pictures. Or it was still starting: try again.";

/// A picture of the window, as PNG bytes in memory.
pub fn screenshot(safety: &Safety, desktop: &Desktop, hwnd: HWND) -> Result<Answer, String> {
    prepare(safety, hwnd)?;
    let id = win32::id_of(hwnd); // (a plain number may go to another thread)
    let (pixels, width, height) = desktop
        .run(move || picture::steady_pixels(win32::window_of(id)))?
        .ok_or("The picture failed (the window may just have closed). Look again with list_programs.")?;
    let png = picture::encode_png(&pixels, width, height);
    // The frame and title bar are not the program's own drawing: look inside it.
    Ok(if one_colour(&pixels, width, height) { Answer::ImageWithNote(png, ONE_COLOUR.into()) } else { Answer::Image(png) })
}

/// True if the middle of the picture (without the frame) has a single colour.
fn one_colour(pixels: &[u8], width: u32, height: u32) -> bool {
    let (width, height) = (width as usize, height as usize);
    if width < 100 || height < 100 {
        return false;
    }
    let at = |x: usize, y: usize| &pixels[(y * width + x) * 4..(y * width + x) * 4 + 3];
    let first = at(20, 60);
    (60..height - 20).all(|y| (20..width - 20).all(|x| at(x, y) == first))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn blank_pictures_are_noticed() {
        let mut pixels = vec![0u8; 200 * 200 * 4];
        pixels[0] = 255; // the frame doesn't count
        assert!(one_colour(&pixels, 200, 200));
        pixels[(100 * 200 + 100) * 4] = 255;
        assert!(!one_colour(&pixels, 200, 200));
        assert!(!one_colour(&pixels, 50, 50), "too small to tell");
    }
}
