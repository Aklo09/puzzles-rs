//! Drawing.

use std::f32::consts::PI;

use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::game::Rect;

use super::board::{Board, Dir, Dirs, Square};
use super::{Col, FLASH_TIME, State, Ui, drag_result};

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "they are independent, as in C's flags"
)]
struct Look {
    tracks: Dirs,
    no_tracks: Dirs,
    has_track: bool,
    is_no_track: bool,
    is_clue: bool,
    is_wrong: bool,
    is_flashing: bool,
    cursor: Option<CursorPlace>,
}

/// Where the cursor is in a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CursorPlace {
    Middle,
    Edge(Dir),
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    /// A tile's size, a multiple of 6.
    #[doc(alias = "sz6")]
    tile: i32,
    border: i32,
    w: usize,
    h: usize,
    /// Per square, how it looked without and with the squares of a drag, or
    /// `None` if nothing was drawn.
    #[doc(alias("flags", "flags_drag"))]
    looks: Vec<Option<(Look, Look)>>,
    /// Per number, whether it was shown as wrong, or `None` if it isn't there.
    #[doc(alias = "num_errors")]
    numbers: Vec<Option<bool>>,
}

/// The size of a tile and of the border around everything.
const fn metrics(tilesize: i32) -> (i32, i32) {
    let tile = tilesize / 6 * 6;
    let border = tile / 8;
    // Small sizes give the border what the tiles leave over.
    let rest = tilesize % 6;
    if border <= 5 && rest < border {
        (tile, rest)
    } else {
        (tile, border)
    }
}

/// The size in pixels of `len` squares with what is around them.
pub(super) const fn pixels(len: i32, tilesize: i32) -> i32 {
    let (tile, border) = metrics(tilesize);
    len.saturating_add(2)
        .saturating_mul(tile)
        .saturating_add(2 * border)
}

impl DrawState {
    pub(super) fn new(board: &Board) -> Self {
        Self {
            tile: 0,
            border: 0,
            w: board.w,
            h: board.h,
            looks: vec![None; board.squares.len()],
            numbers: vec![None; board.w + board.h],
        }
    }

    pub(super) const fn set_tilesize(&mut self, tilesize: i32) {
        (self.tile, self.border) = metrics(tilesize);
    }

    /// The width of a grid line, and how much of it is before the edge.
    #[doc(alias("GRID_LINE_ALL", "GRID_LINE_BR"))]
    const fn line_width(&self) -> (i32, i32) {
        let width = if self.tile < 32 { 1 } else { self.tile / 16 };
        (width, width / 2)
    }

    /// The width of the cursor's outline: one pixel as in C, but wider above 48
    /// pixels a tile.
    const fn cursor_width(&self) -> i32 {
        if self.tile <= 48 {
            1
        } else {
            (self.tile + 16) / 32
        }
    }

    /// The left or top edge in pixels of a column or row.
    #[doc(alias = "COORD")]
    const fn coord(&self, x: i32) -> i32 {
        (x + 1) * self.tile + self.border
    }

    #[doc(alias = "CENTERED_COORD")]
    const fn middle(&self, x: i32) -> i32 {
        self.coord(x) + self.tile / 2
    }

    /// The column and row at a point, also outside the grid.
    #[doc(alias = "FROMCOORD")]
    pub(super) const fn square_at(&self, (x, y): (i32, i32)) -> (i32, i32) {
        (self.column_at(x), self.column_at(y))
    }

    const fn column_at(&self, x: i32) -> i32 {
        if x < self.border || self.tile == 0 {
            -1
        } else {
            (x - self.border) / self.tile - 1
        }
    }

    /// The edge of its square that a point is closest to, or `None` for the
    /// middle.
    pub(super) const fn edge_at(&self, (x, y): (i32, i32)) -> Option<Dir> {
        let (square_x, square_y) = self.square_at((x, y));
        let (dx, dy) = (x - self.middle(square_x), y - self.middle(square_y));
        let (across, down) = (dx.abs(), dy.abs());
        if across < self.tile / 4 && down < self.tile / 4 {
            None
        } else if across < down {
            Some(if dy < 0 { Dir::Up } else { Dir::Down })
        } else {
            Some(if dx < 0 { Dir::Left } else { Dir::Right })
        }
    }

