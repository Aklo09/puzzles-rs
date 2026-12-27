//! Drawing. An island's circle is wider than its square, so each square also
//! shows the edges of the islands around it.

use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::game::Rect;

use super::board::{Axis, Board, Layout, Square};
use super::{Col, PREFERRED_TILE_SIZE, Ui};

/// The state that a bridge or an island's outline has the colour of.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Tone {
    Normal,
    Flash,
    Wrong,
    Selected,
}

impl Tone {
    const fn colour(self) -> Col {
        match self {
            Self::Normal => Col::Foreground,
            Self::Flash => Col::Flash,
            Self::Wrong => Col::Error,
            Self::Selected => Col::Selected,
        }
    }
}

/// What is on a square in one direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lines {
    None,
    Bridges(i32),
    /// Bridges are ruled out.
    Crosses,
    /// Bridges could go here.
    Hint,
}

impl Lines {
    /// Those that rank higher are drawn over the others where two cross.
    const fn rank(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Bridges(count) => count,
            Self::Crosses => 6,
            Self::Hint => 7,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LineLook {
    lines: Lines,
    tone: Tone,
    locked: bool,
}

impl LineLook {
    const NONE: Self = Self {
        lines: Lines::None,
        tone: Tone::Normal,
        locked: false,
    };
}

/// What is inside an island.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fill {
    Plain,
    Locked,
    Cursor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct IslandLook {
    tone: Tone,
    fill: Fill,
}

/// How a square looks. Sides are in the order of [`SIDES`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    /// An island, and the bridges on its sides.
    Island(IslandLook, [LineLook; 4]),
    /// Horizontal and vertical bridges, and the islands on its sides.
    Lines([LineLook; 2], [Option<IslandLook>; 4]),
}

/// Left, right, above and below.
const SIDES: [(i32, i32); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    started: bool,
    /// Per square, or `None` if nothing was.
    looks: Vec<Option<Look>>,
}

impl DrawState {
    pub(super) fn new(layout: &Layout) -> Self {
        Self {
            tilesize: PREFERRED_TILE_SIZE,
            started: false,
            looks: vec![None; layout.island_at.len()],
        }
    }

    pub(super) const fn set_tilesize(&mut self, tilesize: i32) {
        self.tilesize = tilesize;
    }

    #[doc(alias = "BORDER")]
    const fn margin(&self) -> i32 {
        self.tilesize / 2
    }

    /// The left or top edge in pixels of a column or row.
    const fn coord(&self, x: i32) -> i32 {
        x * self.tilesize + self.margin()
    }

    /// The column or row a pixel is in; negative or too large outside the grid.
    pub(super) const fn square_at(&self, x: i32) -> i32 {
        (x - self.margin() + self.tilesize) / self.tilesize - 1
    }

    /// The middle of a square in pixels.
    pub(super) const fn middle(&self, (x, y): (i32, i32)) -> (i32, i32) {
        let half = self.tilesize / 2;
        (self.coord(x) + half, self.coord(y) + half)
    }

    pub(super) const fn square_rect(&self, (x, y): (i32, i32)) -> Rect {
        Rect {
            x: self.coord(x),
            y: self.coord(y),
            w: self.tilesize,
            h: self.tilesize,
        }
    }

    /// The width of a bridge and of an island's outline.
    #[doc(alias = "LINE_WIDTH")]
    const fn line_width(&self) -> i32 {
        self.tilesize / 8
    }

