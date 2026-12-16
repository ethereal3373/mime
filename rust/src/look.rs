//! look.rs - how Mime's windows look: the one place for colours, fonts, shapes,
//! buttons and transitions. preview.rs and settings_window.rs both draw with it,
//! so they always match (docs/history/redesign-plan.md).
//!
//! Windows' own drawing (GDI) has no smooth edges. So Mime draws its rounded
//! shapes itself, straight into the pixels of the picture it prepares
//! (`Canvas`); GDI still draws the text. No library is needed for that.

use std::time::Instant;

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleDC, CreateDIBSection,
    CreateFontW, DEFAULT_CHARSET, DIB_RGB_COLORS, DRAW_TEXT_FORMAT, DT_CALCRECT, DT_CENTER,
    DT_EDITCONTROL, DT_END_ELLIPSIS, DT_LEFT, DT_NOPREFIX, DT_SINGLELINE, DT_VCENTER, DT_WORDBREAK,
    DeleteDC, DeleteObject, DrawTextW, GdiFlush, GetDC, HALFTONE, HBITMAP, HDC, HFONT, HGDIOBJ,
    OUT_DEFAULT_PRECIS, ReleaseDC, SRCCOPY, SelectObject, SetBkMode, SetBrushOrgEx,
    SetStretchBltMode, SetTextColor, SetViewportOrgEx, StretchBlt, StretchDIBits, TRANSPARENT,
};
use windows::Win32::UI::Controls::{
    SetWindowThemeAttribute, WTA_NONCLIENT, WTA_OPTIONS, WTNCA_NODRAWCAPTION, WTNCA_NODRAWICON,
};
use windows::Win32::UI::HiDpi::GetDpiForWindow;
use windows::Win32::UI::Input::KeyboardAndMouse::{TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent};
use windows::Win32::UI::WindowsAndMessaging::{
    KillTimer, PostMessageW, SPI_GETCLIENTAREAANIMATION, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS,
    SetTimer, SystemParametersInfoW, WM_TIMER,
};
use windows::core::{BOOL, w};

use crate::picture;

// --- colours (0xRRGGBB) ------------------------------------------------------------------

pub const PAGE: u32 = 0x101010; // behind everything, and the title bar
pub const PANEL: u32 = 0x1B1B1B; // a card
pub const SUNKEN: u32 = 0x141414; // the track of a choice, an empty picture
pub const LINE: u32 = 0x2E2E2E; // borders and separators
pub const TEXT: u32 = 0xD0D0D0;
pub const SOFT: u32 = 0x929292;
pub const FAINT: u32 = 0x6E6E6E; // only for dots and what can't be pressed
pub const RED: u32 = 0xC96A6A; // errors, and what stops or removes
const RED_FILL: u32 = 0x8E3636;
pub const YELLOW: u32 = 0xFFD700; // only the ring where Claude acted

/// Between two colours: 0.0 = the first, 1.0 = the second.
pub fn mix(from: u32, to: u32, part: f32) -> u32 {
    let part = part.clamp(0.0, 1.0);
    let channel = |shift: u32| {
        let (a, b) = ((from >> shift & 0xFF) as f32, (to >> shift & 0xFF) as f32);
        ((a + (b - a) * part).round() as u32) << shift
    };
    channel(16) | channel(8) | channel(0)
}

/// Windows writes colours the other way round: 0x00BBGGRR.
fn for_windows(color: u32) -> COLORREF {
    COLORREF((color & 0xFF) << 16 | color & 0xFF00 | color >> 16 & 0xFF)
}

// --- the window's frame ------------------------------------------------------------------

