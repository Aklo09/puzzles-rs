//! What Net and Netslide have in common: tiles with wires, the generator
//! of networks and barriers, and the format of descriptions.
//!
//! In third_party/puzzles-c (upstream 616da16), `net.c` and `netslide.c`
//! each have their own copy of this code.

use puzzles_core::game::GameError;
use puzzles_core::random::RandomState;
use puzzles_core::sorted_set::SortedSet;

/// One of the four directions a wire can leave a tile in.
///
/// Sorted as C's direction bits are; anticlockwise, from the right.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Dir {
    Right,
    Up,
    Left,
    Down,
}

impl Dir {
    pub const ALL: [Self; 4] = [Self::Right, Self::Up, Self::Left, Self::Down];

    /// Its bit in a [`Dirs`], as in descriptions.
    pub const fn bit(self) -> u8 {
        1 << self as u8
    }

    #[doc(alias = "A")]
    pub const fn anticlockwise(self) -> Self {
        match self {
            Self::Right => Self::Up,
            Self::Up => Self::Left,
            Self::Left => Self::Down,
            Self::Down => Self::Right,
        }
    }

    #[doc(alias = "F")]
    pub const fn opposite(self) -> Self {
        self.anticlockwise().anticlockwise()
    }

    #[doc(alias = "C")]
    pub const fn clockwise(self) -> Self {
        self.opposite().anticlockwise()
    }

    /// One step in this direction (C's `X` and `Y`).
    pub const fn delta(self) -> (i32, i32) {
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
pub struct Dirs(pub u8);

impl Dirs {
    pub const fn has(self, dir: Dir) -> bool {
        self.0 & dir.bit() != 0
    }

    pub const fn add(&mut self, dir: Dir) {
        self.0 |= dir.bit();
    }

    #[doc(alias = "COUNT")]
    pub const fn len(self) -> u32 {
        self.0.count_ones()
    }

    /// The set a hex digit in a description or a solution stands for.
    pub fn from_hex(digit: u8) -> Option<Self> {
        char::from(digit).to_digit(16).map(|bits| Self(bits as u8))
    }

    pub fn to_hex(self) -> char {
        char::from(b"0123456789abcdef"[usize::from(self.0 & 0xF)])
    }
}

/// A square of the grid, or one next to it.
pub type Square = (i32, i32);

/// One step off a square: a wire, or a place for a barrier.
///
/// Sorted by column, then row, then direction, as C's `xyd_cmp`: the
/// generator picks from sorted lists.
#[doc(alias = "xyd")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct Edge {
    pub x: i32,
    pub y: i32,
    pub dir: Dir,
}

impl Edge {
    pub const fn new((x, y): Square, dir: Dir) -> Self {
        Self { x, y, dir }
    }
}

/// The size of the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Size {
    pub w: i32,
    pub h: i32,
}

impl Size {
    pub fn area(self) -> usize {
        self.w as usize * self.h as usize
    }

    pub fn index(self, (x, y): Square) -> usize {
        y as usize * self.w as usize + x as usize
    }

    pub fn contains(self, (x, y): Square) -> bool {
        (0..self.w).contains(&x) && (0..self.h).contains(&y)
    }

    /// The middle square, where a network grows from.
    pub const fn centre(self) -> Square {
        (self.w / 2, self.h / 2)
    }

    /// The neighbour in a direction, round the edge if there is none.
    #[doc(alias = "OFFSET")]
    pub fn neighbour(self, square: Square, dir: Dir) -> Square {
        let (x, y) = beside(square, dir);
        (x.rem_euclid(self.w), y.rem_euclid(self.h))
    }

    /// The squares row by row.
    pub fn rows(self) -> impl Iterator<Item = Square> {
        (0..self.h).flat_map(move |y| (0..self.w).map(move |x| (x, y)))
    }

    /// The squares column by column.
    pub fn columns(self) -> impl Iterator<Item = Square> {
        (0..self.w).flat_map(move |x| (0..self.h).map(move |y| (x, y)))
    }
}

