//! Drawing.

use puzzles_core::drawing::{Align, Drawing, FontType, HAlign, VAlign};
use puzzles_core::game::Rect;
use puzzles_core::misc::border_square;

use super::maze::{Mirror, Monster, Monsters, Size, Square};
use super::{Col, CountStyle, Highlight, PREFERRED_TILE_SIZE, State, Ui};

/// How wide a digit is, as a part of the text's size.
const DIGIT_WIDTH: f32 = 0.6;

/// Where the numbers of monsters above the maze go, in pixels.
#[derive(Clone, Copy, Debug, Default)]
struct CountLayout {
    text_size: i32,
    /// Of a monster and its number.
    #[doc(alias = "count_w")]
    width: i32,
    gap: i32,
    /// Between a monster and its number.
    padding: i32,
}

/// How the number of a monster looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct CountLook {
    placed: i32,
    is_error: bool,
    has_letter: bool,
    is_flash: bool,
}

/// How a number at the end of a path looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct ClueLook {
    is_error: bool,
    is_done: bool,
    is_flash: bool,
}

/// How a square looks, without the highlight.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SquareLook {
    monster: Option<Monster>,
    pencils: Monsters,
    /// Doesn't show, but C draws the square again when it changes.
    is_error: bool,
    has_letters: bool,
    is_flash: bool,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    size: Size,
    #[doc(alias = "started")]
    has_grid: bool,
    highlight: Highlight,
    count_style: CountStyle,
    count_layout: CountLayout,
    /// The rest is `None` where nothing was drawn.
    counts: [Option<CountLook>; 3],
    clues: Vec<Option<ClueLook>>,
    squares: Vec<Option<SquareLook>>,
}

/// The margin on each side of the picture.
#[doc(alias = "BORDER")]
pub(super) const fn margin(tilesize: i32) -> i32 {
    tilesize / 4
}

impl DrawState {
    pub(super) fn new(size: Size) -> Self {
        Self {
            tilesize: PREFERRED_TILE_SIZE,
            size,
            has_grid: false,
            highlight: Highlight::default(),
            count_style: CountStyle::default(),
            count_layout: CountLayout::default(),
            counts: [None; 3],
            clues: vec![None; size.clues()],
            squares: vec![None; size.area()],
        }
    }

    pub(super) const fn set_tilesize(&mut self, tilesize: i32) {
        self.tilesize = tilesize;
    }

    /// The width of the grid's lines, which are along the left and top edges of
    /// squares: one pixel as in C, but wider above 64 pixels a tile.
    const fn line_width(&self) -> i32 {
        if self.tilesize <= PREFERRED_TILE_SIZE {
            1
        } else {
            (self.tilesize + 32) / 64
        }
    }

    /// The width of the outline of monsters of a size: one pixel as in C, but wider
    /// above 64 pixels a tile.
    const fn outline_width(&self, size: i32) -> i32 {
        if self.tilesize <= PREFERRED_TILE_SIZE {
            1
        } else {
            (size + 16) / 32
        }
    }

    const fn margin(&self) -> i32 {
        margin(self.tilesize)
    }

    /// The width of the maze and the numbers beside it.
    const fn inner_width(&self) -> i32 {
        (self.size.w as i32 + 2) * self.tilesize
    }

    /// The top left corner of a square, which can be one with a number around
    /// the maze.
    const fn corner(&self, (x, y): (i32, i32)) -> (i32, i32) {
        (
            self.margin() + (x + 1) * self.tilesize,
            self.margin() + (y + 2) * self.tilesize,
        )
    }

    pub(super) const fn square_rect(&self, at: (i32, i32)) -> Rect {
        let (x, y) = self.corner(at);
        Rect {
            x,
            y,
            w: self.tilesize,
            h: self.tilesize,
        }
    }

    /// The column and row at a point, also outside the maze.
    pub(super) const fn square_at(&self, x: i32, y: i32) -> (i32, i32) {
        let (margin, ts) = (self.margin(), self.tilesize);
        ((x - margin - 1) / ts - 1, (y - margin - 2) / ts - 2)
    }

    /// The bottom of the row with the numbers of monsters.
    pub(super) const fn counts_bottom(&self) -> i32 {
        self.margin() + self.tilesize
    }

    /// The left edge of a monster above the maze, with its number.
    #[doc(alias = "COUNT_X")]
    const fn count_x(&self, monster: Monster) -> i32 {
        let CountLayout { width, gap, .. } = self.count_layout;
        self.margin() + (self.inner_width() - width) / 2 + (monster as i32 - 1) * (gap + width)
    }

