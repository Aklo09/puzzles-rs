//! Port of third_party/puzzles-c/netslide.c (upstream 616da16).
//!
//! A cross between Net and Sixteen: slide rows and columns, whose tiles
//! leave at one end and come back at the other, until every tile is
//! connected to the one in the centre. The arrows around the grid make the
//! moves, by mouse (the right button reverses them) or with a cursor that
//! walks round them. The centre row and column have no arrows. Solve jumps
//! to the network the puzzle was made from, which only a generated puzzle
//! knows.
//!
//! C draws lines one pixel wide at every tile size. Here they get wider with
//! the tile, as in C's Net; up to 48 pixels a tile the drawing is C's.

use std::fmt::Write as _;

use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::Drawing;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::{border_position, border_square, border_step, env_bool};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atof, atoi, format_g, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;
use puzzles_core::sorted_set::SortedSet;

const PREFERRED_TILE_SIZE: i32 = 48;
/// Seconds a slide takes.
const ANIM_TIME: f32 = 0.13;
/// Seconds per frame of the completion flash.
const FLASH_FRAME: f32 = 0.07;

puzzles_core::palette! {
    /// Netslide's colours.
    ///
    /// C has only the first nine. It draws the cursor in the colour of
    /// powered wires, and the outlines and the box in the centre in that of
    /// unpowered ones, where a dark theme loses the powered wires between
    /// their outlines.
    pub enum Col {
        Background => Role(Background),
        /// A tile's background in every other frame of the flash.
        Flashing => Derived(Background, Shade(0.75)),
        /// The lines between tiles.
        Border => Derived(Background, Shade(0.5)),
        /// A wire that isn't connected to the centre, and the end of any
        /// wire that reaches a tile it isn't connected to.
        Wire => Role(Ink),
        /// The box on an endpoint that isn't connected to the centre.
        Endpoint => Specific("endpoint"),
        /// A wire or an endpoint that is connected to the centre.
        Powered => Specific("powered"),
        /// A barrier between two tiles.
        Barrier => Specific("barrier"),
        /// An arrow (C's `COL_LOWLIGHT`, which has no other use).
        Arrow => Derived(Background, Shade(0.8)),
        /// The outline of every arrow (C's `COL_TEXT`; there is no text).
        ArrowOutline => Role(Ink),
        /// The arrow under the cursor (C's `COL_POWERED`).
        CursorArrow => Role(Cursor),
        /// The outline of a powered wire (C's `COL_WIRE`).
        PoweredOutline => Specific("powered_outline"),
        /// The outline of a barrier (C's `COL_WIRE`).
        BarrierOutline => Specific("barrier_outline"),
        /// The outline of the boxes on endpoints and in the centre (C's
        /// `COL_WIRE`).
        BoxOutline => Specific("box_outline"),
        /// The box in the centre, where the power comes from (C's
        /// `COL_WIRE`).
        Centre => Role(Ink),
    }
}

/// One of the four directions a wire can leave a tile in.
///
/// Sorted as C's direction bits are; anticlockwise, from the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Dir {
    Right,
    Up,
    Left,
    Down,
}

impl Dir {
    const ALL: [Self; 4] = [Self::Right, Self::Up, Self::Left, Self::Down];

    /// Its bit in a [`Dirs`], as in descriptions.
    const fn bit(self) -> u8 {
        1 << self as u8
    }

    #[doc(alias = "A")]
    const fn anticlockwise(self) -> Self {
        match self {
            Self::Right => Self::Up,
            Self::Up => Self::Left,
            Self::Left => Self::Down,
            Self::Down => Self::Right,
        }
    }

    #[doc(alias = "F")]
    const fn opposite(self) -> Self {
        self.anticlockwise().anticlockwise()
    }

    #[doc(alias = "C")]
    const fn clockwise(self) -> Self {
        self.opposite().anticlockwise()
    }

    /// One step in this direction (C's `X` and `Y`).
    const fn delta(self) -> (i32, i32) {
        match self {
            Self::Right => (1, 0),
            Self::Up => (0, -1),
            Self::Left => (-1, 0),
            Self::Down => (0, 1),
        }
    }
}

/// A set of directions: the wires of a tile, or the barriers around it.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Dirs(u8);

impl Dirs {
    const fn has(self, dir: Dir) -> bool {
        self.0 & dir.bit() != 0
    }

    const fn add(&mut self, dir: Dir) {
        self.0 |= dir.bit();
    }

    #[doc(alias = "COUNT")]
    const fn len(self) -> u32 {
        self.0.count_ones()
    }

    /// The set a hex digit in a description or a solution stands for.
    fn from_hex(digit: u8) -> Option<Self> {
        char::from(digit).to_digit(16).map(|bits| Self(bits as u8))
    }

    fn to_hex(self) -> char {
        char::from(b"0123456789abcdef"[usize::from(self.0 & 0xF)])
    }
}

/// A square of the grid, or one next to it.
type Square = (i32, i32);

/// One step off a square: a wire, or a place for a barrier.
///
/// Sorted by column, then row, then direction, as C's `xyd_cmp`: the
/// generator picks from sorted lists.
#[doc(alias = "xyd")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Edge {
    x: i32,
    y: i32,
    dir: Dir,
}

impl Edge {
    const fn new((x, y): Square, dir: Dir) -> Self {
        Self { x, y, dir }
    }
}

/// The size of the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Size {
    w: i32,
    h: i32,
}

impl Size {
    fn area(self) -> usize {
        self.w as usize * self.h as usize
    }

    fn index(self, (x, y): Square) -> usize {
        y as usize * self.w as usize + x as usize
    }

    fn contains(self, (x, y): Square) -> bool {
        (0..self.w).contains(&x) && (0..self.h).contains(&y)
    }

    /// Where the power comes from. Its row and column don't slide.
    const fn centre(self) -> Square {
        (self.w / 2, self.h / 2)
    }

    /// The neighbour in a direction, round the edge if there is none.
    #[doc(alias = "OFFSET")]
    fn neighbour(self, square: Square, dir: Dir) -> Square {
        let (x, y) = beside(square, dir);
        (x.rem_euclid(self.w), y.rem_euclid(self.h))
    }

    /// The squares row by row.
    fn rows(self) -> impl Iterator<Item = Square> {
        (0..self.h).flat_map(move |y| (0..self.w).map(move |x| (x, y)))
    }

    /// The squares column by column.
    fn columns(self) -> impl Iterator<Item = Square> {
        (0..self.w).flat_map(move |x| (0..self.h).map(move |y| (x, y)))
    }
}

/// The square next to another, which may be outside the grid.
const fn beside((x, y): Square, dir: Dir) -> Square {
    let (dx, dy) = dir.delta();
    (x + dx, y + dy)
}

/// Netslide's parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Width in tiles, at least 2.
    pub w: i32,
    /// Height in tiles, at least 2.
    pub h: i32,
    /// Whether wires may connect round the edges.
    pub wrapping: bool,
    /// The share of the places between unconnected tiles that get a
    /// barrier, from 0 to 1.
    pub barrier_probability: f32,
    /// How many random slides shuffle the grid, shown to the player as a
    /// target. 0 for a number that depends on the size, and no target.
    pub movetarget: i32,
}

impl Params {
    const fn size(&self) -> Size {
        Size {
            w: self.w,
            h: self.h,
        }
    }
}

