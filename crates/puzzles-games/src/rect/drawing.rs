//! Drawing.

use puzzles_core::drawing::{Align, Drawing, FontType, HAlign, VAlign};
use puzzles_core::game::Rect;

use super::board::{Edge, Edges, Size};
use super::{Col, PREFERRED_TILE_SIZE, State, Ui};

/// Clicks this near to a corner of a square, in squares, are on the corner.
const CORNER_TOLERANCE: f32 = 0.15;
/// Clicks this near to the middle of a square, in squares, are in the middle.
const CENTRE_TOLERANCE: f32 = 0.15;

/// How an edge looks. Where lines meet, the last of these covers the others.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Line {
    None,
    Drawn,
    /// The outline of a rectangle being drawn.
    Drag,
    /// The outline of a rectangle being cleared.
    Clear,
}

impl Line {
    #[doc(alias = "COLOUR")]
    const fn colour(self) -> Option<Col> {
        match self {
            Self::None => None,
            Self::Drawn => Some(Col::Line),
            Self::Drag => Some(Col::Drag),
            Self::Clear => Some(Col::Erase),
        }
    }
}

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    /// Above, below, before and after. On the border of the grid, this is the
    /// frame.
    edges: [Line; 4],
    /// At the top left, top right, bottom left and bottom right. On the border
    /// there are none, as the frame covers them.
    corners: [Line; 4],
    is_correct: bool,
    has_cursor: bool,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    size: Size,
    #[doc(alias = "started")]
    has_frame: bool,
    /// Per square, or `None` if nothing was.
    #[doc(alias = "visible")]
    looks: Vec<Option<Look>>,
}

/// The margin around the grid.
#[doc(alias = "BORDER")]
pub(super) const fn margin(tilesize: i32) -> i32 {
    tilesize.saturating_mul(3) / 4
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

    /// How far a line and the frame reach to each side of the pixel they are
    /// centred on: one pixel, as in C, but more from 32 pixels a tile on. So
    /// lines are always about an eighth of the tile wide.
    const fn line_reach(&self) -> i32 {
        if self.tilesize < 32 {
            1
        } else {
            self.tilesize / 16
        }
    }

    /// The width of the grid's lines: one pixel as in C, but wider above 48
    /// pixels a tile.
    const fn grid_width(&self) -> i32 {
        (self.tilesize + 47) / 48
    }

    /// The left or top edge in pixels of a column or row.
    #[doc(alias = "COORD")]
    const fn coord(&self, x: i32) -> i32 {
        x * self.tilesize + margin(self.tilesize)
    }

    pub(super) const fn square_rect(&self, (x, y): (i32, i32)) -> Rect {
        Rect {
            x: self.coord(x),
            y: self.coord(y),
            w: self.tilesize,
            h: self.tilesize,
        }
    }

    /// The corner, edge or middle of a square nearest to a pixel, also outside
    /// the grid. The result is in halves of a square.
    #[doc(alias("coord_round", "FROMCOORD"))]
    pub(super) fn point_at(&self, x: i32, y: i32) -> (i32, i32) {
        let from_pixel = |x: i32| (x as f32 - margin(self.tilesize) as f32) / self.tilesize as f32;
        let (x, y) = (from_pixel(x), from_pixel(y));
        // The nearest middle of a square, and the nearest corner.
        let (middle_x, middle_y) = (x.floor() + 0.5, y.floor() + 0.5);
        let (corner_x, corner_y) = ((x + 0.5).floor(), (y + 0.5).floor());
        let double = |x: f32| (x as i32).saturating_mul(2);

        if (x - corner_x).abs().max((y - corner_y).abs()) < CORNER_TOLERANCE {
            return (double(corner_x), double(corner_y));
        }
        let (dx, dy) = ((x - middle_x).abs(), (y - middle_y).abs());
        if dx.max(dy) < CENTRE_TOLERANCE {
            // As in C, this rounds towards zero, so the middle of a square just
            // outside the grid counts as that of the square inside.
            (
                double(middle_x).saturating_add(1),
                double(middle_y).saturating_add(1),
            )
        } else if dx > dy {
            (double(corner_x), double(middle_y.floor()).saturating_add(1))
        } else {
            (double(middle_x.floor()).saturating_add(1), double(corner_y))
        }
    }
}