/// Windows' own title bar and border, in Mime's colours (Windows 11; on Windows 10
/// the title bar is just dark). `only_frame`: without the title's text, which the
/// page shows itself; the taskbar still has it.
pub fn dress(hwnd: HWND, only_frame: bool) {
    let set = |attribute, value: u32| {
        // SAFETY: `value` is the 4 bytes that each of these attributes wants.
        let _ = unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute,
                (&value as *const u32).cast(),
                size_of::<u32>() as u32,
            )
        };
    };
    set(DWMWA_USE_IMMERSIVE_DARK_MODE, 1);
    set(DWMWA_CAPTION_COLOR, for_windows(PAGE).0);
    set(DWMWA_TEXT_COLOR, for_windows(SOFT).0);
    set(DWMWA_BORDER_COLOR, for_windows(LINE).0);
    let flags = if only_frame {
        WTNCA_NODRAWICON | WTNCA_NODRAWCAPTION
    } else {
        0
    };
    let options = WTA_OPTIONS {
        dwFlags: flags,
        dwMask: WTNCA_NODRAWICON | WTNCA_NODRAWCAPTION,
    };
    // SAFETY: our own struct, and its size.
    let _ = unsafe {
        SetWindowThemeAttribute(
            hwnd,
            WTA_NONCLIENT,
            (&options as *const WTA_OPTIONS).cast(),
            size_of::<WTA_OPTIONS>() as u32,
        )
    };
}

/// How thick a thin line is, in pixels: it stays thin on scaled screens too.
pub fn thin(dpi: i32) -> i32 {
    (dpi / 96).max(1)
}

/// The scaling of the screen a window is on: 96 = 100 %.
pub fn dpi_of(hwnd: HWND) -> i32 {
    if cfg!(feature = "fake-clicks-for-tests")
        && let Some(dpi) = std::env::var("MIME_TEST_DPI")
            .ok()
            .and_then(|text| text.parse().ok())
    {
        return dpi; // the tests look at the windows as on a scaled screen
    }
    // SAFETY: only a window handle; Windows checks it.
    unsafe { GetDpiForWindow(hwnd) }.max(96) as i32
}

// --- fonts -------------------------------------------------------------------------------

pub struct Fonts {
    pub title: HFONT,
    pub strong: HFONT,
    pub normal: HFONT,
    pub small: HFONT,
}

impl Fonts {
    pub fn new(dpi: i32) -> Fonts {
        // SAFETY: numbers, and a constant name.
        let font = |size: i32, weight: i32| unsafe {
            CreateFontW(
                -(size * dpi / 96),
                0,
                0,
                0,
                weight,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Segoe UI"),
            )
        };
        Fonts {
            title: font(22, 600),
            strong: font(14, 600),
            normal: font(13, 400),
            small: font(12, 400),
        }
    }
}

impl Drop for Fonts {
    fn drop(&mut self) {
        for font in [self.title, self.strong, self.normal, self.small] {
            // SAFETY: made in `new`, and deleted only here. No canvas keeps a font selected.
            let _ = unsafe { DeleteObject(font.into()) };
        }
    }
}

// --- text ----------------------------------------------------------------------------------

/// How a text stands in its place.
#[derive(Clone, Copy, PartialEq)]
pub enum Fit {
    /// One line from the left; "..." at the end if it's too long.
    Left,
    Center,
    /// Several lines, as many as needed.
    Lines,
}

impl Fit {
    fn format(self) -> DRAW_TEXT_FORMAT {
        DT_NOPREFIX
            | match self {
                Fit::Left => DT_LEFT | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS,
                Fit::Center => DT_CENTER | DT_VCENTER | DT_SINGLELINE,
                // (DT_EDITCONTROL: a long word, such as a path, is broken too)
                Fit::Lines => DT_LEFT | DT_WORDBREAK | DT_EDITCONTROL | DT_END_ELLIPSIS,
            }
    }
}

/// The size a text needs. `width`: the room for Fit::Lines.
pub fn size_of_text(text: &str, font: HFONT, fit: Fit, width: i32) -> (i32, i32) {
    let mut letters: Vec<u16> = text.encode_utf16().collect();
    let mut area = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: 0,
    };
    if letters.is_empty() {
        return (0, 0);
    }
    // SAFETY: a DC of our own, deleted here; `letters` and `area` are ours. The font is given back
    // before.
    unsafe {
        let dc = CreateCompatibleDC(None);
        let old = SelectObject(dc, font.into());
        // (else Windows measures the shortened text)
        let format = DRAW_TEXT_FORMAT(fit.format().0 & !DT_END_ELLIPSIS.0);
        DrawTextW(dc, &mut letters, &mut area, format | DT_CALCRECT);
        SelectObject(dc, old);
        let _ = DeleteDC(dc);
    }
    (area.right - area.left, area.bottom - area.top)
}