/// A row or column, by its index from the top or left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// A row.
    Row(i32),
    /// A column.
    Column(i32),
}

impl Line {
    const fn contains(self, (x, y): Square) -> bool {
        match self {
            Self::Row(row) => y == row,
            Self::Column(column) => x == column,
        }
    }
}

/// A move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// Slide a line round: `R<y>,<by>` or `C<x>,<by>`.
    Slide {
        /// The line.
        line: Line,
        /// How far, in squares: left or up if positive, right or down if
        /// negative.
        by: i32,
    },
    /// Jump to a solution: `S` and a hex digit for each tile, row by row.
    /// The digits are those of a description.
    Solve(Vec<u8>),
}

/// A position.
#[derive(Clone, Debug)]
pub struct State {
    size: Size,
    movetarget: i32,
    /// Per square, the wires of its tile.
    tiles: Vec<Dirs>,
    /// Per square, its sides with a barrier. Both squares beside a barrier
    /// have it.
    barriers: Vec<Dirs>,
    /// Per square, its corners where barriers meet. A direction stands for
    /// the corner between it and the next one anticlockwise.
    corners: Vec<Dirs>,
    /// The move count when the puzzle was completed; 0 until then.
    completed: i32,
    /// Solve was used (no completion flash).
    used_solve: bool,
    move_count: i32,
    /// The last slide, for the animation. Solve leaves it as it was.
    last_move: Option<(Line, i32)>,
}

impl State {
    /// Whether C accepts a slide of `line` by `by` squares.
    fn allows(&self, line: Line, by: i32) -> bool {
        let (index, lines, len) = match line {
            Line::Row(y) => (y, self.size.h, self.size.w),
            Line::Column(x) => (x, self.size.w, self.size.h),
        };
        (0..lines).contains(&index) && (-len..=len).contains(&by) && by != 0
    }

    /// Which tiles are connected to the centre.
    ///
    /// Tiles in the line `moving` never are, except the centre itself, so
    /// that power doesn't jump across a line on the move.
    #[doc(alias = "compute_active")]
    fn powered(&self, moving: Option<Line>) -> Vec<bool> {
        let centre = self.size.centre();
        let mut powered = vec![false; self.size.area()];
        powered[self.size.index(centre)] = true;
        let mut todo = vec![centre];
        while let Some(square) = todo.pop() {
            let i = self.size.index(square);
            for dir in Dir::ALL {
                let next = self.size.neighbour(square, dir);
                let n = self.size.index(next);
                if !moving.is_some_and(|line| line.contains(next))
                    && self.tiles[i].has(dir)
                    && self.tiles[n].has(dir.opposite())
                    && !self.barriers[i].has(dir)
                    && !powered[n]
                {
                    powered[n] = true;
                    todo.push(next);
                }
            }
        }
        powered
    }

    /// Finds the corners where barriers meet, so that they are drawn
    /// joined up.
    fn join_barriers(&mut self) {
        let size = self.size;
        for square in size.rows() {
            for dir in Dir::ALL {
                let next = dir.anticlockwise();
                let barriers = self.barriers[size.index(square)];
                if !barriers.has(dir) {
                    continue;
                }
                let along = |to: Square| size.contains(to).then(|| size.index(to));
                let ahead = along(beside(square, dir));
                let aside = along(beside(square, next));
                let is_corner = barriers.has(next)
                    || ahead.is_some_and(|i| self.barriers[i].has(next))
                    || aside.is_some_and(|i| self.barriers[i].has(dir));
                if !is_corner {
                    continue;
                }
                // The same corner, seen from the four squares around it.
                self.corners[size.index(square)].add(dir);
                if let Some(i) = ahead {
                    self.corners[i].add(dir.anticlockwise());
                }
                if let Some(i) = aside {
                    self.corners[i].add(dir.clockwise());
                }
                if let Some(i) = along(beside(beside(square, dir), next)) {
                    self.corners[i].add(dir.opposite());
                }
            }
        }
    }
}

/// The keyboard cursor, which walks round the arrows.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    /// Its square outside the grid, always one with an arrow.
    cursor: Square,
    visible: bool,
}

/// How a tile looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    wires: Dirs,
    powered: bool,
    flashing: bool,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    started: bool,
    tilesize: i32,
    /// Per square, the tile last drawn there, or `None` if it must be drawn
    /// again (never drawn, or in the line that slid last).
    tiles: Vec<Option<Look>>,
    /// Where the cursor was drawn.
    cursor: Option<Square>,
}

impl DrawState {
    /// The left or top edge of a square. The border is one tile wide.
    const fn coord(&self, x: i32) -> i32 {
        self.tilesize + self.tilesize * x
    }

    const fn origin(&self, (x, y): Square) -> (i32, i32) {
        (self.coord(x), self.coord(y))
    }

    /// The column or row a pixel is in; from the one before the border on.
    ///
    /// The same as C's at every tile size, however wide the lines are.
    const fn square_at(&self, x: i32) -> i32 {
        let ts = self.tilesize;
        (x - (ts + 1) + 2 * ts) / ts - 2
    }

    /// The width in pixels of the lines between tiles, which are part of the
    /// tile to the right or below, and the unit for wires and barriers.
    ///
    /// 1 up to 48 pixels a tile, as C's `TILE_BORDER` always is, and one more
    /// for every 48 pixels after that, as Net's `LINE_THICK`.
    #[doc(alias("TILE_BORDER", "LINE_THICK"))]
    const fn line(&self) -> i32 {
        if self.tilesize <= 48 {
            1
        } else {
            (self.tilesize + 47) / 48
        }
    }
}

/// The Netslide puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Netslide;

/// Slides a line round by `by` squares: left or up if positive.
///
/// C carries only the first tile over and shifts the others one by one, so
/// a slide by a divisor of the length (from a hand-edited file) repeats some
/// tiles and loses others.
#[doc(alias("slide_row_int", "slide_col_int"))]
fn slide(size: Size, tiles: &mut [Dirs], line: Line, by: i32) {
    let len = match line {
        Line::Row(_) => size.w,
        Line::Column(_) => size.h,
    };
    let index = |i: i32| match line {
        Line::Row(y) => size.index((i, y)),
        Line::Column(x) => size.index((x, i)),
    };
    let mut to = if by > 0 { by - 1 } else { len + by };
    let first = tiles[index(to)];
    for _ in 1..len {
        let from = (to + by).rem_euclid(len);
        tiles[index(to)] = tiles[index(from)];
        to = from;
    }
    tiles[index(to)] = first;
}

