//! Draws the grid, with thick lines around blocks and their clues in a corner.

use puzzles_core::drawing::{Align, Drawing, FontType, HAlign, VAlign};
use puzzles_core::latin::Digit;

use super::blocks::{Blocks, Clue, Op};
use super::{Col, Highlight, State};

/// The size of a tile, and what was drawn last.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    /// The squares, row by row. `None` before the first frame.
    drawn: Vec<Option<Tile>>,
}

/// What a square shows, apart from its block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tile {
    /// 0 for none.
    digit: Digit,
    /// Pencil marks, as bits from 1 for a 1, if there is no digit.
    pencils: u16,
    background: Background,
    /// The digit is twice in its row or column.
    #[doc(alias = "DF_ERR_LATIN")]
    is_wrong: bool,
    /// The clue in this square isn't right.
    #[doc(alias = "DF_ERR_CLUE")]
    is_clue_wrong: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Background {
    Plain,
    /// Selected for a number, or a frame of the flash.
    #[doc(alias = "DF_HIGHLIGHT")]
    Highlight,
    /// Selected for pencil marks.
    #[doc(alias = "DF_HIGHLIGHT_PENCIL")]
    Pencil,
    /// Selected for pencil marks, in a frame of the flash.
    HighlightPencil,
}

/// The space around the grid in pixels, for a number of pixels a tile.
#[doc(alias = "BORDER")]
pub(super) const fn border(tilesize: i32) -> i32 {
    tilesize / 2
}

impl DrawState {
    pub(super) fn new(size: usize) -> Self {
        Self {
            tilesize: 0,
            drawn: vec![None; size * size],
        }
    }

    pub(super) const fn set_tilesize(&mut self, tilesize: i32) {
        self.tilesize = tilesize;
    }

    /// How much wider the lines around blocks are on each side than those between
    /// squares.
    #[doc(alias = "GRIDEXTRA")]
    fn extra(&self) -> i32 {
        (self.tilesize / 32).max(1)
    }

    /// Whether tiles have 64 pixels or more. Then they look a little different from C's.
    fn is_large(&self) -> bool {
        self.extra() > 1
    }

    /// The width of the lines between squares of a block: a third of the thick lines,
    /// which is one pixel as in C if tiles aren't large.
    fn thin_line(&self) -> i32 {
        (2 * self.extra() + 2) / 3
    }

    /// The left or top edge of the inside of a square, next to a thick line.
    pub(super) fn inner(&self, square: i32) -> i32 {
        square * self.tilesize + border(self.tilesize) + 1 + self.extra()
    }

    /// The width of a square between thick lines.
    pub(super) fn inner_size(&self) -> i32 {
        self.tilesize - 1 - 2 * self.extra()
    }

    /// The column or row of a pixel.
    #[doc(alias = "FROMCOORD")]
    pub(super) const fn square(&self, pixel: i32) -> i32 {
        let ts = self.tilesize;
        (pixel + (ts - border(ts))) / ts - 1
    }
}

/// Draws the squares that changed.
#[doc(alias = "game_redraw")]
pub(super) fn redraw(
    dr: &mut Drawing<'_>,
    ds: &mut DrawState,
    state: &State,
    highlight: Highlight,
    is_flash: bool,
) {
    let size = state.puzzle.blocks.size;
    let ts = ds.tilesize;
    if ds.drawn.iter().all(Option::is_none) {
        // The lines are what the squares leave of this.
        let (corner, extra) = (border(ts), ds.extra());
        let side = size as i32 * ts + 1 + 2 * extra;
        dr.rect(corner - extra, corner - extra, side, side, Col::Border);
        draw_thin_lines(dr, ds, &state.puzzle.blocks);
        let whole = size as i32 * ts + 2 * corner;
        dr.update(0, 0, whole, whole);
    }

    let errors = state.find_errors();
    for square in 0..size * size {
        let (x, y) = (square % size, square / size);
        let is_selected = highlight.is_visible && highlight.at == (x as i32, y as i32);
        let digit = state.grid[square];
        let block = state.puzzle.blocks.of[square];
        let is_first = state.puzzle.blocks.list[block].squares[0] == square;
        let tile = Tile {
            digit,
            pencils: if digit == 0 { state.pencils[square] } else { 0 },
            background: match (is_selected && highlight.is_pencil, is_selected || is_flash) {
                (true, _) if is_flash => Background::HighlightPencil,
                (true, _) => Background::Pencil,
                (false, true) => Background::Highlight,
                (false, false) => Background::Plain,
            },
            is_wrong: errors.squares[square],
            is_clue_wrong: is_first && errors.blocks[block],
        };
        if ds.drawn[square] != Some(tile) {
            ds.drawn[square] = Some(tile);
            draw_tile(dr, ds, state, (x, y), tile);
        }
    }
}