/// A file's path that fits: "..." takes the place of its middle, so that its start
/// and its name stay readable. (Windows can do this too, but sometimes just cuts the end off.)
pub fn short_path(path: &str, font: HFONT, width: i32) -> String {
    let fits = |text: &str| size_of_text(text, font, Fit::Left, 0).0 <= width;
    let Some(cut) = path.rfind('\\').filter(|_| !fits(path)) else {
        return path.into();
    };
    let (folders, name) = path.split_at(cut);
    let ends: Vec<usize> = folders.char_indices().map(|(place, _)| place).collect();
    let with = |count: usize| {
        format!(
            "{}...{name}",
            &folders[..ends.get(count).copied().unwrap_or(folders.len())]
        )
    };
    let (mut short, mut long) = (0, ends.len()); // `short` letters of the folders fit, `long` don't
    while long - short > 1 {
        let middle = (short + long) / 2;
        if fits(&with(middle)) {
            short = middle
        } else {
            long = middle
        }
    }
    with(short)
}

// --- the canvas ------------------------------------------------------------------------------

/// The part of a window that is being drawn: first into a picture nobody sees,
/// then copied to the window in one go, so nothing flickers.
pub struct Canvas {
    pub dc: HDC,
    area: RECT,
    pixels: *mut u32,
    bitmap: HBITMAP,
    old: HGDIOBJ,
}

impl Canvas {
    pub fn new(window: HDC, area: RECT) -> Option<Canvas> {
        let (width, height) = (area.right - area.left, area.bottom - area.top);
        if width <= 0 || height <= 0 {
            return None;
        }
        // SAFETY: makes the three things that `drop` gives back. The bitmap's memory is there as
        // long as the bitmap, and has width * height pixels of 4 bytes.
        unsafe {
            let mut pixels = std::ptr::null_mut();
            let bitmap = CreateDIBSection(
                Some(window),
                &picture::header_of(width, height),
                DIB_RGB_COLORS,
                &mut pixels,
                None,
                0,
            )
            .ok()?;
            let dc = CreateCompatibleDC(Some(window));
            let old = SelectObject(dc, bitmap.into());
            let _ = SetViewportOrgEx(dc, -area.left, -area.top, None); // so places are the window's
            SetBkMode(dc, TRANSPARENT);
            Some(Canvas {
                dc,
                area,
                pixels: pixels.cast(),
                bitmap,
                old,
            })
        }
    }

    /// Show it in the window.
    pub fn copy_to(&self, window: HDC) {
        let RECT {
            left,
            top,
            right,
            bottom,
        } = self.area;
        // SAFETY: both DCs are valid during the call.
        let _ = unsafe {
            BitBlt(
                window,
                left,
                top,
                right - left,
                bottom - top,
                Some(self.dc),
                left,
                top,
                SRCCOPY,
            )
        };
    }

    /// The colours of the pixels left..right in row y, as far as they are on the canvas,
    /// and the x of the first one.
    fn row(&mut self, y: i32, left: i32, right: i32) -> (i32, &mut [u32]) {
        let (left, right) = (left.max(self.area.left), right.min(self.area.right));
        if y < self.area.top || y >= self.area.bottom || left >= right {
            return (left, &mut []);
        }
        let width = self.area.right - self.area.left;
        let first =
            (y - self.area.top) as isize * width as isize + (left - self.area.left) as isize;
        // SAFETY: the picture has width * height pixels, and the place was just checked.
        (left, unsafe {
            std::slice::from_raw_parts_mut(self.pixels.offset(first), (right - left) as usize)
        })
    }

    /// All its pixels, 4 bytes each, the top row first.
    pub fn pixels(&mut self) -> Vec<u8> {
        // SAFETY: only waits until GDI has finished drawing.
        let _ = unsafe { GdiFlush() };
        let RECT {
            left,
            top,
            right,
            bottom,
        } = self.area;
        (top..bottom)
            .flat_map(|y| {
                self.row(y, left, right)
                    .1
                    .iter()
                    .flat_map(|pixel| pixel.to_le_bytes())
                    .collect::<Vec<u8>>()
            })
            .collect()
    }

