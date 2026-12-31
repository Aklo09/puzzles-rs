//! Drawing the grid.

use puzzles_core::drawing::Drawing;
use puzzles_core::game::Rect;

use super::board::{Clue, Dir, Dirs, Wrong};
use super::{Col, State, Style, Ui};

/// Where squares are, in pixels.
#[derive(Clone, Copy, Debug)]
pub(super) struct Layout {
    /// The size of a square. It is odd, so that there is a pixel in the middle.
    #[doc(alias = "TILE_SIZE")]
    pub(super) tile: i32,
    /// The space around the grid.
    #[doc(alias = "BORDER")]
    border: i32,
}

impl Layout {
    pub(super) const fn new(tilesize: i32, style: Style) -> Self {
        let tile = (tilesize - 1) / 2 * 2 + 1;
        let border = match style {
            Style::Traditional => tile / 2,
            // The outer squares have empty space at the edge already.
            Style::Loopy => tile / 8,
        };
        Self { tile, border }
    }

    /// The size of the picture for a number of squares.
    pub(super) const fn length(self, squares: i32) -> i32 {
        squares
            .saturating_mul(self.tile)
            .saturating_add(2 * self.border)
    }

    /// The left or top edge of a column or row.
    #[doc(alias = "COORD")]
    const fn coord(self, x: i32) -> i32 {
        x * self.tile + self.border
    }

    /// The middle of a square.
    #[doc(alias = "CENTERED_COORD")]
    pub(super) const fn centre(self, (x, y): (i32, i32)) -> (i32, i32) {
        let half = self.tile / 2;
        (self.coord(x) + half, self.coord(y) + half)
    }

    /// The column and row a pixel is in; negative or too large outside the grid.
    #[doc(alias = "FROMCOORD")]
    pub(super) const fn square_at(self, (x, y): (i32, i32)) -> (i32, i32) {
        (
            (x - self.border).div_euclid(self.tile),
            (y - self.border).div_euclid(self.tile),
        )
    }

    pub(super) const fn square_rect(self, (x, y): (i32, i32)) -> Rect {
        Rect {
            x: self.coord(x),
            y: self.coord(y),
            w: self.tile,
            h: self.tile,
        }
    }

    /// Half of the width of lines, without the pixel in the middle.
    const fn half_line(self) -> i32 {
        self.tile / 2 / 4
    }

    /// Half of the width of the grid's lines, as above. Up to 48 pixels a tile there is only
    /// that pixel, as in C.
    const fn half_grid_line(self) -> i32 {
        self.tile / 48
    }

    /// The width of crosses and of the outlines of circles. Up to 48 pixels a tile it is
    /// C's, one pixel.
    fn mark_line(self) -> i32 {
        (self.tile / 24).max(1)
    }
}

/// How a square looks, apart from its clue.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    lines: Dirs,
    marks: Dirs,
    wrong: Wrong,
    /// The lines that a drag changes.
    drag: Dirs,
    is_flash: bool,
    has_cursor: bool,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    /// Per square, or `None` if nothing was.
    #[doc(alias = "lflags")]
    looks: Vec<Option<Look>>,
    #[doc(alias = "started")]
    has_frame: bool,
}

impl DrawState {
    pub(super) fn new(squares: usize) -> Self {
        Self {
            tilesize: 1,
            looks: vec![None; squares],
            has_frame: false,
        }
    }

    pub(super) const fn set_tilesize(&mut self, tilesize: i32) {
        self.tilesize = tilesize;
    }

    pub(super) const fn layout(&self, style: Style) -> Layout {
        Layout::new(self.tilesize, style)
    }
}

// C: pearl.c, game_redraw()
pub(super) fn redraw(
    dr: &mut Drawing<'_>,
    ds: &mut DrawState,
    state: &State,
    ui: &Ui,
    is_flash: bool,
) {
    let puzzle = &state.puzzle;
    let (w, h) = (puzzle.w as i32, puzzle.h as i32);
    let layout = ds.layout(ui.style);
    if !ds.has_frame {
        if ui.style == Style::Traditional {
            // The squares draw a part of the left and upper lines themselves.
            let line = (layout.tile / 32).max(1);
            let corner = layout.coord(0) - line;
            let own = 1 + layout.half_grid_line();
            let length = |squares| squares * layout.tile + 2 * line + own;
            dr.rect(corner, corner, length(w), length(h), Col::Grid);
        }
        dr.update(0, 0, layout.length(w), layout.length(h));
        ds.has_frame = true;
    }

    let mut drag = vec![Dirs::NONE; state.lines.len()];
    for flip in (ui.drag.iter()).flat_map(|drag| drag.flips(puzzle, &state.lines)) {
        drag[flip.from].toggle(flip.dir);
        drag[flip.to].toggle(flip.dir.opposite());
    }
    for square in puzzle.columns() {
        let look = Look {
            lines: state.lines[square],
            marks: state.marks[square],
            wrong: state.wrong[square],
            drag: drag[square],
            is_flash,
            has_cursor: ui.is_cursor_visible && puzzle.position(square) == ui.cursor,
        };
        if ds.looks[square] != Some(look) {
            draw_square(dr, layout, state, ui.style, square, look);
            ds.looks[square] = Some(look);
        }
    }
}

