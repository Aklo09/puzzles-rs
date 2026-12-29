//! Drawing.

use puzzles_core::drawing::{Align, Drawing, FontType, HAlign, VAlign};
use puzzles_core::game::Rect;

use super::{Clues, Col, Colour, FLASH_TIME, PREFERRED_TILE_SIZE, State, Ui};

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    colour: Option<Colour>,
    has_cursor: bool,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    w: usize,
    h: usize,
    /// Whether the lines around the grid are there.
    #[doc(alias = "started")]
    has_frame: bool,
    /// Per square, or `None` if nothing was.
    #[doc(alias = "visible")]
    looks: Vec<Option<Look>>,
    /// The colour of the numbers of each column, then of each row, or `None` if
    /// they aren't there.
    #[doc(alias = "numcolours")]
    numbers: Vec<Option<Col>>,
}

/// How many tiles the numbers beside `len` squares take.
#[doc(alias = "TLBORDER")]
pub(super) const fn number_tiles(len: i32) -> i32 {
    len / 5 + 2
}

/// The margin around everything.
#[doc(alias = "BORDER")]
const fn margin(tilesize: i32) -> i32 {
    tilesize.saturating_mul(3) / 4
}

/// The size in pixels of `len` squares with their numbers and margins.
#[doc(alias = "SIZE")]
pub(super) const fn pixels(len: i32, tilesize: i32) -> i32 {
    tilesize
        .saturating_mul(number_tiles(len).saturating_add(len))
        .saturating_add(tilesize / 2)
        .saturating_add(margin(tilesize).saturating_mul(2))
}

impl DrawState {
    pub(super) fn new(clues: &Clues) -> Self {
        let (w, h) = (clues.w, clues.h);
        Self {
            tilesize: PREFERRED_TILE_SIZE,
            w,
            h,
            has_frame: false,
            looks: vec![None; w * h],
            numbers: vec![None; w + h],
        }
    }

    pub(super) const fn set_tilesize(&mut self, tilesize: i32) {
        self.tilesize = tilesize;
    }

    /// The width of the thin lines: one pixel as in C, but wider above 48 pixels
    /// a tile. Every fifth line is three times as wide.
    const fn line_width(&self) -> i32 {
        (self.tilesize + 47) / 48
    }

    /// The width of the cursor's outline: two pixels as in C, but wider above 48
    /// pixels a tile.
    const fn cursor_width(&self) -> i32 {
        if self.tilesize <= 48 {
            2
        } else {
            self.tilesize / 20
        }
    }

    /// The left or top edge in pixels of square `x` out of `len`.
    #[doc(alias = "TOCOORD")]
    const fn coord(&self, len: usize, x: i32) -> i32 {
        let ts = self.tilesize;
        margin(ts) + ts / 2 + ts * (number_tiles(len as i32) + x)
    }

    /// The column and row at a point, also outside the grid.
    #[doc(alias = "FROMCOORD")]
    pub(super) const fn square_at(&self, x: i32, y: i32) -> (i32, i32) {
        let ts = self.tilesize;
        (
            (x - self.coord(self.w, -1)) / ts - 1,
            (y - self.coord(self.h, -1)) / ts - 1,
        )
    }

