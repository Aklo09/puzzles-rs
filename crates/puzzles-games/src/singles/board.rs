//! The grid, and what the rules say about it.

use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::latin::Digit;

/// What is on a square. A square without one isn't decided, and counts as white.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    /// The square is black: its number is taken away.
    #[doc(alias = "F_BLACK")]
    Black,
    /// The square is surely white.
    #[doc(alias = "F_CIRCLE")]
    Circle,
}

/// The numbers and marks, row by row.
#[derive(Clone, Debug)]
pub(super) struct Board {
    pub w: usize,
    pub h: usize,
    /// From 1 up to the longer side.
    #[doc(alias = "nums")]
    pub numbers: Vec<Digit>,
    pub marks: Vec<Option<Mark>>,
}

/// What [`Board::check`] found.
#[derive(Clone, Debug)]
pub(super) struct Check {
    /// Whether the black squares solve the puzzle. Circles aren't needed.
    pub is_solved: bool,
    /// The squares to show as wrong.
    pub errors: Vec<bool>,
}

impl Board {
    pub fn new(w: usize, h: usize, numbers: Vec<Digit>) -> Self {
        let marks = vec![None; numbers.len()];
        Self {
            w,
            h,
            numbers,
            marks,
        }
    }

    pub const fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= 0 && y >= 0 && x < self.w as i32 && y < self.h as i32
    }

    /// The index of a square in the grid.
    pub const fn index(&self, (x, y): (i32, i32)) -> usize {
        y as usize * self.w + x as usize
    }

    /// The column and row of a square.
    pub const fn position(&self, square: usize) -> (i32, i32) {
        ((square % self.w) as i32, (square / self.w) as i32)
    }

    pub fn is_black(&self, square: usize) -> bool {
        self.marks[square] == Some(Mark::Black)
    }

    /// The squares left, right, above and below, in this order, that are in the grid.
    pub fn neighbours(&self, square: usize) -> impl Iterator<Item = usize> + use<> {
        let (x, y) = (square % self.w, square / self.w);
        [
            (x > 0).then(|| square - 1),
            (x + 1 < self.w).then_some(square + 1),
            (y > 0).then(|| square - self.w),
            (y + 1 < self.h).then_some(square + self.w),
        ]
        .into_iter()
        .flatten()
    }

    /// The row, then the column of a square, without the square itself.
    pub fn lines_through(&self, square: usize) -> impl Iterator<Item = usize> + use<> {
        let (w, count) = (self.w, self.numbers.len());
        let row = square / w * w;
        let column = (square % w..count).step_by(w);
        (row..row + w)
            .chain(column)
            .filter(move |&other| other != square)
    }

    fn whites(&self) -> impl DoubleEndedIterator<Item = usize> + '_ {
        (0..self.marks.len()).filter(|&square| !self.is_black(square))
    }

    /// Looks for what breaks the rules: black squares that touch, white ones with the same
    /// number in a row or column, and white ones that aren't all connected.
    ///
    /// Of white squares with the same number only circled pairs are shown, as the others
    /// would tell which squares to blacken. Of the white parts, the largest one is right,
    /// and the first of several.
    // C: singles.c, check_complete() and check_rowcol()
    pub fn check(&self) -> Check {
        let mut is_solved = true;
        let mut errors = vec![false; self.marks.len()];
        let mut regions = Dsf::new(self.marks.len());
        for square in 0..self.marks.len() {
            if self.is_black(square) {
                errors[square] = self.neighbours(square).any(|next| self.is_black(next));
                is_solved &= !errors[square];
                continue;
            }
            for other in self.lines_through(square) {
                if !self.is_black(other) && self.numbers[other] == self.numbers[square] {
                    is_solved = false;
                    errors[square] |= self.marks[square].is_some() && self.marks[other].is_some();
                }
            }
            for next in self.neighbours(square).filter(|&next| next > square) {
                if !self.is_black(next) {
                    regions.union(square, next);
                }
            }
        }
        // The first of the largest, as the last of equals wins.
        let largest = self.whites().rev().max_by_key(|&s| regions.set_size(s));
        if let Some(largest) = largest {
            for square in self.whites() {
                if !regions.same_set(largest, square) {
                    is_solved = false;
                    errors[square] = true;
                }
            }
        }
        Check { is_solved, errors }
    }
}