/// Draws where the lines between squares of a block will be. The squares then cover all
/// but the lines themselves.
fn draw_thin_lines(dr: &mut Drawing<'_>, ds: &DrawState, blocks: &Blocks) {
    let size = blocks.size;
    let width = 1 + 2 * ds.extra();
    let inner = ds.inner_size();
    for y in 0..size {
        for x in 0..size {
            let is_joined = |dx: usize, dy: usize| {
                let square = (x + dx < size && y + dy < size).then(|| (y + dy) * size + x + dx);
                square.is_some_and(|square| blocks.of[square] == blocks.of[y * size + x])
            };
            let (left, top) = (ds.inner(x as i32), ds.inner(y as i32));
            let (right, bottom) = (left + inner, top + inner);
            if is_joined(1, 0) {
                dr.rect(right, top, width, inner, Col::Grid);
            }
            if is_joined(0, 1) {
                dr.rect(left, bottom, inner, width, Col::Grid);
            }
            // Where the lines cross, unless a thick one ends there.
            if is_joined(1, 0) && is_joined(0, 1) && is_joined(1, 1) {
                dr.rect(right, bottom, width, width, Col::Grid);
            }
        }
    }
}

fn draw_tile(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    state: &State,
    (x, y): (usize, usize),
    tile: Tile,
) {
    let blocks = &state.puzzle.blocks;
    let (size, ts, extra) = (blocks.size, ds.tilesize, ds.extra());
    let block = blocks.of[y * size + x];
    let (left, top) = (ds.inner(x as i32), ds.inner(y as i32));
    let inner = ds.inner_size();

    // Whether a square next to this one, or at a corner, is of the same block. `None`
    // outside the grid.
    let is_joined = |dx: i32, dy: i32| {
        let coord = |v: usize, d: i32| v.checked_add_signed(d as isize).filter(|&v| v < size);
        let (x, y) = (coord(x, dx)?, coord(y, dy)?);
        Some(blocks.of[y * size + x] == block)
    };
    // There the line is thin, and the square larger.
    let thin = ds.thin_line();
    let wider = |dx, dy| match is_joined(dx, dy) {
        Some(true) if dx + dy < 0 => extra - (thin - 1) / 2,
        Some(true) => extra - thin / 2,
        _ => 0,
    };
    let (to_left, to_right) = (wider(-1, 0), wider(1, 0));
    let (above, below) = (wider(0, -1), wider(0, 1));
    let (cx, cy) = (left - to_left, top - above);
    let (cw, ch) = (inner + to_left + to_right, inner + above + below);

    dr.clip(cx, cy, cw, ch);
    let background = match tile.background {
        Background::Highlight | Background::HighlightPencil => Col::Highlight,
        Background::Plain | Background::Pencil => Col::Background,
    };
    dr.rect(cx, cy, cw, ch, background);
    if matches!(
        tile.background,
        Background::Pencil | Background::HighlightPencil
    ) {
        let corner = [(cx, cy), (cx + cw / 2, cy), (cx, cy + ch / 2)];
        dr.polygon(&corner, Some(Col::Highlight), Col::Highlight);
    }

    // The corners of thick lines around other blocks.
    for (dx, dy) in [(-1, -1), (1, -1), (-1, 1), (1, 1)] {
        if is_joined(dx, dy) == Some(false) {
            let corner = |start: i32, d: i32| start + if d < 0 { -extra } else { inner };
            dr.rect(corner(left, dx), corner(top, dy), extra, extra, Col::Border);
        }
    }

    let is_first = blocks.list[block].squares[0] == y * size + x;
    if is_first && let Some(clue) = blocks.list[block].clue {
        // One kind of clue needs no sign, nor does a block of one square.
        let has_sign = !state.puzzle.multiplication_only && blocks.list[block].squares.len() > 1;
        let text = clue_text(dr, clue, has_sign);
        let align = Align {
            h: HAlign::Left,
            v: VAlign::Baseline,
        };
        let colour = if tile.is_clue_wrong {
            Col::Error
        } else {
            Col::Clue
        };
        let (x, y) = (left + 2 * extra, top + 2 * extra + ts / 4);
        dr.text(x, y, FontType::Variable, ts / 4, align, colour, &text);
    }

    if tile.digit > 0 {
        let colour = if tile.is_wrong { Col::Error } else { Col::User };
        let centre = if ds.is_large() {
            // C's digits touch long clues.
            (left + inner / 2, top + ts / 2 + extra)
        } else {
            (left + ts / 2, top + ts / 2)
        };
        draw_digit(dr, centre, ts / 2, colour, tile.digit);
    } else if tile.pencils != 0 {
        draw_pencils(dr, ds, (left, top), is_first, tile.pencils);
    }
    dr.unclip();
    dr.update(cx, cy, cw, ch);
}