    pub(super) const fn square_rect(&self, (x, y): (i32, i32)) -> Rect {
        Rect {
            x: self.coord(self.w, x),
            y: self.coord(self.h, y),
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
    flash_time: f32,
) {
    let clues = &*state.clues;
    let (w, h) = (ds.w as i32, ds.h as i32);
    if !ds.has_frame {
        let (ts, line) = (ds.tilesize, ds.line_width());
        dr.rect(
            ds.coord(ds.w, 0) - line,
            ds.coord(ds.h, 0) - line,
            w * ts + 3 * line,
            h * ts + 3 * line,
            Col::Grid,
        );
        dr.update(0, 0, pixels(w, ts), pixels(h, ts));
        ds.has_frame = true;
    }

    // Black and white change places twice.
    let is_flash = flash_time > 0.0
        && (flash_time <= FLASH_TIME / 3.0 || flash_time >= FLASH_TIME * 2.0 / 3.0);
    let cursor = ui.cursor_visible.then_some(ui.cursor);
    for (square, &colour) in state.squares.iter().enumerate() {
        let at = ((square % ds.w) as i32, (square / ds.w) as i32);
        let colour = match &ui.drag {
            Some(drag) if drag.contains(at) && clues.given[square].is_none() => drag.colour,
            _ => colour,
        };
        let look = Look {
            colour: if is_flash {
                colour.map(Colour::opposite)
            } else {
                colour
            },
            has_cursor: cursor == Some(at),
        };
        if ds.looks[square] != Some(look) {
            draw_square(dr, ds, at, look);
            ds.looks[square] = Some(look);
        }
    }

    for line in 0..clues.lines.len() {
        let is_at_cursor = cursor.is_some_and(|(x, y)| line as i32 == x || line as i32 == y + w);
        let colour = if state.is_wrong(line) {
            Col::Error
        } else if is_at_cursor {
            Col::CursorGuide
        } else {
            Col::Text
        };
        if ds.numbers[line] != Some(colour) {
            draw_numbers(dr, ds, clues, line, colour);
            ds.numbers[line] = Some(colour);
        }
    }
}

#[doc(alias = "grid_square")]
fn draw_square(dr: &mut Drawing<'_>, ds: &DrawState, at: (i32, i32), look: Look) {
    let Rect { x, y, w: ts, .. } = ds.square_rect(at);
    let line = ds.line_width();
    dr.rect(x, y, ts, ts, Col::Grid);

    // Every fifth line, and those around the grid, take more of both squares.
    let inside = |at: i32, len: usize| {
        let before = if at % 5 == 0 { 2 * line } else { line };
        let after = if at % 5 == 4 || at + 1 == len as i32 {
            line
        } else {
            0
        };
        (before, ts - before - after)
    };
    let (dx, w) = inside(at.0, ds.w);
    let (dy, h) = inside(at.1, ds.h);
    let (fill, cursor) = match look.colour {
        Some(Colour::Black) => (Col::Full, Col::FullCursor),
        Some(Colour::White) => (Col::Empty, Col::EmptyCursor),
        None => (Col::Unknown, Col::Cursor),
    };
    dr.rect(x + dx, y + dy, w, h, fill);
    if look.has_cursor {
        for i in 0..ds.cursor_width() {
            dr.rect_outline(x + dx + i, y + dy + i, w - 2 * i, h - 2 * i, cursor);
        }
    }
    dr.update(x, y, ts, ts);
}

/// Draws the numbers of a column or row.
fn draw_numbers(dr: &mut Drawing<'_>, ds: &DrawState, clues: &Clues, line: usize, colour: Col) {
    let ts = ds.tilesize;
    let runs = &clues.lines[line];
    let count = runs.len() as i32;
    // C has room for digits of 0.6 em with a gap as wide, two digits a column if
    // there are numbers above 9.
    let size = ((ts as f32 + 0.5) / if clues.has_small_font { 1.8 } else { 1.2 }) as i32;
    let column = i32::try_from(line).unwrap_or(0);
    let row = column - ds.w as i32;
    if row < 0 {
        let tiles = number_tiles(ds.h as i32);
        let (x, w, h) = (ds.coord(ds.w, column), ts, margin(ts) + tiles * ts);
        dr.clip(x, 0, w, h);
        dr.rect(x, 0, w, h, Col::Background);
        // A tile each, or closer if there are more numbers than tiles.
        let gaps = count.max(tiles) - 1;
        for (i, run) in (1..).zip(runs) {
            let y = margin(ts) + ts * (tiles - 1) - (count - i) * ts * (tiles - 1) / gaps;
            let (x, y) = (x + ts / 2, y + ts / 2);
            let text = run.to_string();
            dr.text(x, y, FontType::Variable, size, Align::CENTRE, colour, &text);
        }
        dr.unclip();
        dr.update(x, 0, w, h);
    } else {
        let tiles = number_tiles(ds.w as i32);
        let (y, w, h) = (ds.coord(ds.h, row), margin(ts) + tiles * ts, ts);
        dr.clip(0, y, w, h);
        dr.rect(0, y, w, h, Col::Background);
        let gap = if count > tiles { " " } else { "  " };
        let numbers: Vec<String> = runs.iter().map(ToString::to_string).collect();
        let align = Align {
            h: HAlign::Right,
            v: VAlign::Centre,
        };
        let text = numbers.join(gap);
        dr.text(
            w,
            y + ts / 2,
            FontType::Variable,
            size,
            align,
            colour,
            &text,
        );
        dr.unclip();
        dr.update(0, y, w, h);
    }
}
