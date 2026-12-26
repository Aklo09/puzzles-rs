//! Port of third_party/puzzles-c/signpost.c (upstream 616da16).
//!
//! Signpost (Janko's Arrow Path): link the squares into one path from 1 to
//! the last number, where each square's arrow points to the next one, any
//! number of squares away. Drag with the left button from a square to the
//! next one, or with the right button to the one before. Dragging a square
//! off the grid removes its links; with the right button, those of its whole
//! chain. With the keyboard, Enter or Space starts such a drag and ends it,
//! and `x` or `X` removes links.
//!
//! Linked squares without a given number form a chain with a letter and a
//! background colour, until the chain is joined to a number.
//!
//! Known C behaviour kept as is:
//! * a chain linked to a given number smaller than its place in the chain
//!   gets numbers below 1;
//! * after a chain of links that doesn't fit the given numbers, or a loop,
//!   both only possible with moves read from a file, every number is marked
//!   as wrong until these moves are undone;
//! * if the last number isn't given, which only happens in typed-in puzzles,
//!   its square is remembered after its link is removed. The link comes back
//!   at once, unless the number before is gone too.
//!
//! Different from C:
//! * the text format of a grid that isn't square has every column. C uses
//!   the height as the width, and reads or writes outside its arrays if the
//!   grid is higher than wide;
//! * a second mouse button pressed during a drag starts a new drag. C's
//!   assertion fails, though no front end sends that.

mod chains;
mod generator;
mod solver;

use std::f64::consts::PI;
use std::fmt::Write as _;
use std::rc::Rc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::{Align, Blitter, ColourIdx, Drawing, FontType, HAlign, VAlign};
use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::game::{
    Game, GameCtx, GameError, GameFlags, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

use solver::Outcome;

const PREFERRED_TILE_SIZE: i32 = 48;
/// Seconds the arrows spin when the puzzle is solved.
const FLASH_SPIN: f32 = 0.7;
/// The number of backgrounds, the first for real numbers.
#[doc(alias = "NBACKGROUNDS")]
const BACKGROUNDS: usize = 16;

puzzles_core::palette! {
    /// Signpost's colours.
    pub enum Col {
        Background => Role(Background),
        /// Unused, as in C.
        Highlight => Role(Highlight),
        /// Unused, as in C.
        Lowlight => Role(Lowlight),
        /// The lines around the squares.
        Grid => Role(Grid),
        /// The corners around the arrow in the square under the cursor.
        Cursor => Role(Cursor),
        /// Numbers that clash or break the path.
        Error => Role(Error),
        /// The arrow of the square a drag started from.
        DragOrigin => Specific("drag_origin"),
        /// Arrows, the star, the dots of squares nothing leads to, and the arrow
        /// that follows a drag.
        Arrow => Role(Ink),
        /// The arrows and dots of empty squares that a drag can't link.
        DimArrow => Derived(Background, Mix(Arrow, 0.1)),
        /// The numbers of chains, and those found by the player.
        Number => Role(Ink),
        /// The given numbers.
        Given => Specific("given"),
        /// Given numbers with a link on both sides.
        LinkedGiven => Derived(Square0, Mix(Given, 0.3)),
        /// The background of a square with a real number (0) or in a chain, by
        /// the chain's colour.
        Square0 => Series(Chains, 0),
        Square1 => Series(Chains, 1),
        Square2 => Series(Chains, 2),
        Square3 => Series(Chains, 3),
        Square4 => Series(Chains, 4),
        Square5 => Series(Chains, 5),
        Square6 => Series(Chains, 6),
        Square7 => Series(Chains, 7),
        Square8 => Series(Chains, 8),
        Square9 => Series(Chains, 9),
        Square10 => Series(Chains, 10),
        Square11 => Series(Chains, 11),
        Square12 => Series(Chains, 12),
        Square13 => Series(Chains, 13),
        Square14 => Series(Chains, 14),
        Square15 => Series(Chains, 15),
        /// Arrows and numbers of linked squares, on each background.
        Linked0 => Derived(Square0, Mix(Number, 0.3)),
        Linked1 => Derived(Square1, Mix(Number, 0.3)),
        Linked2 => Derived(Square2, Mix(Number, 0.3)),
        Linked3 => Derived(Square3, Mix(Number, 0.3)),
        Linked4 => Derived(Square4, Mix(Number, 0.3)),
        Linked5 => Derived(Square5, Mix(Number, 0.3)),
        Linked6 => Derived(Square6, Mix(Number, 0.3)),
        Linked7 => Derived(Square7, Mix(Number, 0.3)),
        Linked8 => Derived(Square8, Mix(Number, 0.3)),
        Linked9 => Derived(Square9, Mix(Number, 0.3)),
        Linked10 => Derived(Square10, Mix(Number, 0.3)),
        Linked11 => Derived(Square11, Mix(Number, 0.3)),
        Linked12 => Derived(Square12, Mix(Number, 0.3)),
        Linked13 => Derived(Square13, Mix(Number, 0.3)),
        Linked14 => Derived(Square14, Mix(Number, 0.3)),
        Linked15 => Derived(Square15, Mix(Number, 0.3)),
        /// Arrows, dots and numbers of the squares a drag can't link, on each
        /// background.
        Dim0 => Derived(Square0, Mix(Number, 0.1)),
        Dim1 => Derived(Square1, Mix(Number, 0.1)),
        Dim2 => Derived(Square2, Mix(Number, 0.1)),
        Dim3 => Derived(Square3, Mix(Number, 0.1)),
        Dim4 => Derived(Square4, Mix(Number, 0.1)),
        Dim5 => Derived(Square5, Mix(Number, 0.1)),
        Dim6 => Derived(Square6, Mix(Number, 0.1)),
        Dim7 => Derived(Square7, Mix(Number, 0.1)),
        Dim8 => Derived(Square8, Mix(Number, 0.1)),
        Dim9 => Derived(Square9, Mix(Number, 0.1)),
        Dim10 => Derived(Square10, Mix(Number, 0.1)),
        Dim11 => Derived(Square11, Mix(Number, 0.1)),
        Dim12 => Derived(Square12, Mix(Number, 0.1)),
        Dim13 => Derived(Square13, Mix(Number, 0.1)),
        Dim14 => Derived(Square14, Mix(Number, 0.1)),
        Dim15 => Derived(Square15, Mix(Number, 0.1)),
        /// The backgrounds of squares that a drag can't link.
        DimSquare0 => Derived(Background, Mix(Square0, 0.5)),
        DimSquare1 => Derived(Background, Mix(Square1, 0.5)),
        DimSquare2 => Derived(Background, Mix(Square2, 0.5)),
        DimSquare3 => Derived(Background, Mix(Square3, 0.5)),
        DimSquare4 => Derived(Background, Mix(Square4, 0.5)),
        DimSquare5 => Derived(Background, Mix(Square5, 0.5)),
        DimSquare6 => Derived(Background, Mix(Square6, 0.5)),
        DimSquare7 => Derived(Background, Mix(Square7, 0.5)),
        DimSquare8 => Derived(Background, Mix(Square8, 0.5)),
        DimSquare9 => Derived(Background, Mix(Square9, 0.5)),
        DimSquare10 => Derived(Background, Mix(Square10, 0.5)),
        DimSquare11 => Derived(Background, Mix(Square11, 0.5)),
        DimSquare12 => Derived(Background, Mix(Square12, 0.5)),
        DimSquare13 => Derived(Background, Mix(Square13, 0.5)),
        DimSquare14 => Derived(Background, Mix(Square14, 0.5)),
        DimSquare15 => Derived(Background, Mix(Square15, 0.5)),
    }
}

/// One of the eight directions an arrow can point in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Direction(u8);

impl Direction {
    const NORTH: Self = Self(0);

    /// Clockwise from north, C's order, which puzzles depend on.
    const ALL: [Self; 8] = [
        Self(0),
        Self(1),
        Self(2),
        Self(3),
        Self(4),
        Self(5),
        Self(6),
        Self(7),
    ];

    /// The change of column and row in one step.
    const fn step(self) -> (i32, i32) {
        match self.0 {
            0 => (0, -1),
            1 => (1, -1),
            2 => (1, 0),
            3 => (1, 1),
            4 => (0, 1),
            5 => (-1, 1),
            6 => (-1, 0),
            _ => (-1, -1),
        }
    }

    const fn opposite(self) -> Self {
        Self((self.0 + 4) % 8)
    }

    /// The compass point, padded to two characters.
    #[doc(alias = "dirstrings")]
    const fn name(self) -> &'static str {
        match self.0 {
            0 => "N ",
            1 => "NE",
            2 => "E ",
            3 => "SE",
            4 => "S ",
            5 => "SW",
            6 => "W ",
            _ => "NW",
        }
    }

    /// The angle in radians, clockwise from north.
    fn angle(self) -> f64 {
        2.0 * PI * f64::from(self.0) / 8.0
    }

    /// The letter in descriptions, from `a`.
    const fn letter(self) -> char {
        (b'a' + self.0) as char
    }

    fn from_letter(c: u8) -> Option<Self> {
        c.checked_sub(b'a').filter(|&d| d < 8).map(Self)
    }
}

