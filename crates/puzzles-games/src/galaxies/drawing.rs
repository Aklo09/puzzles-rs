//! Drawing.

use puzzles_core::drawing::{Blitter, Drawing};
use puzzles_core::game::Rect;

use super::board::{Dot, Kind, Point, Size, finished_regions};
use super::{Col, FLASH_TIME, PREFERRED_TILE_SIZE, State, Ui};

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    /// Whether there are lines to the left, to the right, above and below.
    edges: [bool; 4],
    /// Whether lines of other squares end at the top left, top right, bottom left
    /// and bottom right corner.
    corners: [bool; 4],
    /// The dot of the finished region that it is in.
    region: Option<Dot>,
    /// The direction from its middle to its dot, in half squares.
    #[doc(alias("ddx", "ddy"))]
    arrow: Option<(i32, i32)>,
    has_cursor: bool,
    /// Row by row, from its top left corner to its bottom right one.
    dots: [Option<Dot>; 9],
}

/// What was last drawn.
#[derive(Debug)]
pub struct DrawState {
    tilesize: i32,
    size: Size,
    #[doc(alias = "started")]
    has_frame: bool,
    /// Per square, or `None` if nothing was.
    #[doc(alias = "grid")]
    looks: Vec<Option<Look>>,
    /// What the dragged arrow and the one opposite cover.
    #[doc(alias("bl", "blmirror"))]
    under_arrows: Option<[Blitter; 2]>,
    /// The top left corners of their pictures, if there are any.
    #[doc(alias("dragx", "dragy", "oppx", "oppy"))]
    arrows: Option<[(i32, i32); 2]>,
    /// What the cursor covers.
    #[doc(alias = "cur_bl")]
    under_cursor: Option<Blitter>,
    /// The top left corner of its picture, if there is one.
    #[doc(alias("cx", "cy"))]
    cursor: Option<(i32, i32)>,
}

impl DrawState {
    pub(super) fn new(size: Size) -> Self {
        Self {
            tilesize: PREFERRED_TILE_SIZE,
            size,
            has_frame: false,
            looks: vec![None; size.area()],
            under_arrows: None,
            arrows: None,
            under_cursor: None,
            cursor: None,
        }
    }

    pub(super) fn set_tilesize(&mut self, tilesize: i32) {
        self.tilesize = tilesize;
        let blitter = || Blitter::new(tilesize, tilesize);
        self.under_arrows = Some([blitter(), blitter()]);
        self.under_cursor = Some(blitter());
    }

    /// The margin around the grid.
    #[doc(alias = "BORDER")]
    pub(super) const fn margin(&self) -> i32 {
        self.tilesize
    }

    /// The pixel at a column or row of points, which can be outside the grid.
    #[doc(alias = "SCOORD")]
    pub(super) const fn coord(&self, x: i32) -> i32 {
        x * self.tilesize / 2 + self.margin()
    }

    pub(super) const fn pixel(&self, at: Point) -> (i32, i32) {
        (self.coord(at.x), self.coord(at.y))
    }

    /// The radius of the dots, and half the size of the cursor.
    #[doc(alias("DOT_SIZE", "CURSOR_SIZE"))]
    const fn radius(&self) -> i32 {
        self.tilesize / 4
    }

    /// The width of the player's lines in the square that has all of it on its
    /// side. The other square draws one pixel less. Arrows and the cursor's outline
    /// are as wide, where C's are one pixel.
    #[doc(alias = "EDGE_THICKNESS")]
    const fn line_width(&self) -> i32 {
        if self.tilesize < 32 {
            2
        } else {
            self.tilesize / 16
        }
    }

    /// The width of the grid's lines and of the dots' outlines: one pixel as in C,
    /// but wider above 48 pixels a tile.
    const fn thin(&self) -> i32 {
        (self.tilesize + 47) / 48
    }

    /// The middle of the square at a pixel. It can be outside the grid.
    pub(super) const fn square_at(&self, x: i32, y: i32) -> Point {
        // As in C, this rounds towards zero.
        Point::new(x / self.tilesize * 2 - 1, y / self.tilesize * 2 - 1)
    }