/// Builds a network of wires that connects every tile to the centre without
/// a loop or a tile with four wires.
///
/// It grows from the centre by random steps into empty tiles. That always
/// reaches every tile: tiles cut off by ones with three wires would be
/// surrounded by a loop of them.
// C: netslide.c, new_game_desc(), first part
fn random_network(params: &Params, rng: &mut RandomState) -> Vec<Dirs> {
    let size = params.size();
    let mut tiles = vec![Dirs::default(); size.area()];
    let mut possibilities = SortedSet::new();

    // The first step never goes round the edge.
    let centre = size.centre();
    for dir in Dir::ALL {
        if size.contains(beside(centre, dir)) {
            possibilities.find_or_insert(Edge::new(centre, dir));
        }
    }

    while !possibilities.is_empty() {
        let pick = rng.upto(possibilities.len() as u32) as usize;
        let Edge { x, y, dir } = possibilities.remove_index(pick);
        let from = (x, y);
        let to = size.neighbour(from, dir);
        tiles[size.index(from)].add(dir);
        tiles[size.index(to)].add(dir.opposite());

        // A tile with three wires doesn't get a fourth.
        let wires = tiles[size.index(from)];
        if wires.len() == 3
            && let Some(last) = Dir::ALL.into_iter().find(|&d| !wires.has(d))
        {
            possibilities.remove_item(&Edge::new(from, last));
        }

        // Nothing else may lead to the new tile: that would make a loop.
        for d in Dir::ALL {
            possibilities.remove_item(&Edge::new(size.neighbour(to, d), d.opposite()));
        }

        for d in Dir::ALL {
            let next = size.neighbour(to, d);
            if d != dir.opposite()
                && (params.wrapping || size.contains(beside(to, d)))
                && tiles[size.index(next)] == Dirs::default()
            {
                possibilities.find_or_insert(Edge::new(to, d));
            }
        }
    }
    tiles
}

/// Shuffles the tiles by random slides of one square.
///
/// A slide that undoes the last one, or repeats it so often that going the
/// other way would be shorter, is drawn again.
// C: netslide.c, new_game_desc(), second part
fn shuffle(params: &Params, tiles: &mut [Dirs], rng: &mut RandomState) {
    let size = params.size();
    let (cx, cy) = size.centre();
    let moves = if params.movetarget == 0 {
        i64::from(size.w - 1) * i64::from(size.h - 1) * 2
    } else {
        i64::from(params.movetarget)
    };

    // The last slide and how often it came in a row.
    let mut last: Option<(Line, i32, i32)> = None;
    for _ in 0..moves {
        let (line, by, repeats) = loop {
            // Up, right, down, left. The centre's lines are left out.
            let dir = rng.upto(4) as i32;
            let (line, by, len) = if dir % 2 == 0 {
                let x = rng.upto(size.w as u32 - 1) as i32;
                let x = if x >= cx { x + 1 } else { x };
                (Line::Column(x), 1 - dir, size.h)
            } else {
                let y = rng.upto(size.h as u32 - 1) as i32;
                let y = if y >= cy { y + 1 } else { y };
                (Line::Row(y), 2 - dir, size.w)
            };
            match last {
                Some((l, b, _)) if l == line && b == -by => {}
                Some((l, _, repeats)) if l == line => {
                    if (repeats + 1) * 2 <= len {
                        break (line, by, repeats + 1);
                    }
                }
                _ => break (line, by, 1),
            }
        };
        slide(size, tiles, line, by);
        last = Some((line, by, repeats));
    }
}

/// The places in a network where a barrier wouldn't cut a wire.
///
/// Each is a step right or down.
fn barrier_places(params: &Params, network: &[Dirs]) -> SortedSet<Edge> {
    let size = params.size();
    let mut places = SortedSet::new();
    for square in size.columns() {
        for dir in [Dir::Right, Dir::Down] {
            if !network[size.index(square)].has(dir)
                && (params.wrapping || size.contains(beside(square, dir)))
            {
                places.find_or_insert(Edge::new(square, dir));
            }
        }
    }
    places
}

/// Puts barriers in a random share of `places`. Returns, per square, its
/// sides with a barrier.
// C: netslide.c, new_game_desc(), third part
fn random_barriers(
    params: &Params,
    mut places: SortedSet<Edge>,
    rng: &mut RandomState,
) -> Vec<Dirs> {
    let mut barriers = vec![Dirs::default(); params.size().area()];
    let count = (params.barrier_probability * places.len() as f32) as i32;
    for _ in 0..count {
        if places.is_empty() {
            break; // `places.len()` rounded up; C asserts
        }
        let pick = rng.upto(places.len() as u32) as usize;
        let Edge { x, y, dir } = places.remove_index(pick);
        add_barrier(params.size(), &mut barriers, (x, y), dir);
    }
    barriers
}

/// Adds a barrier on one side of a square, and so on the other side of its
/// neighbour, round the edge if need be.
fn add_barrier(size: Size, barriers: &mut [Dirs], square: Square, dir: Dir) {
    barriers[size.index(square)].add(dir);
    barriers[size.index(size.neighbour(square, dir))].add(dir.opposite());
}

/// Reads a solution: a hex digit for each of `area` tiles. Returns their
/// wires as bits.
fn parse_solution(digits: &[u8], area: usize) -> Option<Vec<u8>> {
    if digits.len() != area {
        return None;
    }
    digits
        .iter()
        .map(|&digit| Dirs::from_hex(digit).map(|wires| wires.0))
        .collect()
}

impl Game for Netslide {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Netslide";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const WANTS_STATUSBAR: bool = true;

