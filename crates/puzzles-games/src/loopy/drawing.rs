//! Drawing the grid.

use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::game::Rect;
use puzzles_core::grid::{DotId, Edge, EdgeId, FaceId, Grid};

use super::board::{Line, Puzzle};
use super::{Col, State, Ui};

/// Where the parts of a grid are, in pixels.
#[derive(Clone, Copy, Debug)]
pub(super) struct Layout {
    pub(super) tile: i32,
}

impl Layout {
    /// The space around the grid.
    #[doc(alias = "BORDER")]
    pub(super) const fn border(self) -> i32 {
        self.tile / 2
    }

    /// The size of the picture for a length in the grid's units.
    pub(super) fn length(self, length: i32, grid_tile: i32) -> i32 {
        let pixels = i64::from(length) * i64::from(self.tile) / i64::from(grid_tile);
        let all = pixels + 2 * i64::from(self.border()) + 1;
        i32::try_from(all).unwrap_or(i32::MAX)
    }

    /// Where a place in the grid's units is on the screen.
    #[doc(alias = "grid_to_screen")]
    fn point(self, grid: &Grid, x: i32, y: i32) -> (i32, i32) {
        let bounds = grid.bounds();
        let pixels = |n: i32, start: i32| {
            let from_start = i64::from(n) - i64::from(start);
            let pixels = from_start * i64::from(self.tile) / i64::from(grid.tile_size());
            pixels as i32 + self.border()
        };
        (pixels(x, bounds.left), pixels(y, bounds.top))
    }

    fn dot(self, grid: &Grid, dot: DotId) -> (i32, i32) {
        self.point(grid, grid[dot].x, grid[dot].y)
    }

    fn ends(self, grid: &Grid, edge: &Edge) -> [(i32, i32); 2] {
        edge.dots.map(|dot| self.dot(grid, dot))
    }

    /// Where a pixel is in the grid's units.
    pub(super) fn grid_point(self, grid: &Grid, x: i32, y: i32) -> (i32, i32) {
        let bounds = grid.bounds();
        let units = |n: i32, start: i32| {
            let pixels = i64::from(n) - i64::from(self.border());
            let units = pixels * i64::from(grid.tile_size()) / i64::from(self.tile);
            let place = units + i64::from(start);
            place.clamp(i64::from(i32::MIN), i64::from(i32::MAX)) as i32
        };
        (units(x, bounds.left), units(y, bounds.top))
    }

    /// The part of the screen that may have a clue in it.
    #[doc(alias = "face_text_bbox")]
    const fn clue_rect(self, (x, y): (i32, i32)) -> Rect {
        Rect {
            x: x - self.tile * 5 / 4 - 1,
            y: y - self.tile / 4 - 3,
            w: self.tile * 5 / 2 + 2,
            h: self.tile / 2 + 5,
        }
    }

    /// The part of the screen with a line between two places, and the dots there.
    #[doc(alias = "edge_bbox")]
    fn line_rect(self, [(x1, y1), (x2, y2)]: [(i32, i32); 2]) -> Rect {
        let margin = (self.tile + 15) / 16;
        Rect {
            x: x1.min(x2) - margin,
            y: y1.min(y2) - margin,
            w: (x1 - x2).abs() + 2 * margin + 1,
            h: (y1 - y2).abs() + 2 * margin + 1,
        }
    }

    #[doc(alias = "dot_bbox")]
    const fn dot_rect(self, (x, y): (i32, i32)) -> Rect {
        let margin = (self.tile * 5 + 63) / 64;
        Rect {
            x: x - margin,
            y: y - margin,
            w: 2 * margin + 1,
            h: 2 * margin + 1,
        }
    }
}

/// How well the lines around a face fit its clue.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Fit {
    #[default]
    Open,
    /// All edges are decided, and right.
    #[doc(alias = "clue_satisfied")]
    Done,
    /// There are too many lines, or too few are left.
    #[doc(alias = "clue_error")]
    Wrong,
}