/// The size of a grid whose squares are numbered row by row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Grid {
    w: i32,
    h: i32,
}

impl Grid {
    const fn squares(self) -> usize {
        self.w as usize * self.h as usize
    }

    /// The square at a column and row, or `None` outside the grid.
    #[doc(alias = "INGRID")]
    fn square(self, (x, y): (i32, i32)) -> Option<usize> {
        let inside = (0..self.w).contains(&x) && (0..self.h).contains(&y);
        inside.then(|| y as usize * self.w as usize + x as usize)
    }

    /// The column and row of a square.
    const fn position(self, square: usize) -> (i32, i32) {
        let w = self.w as usize;
        ((square % w) as i32, (square / w) as i32)
    }

    /// The squares an arrow points to, nearest first.
    fn ray(self, from: usize, direction: Direction) -> impl Iterator<Item = usize> {
        let (dx, dy) = direction.step();
        let mut at = self.position(from);
        std::iter::from_fn(move || {
            at = (at.0 + dx, at.1 + dy);
            self.square(at)
        })
    }

    /// The direction from one square to another, or `None` if they are the
    /// same or not in line.
    #[doc(alias("whichdir", "whichdiri"))]
    fn direction(self, from: usize, to: usize) -> Option<Direction> {
        let (from, to) = (self.position(from), self.position(to));
        let (dx, dy) = (to.0 - from.0, to.1 - from.1);
        if dx != 0 && dy != 0 && dx.abs() != dy.abs() {
            return None;
        }
        let step = (dx.signum(), dy.signum());
        Direction::ALL.into_iter().find(|d| d.step() == step)
    }
}

/// A square of a description: its number, 0 if it shows none, and its arrow.
type Square = (i64, Direction);

/// Signpost's parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// Width in squares, at least 1.
    pub w: i32,
    /// Height in squares, at least 1.
    pub h: i32,
    /// Whether the path goes from the top left to the bottom right corner.
    #[doc(alias = "force_corner_start")]
    pub corners: bool,
}

impl Params {
    const fn grid(self) -> Grid {
        Grid {
            w: self.w,
            h: self.h,
        }
    }
}

/// A move. Positions are columns and rows, counting from 0.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// Links a square to the next one, such as `L0,0-2,2`.
    Link {
        /// The square whose arrow points to the other.
        from: (i32, i32),
        /// The square that comes next.
        to: (i32, i32),
    },
    /// Removes the links to and from a square, such as `C1,0`.
    Unlink((i32, i32)),
    /// Removes all links in the chain that a square is in, such as `X1,0`. If
    /// it has a real number, only its own links.
    UnlinkChain((i32, i32)),
    /// The solution: `S` and a description with every number.
    Solve(Vec<(i64, Direction)>),
    /// Adds every link that can be deduced: `H`. No key makes this move.
    Hint,
}

/// The links between squares, both ways.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Links {
    next: Vec<Option<usize>>,
    prev: Vec<Option<usize>>,
}

impl Links {
    fn new(squares: usize) -> Self {
        Self {
            next: vec![None; squares],
            prev: vec![None; squares],
        }
    }

