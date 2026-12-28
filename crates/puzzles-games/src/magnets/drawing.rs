//! Drawing.

use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::game::Rect;

use super::board::{Charge, Half, Layout, Targets, is_repelled};
use super::{Col, PREFERRED_TILE_SIZE, Square, State, Ui};

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    square: Square,
    /// Whether it has a pole that touches an equal one.
    is_error: bool,
    has_cursor: bool,
    is_flash: bool,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    w: i32,
    h: i32,
    /// Whether the signs in the corners are there.
    #[doc(alias = "started")]
    has_corners: bool,
    /// Per square, or `None` if nothing was.
    #[doc(alias = "what")]
    looks: Vec<Option<Look>>,
    /// For each column and then each row, the colours of its number of + and of −,
    /// or `None` if they aren't there.
    #[doc(alias("colwhat", "rowwhat"))]
    numbers: Vec<[Option<Col>; 2]>,
}

/// The margin around the numbers.
#[doc(alias = "BORDER")]
pub(super) const fn border(tilesize: i32) -> i32 {
    tilesize / 8
}

/// A fraction of a length, without overflow in between.
const fn fraction(length: i32, numerator: i32, denominator: i32) -> i32 {
    (length as i64 * numerator as i64 / denominator as i64) as i32
}

impl DrawState {
    pub(super) fn new(layout: &Layout) -> Self {
        Self {
            tilesize: PREFERRED_TILE_SIZE,
            w: layout.w as i32,
            h: layout.h as i32,
            has_corners: false,
            looks: vec![None; layout.area()],
            numbers: vec![[None; 2]; layout.w + layout.h],
        }
    }

    pub(super) const fn set_tilesize(&mut self, tilesize: i32) {
        self.tilesize = tilesize;
    }

    /// The left or top edge in pixels of a column or row. The numbers are in those
    /// just outside the grid.
    #[doc(alias = "COORD")]
    const fn coord(&self, x: i32) -> i32 {
        (x + 1) * self.tilesize + border(self.tilesize)
    }

    /// The column and row at a point, also outside the grid.
    #[doc(alias = "FROMCOORD")]
    pub(super) const fn square_at(&self, x: i32, y: i32) -> (i32, i32) {
        let (ts, border) = (self.tilesize, border(self.tilesize));
        ((x - border) / ts - 1, (y - border) / ts - 1)
    }

    pub(super) const fn square_rect(&self, (x, y): (i32, i32)) -> Rect {
        Rect {
            x: self.coord(x),
            y: self.coord(y),
            w: self.tilesize,
            h: self.tilesize,
        }
    }
}

pub(super) fn redraw(
    dr: &mut Drawing<'_>,
    ds: &mut DrawState,
    state: &State,
    ui: &Ui,
    is_flash: bool,
) {
    let (layout, clues) = &*state.puzzle;
    let ts = ds.tilesize;
    if !ds.has_corners {
        draw_charge(dr, ds, (-1, -1), Charge::Positive, Col::Clue);
        draw_charge(dr, ds, (ds.w, ds.h), Charge::Negative, Col::Clue);
        let margins = 2 * border(ts);
        let (w, h) = (ts * (ds.w + 2) + margins, ts * (ds.h + 2) + margins);
        dr.update(0, 0, w, h);
        ds.has_corners = true;
    }

    let charges = state.charges();
    for (i, &square) in state.squares.iter().enumerate() {
        let (x, y) = layout.position(i);
        let at = (x as i32, y as i32);
        let look = Look {
            square,
            is_error: is_repelled(layout, &charges, i),
            has_cursor: ui.cursor_visible && ui.cursor == at,
            is_flash,
        };
        if ds.looks[i] != Some(look) {
            draw_square(dr, ds, at, layout.half(i), look);
            ds.looks[i] = Some(look);
        }
    }

    for (side, pole) in Charge::POLES.into_iter().enumerate() {
        for line in layout.lines() {
            let i = line.index;
            let targets: &Targets = &clues.0[i];
            let Some(target) = targets[pole as usize] else {
                continue;
            };
            // Columns have their numbers of + above, and rows to the left.
            let is_after = pole == Charge::Negative;
            let along = line.number as i32;
            let at = if i < layout.w {
                (along, if is_after { ds.h } else { -1 })
            } else {
                (if is_after { ds.w } else { -1 }, along)
            };
            let count = line.squares().filter(|&i| charges[i] == Some(pole)).count() as i32;
            let is_full = line.squares().all(|i| charges[i].is_some());
            let colour = if count > target || (count < target && is_full) {
                Col::ErrorClue
            } else if state.number(at).is_some_and(|i| state.ticks[i]) {
                Col::DoneClue
            } else {
                Col::Clue
            };
            if ds.numbers[i][side] != Some(colour) {
                draw_number(dr, ds, at, target, colour);
                ds.numbers[i][side] = Some(colour);
            }
        }
    }
}