    fn default_params() -> Params {
        Params {
            w: 3,
            h: 3,
            wrapping: false,
            barrier_probability: 1.0,
            movetarget: 0,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for size in [3, 4, 5] {
            for (level, wrapping, barrier_probability) in [
                ("easy", false, 1.0),
                ("medium", false, 0.0),
                ("hard", true, 0.0),
            ] {
                menu.add_preset(
                    format!("{size}x{size} {level}"),
                    Params {
                        w: size,
                        h: size,
                        wrapping,
                        barrier_probability,
                        movetarget: 0,
                    },
                );
            }
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let s = s.as_bytes();
        let w = atoi(s);
        *params = Params {
            w,
            h: w,
            wrapping: false,
            barrier_probability: 0.0,
            movetarget: 0,
        };
        let Some(mut s) = skip_digits(s).strip_prefix(b"x") else {
            return;
        };
        params.h = atoi(s);
        s = skip_digits(s);
        if let Some(rest) = s.strip_prefix(b"w") {
            params.wrapping = true;
            s = rest;
        }
        if let Some(rest) = s.strip_prefix(b"b") {
            params.barrier_probability = atof(rest) as f32;
            let end = rest
                .iter()
                .position(|b| !b.is_ascii_digit() && *b != b'.')
                .unwrap_or(rest.len());
            s = &rest[end..];
        }
        if let Some(rest) = s.strip_prefix(b"m") {
            params.movetarget = atoi(rest);
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut out = format!("{}x{}", params.w, params.h);
        if params.wrapping {
            out.push('w');
        }
        if full && params.barrier_probability != 0.0 {
            out.push('b');
            out += &format_g(params.barrier_probability.into());
        }
        // Always included: the target is shown to the player.
        if params.movetarget != 0 {
            let _ = write!(out, "m{}", params.movetarget);
        }
        out
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::boolean("Walls wrap around", params.wrapping),
            ConfigItem::string(
                "Barrier probability",
                format_g(params.barrier_probability.into()),
            ),
            ConfigItem::string("Number of shuffling moves", params.movetarget.to_string()),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        use ConfigValue::{Bool, String};
        let values: Vec<_> = config.iter().map(|item| &item.value).collect();
        let [
            String(w),
            String(h),
            Bool(wrapping),
            String(barrier_probability),
            String(movetarget),
        ] = values[..]
        else {
            return Err(GameError::new("Unexpected configuration fields"));
        };
        Ok(Params {
            w: atoi(w.as_bytes()),
            h: atoi(h.as_bytes()),
            wrapping: *wrapping,
            barrier_probability: atof(barrier_probability.as_bytes()) as f32,
            movetarget: atoi(movetarget.as_bytes()),
        })
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        let error = if params.w <= 1 || params.h <= 1 {
            "Width and height must both be greater than one"
        } else if params.w > i32::MAX / params.h {
            "Width times height must not be unreasonably large"
        } else if params.barrier_probability < 0.0 {
            "Barrier probability may not be negative"
        } else if params.barrier_probability > 1.0 {
            "Barrier probability may not be greater than 1"
        } else if params.movetarget < 0 {
            "Number of shuffling moves may not be negative"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    // C: netslide.c, new_game_desc()
    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let mut tiles = random_network(params, rng);
        let places = barrier_places(params, &tiles);
        let mut aux = String::new();
        Self::encode_move(&Move::Solve(tiles.iter().map(|t| t.0).collect()), &mut aux);

        // The barriers come last, so that the same seed with another
        // barrier probability gives the same tiles.
        shuffle(params, &mut tiles, rng);
        let barriers = random_barriers(params, places, rng);

        // Per tile, its wires as a hex digit, `v` for a barrier on its right
        // and `h` for one below it.
        let size = params.size();
        let mut desc = String::with_capacity(size.area() * 3);
        for square in size.rows() {
            let i = size.index(square);
            desc.push(tiles[i].to_hex());
            for (dir, letter) in [(Dir::Right, 'v'), (Dir::Down, 'h')] {
                if barriers[i].has(dir) && (params.wrapping || size.contains(beside(square, dir))) {
                    desc.push(letter);
                }
            }
        }
        NewDesc {
            aux: Some(aux),
            ..NewDesc::new(desc)
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let mut rest = desc.as_bytes();
        for _ in 0..params.size().area() {
            let Some((digit, after)) = rest.split_first() else {
                return Err(GameError::new("Game description shorter than expected"));
            };
            if !digit.is_ascii_hexdigit() {
                return Err(GameError::new(
                    "Game description contained unexpected character",
                ));
            }
            let barriers = after.iter().take_while(|c| matches!(c, b'h' | b'v'));
            rest = &after[barriers.count()..];
        }
        if rest.is_empty() {
            Ok(())
        } else {
            Err(GameError::new("Game description longer than expected"))
        }
    }

    // C: netslide.c, new_game()
    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let size = params.size();
        let mut tiles = Vec::with_capacity(size.area());
        let mut barriers = vec![Dirs::default(); size.area()];
        let mut squares = size.rows();
        let mut square = (0, 0);
        for c in desc.bytes() {
            match c {
                b'v' => add_barrier(size, &mut barriers, square, Dir::Right),
                b'h' => add_barrier(size, &mut barriers, square, Dir::Down),
                digit => {
                    square = squares.next().unwrap_or(square);
                    tiles.push(Dirs::from_hex(digit).unwrap_or_default());
                }
            }
        }
        // Without wrapping, there are barriers all round the grid.
        if !params.wrapping {
            for square in size.rows() {
                for dir in Dir::ALL {
                    if !size.contains(beside(square, dir)) {
                        barriers[size.index(square)].add(dir);
                    }
                }
            }
        }
        let mut state = State {
            size,
            movetarget: params.movetarget,
            tiles,
            barriers,
            corners: vec![Dirs::default(); size.area()],
            completed: 0,
            used_solve: false,
            move_count: 0,
            last_move: None,
        };
        state.join_barriers();
        state
    }

    fn solve(original: &State, _current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        // A damaged save file can hold any aux data. C asserts on it.
        aux.and_then(|aux| aux.as_bytes().strip_prefix(b"S"))
            .and_then(|digits| parse_solution(digits, original.size.area()))
            .map(Move::Solve)
            .ok_or_else(|| GameError::new("Solution not known for this puzzle"))
    }

    fn status(state: &State) -> GameStatus {
        if state.completed != 0 {
            GameStatus::Won
        } else {
            GameStatus::Ongoing
        }
    }

    fn new_ui(_state: Option<&State>) -> Ui {
        Ui {
            cursor: (0, -1),
            visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
        }
    }

    fn current_key_label(ui: &Ui, _state: &State, button: Button) -> Option<&'static str> {
        let select = matches!(
            button.kind,
            ButtonKind::Cursor(CursorKey::Select | CursorKey::Select2)
        );
        (select && button.mods.is_empty() && ui.visible).then_some("Slide")
    }

    // C: netslide.c, interpret_move()
    fn interpret_move(
        state: &State,
        ui: &mut Ui,
        ds: &DrawState,
        x: i32,
        y: i32,
        button: Button,
    ) -> MoveResult<Move> {
        let Size { w, h } = state.size;
        let centre = state.size.centre();
        let (cx, cy) = match button.kind {
            ButtonKind::Cursor(CursorKey::Select | CursorKey::Select2) => {
                if !ui.visible {
                    ui.visible = true;
                    return MoveResult::UiUpdate;
                }
                ui.cursor
            }
            ButtonKind::Cursor(key) => {
                let step = border_step(w, h, ui.cursor, key);
                if step != 0
                    && let Some(mut position) = border_position(w, h, ui.cursor)
                {
                    // Past the ends of the centre's lines, which have no
                    // arrow.
                    loop {
                        position += step;
                        ui.cursor = border_square(w, h, position);
                        if ui.cursor.0 != centre.0 && ui.cursor.1 != centre.1 {
                            break;
                        }
                    }
                }
                ui.visible = true;
                return MoveResult::UiUpdate;
            }
            ButtonKind::Mouse(MouseButton::Left | MouseButton::Right, MouseAction::Press) => {
                ui.visible = false;
                (ds.square_at(x), ds.square_at(y))
            }
            _ => return MoveResult::Unused,
        };

        // An arrow slides its line towards itself.
        let (line, by) = if (0..h).contains(&cy) && cy != centre.1 {
            let by = match cx {
                -1 => 1,
                _ if cx == w => -1,
                _ => return MoveResult::Unused,
            };
            (Line::Row(cy), by)
        } else if (0..w).contains(&cx) && cx != centre.0 {
            let by = match cy {
                -1 => 1,
                _ if cy == h => -1,
                _ => return MoveResult::Unused,
            };
            (Line::Column(cx), by)
        } else {
            return MoveResult::Unused;
        };
        let reverse = matches!(button.kind, ButtonKind::Mouse(MouseButton::Right, _));
        MoveResult::Move(Move::Slide {
            line,
            by: if reverse { -by } else { by },
        })
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        match mv {
            Move::Solve(tiles) => {
                if tiles.len() != from.size.area() {
                    return None;
                }
                state.tiles = tiles.iter().map(|&wires| Dirs(wires & 0xF)).collect();
                state.used_solve = true;
                state.completed = 1;
                state.move_count = 1;
            }
            &Move::Slide { line, by } => {
                if !from.allows(line, by) {
                    return None;
                }
                slide(state.size, &mut state.tiles, line, by);
                state.move_count += 1;
                state.last_move = Some((line, by));
                if state.completed == 0 && state.powered(None).iter().all(|&p| p) {
                    state.completed = state.move_count;
                }
            }
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        match mv {
            Move::Slide { line, by } => {
                let (letter, index) = match line {
                    Line::Row(y) => ('R', y),
                    Line::Column(x) => ('C', x),
                };
                let _ = write!(out, "{letter}{index},{by}");
            }
            Move::Solve(tiles) => {
                out.push('S');
                out.extend(tiles.iter().map(|&wires| Dirs(wires).to_hex()));
            }
        }
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        // As C's execute_move: `sscanf("%d,%d")` after the letter (trailing
        // text ignored), within its ranges, or a solution of the exact
        // length.
        let (letter, rest) = text.as_bytes().split_first().ok_or(MoveParseError)?;
        if *letter == b'S' {
            return parse_solution(rest, state.size.area())
                .map(Move::Solve)
                .ok_or(MoveParseError);
        }
        let (index, rest) = scan_int(rest).ok_or(MoveParseError)?;
        let rest = rest.strip_prefix(b",").ok_or(MoveParseError)?;
        let (by, _) = scan_int(rest).ok_or(MoveParseError)?;
        let line = match letter {
            b'R' => Line::Row(index),
            b'C' => Line::Column(index),
            _ => return Err(MoveParseError),
        };
        if state.allows(line, by) {
            Ok(Move::Slide { line, by })
        } else {
            Err(MoveParseError)
        }
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        // As in C at every tile size: wider lines reach into the border.
        let pixels = |tiles: i32| tilesize * 2 + tilesize * tiles + 1;
        (pixels(params.w), pixels(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState {
            started: false,
            tilesize: 0,
            tiles: vec![None; state.size.area()],
            cursor: None,
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
    }

    // C: netslide.c, game_redraw()
    fn redraw(
        dr: &mut Drawing<'_>,
        ds: &mut DrawState,
        old: Option<&State>,
        state: &State,
        _dir: i32,
        ui: &Ui,
        anim_time: f32,
        flash_time: f32,
    ) {
        let size = state.size;
        let ts = ds.tilesize;
        if !ds.started {
            ds.started = true;
            draw_surround(dr, ds, state);
        }

        let cursor = ui.visible.then_some(ui.cursor);
        if cursor != ds.cursor {
            draw_arrow_at(dr, ds, size, cursor, Col::CursorArrow);
            draw_arrow_at(dr, ds, size, ds.cursor, Col::Arrow);
            ds.cursor = cursor;
        }

        // An undo runs the animation of the move it undoes backwards.
        let undone = old.filter(|old| old.move_count > state.move_count);
        let (state, anim_time) = match undone {
            Some(undone) => (undone, ANIM_TIME - anim_time),
            None => (state, anim_time),
        };

        // How far the line that slid last is from its place, in tiles.
        let sliding = state
            .last_move
            .filter(|_| old.is_some() && anim_time < ANIM_TIME)
            .map(|(line, by)| (line, (1.0 - anim_time / ANIM_TIME) * by as f32))
            .filter(|&(_, shift)| shift != 0.0);
        let powered = state.powered(sliding.map(|(line, _)| line));
        let frame = (flash_time > 0.0).then(|| (flash_time / FLASH_FRAME) as i32);

        dr.clip(
            ds.coord(0),
            ds.coord(0),
            ts * size.w + ds.line(),
            ts * size.h + ds.line(),
        );
        for square in size.columns() {
            let i = size.index(square);
            let look = Look {
                wires: state.tiles[i],
                powered: powered[i],
                flashing: frame.is_some_and(|frame| flashes(size, square, frame)),
            };
            let slid_last = state
                .last_move
                .is_some_and(|(line, _)| line.contains(square));
            if ds.tiles[i] == Some(look) && !slid_last {
                continue;
            }

            let shift = match sliding {
                Some((line @ Line::Row(_), by)) if line.contains(square) => (by, 0.0),
                Some((line @ Line::Column(_), by)) if line.contains(square) => (0.0, by),
                _ => (0.0, 0.0),
            };
            draw_tile(dr, ds, state, square, &powered, look, shift);
            // The tile that goes round also arrives from the other end.
            let (x, y) = square;
            let other_end = if shift.0 < 0.0 && x == 0 {
                Some((size.w, y))
            } else if shift.0 > 0.0 && x == size.w - 1 {
                Some((-1, y))
            } else if shift.1 < 0.0 && y == 0 {
                Some((x, size.h))
            } else if shift.1 > 0.0 && y == size.h - 1 {
                Some((x, -1))
            } else {
                None
            };
            if let Some(other_end) = other_end {
                draw_tile(dr, ds, state, other_end, &powered, look, shift);
            }
            ds.tiles[i] = (!slid_last).then_some(look);
        }
        for square in size.columns() {
            draw_barriers(dr, ds, state, square);
        }
        dr.unclip();

        let connected = powered.iter().filter(|&&p| p).count();
        dr.status_bar(&status_text(state, connected));
    }

    fn anim_length(_old: &State, _new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        ANIM_TIME
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if old.completed == 0 && new.completed != 0 && !old.used_solve && !new.used_solve {
            // Long enough to reach the tile furthest from the centre.
            let Size { w, h } = new.size;
            let (cx, cy) = new.size.centre();
            let rings = (cx + 1).max(cy + 1).max(w - cx).max(h - cy);
            FLASH_FRAME * (rings + 4) as f32
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        let (x, y) = ds.origin(ui.cursor);
        ui.visible.then_some(Rect {
            x,
            y,
            w: ds.tilesize,
            h: ds.tilesize,
        })
    }
}

/// Whether a tile is dark in a frame of the completion flash, which spreads
/// from the centre: two dark frames for each tile.
fn flashes(size: Size, (x, y): Square, frame: i32) -> bool {
    let (cx, cy) = size.centre();
    let since = frame - (x - cx).abs().max((y - cy).abs());
    since == 1 || since == 3
}

/// The status bar's text for a position with `connected` tiles connected to
/// the centre.
fn status_text(state: &State, connected: usize) -> String {
    let mut text = if state.used_solve {
        format!(
            "Moves since auto-solve: {}",
            state.move_count - state.completed
        )
    } else if state.completed != 0 {
        format!("COMPLETED! Moves: {}", state.completed)
    } else {
        format!("Moves: {}", state.move_count)
    };
    if state.movetarget != 0 {
        let _ = write!(text, " (target {})", state.movetarget);
    }
    let _ = write!(text, " Active: {connected}/{}", state.size.area());
    text
}

/// Fills a rectangle given by two opposite corners, both included.
fn draw_rect_coords(dr: &mut Drawing<'_>, (x1, y1): (i32, i32), (x2, y2): (i32, i32), colour: Col) {
    dr.rect(
        x1.min(x2),
        y1.min(y2),
        (x2 - x1).abs() + 1,
        (y2 - y1).abs() + 1,
        colour,
    );
}

/// The two passes barriers are drawn in, so that no outline covers a
/// barrier.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Pass {
    Outline,
    Fill,
}

/// The width of a barrier's outline on each side.
const fn barrier_outline(ds: &DrawState) -> i32 {
    (ds.line() + 1) / 2
}

/// Draws the corner of a square between `dir` and the next direction
/// anticlockwise, where barriers meet.
fn draw_barrier_corner(dr: &mut Drawing<'_>, ds: &DrawState, square: Square, dir: Dir, pass: Pass) {
    let ((dx1, dy1), (dx2, dy2)) = (dir.delta(), dir.anticlockwise().delta());
    let (dx, dy) = (dx1 + dx2, dy1 + dy2);
    // From the outermost pixel inwards.
    let inner = ds.line() - 1;
    let far = |d: i32| if d > 0 { ds.tilesize + inner } else { 0 };
    let (x, y) = ds.origin(square);
    let (x, y) = (x + far(dx), y + far(dy));
    let mut fill = |x_len: i32, y_len: i32, colour: Col| {
        draw_rect_coords(dr, (x, y), (x - x_len * dx, y - y_len * dy), colour);
    };
    match pass {
        Pass::Outline => {
            let outer = inner + barrier_outline(ds);
            fill(outer, inner, Col::BarrierOutline);
            fill(inner, outer, Col::BarrierOutline);
        }
        Pass::Fill => fill(inner, inner, Col::Barrier),
    }
}

/// Draws the barrier on one side of a square, up to its corners.
fn draw_barrier(dr: &mut Drawing<'_>, ds: &DrawState, square: Square, dir: Dir, pass: Pass) {
    let (dx, dy) = dir.delta();
    let start = |d: i32| match d {
        1 => ds.tilesize,
        0 => ds.line(),
        _ => 0,
    };
    let len = |d: i32| {
        if d == 0 {
            ds.tilesize - ds.line()
        } else {
            ds.line()
        }
    };
    let (x, y) = ds.origin(square);
    let (x, y) = (x + start(dx), y + start(dy));
    match pass {
        Pass::Outline => {
            let by = barrier_outline(ds);
            dr.rect(
                x - by * dx,
                y - by * dy,
                len(dx),
                len(dy),
                Col::BarrierOutline,
            );
        }
        Pass::Fill => dr.rect(x, y, len(dx), len(dy), Col::Barrier),
    }
}

/// Draws the barriers around a tile, over its edges.
#[doc(alias = "draw_tile_barriers")]
fn draw_barriers(dr: &mut Drawing<'_>, ds: &DrawState, state: &State, square: Square) {
    let i = state.size.index(square);
    for pass in [Pass::Outline, Pass::Fill] {
        for dir in Dir::ALL {
            if state.corners[i].has(dir) {
                draw_barrier_corner(dr, ds, square, dir, pass);
            }
        }
        for dir in Dir::ALL {
            if state.barriers[i].has(dir) {
                draw_barrier(dr, ds, square, dir, pass);
            }
        }
    }
    update_tile(dr, ds, ds.origin(square));
}

/// Reports a tile and the lines around it as drawn.
fn update_tile(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32)) {
    let size = ds.tilesize + ds.line();
    dr.update(x, y, size, size);
}

/// Draws a wire from the middle of a tile to its edge, `side` pixels wide on
/// each side of the middle one. It starts square, so that two wires make a
/// full corner.
fn draw_wire(dr: &mut Drawing<'_>, from: (i32, i32), to: (i32, i32), side: i32, colour: Col) {
    let (dx, dy) = ((to.0 - from.0).signum(), (to.1 - from.1).signum());
    // Across the wire on both sides, and along it at the start only.
    let start = (
        from.0 - side * (dx + dy.abs()),
        from.1 - side * (dy + dx.abs()),
    );
    let end = (to.0 + side * dy.abs(), to.1 + side * dx.abs());
    draw_rect_coords(dr, start, end, colour);
}

/// Draws a tile in a square, or in one just outside the grid, shifted by
/// part of a tile.
fn draw_tile(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    state: &State,
    square: Square,
    powered: &[bool],
    look: Look,
    shift: (f32, f32),
) {
    let ts = ds.tilesize;
    let line = ds.line();
    let (left, top) = ds.origin(square);
    let bx = left + (shift.0 * ts as f32) as i32;
    let by = top + (shift.1 * ts as f32) as i32;

    dr.rect(bx, by, ts + line, ts + line, Col::Border);
    dr.rect(
        bx + line,
        by + line,
        ts - line,
        ts - line,
        if look.flashing {
            Col::Flashing
        } else {
            Col::Background
        },
    );

    // The wires, from the middle to the edges: all outlines first. Their
    // widths are given by the pixels on each side of the middle one.
    let (wire_side, outline_side) = (line - 1, 2 * line - 1);
    let middle = line as f32 + (ts - line) as f32 / 2.0 - 0.5;
    let from = (bx + middle as i32, by + middle as i32);
    let ends = Dir::ALL
        .into_iter()
        .filter(|&d| look.wires.has(d))
        .map(|d| {
            let (dx, dy) = d.delta();
            let reach = ((ts - line) as f32 - 1.0) / 2.0;
            let end = |d: i32| (middle + reach * d as f32) as i32;
            (bx + end(dx), by + end(dy))
        });
    let outline_of = |powered: bool| {
        if powered {
            Col::PoweredOutline
        } else {
            Col::Wire
        }
    };
    let outline = outline_of(look.powered);
    let wire = if look.powered {
        Col::Powered
    } else {
        Col::Wire
    };
    if line == 1 {
        for to in ends.clone() {
            for (dx, dy) in [(-1, 0), (1, 0), (0, -1), (0, 1), (0, 0)] {
                dr.line(from.0 + dx, from.1 + dy, to.0 + dx, to.1 + dy, outline);
            }
        }
        for to in ends {
            dr.line(from.0, from.1, to.0, to.1, wire);
        }
    } else {
        for to in ends.clone() {
            draw_wire(dr, from, to, outline_side, outline);
            // The outline goes on across the line, as wide as the wire. One
            // pixel lines do this by themselves, by being drawn shifted.
            let (dx, dy) = ((to.0 - from.0).signum(), (to.1 - from.1).signum());
            let end = (to.0 + line * dx, to.1 + line * dy);
            draw_wire(dr, from, end, wire_side, outline);
        }
        for to in ends {
            draw_wire(dr, from, to, wire_side, wire);
        }
    }

    // The box in the middle of the centre and of endpoints.
    let fill = if square == state.size.centre() {
        Some(Col::Centre)
    } else if look.wires.len() != 1 {
        None
    } else if look.powered {
        Some(Col::Powered)
    } else {
        Some(Col::Endpoint)
    };
    if fill.is_some() {
        let corner = |d: f32| (middle + ts as f32 * 0.24 * d) as i32;
        let points = [(1.0, 1.0), (1.0, -1.0), (-1.0, -1.0), (-1.0, 1.0)]
            .map(|(dx, dy)| (bx + corner(dx), by + corner(dy)));
        if line > 1 {
            // The polygon's own outline is always one pixel wide.
            let [(x2, y2), _, (x1, y1), _] = points;
            let extra = line - 1;
            draw_rect_coords(
                dr,
                (x1 - extra, y1 - extra),
                (x2 + extra, y2 + extra),
                Col::BoxOutline,
            );
        }
        dr.polygon(&points, fill, Col::BoxOutline);
    }

    // The neighbours' wires reach over the lines around the tile, in the
    // colour the neighbours draw them in: whichever is drawn last, the line
    // looks the same.
    for dir in Dir::ALL {
        let next = beside(square, dir);
        if !state.size.contains(next) || !state.tiles[state.size.index(next)].has(dir.opposite()) {
            continue;
        }
        let (dx, dy) = dir.delta();
        let edge = |d: i32| match d {
            1 => ts,
            0 => middle as i32,
            _ => 0,
        };
        let (px, py) = (bx + edge(dx), by + edge(dy));
        // The part of the line that a wire this wide crosses.
        let mut cross = |side: i32, colour: Col| {
            let (vx, vy) = (side * dy.abs(), side * dx.abs());
            let (along_x, along_y) = ((line - 1) * dx.abs(), (line - 1) * dy.abs());
            draw_rect_coords(
                dr,
                (px - vx, py - vy),
                (px + along_x + vx, py + along_y + vy),
                colour,
            );
        };
        if shift == (0.0, 0.0) && look.wires.has(dir) {
            // Connected: the wire goes on across the line.
            cross(outline_side, outline);
            cross(wire_side, wire);
        } else {
            cross(wire_side, outline_of(powered[state.size.index(next)]));
        }
    }
    update_tile(dr, ds, (bx, by));
}

/// Draws what never changes: the outer edge of the barriers around the grid
/// and the arrows.
fn draw_surround(dr: &mut Drawing<'_>, ds: &DrawState, state: &State) {
    use Dir::{Down, Left, Right, Up};

    let size = state.size;
    // One side of a square at the edge, as the square outside sees it. The
    // corners are the inner and the outer square's names for the same one.
    let mut outside = |square: Square, side: Dir, corners: [(Dir, Dir); 2], pass: Pass| {
        let i = size.index(square);
        let outer = beside(square, side);
        for (inner_corner, outer_corner) in corners {
            if state.corners[i].has(inner_corner) {
                draw_barrier_corner(dr, ds, outer, outer_corner, pass);
            }
        }
        if state.barriers[i].has(side) {
            draw_barrier(dr, ds, outer, side.opposite(), pass);
        }
    };
    for pass in [Pass::Outline, Pass::Fill] {
        for x in 0..size.w {
            outside((x, 0), Up, [(Up, Left), (Right, Down)], pass);
            let bottom = (x, size.h - 1);
            outside(bottom, Down, [(Down, Right), (Left, Up)], pass);
        }
        for y in 0..size.h {
            outside((0, y), Left, [(Up, Right), (Left, Down)], pass);
            let last = (size.w - 1, y);
            outside(last, Right, [(Right, Up), (Down, Left)], pass);
        }
    }

    let (cx, cy) = size.centre();
    for x in (0..size.w).filter(|&x| x != cx) {
        draw_arrow(dr, ds, size, (x, -1), Col::Arrow);
        draw_arrow(dr, ds, size, (x, size.h), Col::Arrow);
    }
    for y in (0..size.h).filter(|&y| y != cy) {
        draw_arrow(dr, ds, size, (size.w, y), Col::Arrow);
        draw_arrow(dr, ds, size, (-1, y), Col::Arrow);
    }
}

/// Draws the arrow the cursor is, or was, on.
#[doc(alias = "draw_arrow_for_cursor")]
fn draw_arrow_at(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    size: Size,
    cursor: Option<Square>,
    fill: Col,
) {
    if let Some(at) = cursor {
        draw_arrow(dr, ds, size, at, fill);
        let (x, y) = ds.origin(at);
        dr.update(x, y, ds.tilesize, ds.tilesize);
    }
}

/// Draws the arrow in a square outside the grid, pointing away from it.
fn draw_arrow(dr: &mut Drawing<'_>, ds: &DrawState, size: Size, (x, y): Square, fill: Col) {
    let ts = ds.tilesize;
    // The corner the arrow is measured from, and the direction of its base.
    let (corner, (xdx, xdy)) = if x == -1 {
        ((0, y + 1), (0, -1))
    } else if x == size.w {
        ((x, y), (0, 1))
    } else if y == -1 {
        ((x, 0), (1, 0))
    } else {
        ((x + 1, y), (-1, 0))
    };
    let (ox, oy) = ds.origin(corner);
    let (ydx, ydy) = (xdy, -xdx);
    let points = [
        (ts / 2, 3 * ts / 4), // the tip
        (3 * ts / 4, ts / 2), // right corner
        (5 * ts / 8, ts / 2), // right concave
        (5 * ts / 8, ts / 4), // bottom right
        (3 * ts / 8, ts / 4), // bottom left
        (3 * ts / 8, ts / 2), // left concave
        (ts / 4, ts / 2),     // left corner
    ]
    .map(|(along, up)| (ox + along * xdx + up * ydx, oy + along * xdy + up * ydy));
    dr.polygon(&points, Some(fill), Col::ArrowOutline);
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn params(id: &str) -> Params {
        let mut p = Netslide::default_params();
        Netslide::decode_params(&mut p, id);
        p
    }

    fn game(id: &str, desc: &str) -> State {
        Netslide::new_game(&mut GameCtx::new(), &params(id), desc)
    }

    fn play(state: &State, text: &str) -> State {
        let mv = Netslide::decode_move(state, text).expect("a valid move");
        Netslide::execute_move(&mut GameCtx::new(), state, &mv).expect("a legal move")
    }

    fn encode(mv: &Move) -> String {
        let mut s = String::new();
        Netslide::encode_move(mv, &mut s);
        s
    }

    fn tiles(state: &State) -> String {
        state.tiles.iter().map(|t| t.to_hex()).collect()
    }

    fn status(state: &State) -> String {
        let connected = state.powered(None).iter().filter(|&&p| p).count();
        status_text(state, connected)
    }

    #[test]
    fn params_parse_like_c() {
        for (s, w, h, wrapping, barrier_probability, movetarget) in [
            ("5", 5, 5, false, 0.0, 0),
            ("5x4", 5, 4, false, 0.0, 0),
            ("5x4wb0.5m12", 5, 4, true, 0.5, 12),
            ("5x4m3", 5, 4, false, 0.0, 3),
            ("5x4b.25m3", 5, 4, false, 0.25, 3),
            ("5w", 5, 5, false, 0.0, 0), // nothing is read without a height
            ("5x4b1w", 5, 4, false, 1.0, 0),
            ("", 0, 0, false, 0.0, 0),
        ] {
            let expected = Params {
                w,
                h,
                wrapping,
                barrier_probability,
                movetarget,
            };
            assert_eq!(params(s), expected, "{s:?}");
        }
        let p = params("5x4wb0.1m12");
        assert_eq!(Netslide::encode_params(&p, true), "5x4wb0.1m12");
        assert_eq!(Netslide::encode_params(&p, false), "5x4wm12");
    }

    /// "nan" passes C's checks, since it is neither below 0 nor above 1.
    #[test]
    fn a_probability_that_is_no_number_gives_no_barriers() {
        let p = params("3x3bnan");
        assert_eq!(Netslide::validate_params(&p, true), Ok(()));
        let new = Netslide::new_desc(&p, &mut RandomState::new(b"1"), false);
        assert_eq!(new.desc.len(), 9, "{}", new.desc);
    }

    #[test]
    fn networks_connect_every_tile_without_crosses() {
        for id in ["2x2", "2x2w", "3x5", "7x4w", "6x6"] {
            for seed in 0..20 {
                let p = params(id);
                let rng = &mut RandomState::new(format!("{seed}").as_bytes());
                let mut state = game(id, &"0".repeat(p.size().area()));
                state.tiles = random_network(&p, rng);
                assert!(state.powered(None).iter().all(|&on| on), "{id}#{seed}");
                assert!(state.tiles.iter().all(|t| t.len() < 4), "{id}#{seed}");
                // A tree: one wire fewer than tiles, each with two ends.
                let ends: u32 = state.tiles.iter().map(|t| t.len()).sum();
                assert_eq!(ends as usize, 2 * (p.size().area() - 1), "{id}#{seed}");
            }
        }
    }

    #[test]
    fn slides_rotate_one_line() {
        let state = game("3x2", "123456");
        assert_eq!(tiles(&play(&state, "R0,1")), "231456");
        assert_eq!(tiles(&play(&state, "R1,-1")), "123645");
        assert_eq!(tiles(&play(&state, "C2,1")), "126453");
        let back = play(&play(&state, "R0,1"), "R0,-1");
        assert_eq!(tiles(&back), tiles(&state));
        assert_eq!(back.move_count, 2);
        // By a divisor of the length, as in C: not a rotation.
        let state = game("4x2", "12345678");
        assert_eq!(tiles(&play(&state, "R0,2")), "14325678");
    }

    /// Barriers cut the power, and so does a line on the move.
    #[test]
    fn power_stops_at_barriers_and_moving_lines() {
        // Three wires across, through the centre.
        let state = game("3x3", "000154000");
        assert_eq!(status(&state), "Moves: 0 Active: 3/9");
        assert_eq!(status(&game("3x3", "0001v54000")), "Moves: 0 Active: 2/9");
        let moving = state.powered(Some(Line::Column(0)));
        assert_eq!(moving.iter().filter(|&&on| on).count(), 2);
        // Left from the centre and on round the edge, if the walls wrap.
        assert_eq!(status(&game("3x3w", "000541000")), "Moves: 0 Active: 3/9");
        assert_eq!(status(&game("3x3", "000541000")), "Moves: 0 Active: 2/9");
    }

    #[test]
    fn completing_counts_the_moves_and_flashes() {
        // A wire from the first tile round to the one below it, through the
        // centre at the bottom right, with the first row slid to the right.
        let start = game("2x2m3", "c116");
        let won = play(&start, "R0,1");
        assert_eq!(tiles(&won), "1c16");
        assert_eq!(status(&start), "Moves: 0 (target 3) Active: 2/4");
        assert_eq!(status(&won), "COMPLETED! Moves: 1 (target 3) Active: 4/4");
        assert_eq!(Netslide::status(&won), GameStatus::Won);
        let mut ui = Netslide::new_ui(None);
        assert!(Netslide::flash_length(&start, &won, 1, &mut ui) > 0.0);

        let solved = play(&start, "S1c16");
        assert_eq!(Netslide::status(&solved), GameStatus::Won);
        assert!(Netslide::flash_length(&start, &solved, 1, &mut ui).abs() < f32::EPSILON);
        let after = play(&solved, "R0,1");
        assert_eq!(
            status(&after),
            "Moves since auto-solve: 1 (target 3) Active: 2/4"
        );
    }

    #[test]
    fn descriptions_validate_like_c() {
        let p = params("2x2");
        for (desc, err) in [
            ("19aF", None),
            ("1v9hahvhF", None),
            ("19a", Some("Game description shorter than expected")),
            ("19aFh1", Some("Game description longer than expected")),
            (
                "v19aF",
                Some("Game description contained unexpected character"),
            ),
            (
                "19gF",
                Some("Game description contained unexpected character"),
            ),
        ] {
            assert_eq!(
                Netslide::validate_desc(&p, desc).err().map(|e| e.0),
                err.map(Into::into),
                "{desc:?}"
            );
        }
    }

    /// The cursor goes round the arrows and skips the centre's lines.
    #[test]
    fn the_cursor_walks_round_the_arrows() {
        use CursorKey::{Down, Left, Right, Up};
        let state = game("3x3", "000000000");
        let ds = Netslide::new_drawstate(&state);
        let mut ui = Netslide::new_ui(None);
        let mut press = |key| {
            let result = Netslide::interpret_move(&state, &mut ui, &ds, 0, 0, Button::cursor(key));
            (result, ui.cursor)
        };
        for (key, at) in [
            (Up, (0, -1)), // nothing further out
            (Right, (2, -1)),
            (Down, (3, 0)),
            (Down, (3, 2)),
            (Left, (2, 3)),
            (Left, (0, 3)),
            (Up, (-1, 2)),
            (Up, (-1, 0)),
            (Right, (0, -1)),
        ] {
            assert_eq!(press(key), (MoveResult::UiUpdate, at), "{key:?}");
        }
        let slide = Move::Slide {
            line: Line::Column(0),
            by: 1,
        };
        assert_eq!(press(CursorKey::Select).0, MoveResult::Move(slide));
    }

    #[test]
    fn moves_decode_like_c() {
        let state = game("3x2", "123456");
        for (text, canonical) in [
            ("R0,1", Some("R0,1")),
            ("R0, +1junk", Some("R0,1")),
            ("C+2,-2", Some("C2,-2")),
            ("R1,-3", Some("R1,-3")),
            ("R1,4", None),
            ("C0,3", None),
            ("C0,0", None),
            ("R2,1", None),
            ("C3,1", None),
            ("R0 ,1", None),
            ("X0,1", None),
            ("S12aBcF", Some("S12abcf")),
            ("S12abc", None),
            ("S12abcg", None),
            ("", None),
        ] {
            let decoded = Netslide::decode_move(&state, text).ok();
            assert_eq!(
                decoded.as_ref().map(encode).as_deref(),
                canonical,
                "{text:?}"
            );
        }
    }

    #[test]
    fn damaged_aux_data_is_no_solution() {
        let state = game("3x2", "123456");
        for aux in [
            None,
            Some(""),
            Some("S12345"),
            Some("S12345x"),
            Some("R0,1"),
        ] {
            assert!(Netslide::solve(&state, &state, aux).is_err(), "{aux:?}");
        }
    }

    proptest! {
        /// Untrusted text never panics, nor does drawing what it did.
        #[test]
        fn untrusted_text_never_panics(
            desc in "([0-9a-f][vh]{0,2}){12}|[0-9a-fvh]{0,20}",
            moves in prop::collection::vec("[RC][0-3],-?[0-4]|S[0-9a-f]{12}|\\PC{0,8}", 0..8),
            flash in 0.0_f32..1.0,
        ) {
            let p = params("3x4");
            prop_assume!(Netslide::validate_desc(&p, &desc).is_ok());
            let mut state = game("3x4", &desc);
            let mut ui = Netslide::new_ui(None);
            ui.visible = true;
            let mut ds = Netslide::new_drawstate(&state);
            Netslide::set_size(&mut ds, &p, 48);
            for text in moves {
                let Ok(mv) = Netslide::decode_move(&state, &text) else { continue };
                let again = Netslide::decode_move(&state, &encode(&mv));
                prop_assert_eq!(again.as_ref(), Ok(&mv));
                let next = Netslide::execute_move(&mut GameCtx::new(), &state, &mv)
                    .expect("decoded moves are legal");
                let mut api = puzzles_core::drawing::NullDrawing;
                let mut dr = Drawing::new(&mut api);
                Netslide::redraw(&mut dr, &mut ds, Some(&state), &next, 1, &ui, 0.05, flash);
                Netslide::redraw(&mut dr, &mut ds, Some(&next), &state, -1, &ui, 0.05, 0.0);
                state = next;
            }
        }
    }
}
