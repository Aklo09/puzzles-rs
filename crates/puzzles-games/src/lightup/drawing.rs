//! Drawing.

use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::game::Rect;

use super::board::{Mark, Size, Square};
use super::{Col, PREFERRED_TILE_SIZE, State, Ui};

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    kind: Kind,
    has_cursor: bool,
    is_flash: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Black {
        clue: Option<u8>,
        is_wrong: bool,
    },
    White {
        is_lit: bool,
        /// A light, or the spot where there can't be one.
        mark: Option<Mark>,
        /// Whether a light is reached by another.
        is_overlap: bool,
    },
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    size: Size,
    /// Whether the line around the grid is there.
    #[doc(alias = "started")]
    has_frame: bool,
    /// Per square, or `None` if nothing was.
    #[doc(alias = "flags")]
    looks: Vec<Option<Look>>,
}

/// The margin on each side of the grid.
#[doc(alias = "BORDER")]
pub(super) const fn margin(tilesize: i32) -> i32 {
    tilesize / 2
}

impl DrawState {
    pub(super) fn new(size: Size) -> Self {
        Self {
            tilesize: PREFERRED_TILE_SIZE,
            size,
            has_frame: false,
            looks: vec![None; size.area()],
        }
    }

    pub(super) const fn set_tilesize(&mut self, tilesize: i32) {
        self.tilesize = tilesize;
    }

    /// The width of the line inside each square's edge and around the grid: one
    /// pixel as in C, but wider above 48 pixels a tile.
    const fn line_width(&self) -> i32 {
        (self.tilesize + 47) / 48
    }

    /// The width of the outlines of lights and the cursor: one pixel as in C,
    /// but wider above 48 pixels a tile.
    const fn outline_width(&self) -> i32 {
        if self.tilesize <= 48 {
            1
        } else {
            (self.tilesize + 16) / 32
        }
    }

    /// The left or top edge in pixels of a column or row.
    #[doc(alias = "COORD")]
    const fn coord(&self, x: i32) -> i32 {
        x * self.tilesize + margin(self.tilesize)
    }

    /// The column and row at a point, also outside the grid.
    #[doc(alias = "FROMCOORD")]
    pub(super) const fn square_at(&self, x: i32, y: i32) -> (i32, i32) {
        let ts = self.tilesize;
        let margin = margin(ts);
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

pub(super) fn redraw(
    dr: &mut Drawing<'_>,
    ds: &mut DrawState,
    state: &State,
    ui: &Ui,
    is_flash: bool,
) {
    let board = &state.board;
    if !ds.has_frame {
        let (w, h) = (
            ds.size.w as i32 * ds.tilesize,
            ds.size.h as i32 * ds.tilesize,
        );
        for i in 1..=ds.line_width() {
            let at = ds.coord(0) - i;
            dr.rect_outline(at, at, w + 2 * i, h + 2 * i, Col::Grid);
        }
        let margins = 2 * margin(ds.tilesize);
        dr.update(0, 0, w + margins, h + margins);
        ds.has_frame = true;
    }

    for square in ds.size.by_column() {
        let (x, y) = ds.size.position(square);
        let at = (x as i32, y as i32);
        let kind = match board.squares[square] {
            Square::Black(clue) => Kind::Black {
                clue,
                is_wrong: clue.is_some_and(|clue| board.is_wrong(square, clue)),
            },
            Square::White { mark, lights } => {
                let is_lit = lights > 0;
                Kind::White {
                    is_lit,
                    mark: mark
                        .filter(|&mark| mark == Mark::Light || !is_lit || ui.show_marks_when_lit),
                    is_overlap: mark == Some(Mark::Light) && lights > 1,
                }
            }
        };
        let look = Look {
            kind,
            has_cursor: ui.cursor_visible && ui.cursor == at,
            is_flash,
        };
        if ds.looks[square] != Some(look) {
            ds.looks[square] = Some(look);
            draw_square(dr, ds, at, look);
        }
    }
}

#[doc(alias = "tile_redraw")]
fn draw_square(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32), look: Look) {
    let ts = ds.tilesize;
    let (x, y) = (ds.coord(x), ds.coord(y));
    let (cx, cy) = (x + ts / 2, y + ts / 2);

    let cursor = match look.kind {
        Kind::Black { clue, is_wrong } => {
            dr.rect(x, y, ts, ts, Col::Black);
            if let Some(clue) = clue {
                let colour = if is_wrong { Col::ErrorClue } else { Col::Clue };
                let text = clue.to_string();
                let size = ts * 3 / 5;
                dr.text(
                    cx,
                    cy,
                    FontType::Variable,
                    size,
                    Align::CENTRE,
                    colour,
                    &text,
                );
            }
            Col::BlackCursor
        }
        Kind::White {
            is_lit,
            mark,
            is_overlap,
        } => {
            let (fill, spot, cursor) = match (is_lit, look.is_flash) {
                (false, _) => (Col::Background, Col::Mark, Col::Cursor),
                (true, false) => (Col::Lit, Col::LitMark, Col::LitCursor),
                (true, true) => (Col::Flash, Col::LitMark, Col::LitCursor),
            };
            dr.rect(x, y, ts, ts, fill);
            for i in 0..ds.line_width() {
                dr.rect_outline(x + i, y + i, ts - 2 * i, ts - 2 * i, Col::Grid);
            }
            match mark {
                None => {}
                Some(Mark::Light) => {
                    let colour = if is_overlap { Col::Error } else { Col::Light };
                    draw_light(dr, ds, (cx, cy), colour);
                }
                Some(Mark::NonLight) => {
                    let size = ts / 4;
                    dr.rect(cx - size / 2, cy - size / 2, size, size, spot);
                }
            }
            cursor
        }
    };

    if look.has_cursor {
        // Wider ones grow outwards, away from a light.
        for i in 0..ds.outline_width() {
            let inset = ts / 8 - i;
            let size = ts - inset * 2;
            dr.rect_outline(x + inset, y + inset, size, size, cursor);
        }
    }
    dr.update(x, y, ts, ts);
}

fn draw_light(dr: &mut Drawing<'_>, ds: &DrawState, (cx, cy): (i32, i32), colour: Col) {
    // C: TILE_RADIUS
    let radius = 3 * (ds.tilesize - 1) / 8;
    let width = ds.outline_width();
    if width == 1 {
        dr.circle(cx, cy, radius, Some(colour), Col::LightOutline);
    } else {
        dr.circle(cx, cy, radius, Some(Col::LightOutline), Col::LightOutline);
        dr.circle(cx, cy, radius - width, Some(colour), colour);
    }
}
