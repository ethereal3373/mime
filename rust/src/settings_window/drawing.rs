//! drawing.rs - the settings window: how a page looks. Everything is drawn anew each
//! time; on the way it collects where the buttons are.

use windows::Win32::Foundation::RECT;

use super::pages::{Action, Buttons, Card, Page, Row};
use super::{Button, EDGE, FOOT, GAP, INSIDE, State, TITLE};
use crate::look::{
    self, BUTTON_HEIGHT, Canvas, Fit, Kind, LINE, PAGE, PANEL, RED, SOFT, SUNKEN, TEXT,
};
use crate::settings::Change;

// One line of the history: the time, then the program; what was done at its right end.
const WHEN: i32 = 52;
const WHERE: i32 = 130;
const WHAT: i32 = 210;

struct Drawing<'a> {
    state: &'a State,
    canvas: &'a mut Canvas,
    buttons: Vec<Button>,
}

/// Draw the page in a window of this size. Gives the buttons that can be seen.
pub fn draw(state: &State, canvas: &mut Canvas, width: i32, height: i32) -> Vec<Button> {
    let whole = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    canvas.fill(whole, PAGE);
    let (left, right) = state.column(width);
    let mut drawing = Drawing {
        state,
        canvas,
        buttons: Vec::new(),
    };
    let mut top = -state.scroll;
    drawing.title(left, right, top);
    top += state.scaled(TITLE);
    for card in &state.cards {
        let area = RECT {
            left,
            top,
            right,
            bottom: top + state.card_height(card, right - left),
        };
        drawing.card(card, area);
        top = area.bottom + state.scaled(GAP);
    }
    let above_foot = RECT {
        bottom: height - state.scaled(FOOT),
        ..whole
    };
    if state.page.value() < 1.0 {
        let hidden = 1.0 - state.page.value();
        drawing.canvas.fade(above_foot, PAGE, hidden);
    }
    let foot = RECT {
        top: above_foot.bottom,
        ..whole
    };
    drawing.foot(foot, left, right);
    drawing.buttons
}

