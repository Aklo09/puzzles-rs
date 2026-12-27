//! Drawing.

use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::game::Rect;

use super::{Col, PREFERRED_TILE_SIZE, State, Ui, domino_index};

/// Which half of a domino a square has.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Half {
    Left,
    Right,
    Top,
    Bottom,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// No domino, but maybe lines to the left, right, above and below.
    Bare([bool; 4]),
    Domino {
        half: Half,
        is_clash: bool,
    },
}

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    kind: Kind,
    is_flash: bool,
    /// Which of the two highlights the number has, if any.
    highlight: Option<usize>,
    /// Where the cursor is, from the square's top left corner in steps of half
    /// a square.
    cursor: Option<(i32, i32)>,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    /// Per square, or `None` if nothing was.
    looks: Vec<Option<Look>>,
}

/// The margin around the grid.
#[doc(alias = "BORDER")]
pub(super) const fn border(tilesize: i32) -> i32 {
    tilesize.saturating_mul(3) / 4
}

impl DrawState {
    pub(super) fn new(squares: usize) -> Self {
        Self {
            tilesize: PREFERRED_TILE_SIZE,
            looks: vec![None; squares],
        }
    }

    pub(super) const fn set_tilesize(&mut self, tilesize: i32) {
        self.tilesize = tilesize;
    }

    /// The width of lines: one pixel as in C, but wider above 48 pixels a tile.
    /// Two squares each draw a line of that width at their common edge.
    const fn line_width(&self) -> i32 {
        (self.tilesize + 47) / 48
    }

    /// The left or top edge in pixels of a column or row.
    const fn coord(&self, x: i32) -> i32 {
        x * self.tilesize + border(self.tilesize)
    }

    /// The square at a point, and twice the point's distance from its middle.
    pub(super) fn locate(&self, state: &State, x: i32, y: i32) -> Option<(usize, (i32, i32))> {
        let ts = self.tilesize;
        let find = |x: i32, squares: usize| {
            let column = (x - border(ts) + ts) / ts - 1;
            let from_middle = 2 * (x - self.coord(column)) - ts;
            let column = usize::try_from(column).ok().filter(|&c| c < squares)?;
            Some((column, from_middle))
        };
        let ((x, dx), (y, dy)) = (find(x, state.w)?, find(y, state.h)?);
        Some((y * state.w + x, (dx, dy)))
    }

    /// Whether a point is on a number, given twice its distance from the
    /// square's middle.
    pub(super) const fn is_on_number(&self, (dx, dy): (i32, i32)) -> bool {
        let reach = self.tilesize * 2 / 5;
        dx.abs() < reach && dy.abs() < reach
    }