    /// The middle of the edge nearest to a pixel. It can be outside the grid.
    #[doc(alias = "coord_round_to_edge")]
    pub(super) fn edge_at(&self, x: i32, y: i32) -> Point {
        let from_pixel = |x: i32| (x as f32 - self.margin() as f32) / self.tilesize as f32;
        let (x, y) = (from_pixel(x), from_pixel(y));
        let double = |x: f32| (x as i32).saturating_mul(2);
        // The one of the square's edges that the pixel is nearest to.
        let dx = (x - (x.floor() + 0.5)).abs();
        let dy = (y - (y.floor() + 0.5)).abs();
        if dx > dy {
            Point::new(
                double((x + 0.5).floor()),
                double(y.floor()).saturating_add(1),
            )
        } else {
            Point::new(
                double(x.floor()).saturating_add(1),
                double((y + 0.5).floor()),
            )
        }
    }

    /// The point nearest to a pixel.
    pub(super) fn point_at(&self, x: i32, y: i32) -> Point {
        let from_pixel = |x: i32| {
            let squares = (x as f32 - self.margin() as f32) / self.tilesize as f32;
            (2.0 * squares + 0.5) as i32
        };
        Point::new(from_pixel(x), from_pixel(y))
    }

    /// The area that the cursor takes up.
    #[doc(alias = "game_get_cursor_location")]
    pub(super) fn cursor_rect(&self, state: &State, at: Point) -> Rect {
        let radius = self.radius();
        let (rx, ry) = match at.kind() {
            _ if state.puzzle.dot(at).is_some() => (radius, radius),
            Kind::Square => (radius, radius),
            // Narrow across the edge.
            Kind::VerticalEdge => (radius / 3, radius),
            Kind::HorizontalEdge => (radius, radius / 3),
            Kind::Corner => (radius / 3, radius / 3),
        };
        let (x, y) = self.pixel(at);
        Rect {
            x: x - rx,
            y: y - ry,
            w: 2 * rx + 1,
            h: 2 * ry + 1,
        }
    }
}

#[doc(alias = "game_redraw")]
pub(super) fn redraw(
    dr: &mut Drawing<'_>,
    ds: &mut DrawState,
    state: &State,
    ui: &Ui,
    flash_time: f32,
) {
    let size = ds.size;
    let ts = ds.tilesize;
    let is_flash = flash_time > 0.0 && (flash_time / FLASH_TIME) as i32 % 2 == 0;

    if let (Some([dragged, opposite]), Some([under_dragged, under_opposite])) =
        (ds.arrows.take(), &ds.under_arrows)
    {
        for (blitter, (x, y)) in [(under_opposite, opposite), (under_dragged, dragged)] {
            dr.blitter_load(blitter, x, y);
            dr.update(x, y, ts, ts);
        }
    }
    let cursor_width = 2 * ds.radius() + 1;
    if let (Some((x, y)), Some(blitter)) = (ds.cursor.take(), &ds.under_cursor) {
        dr.blitter_load(blitter, x, y);
        dr.update(x, y, cursor_width, cursor_width);
    }

    if !ds.has_frame {
        let (margin, width) = (ds.margin(), ds.line_width());
        let at = margin - width + 1;
        let frame = |squares: i32| squares * ts + 2 * width - 1;
        dr.rect(at, at, frame(size.w), frame(size.h), Col::Line);
        dr.update(0, 0, 2 * margin + size.w * ts, 2 * margin + size.h * ts);
        ds.has_frame = true;
    }

    let regions = finished_regions(&state.puzzle, &state.lines);
    for square in size.squares() {
        let index = size.square_index(square);
        let region = regions[index];
        let look = look(state, ui, square, region, is_flash);
        if ds.looks[index] != Some(look) {
            draw_square(dr, ds, square, look);
            ds.looks[index] = Some(look);
        }
    }

    if ui.cursor_visible
        && let Some(blitter) = &ds.under_cursor
    {
        let (x, y) = ds.pixel(ui.cursor);
        let radius = ds.radius();
        let corner = (x - radius, y - radius);
        dr.blitter_save(blitter, corner.0, corner.1);
        ds.cursor = Some(corner);
        if let Some(dot) = state.puzzle.dot(ui.cursor) {
            let colour = match dot {
                Dot::White => Col::WhiteDotCursor,
                Dot::Black => Col::BlackDotCursor,
            };
            draw_dot(dr, ds, (x, y), colour);
        } else if !ui.cursor.is_square() {
            let mut squares = ui.cursor.around().filter(|at| at.is_square());
            let is_black = !is_flash
                && squares.any(|square| regions[size.square_index(square)] == Some(Dot::Black));
            let colour = if is_black {
                Col::BlackRegionCursor
            } else {
                Col::Cursor
            };
            let Rect { x, y, w, h } = ds.cursor_rect(state, ui.cursor);
            dr.rect(x, y, w, h, colour);
        }
        dr.update(corner.0, corner.1, cursor_width, cursor_width);
    }

    if let (Some(drag), Some(under_arrows)) = (&ui.drag, &ds.under_arrows) {
        let dot = ds.pixel(drag.dot);
        let dragged = drag.pointer;
        let opposite = (2 * dot.0 - dragged.0, 2 * dot.1 - dragged.1);
        let corner = |(x, y): (i32, i32)| (x - ts / 2, y - ts / 2);
        for (at, blitter) in [dragged, opposite].into_iter().zip(under_arrows) {
            let (x, y) = corner(at);
            dr.blitter_save(blitter, x, y);
            dr.clip(x, y, ts, ts);
            draw_arrow(dr, ds, at, (dot.0 - at.0, dot.1 - at.1), Col::Arrow);
            dr.unclip();
            dr.update(x, y, ts, ts);
        }
        ds.arrows = Some([corner(dragged), corner(opposite)]);
    }
}