    /// The cursor's outline.
    pub(super) const fn cursor_rect(&self, (x, y): (i32, i32), edge: Option<Dir>) -> Rect {
        let off = self.tile / 2 / 4;
        let (x, y) = (self.coord(x), self.coord(y));
        let long = self.tile - 2 * off + 1;
        let short = 2 * off + 1;
        let (x, w) = match edge {
            Some(Dir::Left) => (x - off, short),
            Some(Dir::Right) => (x + self.tile - off, short),
            _ => (x + off, long),
        };
        let (y, h) = match edge {
            Some(Dir::Up) => (y - off, short),
            Some(Dir::Down) => (y + self.tile - off, short),
            _ => (y + off, long),
        };
        Rect { x, y, w, h }
    }
}

impl DrawState {
    /// Where the cursor is for other programs, such as a screen magnifier. On an
    /// edge, C has it half its width further right or down than it is drawn.
    pub(super) const fn cursor_location(&self, at: (i32, i32), edge: Option<Dir>) -> Rect {
        let mut rect = self.cursor_rect(at, edge);
        match edge {
            Some(Dir::Left) => rect.x = self.coord(at.0),
            Some(Dir::Up) => rect.y = self.coord(at.1),
            _ => {}
        }
        rect
    }
}

pub(super) fn redraw(
    dr: &mut Drawing<'_>,
    ds: &mut DrawState,
    state: &State,
    ui: &Ui,
    flash_time: f32,
) {
    let (w, h) = (ds.w as i32, ds.h as i32);
    let clues = &*state.clues;
    if ds.numbers.first() == Some(&None) {
        for (letter, x, y) in [
            ("A", -1, clues.entrance as i32),
            ("B", clues.exit as i32, h),
        ] {
            draw_text(dr, ds, (x, y), Col::Clue, letter);
        }
        let (line, before) = ds.line_width();
        dr.rect(
            ds.coord(0) - before,
            ds.coord(0) - before,
            w * ds.tile + line,
            h * ds.tile + line,
            Col::Grid,
        );
        let size = |len| (len + 2) * ds.tile + 2 * ds.border;
        dr.update(0, 0, size(w), size(h));
    }

    for (i, (&number, &is_wrong)) in clues.numbers.iter().zip(&state.wrong_numbers).enumerate() {
        if ds.numbers[i] != Some(is_wrong) {
            let at = if i < ds.w {
                (i as i32, -1)
            } else {
                (w, (i - ds.w) as i32)
            };
            draw_number(dr, ds, at, number, is_wrong);
            ds.numbers[i] = Some(is_wrong);
        }
    }

    let dragged = ui.dragging.then(|| drag_result(state, ui));
    for square in state.board.by_column() {
        let is_flashing = flash_time > 0.0 && {
            let place = f32::from(state.board.squares[square].progress) / 255.0;
            flash_time > FLASH_TIME / 2.0 * place && flash_time <= FLASH_TIME / 2.0 * (place + 1.0)
        };
        let now = look(&state.board, square, ui, is_flashing);
        let after = dragged
            .as_ref()
            .map_or(now, |board| look(board, square, ui, false));
        if ds.looks[square] != Some((now, after)) {
            draw_square(dr, ds, state.board.position(square), now, after);
            ds.looks[square] = Some((now, after));
        }
    }
}

#[doc(alias = "s2d_flags")]
fn look(board: &Board, square: usize, ui: &Ui, is_flashing: bool) -> Look {
    let (x, y) = board.position(square);
    // The cursor counts in half squares, and is never on a corner.
    let place = |cursor: i32, x: usize| cursor - 2 * x as i32;
    let cursor = match (place(ui.cursor.0, x), place(ui.cursor.1, y)) {
        (1, 1) => Some(CursorPlace::Middle),
        (2, 1) => Some(CursorPlace::Edge(Dir::Right)),
        (1, 0) => Some(CursorPlace::Edge(Dir::Up)),
        (0, 1) => Some(CursorPlace::Edge(Dir::Left)),
        (1, 2) => Some(CursorPlace::Edge(Dir::Down)),
        _ => None,
    };
    let Square {
        tracks,
        no_tracks,
        is_no_track,
        is_clue,
        is_wrong,
        ..
    } = board.squares[square];
    Look {
        tracks,
        no_tracks,
        has_track: board.squares[square].shows_track(),
        is_no_track,
        is_clue,
        is_wrong,
        is_flashing,
        cursor: cursor.filter(|_| ui.cursor_visible),
    }
}