impl Drawing<'_> {
    fn s(&self, length: i32) -> i32 {
        self.state.scaled(length)
    }

    fn thin(&self) -> i32 {
        look::thin(self.state.dpi)
    }

    /// Round corners of this size on a screen without scaling.
    fn corner(&self, size: f32) -> f32 {
        size * self.state.dpi as f32 / 96.0
    }

    fn small(&mut self, text: &str, area: RECT, color: u32) {
        let font = self.state.fonts.small;
        self.canvas.text(text, area, font, color, Fit::Left);
    }

    fn normal(&mut self, text: &str, area: RECT, color: u32) {
        let font = self.state.fonts.normal;
        self.canvas.text(text, area, font, color, Fit::Left);
    }

    fn strong(&mut self, text: &str, area: RECT) {
        let font = self.state.fonts.strong;
        self.canvas.text(text, area, font, TEXT, Fit::Left);
    }

    // --- buttons --------------------------------------------------------------------------

    fn button_width(&self, text: &str) -> i32 {
        look::button_width(text, &self.state.fonts, self.state.dpi)
    }

    /// Buttons in a row, starting at `left`.
    fn buttons_from(&mut self, row: &Buttons, mut left: i32, middle: i32) {
        let height = self.s(BUTTON_HEIGHT);
        let top = middle - height / 2;
        for (text, action) in row {
            let area = RECT {
                left,
                top,
                right: left + self.button_width(text),
                bottom: top + height,
            };
            let kind = match *text {
                "Allow" | "Resume" => Kind::Primary,
                "Remove" => Kind::Remove,
                _ => Kind::Normal,
            };
            let (hover, pressed) = self.state.pointer.on(action);
            let (fonts, dpi) = (&self.state.fonts, self.state.dpi);
            look::button(
                self.canvas,
                text,
                area,
                kind,
                hover,
                pressed,
                PANEL,
                fonts,
                dpi,
            );
            self.buttons.push(Button {
                text,
                area,
                action: action.clone(),
            });
            left = area.right + self.s(8);
        }
    }

    /// Buttons in a row that ends at `right`. Gives where it begins.
    fn buttons_until(&mut self, row: &Buttons, right: i32, middle: i32) -> i32 {
        let widths = row.iter().map(|(text, _)| self.button_width(text));
        let gaps = self.s(8) * (row.len() as i32 - 1).max(0);
        let left = right - widths.sum::<i32>() - gaps;
        self.buttons_from(row, left, middle);
        left
    }

    // --- the parts of a page --------------------------------------------------------------------

    fn title(&mut self, left: i32, right: i32, top: i32) {
        let (title, beside) = match self.state.shown {
            Page::Settings => ("Settings", vec![("History", Action::History)]),
            Page::History => {
                let clear = ("Clear", Action::ClearHistory);
                ("History", vec![clear, ("Back", Action::Back)])
            }
            Page::Other => ("Settings", vec![]),
        };
        let area = RECT {
            left,
            top: top + self.s(8),
            right,
            bottom: top + self.s(TITLE - 4),
        };
        let font = self.state.fonts.title;
        self.canvas.text(title, area, font, TEXT, Fit::Left);
        let middle = top + self.s(TITLE + 4) / 2;
        self.buttons_until(&beside, right - self.s(INSIDE), middle);
    }

    fn card(&mut self, card: &Card, area: RECT) {
        let (corner, thin) = (self.corner(6.0), self.thin() as f32);
        self.canvas.panel(area, corner, PANEL, LINE, thin);
        let inside = RECT {
            left: area.left + self.s(INSIDE),
            right: area.right - self.s(INSIDE),
            ..area
        };
        let mut top = area.top + self.state.header_height(card);
        self.heading(
            card,
            RECT {
                bottom: top,
                ..inside
            },
        );
        for (number, row) in card.rows.iter().enumerate() {
            let height = self.state.row_height(row, area.right - area.left);
            let place = RECT {
                top,
                bottom: top + height,
                ..inside
            };
            if number == 0 || matches!(row, Row::Entry { .. }) {
                let line = RECT {
                    bottom: top + self.thin(),
                    ..place
                };
                self.canvas.fill(line, LINE);
            }
            self.row(row, place);
            top = place.bottom;
        }
    }

    fn heading(&mut self, card: &Card, area: RECT) {
        let middle = (area.top + area.bottom) / 2;
        let mut words = area;
        if !card.buttons.is_empty() {
            let left = self.buttons_until(&card.buttons, area.right, middle);
            words.right = left - self.s(12);
        }
        if !card.choice.is_empty() {
            words.right = self.choice(card, area.right, middle) - self.s(12);
        }
        if card.alert {
            let (x, radius) = (area.left + self.s(4), self.corner(3.5));
            let thick = self.corner(4.0);
            self.canvas.ring(x, middle, radius, thick, RED, 1.0);
            words.left += self.s(18);
        }
        if card.about.is_empty() {
            self.strong(card.heading, words);
            return;
        }
        self.strong(card.heading, self.lines(words, 9, 29));
        self.small(card.about, self.lines(words, 28, 46), SOFT);
    }

    /// The part of `area` from `top` to `bottom`, both counted from its upper edge.
    fn lines(&self, area: RECT, top: i32, bottom: i32) -> RECT {
        RECT {
            top: area.top + self.s(top),
            bottom: area.top + self.s(bottom),
            ..area
        }
    }

    /// One of several: what is chosen slides from one part to the next. Gives where
    /// it begins.
    fn choice(&mut self, card: &Card, right: i32, middle: i32) -> i32 {
        let font = self.state.fonts.normal;
        let width = |text: &str| look::size_of_text(text, font, Fit::Center, 0).0;
        let widths: Vec<i32> = card
            .choice
            .iter()
            .map(|(text, ..)| width(text) + self.s(24))
            .collect();
        let half = self.s(BUTTON_HEIGHT) / 2 + self.s(2);
        let track = RECT {
            left: right - widths.iter().sum::<i32>() - self.s(4),
            top: middle - half,
            right,
            bottom: middle + half,
        };
        let (corner, thin) = (self.corner(5.0), self.thin() as f32);
        self.canvas.panel(track, corner, SUNKEN, LINE, thin);
        let mut left = track.left + self.s(2);
        let places: Vec<RECT> = widths
            .into_iter()
            .map(|width| {
                let place = RECT {
                    left,
                    top: track.top + self.s(2),
                    right: left + width,
                    bottom: track.bottom - self.s(2),
                };
                left = place.right;
                place
            })
            .collect();

        let last = places.len() as f32 - 1.0;
        let at = self.state.choice.value().clamp(0.0, last);
        let (from, to) = (places[at.floor() as usize], places[at.ceil() as usize]);
        let between = |a: i32, b: i32| a + ((b - a) as f32 * at.fract()).round() as i32;
        let thumb = RECT {
            left: between(from.left, to.left),
            right: between(from.right, to.right),
            ..from
        };
        let corner = self.corner(4.0);
        self.canvas.panel(thumb, corner, 0x343434, 0x4C4C4C, thin);
        for (number, ((text, mode, _), area)) in card.choice.iter().zip(places).enumerate() {
            let action = Action::Change(Change::Preview(*mode));
            let (hover, _) = self.state.pointer.on(&action);
            let near = 1.0 - (at - number as f32).abs().min(1.0);
            let color = look::mix(SOFT, 0xDCDCDC, near.max(hover * 0.7));
            self.canvas.text(text, area, font, color, Fit::Center);
            self.buttons.push(Button { text, area, action });
        }
        track.left
    }

    fn row(&mut self, row: &Row, area: RECT) {
        match row {
            Row::Hint(text) => self.normal(text, area, SOFT),
            Row::Text(text, color) => {
                let area = RECT {
                    top: area.top + self.s(10),
                    ..area
                };
                let font = self.state.fonts.normal;
                self.canvas.text(text, area, font, *color, Fit::Lines);
            }
            Row::Buttons(row) => {
                self.buttons_from(row, area.left, (area.top + area.bottom) / 2);
            }
            Row::Entry {
                name,
                note,
                warning,
                buttons,
            } => {
                let middle = (area.top + area.bottom) / 2;
                let left = self.buttons_until(buttons, area.right, middle);
                let words = RECT {
                    right: left - self.s(12),
                    ..area
                };
                let font = self.state.fonts.normal;
                let name = look::short_path(name, font, words.right - words.left);
                self.normal(&name, self.lines(words, 6, 25), TEXT);
                let color = if *warning { RED } else { SOFT };
                self.small(note, self.lines(words, 24, 42), color);
            }
            Row::Done {
                when,
                program,
                title,
                what,
                problem,
            } => {
                let color = if *problem { RED } else { TEXT };
                self.done(area, [when, program, title, what], color);
            }
        }
    }

    /// One line of the history. A part without text leaves its room to the one before.
    fn done(&mut self, area: RECT, [when, program, title, what]: [&str; 4], color: u32) {
        // (a date needs more room than a time alone)
        let when_width = look::size_of_text(when, self.state.fonts.small, Fit::Center, 0).0;
        let program_left = area.left + when_width.max(self.s(WHEN - 12)) + self.s(12);
        let what_left = match what {
            "" => area.right,
            _ => area.right - self.s(WHAT),
        };
        let title_left = match title {
            "" => what_left,
            _ => program_left + self.s(WHERE),
        };
        let between = |left: i32, right: i32| RECT {
            left,
            right,
            ..area
        };
        let gap = self.s(8);
        self.small(when, area, SOFT);
        self.normal(program, between(program_left, title_left - gap), TEXT);
        self.small(title, between(title_left, what_left - gap), SOFT);
        self.small(what, between(what_left, area.right), color);
    }

    /// The strip at the bottom covers what is scrolled behind it, buttons too.
    fn foot(&mut self, area: RECT, left: i32, right: i32) {
        self.canvas.fill(area, PAGE);
        let line = RECT {
            bottom: area.top + self.thin(),
            ..area
        };
        self.canvas.fill(line, LINE);
        for button in &mut self.buttons {
            button.area.bottom = button.area.bottom.min(area.top);
        }
        self.buttons
            .retain(|button| button.area.top < button.area.bottom && button.area.bottom > 0);
        let words = RECT {
            left,
            right,
            top: area.top + self.s(1),
            ..area
        };
        let Some((text, worked)) = &self.state.said else {
            let text = match self.state.shown {
                Page::History => {
                    "Kept only until Claude Code closes. What Claude typed is never kept."
                }
                _ => "Only your own clicks count here. Claude can't use this window.",
            };
            self.small(text, words, SOFT);
            return;
        };
        let color = if *worked { TEXT } else { RED };
        let color = look::mix(PAGE, color, self.state.answer.value());
        let font = self.state.fonts.small;
        let needed = look::size_of_text(text, font, Fit::Lines, right - left).1;
        if needed > self.s(20) {
            let words = RECT {
                top: words.top + self.s(4),
                ..words
            };
            self.canvas.text(text, words, font, color, Fit::Lines);
        } else {
            self.small(text, words, color);
        }
    }
}

/// The window's height that shows everything, with the strip at the bottom.
pub fn height_needed(state: &State, width: i32) -> i32 {
    let (left, right) = state.column(width);
    let cards = state.cards.iter();
    let heights = cards.map(|card| state.card_height(card, right - left) + state.scaled(GAP));
    state.scaled(TITLE) + heights.sum::<i32>() + state.scaled(EDGE - GAP)
}