fn look(state: &State, ui: &Ui, square: Point, region: Option<Dot>, is_flash: bool) -> Look {
    let puzzle = &*state.puzzle;
    let size = puzzle.size;
    // The lines of the border count only for the squares that they belong to.
    let has_line = |dx: i32, dy: i32| {
        let edge = square.plus(dx, dy);
        size.contains(edge) && state.lines[size.index(edge)]
    };
    let corner = |dx: i32, dy: i32| has_line(2 * dx, dy) || has_line(dx, 2 * dy);
    // Neither the dragged arrow nor its opposite is drawn where it was.
    let is_dragged = |home: Point| {
        ui.drag.as_ref().is_some_and(|drag| {
            drag.from == square || Some(drag.from) == size.opposite(square, home)
        })
    };
    let home = state.homes[size.index(square)];
    let arrow = home
        .filter(|&home| region.is_none() && home != square && !is_dragged(home))
        .map(|home| (home.x - square.x, home.y - square.y));
    let mut dots = [None; 9];
    for (i, dot) in (0..).zip(&mut dots) {
        *dot = puzzle.dot(square.plus(i % 3 - 1, i / 3 - 1));
    }
    Look {
        edges: [(-1, 0), (1, 0), (0, -1), (0, 1)].map(|(dx, dy)| has_line(dx, dy)),
        corners: [(-1, -1), (1, -1), (-1, 1), (1, 1)].map(|(dx, dy)| corner(dx, dy)),
        region: region.filter(|_| !is_flash),
        arrow,
        has_cursor: ui.cursor_visible && ui.cursor == square && puzzle.dot(square).is_none(),
        dots,
    }
}