#[doc(alias = "draw_num")]
fn draw_number(dr: &mut Drawing<'_>, ds: &DrawState, at: (i32, i32), number: i32, colour: Col) {
    let ts = ds.tilesize;
    let (x, y) = (ds.coord(at.0), ds.coord(at.1));
    let text = number.to_string();
    let size = match text.len() as i32 {
        1 => fraction(ts, 7, 10),
        length => fraction(ts, 9, 10) / length,
    };
    dr.rect(x, y, ts, ts, Col::Background);
    let (cx, cy) = (x + ts / 2, y + ts / 2);
    let font = FontType::Variable;
    dr.text(cx, cy, font, size, Align::CENTRE, colour, &text);
    dr.update(x, y, ts, ts);
}

#[doc(alias = "draw_tile")]
fn draw_square(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    at: (i32, i32),
    half: Option<Half>,
    look: Look,
) {
    let ts = ds.tilesize;
    let (x, y) = (ds.coord(at.0), ds.coord(at.1));
    dr.rect(x, y, ts, ts, Col::Background);
    // As in C, not even the cursor shows on a square without a domino.
    if let Some(half) = half {
        let fill = match look.square {
            _ if look.has_cursor => Col::Cursor,
            Square::Empty | Square::Mark => Col::Empty,
            Square::Filled(Charge::Neutral) => Col::Neutral,
            Square::Filled(Charge::Positive) => Col::Positive,
            Square::Filled(Charge::Negative) => Col::Negative,
        };
        let percent = if look.is_flash {
            draw_half(dr, ts, (x, y), half, Col::Flash, 100);
            75
        } else {
            100
        };
        draw_half(dr, ts, (x, y), half, fill, percent);

        match look.square {
            Square::Empty => {}
            Square::Mark => {
                let colour = if look.has_cursor {
                    Col::CursorMark
                } else {
                    Col::Mark
                };
                let (cx, cy) = (x + ts / 2, y + ts / 2);
                let (font, size) = (FontType::Variable, fraction(ts, 7, 10));
                dr.text(cx, cy, font, size, Align::CENTRE, colour, "?");
            }
            Square::Filled(charge) => {
                let colour = match (look.is_error, look.has_cursor) {
                    (false, false) => Col::Symbol,
                    (false, true) => Col::CursorSymbol,
                    (true, false) => Col::ErrorSymbol,
                    (true, true) => Col::CursorErrorSymbol,
                };
                draw_charge(dr, ds, at, charge, colour);
            }
        }
    }
    dr.update(x, y, ts, ts);
}

/// Draws a plus or minus sign, or a cross for neutral.
#[doc(alias = "draw_sym")]
fn draw_charge(dr: &mut Drawing<'_>, ds: &DrawState, at: (i32, i32), charge: Charge, colour: Col) {
    let ts = ds.tilesize;
    let (cx, cy) = (ds.coord(at.0) + ts / 2, ds.coord(at.1) + ts / 2);
    let (reach, half_width) = (ts / 4, ts / 16);
    if charge == Charge::Neutral {
        // As wide as the bars of the other two, where C draws two thin lines. This
        // is how far the ends reach along the sides: the width over √2.
        let cut = (half_width * 14 + 5) / 10;
        for side in [-1, 1] {
            let bar = [
                (cx + side * reach, cy - reach + cut),
                (cx + side * (reach - cut), cy - reach),
                (cx - side * reach, cy + reach - cut),
                (cx - side * (reach - cut), cy + reach),
            ];
            dr.polygon(&bar, Some(colour), colour);
        }
        return;
    }
    let (length, width) = (2 * reach + 1, 2 * half_width + 1);
    dr.rect(cx - reach, cy - half_width, length, width, colour);
    if charge == Charge::Positive {
        dr.rect(cx - half_width, cy - reach, width, length, colour);
    }
}

/// Draws one half of a domino, which reaches one pixel into the other half: two
/// round corners and two rectangles. With less than 100 percent there is more
/// space around it, and the corners are less round.
#[doc(alias = "draw_tile_col")]
fn draw_half(
    dr: &mut Drawing<'_>,
    ts: i32,
    (x, y): (i32, i32),
    half: Half,
    fill: Col,
    percent: i32,
) {
    let gutter = ts / 16 + fraction(fraction(ts, 7, 16), 100 - percent, 100);
    let radius = fraction(ts / 8, percent, 100);
    let inset = gutter + radius;
    let (right, bottom) = (x + ts - 1, y + ts - 1);
    for (cx, cy, halves) in [
        (x + inset, y + inset, [Half::Left, Half::Top]),
        (right - inset, y + inset, [Half::Right, Half::Top]),
        (x + inset, bottom - inset, [Half::Left, Half::Bottom]),
        (right - inset, bottom - inset, [Half::Right, Half::Bottom]),
    ] {
        if halves.contains(&half) {
            dr.circle(cx, cy, radius, Some(fill), fill);
        }
    }
    for (dx, dy) in [(inset, gutter), (gutter, inset)] {
        let (mut x1, mut y1, mut x2, mut y2) = (x + dx, y + dy, right - dx, bottom - dy);
        match half {
            Half::Left => x2 = x + ts,
            Half::Right => x1 = x,
            Half::Top => y2 = y + ts,
            Half::Bottom => y1 = y,
        }
        dr.rect(x1, y1, x2 - x1 + 1, y2 - y1 + 1, fill);
    }
}