    #[doc(alias = "game_get_cursor_location")]
    pub(super) const fn cursor_rect(&self, (x, y): (i32, i32)) -> Rect {
        let ts = self.tilesize;
        Rect {
            x: border(ts) + (2 * x + 1) * ts / 4,
            y: border(ts) + (2 * y + 1) * ts / 4,
            w: ts / 2 + 2,
            h: ts / 2 + 2,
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
    let counts = state.count_dominoes();
    for (square, &number) in state.numbers.iter().enumerate() {
        let kind = match state.partner[square] {
            Some(other) => Kind::Domino {
                half: if other + 1 == square {
                    Half::Right
                } else if other == square + 1 {
                    Half::Left
                } else if other < square {
                    Half::Bottom
                } else {
                    Half::Top
                },
                is_clash: counts[domino_index(number, state.numbers[other])] > 1,
            },
            None => Kind::Bare(state.lines_around(square)),
        };
        let (x, y) = ((square % state.w) as i32, (square / state.w) as i32);
        let cursor = (ui.cursor.0 - (2 * x - 1), ui.cursor.1 - (2 * y - 1));
        let is_near = (0..3).contains(&cursor.0) && (0..3).contains(&cursor.1);
        let look = Look {
            kind,
            is_flash,
            highlight: ui.highlights.iter().position(|&h| h == Some(number)),
            cursor: (ui.cursor_visible && is_near).then_some(cursor),
        };
        if ds.looks[square] != Some(look) {
            draw_square(dr, ds, (x, y), number, look);
            ds.looks[square] = Some(look);
        }
    }
}

#[doc(alias = "draw_tile")]
fn draw_square(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    number: usize,
    look: Look,
) {
    let ts = ds.tilesize;
    let (x, y) = (ds.coord(x), ds.coord(y));
    dr.clip(x, y, ts, ts);
    dr.rect(x, y, ts, ts, Col::Background);

    let (ink, highlights, cursor_ink) = match look.kind {
        Kind::Domino { half, is_clash } => {
            let domino = if is_clash { Col::Clash } else { Col::Domino };
            let (fill, ink) = if look.is_flash {
                (Col::DominoText, domino)
            } else {
                (domino, Col::DominoText)
            };
            draw_half(dr, ts, (x, y), half, fill);
            let highlights = [Col::DominoHighlight1, Col::DominoHighlight2];
            let cursor = if look.is_flash {
                ink
            } else {
                Col::DominoCursor
            };
            (ink, highlights, cursor)
        }
        Kind::Bare(lines) => {
            draw_lines(dr, ds, (x, y), lines);
            (Col::Text, [Col::Highlight1, Col::Highlight2], Col::Cursor)
        }
    };

    if let Some((column, row)) = look.cursor {
        let (x, y) = (x + column * ts / 2, y + row * ts / 2);
        // It is thicker between two squares, where the keys do something.
        let is_between = (column ^ row) & 1 == 1;
        let width = ds.line_width() * if is_between { 2 } else { 1 };
        draw_corners(dr, (x, y), ts / 4, width, cursor_ink);
    }

    dr.text(
        x + ts / 2,
        y + ts / 2,
        FontType::Variable,
        ts / 2,
        Align::CENTRE,
        look.highlight.map_or(ink, |i| highlights[i]),
        &number.to_string(),
    );
    dr.update(x, y, ts, ts);
    dr.unclip();
}

/// Draws the corners of a square of half-size `r` around a point, `width`
/// pixels wide towards the outside.
///
/// The first two pixels are C's two calls of `draw_rect_corners`, and the
/// others end level with the second.
fn draw_corners(dr: &mut Drawing<'_>, (x, y): (i32, i32), r: i32, width: i32, ink: Col) {
    for i in 0..width {
        let far = r + i;
        let near = far.min(r + 1) / 2;
        for (sx, sy) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
            let (cx, cy) = (x + sx * far, y + sy * far);
            dr.line(cx, cy, cx, y + sy * near, ink);
            dr.line(cx, cy, x + sx * near, cy, ink);
        }
    }
}

/// The space between dominoes, on each side.
#[doc(alias = "DOMINO_GUTTER")]
const fn gutter(tilesize: i32) -> i32 {
    (tilesize + 15) / 16
}

/// Draws one half of a domino: two round corners, and two rectangles that reach
/// into the other half.
fn draw_half(dr: &mut Drawing<'_>, ts: i32, (x, y): (i32, i32), half: Half, fill: Col) {
    let radius = ts / 8;
    let (gutter, inset) = (gutter(ts), gutter(ts) + radius);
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
            Half::Left => x2 = x + ts + ts / 16,
            Half::Right => x1 = x - ts / 16,
            Half::Top => y2 = y + ts + ts / 16,
            Half::Bottom => y1 = y - ts / 16,
        }
        dr.rect(x1, y1, x2 - x1 + 1, y2 - y1 + 1, fill);
    }
}

/// Draws the lines to the left, right, above and below a square.
fn draw_lines(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32), lines: [bool; 4]) {
    let [left, right, above, below] = lines;
    let (ts, width) = (ds.tilesize, ds.line_width());
    let gutter = gutter(ts);
    let length = ts - 2 * gutter;
    for (is_there, y) in [(above, y), (below, y + ts - width)] {
        if is_there {
            dr.rect(x + gutter, y, length, width, Col::Line);
        }
    }
    for (is_there, x) in [(left, x), (right, x + ts - width)] {
        if is_there {
            dr.rect(x, y + gutter, width, length, Col::Line);
        }
    }
}