fn draw_square(dr: &mut Drawing<'_>, ds: &DrawState, square: Point, look: Look) {
    let ts = ds.tilesize;
    let (x, y) = ds.pixel(square.plus(-1, -1));

    dr.clip(x, y, ts, ts);
    let (fill, grid, cursor) = match look.region {
        None => (Col::Background, Col::Grid, Col::Cursor),
        Some(Dot::White) => (Col::WhiteRegion, Col::Grid, Col::Cursor),
        Some(Dot::Black) => (
            Col::BlackRegion,
            Col::BlackRegionGrid,
            Col::BlackRegionCursor,
        ),
    };
    let thin = ds.thin();
    dr.rect(x, y, ts, ts, fill);
    dr.rect(x, y, thin, ts, grid);
    dr.rect(x, y, ts, thin, grid);

    let centre = (x + ts / 2, y + ts / 2);
    if let Some(direction) = look.arrow {
        let colour = if look.has_cursor { cursor } else { Col::Arrow };
        draw_arrow(dr, ds, centre, direction, colour);
    } else if look.has_cursor {
        let radius = ds.radius();
        // On tiny tiles there is no room for more.
        let line = ds.line_width().min(radius.max(1));
        let width = 2 * radius + 1;
        let (left, top) = (centre.0 - radius, centre.1 - radius);
        let (right, bottom) = (left + width - line, top + width - line);
        dr.rect(left, top, width, line, cursor);
        dr.rect(left, bottom, width, line, cursor);
        dr.rect(left, top, line, width, cursor);
        dr.rect(right, top, line, width, cursor);
    }

    // At the left and the top, a line starts in this square; at the right and the
    // bottom, its first pixel is in the next one.
    let width = ds.line_width();
    let (right, bottom) = (x + ts - width + 1, y + ts - width + 1);
    let edges = [
        (x, y, width, ts),
        (right, y, width - 1, ts),
        (x, y, ts, width),
        (x, bottom, ts, width - 1),
    ];
    let corners = [
        (x, y, width, width),
        (right, y, width - 1, width),
        (x, bottom, width, width - 1),
        (right, bottom, width - 1, width - 1),
    ];
    for ((x, y, w, h), is_drawn) in
        (edges.into_iter().zip(look.edges)).chain(corners.into_iter().zip(look.corners))
    {
        if is_drawn {
            dr.rect(x, y, w, h, Col::Line);
        }
    }

    for (i, dot) in (0..).zip(look.dots) {
        let colour = match dot {
            None => continue,
            Some(Dot::White) => Col::WhiteDot,
            Some(Dot::Black) => Col::BlackDot,
        };
        let at = (x + i % 3 * ts / 2, y + i / 3 * ts / 2);
        draw_dot(dr, ds, at, colour);
    }

    dr.unclip();
    dr.update(x, y, ts, ts);
}

fn draw_dot(dr: &mut Drawing<'_>, ds: &DrawState, (cx, cy): (i32, i32), colour: Col) {
    let (radius, thin) = (ds.radius(), ds.thin());
    if thin == 1 {
        dr.circle(cx, cy, radius, Some(colour), Col::DotOutline);
    } else {
        dr.circle(cx, cy, radius, Some(Col::DotOutline), Col::DotOutline);
        dr.circle(cx, cy, radius - thin, Some(colour), colour);
    }
}

/// Draws an arrow around the pixel `(cx, cy)`. Draws nothing if it would point
/// nowhere.
fn draw_arrow(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (cx, cy): (i32, i32),
    (dx, dy): (i32, i32),
    colour: Col,
) {
    if (dx, dy) == (0, 0) {
        return;
    }
    let (long_dx, long_dy) = (i64::from(dx), i64::from(dy));
    let length = ((long_dx * long_dx + long_dy * long_dy) as f64).sqrt() as f32;
    // One pixel along the arrow, and one across it.
    let (ax, ay) = (dx as f32 / length, dy as f32 / length);
    let (bx, by) = (-ay, ax);
    let scale = ds.tilesize as f32;
    let shaft = |a: f32| (a * scale / 3.0) as i32;
    let barb = |a: f32| (a * scale / 8.0) as i32;

    let tip = (cx + shaft(ax), cy + shaft(ay));
    let ends = [
        (cx - shaft(ax), cy - shaft(ay)),
        (tip.0 + barb(bx - ax), tip.1 + barb(by - ay)),
        (tip.0 + barb(-bx - ax), tip.1 + barb(-by - ay)),
    ];
    let middle = |x: i32| x as f32 + 0.5;
    for (x, y) in ends {
        let width = ds.line_width() as f32;
        dr.thick_line(
            width,
            middle(tip.0),
            middle(tip.1),
            middle(x),
            middle(y),
            colour,
        );
    }
}