fn clue_text(dr: &Drawing<'_>, Clue { op, value }: Clue, has_sign: bool) -> String {
    let sign = match op {
        _ if !has_sign => "",
        Op::Add => "+",
        Op::Sub => dr.text_fallback(&["\u{2212}", "-"]),
        Op::Mul => dr.text_fallback(&["\u{d7}", "*"]),
        Op::Div => dr.text_fallback(&["\u{f7}", "/"]),
    };
    format!("{value}{sign}")
}

fn draw_digit(dr: &mut Drawing<'_>, (x, y): (i32, i32), size: i32, colour: Col, digit: Digit) {
    let text = digit.to_string();
    dr.text(x, y, FontType::Variable, size, Align::CENTRE, colour, &text);
}

/// Draws pencil marks as large as fits, in rows, below the clue if there is one.
fn draw_pencils(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (left, top): (i32, i32),
    is_first: bool,
    pencils: u16,
) {
    let (ts, extra) = (ds.tilesize, ds.extra());
    let clue_height = if is_first { ts / 4 } else { 0 };
    // C's marks can reach into the lines to the right and below.
    let (width, height) = if ds.is_large() {
        let margin = if is_first { 3 * extra } else { 0 };
        (ds.inner_size(), ds.inner_size() - clue_height - margin)
    } else {
        (ts - extra, ts - extra - clue_height)
    };

    let count = pencils.count_ones() as i32;
    let rows = |columns: i32| ((count + columns - 1) / columns).max(2);
    let mut best = (0.0, 3);
    for columns in 3..count.max(4) {
        let size = (width as f32 / columns as f32).min(height as f32 / rows(columns) as f32);
        if size > best.0 {
            best = (size, columns);
        }
    }
    let columns = best.1;
    let rows = rows(columns);

    // In whole pixels, so that they are at equal distances.
    let size = (width / columns).min(height / rows);
    let (left, first_row) = if ds.is_large() {
        let bottom = top + ds.inner_size();
        (
            left + (width - size * columns) / 2,
            bottom - height + (height - size * rows) / 2,
        )
    } else {
        let first_row = top + (ts - size * rows) / 2;
        let below_clue = top + 3 * extra + clue_height;
        (
            left + (ts - size * columns) / 2,
            if is_first {
                first_row.max(below_clue)
            } else {
                first_row
            },
        )
    };
    let digits = (1..u16::BITS as Digit).filter(|digit| pencils & 1 << digit != 0);
    for (digit, i) in digits.zip(0..) {
        let (column, row) = (i % columns, i / columns);
        let x = left + size * (2 * column + 1) / 2;
        let y = first_row + size * (2 * row + 1) / 2;
        draw_digit(dr, (x, y), size, Col::Pencil, digit);
    }
}
