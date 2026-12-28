//! Drawing.

use puzzles_core::drawing::{Align, Drawing, FontType, HAlign, VAlign};
use puzzles_core::game::Rect;

use super::board::{Errors, Size, Square, SquareErrors};
use super::{Col, PREFERRED_TILE_SIZE, State, Ui};

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    square: Square,
    errors: SquareErrors,
    has_cursor: bool,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    size: Size,
    /// Whether the grid's lines are there.
    #[doc(alias = "started")]
    has_grid: bool,
    /// Per square, or `None` if nothing was.
    #[doc(alias = "drawn")]
    looks: Vec<Option<Look>>,
    /// Whether each number was marked as wrong, or `None` if it isn't there.
    #[doc(alias = "numbersdrawn")]
    numbers: Vec<Option<bool>>,
}

/// The margin to the left and above the grid.
#[doc(alias = "TLBORDER")]
const fn margin_before(tilesize: i32) -> i32 {
    tilesize / 2
}

/// The margin to the right and below, with the numbers.
#[doc(alias = "BRBORDER")]
const fn margin_after(tilesize: i32) -> i32 {
    tilesize.saturating_mul(3) / 2
}

/// Both margins together.
pub(super) const fn margins(tilesize: i32) -> i32 {
    margin_before(tilesize).saturating_add(margin_after(tilesize))
}

impl DrawState {
    pub(super) fn new(size: Size) -> Self {
        Self {
            tilesize: PREFERRED_TILE_SIZE,
            size,
            has_grid: false,
            looks: vec![None; size.area()],
            numbers: vec![None; size.w + size.h],
        }
    }

    pub(super) const fn set_tilesize(&mut self, tilesize: i32) {
        self.tilesize = tilesize;
    }

    /// The width of the grid's lines: one pixel as in C, but wider above 48
    /// pixels a tile.
    const fn line_width(&self) -> i32 {
        (self.tilesize + 47) / 48
    }

    /// The width of the outlines of the cursor and of warnings: one pixel as in
    /// C, but wider above 48 pixels a tile.
    const fn outline_width(&self) -> i32 {
        if self.tilesize <= 48 {
            1
        } else {
            (self.tilesize + 16) / 32
        }
    }

    /// How much of a line is in the squares to its right or below. The rest is
    /// on the other side.
    const fn line_after(&self) -> i32 {
        self.line_width() - self.line_width() / 2
    }

    /// The left or top edge in pixels of a column or row.
    #[doc(alias = "COORD")]
    const fn coord(&self, x: i32) -> i32 {
        x * self.tilesize + margin_before(self.tilesize)
    }