    pub fn fill(&mut self, area: RECT, color: u32) {
        // SAFETY: only waits until GDI has finished drawing.
        let _ = unsafe { GdiFlush() }; // what GDI still has to draw comes first
        for y in area.top.max(self.area.top)..area.bottom.min(self.area.bottom) {
            self.row(y, area.left, area.right).1.fill(color);
        }
    }

    /// Let everything in `area` fade towards one colour.
    pub fn fade(&mut self, area: RECT, color: u32, part: f32) {
        // SAFETY: only waits until GDI has finished drawing.
        let _ = unsafe { GdiFlush() };
        for y in area.top.max(self.area.top)..area.bottom.min(self.area.bottom) {
            for pixel in self.row(y, area.left, area.right).1 {
                *pixel = mix(*pixel, color, part);
            }
        }
    }

    /// A rectangle with round corners, a colour inside and a thin border.
    pub fn panel(&mut self, area: RECT, radius: f32, inside: u32, border: u32, thick: f32) {
        self.shape(
            area,
            radius,
            thick,
            |under, shape, inner| mix(under, mix(border, inside, inner), shape),
            Some(inside),
        );
    }

    /// A border with round corners around something that is drawn already; its own
    /// corners are covered with `outside`.
    pub fn frame(&mut self, area: RECT, radius: f32, outside: u32, border: u32, thick: f32) {
        self.shape(
            area,
            radius,
            thick,
            |under, shape, inner| mix(outside, mix(border, under, inner), shape),
            None,
        );
    }

    /// Goes over the edge of a rounded rectangle. `color` gets a pixel as it is, how much of
    /// it is in the shape, and how much of it is within the border. `middle`: the colour of the rest.
    fn shape(
        &mut self,
        area: RECT,
        radius: f32,
        thick: f32,
        color: impl Fn(u32, f32, f32) -> u32,
        middle: Option<u32>,
    ) {
        // SAFETY: only waits until GDI has finished drawing.
        let _ = unsafe { GdiFlush() };
        let edge = (radius.max(thick)).ceil() as i32 + 1;
        let (half_width, half_height) = (
            (area.right - area.left) as f32 / 2.0,
            (area.bottom - area.top) as f32 / 2.0,
        );
        let radius = radius.min(half_width).min(half_height);
        let (center_x, center_y) = (area.left as f32 + half_width, area.top as f32 + half_height);
        for y in area.top.max(self.area.top)..area.bottom.min(self.area.bottom) {
            // How far a pixel is from the shape's edge: below 0 is inside.
            let distance = |x: i32| {
                let (dx, dy) = (
                    (x as f32 + 0.5 - center_x).abs() - half_width + radius,
                    (y as f32 + 0.5 - center_y).abs() - half_height + radius,
                );
                dx.max(0.0).hypot(dy.max(0.0)) + dx.max(dy).min(0.0) - radius
            };
            let go = |canvas: &mut Canvas, left: i32, right: i32| {
                let (first, row) = canvas.row(y, left, right);
                for (x, pixel) in (first..).zip(row) {
                    let distance = distance(x);
                    *pixel = color(
                        *pixel,
                        (0.5 - distance).clamp(0.0, 1.0),
                        (0.5 - distance - thick).clamp(0.0, 1.0),
                    );
                }
            };
            if y < area.top + edge || y >= area.bottom - edge || area.right - area.left <= 2 * edge
            {
                go(self, area.left, area.right);
            } else {
                go(self, area.left, area.left + edge);
                go(self, area.right - edge, area.right);
                if let Some(middle) = middle {
                    self.row(y, area.left + edge, area.right - edge)
                        .1
                        .fill(middle);
                }
            }
        }
    }