fn draw_square(
    dr: &mut Drawing<'_>,
    layout: Layout,
    state: &State,
    style: Style,
    square: usize,
    look: Look,
) {
    let puzzle = &state.puzzle;
    let at = puzzle.position(square);
    let Rect { x, y, w: tile, .. } = layout.square_rect(at);
    let (cx, cy) = layout.centre(at);
    let line = layout.half_line();
    dr.clip(x, y, tile, tile);

    let fill = if look.has_cursor {
        Col::CursorSquare
    } else {
        Col::Background
    };
    dr.rect(x, y, tile, tile, fill);
    match style {
        Style::Loopy => dr.circle(cx, cy, line, Some(Col::Grid), Col::Grid),
        Style::Traditional => {
            // From the corner of this square to those of the next ones.
            let half = layout.half_grid_line();
            if half == 0 {
                dr.line(x, y, x + tile, y, Col::Grid);
                dr.line(x, y, x, y + tile, Col::Grid);
            } else {
                dr.rect(x, y, tile, half + 1, Col::Grid);
                dr.rect(x, y, half + 1, tile, Col::Grid);
            }
        }
    }
    for dir in Dir::ALL {
        if puzzle.beside(square, dir).is_none() {
            continue;
        }
        let (dx, dy) = dir.delta();
        let (ex, ey) = (cx + tile / 2 * dx, cy + tile / 2 * dy);
        if look.marks.contains(dir) {
            draw_cross(dr, (ex, ey), line, layout.mark_line());
        } else if style == Style::Loopy {
            let half = layout.half_grid_line();
            if half == 0 {
                dr.line(cx, cy, ex, ey, Col::Grid);
            } else {
                let (left, top) = (cx.min(ex) - half, cy.min(ey) - half);
                let (w, h) = ((ex - cx).abs(), (ey - cy).abs());
                dr.rect(left, top, w + 2 * half + 1, h + 2 * half + 1, Col::Grid);
            }
        }
    }

    // In this order, as each covers the middle of the square.
    let laid = if look.is_flash { Col::Flash } else { Col::Line };
    draw_lines(dr, layout, (cx, cy), look.lines, laid);
    draw_lines(dr, layout, (cx, cy), look.wrong.lines, Col::Error);
    let (mut off, mut on) = (look.drag, look.drag);
    for dir in Dir::ALL {
        let set = if look.lines.contains(dir) {
            &mut on
        } else {
            &mut off
        };
        set.remove(dir);
    }
    draw_lines(dr, layout, (cx, cy), off, Col::DragOff);
    draw_lines(dr, layout, (cx, cy), on, Col::DragOn);

    if let Some(clue) = puzzle.clues[square] {
        let (fill, outline) = match clue {
            Clue::Straight => (Col::Straight, Col::StraightOutline),
            Clue::Corner => (Col::Corner, Col::CornerOutline),
        };
        let fill = if look.is_flash { Col::Flash } else { fill };
        if look.wrong.clue {
            dr.circle(cx, cy, tile * 3 / 8, Some(Col::Error), Col::Error);
        }
        let line = layout.mark_line();
        if line > 1 {
            dr.circle(cx, cy, tile / 4, Some(outline), outline);
            dr.circle(cx, cy, tile / 4 - line, Some(fill), fill);
        } else {
            dr.circle(cx, cy, tile / 4, Some(fill), outline);
        }
    }
    dr.unclip();
    dr.update(x, y, tile, tile);
}

/// Draws lines from the middle of a square.
#[doc(alias = "draw_lines_specific")]
fn draw_lines(
    dr: &mut Drawing<'_>,
    layout: Layout,
    (cx, cy): (i32, i32),
    lines: Dirs,
    colour: Col,
) {
    let (half, line) = (layout.tile / 2, layout.half_line());
    for dir in lines.iter() {
        let (dx, dy) = dir.delta();
        let (left, top) = (cx + (half * dx).min(0), cy + (half * dy).min(0));
        if dir.is_horizontal() {
            dr.rect(left, top - line, half + 1, 2 * line + 1, colour);
        } else {
            dr.rect(left - line, top, 2 * line + 1, half + 1, colour);
        }
        // Where the lines meet.
        dr.rect(cx - line, cy - line, 2 * line + 1, 2 * line + 1, colour);
    }
}

/// Draws a cross that goes `size` pixels to each side of its middle.
fn draw_cross(dr: &mut Drawing<'_>, (x, y): (i32, i32), size: i32, line: i32) {
    if line == 1 {
        dr.line(x - size, y - size, x + size, y + size, Col::Cross);
        dr.line(x - size, y + size, x + size, y - size, Col::Cross);
        return;
    }
    let (x, y, size, line) = (x as f32, y as f32, size as f32, line as f32);
    dr.thick_line(line, x - size, y - size, x + size, y + size, Col::Cross);
    dr.thick_line(line, x - size, y + size, x + size, y - size, Col::Cross);
}