    /// The monster above the maze at a point.
    pub(super) fn count_at(&self, x: i32, y: i32) -> Option<Monster> {
        let mut all = Monster::ALL.into_iter();
        all.find(|&monster| {
            let left = self.count_x(monster);
            (self.margin()..self.counts_bottom()).contains(&y)
                && (left..left + self.count_layout.width).contains(&x)
        })
    }

    /// The size of the monsters above the maze.
    #[doc(alias = "COUNT_MSIZE")]
    const fn count_monster_size(&self) -> i32 {
        2 * self.tilesize / 3
    }

    /// The longest numbers there can be have to fit.
    #[doc(alias = "calculate_count_layout")]
    fn lay_out_counts(&self) -> CountLayout {
        let ts = self.tilesize;
        let monster = self.count_monster_size();
        let digits = self.size.area().to_string().len() as f32;
        let chars = match self.count_style {
            CountStyle::Total => digits,
            CountStyle::Remaining => 1.0 + digits,
            CountStyle::PlacedOfTotal => digits + 0.5 + digits,
        };
        let number_width = |text_size: i32| (chars * DIGIT_WIDTH * text_size as f32) as i32;
        let gap_beside = |width: i32| (self.inner_width() - 3 * width) / 2;

        let (mut text_size, mut padding) = (ts / 2, ts / 10);
        let mut width = monster + padding + number_width(text_size);
        let mut gap = gap_beside(width).min(ts / 3);
        if gap < 0 {
            padding -= (-gap / 3).min(padding);
            width = monster + padding + number_width(text_size);
            gap = gap_beside(width);
            if gap < 0 {
                let room = self.inner_width() as f32 / 3.0 - monster as f32 - padding as f32;
                text_size = ((room / (chars * DIGIT_WIDTH)) as i32).max(ts / 10);
                width = monster + padding + number_width(text_size);
                gap = gap_beside(width);
            }
            gap = gap.max(0);
        }
        CountLayout {
            text_size,
            width,
            gap,
            padding,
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
    let maze = &state.puzzle.maze;
    let is_first = !ds.has_grid;
    if is_first {
        draw_grid(dr, ds);
        ds.has_grid = true;
    }

    let is_new_style = ds.count_style != ui.count_style;
    if is_new_style {
        ds.count_style = ui.count_style;
        ds.counts = [None; 3];
        let (y, w) = (ds.margin(), 2 * ds.margin() + ds.inner_width());
        dr.rect(0, y, w, ds.tilesize, Col::Background);
        dr.update(0, y, w, ds.tilesize);
    }
    if is_first || is_new_style {
        ds.count_layout = ds.lay_out_counts();
    }
    let placed = state.placed();
    for monster in Monster::ALL {
        let look = CountLook {
            placed: placed[monster as usize],
            is_error: state.errors.counts[monster as usize],
            has_letter: ui.has_letters,
            is_flash,
        };
        if ds.counts[monster as usize] != Some(look) {
            ds.counts[monster as usize] = Some(look);
            draw_count(dr, ds, monster, maze.counts[monster as usize], look);
        }
    }

    for path in &maze.paths {
        for (clue, sightings) in path.ends.into_iter().zip(path.sightings) {
            let look = ClueLook {
                is_error: state.errors.clues[clue],
                is_done: state.done[clue],
                is_flash,
            };
            if ds.clues[clue] != Some(look) {
                ds.clues[clue] = Some(look);
                draw_clue(dr, ds, clue, sightings, look);
            }
        }
    }

    let has_moved = ds.highlight != ui.highlight;
    for x in 0..maze.size.w {
        for y in 0..maze.size.h {
            let index = y * maze.size.w + x;
            let at = (x as i32, y as i32);
            let square = maze.squares[index];
            let (monster, pencils) = match square {
                Square::Mirror(_) => (None, Monsters::empty()),
                Square::Room(room) => (state.monsters[room], state.pencils[room]),
            };
            let look = SquareLook {
                monster,
                pencils,
                is_error: state.errors.squares[index],
                has_letters: ui.has_letters,
                is_flash,
            };
            let highlights = [ds.highlight.square, ui.highlight.square];
            if ds.squares[index] != Some(look) || has_moved && highlights.contains(&Some(at)) {
                ds.squares[index] = Some(look);
                draw_highlight(dr, ds, at, ui.highlight);
                match square {
                    Square::Mirror(mirror) => draw_mirror(dr, ds, at, mirror, is_flash),
                    Square::Room(_) => match monster {
                        Some(monster) => draw_big_monster(dr, ds, at, monster, look),
                        None => draw_pencils(dr, ds, at, look),
                    },
                }
            }
        }
    }
    ds.highlight = ui.highlight;
}

/// The grid's lines and empty squares.
fn draw_grid(dr: &mut Drawing<'_>, ds: &DrawState) {
    let ts = ds.tilesize;
    let (w, h) = (ds.size.w as i32, ds.size.h as i32);
    let (x0, y0) = ds.corner((0, 0));
    // Around the maze lines are twice as wide.
    let line = ds.line_width();
    dr.rect(
        x0 - line,
        y0 - line,
        w * ts + 3 * line,
        h * ts + 3 * line,
        Col::Grid,
    );
    for x in 0..w {
        for y in 0..h {
            let (x, y) = ds.corner((x, y));
            dr.rect(x + line, y + line, ts - line, ts - line, Col::Background);
        }
    }
    let margins = 2 * ds.margin();
    dr.update(0, 0, margins + (w + 2) * ts, margins + (h + 3) * ts);
}

#[doc(alias = "draw_monster_count")]
fn draw_count(dr: &mut Drawing<'_>, ds: &DrawState, monster: Monster, total: i32, look: CountLook) {
    let CountLayout {
        text_size,
        width,
        gap,
        padding,
    } = ds.count_layout;
    let (x, y, h) = (ds.count_x(monster), ds.margin(), ds.tilesize);
    let size = ds.count_monster_size();
    let placed = look.placed;
    let text = match ds.count_style {
        CountStyle::Total => total.to_string(),
        CountStyle::Remaining if placed < total => {
            format!("{}{}", dr.text_fallback(&["\u{2212}", "-"]), total - placed)
        }
        CountStyle::Remaining => (placed - total).to_string(),
        CountStyle::PlacedOfTotal => format!("{placed}/{total}"),
    };

    // Also up to the next one, in case the number was wider.
    dr.rect(x, y, width + gap, h, Col::Background);
    let centre = (x + size / 2, y + h / 2);
    if look.has_letter {
        draw_letter(dr, centre, ds.tilesize / 2, monster, look.is_flash);
    } else {
        draw_monster(dr, ds, centre, size, monster, look.is_flash);
    }
    let colour = if look.is_error || placed > total {
        Col::Error
    } else if look.is_flash {
        Col::Flash
    } else if placed == total {
        Col::Done
    } else {
        Col::Text
    };
    dr.text(
        x + size + padding,
        y + h / 2,
        FontType::Variable,
        text_size,
        Align {
            h: HAlign::Left,
            v: VAlign::Centre,
        },
        colour,
        &text,
    );
    dr.update(x, y, width + gap, h);
}

#[doc(alias = "draw_path_hint")]
fn draw_clue(dr: &mut Drawing<'_>, ds: &DrawState, clue: usize, sightings: i32, look: ClueLook) {
    let ts = ds.tilesize;
    let colour = if look.is_error {
        Col::Error
    } else if look.is_flash {
        Col::Flash
    } else if look.is_done {
        Col::Done
    } else {
        Col::Text
    };
    let (w, h) = (ds.size.w as i32, ds.size.h as i32);
    let (x, y) = ds.corner(border_square(w, h, clue as i32));
    // Without the lines around the maze.
    let line = ds.line_width();
    let (left, top, size) = (x + 2 * line, y + 2 * line, ts - 3 * line);
    dr.rect(left, top, size, size, Col::Background);
    dr.text(
        x + ts / 2,
        y + ts / 2,
        FontType::Variable,
        ts / 2,
        Align::CENTRE,
        colour,
        &sightings.to_string(),
    );
    dr.update(left, top, size, size);
}

/// Clears a square, and shows if a monster or a pencil mark goes there next.
#[doc(alias = "draw_cell_background")]
fn draw_highlight(dr: &mut Drawing<'_>, ds: &DrawState, at: (i32, i32), highlight: Highlight) {
    let (x, y) = ds.corner(at);
    let line = ds.line_width();
    let (x, y, size) = (x + line, y + line, ds.tilesize - line);
    let is_here = highlight.is_visible && highlight.square == Some(at);
    let fill = if is_here && !highlight.is_pencil {
        Col::Highlight
    } else {
        Col::Background
    };
    dr.rect(x, y, size, size, fill);
    if is_here && highlight.is_pencil {
        let half = ds.tilesize / 2;
        let corner = [(x, y), (x + half, y), (x, y + half)];
        dr.polygon(&corner, Some(Col::Highlight), Col::Highlight);
    }
    dr.update(x, y, size, size);
}

fn draw_mirror(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    at: (i32, i32),
    mirror: Mirror,
    is_flash: bool,
) {
    let ts = ds.tilesize;
    let (x, y) = ds.corner(at);
    let (cx, cy, r) = (x + ts / 2, y + ts / 2, ts / 4);
    let (left, right) = match mirror {
        Mirror::Falling => (cy - r, cy + r),
        Mirror::Rising => (cy + r, cy - r),
    };
    dr.thick_line(
        (ts / 16) as f32,
        (cx - r) as f32,
        left as f32,
        (cx + r) as f32,
        right as f32,
        if is_flash { Col::Flash } else { Col::Text },
    );
    dr.update(x + 1, y + 1, ts - 1, ts - 1);
}

fn draw_big_monster(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    at: (i32, i32),
    monster: Monster,
    look: SquareLook,
) {
    let ts = ds.tilesize;
    let (x, y) = ds.corner(at);
    let centre = (x + ts / 2, y + ts / 2);
    if look.has_letters {
        draw_letter(dr, centre, ts / 2, monster, look.is_flash);
        dr.update(x + 2, y + 2, ts - 3, ts - 3);
    } else {
        draw_monster(dr, ds, centre, 3 * ts / 4, monster, look.is_flash);
    }
}

fn draw_pencils(dr: &mut Drawing<'_>, ds: &DrawState, at: (i32, i32), look: SquareLook) {
    let ts = ds.tilesize;
    let (x, y) = ds.corner(at);
    let places = [(0, 0), (1, 0), (0, 1)];
    for ((column, row), monster) in places.into_iter().zip(look.pencils.each()) {
        let centre = (x + ts / 4 + ts / 2 * column, y + ts / 4 + ts / 2 * row);
        if look.has_letters {
            draw_letter(dr, centre, ts / 4, monster, false);
        } else {
            draw_monster(dr, ds, centre, ts / 2, monster, false);
        }
    }
    dr.update(x + 2, y + 2, ts / 2 - 3, ts / 2 - 3);
}

fn draw_letter(
    dr: &mut Drawing<'_>,
    (x, y): (i32, i32),
    size: i32,
    monster: Monster,
    is_flash: bool,
) {
    dr.text(
        x,
        y,
        FontType::Variable,
        size,
        Align::CENTRE,
        if is_flash { Col::Flash } else { Col::Text },
        &monster.letter().to_string(),
    );
}

/// Draws a monster around a point.
fn draw_monster(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    size: i32,
    monster: Monster,
    is_flash: bool,
) {
    let mut pen = Pen {
        dr,
        width: ds.outline_width(size),
        colour: if is_flash { Col::Flash } else { Col::Outline },
    };
    match monster {
        Monster::Ghost => draw_ghost(&mut pen, (x, y), size),
        Monster::Vampire => {
            let hair = if is_flash { Col::Flash } else { Col::Hair };
            draw_vampire(&mut pen, (x, y), size, hair);
        }
        Monster::Zombie => draw_zombie(&mut pen, (x, y), size),
    }
    dr.update(x - size / 2 + 2, y - size / 2 + 2, size - 3, size - 3);
}

/// Draws shapes with outlines of a width.
struct Pen<'a, 'b> {
    dr: &'a mut Drawing<'b>,
    width: i32,
    colour: Col,
}

impl Pen<'_, '_> {
    /// Its outline is inside the radius.
    fn circle(&mut self, (x, y): (i32, i32), radius: i32, fill: Col) {
        if self.width == 1 {
            self.dr.circle(x, y, radius, Some(fill), self.colour);
        } else {
            self.dr.circle(x, y, radius, Some(self.colour), self.colour);
            self.dr.circle(x, y, radius - self.width, Some(fill), fill);
        }
    }

    /// Its outline is along the edges. The one from the last corner to the first
    /// isn't meant to be seen.
    fn polygon(&mut self, corners: &[(i32, i32)], fill: Col) {
        if self.width == 1 {
            self.dr.polygon(corners, Some(fill), self.colour);
        } else {
            self.dr.polygon(corners, Some(fill), fill);
            for edge in corners.windows(2) {
                self.line(edge[0], edge[1]);
            }
        }
    }

    fn line(&mut self, from: (i32, i32), to: (i32, i32)) {
        if self.width == 1 {
            self.dr.line(from.0, from.1, to.0, to.1, self.colour);
        } else {
            // Through the middle of the pixels, as the outlines of circles.
            let [x1, y1, x2, y2] = [from.0, from.1, to.0, to.1].map(|v| v as f32 + 0.5);
            let width = self.width as f32;
            self.dr.thick_line(width, x1, y1, x2, y2, self.colour);
        }
    }

    #[doc(alias = "draw_circle_or_point")]
    fn dot(&mut self, (x, y): (i32, i32), radius: i32) {
        if radius > 0 {
            self.dr.circle(x, y, radius, Some(self.colour), self.colour);
        } else {
            self.dr.rect(x, y, 1, 1, self.colour);
        }
    }
}

fn draw_ghost(pen: &mut Pen<'_, '_>, (x, y): (i32, i32), size: i32) {
    let r = 2 * size / 5;
    let left = x - size / 2 + 2;
    pen.dr.clip(left, y - size / 2 + 2, size - 3, size / 2 + 1);
    pen.circle((x, y), r, Col::Ghost);
    pen.dr.unclip();

    // The hem has three points. A wide outline stays below that of the head.
    let r = r - pen.width / 2;
    let mut body = vec![(x - r, y - 2), (x - r, y + r)];
    for i in 0..3 {
        let (before, after) = (2 * r * i / 3, 2 * r * (i + 1) / 3);
        let middle = i32::midpoint(before, after);
        body.push((x - r + middle, y + r - 2 * r / 6));
        body.push((x - r + after, y + r));
    }
    body.push((x + r, y - 2));
    pen.dr.clip(left, y, size - 3, size - size / 2 - 1);
    pen.polygon(&body, Col::Ghost);
    pen.dr.unclip();

    let eye_y = y - size / 12;
    for eye_x in [x - size / 6, x + size / 6] {
        pen.circle((eye_x, eye_y), size / 10, Col::Eye);
    }
    for eye_x in [x - size / 6, x + size / 6] {
        pen.dot((eye_x + 1 + size / 48, eye_y), size / 48);
    }
}

fn draw_vampire(pen: &mut Pen<'_, '_>, (x, y): (i32, i32), size: i32, hair: Col) {
    let r = 2 * size / 5;
    let (half, seventh) = (size / 2, size / 7);
    let (left, top) = (x - half + 2, y - half + 2);

    // The hair, with a peak in the middle.
    pen.dr.clip(left, top, size - 3, half);
    pen.dr.circle(x, y, r, Some(hair), hair);
    pen.dr.unclip();
    pen.dr.clip(left, top, half + 1, half);
    pen.circle((x - seventh, y), r - seventh, Col::Vampire);
    pen.dr.unclip();
    pen.dr.clip(x, top, half + 1, half);
    pen.circle((x + seventh, y), r - seventh, Col::Vampire);
    pen.dr.unclip();

    pen.dr.clip(left, y, size - 3, half);
    pen.circle((x, y), r, Col::Vampire);
    pen.dr.unclip();

    let eye_y = y - size / 16;
    for eye_x in [x - seventh, x + seventh] {
        pen.circle((eye_x, eye_y), size / 16, Col::Eye);
    }
    for eye_x in [x - seventh, x + seventh] {
        pen.dot((eye_x, eye_y), size / 48);
    }

    // The part of the fangs above the lip is hidden.
    pen.dr.clip(left, y + size / 8, size - 3, size / 4);
    for side in [-1, 1] {
        let fang = [
            (x + side * (3 * size / 16), y + size / 8),
            (x + side * (2 * size / 16), y + 7 * size / 24),
            (x + side * (size / 16), y + size / 8),
        ];
        pen.polygon(&fang, Col::Eye);
    }
    pen.circle((x, y - size / 5), r, Col::Vampire);
    pen.dr.unclip();
}

fn draw_zombie(pen: &mut Pen<'_, '_>, (x, y): (i32, i32), size: i32) {
    pen.circle((x, y), 2 * size / 5, Col::Zombie);
    let (eye_y, r) = (y - size / 12, size / 16);
    for eye_x in [x - size / 7, x + size / 7] {
        pen.line((eye_x - r, eye_y - r), (eye_x + r, eye_y + r));
        pen.line((eye_x + r, eye_y - r), (eye_x - r, eye_y + r));
    }

    let mouth_y = y + size / 6;
    pen.dr
        .clip(x - size / 5, mouth_y, 2 * size / 5 + 1, size / 2);
    // The tongue.
    pen.circle((x - size / 15, mouth_y), size / 12, Col::Eye);
    pen.dr.unclip();
    pen.line((x - size / 5, mouth_y), (x + size / 5, mouth_y));
}