    fn is_linked(&self, square: usize) -> bool {
        self.next[square].is_some() || self.prev[square].is_some()
    }

    /// Links two squares instead of what they were linked to.
    #[doc(alias = "makelink")]
    fn link(&mut self, from: usize, to: usize) {
        if let Some(next) = self.next[from].replace(to) {
            self.prev[next] = None;
        }
        if let Some(prev) = self.prev[to].replace(from) {
            self.next[prev] = None;
        }
    }

    #[doc(alias = "unlink_cell")]
    fn unlink(&mut self, square: usize) {
        if let Some(prev) = self.prev[square].take() {
            self.next[prev] = None;
        }
        if let Some(next) = self.next[square].take() {
            self.prev[next] = None;
        }
    }
}

/// Which squares are linked, directly or through others.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Regions(Vec<(usize, usize)>);

impl Regions {
    fn new(chains: &mut Dsf) -> Self {
        Self(
            (0..chains.len())
                .map(|square| (chains.find(square), chains.set_size(square)))
                .collect(),
        )
    }

    fn same(&self, a: usize, b: usize) -> bool {
        self.0[a].0 == self.0[b].0
    }

    /// The number of squares linked to a square, counting itself.
    fn size(&self, square: usize) -> usize {
        self.0[square].1
    }
}

/// A position.
#[derive(Clone, Debug)]
pub struct State {
    grid: Grid,
    /// The puzzle was solved, by now or before.
    completed: bool,
    /// Solve was used (no completion flash).
    used_solve: bool,
    /// The links contradict the given numbers, or form a loop.
    impossible: bool,
    directions: Rc<[Direction]>,
    /// Whether each square's number is part of the puzzle.
    given: Rc<[bool]>,
    /// Per square, 0 if it has none. Those from 1 to the number of squares
    /// are real numbers, larger ones stand for a chain's letter and the place
    /// in it (see `chains.rs`).
    numbers: Vec<i64>,
    /// Whether each square's number clashes or breaks the path.
    errors: Vec<bool>,
    links: Links,
    /// As of the last time the squares were numbered. Links added since then,
    /// between consecutive numbers, are missing, as in C.
    regions: Regions,
    /// For each real number, the square that has it. For the last one it can
    /// be a square that had it, as in C.
    #[doc(alias = "numsi")]
    square_of: Vec<Option<usize>>,
}

impl State {
    /// The puzzle with these squares, before numbering its chains.
    fn new(grid: Grid, squares: impl Iterator<Item = Square>) -> Self {
        let n = grid.squares();
        let (numbers, directions): (Vec<_>, Vec<_>) = squares.unzip();
        Self {
            grid,
            completed: false,
            used_solve: false,
            impossible: false,
            directions: directions.into(),
            given: numbers.iter().map(|&number| number != 0).collect(),
            numbers,
            errors: vec![false; n],
            links: Links::new(n),
            regions: Regions::new(&mut Dsf::new(n)),
            square_of: vec![None; n + 1],
        }
    }

    /// Numbers the squares, marks errors, and links consecutive numbers.
    /// Returns `true` if the puzzle is solved.
    fn update(&mut self) -> bool {
        self.update_numbers();
        self.check(true)
    }

    /// The largest number, the end of the path.
    const fn last(&self) -> i64 {
        self.grid.squares() as i64
    }

    #[doc(alias = "ISREALNUM")]
    const fn is_real(&self, number: i64) -> bool {
        1 <= number && number <= self.last()
    }

    /// Whether the arrow of a square points to another. The last number has
    /// none.
    #[doc(alias("ispointing", "ispointingi"))]
    fn is_pointing(&self, from: usize, to: usize) -> bool {
        self.numbers[from] != self.last()
            && self.grid.direction(from, to) == Some(self.directions[from])
    }

    fn is_given(&self, square: usize, number: i64) -> bool {
        self.given[square] && self.numbers[square] == number
    }

    /// Whether two squares can be linked. A `clever` check, which the solver
    /// uses, also needs the numbers in between to be free.
    #[doc(alias = "isvalidmove")]
    fn is_valid_link(&self, from: usize, to: usize, clever: bool) -> bool {
        if !self.is_pointing(from, to)
            || self.is_given(from, self.last())
            || self.is_given(to, 1)
            || self.regions.same(from, to)
        {
            return false;
        }
        let (a, b) = (self.numbers[from], self.numbers[to]);
        match (self.is_real(a), self.is_real(b)) {
            (true, true) => a + 1 == b,
            (true, false) if clever => self.could_fit(a, 1, to),
            (false, true) if clever => self.could_fit(b, -1, from),
            _ => true,
        }
    }

    /// Whether the chain of `square`, which has no real number, could go next
    /// to `number`: `true` if at least as many numbers are free in the
    /// direction of `step`. If none is, C has it fit too, unless it is an empty
    /// square in front of 1.
    #[doc(alias = "move_couldfit")]
    fn could_fit(&self, number: i64, step: i64, square: usize) -> bool {
        let mut gap = 0;
        let mut next = number + step;
        while self.is_real(next) && self.square_of[next as usize].is_none() {
            next += step;
            gap += 1;
        }
        if gap == 0 {
            return self.numbers[square] != number + step;
        }
        !self.links.is_linked(square) || self.regions.size(square) <= gap
    }

    /// Returns `true` if every number is there and points to the next one.
    ///
    /// With `update`, also marks the errors, and links consecutive numbers:
    /// a chain that ends just before a given number is joined to it.
    #[doc(alias = "check_completion")]
    fn check(&mut self, update: bool) -> bool {
        let mut errors = vec![false; self.numbers.len()];
        let mut wrong = false;
        let mut mark = |squares: &[usize]| {
            wrong = true;
            for &square in squares {
                errors[square] = true;
            }
        };

        // Numbers that are there more than once.
        let mut first = vec![None; self.square_of.len()];
        for (square, &number) in self.numbers.iter().enumerate() {
            if self.is_real(number) {
                match first[number as usize] {
                    None => first[number as usize] = Some(square),
                    Some(other) => mark(&[other, square]),
                }
            }
        }

        // Numbers that don't point to the next.
        let mut missing = false;
        for pair in self.square_of[1..].windows(2) {
            match *pair {
                [Some(from), Some(to)] if self.is_pointing(from, to) => {
                    if update {
                        self.links.link(from, to);
                    }
                }
                [Some(from), Some(to)] => mark(&[from, to]),
                _ => missing = true,
            }
        }

        // Numbers below 1. C leaves the first square out.
        for (square, &number) in self.numbers.iter().enumerate().skip(1) {
            if number < 0 || (number == 0 && self.links.is_linked(square)) {
                mark(&[square]);
            }
        }

        if update {
            self.errors = errors;
        }
        !wrong && !missing
    }

