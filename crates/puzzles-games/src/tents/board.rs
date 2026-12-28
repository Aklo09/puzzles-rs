//! The grid, and what is wrong with the tents on it.

use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::matching::Matcher;

/// What is in a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Square {
    /// Nothing yet.
    Blank,
    /// A tree, which no move changes.
    Tree,
    /// A tent.
    Tent,
    /// Grass: the player or the solver ruled a tent out.
    NonTent,
}

/// A direction from a square to the next, in the order in which C looks at them.
#[doc(alias = "MAXDIR")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Dir {
    Up,
    Left,
    Right,
    Down,
}

impl Dir {
    const ALL: [Self; 4] = [Self::Up, Self::Left, Self::Right, Self::Down];

    pub(super) const fn is_horizontal(self) -> bool {
        matches!(self, Self::Left | Self::Right)
    }
}

/// The size of a grid. Squares are numbered row by row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Size {
    pub w: usize,
    pub h: usize,
}

impl Size {
    pub(super) const fn area(self) -> usize {
        self.w * self.h
    }

    /// The column and row of a square.
    pub(super) const fn position(self, square: usize) -> (usize, usize) {
        (square % self.w, square / self.w)
    }

    /// The square at a column and row, if they are in the grid.
    pub(super) fn square(self, (x, y): (i32, i32)) -> Option<usize> {
        let x = usize::try_from(x).ok().filter(|&x| x < self.w)?;
        let y = usize::try_from(y).ok().filter(|&y| y < self.h)?;
        Some(y * self.w + x)
    }

    /// The next square in a direction.
    pub(super) const fn step(self, square: usize, dir: Dir) -> Option<usize> {
        let (x, y) = self.position(square);
        match dir {
            Dir::Up if y > 0 => Some(square - self.w),
            Dir::Left if x > 0 => Some(square - 1),
            Dir::Right if x + 1 < self.w => Some(square + 1),
            Dir::Down if y + 1 < self.h => Some(square + self.w),
            _ => None,
        }
    }

    /// The squares that share an edge with a square, in increasing order.
    pub(super) fn neighbours(self, square: usize) -> impl Iterator<Item = (Dir, usize)> {
        Dir::ALL
            .into_iter()
            .filter_map(move |dir| Some((dir, self.step(square, dir)?)))
    }

    /// The up to nine squares that share an edge or a corner with a square, or
    /// are it.
    pub(super) fn around(self, square: usize) -> impl Iterator<Item = usize> {
        let (x, y) = self.position(square);
        let columns = x.saturating_sub(1)..=(x + 1).min(self.w - 1);
        let rows = y.saturating_sub(1)..=(y + 1).min(self.h - 1);
        rows.flat_map(move |y| columns.clone().map(move |x| y * self.w + x))
    }

    /// The squares of each column, then of each row.
    pub(super) fn lines(self) -> impl Iterator<Item = impl Iterator<Item = usize>> {
        let column = move |x: usize| (x, self.w, self.h);
        let row = move |y: usize| (y * self.w, 1, self.w);
        (0..self.w)
            .map(column)
            .chain((0..self.h).map(row))
            .map(|(start, step, len)| (0..len).map(move |i| start + i * step))
    }
}

/// The number of tents in each column, then in each row.
pub(super) fn count_tents(size: Size, squares: &[Square]) -> Vec<usize> {
    size.lines()
        .map(|line| line.filter(|&i| squares[i] == Square::Tent).count())
        .collect()
}

/// Whether the tents are a solution: as many as there are trees, in rows and
/// columns with the right numbers of them, none next to another, and each with
/// a tree of its own.
#[doc(alias = "completion_check_done")]
pub(super) fn is_solved(size: Size, squares: &[Square], numbers: &[i32]) -> bool {
    let of_kind = |kind| (0..squares.len()).filter(move |&i| squares[i] == kind);
    let trees: Vec<usize> = of_kind(Square::Tree).collect();
    let tents: Vec<usize> = of_kind(Square::Tent).collect();
    if trees.len() != tents.len() {
        return false;
    }
    let counts = count_tents(size, squares);
    if (counts.iter().zip(numbers)).any(|(&count, &number)| i32::try_from(count) != Ok(number)) {
        return false;
    }
    let is_tent = |i: usize| squares[i] == Square::Tent;
    if (tents.iter()).any(|&tent| size.around(tent).any(|i| i != tent && is_tent(i))) {
        return false;
    }
    // Any pairing of trees and tents will do, so its size doesn't depend on the
    // order of anything here.
    let pairs = Matcher::new().run(
        trees.len(),
        tents.len(),
        |tree| {
            let around = size.neighbours(trees[tree]);
            around.filter_map(|(_, i)| tents.binary_search(&i).ok())
        },
        None,
    );
    pairs == trees.len()
}