/// Draws a square. `after` has the squares that a drag changes, which get
/// colours of their own.
fn draw_square(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (usize, usize),
    look: Look,
    after: Look,
) {
    let ts = ds.tile;
    let square = (x as i32, y as i32);
    let (left, top) = (ds.coord(square.0), ds.coord(square.1));
    dr.clip(left, top, ts, ts);

    let fill = match (look.has_track, after.has_track) {
        (false, true) => Col::DragOn,
        (true, false) => Col::DragOff,
        (true, true) => Col::TrackBackground,
        (false, false) => Col::Background,
    };
    let (line, before) = ds.line_width();
    let after_edge = line - before;
    dr.rect(left, top, ts, ts, Col::Grid);
    dr.rect(
        left + after_edge,
        top + after_edge,
        ts - line,
        ts - line,
        fill,
    );

    let colour = if look.is_wrong {
        Col::Error
    } else if look.is_flashing {
        Col::Flash
    } else if look.is_clue {
        Col::TrackClue
    } else {
        Col::Track
    };
    draw_track(dr, ts, (left as f32, top as f32), look.tracks, colour);

    let middle = (left + ts / 2, top + ts / 2);
    let line = ts / 16;
    let mark = match (look.is_no_track, after.is_no_track) {
        (false, true) => Some(Col::DragOnMark),
        (true, false) => Some(Col::DragOffMark),
        (true, true) => Some(Col::Mark),
        (false, false) => None,
    };
    if let Some(colour) = mark {
        draw_cross(dr, middle, ts / 2 / 2, line, colour);
    }
    for dir in look.no_tracks.iter() {
        let (dx, dy) = dir.delta();
        let edge = (middle.0 + dx * (ts / 2), middle.1 + dy * (ts / 2));
        draw_cross(dr, edge, ts / 2 / 4, line, Col::Mark);
    }

    // C draws the cursor below the track, which covers most of it.
    if let Some(place) = look.cursor {
        let edge = match place {
            CursorPlace::Middle => None,
            CursorPlace::Edge(dir) => Some(dir),
        };
        let Rect { x, y, w, h } = ds.cursor_rect(square, edge);
        for i in 0..ds.cursor_width() {
            dr.rect_outline(x + i, y + i, w - 2 * i, h - 2 * i, Col::Cursor);
        }
    }

    dr.unclip();
    dr.update(left, top, ts, ts);
}

fn draw_cross(dr: &mut Drawing<'_>, middle: (i32, i32), size: i32, line: i32, colour: Col) {
    let (x, y) = (middle.0 as f32, middle.1 as f32);
    let (size, line) = (size as f32, line as f32);
    dr.thick_line(line, x - size, y - size, x + size, y + size, colour);
    dr.thick_line(line, x - size, y + size, x + size, y - size, colour);
}