/// How an edge looks.
#[doc(alias = "line_drawstate")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Line(Line),
    Wrong,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    #[doc(alias = "started")]
    has_frame: bool,
    #[doc(alias = "flashing")]
    is_flash: bool,
    #[doc(alias = "lines")]
    looks: Vec<Look>,
    fits: Vec<Fit>,
    /// Where the clue of each face goes. It takes a while to find, so only for faces with a
    /// clue, when they are first drawn.
    #[doc(alias("textx", "texty"))]
    clue_places: Vec<Option<(i32, i32)>>,
}

impl DrawState {
    pub(super) fn new(puzzle: &Puzzle) -> Self {
        let faces = puzzle.clues.len();
        Self {
            tilesize: 1,
            has_frame: false,
            is_flash: false,
            looks: vec![Look::Line(Line::Unknown); puzzle.grid.edges().len()],
            fits: vec![Fit::Open; faces],
            clue_places: vec![None; faces],
        }
    }

    pub(super) fn set_tilesize(&mut self, tilesize: i32) {
        self.tilesize = tilesize;
        self.clue_places.fill(None);
    }

    pub(super) const fn layout(&self) -> Layout {
        Layout {
            tile: self.tilesize,
        }
    }

    #[doc(alias = "face_text_pos")]
    fn clue_place(&mut self, grid: &Grid, face: usize) -> (i32, i32) {
        let layout = self.layout();
        *self.clue_places[face].get_or_insert_with(|| {
            let centre = grid.incentre(FaceId::new(face));
            layout.point(grid, centre.x, centre.y)
        })
    }
}

/// How well lines fit the clue of a face.
fn fit_of(state: &State, edges: &[EdgeId], clue: usize) -> Fit {
    let count = |line| Puzzle::count(edges, &state.lines, line);
    let yes = count(Line::Yes);
    // If there is one loop and nothing else, that is probably meant as the solution. Then
    // clues with too few lines are wrong too, for players who don't mark edges without one.
    let no = if state.is_one_loop {
        edges.len() - yes
    } else {
        count(Line::No)
    };
    if yes > clue || no + clue > edges.len() {
        Fit::Wrong
    } else if yes == clue && no + clue == edges.len() {
        Fit::Done
    } else {
        Fit::Open
    }
}

/// Draws what changed.
///
/// Lines that aren't horizontal or vertical get thicker if they are drawn twice, so a part
/// of the picture is always cleared before.
// C: loopy.c, game_redraw()
pub(super) fn redraw(
    dr: &mut Drawing<'_>,
    ds: &mut DrawState,
    state: &State,
    ui: &Ui,
    is_flash: bool,
) {
    /// With more changes than this, it is faster to draw everything.
    #[doc(alias = "REDRAW_OBJECTS_LIMIT")]
    const MOST_PARTS: usize = 16;
    let puzzle = &*state.puzzle;
    let grid = &puzzle.grid;
    let layout = ds.layout();

    let mut faces = Vec::new();
    for (i, face, clue) in puzzle.clued_faces() {
        let fit = fit_of(state, &face.edges, clue);
        if std::mem::replace(&mut ds.fits[i], fit) != fit {
            faces.push(i);
        }
    }
    let has_flash_changed = std::mem::replace(&mut ds.is_flash, is_flash) != is_flash;
    let mut edges = Vec::new();
    for (i, edge) in grid.edges().iter().enumerate() {
        let look = if state.wrong[i] {
            Look::Wrong
        } else {
            Look::Line(state.lines[i])
        };
        let is_new = std::mem::replace(&mut ds.looks[i], look) != look;
        if is_new || (has_flash_changed && state.lines[i] == Line::Yes) {
            edges.push(edge);
        }
    }

    if !ds.has_frame || faces.len() > MOST_PARTS || edges.len() > MOST_PARTS {
        let bounds = grid.bounds();
        let all = Rect {
            x: 0,
            y: 0,
            w: layout.length(bounds.right - bounds.left, grid.tile_size()),
            h: layout.length(bounds.bottom - bounds.top, grid.tile_size()),
        };
        redraw_rect(dr, ds, state, ui, all);
        ds.has_frame = true;
        return;
    }
    for face in faces {
        let place = ds.clue_place(grid, face);
        redraw_rect(dr, ds, state, ui, layout.clue_rect(place));
    }
    for edge in edges {
        let rect = layout.line_rect(layout.ends(grid, edge));
        redraw_rect(dr, ds, state, ui, rect);
    }
}