    /// What dropping a drag at a square, or outside the grid, does.
    fn dropped(&self, drag: &Drag, target: Option<usize>) -> Option<Move> {
        let from = self.grid.square(drag.origin)?;
        let Some(to) = target else {
            let unlink = if drag.forwards {
                Move::Unlink(drag.origin)
            } else {
                Move::UnlinkChain(drag.origin)
            };
            return self.links.is_linked(from).then_some(unlink);
        };
        let (from, to) = drag.ordered(from, to);
        self.is_valid_link(from, to, false).then(|| Move::Link {
            from: self.grid.position(from),
            to: self.grid.position(to),
        })
    }
}

/// A link being made.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drag {
    /// The square it started from.
    origin: (i32, i32),
    /// Whether it goes to the next square, not to the one before.
    #[doc(alias = "drag_is_from")]
    forwards: bool,
    /// The pixel it is at.
    pointer: (i32, i32),
}

impl Drag {
    /// The two ends in the order of the path.
    const fn ordered(&self, origin: usize, target: usize) -> (usize, usize) {
        if self.forwards {
            (origin, target)
        } else {
            (target, origin)
        }
    }
}

/// The keyboard cursor, the drag and the preference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    /// Column and row.
    cursor: (i32, i32),
    cursor_visible: bool,
    /// With the mouse or the cursor.
    drag: Option<Drag>,
    /// Whether neighbouring arrows spin in opposite directions when the
    /// puzzle is solved.
    #[doc(alias = "gear_mode")]
    gears: bool,
}

impl Ui {
    /// Returns `true` if a drag is going on, with the mouse or the keyboard.
    #[must_use]
    pub const fn is_dragging(&self) -> bool {
        self.drag.is_some()
    }

    /// Returns `true` if the keyboard cursor is shown.
    #[must_use]
    pub const fn is_cursor_visible(&self) -> bool {
        self.cursor_visible
    }
}

/// How a square looks, but for the angle of its arrow.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[allow(clippy::struct_excessive_bools, reason = "independent, as C's flags")]
struct Look {
    number: i64,
    given: bool,
    error: bool,
    /// Whether it is linked to a next square.
    points: bool,
    /// Whether another square is linked to it.
    pointed_at: bool,
    /// Where that square is. This isn't shown, but C redraws the square when
    /// it changes.
    source: Option<Direction>,
    cursor: bool,
    drag_origin: bool,
    /// Whether the drag can't go here.
    dim: bool,
}

/// What was last drawn.
#[derive(Debug)]
pub struct DrawState {
    tilesize: i32,
    started: bool,
    /// Per square, or `None` if nothing was.
    looks: Vec<Option<Look>>,
    /// The angle in radians that the arrows had turned by.
    spin: f64,
    /// What the arrow that follows a drag covers.
    covered: Option<Blitter>,
    /// The top left corner of that arrow's picture, if there is one.
    dragged: Option<(i32, i32)>,
}

impl DrawState {
    #[doc(alias = "BORDER")]
    const fn margin(&self) -> i32 {
        self.tilesize / 2
    }

    /// The left or top edge in pixels of a column or row.
    const fn coord(&self, x: i32) -> i32 {
        x * self.tilesize + self.margin()
    }

    /// The column or row a pixel is in; negative or too large outside the
    /// grid.
    const fn square_at(&self, x: i32) -> i32 {
        (x - self.margin() + self.tilesize) / self.tilesize - 1
    }

    /// The pixel in the middle of a square.
    const fn centre(&self, (x, y): (i32, i32)) -> (i32, i32) {
        let half = self.tilesize / 2;
        (self.coord(x) + half, self.coord(y) + half)
    }

    /// Half the length of an arrow.
    #[doc(alias = "ARROW_HALFSZ")]
    const fn arrow_radius(&self) -> i32 {
        7 * self.tilesize / 32
    }

    /// The width of a square's outline and of the cursor's corners. Up to 48
    /// pixels a tile it is C's, one pixel.
    const fn thin(&self) -> i32 {
        (self.tilesize + 47) / 48
    }
}

/// The Signpost puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Signpost;