    /// The width of crosses. Up to 48 pixels a tile it is C's, one pixel.
    const fn cross_width(&self) -> i32 {
        if self.tilesize > 48 {
            self.tilesize / 24
        } else {
            1
        }
    }
}

pub(super) fn redraw(
    dr: &mut Drawing<'_>,
    ds: &mut DrawState,
    board: &Board,
    ui: &Ui,
    is_lit: bool,
) {
    let layout = &board.layout;
    let (w, h) = (layout.w as i32, layout.h as i32);
    if !ds.started {
        let (ts, margin) = (ds.tilesize, ds.margin());
        dr.update(0, 0, ts * w + 2 * margin, ts * h + 2 * margin);
        ds.started = true;
    }

    let looks = looks(board, ui, is_lit);
    for x in 0..w {
        for y in 0..h {
            let square = y as usize * layout.w + x as usize;
            let look = looks[square];
            if ds.looks[square] == Some(look) {
                continue;
            }
            match look {
                Look::Island(island, lines) => {
                    let clue = layout.island_at[square].map(|i| layout.islands[i].count);
                    draw_island_square(dr, ds, (x, y), clue, island, lines);
                    // At the edge of the grid, the circle reaches into the
                    // margin.
                    let at_edge = [x == 0, x == w - 1, y == 0, y == h - 1];
                    for i in [0, 2, 1, 3] {
                        if at_edge[i] {
                            draw_margin(dr, ds, (x, y), SIDES[i], island);
                        }
                    }
                }
                Look::Lines(lines, islands) => draw_line_square(dr, ds, (x, y), lines, islands),
            }
            ds.looks[square] = Some(look);
        }
    }
}

/// How every square looks.
fn looks(board: &Board, ui: &Ui, is_lit: bool) -> Vec<Look> {
    let layout = &board.layout;
    let island = |at: Option<(i32, i32)>| at.and_then(|(x, y)| layout.island(x, y));
    let (from, to) = (island(ui.drag_from), island(ui.drag_to));

    let mut dragged = vec![[false; 2]; board.squares.len()];
    if let (Some(from), Some(to)) = (from, to) {
        let is_row = layout.islands[from].y == layout.islands[to].y;
        for square in layout.between(from, to) {
            dragged[square] = [is_row, !is_row];
        }
    }
    let mut hints = vec![[false; 2]; board.squares.len()];
    if ui.show_hints {
        for (a, b, axis) in layout.pairs() {
            for square in layout.between(a, b) {
                hints[square][axis as usize] = true;
            }
        }
    }

    let island_look = |island: usize| {
        let at = &layout.islands[island];
        let locked = board.is_locked(island);
        let is_wrong = board.is_impossible(island, locked) || board.squares[at.square].wrong;
        IslandLook {
            // C combines the bits for the flash and for an error into those
            // for a selection.
            tone: match (is_lit, is_wrong) {
                _ if from == Some(island) || to == Some(island) => Tone::Selected,
                (true, true) => Tone::Selected,
                (true, false) => Tone::Flash,
                (false, true) => Tone::Wrong,
                (false, false) => Tone::Normal,
            },
            fill: if ui.cursor_visible && ui.cursor == (at.x, at.y) {
                Fill::Cursor
            } else if locked {
                Fill::Locked
            } else {
                Fill::Plain
            },
        }
    };
    let line_look = |square: usize, axis: Axis| {
        let Square { wrong, bridges, .. } = board.squares[square];
        let lane = board.squares[square].lane(axis);
        LineLook {
            lines: if lane.ruled_out {
                Lines::Crosses
            } else if lane.has_bridge {
                Lines::Bridges(bridges)
            } else if hints[square][axis as usize] {
                Lines::Hint
            } else {
                Lines::None
            },
            tone: if is_lit {
                Tone::Flash
            } else if wrong {
                Tone::Wrong
            } else if dragged[square][axis as usize] {
                Tone::Selected
            } else {
                Tone::Normal
            },
            locked: lane.locked,
        }
    };

    (0..board.squares.len())
        .map(|square| {
            let (x, y) = ((square % layout.w) as i32, (square / layout.w) as i32);
            let sides = SIDES.map(|(dx, dy)| layout.square(x + dx, y + dy));
            if let Some(island) = layout.island_at[square] {
                let axes = [
                    Axis::Horizontal,
                    Axis::Horizontal,
                    Axis::Vertical,
                    Axis::Vertical,
                ];
                let mut lines = [LineLook::NONE; 4];
                for ((line, side), axis) in lines.iter_mut().zip(sides).zip(axes) {
                    if let Some(side) = side {
                        *line = line_look(side, axis);
                    }
                }
                Look::Island(island_look(island), lines)
            } else {
                Look::Lines(
                    Axis::BOTH.map(|axis| line_look(square, axis)),
                    sides.map(|side| layout.island_at[side?].map(island_look)),
                )
            }
        })
        .collect()
}

/// Which parts of bridges to draw.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// The background of locked ones.
    Lock,
    Bridges,
}

/// Draws the bridges in one direction, from a corner of a square and along part
/// of it.
#[doc(alias = "draw_general_line")]
fn draw_lines(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    length: i32,
    axis: Axis,
    look: LineLook,
    parts: &[Part],
) {
    let ts = ds.tilesize;
    // From a distance along the bridges and one across them.
    let turn = |along: i32, across: i32| match axis {
        Axis::Horizontal => (along, across),
        Axis::Vertical => (across, along),
    };
    let colour = match look.lines {
        Lines::Hint => Col::Hint,
        Lines::Crosses if look.tone == Tone::Normal => Col::Cross,
        _ => look.tone.colour(),
    };
    let count = match look.lines {
        Lines::None => return,
        Lines::Crosses => {
            let size = 2 * ts / 8;
            for along in [ts / 8, 5 * ts / 8] {
                let (dx, dy) = turn(along, 3 * ts / 8);
                let (x, y) = (x + dx, y + dy);
                let (left, right) = (x, x + size);
                for (x1, x2) in [(left, right), (right, left)] {
                    draw_cross_line(dr, ds, (x1, y), (x2, y + size), colour);
                }
            }
            return;
        }
        Lines::Bridges(count) => count,
        Lines::Hint => 1,
    };

    let width = ds.line_width();
    let mut gap = width;
    let all = |gap: i32| width * count + gap * (count + 1);
    while all(gap) > ts {
        gap -= 1;
    }
    let mut across = ts / 2 - all(gap) / 2;
    let mut rect = |across: i32, thickness: i32, colour: Col| {
        let ((dx, dy), (w, h)) = (turn(0, across), turn(length, thickness));
        dr.rect(x + dx, y + dy, w, h, colour);
    };
    if parts.contains(&Part::Lock) && look.locked && look.lines != Lines::Hint {
        rect(across, all(gap), Col::Mark);
    }
    if parts.contains(&Part::Bridges) {
        for _ in 0..count {
            rect(across + gap, width, colour);
            across += width + gap;
        }
    }
}

