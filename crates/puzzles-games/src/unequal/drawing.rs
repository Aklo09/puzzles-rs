//! Draws the grid, with signs or bars in the gaps between the squares.

use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::latin::Digit;

use super::{Col, Highlight, Mode, PREFERRED_TILE_SIZE, Side, Square, State, number_char};

/// The size of a square, and what was drawn last.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    /// The squares, row by row. `None` before the first frame.
    drawn: Vec<Option<Square>>,
    highlight: Highlight,
    is_flash: bool,
}

/// The space between squares and around the grid in pixels, for a size of squares.
#[doc(alias("GAP_SIZE", "BORDER"))]
pub(super) const fn gap(tilesize: i32) -> i32 {
    tilesize / 2
}

/// From a square to the next in pixels, for a size of squares.
#[doc(alias = "SQUARE_SIZE")]
pub(super) const fn step(tilesize: i32) -> i32 {
    tilesize + gap(tilesize)
}

impl DrawState {
    pub(super) fn new(size: usize) -> Self {
        Self {
            tilesize: 0,
            drawn: vec![None; size * size],
            highlight: Highlight::default(),
            is_flash: false,
        }
    }

    pub(super) const fn set_tilesize(&mut self, tilesize: i32) {
        self.tilesize = tilesize;
    }

    pub(super) const fn tilesize(&self) -> i32 {
        self.tilesize
    }

    /// The left or top edge of a square.
    #[doc(alias = "COORD")]
    pub(super) const fn coord(&self, square: i32) -> i32 {
        square * step(self.tilesize) + gap(self.tilesize)
    }

    /// The column or row of a pixel. The gap after a square belongs to it.
    #[doc(alias = "FROMCOORD")]
    pub(super) const fn square(&self, pixel: i32) -> i32 {
        let step = step(self.tilesize);
        (pixel - gap(self.tilesize) + step) / step - 1
    }

    /// The width of lines: one pixel as in C, but wider above 32 pixels a tile.
    const fn line_width(&self) -> i32 {
        if self.tilesize <= PREFERRED_TILE_SIZE {
            1
        } else {
            (self.tilesize + 16) / 32
        }
    }
}

/// Draws the squares that changed, with the signs or bars that belong to them.
#[doc(alias = "game_redraw")]
pub(super) fn redraw(
    dr: &mut Drawing<'_>,
    ds: &mut DrawState,
    state: &State,
    highlight: Highlight,
    is_flash: bool,
) {
    let size = state.size;
    if ds.drawn.iter().all(Option::is_none) {
        let side = ds.coord(size as i32);
        dr.rect(0, 0, side, side, Col::Background);
        dr.update(0, 0, side, side);
    }
    let old = std::mem::replace(&mut ds.highlight, highlight);
    let has_new_flash = std::mem::replace(&mut ds.is_flash, is_flash) != is_flash;
    for x in 0..size {
        for y in 0..size {
            let index = y * size + x;
            let mut square = state.squares[index];
            if square.digit > 0 {
                // They don't show.
                square.pencils = 0;
            }
            let at = (x as i32, y as i32);
            let is_selected = old != highlight && (at == old.at || at == highlight.at);
            if ds.drawn[index] == Some(square) && !has_new_flash && !is_selected {
                continue;
            }
            ds.drawn[index] = Some(square);
            let selected = Some(highlight).filter(|h| h.is_visible && h.at == at);
            let corner = (ds.coord(at.0), ds.coord(at.1));
            draw_square(dr, ds, corner, selected, is_flash);
            match state.mode {
                Mode::Unequal => draw_signs(dr, ds, corner, square),
                Mode::Adjacent => draw_bars(dr, ds, corner, square),
            }
            if square.digit > 0 {
                draw_number(dr, ds, corner, size, square);
            } else {
                draw_pencils(dr, ds, corner, size, square.pencils);
            }
        }
    }
}

/// Draws an outline of a width inside a rectangle.
fn draw_outline(
    dr: &mut Drawing<'_>,
    (x, y): (i32, i32),
    (w, h): (i32, i32),
    width: i32,
    colour: Col,
) {
    for i in 0..width {
        dr.rect_outline(x + i, y + i, w - 2 * i, h - 2 * i, colour);
    }
}

/// Draws an empty square.
#[doc(alias = "draw_furniture")]
fn draw_square(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    selected: Option<Highlight>,
    is_flash: bool,
) {
    let ts = ds.tilesize;
    let is_pencil = selected.is_some_and(|highlight| highlight.is_pencil);
    let is_filled = is_flash || (selected.is_some() && !is_pencil);
    let background = if is_filled {
        Col::Highlight
    } else {
        Col::Background
    };
    dr.rect(x, y, ts, ts, background);
    if is_pencil {
        let corner = [(x, y), (x + ts / 2, y), (x, y + ts / 2)];
        dr.polygon(&corner, Some(Col::Highlight), Col::Highlight);
    }
    draw_outline(dr, (x, y), (ts, ts), ds.line_width(), Col::Grid);
    dr.update(x, y, ts, ts);
}

