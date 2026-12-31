//! The clues, the lines, and what is wrong with them.

use puzzles_core::dsf::{DisjointSets as _, Dsf};

/// A way from a square to the next, in C's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    /// Towards the next column.
    Right,
    /// Towards the previous row.
    Up,
    /// Towards the previous column.
    Left,
    /// Towards the next row.
    Down,
}

impl Dir {
    pub(super) const ALL: [Self; 4] = [Self::Right, Self::Up, Self::Left, Self::Down];

    #[doc(alias("DX", "DY"))]
    pub(super) const fn delta(self) -> (i32, i32) {
        match self {
            Self::Right => (1, 0),
            Self::Up => (0, -1),
            Self::Left => (-1, 0),
            Self::Down => (0, 1),
        }
    }

    #[doc(alias = "F")]
    pub(super) const fn opposite(self) -> Self {
        match self {
            Self::Right => Self::Left,
            Self::Up => Self::Down,
            Self::Left => Self::Right,
            Self::Down => Self::Up,
        }
    }

    pub(super) const fn is_horizontal(self) -> bool {
        matches!(self, Self::Right | Self::Left)
    }
}

/// A set of directions, such as those in which lines leave a square.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub struct Dirs(u8);

impl Dirs {
    #[doc(alias = "BLANK")]
    pub(super) const NONE: Self = Self(0);

    /// The set for a number up to 15: right counts 1, up 2, left 4 and down 8.
    ///
    /// Returns `None` for other numbers.
    #[must_use]
    pub fn from_number(number: i32) -> Option<Self> {
        u8::try_from(number).ok().filter(|&n| n < 16).map(Self)
    }

    /// The number of the set, as in moves.
    #[must_use]
    pub const fn number(self) -> u8 {
        self.0
    }

    /// The two directions of a straight line.
    pub(super) const fn along(dir: Dir) -> Self {
        Self::of(dir).with(dir.opposite())
    }

    pub(super) const fn of(dir: Dir) -> Self {
        Self(1 << dir as u8)
    }

    const fn with(self, dir: Dir) -> Self {
        Self(self.0 | Self::of(dir).0)
    }

    pub(super) const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[doc(alias = "NBITS")]
    pub(super) const fn len(self) -> u32 {
        self.0.count_ones()
    }

    pub(super) const fn contains(self, dir: Dir) -> bool {
        self.0 & Self::of(dir).0 != 0
    }

    /// Whether these are the lines of a square that a loop goes straight through.
    #[doc(alias("bLR", "bUD"))]
    pub(super) const fn is_straight(self) -> bool {
        matches!(self.0, 0b0101 | 0b1010)
    }

    /// Whether these are the lines of a square where a loop turns.
    #[doc(alias("bLU", "bLD", "bRU", "bRD"))]
    pub(super) const fn is_corner(self) -> bool {
        self.len() == 2 && !self.is_straight()
    }

    pub(super) const fn insert(&mut self, dir: Dir) {
        self.0 |= Self::of(dir).0;
    }

    pub(super) const fn remove(&mut self, dir: Dir) {
        self.0 &= !Self::of(dir).0;
    }

    pub(super) const fn toggle(&mut self, dir: Dir) {
        self.0 ^= Self::of(dir).0;
    }

    pub(super) const fn insert_all(&mut self, other: Self) {
        self.0 |= other.0;
    }

    pub(super) const fn remove_all(&mut self, other: Self) {
        self.0 &= !other.0;
    }

    pub(super) const fn toggle_all(&mut self, other: Self) {
        self.0 ^= other.0;
    }

    pub(super) fn iter(self) -> impl Iterator<Item = Dir> {
        Dir::ALL.into_iter().filter(move |&dir| self.contains(dir))
    }
}

/// A circle, which the loop has to go through.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Clue {
    /// Black: the loop turns here, and goes straight through the squares before and after.
    Corner,
    /// White: the loop goes straight on here, and turns in the square before or after.
    Straight,
}

/// The size of the grid and the clues.
#[doc(alias = "shared_state")]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Puzzle {
    pub(super) w: usize,
    pub(super) h: usize,
    /// Per square, row by row.
    pub(super) clues: Vec<Option<Clue>>,
}

impl Puzzle {
    #[doc(alias = "INGRID")]
    pub(super) fn contains(&self, (x, y): (i32, i32)) -> bool {
        (0..self.w as i32).contains(&x) && (0..self.h as i32).contains(&y)
    }

    /// The index of a square at a column and row, or `None` outside the grid.
    pub(super) fn square_at(&self, at: (i32, i32)) -> Option<usize> {
        self.contains(at)
            .then(|| at.1 as usize * self.w + at.0 as usize)
    }