    /// A smooth ring, or a dot if it is as thick as its radius. `part`: how visible.
    pub fn ring(&mut self, x: i32, y: i32, radius: f32, thick: f32, color: u32, part: f32) {
        // SAFETY: only waits until GDI has finished drawing.
        let _ = unsafe { GdiFlush() };
        let reach = radius.ceil() as i32 + 1;
        for row_y in y - reach..=y + reach {
            let (first, row) = self.row(row_y, x - reach, x + reach + 1);
            for (pixel_x, pixel) in (first..).zip(row) {
                let distance = ((pixel_x - x) as f32).hypot((row_y - y) as f32);
                let covered = (radius + 0.5 - distance)
                    .min(distance - (radius - thick) + 0.5)
                    .clamp(0.0, 1.0);
                let covered = if thick >= radius {
                    (radius + 0.5 - distance).clamp(0.0, 1.0)
                } else {
                    covered
                };
                *pixel = mix(*pixel, color, covered * part);
            }
        }
    }

    /// Put pixels (blue, green, red, unused; the top row first) into a place, made to fit.
    pub fn picture(&mut self, place: RECT, pixels: &[u8], width: i32, height: i32) {
        assert!(pixels.len() >= width as usize * height as usize * 4);
        // SAFETY: `pixels` holds everything the header describes (checked above).
        unsafe {
            if (width, height) != (place.right - place.left, place.bottom - place.top) {
                SetStretchBltMode(self.dc, HALFTONE); // smooth when shrinking
                let _ = SetBrushOrgEx(self.dc, 0, 0, None);
            }
            StretchDIBits(
                self.dc,
                place.left,
                place.top,
                place.right - place.left,
                place.bottom - place.top,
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

    /// Copy what is on the screens now (`source`: in screen pixels) into a place.
    pub fn copy_of_screen(&mut self, place: RECT, source: RECT) {
        // SAFETY: the screen's DC is given back right after the copy.
        unsafe {
            let screen = GetDC(None); // the whole desktop, all monitors
            SetStretchBltMode(self.dc, HALFTONE); // smooth when shrinking
            let _ = SetBrushOrgEx(self.dc, 0, 0, None);
            let _ = StretchBlt(
                self.dc,
                place.left,
                place.top,
                place.right - place.left,
                place.bottom - place.top,
                Some(screen),
                source.left,
                source.top,
                source.right - source.left,
                source.bottom - source.top,
                SRCCOPY,
            );
            ReleaseDC(None, screen);
        }
    }

    pub fn text(&self, text: &str, mut area: RECT, font: HFONT, color: u32, fit: Fit) {
        let mut letters: Vec<u16> = text.encode_utf16().collect();
        if letters.is_empty() || area.right <= area.left {
            return;
        }
        // SAFETY: `letters` and `area` are ours, and the old font is selected again.
        unsafe {
            let old = SelectObject(self.dc, font.into());
            SetTextColor(self.dc, for_windows(color));
            DrawTextW(self.dc, &mut letters, &mut area, fit.format());
            SelectObject(self.dc, old);
        }
    }
}

impl Drop for Canvas {
    fn drop(&mut self) {
        // SAFETY: made in `new`, and given back only here. (The bitmap must not be selected any
        // more then.)
        unsafe {
            SelectObject(self.dc, self.old);
            let _ = DeleteDC(self.dc);
            let _ = DeleteObject(self.bitmap.into());
        }
    }
}

// --- buttons ------------------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Kind {
    Normal,
    /// What the user most likely wants on this page.
    Primary,
    /// Only text until the mouse is on it.
    Quiet,
    /// Takes something away: reddish under the mouse.
    Remove,
    /// Stops everything: always a little red.
    Stop,
    /// Can't be pressed now.
    Off,
}

pub const BUTTON_HEIGHT: i32 = 28;

/// The width a button needs for its text.
pub fn button_width(text: &str, fonts: &Fonts, dpi: i32) -> i32 {
    (size_of_text(text, fonts.normal, Fit::Center, 0).0 + 26 * dpi / 96).max(72 * dpi / 96)
}

/// `hover`: how much the mouse is on it, 0.0 to 1.0. `behind`: the colour around it.
#[allow(clippy::too_many_arguments)]
pub fn button(
    canvas: &mut Canvas,
    text: &str,
    area: RECT,
    kind: Kind,
    hover: f32,
    pressed: bool,
    behind: u32,
    fonts: &Fonts,
    dpi: i32,
) {
    // (inside, border, text), without the mouse and with it
    let (calm, lively) = match kind {
        Kind::Normal => (
            (0x262626, 0x363636, 0xBEBEBE),
            (0x323232, 0x4A4A4A, 0xDADADA),
        ),
        Kind::Primary => (
            (0x3C3C3C, 0x555555, 0xDCDCDC),
            (0x4A4A4A, 0x686868, 0xE8E8E8),
        ),
        Kind::Quiet => ((behind, behind, SOFT), (0x262626, 0x363636, TEXT)),
        Kind::Remove => ((behind, behind, SOFT), (0x2C2121, 0x533535, 0xD98A8A)),
        Kind::Stop => (
            (0x211818, 0x553232, 0xD48484),
            (RED_FILL, 0xA84848, 0xF0DADA),
        ),
        Kind::Off => ((behind, LINE, FAINT), (behind, LINE, FAINT)),
    };
    let mut inside = mix(calm.0, lively.0, hover);
    if pressed && kind != Kind::Off {
        inside = mix(inside, 0x000000, 0.3);
    }
    let scale = dpi as f32 / 96.0;
    canvas.panel(
        area,
        4.0 * scale,
        inside,
        mix(calm.1, lively.1, hover),
        thin(dpi) as f32,
    );
    canvas.text(
        text,
        area,
        fonts.normal,
        mix(calm.2, lively.2, hover),
        Fit::Center,
    );
}

// --- transitions -----------------------------------------------------------------------------------

const TRANSITION_SECONDS: f32 = 0.13;
/// The timer that draws the steps of a transition; it only runs during one.
pub const TRANSITION_TIMER: usize = 2;

/// A value that moves to its goal within TRANSITION_SECONDS.
#[derive(Clone, Copy, Debug)]
pub struct Glide {
    now: f32,
    goal: f32,
    /// Per second.
    speed: f32,
}

impl Glide {
    pub fn at(place: f32) -> Glide {
        Glide {
            now: place,
            goal: place,
            speed: 0.0,
        }
    }

    pub fn to(&mut self, goal: f32) {
        if goal != self.goal {
            self.goal = goal;
            self.speed = (goal - self.now).abs() / TRANSITION_SECONDS;
        }
    }

    pub fn value(&self) -> f32 {
        self.now
    }

    /// True if it still has some way to go.
    pub fn step(&mut self, seconds: f32) -> bool {
        let left = self.goal - self.now;
        let way = self.speed * seconds;
        self.now = if left.abs() <= way {
            self.goal
        } else {
            self.now + way * left.signum()
        };
        self.now != self.goal
    }
}

/// Which button the mouse is on, and how far each one's transition is.
pub struct Pointer<K> {
    over: Option<K>,
    pressed: Option<K>,
    levels: Vec<(K, Glide)>,
    tracking: bool,
    last_step: Option<Instant>,
}

impl<K: Clone + PartialEq> Pointer<K> {
    pub fn new() -> Pointer<K> {
        Pointer {
            over: None,
            pressed: None,
            levels: Vec::new(),
            tracking: false,
            last_step: None,
        }
    }

    /// (how much the mouse is on this button, is it being pressed?)
    pub fn on(&self, key: &K) -> (f32, bool) {
        let level = self
            .levels
            .iter()
            .find(|(k, _)| k == key)
            .map_or(0.0, |(_, glide)| glide.value());
        (level, self.pressed.as_ref() == Some(key))
    }

    /// The mouse is on `key` now. True if that is new.
    pub fn moved(&mut self, hwnd: HWND, key: Option<K>) -> bool {
        if !self.tracking {
            // Windows says once when the mouse has left the window.
            let mut wish = TRACKMOUSEEVENT {
                cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
                dwFlags: TME_LEAVE,
                hwndTrack: hwnd,
                dwHoverTime: 0,
            };
            // SAFETY: fills in our own struct, whose size it says.
            self.tracking = unsafe { TrackMouseEvent(&mut wish) }.is_ok();
        }
        self.over(key)
    }

    pub fn left(&mut self) -> bool {
        self.tracking = false;
        self.pressed = None;
        self.over(None)
    }

    fn over(&mut self, key: Option<K>) -> bool {
        if key == self.over {
            return false;
        }
        if let Some(key) = &key
            && !self.levels.iter().any(|(k, _)| k == key)
        {
            self.levels.push((key.clone(), Glide::at(0.0)));
        }
        for (k, glide) in &mut self.levels {
            glide.to(if key.as_ref() == Some(k) { 1.0 } else { 0.0 });
        }
        self.over = key;
        true
    }

    pub fn press(&mut self, key: Option<K>) {
        self.pressed = key;
    }

    /// The next step. True if something still moves.
    pub fn step(&mut self, seconds: f32) -> bool {
        let mut moving = false;
        self.levels.retain_mut(|(_, glide)| {
            let more = glide.step(seconds);
            moving |= more;
            more || glide.value() > 0.0
        });
        moving
    }

    /// The time since the last step of the running transition.
    pub fn seconds(&mut self) -> f32 {
        if !animations_wanted() {
            return 1.0; // longer than any transition: it is over at once
        }
        let now = Instant::now();
        self.last_step
            .replace(now)
            .map_or(0.016, |before| (now - before).as_secs_f32())
            .min(0.1)
    }

    pub fn rest(&mut self) {
        self.last_step = None;
    }
}

/// Did the user leave animations switched on in Windows?
fn animations_wanted() -> bool {
    let mut wanted = BOOL(1);
    // SAFETY: for this question, the answer is one BOOL.
    let _ = unsafe {
        SystemParametersInfoW(
            SPI_GETCLIENTAREAANIMATION,
            0,
            Some((&mut wanted as *mut BOOL).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
    };
    wanted.as_bool()
}

/// Draw the steps from now on, until `rest`.
pub fn start_transition(hwnd: HWND) {
    // SAFETY: without a function of our own, Windows only sends messages.
    unsafe { SetTimer(Some(hwnd), TRANSITION_TIMER, 15, None) };
    // SAFETY: only numbers.
    let _ = unsafe { PostMessageW(Some(hwnd), WM_TIMER, WPARAM(TRANSITION_TIMER), LPARAM(0)) };
}

pub fn rest(hwnd: HWND) {
    // SAFETY: only a window handle; Windows checks it.
    let _ = unsafe { KillTimer(Some(hwnd), TRANSITION_TIMER) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn colours_mix_and_turn_round_for_windows() {
        assert_eq!(mix(0x000000, 0xFF8000, 0.0), 0x000000);
        assert_eq!(mix(0x000000, 0xFF8000, 1.0), 0xFF8000);
        assert_eq!(mix(0x102030, 0x305070, 0.5), 0x203850);
        assert_eq!(for_windows(0x112233), COLORREF(0x332211));
    }

    #[test]
    fn a_transition_arrives_and_ends() {
        let mut glide = Glide::at(0.0);
        assert!(!glide.step(0.01), "nothing to do: no timer");
        glide.to(2.0);
        assert!(glide.step(TRANSITION_SECONDS / 2.0) && (glide.value() - 1.0).abs() < 0.01);
        glide.to(0.0); // turned back on the way
        assert!(glide.step(TRANSITION_SECONDS / 4.0) && glide.value() < 1.0);
        assert!(!glide.step(1.0) && glide.value() == 0.0);
    }

    #[test]
    fn shapes_are_smooth_and_stay_on_the_canvas() {
        // SAFETY: a DC for the test, deleted at its end.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let area = RECT {
                left: 0,
                top: 100,
                right: 60,
                bottom: 140,
            };
            let mut canvas = Canvas::new(dc, area).unwrap();
            canvas.fill(area, 0x000000);
            canvas.panel(
                RECT {
                    left: 10,
                    top: 90,
                    right: 80,
                    bottom: 130,
                },
                6.0,
                0x404040,
                0x808080,
                1.0,
            );
            let mut at = |x: i32, y: i32| {
                canvas
                    .row(y, x, x + 1)
                    .1
                    .first()
                    .copied()
                    .map(|pixel| pixel & 0xFFFFFF)
            };
            assert_eq!(at(9, 110), Some(0), "beside it");
            assert_eq!(at(10, 110), Some(0x808080), "its border");
            assert_eq!(at(30, 110), Some(0x404040), "inside");
            assert_eq!(at(59, 110), Some(0x404040), "cut off at the canvas' edge");
            assert_eq!(at(10, 129), Some(0), "the corner is round");
            let corner = at(12, 128).unwrap() & 0xFF;
            assert!(0 < corner && corner <= 0x80, "and smooth: {corner}");
            assert_eq!(at(30, 99), None, "outside the canvas");
            drop(canvas);
            let _ = DeleteDC(dc);
        }
    }

    /// Every button, calm, half way and under the mouse, and pressed. With MIME_LOOK_SHEET
    /// set to a file, the picture is kept, to look at it.
    #[test]
    fn all_buttons_in_all_states() {
        // SAFETY: a DC for the test, deleted at its end.
        unsafe {
            let dc = CreateCompatibleDC(None);
            let area = RECT {
                left: 0,
                top: 0,
                right: 620,
                bottom: 270,
            };
            let (mut canvas, fonts) = (Canvas::new(dc, area).unwrap(), Fonts::new(96));
            canvas.fill(area, PANEL);
            for (row, kind) in [
                Kind::Normal,
                Kind::Primary,
                Kind::Quiet,
                Kind::Remove,
                Kind::Stop,
                Kind::Off,
            ]
            .into_iter()
            .enumerate()
            {
                for (column, (hover, pressed)) in
                    [(0.0, false), (0.5, false), (1.0, false), (1.0, true)]
                        .into_iter()
                        .enumerate()
                {
                    let (left, top) = (20 + column as i32 * 150, 16 + row as i32 * 41);
                    let place = RECT {
                        left,
                        top,
                        right: left + 130,
                        bottom: top + BUTTON_HEIGHT,
                    };
                    button(
                        &mut canvas,
                        &format!("{kind:?}"),
                        place,
                        kind,
                        hover,
                        pressed,
                        PANEL,
                        &fonts,
                        96,
                    );
                }
            }
            let _ = GdiFlush();
            let mut at = |row: i32, column: i32| {
                canvas.row(16 + row * 41 + 5, 20 + column * 150 + 9, 800).1[0] & 0xFFFFFF
            };
            for row in 0..5 {
                assert!(
                    at(row, 0) != at(row, 2) && at(row, 2) != at(row, 3),
                    "button {row} reacts"
                );
            }
            assert_eq!(at(5, 0), at(5, 3), "one that can't be pressed doesn't");
            if let Ok(file) = std::env::var("MIME_LOOK_SHEET") {
                let bytes: Vec<u8> = (0..270)
                    .flat_map(|y| canvas.row(y, 0, 620).1.to_vec())
                    .flat_map(|pixel| pixel.to_le_bytes())
                    .collect();
                std::fs::write(file, picture::encode_png(&bytes, 620, 270)).unwrap();
            }
            drop(canvas);
            let _ = DeleteDC(dc);
        }
    }

    #[test]
    fn a_long_path_keeps_its_start_and_its_name() {
        let fonts = Fonts::new(96);
        let path = "C:\\Users\\someone\\Documents\\projects\\my very nice game";
        let full = size_of_text(path, fonts.normal, Fit::Left, 0).0;
        assert_eq!(short_path(path, fonts.normal, full), path);
        for width in [full - 1, full - 60] {
            let short = short_path(path, fonts.normal, width);
            assert!(
                short.starts_with("C:\\Users") && short.ends_with("...\\my very nice game"),
                "{short}"
            );
            assert!(size_of_text(&short, fonts.normal, Fit::Left, 0).0 <= width);
        }
        assert_eq!(short_path(path, fonts.normal, 10), "...\\my very nice game"); // (drawn with "..." at its end)
    }

    #[test]
    fn long_text_needs_more_lines() {
        let fonts = Fonts::new(96);
        let height = |width: i32| {
            size_of_text(
                "Claude may start programs in this folder and in every folder inside it.",
                fonts.normal,
                Fit::Lines,
                width,
            )
            .1
        };
        assert!(height(2000) > 8 && height(200) >= 2 * height(2000));
        let path = "C:\\a-folder-with-a-very-long-name-and-no-space-in-it\\another-folder-with-a-long-name";
        assert!(
            size_of_text(path, fonts.normal, Fit::Lines, 150).0 <= 150,
            "a path without spaces is broken too"
        );
    }
}