/// The square next to another, which may be outside the grid.
pub const fn beside((x, y): Square, dir: Dir) -> Square {
    let (dx, dy) = dir.delta();
    (x + dx, y + dy)
}

/// Builds a network of wires that connects every tile to the centre without
/// a loop or a tile with four wires.
///
/// It grows from the centre by random steps into empty tiles. That always
/// reaches every tile: tiles cut off by ones with three wires would be
/// surrounded by a loop of them.
// C: new_game_desc()
pub fn random_network(size: Size, wrapping: bool, rng: &mut RandomState) -> Vec<Dirs> {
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
                && (wrapping || size.contains(beside(to, d)))
                && tiles[size.index(next)] == Dirs::default()
            {
                possibilities.find_or_insert(Edge::new(to, d));
            }
        }
    }
    tiles
}

/// The places in a network where a barrier wouldn't cut a wire.
///
/// Each is a step right or down.
pub fn barrier_places(size: Size, wrapping: bool, network: &[Dirs]) -> SortedSet<Edge> {
    let mut places = SortedSet::new();
    for square in size.columns() {
        for dir in [Dir::Right, Dir::Down] {
            if !network[size.index(square)].has(dir)
                && (wrapping || size.contains(beside(square, dir)))
            {
                places.find_or_insert(Edge::new(square, dir));
            }
        }
    }
    places
}

/// Puts barriers in a random share of `places`, from 0 to 1. Returns, per
/// square, its sides with a barrier.
// C: new_game_desc()
pub fn random_barriers(
    size: Size,
    probability: f32,
    mut places: SortedSet<Edge>,
    rng: &mut RandomState,
) -> Vec<Dirs> {
    let mut barriers = vec![Dirs::default(); size.area()];
    let count = (probability * places.len() as f32) as i32;
    for _ in 0..count {
        if places.is_empty() {
            break; // `places.len()` rounded up; C asserts
        }
        let pick = rng.upto(places.len() as u32) as usize;
        let Edge { x, y, dir } = places.remove_index(pick);
        add_barrier(size, &mut barriers, (x, y), dir);
    }
    barriers
}

/// Adds a barrier on one side of a square, and so on the other side of its
/// neighbour, round the edge if need be.
pub fn add_barrier(size: Size, barriers: &mut [Dirs], square: Square, dir: Dir) {
    barriers[size.index(square)].add(dir);
    barriers[size.index(size.neighbour(square, dir))].add(dir.opposite());
}

/// Writes a description: per tile, its wires as a hex digit, `v` for a
/// barrier on its right and `h` for one below it.
///
/// Without wrapping, barriers on the edge of the grid are left out.
pub fn encode_desc(size: Size, wrapping: bool, tiles: &[Dirs], barriers: &[Dirs]) -> String {
    let mut desc = String::with_capacity(size.area() * 3);
    for square in size.rows() {
        let i = size.index(square);
        desc.push(tiles[i].to_hex());
        for (dir, letter) in [(Dir::Right, 'v'), (Dir::Down, 'h')] {
            if barriers[i].has(dir) && (wrapping || size.contains(beside(square, dir))) {
                desc.push(letter);
            }
        }
    }
    desc
}

/// Checks a description for a grid of this size.
pub fn validate_desc(size: Size, desc: &str) -> Result<(), GameError> {
    let mut rest = desc.as_bytes();
    for _ in 0..size.area() {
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

/// Reads a valid description: per square, the wires of its tile and its
/// sides with a barrier.
///
/// Without wrapping, there are barriers all round the grid.
// C: new_game()
pub fn parse_desc(size: Size, wrapping: bool, desc: &str) -> (Vec<Dirs>, Vec<Dirs>) {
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
    if !wrapping {
        for square in size.rows() {
            for dir in Dir::ALL {
                if !size.contains(beside(square, dir)) {
                    barriers[size.index(square)].add(dir);
                }
            }
        }
    }
    (tiles, barriers)
}