/// Draws everything in a part of the picture.
#[doc(alias = "game_redraw_in_rect")]
fn redraw_rect(dr: &mut Drawing<'_>, ds: &mut DrawState, state: &State, ui: &Ui, rect: Rect) {
    let puzzle = &*state.puzzle;
    let grid = &puzzle.grid;
    let layout = ds.layout();
    let tile = layout.tile;
    dr.clip(rect.x, rect.y, rect.w, rect.h);
    dr.rect(rect.x, rect.y, rect.w, rect.h, Col::Background);

    for (i, _, clue) in puzzle.clued_faces() {
        let (x, y) = ds.clue_place(grid, i);
        if !overlap(rect, layout.clue_rect((x, y))) {
            continue;
        }
        let colour = match ds.fits[i] {
            Fit::Open => Col::Clue,
            Fit::Done => Col::ClueDone,
            Fit::Wrong => Col::Error,
        };
        let (font, text) = (FontType::Variable, clue.to_string());
        dr.text(x, y, font, tile / 2, Align::CENTRE, colour, &text);
    }

    // Lines in brighter colours go over the others where they meet.
    let mut lines: Vec<_> = (grid.edges().iter().enumerate())
        .map(|(i, edge)| (line_colour(state, i, ds.is_flash), layout.ends(grid, edge)))
        .filter(|&(_, ends)| overlap(rect, layout.line_rect(ends)))
        .collect();
    let order = [
        Col::NoLine,
        Col::UnknownLine,
        Col::Line,
        Col::Flash,
        Col::Error,
    ];
    lines.sort_by_key(|&(colour, _)| order.iter().position(|&other| other == colour));
    for (colour, [from, to]) in lines {
        let width = if colour != Col::NoLine {
            f64::from(tile * 3) / 32.0
        } else if ui.shows_no_lines {
            f64::from(tile) / 24.0
        } else {
            continue;
        };
        let middle = |n: i32| (f64::from(n) + 0.5) as f32;
        let ((x1, y1), (x2, y2)) = (from, to);
        dr.thick_line(
            width as f32,
            middle(x1),
            middle(y1),
            middle(x2),
            middle(y2),
            colour,
        );
    }

    for dot in (0..grid.dots().len()).map(DotId::new) {
        let (x, y) = layout.dot(grid, dot);
        if overlap(rect, layout.dot_rect((x, y))) {
            let radius = (f64::from(tile) * 2.5 / 32.0) as i32;
            dr.circle(x, y, radius, Some(Col::Dot), Col::Dot);
        }
    }

    dr.unclip();
    dr.update(rect.x, rect.y, rect.w, rect.h);
}

fn line_colour(state: &State, edge: usize, is_flash: bool) -> Col {
    match state.lines[edge] {
        _ if state.wrong[edge] => Col::Error,
        Line::Unknown => Col::UnknownLine,
        Line::No => Col::NoLine,
        Line::Yes if is_flash => Col::Flash,
        Line::Yes => Col::Line,
    }
}

#[doc(alias = "boxes_intersect")]
const fn overlap(a: Rect, b: Rect) -> bool {
    a.x < b.x.saturating_add(b.w)
        && b.x < a.x.saturating_add(a.w)
        && a.y < b.y.saturating_add(b.h)
        && b.y < a.y.saturating_add(a.h)
}
