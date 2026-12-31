//! Drawing the grid.

use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::game::Rect;
use puzzles_core::latin::Digit;

use super::board::Mark;
use super::{Col, State, Ui};

/// The space around the grid, in pixels.
pub(super) const fn border(tilesize: i32) -> i32 {
    tilesize / 2
}

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    mark: Option<Mark>,
    /// If it is shown.
    number: Option<Digit>,
    is_error: bool,
    is_flash: bool,
    has_cursor: bool,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    /// Per square, or `None` if nothing was.
    looks: Vec<Option<Look>>,
    #[doc(alias = "started")]
    has_frame: bool,
}

impl DrawState {
    pub(super) fn new(squares: usize) -> Self {
        Self {
            tilesize: 0,
            looks: vec![None; squares],
            has_frame: false,
        }
    }

    pub(super) const fn set_tilesize(&mut self, tilesize: i32) {
        self.tilesize = tilesize;
    }

    /// The left or top edge in pixels of a column or row.
    #[doc(alias = "COORD")]
    const fn coord(&self, x: i32) -> i32 {
        x * self.tilesize + border(self.tilesize)
    }

    /// The column or row a pixel is in; negative or too large outside the grid.
    #[doc(alias = "FROMCOORD")]
    pub(super) const fn square_at(&self, x: i32) -> i32 {
        (x - border(self.tilesize) + self.tilesize) / self.tilesize - 1
    }

    pub(super) const fn square_rect(&self, (x, y): (i32, i32)) -> Rect {
        Rect {
            x: self.coord(x),
            y: self.coord(y),
            w: self.tilesize,
            h: self.tilesize,
        }
    }

    /// The width of the grid's lines in each of the squares beside them. Up to 48 pixels a
    /// tile it is C's, one pixel.
    const fn grid_line(&self) -> i32 {
        (self.tilesize + 47) / 48
    }

    /// The width of circles and of the cursor's corners. Below 48 pixels a tile it is C's,
    /// one pixel.
    fn mark_line(&self) -> i32 {
        (self.tilesize / 24).max(1)
    }

    /// The radius of a circle that just fits in a square, with C's lines around it.
    #[doc(alias = "CRAD")]
    const fn radius(&self) -> i32 {
        self.tilesize / 2 - 1
    }

    /// The size of one digit, for which a circle has room.
    #[doc(alias = "TEXTSZ")]
    const fn text_size(&self) -> i32 {
        14 * self.radius() / 10 - 1
    }
}

// C: singles.c, game_redraw()
pub(super) fn redraw(
    dr: &mut Drawing<'_>,
    ds: &mut DrawState,
    state: &State,
    ui: &Ui,
    is_flash: bool,
) {
    let board = &state.board;
    let (w, h) = (board.w as i32, board.h as i32);
    let ts = ds.tilesize;
    if !ds.has_frame {
        let line = ds.grid_line();
        let corner = ds.coord(0) - line;
        let size = (ts * w + 2 * line, ts * h + 2 * line);
        draw_outline(dr, (corner, corner), size, line);
        dr.update(0, 0, ts * w + 2 * border(ts), ts * h + 2 * border(ts));
        ds.has_frame = true;
    }
    for at in (0..w).flat_map(|x| (0..h).map(move |y| (x, y))) {
        let square = board.index(at);
        let look = Look {
            mark: board.marks[square],
            number: (ui.shows_black_numbers || !board.is_black(square))
                .then(|| board.numbers[square]),
            is_error: state.errors[square],
            is_flash,
            has_cursor: ui.is_cursor_visible && ui.cursor == at,
        };
        if ds.looks[square] != Some(look) {
            draw_square(dr, ds, at, look);
            ds.looks[square] = Some(look);
        }
    }
}

#[doc(alias = "tile_redraw")]
fn draw_square(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32), look: Look) {
    let ts = ds.tilesize;
    let (left, top) = (ds.coord(x), ds.coord(y));
    let (cx, cy) = (left + ts / 2, top + ts / 2);
    let is_black = look.mark == Some(Mark::Black);

    let fill = match (is_black, look.is_error, look.is_flash) {
        (true, true, _) => Col::Error,
        (true, false, _) => Col::Black,
        (false, _, true) => Col::Flash,
        (false, _, false) => Col::Background,
    };
    dr.rect(left, top, ts, ts, fill);
    draw_outline(dr, (left, top), (ts, ts), ds.grid_line());

    let colour = |normal| if look.is_error { Col::Error } else { normal };
    if look.mark == Some(Mark::Circle) {
        let colour = colour(Col::Circle);
        let radius = ds.radius() + 1 - ds.grid_line();
        dr.circle(cx, cy, radius, Some(colour), colour);
        dr.circle(cx, cy, radius - ds.mark_line(), Some(fill), colour);
    }

    if let Some(number) = look.number {
        let text = number.to_string();
        let size = match text.len() {
            1 => ds.text_size(),
            // C divides without a sign, which only differs for tiles of 2 pixels or less.
            length => (2 * ds.radius() - 1).div_euclid(length as i32),
        };
        let colour = if is_black {
            Col::BlackNumber
        } else {
            colour(Col::Number)
        };
        let font = FontType::Variable;
        dr.text(cx, cy, font, size, Align::CENTRE, colour, &text);
    }

    if look.has_cursor {
        let colour = if is_black {
            Col::CursorBlack
        } else {
            Col::Cursor
        };
        draw_corners(dr, (cx, cy), ds.text_size() / 2, ds.mark_line(), colour);
    }

    dr.update(left, top, ts, ts);
}

/// Draws the outline of a rectangle in the grid's colour, `line` pixels wide.
fn draw_outline(dr: &mut Drawing<'_>, (x, y): (i32, i32), (w, h): (i32, i32), line: i32) {
    if line == 1 {
        dr.rect_outline(x, y, w, h, Col::Grid);
        return;
    }
    dr.rect(x, y, w, line, Col::Grid);
    dr.rect(x, y + h - line, w, line, Col::Grid);
    dr.rect(x, y, line, h, Col::Grid);
    dr.rect(x + w - line, y, line, h, Col::Grid);
}

/// Draws the corners of a square of half-size `r`, `line` pixels wide.
fn draw_corners(dr: &mut Drawing<'_>, (cx, cy): (i32, i32), r: i32, line: i32, colour: Col) {
    if line == 1 {
        dr.rect_corners(cx, cy, r, colour);
        return;
    }
    // Each stroke goes half of the way to the middle, as C's.
    let length = r - r / 2 + 1;
    let ends = |c: i32, length: i32| [c - r, c + r + 1 - length];
    for x in ends(cx, line) {
        for y in ends(cy, length) {
            dr.rect(x, y, line, length, colour);
        }
    }
    for x in ends(cx, length) {
        for y in ends(cy, line) {
            dr.rect(x, y, length, line, colour);
        }
    }
}
