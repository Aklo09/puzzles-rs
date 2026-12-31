//! Draws the grid: blocks with thick lines around them, cages, numbers and pencil marks.

use puzzles_core::drawing::{Align, Drawing, FontType, HAlign, VAlign};
use puzzles_core::latin::Digit;

use super::board::{Blocks, Board};
use super::text::sign;
use super::{Col, Highlight, State};

/// The size of a tile, and what was drawn last.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    /// The squares, row by row. `None` before the first frame.
    drawn: Vec<Option<Tile>>,
}

/// What a square shows, apart from its block, its cage and the cage's sum.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tile {
    /// 0 for none.
    number: Digit,
    /// Pencil marks, as bits from 1 for a 1. They only show if there is no number.
    pencils: u32,
    background: Background,
    /// The number is twice in a region or cage.
    is_wrong: bool,
    /// The numbers in the cage don't have its sum.
    is_sum_wrong: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Background {
    Plain,
    /// Selected for a number, or a frame of the flash.
    Highlight,
    /// Selected for pencil marks.
    Pencil,
}

/// The space around the grid in pixels, for a number of pixels a tile.
#[doc(alias = "BORDER")]
pub(super) const fn border(tilesize: i32) -> i32 {
    tilesize / 2
}

impl DrawState {
    pub(super) fn new(area: usize) -> Self {
        Self {
            tilesize: 0,
            drawn: vec![None; area],
        }
    }