/// The colour of a sign or bar.
fn clue_colour(square: Square, side: Side, plain: Col) -> Col {
    if square.wrong.has(side) {
        Col::Error
    } else if square.done.has(side) {
        Col::Done
    } else {
        plain
    }
}

/// Draws the signs that point away from a square.
#[doc(alias("draw_gts", "draw_gt"))]
fn draw_signs(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32), square: Square) {
    let ts = ds.tilesize;
    let gap = gap(ts);
    let (half, quarter) = ((gap + 1) / 2, (gap + 1) / 4);
    // One pixel up to the size where C's signs are fine.
    let width = ((ts + 8) / 24).max(1);
    for side in Side::ALL.into_iter().filter(|&s| square.clues.has(s)) {
        // The gap, one end of the sign, and the way to its tip.
        let (area, start, tip) = match side {
            Side::Up => (
                (x, y - gap, ts, gap),
                (x + half, y - quarter),
                (half, -half),
            ),
            Side::Right => (
                (x + ts, y, gap, ts),
                (x + ts + quarter, y + half),
                (half, half),
            ),
            Side::Down => (
                (x, y + ts, ts, gap),
                (x + half, y + ts + quarter),
                (half, half),
            ),
            Side::Left => (
                (x - gap, y, gap, ts),
                (x - quarter, y + half),
                (-half, half),
            ),
        };
        // C takes signs that are too small to see for the others.
        let is_across = half > 0 && matches!(side, Side::Up | Side::Down);
        // The other half is the same, mirrored.
        let ends = if is_across {
            [(0, 0), tip, (2 * tip.0, 0)]
        } else {
            [(0, 0), tip, (0, 2 * tip.1)]
        };
        let (dx, dy) = if is_across { (0, width) } else { (width, 0) };
        let corner = |(end_x, end_y): (i32, i32), sign: i32| {
            (start.0 + end_x + sign * dx, start.1 + end_y + sign * dy)
        };
        let [a, b, c] = ends;
        let corners = [
            corner(a, 1),
            corner(b, 1),
            corner(c, 1),
            corner(c, -1),
            corner(b, -1),
            corner(a, -1),
        ];
        let colour = clue_colour(square, side, Col::Clue);
        let (left, top, w, h) = area;
        dr.rect(left, top, w, h, Col::Background);
        dr.polygon(&corners, Some(colour), colour);
        dr.update(left, top, w, h);
    }
}

/// Draws the bars to the right of a square and below it. An empty one shows where a
/// bar is missing: the numbers are one apart, but shouldn't be.
#[doc(alias = "draw_adjs")]
fn draw_bars(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32), square: Square) {
    let ts = ds.tilesize;
    let gap = gap(ts);
    let (before, thickness) = (3 * (gap + 1) / 8, (gap + 1) / 4);
    for (side, (left, top), (w, h), update) in [
        (
            Side::Right,
            (x + ts + before, y),
            (thickness, ts),
            (x + ts, y, gap, ts),
        ),
        (
            Side::Down,
            (x, y + ts + before),
            (ts, thickness),
            (x, y + ts, ts, gap),
        ),
    ] {
        if square.clues.has(side) {
            let colour = clue_colour(square, side, Col::Bar);
            dr.rect(left, top, w, h, colour);
        } else if square.wrong.has(side) {
            draw_outline(dr, (left, top), (w, h), ds.line_width(), Col::Error);
        } else {
            dr.rect(left, top, w, h, Col::Background);
        }
        let (left, top, w, h) = update;
        dr.update(left, top, w, h);
    }
}

#[doc(alias = "draw_num")]
fn draw_number(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    size: usize,
    square: Square,
) {
    let ts = ds.tilesize;
    let colour = if square.is_given {
        Col::Clue
    } else if square.is_error {
        Col::Error
    } else {
        Col::User
    };
    let text = number_char(size, square.digit).to_string();
    let (x, y) = (x + ts / 2, y + ts / 2);
    let font_size = 3 * ts / 4;
    dr.text(
        x,
        y,
        FontType::Variable,
        font_size,
        Align::CENTRE,
        colour,
        &text,
    );
}

/// Draws pencil marks in rows.
#[doc(alias = "draw_hints")]
fn draw_pencils(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    size: usize,
    pencils: u32,
) {
    let ts = ds.tilesize;
    let count = pencils.count_ones() as i32;
    let columns = (3..6).find(|n| n * n >= count).unwrap_or(6);
    let rows = ((count + columns - 1) / columns).max(2);
    let most = columns.max(rows);
    let font_size = ts / (most * (11 - most) / 8);
    let numbers = (0..size as Digit).filter(|n| pencils & 1 << n != 0);
    for (number, i) in numbers.zip(0..) {
        let (column, row) = (i % columns, i / columns);
        dr.text(
            x + (4 * column + 3) * ts / (4 * columns + 2),
            y + (4 * row + 3) * ts / (4 * rows + 2),
            FontType::Variable,
            font_size,
            Align::CENTRE,
            Col::Pencil,
            &number_char(size, number + 1).to_string(),
        );
    }
}