/// Draws the track in a square of size `ts`.
#[doc(alias = "draw_tracks_specific")]
fn draw_track(dr: &mut Drawing<'_>, ts: i32, (x, y): (f32, f32), dirs: Dirs, colour: Col) {
    let size = ts as f32;
    let (third, sixth) = (size / 3.0, size / 6.0);
    let (rail, sleeper) = (size / 8.0, size / 12.0);
    if dirs == Dirs::HORIZONTAL {
        for i in [1.0, 3.0, 5.0, 7.0] {
            let x = x + size / 8.0 * i;
            let y = y + sixth;
            dr.thick_line(sleeper, x, y, x, y + 2.0 * third, Col::Sleeper);
        }
        for y in [y + third, y + 2.0 * third] {
            dr.thick_line(rail, x, y, x + size, y, colour);
        }
    } else if dirs == Dirs::VERTICAL {
        for i in [1.0, 3.0, 5.0, 7.0] {
            let y = y + size / 8.0 * i;
            let x = x + sixth;
            dr.thick_line(sleeper, x, y, x + 2.0 * third, y, Col::Sleeper);
        }
        for x in [x + third, x + 2.0 * third] {
            dr.thick_line(rail, x, y, x, y + size, colour);
        }
    } else if dirs.len() == 2 {
        let corner = (
            if dirs.contains(Dir::Left) {
                x
            } else {
                x + size
            },
            if dirs.contains(Dir::Up) { y } else { y + size },
        );
        draw_curved_sleepers(dr, corner, (sixth, 5.0 * sixth), sleeper);
        draw_curved_rail(dr, corner, 2.0 * third, rail, colour);
        draw_curved_rail(dr, corner, third, rail, colour);
    } else {
        // Only the ends of the rails.
        for dir in dirs.iter() {
            for i in [1.0, 2.0] {
                let ((x1, y1), (x2, y2)) = match dir {
                    Dir::Left => ((0.0, i * third), (rail, i * third)),
                    Dir::Right => ((size, i * third), (size - rail, i * third)),
                    Dir::Up => ((i * third, 0.0), (i * third, rail)),
                    Dir::Down => ((i * third, size), (i * third, size - rail)),
                };
                dr.thick_line(rail, x + x1, y + y1, x + x2, y + y2, colour);
            }
        }
    }
}

/// Draws sleepers all around a corner of the square; the others are clipped.
#[doc(alias = "draw_circle_sleepers")]
fn draw_curved_sleepers(
    dr: &mut Drawing<'_>,
    (x, y): (f32, f32),
    (inner, outer): (f32, f32),
    thickness: f32,
) {
    for i in 0..12_u8 {
        let angle = PI / 12.0 + f32::from(i) * (PI / 6.0);
        let (sin, cos) = (angle.sin(), angle.cos());
        let (x1, y1) = (x + inner * cos, y + inner * sin);
        let (x2, y2) = (x + outer * cos, y + outer * sin);
        dr.thick_line(thickness, x1, y1, x2, y2, Col::Sleeper);
    }
}

/// Draws a circle of short lines around a corner of the square.
#[doc(alias = "draw_thick_circle_outline")]
fn draw_curved_rail(
    dr: &mut Drawing<'_>,
    (x, y): (f32, f32),
    radius: f32,
    thickness: f32,
    colour: Col,
) {
    let quarter = 0.5 * PI * radius;
    let count = (quarter / 4.0) as i32 * 4;
    let step = 2.0 * PI / count as f32;
    let point = |i: i32| {
        let angle = step * i as f32;
        (x + radius * angle.cos(), y + radius * angle.sin())
    };
    for i in 0..count {
        let ((x1, y1), (x2, y2)) = (point(i), point(i + 1));
        dr.thick_line(thickness, x1, y1, x2, y2, colour);
    }
}

#[doc(alias = "draw_clue")]
fn draw_number(dr: &mut Drawing<'_>, ds: &DrawState, at: (i32, i32), number: i32, is_wrong: bool) {
    let (line, before) = ds.line_width();
    let (x, y) = (
        ds.coord(at.0) + line - before,
        ds.coord(at.1) + line - before,
    );
    let size = ds.tile - line;
    let (colour, background) = if is_wrong {
        (Col::Error, Col::ErrorBackground)
    } else {
        (Col::Clue, Col::Background)
    };
    dr.rect(x, y, size, size, background);
    draw_text(dr, ds, at, colour, &number.to_string());
    dr.update(x, y, size, size);
}

fn draw_text(dr: &mut Drawing<'_>, ds: &DrawState, at: (i32, i32), colour: Col, text: &str) {
    let (x, y) = (ds.middle(at.0), ds.middle(at.1));
    let size = ds.tile / 2;
    dr.text(x, y, FontType::Variable, size, Align::CENTRE, colour, text);
}