/// What is wrong with a square.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct SquareErrors {
    /// Where tents touch, by row and column: the corners and edges of the
    /// square. The one in the middle is always `false`.
    #[doc(alias("ERR_ADJ_TOPLEFT", "ERR_ADJ_TOP", "ERR_ADJ_BOTRIGHT"))]
    pub touching: [[bool; 3]; 3],
    /// A tent in a group with too few trees, or a tree that can't have one of
    /// the tents and blank squares of its group.
    #[doc(alias = "ERR_OVERCOMMITTED")]
    pub is_unmatched: bool,
}

/// Everything that is wrong with a grid.
#[derive(Clone, Debug)]
pub(super) struct Errors {
    pub squares: Vec<SquareErrors>,
    /// Whether each column, then each row, has too many tents or no room for
    /// enough.
    pub numbers: Vec<bool>,
}

impl Errors {
    /// Finds the errors to show.
    ///
    /// Any full grid that isn't a solution has at least one, but not every tree
    /// or tent without a partner is found: a group with as many tents as trees
    /// isn't marked even if they don't pair up. Two tents touch then.
    #[doc(alias = "find_errors")]
    pub(super) fn find(size: Size, squares: &[Square], numbers: &[i32]) -> Self {
        let mut errors = vec![SquareErrors::default(); squares.len()];
        mark_touching(size, squares, &mut errors);

        let mut groups = Dsf::new(squares.len());
        for (kind, partners) in [
            (Square::Tent, &[Square::Tree][..]),
            // There may still be tents to come.
            (Square::Tree, &[Square::Tent, Square::Blank]),
        ] {
            mark_unmatched(size, squares, &mut groups, kind, partners, &mut errors);
        }

        let lines = size.lines().zip(numbers).map(|(line, &number)| {
            let (mut tents, mut room) = (0_i64, 0);
            for i in line {
                match squares[i] {
                    Square::Tent => tents += 1,
                    Square::Blank => room += 1,
                    Square::Tree | Square::NonTent => {}
                }
            }
            let number = i64::from(number);
            tents > number || tents + room < number
        });
        Self {
            numbers: lines.collect(),
            squares: errors,
        }
    }
}

/// Marks the edges and corners at which two tents touch, in all the squares
/// there.
fn mark_touching(size: Size, squares: &[Square], errors: &mut [SquareErrors]) {
    let is_tent = |i: usize| squares[i] == Square::Tent;
    for square in 0..squares.len() {
        let right = size.step(square, Dir::Right);
        let below = size.step(square, Dir::Down);
        if let (Some(right), Some(below)) = (right, below) {
            let opposite = below + 1;
            if (is_tent(square) && is_tent(opposite)) || (is_tent(below) && is_tent(right)) {
                errors[square].touching[2][2] = true;
                errors[below].touching[0][2] = true;
                errors[right].touching[2][0] = true;
                errors[opposite].touching[0][0] = true;
            }
        }
        if let Some(below) = below.filter(|&below| is_tent(square) && is_tent(below)) {
            errors[square].touching[2][1] = true;
            errors[below].touching[0][1] = true;
        }
        if let Some(right) = right.filter(|&right| is_tent(square) && is_tent(right)) {
            errors[square].touching[1][2] = true;
            errors[right].touching[1][0] = true;
        }
    }
}

/// Marks the squares of a kind in groups that have more of them than partners.
/// A group is connected through edges between the kind and its partners.
fn mark_unmatched(
    size: Size,
    squares: &[Square],
    groups: &mut Dsf,
    kind: Square,
    partners: &[Square],
    errors: &mut [SquareErrors],
) {
    groups.reset();
    let is_partner = |i: usize| partners.contains(&squares[i]);
    let of_kind = || (0..squares.len()).filter(|&i| squares[i] == kind);
    for square in of_kind() {
        for (_, other) in size.neighbours(square) {
            if is_partner(other) {
                groups.union(square, other);
            }
        }
    }
    // How many partners each group lacks.
    let mut missing = vec![0_i64; squares.len()];
    for square in 0..squares.len() {
        if squares[square] == kind {
            missing[groups.find(square)] += 1;
        } else if is_partner(square) {
            missing[groups.find(square)] -= 1;
        }
    }
    for square in of_kind() {
        if missing[groups.find(square)] > 0 {
            errors[square].is_unmatched = true;
        }
    }
}