impl Game for Signpost {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Signpost";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::REQUIRE_RBUTTON;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            w: 4,
            h: 4,
            corners: true,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (size, corners) in [
            (4, true),
            (4, false),
            (5, true),
            (5, false),
            (6, true),
            (7, true),
        ] {
            let ends = if corners { "" } else { ", free ends" };
            menu.add_preset(
                format!("{size}x{size}{ends}"),
                Params {
                    w: size,
                    h: size,
                    corners,
                },
            );
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let s = s.as_bytes();
        params.w = atoi(s);
        params.h = params.w;
        let mut rest = skip_digits(s);
        if let Some(height) = rest.strip_prefix(b"x") {
            params.h = atoi(height);
            rest = skip_digits(height);
        }
        params.corners = rest.starts_with(b"c");
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let corners = if full && params.corners { "c" } else { "" };
        format!("{}x{}{corners}", params.w, params.h)
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::boolean("Start and end in corners", params.corners),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [w, h, corners] = config
            && let (Some(w), Some(h), Some(corners)) = (w.as_str(), h.as_str(), corners.as_bool())
        {
            Ok(Params {
                w: atoi(w.as_bytes()),
                h: atoi(h.as_bytes()),
                corners,
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, full: bool) -> Result<(), GameError> {
        let error = if params.w < 1 {
            "Width must be at least one"
        } else if params.h < 1 {
            "Height must be at least one"
        } else if params.w.checked_mul(params.h).is_none() {
            "Width times height must not be unreasonably large"
        } else if full && params.w == 1 && params.h == 1 {
            // It starts out finished, which a player can't change.
            "Width and height cannot both be one"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let puzzle = generator::generate(params.grid(), params.corners, rng);
        let mut desc = String::new();
        encode_squares(&puzzle, &mut desc);
        NewDesc::new(desc)
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        decode_squares(params.grid(), desc).map(|_| ())
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let grid = params.grid();
        let mut squares = decode_squares(grid, desc).unwrap_or_default();
        squares.resize(grid.squares(), (0, Direction::NORTH));
        let mut state = State::new(grid, squares.into_iter());
        // Even if this finishes the puzzle, it is only won by the first move.
        state.update();
        state
    }

    fn solve(original: &State, current: &State, _aux: Option<&str>) -> Result<Move, GameError> {
        let mut outcome = Outcome::Stuck;
        for start in [current, original] {
            let mut state = start.clone();
            outcome = solver::solve(&mut state);
            if outcome == Outcome::Solved {
                let directions = state.directions.iter().copied();
                return Ok(Move::Solve(
                    state.numbers.into_iter().zip(directions).collect(),
                ));
            }
        }
        Err(GameError::new(if outcome == Outcome::Impossible {
            "Puzzle is impossible."
        } else {
            "Unable to solve puzzle."
        }))
    }

    fn can_format_as_text_now(params: &Params) -> bool {
        params.w.saturating_mul(params.h) < 100
    }

    fn text_format(state: &State) -> Option<String> {
        if state.last() >= 100 {
            return None;
        }
        let mut out = String::new();
        let squares: Vec<_> = (0..state.grid.squares()).collect();
        for row in squares.chunks(state.grid.w as usize) {
            for &square in row {
                let given = if state.given[square] { 'I' } else { ' ' };
                let _ = write!(out, "{}{given} ", state.directions[square].name());
            }
            out.push('\n');
            for &square in row {
                push_text_number(&mut out, state, state.numbers[square]);
            }
            out.push_str("\n\n");
        }
        Some(out)
    }

    fn status(state: &State) -> GameStatus {
        if state.completed {
            GameStatus::Won
        } else {
            GameStatus::Ongoing
        }
    }

    fn new_ui(_state: Option<&State>) -> Ui {
        Ui {
            cursor: (0, 0),
            cursor_visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
            drag: None,
            gears: env_bool("SIGNPOST_GEARS").unwrap_or(false),
        }
    }

    fn prefs(ui: &Ui) -> Vec<ConfigItem> {
        vec![ConfigItem {
            name: "Victory rotation effect",
            keyword: Some("flash-type"),
            value: ConfigValue::Choices {
                names: &["Unidirectional", "Meshing gears"],
                keywords: Some(&["unidirectional", "gears"]),
                selected: usize::from(ui.gears),
            },
        }]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        if let Some(effect) = config.first().and_then(ConfigItem::selected) {
            ui.gears = effect != 0;
        }
    }

    fn changed_state(ui: &mut Ui, old: &State, new: &State) {
        if !old.completed && new.completed {
            ui.cursor_visible = false;
            ui.drag = None;
        }
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        let ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) = button.kind else {
            return None;
        };
        if !ui.cursor_visible || !button.mods.is_empty() {
            return None;
        }
        let forwards = match &ui.drag {
            None => key == CursorKey::Select2,
            Some(drag) => match state.dropped(drag, state.grid.square(ui.cursor)) {
                Some(_) => drag.forwards,
                None => return Some("Cancel"),
            },
        };
        Some(if forwards { "To here" } else { "From here" })
    }

    fn interpret_move(
        state: &State,
        ui: &mut Ui,
        ds: &DrawState,
        x: i32,
        y: i32,
        button: Button,
    ) -> MoveResult<Move> {
        if !button.mods.is_empty() {
            return MoveResult::Unused;
        }
        let at = (ds.square_at(x), ds.square_at(y));
        match button.kind {
            ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) => {
                if !ui.cursor_visible {
                    ui.cursor_visible = true;
                } else if let Some(drag) = ui.drag.take() {
                    return drop_drag(state, &drag, ui.cursor);
                } else {
                    ui.drag = Some(Drag {
                        origin: ui.cursor,
                        forwards: key == CursorKey::Select,
                        pointer: ds.centre(ui.cursor),
                    });
                }
                MoveResult::UiUpdate
            }
            ButtonKind::Cursor(_) => {
                let Grid { w, h } = state.grid;
                let (x, y) = (&mut ui.cursor.0, &mut ui.cursor.1);
                let result = move_cursor(button, x, y, w, h, false, Some(&mut ui.cursor_visible));
                if let Some(drag) = &mut ui.drag {
                    drag.pointer = ds.centre(ui.cursor);
                }
                result
            }
            ButtonKind::Mouse(button, MouseAction::Press) => {
                ui.cursor_visible = false;
                ui.drag = None;
                let Some(square) = state.grid.square(at) else {
                    return MoveResult::Unused;
                };
                // Nothing comes after the last number or before the first.
                if (button == MouseButton::Left && state.is_given(square, state.last()))
                    || (button == MouseButton::Right && state.is_given(square, 1))
                {
                    return MoveResult::Unused;
                }
                ui.drag = Some(Drag {
                    origin: at,
                    forwards: button == MouseButton::Left,
                    pointer: (x, y),
                });
                MoveResult::UiUpdate
            }
            ButtonKind::Mouse(_, MouseAction::Drag) => match &mut ui.drag {
                Some(drag) => {
                    drag.pointer = (x, y);
                    MoveResult::UiUpdate
                }
                None => MoveResult::Unused,
            },
            ButtonKind::Mouse(_, MouseAction::Release) => match ui.drag.take() {
                Some(drag) => drop_drag(state, &drag, at),
                None => MoveResult::Unused,
            },
            ButtonKind::Key(key @ ('x' | 'X')) if ui.cursor_visible => {
                let linked = state.grid.square(ui.cursor);
                if !linked.is_some_and(|square| state.links.is_linked(square)) {
                    MoveResult::UiUpdate
                } else if key == 'x' {
                    MoveResult::Move(Move::Unlink(ui.cursor))
                } else {
                    MoveResult::Move(Move::UnlinkChain(ui.cursor))
                }
            }
            _ => MoveResult::Unused,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let grid = from.grid;
        let mut state = from.clone();
        match *mv {
            Move::Link { from, to } => {
                let (from, to) = (grid.square(from)?, grid.square(to)?);
                if !state.is_valid_link(from, to, false) {
                    return None;
                }
                state.links.link(from, to);
            }
            Move::Unlink(position) | Move::UnlinkChain(position) => {
                let square = grid.square(position)?;
                if !state.links.is_linked(square) {
                    return None;
                }
                let colour = state.colour(state.numbers[square]);
                if matches!(mv, Move::UnlinkChain(_)) && colour != 0 {
                    for other in 0..grid.squares() {
                        if state.colour(state.numbers[other]) == colour {
                            state.links.unlink(other);
                        }
                    }
                } else {
                    state.links.unlink(square);
                }
            }
            Move::Solve(ref squares) => {
                if squares.len() != grid.squares() {
                    return None;
                }
                let mut solved = State::new(grid, squares.iter().copied());
                solved.update();
                state.links = solved.links;
                state.used_solve = true;
            }
            Move::Hint => {
                solver::solve(&mut state);
            }
        }
        if state.update() {
            state.completed = true;
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        let _ = match mv {
            Move::Link { from, to } => write!(out, "L{},{}-{},{}", from.0, from.1, to.0, to.1),
            Move::Unlink((x, y)) => write!(out, "C{x},{y}"),
            Move::UnlinkChain((x, y)) => write!(out, "X{x},{y}"),
            Move::Solve(squares) => {
                out.push('S');
                encode_squares(squares, out);
                Ok(())
            }
            Move::Hint => write!(out, "H"),
        };
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        if text == "H" {
            return Ok(Move::Hint);
        }
        if let Some(desc) = text.strip_prefix('S') {
            return decode_squares(state.grid, desc)
                .map(Move::Solve)
                .map_err(|_| MoveParseError);
        }
        // As with C's sscanf, anything can follow the last number.
        let position = |s| {
            let (x, rest) = scan_int(s)?;
            let (y, rest) = scan_int(rest.strip_prefix(b",")?)?;
            Some(((x, y), rest))
        };
        let parse = || match text.as_bytes() {
            [b'L', rest @ ..] => {
                let (from, rest) = position(rest)?;
                let (to, _) = position(rest.strip_prefix(b"-")?)?;
                Some(Move::Link { from, to })
            }
            [b'C', rest @ ..] => Some(Move::Unlink(position(rest)?.0)),
            [b'X', rest @ ..] => Some(Move::UnlinkChain(position(rest)?.0)),
            _ => None,
        };
        parse().ok_or(MoveParseError)
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let pixels = |squares: i32| {
            squares
                .saturating_mul(tilesize)
                .saturating_add(tilesize / 2 * 2)
        };
        (pixels(params.w), pixels(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState {
            tilesize: PREFERRED_TILE_SIZE,
            started: false,
            looks: vec![None; state.grid.squares()],
            spin: 0.0,
            covered: None,
            dragged: None,
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
        ds.covered = Some(Blitter::new(tilesize, tilesize));
    }

    // C: signpost.c, game_redraw()
    fn redraw(
        dr: &mut Drawing<'_>,
        ds: &mut DrawState,
        _old: Option<&State>,
        state: &State,
        _dir: i32,
        ui: &Ui,
        _anim_time: f32,
        flash_time: f32,
    ) {
        let grid = state.grid;
        let ts = ds.tilesize;
        let spin = if flash_time > 0.0 {
            2.0 * PI * f64::from(flash_time / FLASH_SPIN)
        } else {
            0.0
        };
        let spun = spin.to_bits() != ds.spin.to_bits();
        ds.spin = spin;

        if let (Some((x, y)), Some(covered)) = (ds.dragged.take(), &ds.covered) {
            dr.blitter_load(covered, x, y);
            dr.update(x, y, ts, ts);
        }

        // During a drag, the position that dropping it here would give.
        let dropped = ui.drag.as_ref().and_then(|drag| {
            let at = (ds.square_at(drag.pointer.0), ds.square_at(drag.pointer.1));
            let mv = state.dropped(drag, grid.square(at))?;
            Self::execute_move(&mut GameCtx::new(), state, &mv)
        });
        let is_valid_drop = dropped.is_some();
        let state = dropped.as_ref().unwrap_or(state);

        if !ds.started {
            let (w, h) = (ts * grid.w, ts * grid.h);
            let (margin, thin) = (ds.margin(), ds.thin());
            let corner = (margin - thin, margin - thin);
            draw_outline(dr, corner, (w + 2 * thin, h + 2 * thin), thin);
            dr.update(0, 0, w + 2 * margin, h + 2 * margin);
        }
        for x in 0..grid.w {
            for y in 0..grid.h {
                let Some(square) = grid.square((x, y)) else {
                    continue;
                };
                let look = look(state, ui, square);
                if ds.looks[square] != Some(look) || spun || !ds.started {
                    let backwards = ui.gears && (x ^ y) & 1 != 0;
                    let spin = if backwards { -spin } else { spin };
                    draw_square(dr, ds, state, square, look, spin);
                    ds.looks[square] = Some(look);
                }
            }
        }
        ds.started = true;

        if let (Some(drag), Some(covered)) = (&ui.drag, &ds.covered) {
            let corner = (drag.pointer.0 - ts / 2, drag.pointer.1 - ts / 2);
            dr.blitter_save(covered, corner.0, corner.1);
            ds.dragged = Some(corner);
            let angle = drag_angle(ds, state, drag, is_valid_drop);
            draw_arrow(dr, drag.pointer, ds.arrow_radius(), angle, Col::Arrow);
        }
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if !old.completed && new.completed && !new.used_solve {
            FLASH_SPIN
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        ui.cursor_visible.then(|| Rect {
            x: ds.coord(ui.cursor.0),
            y: ds.coord(ui.cursor.1),
            w: ds.tilesize,
            h: ds.tilesize,
        })
    }
}

/// The move that ends a drag at a column and row. Without one, only the drag
/// has ended.
fn drop_drag(state: &State, drag: &Drag, at: (i32, i32)) -> MoveResult<Move> {
    state
        .dropped(drag, state.grid.square(at))
        .map_or(MoveResult::UiUpdate, MoveResult::Move)
}

/// Writes a description: for each square its number, if any, and a letter for
/// its arrow.
#[doc(alias = "generate_desc")]
fn encode_squares(squares: &[Square], out: &mut String) {
    for &(number, direction) in squares {
        if number != 0 {
            let _ = write!(out, "{number}");
        }
        out.push(direction.letter());
    }
}

/// Reads a description.
#[doc(alias = "unpick_desc")]
fn decode_squares(grid: Grid, desc: &str) -> Result<Vec<Square>, GameError> {
    let last = grid.squares();
    let mut squares = Vec::new();
    let mut number = 0;
    for c in desc.bytes() {
        if squares.len() >= last {
            return Err(GameError::new("Game description longer than expected"));
        }
        if c.is_ascii_digit() {
            number = number * 10 + i64::from(c - b'0');
            if number > last as i64 {
                return Err(GameError::new("Number too large"));
            }
        } else if let Some(direction) = Direction::from_letter(c) {
            squares.push((number, direction));
            number = 0;
        } else {
            return Err(GameError::new(
                "Game description contains unexpected characters",
            ));
        }
    }
    if squares.len() < last {
        return Err(GameError::new("Game description shorter than expected"));
    }
    Ok(squares)
}

/// Writes a number in four characters: a letter for its chain, if any, and
/// two digits.
fn push_text_number(out: &mut String, state: &State, number: i64) {
    if number == 0 {
        out.push_str("    ");
        return;
    }
    let colour = state.colour(number);
    let digit = |n: i64| char::from((i64::from(b'0') + n % 10) as u8);
    let place = number % (state.last() + 1);
    if colour != 0 {
        out.push(char::from((i64::from(b'a' - 1) + colour) as u8));
    }
    out.push(if place >= 10 { digit(place / 10) } else { ' ' });
    // C writes a `/` for -1, and so on.
    out.push(digit(place));
    if colour == 0 {
        out.push(' ');
    }
    out.push(' ');
}

/// What a square shows: its number, or the letters of its chain and its place
/// in it.
fn label(state: &State, number: i64) -> String {
    let colour = state.colour(number);
    if number <= 0 || colour == 0 {
        return number.to_string();
    }
    // `a` to `z`, then `ba`, `bb` and so on.
    let mut letters = Vec::new();
    let mut rest = colour - 1;
    loop {
        letters.push(char::from(b'a' + (rest % 26) as u8));
        rest /= 26;
        if rest == 0 {
            break;
        }
    }
    let mut label: String = letters.into_iter().rev().collect();
    let place = number % (state.last() + 1);
    if place != 0 {
        let _ = write!(label, "+{place}");
    }
    label
}

fn look(state: &State, ui: &Ui, square: usize) -> Look {
    let position = state.grid.position(square);
    let origin = |drag: &Drag| state.grid.square(drag.origin);
    let source = state.links.prev[square];
    Look {
        number: state.numbers[square],
        given: state.given[square],
        error: state.impossible || state.numbers[square] < 0 || state.errors[square],
        points: state.links.next[square].is_some(),
        pointed_at: source.is_some(),
        source: source.and_then(|source| state.grid.direction(square, source)),
        cursor: ui.cursor_visible && ui.cursor == position,
        drag_origin: ui.drag.is_some_and(|drag| drag.origin == position),
        dim: ui.drag.is_some_and(|drag| {
            origin(&drag).is_some_and(|origin| {
                let (from, to) = drag.ordered(origin, square);
                origin != square && !state.is_pointing(from, to)
            })
        }),
    }
}

// C: signpost.c, tile_redraw()
fn draw_square(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    state: &State,
    square: usize,
    look: Look,
    spin: f64,
) {
    let ts = ds.tilesize;
    let (x, y) = state.grid.position(square);
    let (left, top) = (ds.coord(x), ds.coord(y));
    let colours = SquareColours::new(state, look);
    dr.rect(left, top, ts, ts, colours.background);

    // At the bottom right, the arrow, or a star for the end of the path.
    let radius = ds.arrow_radius();
    let (cx, cy) = (left + ts / 2, top + ts / 2);
    let centre = (cx + radius, cy + radius);
    if look.given && look.number == state.last() {
        draw_star(dr, centre, radius, spin, colours.arrow);
    } else {
        let angle = state.directions[square].angle() + spin;
        draw_arrow(dr, centre, radius, angle, colours.arrow);
    }
    if look.cursor {
        draw_cursor(dr, centre, radius + 1, ds.thin());
    }

    // At the bottom left, a dot if nothing leads here yet.
    if !look.pointed_at && look.number != 1 {
        let dot = Some(colours.dot);
        dr.circle(cx - radius, cy + radius, radius / 4, dot, colours.dot);
    }

    // At the top, the number.
    if !look.is_empty() {
        let label = label(state, look.number);
        let margin = ts / 16;
        dr.text(
            left + margin,
            top + ts / 4,
            FontType::Variable,
            (2 * radius).min((ts - 2 * margin) / label.len() as i32),
            Align {
                h: HAlign::Left,
                v: VAlign::Centre,
            },
            colours.number,
            &label,
        );
    }

    draw_outline(dr, (left, top), (ts, ts), ds.thin());
    dr.update(left, top, ts, ts);
}

impl Look {
    /// Whether no number is shown. A linked square can have the number 0, if
    /// its chain has too many squares before a given number.
    const fn is_empty(&self) -> bool {
        self.number == 0 && !self.points && !self.pointed_at
    }
}

/// The colours a square is drawn in.
struct SquareColours {
    background: ColourIdx,
    arrow: ColourIdx,
    dot: ColourIdx,
    number: ColourIdx,
}

impl SquareColours {
    fn new(state: &State, look: Look) -> Self {
        let colour = state.colour(look.number);
        // One of the backgrounds, or `None` for the plain one.
        let index = if look.is_empty() {
            None
        } else if look.number <= 0 || colour == 0 {
            Some(0)
        } else {
            Some((colour - 1) as usize % (BACKGROUNDS - 1) + 1)
        };
        let of = |first: Col, plain: Col| match index {
            Some(index) => first as usize + index,
            None => plain as usize,
        };
        let dim = of(Col::Dim0, Col::DimArrow);
        let linked = of(Col::Linked0, Col::Arrow);

        let has_next = look.points || look.number == state.last();
        let has_previous = look.pointed_at || look.number == 1;
        Self {
            background: if look.dim {
                of(Col::DimSquare0, Col::Background)
            } else {
                of(Col::Square0, Col::Background)
            },
            arrow: if look.drag_origin {
                Col::DragOrigin.into()
            } else if look.dim {
                dim
            } else if look.points {
                linked
            } else {
                Col::Arrow.into()
            },
            dot: if look.dim { dim } else { Col::Arrow.into() },
            number: if look.error && !look.given {
                Col::Error.into()
            } else if look.dim {
                dim
            } else {
                match (look.given, has_next && has_previous) {
                    (true, true) => Col::LinkedGiven.into(),
                    (true, false) => Col::Given.into(),
                    (false, true) => linked,
                    (false, false) => Col::Number.into(),
                }
            },
        }
    }
}

/// Draws a line `width` pixels wide along the inside of a rectangle.
fn draw_outline(dr: &mut Drawing<'_>, (x, y): (i32, i32), (w, h): (i32, i32), width: i32) {
    if width == 1 {
        dr.rect_outline(x, y, w, h, Col::Grid);
    } else {
        dr.rect(x, y, w, width, Col::Grid);
        dr.rect(x, y + h - width, w, width, Col::Grid);
        dr.rect(x, y, width, h, Col::Grid);
        dr.rect(x + w - width, y, width, h, Col::Grid);
    }
}

/// Draws the corners of a square, `radius` pixels from its centre to the
/// inside of its corners' lines.
fn draw_cursor(dr: &mut Drawing<'_>, (cx, cy): (i32, i32), radius: i32, width: i32) {
    if width == 1 {
        dr.rect_corners(cx, cy, radius, Col::Cursor);
        return;
    }
    let length = radius - radius / 2 + width;
    // The left or top edge of something `size` long that ends in a corner.
    let edge = |centre: i32, side: i32, size: i32| {
        if side < 0 {
            centre - radius - width + 1
        } else {
            centre + radius + width - size
        }
    };
    for (sx, sy) in [(-1, -1), (-1, 1), (1, -1), (1, 1)] {
        let (x, y) = (edge(cx, sx, width), edge(cy, sy, length));
        dr.rect(x, y, width, length, Col::Cursor);
        let (x, y) = (edge(cx, sx, length), edge(cy, sy, width));
        dr.rect(x, y, length, width, Col::Cursor);
    }
}

/// Draws an arrow `radius` pixels long to each side of its centre, turned
/// clockwise from north by `angle` radians.
fn draw_arrow(
    dr: &mut Drawing<'_>,
    (cx, cy): (i32, i32),
    radius: i32,
    angle: f64,
    colour: impl Into<ColourIdx>,
) {
    let (sin, cos) = (angle.sin(), angle.cos());
    // Half of the width, along the arrow's right side, and a third of that.
    // C rounds a positive number, so that halves always round up.
    let size = f64::from(radius);
    let round = |x: f64| (size * (x + 1.0) + 0.5) as i32 - radius;
    let (x, y) = (round(cos), round(sin));
    let (x3, y3) = (round(cos / 3.0), round(sin / 3.0));
    let points = [
        (cx + y, cy - x),
        (cx + x, cy + y),
        (cx + x3, cy + y3),
        (cx + x3 - y, cy + y3 + x),
        (cx - x3 - y, cy - y3 + x),
        (cx - x3, cy - y3),
        (cx - x, cy - y),
    ];
    let colour = colour.into();
    dr.polygon(&points, Some(colour), colour);
}

/// Draws a five-pointed star, turned clockwise by `angle` radians.
fn draw_star(
    dr: &mut Drawing<'_>,
    (cx, cy): (i32, i32),
    radius: i32,
    angle: f64,
    colour: ColourIdx,
) {
    let points: [_; 10] = std::array::from_fn(|i| {
        let angle = 2.0 * PI * (i as f64 / 10.0) + angle;
        let radius = f64::from(radius);
        let radius = if i % 2 == 0 { radius } else { radius / 2.0 };
        (
            cx + (radius * angle.sin()) as i32,
            cy + (-radius * angle.cos()) as i32,
        )
    });
    dr.polygon(&points, Some(colour), colour);
}

/// The angle of the arrow that follows a drag, in radians clockwise from
/// north: that of the link, or if there would be none, away from where the
/// drag started or towards it.
#[doc(alias = "draw_drag_indicator")]
fn drag_angle(ds: &DrawState, state: &State, drag: &Drag, is_valid_drop: bool) -> f64 {
    let (x, y) = drag.pointer;
    let target = state.grid.square((ds.square_at(x), ds.square_at(y)));
    if let (true, Some(target), Some(origin)) =
        (is_valid_drop, target, state.grid.square(drag.origin))
    {
        return state.directions[drag.ordered(origin, target).0].angle();
    }

    let (ox, oy) = ds.centre(drag.origin);
    let (dx, dy) = (f64::from((ox - x).abs()), f64::from((oy - y).abs()));
    // By quarters, as in C, so that rounding is the same.
    let away = if ox == x {
        if oy > y { 0.0 } else { PI }
    } else if oy == y {
        if ox > x { 3.0 * PI / 2.0 } else { PI / 2.0 }
    } else if x > ox && y < oy {
        (dx / dy).atan()
    } else if x > ox {
        (dy / dx).atan() + PI / 2.0
    } else if y > oy {
        (dx / dy).atan() + PI
    } else {
        (dy / dx).atan() + 3.0 * PI / 2.0
    };
    if drag.forwards { away } else { away + PI }
}