#[doc(alias = "game_redraw")]
pub(super) fn redraw(
    dr: &mut Drawing<'_>,
    ds: &mut DrawState,
    state: &State,
    ui: &Ui,
    is_flash: bool,
) {
    let size = ds.size;
    let mut lines = (state.edges).map(|line| if line { Line::Drawn } else { Line::None });
    let drag = ui.drag.filter(|drag| drag.has_moved);
    if let Some(drag) = drag
        && let Some(block) = drag.block
    {
        let line = if drag.is_clearing {
            Line::Clear
        } else {
            Line::Drag
        };
        for (edge, is_outline) in size.edges_of(block) {
            if is_outline {
                lines[edge] = line;
            }
        }
    }

    if !ds.has_frame {
        let (x, y) = (ds.coord(0), ds.coord(0));
        let (w, h) = (size.w as i32 * ds.tilesize, size.h as i32 * ds.tilesize);
        let reach = ds.line_reach();
        let (frame_w, frame_h) = (w + 2 * reach + 1, h + 2 * reach + 1);
        dr.rect(x - reach, y - reach, frame_w, frame_h, Col::Line);
        dr.update(0, 0, w + 2 * x + 1, h + 2 * y + 1);
        ds.has_frame = true;
    }

    for x in 0..size.w {
        for y in 0..size.h {
            let at = (x as i32, y as i32);
            let look = Look {
                edges: [
                    Edge::Above(x, y),
                    Edge::Above(x, y + 1),
                    Edge::Before(x, y),
                    Edge::Before(x + 1, y),
                ]
                .map(|edge| lines.get(edge).unwrap_or(Line::Drawn)),
                corners: [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)]
                    .map(|corner| corner_line(&lines, corner)),
                is_correct: state.correct[size.square(x, y)] && !is_flash,
                has_cursor: ui.cursor_visible && ui.cursor == at,
            };
            let square = size.square(x, y);
            if ds.looks[square] != Some(look) {
                draw_square(dr, ds, at, state.numbers[square], look);
                ds.looks[square] = Some(look);
            }
        }
    }

    let mut status = String::new();
    if let Some(block) = drag.and_then(|drag| drag.block) {
        status = format!("{}x{} ", block.w, block.h);
    }
    if state.used_solve {
        status += "Auto-solved.";
    } else if state.completed {
        status += "COMPLETED!";
    }
    dr.status_bar(&status);
}

/// The line that shows where the lines at the top left corner of a square meet.
fn corner_line(lines: &Edges<Line>, (x, y): (usize, usize)) -> Line {
    let size = lines.size();
    if x >= size.w || y >= size.h {
        return Line::None;
    }
    [
        Some(Edge::Above(x, y)),
        Some(Edge::Before(x, y)),
        x.checked_sub(1).map(|x| Edge::Above(x, y)),
        y.checked_sub(1).map(|y| Edge::Before(x, y)),
    ]
    .into_iter()
    .flatten()
    .filter_map(|edge| lines.get(edge))
    .max()
    .unwrap_or(Line::None)
}

#[doc(alias = "draw_tile")]
fn draw_square(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32), number: i32, look: Look) {
    let ts = ds.tilesize;
    let (x, y) = (ds.coord(x), ds.coord(y));

    dr.rect(x, y, ts + 1, ts + 1, Col::Grid);
    let fill = match (look.has_cursor, look.is_correct) {
        (false, false) => Col::Background,
        (false, true) => Col::Correct,
        (true, false) => Col::Cursor,
        (true, true) => Col::CorrectCursor,
    };
    // The rest of the grid's line is on the other side.
    let grid = ds.grid_width() - ds.grid_width() / 2;
    let inside = ts - ds.grid_width();
    dr.rect(x + grid, y + grid, inside, inside, fill);

    if number != 0 {
        let align = Align {
            h: HAlign::Centre,
            v: VAlign::Centre,
        };
        let (cx, cy) = (x + ts / 2, y + ts / 2);
        let text = number.to_string();
        dr.text(cx, cy, FontType::Variable, ts / 2, align, Col::Clue, &text);
    }

    // The square's half of each line, and the first pixel of the other half.
    let width = ds.line_reach() + 1;
    let (left, top) = (x, y);
    let (right, bottom) = (x + ts + 1 - width, y + ts + 1 - width);
    let edges = [
        (left, top, ts + 1, width),
        (left, bottom, ts + 1, width),
        (left, top, width, ts + 1),
        (right, top, width, ts + 1),
    ];
    let corners = [(left, top), (right, top), (left, bottom), (right, bottom)];
    let corners = corners.map(|(x, y)| (x, y, width, width));
    for ((x, y, w, h), line) in
        (edges.into_iter().zip(look.edges)).chain(corners.into_iter().zip(look.corners))
    {
        if let Some(colour) = line.colour() {
            dr.rect(x, y, w, h, colour);
        }
    }

    dr.update(x, y, ts + 1, ts + 1);
}
