//! Draws the grid, with towers that stand up or as plain digits.

use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::latin::Digit;

use super::{Col, PREFERRED_TILE_SIZE, State, Ui, clue_place};

/// The size of a tile, and what was drawn last.
#[derive(Clone, Debug)]
pub struct DrawState {
    /// Of the grid, in squares.
    size: usize,
    tilesize: i32,
    /// For each tile, what it and those around it were that reach into it. `None`
    /// before the first frame.
    drawn: Vec<Option<[Tile; 4]>>,
}

/// What a tile shows: a square of the grid, or a number next to it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Tile {
    /// A height or a number, 0 for none.
    digit: Digit,
    /// Pencil marks, as bits, if there is no digit.
    pencils: u16,
    kind: Kind,
    background: Background,
    is_error: bool,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Kind {
    /// A number, or a corner of the picture.
    #[default]
    Outside,
    /// A number that is marked as done.
    Done,
    /// A square whose height is given.
    Given,
    /// A square for the player.
    Square,
}

impl Kind {
    const fn is_in_grid(self) -> bool {
        matches!(self, Self::Given | Self::Square)
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Background {
    #[default]
    Plain,
    /// Selected for a height, or a frame of the flash.
    Highlight,
    /// Selected for pencil marks.
    Pencil,
    /// Selected for pencil marks, in a frame of the flash.
    HighlightPencil,
}

/// The space around the grid in pixels, for a number of pixels a tile.
#[doc(alias = "BORDER")]
pub(super) const fn border(tilesize: i32) -> i32 {
    tilesize * 9 / 8
}

impl DrawState {
    pub(super) fn new(size: usize) -> Self {
        Self {
            size,
            tilesize: 0,
            drawn: vec![None; (size + 2) * (size + 2)],
        }
    }

    pub(super) const fn set_tilesize(&mut self, tilesize: i32) {
        self.tilesize = tilesize;
    }

    pub(super) const fn tilesize(&self) -> i32 {
        self.tilesize
    }

    /// The left or top edge of a square.
    #[doc(alias = "COORD")]
    pub(super) const fn coord(&self, square: i32) -> i32 {
        square * self.tilesize + border(self.tilesize)
    }

    /// How far right and up the top of a tower is drawn.
    #[doc(alias("X_3D_DISP", "Y_3D_DISP"))]
    fn lean(&self, height: Digit) -> (i32, i32) {
        let (height, size) = (i32::from(height), self.size as i32);
        (
            height * self.tilesize / (8 * size),
            height * self.tilesize / (4 * size),
        )
    }

    /// The square at a pixel. Towers cover others with their tops and sides.
    pub(super) fn square_at(&self, state: &State, is_3d: bool, x: i32, y: i32) -> (i32, i32) {
        let ts = self.tilesize;
        let square = |v: i32| (v + (ts - border(ts))) / ts - 1;
        let (mut found_x, mut found_y) = (square(x), square(y));
        if !is_3d {
            return (found_x, found_y);
        }
        for dy in 0..=1 {
            for dx in [0, -1] {
                let at = (found_x + dx, found_y + dy);
                let Some(square) = state.square(at) else {
                    continue;
                };
                let (lean_x, lean_y) = self.lean(state.grid[square]);
                // From the corners of the square.
                let (x, y) = (x - self.coord(at.0), y - self.coord(at.1));
                let is_on_top = (0..ts).contains(&(x - lean_x)) && (0..ts).contains(&(y + lean_y));
                let slope = |x: i32, y: i32| {
                    let (up, right) = (i64::from(-y), i64::from(x));
                    (up * i64::from(lean_x), i64::from(lean_y) * right)
                };
                let is_on_left = lean_x > 0 && (0..=lean_x).contains(&x) && y <= 0 && {
                    let (a, b) = slope(x, y);
                    a <= b
                };
                let is_below =
                    lean_x > 0 && (ts..=lean_x + ts).contains(&x) && y >= ts - lean_y && {
                        let (a, b) = slope(x - ts, y - ts);
                        a >= b
                    };
                if is_on_top || is_on_left || is_below {
                    (found_x, found_y) = at;
                }
            }
        }
        (found_x, found_y)
    }

    /// The width of lines: one pixel as in C, but wider above 48 pixels a tile.
    const fn line_width(&self) -> i32 {
        if self.tilesize <= PREFERRED_TILE_SIZE {
            1
        } else {
            (self.tilesize + 16) / 32
        }
    }
}

/// Draws the tiles that changed, or that others reach into that did.
#[doc(alias = "game_redraw")]
pub(super) fn redraw(
    dr: &mut Drawing<'_>,
    ds: &mut DrawState,
    state: &State,
    ui: &Ui,
    is_flash: bool,
) {
    let tiles = tiles(state, ui, is_flash);
    let side = ds.size + 2;
    // Out of the picture there is nothing.
    let tile = |x: Option<usize>, y: usize| {
        let x = x.filter(|_| y < side);
        x.map_or(Tile::default(), |x| tiles[y * side + x])
    };
    let ts = ds.tilesize;
    for y in 0..side {
        for x in 0..side {
            let left = x.checked_sub(1);
            let here = [
                tile(left, y),
                tile(Some(x), y),
                tile(left, y + 1),
                tile(Some(x), y + 1),
            ];
            if ds.drawn[y * side + x] == Some(here) {
                continue;
            }
            let (at_x, at_y) = (x as i32 - 1, y as i32 - 1);
            let (px, py) = (ds.coord(at_x), ds.coord(at_y));
            dr.clip(px, py, ts, ts);
            // Those in front last.
            let [to_left, own, below_left, below] = here;
            draw_tile(dr, ds, ui, (at_x, at_y), own);
            if x > 0 {
                draw_tile(dr, ds, ui, (at_x - 1, at_y), to_left);
            }
            if y + 1 < side {
                draw_tile(dr, ds, ui, (at_x, at_y + 1), below);
            }
            if x > 0 && y + 1 < side {
                draw_tile(dr, ds, ui, (at_x - 1, at_y + 1), below_left);
            }
            dr.unclip();
            dr.update(px, py, ts, ts);
            ds.drawn[y * side + x] = Some(here);
        }
    }
}

/// What all tiles show, row by row, with those around the grid.
fn tiles(state: &State, ui: &Ui, is_flash: bool) -> Vec<Tile> {
    let size = state.clues.size;
    let side = size + 2;
    let errors = state.find_errors();
    let mut tiles = vec![Tile::default(); side * side];
    for (clue, &digit) in state.clues.numbers.iter().enumerate() {
        let (x, y) = clue_place(size, clue);
        tiles[(y + 1) as usize * side + (x + 1) as usize] = Tile {
            digit,
            is_error: errors.numbers[clue],
            kind: if state.done[clue] && !errors.numbers[clue] {
                Kind::Done
            } else {
                Kind::Outside
            },
            ..Tile::default()
        };
    }
    for (square, &digit) in state.grid.iter().enumerate() {
        let (x, y) = (square % size, square / size);
        let is_selected = ui.highlight.is_visible && ui.highlight.at == (x as i32, y as i32);
        let is_pencil = is_selected && ui.highlight.is_pencil;
        tiles[(y + 1) * side + x + 1] = Tile {
            digit,
            pencils: if digit == 0 { state.pencils[square] } else { 0 },
            kind: if state.clues.given[square] == 0 {
                Kind::Square
            } else {
                Kind::Given
            },
            background: match (is_pencil, is_selected || is_flash) {
                (true, _) if is_flash => Background::HighlightPencil,
                (true, _) => Background::Pencil,
                (false, true) => Background::Highlight,
                (false, false) => Background::Plain,
            },
            is_error: errors.squares[square],
        };
    }
    tiles
}

/// Outlines in the colour of the grid.
struct Pen {
    width: i32,
}

impl Pen {
    /// Fills a shape, and draws its edges.
    ///
    /// Wide edges are to the right and above of where thin ones are, since a tile is
    /// drawn again when one to its left or below it changes.
    fn polygon(&self, dr: &mut Drawing<'_>, corners: [(i32, i32); 4], fill: Option<Col>) {
        if self.width == 1 {
            dr.polygon(&corners, fill, Col::Grid);
            return;
        }
        if let Some(fill) = fill {
            dr.polygon(&corners, Some(fill), fill);
        }
        let width = self.width as f32;
        for (i, from) in corners.iter().enumerate() {
            let to = corners[(i + 1) % corners.len()];
            let [x1, x2] = [from.0, to.0].map(|x| x as f32 + width / 2.0);
            let [y1, y2] = [from.1, to.1].map(|y| y as f32 + 1.0 - width / 2.0);
            dr.thick_line(width, x1, y1, x2, y2, Col::Grid);
        }
    }
}

fn draw_tile(dr: &mut Drawing<'_>, ds: &DrawState, ui: &Ui, at: (i32, i32), tile: Tile) {
    let ts = ds.tilesize;
    let pen = Pen {
        width: ds.line_width(),
    };
    let (mut x, mut y) = (ds.coord(at.0), ds.coord(at.1));
    let is_highlight = matches!(
        tile.background,
        Background::Highlight | Background::HighlightPencil
    );
    let colour = |plain| if is_highlight { Col::Highlight } else { plain };

    if ui.is_3d && tile.kind.is_in_grid() && tile.digit > 0 {
        let (lean_x, lean_y) = ds.lean(tile.digit);
        let up = |(x, y): (i32, i32)| (x + lean_x, y - lean_y);
        let bottom_left = (x, y + ts - 1);
        for (corner, side) in [
            ((x, y - 1), Col::LeftSide),
            ((x + ts, y + ts - 1), Col::FrontSide),
        ] {
            let corners = [corner, bottom_left, up(bottom_left), up(corner)];
            pen.polygon(dr, corners, Some(colour(side)));
        }
        // The rest is on the top.
        (x, y) = up((x, y));
    }

    dr.rect(x, y, ts, ts, colour(Col::Background));
    if matches!(
        tile.background,
        Background::Pencil | Background::HighlightPencil
    ) {
        let corner = [(x, y), (x + ts / 2, y), (x, y + ts / 2)];
        dr.polygon(&corner, Some(Col::Highlight), Col::Highlight);
    }
    if tile.kind.is_in_grid() {
        let (right, bottom) = (x + ts, y + ts - 1);
        pen.polygon(
            dr,
            [(x, y - 1), (right, y - 1), (right, bottom), (x, bottom)],
            None,
        );
    }

    if tile.digit > 0 {
        let (font_size, colour) = match tile.kind {
            Kind::Outside => (ts * 2 / 5, Col::Clue),
            Kind::Done => (ts * 2 / 5, Col::Done),
            Kind::Given => (ts / 2, Col::Clue),
            Kind::Square => (ts / 2, Col::User),
        };
        let colour = if tile.is_error { Col::Error } else { colour };
        draw_digit(dr, (x + ts / 2, y + ts / 2), font_size, colour, tile.digit);
    } else if tile.pencils != 0 {
        // Towers can cover the left and the bottom.
        let (left, bottom) = if ui.is_3d {
            ds.lean(ds.size as Digit)
        } else {
            (0, 0)
        };
        let area = (ts - left, ts - bottom);
        draw_pencils(dr, (x + left, y), area, tile.pencils);
    }
}

fn draw_digit(dr: &mut Drawing<'_>, (x, y): (i32, i32), size: i32, colour: Col, digit: Digit) {
    let text = digit.to_string();
    dr.text(x, y, FontType::Variable, size, Align::CENTRE, colour, &text);
}

/// Draws pencil marks as large as fits, in rows.
fn draw_pencils(
    dr: &mut Drawing<'_>,
    (left, top): (i32, i32),
    (width, height): (i32, i32),
    pencils: u16,
) {
    let count = pencils.count_ones() as i32;
    let rows = |columns: i32| ((count + columns - 1) / columns).max(2);
    let mut best = (0.0, 3);
    for columns in 3..count.max(4) {
        let size = (width as f32 / columns as f32).min(height as f32 / rows(columns) as f32);
        if size > best.0 {
            best = (size, columns);
        }
    }
    let columns = best.1;
    let rows = rows(columns);

    // In whole pixels, so that they are at equal distances.
    let size = (width / columns).min(height / rows);
    let left = left + (width - size * columns) / 2;
    let top = top + (height - size * rows) / 2;
    let digits = (1..u16::BITS as Digit).filter(|digit| pencils & 1 << digit != 0);
    for (digit, i) in digits.zip(0..) {
        let (column, row) = (i % columns, i / columns);
        let x = left + size * (2 * column + 1) / 2;
        let y = top + size * (2 * row + 1) / 2;
        draw_digit(dr, (x, y), size, Col::Pencil, digit);
    }
}