    /// The column and row of a square.
    pub(super) const fn position(&self, square: usize) -> (i32, i32) {
        ((square % self.w) as i32, (square / self.w) as i32)
    }

    /// The next square in a direction, or `None` at the edge of the grid.
    pub(super) fn beside(&self, square: usize, dir: Dir) -> Option<usize> {
        let ((x, y), (dx, dy)) = (self.position(square), dir.delta());
        self.square_at((x + dx, y + dy))
    }

    /// The squares column by column.
    pub(super) fn columns(&self) -> impl Iterator<Item = usize> + use<> {
        let (w, h) = (self.w, self.h);
        (0..w).flat_map(move |x| (0..h).map(move |y| y * w + x))
    }
}

/// What to show as wrong in a square.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct Wrong {
    pub(super) lines: Dirs,
    #[doc(alias = "ERROR_CLUE")]
    pub(super) clue: bool,
}

/// What [`check`] found.
pub(super) struct Check {
    /// Per square.
    pub(super) wrong: Vec<Wrong>,
    pub(super) is_solved: bool,
}

/// What the squares that lines connect make up together.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Part {
    /// A square without lines.
    Empty,
    /// It has an end, or several.
    Path,
    Loop,
    /// Some square has more than two lines.
    Silly,
}

/// Looks for mistakes in the lines.
///
/// Returns `None` if a line to the right or down goes off the grid or has only one half.
/// As in C, lines to the left and up can, which only odd moves in save files do.
#[doc(alias = "check_completion")]
pub(super) fn check(puzzle: &Puzzle, lines: &[Dirs]) -> Option<Check> {
    let count = lines.len();
    let mut wrong = vec![Wrong::default(); count];

    // C's order, as it decides which of several loops of the same length is right.
    let mut dsf = Dsf::new(count);
    for square in puzzle.columns() {
        for dir in [Dir::Right, Dir::Down] {
            if lines[square].contains(dir) {
                let other = puzzle.beside(square, dir)?;
                if !lines[other].contains(dir.opposite()) {
                    return None;
                }
                dsf.union(square, other);
            }
        }
    }

    // For the first square of each part.
    let roots: Vec<usize> = (0..count).map(|square| dsf.find(square)).collect();
    let mut parts = vec![Part::Loop; count];
    for (square, &here) in lines.iter().enumerate() {
        let part = &mut parts[roots[square]];
        match here.len() {
            0 => *part = Part::Empty,
            1 if *part != Part::Silly => *part = Part::Path,
            1 | 2 => {}
            _ => {
                *part = Part::Silly;
                wrong[square].lines = here;
            }
        }
    }

    let (mut loops, mut paths_size, mut has_silly) = (0, 0, false);
    // The longest loop and its size, or `None` for the paths, which count as one.
    let mut longest: (Option<usize>, usize) = (None, 0);
    for root in (0..count).filter(|&square| roots[square] == square) {
        match parts[root] {
            Part::Empty => {}
            Part::Silly => has_silly = true,
            Part::Path => paths_size += dsf.set_size(root),
            Part::Loop => {
                loops += 1;
                let size = dsf.set_size(root);
                if size > longest.1 {
                    longest = (Some(root), size);
                }
            }
        }
    }
    if longest.1 < paths_size {
        longest = (None, paths_size);
    }
    let has_paths = paths_size > 0;
    // With a loop there can't be anything else, so all but the longest is wrong.
    if loops > 1 || (loops == 1 && has_paths) {
        for (square, &root) in roots.iter().enumerate() {
            let is_wrong = match parts[root] {
                Part::Path => longest.0.is_some(),
                Part::Loop => longest.0 != Some(root),
                Part::Empty | Part::Silly => false,
            };
            if is_wrong {
                wrong[square].lines = lines[square];
            }
        }
    }

    let is_loop = loops == 1 && !has_silly && !has_paths;
    for (square, &clue) in puzzle.clues.iter().enumerate() {
        let Some(clue) = clue else { continue };
        let here = lines[square];
        let mut next = Vec::new();
        for dir in here.iter() {
            match puzzle.beside(square, dir) {
                Some(other) => next.push(lines[other]),
                None => wrong[square].lines.insert(dir),
            }
        }
        let mut next = next.into_iter();
        wrong[square].clue = match clue {
            Clue::Corner => here.is_straight() || next.any(Dirs::is_corner),
            Clue::Straight => here.is_corner() || next.filter(|n| n.is_straight()).count() >= 2,
        } || (is_loop && here.is_empty());
    }

    let is_wrong = |wrong: &Wrong| wrong.clue || !wrong.lines.is_empty();
    Some(Check {
        is_solved: is_loop && !wrong.iter().any(is_wrong),
        wrong,
    })
}