fn draw_cross_line(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x1, y1): (i32, i32),
    (x2, y2): (i32, i32),
    colour: Col,
) {
    let width = ds.cross_width();
    if width == 1 {
        dr.line(x1, y1, x2, y2, colour);
    } else {
        let [x1, y1, x2, y2] = [x1, y1, x2, y2].map(|x| x as f32);
        dr.thick_line(width as f32, x1, y1, x2, y2, colour);
    }
}

/// Draws an island's circle in a square, with its number if there is one.
fn draw_island(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    clue: Option<i32>,
    look: IslandLook,
) {
    let ts = ds.tilesize;
    let (x, y) = (x + ts / 2, y + ts / 2);
    let radius = ts * 12 / 20;
    let outline = look.tone.colour();
    let (fill, number) = match look.fill {
        Fill::Plain => (Col::Background, Col::Number),
        Fill::Locked => (Col::Mark, Col::LockedNumber),
        Fill::Cursor => (Col::Cursor, Col::CursorNumber),
    };
    dr.circle(x, y, radius, Some(outline), outline);
    dr.circle(x, y, radius - ds.line_width(), Some(fill), fill);
    if let Some(clue) = clue {
        dr.text(
            x,
            y,
            FontType::Variable,
            if clue < 10 { ts * 7 / 10 } else { ts * 5 / 10 },
            Align::CENTRE,
            match look.tone {
                Tone::Normal | Tone::Selected => number,
                Tone::Flash | Tone::Wrong => outline,
            },
            &clue.to_string(),
        );
    }
}

#[doc(alias = "draw_island_tile")]
fn draw_island_square(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    clue: Option<i32>,
    island: IslandLook,
    [left, right, up, down]: [LineLook; 4],
) {
    let (ts, half) = (ds.tilesize, ds.tilesize / 2);
    let (x, y) = (ds.coord(x), ds.coord(y));
    dr.clip(x, y, ts, ts);
    dr.rect(x, y, ts, ts, Col::Background);
    // First every background, as those of two sides can overlap.
    for part in [Part::Lock, Part::Bridges] {
        for (at, axis, look) in [
            ((x, y), Axis::Horizontal, left),
            ((x + ts - half, y), Axis::Horizontal, right),
            ((x, y), Axis::Vertical, up),
            ((x, y + ts - half), Axis::Vertical, down),
        ] {
            draw_lines(dr, ds, at, half, axis, look, &[part]);
        }
    }
    draw_island(dr, ds, (x, y), clue, island);
    dr.unclip();
    dr.update(x, y, ts, ts);
}

#[doc(alias = "draw_line_tile")]
fn draw_line_square(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    [horizontal, vertical]: [LineLook; 2],
    islands: [Option<IslandLook>; 4],
) {
    let ts = ds.tilesize;
    let (x, y) = (ds.coord(x), ds.coord(y));
    dr.clip(x, y, ts, ts);
    dr.rect(x, y, ts, ts, Col::Background);
    let mut order = [(Axis::Vertical, vertical), (Axis::Horizontal, horizontal)];
    if horizontal.lines.rank() > vertical.lines.rank() {
        order.reverse();
    }
    for (axis, look) in order {
        draw_lines(dr, ds, (x, y), ts, axis, look, &[Part::Lock, Part::Bridges]);
    }
    for ((dx, dy), island) in SIDES.into_iter().zip(islands) {
        if let Some(island) = island {
            draw_island(dr, ds, (x + dx * ts, y + dy * ts), None, island);
        }
    }
    dr.unclip();
    dr.update(x, y, ts, ts);
}

/// Draws the part of an island at the edge of the grid that is in the margin on
/// one side.
#[doc(alias = "draw_edge_tile")]
fn draw_margin(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    (dx, dy): (i32, i32),
    island: IslandLook,
) {
    let (ts, half) = (ds.tilesize, ds.tilesize / 2);
    let (island_x, island_y) = (ds.coord(x), ds.coord(y));
    // The half of the square outside that is next to the island.
    let start = |at: i32, d: i32| at + d * ts + if d < 0 { half } else { 0 };
    let size = |d: i32| if d == 0 { ts } else { ts - half };
    let (x, y) = (start(island_x, dx), start(island_y, dy));
    let (w, h) = (size(dx), size(dy));
    dr.clip(x, y, w, h);
    dr.rect(x, y, w, h, Col::Background);
    draw_island(dr, ds, (island_x, island_y), None, island);
    dr.unclip();
    dr.update(x, y, w, h);
}