    pub(super) const fn tilesize(&self) -> i32 {
        self.tilesize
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

    /// The width of the lines between squares of a block and around cages: a third of the
    /// thick lines, which is one pixel as in C if tiles aren't large.
    fn thin_line(&self) -> i32 {
        (2 * self.extra() + 2) / 3
    }

    /// How far the inside of a cage is from the edge of a square.
    fn cage_inset(&self) -> i32 {
        3 * self.extra() + self.thin_line() - 1
    }

    /// The height of the digits of a sum in a large tile.
    const fn sum_height(&self) -> i32 {
        self.tilesize * 3 / 16
    }

    /// The left or top edge of the inside of a square, next to a thick line.
    pub(super) fn inner(&self, square: i32) -> i32 {
        square * self.tilesize + border(self.tilesize) + 1 + self.extra()
    }

    /// The width of a square between thick lines.
    fn inner_size(&self) -> i32 {
        self.tilesize - 1 - 2 * self.extra()
    }

    /// The column or row of a pixel.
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
    let board = &state.puzzle.board;
    let size = board.size;
    let ts = ds.tilesize;
    let is_first = ds.drawn.iter().all(Option::is_none);
    if is_first {
        // The lines are what the squares leave of this.
        let (corner, extra) = (border(ts), ds.extra());
        let side = size as i32 * ts + 1 + 2 * extra;
        dr.rect(corner - extra, corner - extra, side, side, Col::Border);
        draw_thin_lines(dr, ds, board);
    }

    let errors = state.find_errors();
    for (x, y) in (0..size).flat_map(|x| (0..size).map(move |y| (x, y))) {
        let square = y * size + x;
        let is_selected = highlight.is_visible && highlight.at == (x as i32, y as i32);
        let tile = Tile {
            number: state.grid[square],
            pencils: state.pencils[square],
            background: match (is_selected, highlight.is_pencil) {
                (true, true) => Background::Pencil,
                (true, false) => Background::Highlight,
                (false, _) if is_flash => Background::Highlight,
                (false, _) => Background::Plain,
            },
            is_wrong: errors.numbers[square],
            is_sum_wrong: errors.sums[square],
        };
        if ds.drawn[square] != Some(tile) {
            ds.drawn[square] = Some(tile);
            draw_tile(dr, ds, state, (x, y), tile);
        }
    }

    if is_first {
        let whole = size as i32 * ts + 2 * border(ts) + 1;
        dr.update(0, 0, whole, whole);
    }
}

/// Draws where the lines between squares of a block will be. The squares then cover all
/// but the lines themselves.
fn draw_thin_lines(dr: &mut Drawing<'_>, ds: &DrawState, board: &Board) {
    let size = board.size;
    let width = 1 + 2 * ds.extra();
    let inner = ds.inner_size();
    for y in 0..size {
        for x in 0..size {
            let is_joined = |dx: usize, dy: usize| {
                let square = (x + dx < size && y + dy < size).then(|| (y + dy) * size + x + dx);
                square.is_some_and(|other| board.blocks.of(other) == board.blocks.of(y * size + x))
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

/// Tells whether squares near one are in the same block, by how many columns and rows they
/// are away. `None` outside the grid.
fn near(blocks: &Blocks, size: usize, (x, y): (usize, usize)) -> impl Fn(i32, i32) -> Option<bool> {
    move |dx, dy| {
        let coord = |v: usize, d: i32| v.checked_add_signed(d as isize).filter(|&v| v < size);
        let (other_x, other_y) = (coord(x, dx)?, coord(y, dy)?);
        Some(blocks.of(other_y * size + other_x) == blocks.of(y * size + x))
    }
}

/// The directions to the squares at the corners of one.
const CORNERS: [(i32, i32); 4] = [(-1, -1), (1, -1), (-1, 1), (1, 1)];

#[doc(alias = "draw_number")]
fn draw_tile(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    state: &State,
    (x, y): (usize, usize),
    tile: Tile,
) {
    let puzzle = &*state.puzzle;
    let board = &puzzle.board;
    let square = y * board.size + x;
    let (ts, extra) = (ds.tilesize, ds.extra());
    let (left, top) = (ds.inner(x as i32), ds.inner(y as i32));
    let inner = ds.inner_size();
    let is_joined = near(&board.blocks, board.size, (x, y));

    // Next to squares of the block the line is thin, and the square larger.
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
        Background::Highlight => Col::Highlight,
        _ if board.is_on_x(square) => Col::Diagonals,
        _ => Col::Background,
    };
    dr.rect(cx, cy, cw, ch, background);
    if tile.background == Background::Pencil {
        let corner = [(cx, cy), (cx + cw / 2, cy), (cx, cy + ch / 2)];
        dr.polygon(&corner, Some(Col::Highlight), Col::Highlight);
    }

    // The corners of thick lines around other blocks.
    for (dx, dy) in CORNERS {
        if is_joined(dx, dy) == Some(false) {
            let corner = |start: i32, d: i32| start + if d < 0 { -extra } else { inner };
            dr.rect(corner(left, dx), corner(top, dy), extra, extra, Col::Border);
        }
    }

    let mut sum = None;
    if let Some(cages) = &puzzle.cages {
        let colour = |normal| {
            if tile.is_sum_wrong {
                Col::Error
            } else {
                normal
            }
        };
        // Beside a line of any width, but in a jigsaw at the same place in all squares, as
        // otherwise the lines of cages would not meet.
        let inside = if board.is_jigsaw() {
            (left, top, inner, inner)
        } else {
            (cx, cy, cw, ch)
        };
        let is_joined = near(&cages.blocks, board.size, (x, y));
        draw_cage(dr, ds, inside, is_joined, colour(Col::Cage));

        sum = Some(cages.clues[square]).filter(|&sum| sum != 0);
        if let Some(sum) = sum {
            let align = Align {
                h: HAlign::Left,
                v: VAlign::Baseline,
            };
            let (x, y) = if ds.is_large() {
                // At the same distance from the lines of the cage everywhere.
                let gap = ds.cage_inset() + extra;
                (inside.0 + gap, inside.1 + gap + ds.sum_height())
            } else {
                (left + 4 * extra, top + 4 * extra + ts / 4)
            };
            let (font, colour) = (FontType::Variable, colour(Col::Sum));
            dr.text(x, y, font, ts / 4, align, colour, &sum.to_string());
        }
    }

    if tile.number > 0 {
        let colour = if puzzle.givens[square] {
            Col::Clue
        } else if tile.is_wrong {
            Col::Error
        } else {
            Col::User
        };
        let centre = if ds.is_large() {
            // C's numbers aren't quite in the middle, and touch sums.
            let below_sum = if puzzle.cages.is_some() { 3 * extra } else { 0 };
            (left + inner / 2, top + inner / 2 + below_sum)
        } else {
            (left + ts / 2, top + ts / 2)
        };
        draw_number(dr, centre, ts / 2, colour, tile.number);
    } else if tile.pencils != 0 {
        let is_killer = puzzle.cages.is_some();
        draw_pencils(
            dr,
            ds,
            (left, top),
            (is_killer, sum.is_some()),
            tile.pencils,
        );
    }
    dr.unclip();
    dr.update(cx, cy, cw, ch);
}

/// Draws the part of a cage's outline that is in one square.
///
/// `is_joined` tells which squares near this one are in the same cage.
fn draw_cage(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y, w, h): (i32, i32, i32, i32),
    is_joined: impl Fn(i32, i32) -> Option<bool>,
    colour: Col,
) {
    let inset = 3 * ds.extra();
    // Lines get wider to the inside.
    let wide = ds.thin_line() - 1;
    // Between two pixels, both included.
    let mut line = |(x1, y1): (i32, i32), (x2, y2): (i32, i32)| {
        if wide == 0 {
            dr.line(x1, y1, x2, y2, colour);
        } else {
            dr.rect(x1, y1, x2 - x1 + 1, y2 - y1 + 1, colour);
        }
    };

    let has_edge = |dx, dy| is_joined(dx, dy) != Some(true);
    let (has_left, has_right) = (has_edge(-1, 0), has_edge(1, 0));
    let (has_top, has_bottom) = (has_edge(0, -1), has_edge(0, 1));
    let shift = |has_edge| if has_edge { inset } else { 0 };
    let (left, right) = (x - 1 + shift(has_left), x + w - shift(has_right));
    let (top, bottom) = (y - 1 + shift(has_top), y + h - shift(has_bottom));
    if has_top {
        line((left, top), (right, top + wide));
    }
    if has_bottom {
        line((left, bottom - wide), (right, bottom));
    }
    if has_left {
        line((left, top), (left + wide, bottom));
    }
    if has_right {
        line((right - wide, top), (right, bottom));
    }

    // Where two edges of other squares meet in a corner of this one.
    for (dx, dy) in CORNERS {
        if has_edge(dx, 0) || has_edge(0, dy) || is_joined(dx, dy) != Some(false) {
            continue;
        }
        // Both pixels of the width, and the end at the side of the square.
        let part = |d: i32, low: i32, high: i32| {
            if d < 0 {
                (low + inset, low + inset + wide, low)
            } else {
                (high - inset - wide, high - inset, high)
            }
        };
        let (x1, x2, end_x) = part(dx, left, right);
        let (y1, y2, end_y) = part(dy, top, bottom);
        let across = ((x1.min(end_x), y1), (x2.max(end_x), y2));
        let down = ((x1, y1.min(end_y)), (x2, y2.max(end_y)));
        let (first, second) = if (dx, dy) == (1, 1) {
            (down, across)
        } else {
            (across, down)
        };
        line(first.0, first.1);
        line(second.0, second.1);
    }
}

fn draw_number(dr: &mut Drawing<'_>, (x, y): (i32, i32), size: i32, colour: Col, number: Digit) {
    let text = sign(number).to_string();
    dr.text(x, y, FontType::Variable, size, Align::CENTRE, colour, &text);
}

/// Draws pencil marks as large as fits, in rows, inside of the cage and below its sum.
fn draw_pencils(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (left, top): (i32, i32),
    (is_killer, has_sum): (bool, bool),
    pencils: u32,
) {
    let (ts, extra) = (ds.tilesize, ds.extra());
    // C's marks can reach into the lines to the right and below, and into sums.
    let (margin, sum_height, side) = if ds.is_large() {
        let sum_height = 2 * extra + ds.sum_height();
        (ds.cage_inset(), sum_height, ds.inner_size())
    } else {
        (3 * extra, ts / 4, ts - extra)
    };
    let margin = if is_killer { margin } else { 0 };
    let sum_height = if has_sum { sum_height } else { 0 };
    let width = side - 2 * margin;
    let height = width - sum_height;

    let count = pencils.count_ones() as i32;
    let rows = |columns: i32| ((count + columns - 1) / columns).max(2);
    let mut best = (0.0, 3);
    for columns in 3..count.max(4) {
        let size = (width as f32 / columns as f32).min(height as f32 / rows(columns) as f32);
        if size >= best.0 {
            best = (size, columns);
        }
    }
    let columns = best.1;
    let rows = rows(columns);

    // In whole pixels, so that they are at equal distances.
    let size = (width / columns).min(height / rows);
    let below_sum = top + margin + sum_height;
    let (left, first_row) = if ds.is_large() {
        (
            left + (side - size * columns) / 2,
            below_sum + (height - size * rows) / 2,
        )
    } else {
        let first_row = top + (ts - size * rows) / 2;
        (
            left + (ts - size * columns) / 2,
            if has_sum {
                first_row.max(below_sum)
            } else {
                first_row
            },
        )
    };
    let numbers = (1..u32::BITS as Digit).filter(|number| pencils & 1 << number != 0);
    for (number, i) in numbers.zip(0..) {
        let (column, row) = (i % columns, i / columns);
        let x = left + size * (2 * column + 1) / 2;
        let y = first_row + size * (2 * row + 1) / 2;
        draw_number(dr, (x, y), size, Col::Pencil, number);
    }
}