    /// The column and row at a point, also outside the grid.
    #[doc(alias = "FROMCOORD")]
    pub(super) const fn square_at(&self, x: i32, y: i32) -> (i32, i32) {
        let ts = self.tilesize;
        let margin = margin_before(ts);
        ((x - margin + ts) / ts - 1, (y - margin + ts) / ts - 1)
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

#[doc(alias = "int_redraw")]
pub(super) fn redraw(
    dr: &mut Drawing<'_>,
    ds: &mut DrawState,
    state: &State,
    ui: &Ui,
    is_flash: bool,
) {
    // C draws the lines again each time, across the warnings.
    if !ds.has_grid {
        draw_grid(dr, ds);
        ds.has_grid = true;
    }

    // Of a drag, only the first square counts for errors: a click shows them at
    // once, but dragging doesn't change them all the time.
    let mut squares = state.squares.clone();
    if let Some(drag) = ui.drag
        && let Some(i) = state.size.square(drag.start)
    {
        squares[i] = drag.result(drag.start, squares[i]);
    }
    let errors = Errors::find(state.size, &squares, &state.numbers);

    for (i, &square) in state.squares.iter().enumerate() {
        let (x, y) = state.size.position(i);
        let at = (x as i32, y as i32);
        // Also while the pointer is outside, where letting go does nothing:
        // otherwise the squares would flicker.
        let square = ui.drag.map_or(square, |drag| drag.result(at, square));
        let look = Look {
            square: match square {
                Square::Tree | Square::Tent if is_flash => Square::NonTent,
                _ => square,
            },
            errors: errors.squares[i],
            has_cursor: ui.cursor_visible && ui.cursor == at,
        };
        if ds.looks[i] != Some(look) {
            draw_square(dr, ds, at, look);
            ds.looks[i] = Some(look);
        }
    }

    for (i, &is_wrong) in errors.numbers.iter().enumerate() {
        if ds.numbers[i] != Some(is_wrong) {
            draw_number(dr, ds, i, state.numbers[i], is_wrong);
            ds.numbers[i] = Some(is_wrong);
        }
    }
}

fn draw_grid(dr: &mut Drawing<'_>, ds: &DrawState) {
    let (w, h) = (ds.size.w as i32, ds.size.h as i32);
    let (left, top, right, bottom) = (ds.coord(0), ds.coord(0), ds.coord(w), ds.coord(h));
    let width = ds.line_width();
    if width == 1 {
        for y in (0..=h).map(|y| ds.coord(y)) {
            dr.line(left, y, right, y, Col::Grid);
        }
        for x in (0..=w).map(|x| ds.coord(x)) {
            dr.line(x, top, x, bottom, Col::Grid);
        }
    } else {
        // The squares draw the lines inside.
        let before = width - ds.line_after();
        let (left, top) = (left - before, top - before);
        let (w, h) = (w * ds.tilesize + width, h * ds.tilesize + width);
        dr.rect(left, top, w, h, Col::Grid);
    }
}

/// Draws the number of a column, or after these, of a row.
fn draw_number(dr: &mut Drawing<'_>, ds: &DrawState, i: usize, number: i32, is_wrong: bool) {
    let ts = ds.tilesize;
    let (w, h) = (ds.size.w as i32, ds.size.h as i32);
    let line = ds.line_after();
    let margin = margin_after(ts) - line;
    let i = i as i32;
    let (rect, at, align) = if i < w {
        let x = ds.coord(i);
        let align = Align {
            h: HAlign::Centre,
            v: VAlign::Baseline,
        };
        (
            (x, ds.coord(h) + line, ts, margin),
            (x + ts / 2, ds.coord(h + 1)),
            align,
        )
    } else {
        let y = ds.coord(i - w);
        let align = Align {
            h: HAlign::Right,
            v: VAlign::Centre,
        };
        (
            (ds.coord(w) + line, y, margin, ts),
            (ds.coord(w + 1), y + ts / 2),
            align,
        )
    };
    dr.rect(rect.0, rect.1, rect.2, rect.3, Col::Background);
    dr.text(
        at.0,
        at.1,
        FontType::Variable,
        ts / 2,
        align,
        if is_wrong { Col::ErrorClue } else { Col::Clue },
        &number.to_string(),
    );
    dr.update(rect.0, rect.1, rect.2, rect.3);
}

#[doc(alias = "draw_tile")]
fn draw_square(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32), look: Look) {
    let ts = ds.tilesize;
    let (x, y) = (ds.coord(x), ds.coord(y));
    let is_blank = look.square == Square::Blank;
    let is_unmatched = look.errors.is_unmatched;

    dr.clip(x, y, ts, ts);
    dr.rect(x, y, ts, ts, Col::Grid);
    let line = ds.line_after();
    let inside = ts - ds.line_width();
    let fill = if is_blank {
        Col::Background
    } else {
        Col::Grass
    };
    dr.rect(x + line, y + line, inside, inside, fill);

    match look.square {
        Square::Tree => draw_tree(dr, ts, (x, y), is_unmatched),
        Square::Tent => {
            let (cx, cy, r) = (x + ts / 2, y + ts / 2, ts / 3);
            let colour = if is_unmatched { Col::Error } else { Col::Tent };
            let corners = [(cx - r, cy + r), (cx + r, cy + r), (cx, cy - r)];
            dr.polygon(&corners, Some(colour), colour);
        }
        Square::Blank | Square::NonTent => {}
    }

    // Each of the squares there draws its part of a warning.
    let halves = [0, ts / 2, ts];
    for (touching, dy) in look.errors.touching.iter().zip(halves) {
        for (&touches, dx) in touching.iter().zip(halves) {
            if touches {
                draw_warning(dr, ds, (x + dx, y + dy));
            }
        }
    }

    if look.has_cursor {
        let inset = ts / 8;
        let size = ts - inset * 2 + 1;
        let colour = if is_blank {
            Col::Cursor
        } else {
            Col::GrassCursor
        };
        for i in 0..ds.outline_width() {
            let (x, y, size) = (x + inset + i, y + inset + i, size - 2 * i);
            dr.rect_outline(x, y, size, size, colour);
        }
    }

    dr.unclip();
    // C leaves out the lines at the left and the top, though warnings reach over
    // them.
    dr.update(x, y, ts, ts);
}

fn draw_tree(dr: &mut Drawing<'_>, ts: i32, (x, y): (i32, i32), is_unmatched: bool) {
    let cx = x + ts / 2;
    let (trunk, leaf) = if is_unmatched {
        (Col::ErrorTrunk, Col::Error)
    } else {
        (Col::Trunk, Col::Leaf)
    };
    let half = ts / 15;
    let top = ts * 3 / 10;
    dr.rect(cx - half, y + top, 2 * half + 1, ts * 9 / 10 - top, trunk);
    for (dx, dy, radius) in [
        (0, ts * 4 / 10, ts / 4),
        (ts / 5, ts / 4, ts / 8),
        (-(ts / 5), ts / 4, ts / 8),
        (ts / 4, ts * 6 / 13, ts / 8),
        (-(ts / 4), ts * 6 / 13, ts / 8),
    ] {
        dr.circle(cx + dx, y + dy, radius, Some(leaf), leaf);
    }
}

/// Draws a diamond with an exclamation mark around a point where tents touch.
#[doc(alias = "draw_err_adj")]
fn draw_warning(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32)) {
    let ts = ds.tilesize;
    let radius = ts * 2 / 5;
    let diamond = |r: i32| [(x - r, y), (x, y - r), (x + r, y), (x, y + r)];
    let width = ds.outline_width();
    if width == 1 {
        dr.polygon(&diamond(radius), Some(Col::Error), Col::ErrorOutline);
    } else {
        // The sides are slanted, so they are √2 times as wide along the axes.
        let inner = radius - width * 7 / 5;
        dr.polygon(&diamond(radius), Some(Col::ErrorOutline), Col::ErrorOutline);
        dr.polygon(&diamond(inner), Some(Col::Error), Col::Error);
    }

    // As text it would look off centre.
    let half = ts / 16;
    let reach = radius - (half * 2 + 2);
    let (left, width) = (x - half, half * 2 + 1);
    let top = reach * 2 + 1 - half * 3;
    dr.rect(left, y - reach, width, top, Col::ErrorMark);
    dr.rect(
        left,
        y + reach - half * 2 + 1,
        width,
        half * 2,
        Col::ErrorMark,
    );
}
