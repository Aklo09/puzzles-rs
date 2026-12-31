//! The solver, which the generator also uses to put down circles.

use puzzles_core::solver_log::SolverLog;

use super::Difficulty;
use super::board::{Board, Mark};

/// How solving a puzzle ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// Every square has its mark, and they fit the rules.
    Solved,
    /// The rules don't decide every square.
    Unfinished,
    /// The puzzle, or what was marked before, contradicts itself.
    Impossible,
}

/// A mark that follows from a rule.
#[derive(Clone, Copy, Debug)]
struct Op {
    square: usize,
    mark: Mark,
    /// The rule, for the log.
    #[doc(alias = "desc")]
    reason: &'static str,
}

/// A grid on which marks are put as rules find them.
#[doc(alias = "solver_state")]
#[derive(Debug)]
pub(super) struct Solver<'a> {
    pub board: Board,
    /// The marks that are found, but not on the grid yet. They are put there in order,
    /// which the log shows.
    ops: Vec<Op>,
    /// Whether two rules contradicted each other. This stays.
    #[doc(alias = "impossible")]
    pub is_impossible: bool,
    /// For [`is_connected`](Self::is_connected), so that it needn't be allocated each time.
    reached: Vec<bool>,
    scratch: Vec<usize>,
    log: &'a mut SolverLog,
}

impl<'a> Solver<'a> {
    pub fn new(board: Board, log: &'a mut SolverLog) -> Self {
        let count = board.marks.len();
        Self {
            board,
            ops: Vec::new(),
            is_impossible: false,
            reached: vec![false; count],
            scratch: Vec::with_capacity(count),
            log,
        }
    }

    #[doc(alias = "solver_op_add")]
    pub fn add(&mut self, square: usize, mark: Mark, reason: &'static str) {
        self.ops.push(Op {
            square,
            mark,
            reason,
        });
    }

    /// Adds a mark that must be on a square, unless it is there. If the other one is, the
    /// puzzle is impossible.
    #[doc(alias("solver_op_circle", "solver_op_blacken"))]
    fn require(&mut self, square: usize, mark: Mark, reason: &'static str) {
        match self.board.marks[square] {
            None => self.add(square, mark, reason),
            Some(there) => self.is_impossible |= there != mark,
        }
    }

    /// Puts the marks on the grid, and those that follow from them at once: circles
    /// around black squares, and black on the same numbers as a circled one.
    #[doc(alias = "solver_ops_do")]
    pub fn apply(&mut self) {
        let mut next = 0;
        while let Some(&Op {
            square,
            mark,
            reason,
        }) = self.ops.get(next)
        {
            next += 1;
            match self.board.marks[square] {
                Some(there) if there == mark => continue,
                Some(_) => {
                    // The rest doesn't matter any more.
                    self.is_impossible = true;
                    break;
                }
                None => self.board.marks[square] = Some(mark),
            }
            let (x, y) = self.board.position(square);
            match mark {
                Mark::Black => {
                    self.log
                        .line(format_args!("Adding black at ({x},{y}): {reason}"));
                    for other in self.board.neighbours(square) {
                        self.require(other, Mark::Circle, "SB - adjacent to black square");
                    }
                }
                Mark::Circle => {
                    self.log
                        .line(format_args!("Adding circle at ({x},{y}): {reason}"));
                    for other in self.board.lines_through(square) {
                        if self.board.numbers[other] == self.board.numbers[square] {
                            let reason = "SC - number on same row/col as circled";
                            self.require(other, Mark::Black, reason);
                        }
                    }
                }
            }
        }
        self.ops.clear();
    }

    /// Two equal numbers with a square between them: one of them is black, so the square
    /// is white.
    #[doc(alias = "solve_singlesep")]
    fn between_equals(&mut self) {
        let (w, h) = (self.board.w, self.board.h);
        for x in 0..w {
            for y in 0..h {
                let square = y * w + x;
                for (fits, step) in [(x + 2 < w, 1), (y + 2 < h, w)] {
                    let middle = square + step;
                    if fits
                        && self.board.numbers[square] == self.board.numbers[middle + step]
                        && self.board.marks[middle] != Some(Mark::Circle)
                    {
                        self.add(middle, Mark::Circle, "SP/ST - between identical nums");
                    }
                }
            }
        }
    }

    /// Two equal numbers side by side: one of them is white, so all others like them in
    /// the same line are black.
    #[doc(alias = "solve_doubles")]
    fn pairs(&mut self) {
        let (w, h) = (self.board.w, self.board.h);
        for square in 0..w * h {
            if self.board.is_black(square) {
                continue;
            }
            let (x, y) = (square % w, square / w);
            for (fits, first, step, count, reason) in [
                (x + 1 < w, y * w, 1, w, "PI - same row as pair"),
                (y + 1 < h, x, w, h, "PI - same col as pair"),
            ] {
                let number = self.board.numbers[square];
                let next = square + step;
                if !fits || self.board.is_black(next) || self.board.numbers[next] != number {
                    continue;
                }
                for other in (first..).step_by(step).take(count) {
                    if other != square
                        && other != next
                        && self.board.numbers[other] == number
                        && !self.board.is_black(other)
                    {
                        self.add(other, Mark::Black, reason);
                    }
                }
            }
        }
    }

    /// Equal numbers in the four squares of each corner of the grid.
    #[doc(alias = "solve_corners")]
    fn corners(&mut self) {
        let (w, h) = (self.board.w, self.board.h);
        let (right, bottom) = (w - 1, h - 1);
        for (x, y) in [(0, 0), (right, 0), (right, bottom), (0, bottom)] {
            let inner_x = if x == 0 { 1 } else { x - 1 };
            let inner_y = if y == 0 { 1 } else { y - 1 };
            let corner = y * w + x;
            let (side1, side2) = (y * w + inner_x, inner_y * w + x);
            let inner = inner_y * w + inner_x;
            let [c, s1, s2, i] = [corner, side1, side2, inner].map(|at| self.board.numbers[at]);
            if c == s1 && c == s2 && c == i {
                self.add(corner, Mark::Black, "QC: corner with 4 matching");
                self.add(inner, Mark::Black, "QC: corner with 4 matching");
            } else if c == s1 && c == s2 {
                self.add(corner, Mark::Black, "TC: corner apex from 3 matching");
            } else if s1 == s2 && s1 == i {
                self.add(inner, Mark::Black, "TC: inside apex from 3 matching");
            } else if c == s1 || s1 == i {
                self.add(side2, Mark::Circle, "DC: corner with 2 matching");
            } else if c == s2 || s2 == i {
                self.add(side1, Mark::Circle, "DC: corner with 2 matching");
            }
        }
    }

    /// Two pairs of equal numbers, the second one shifted by a square, as in
    ///
    /// ```text
    /// A . . y A
    /// B . . B y
    /// ```
    ///
    /// One of the left two is white, so its partner on the right is black, and both `y`
    /// are next to that.
    #[doc(alias = "solve_offsetpair")]
    fn offset_pairs(&mut self) {
        let (w, h) = (self.board.w, self.board.h);
        // Pairs in a column with the column to the right, then in a row with the row below.
        for x in 0..w - 1 {
            for y in 0..h {
                for other in y + 1..h {
                    if self.board.numbers[y * w + x] == self.board.numbers[other * w + x] {
                        self.offset_pair((x, y), (x, other));
                        self.offset_pair((x, other), (x, y));
                    }
                }
            }
        }
        for y in 0..h - 1 {
            for x in 0..w {
                for other in x + 1..w {
                    if self.board.numbers[y * w + x] == self.board.numbers[y * w + other] {
                        self.offset_pair((x, y), (other, y));
                        self.offset_pair((other, y), (x, y));
                    }
                }
            }
        }
    }

    /// Looks for the second pair: next to `from`, and diagonally from `to`.
    #[doc(alias = "solve_offsetpair_pair")]
    fn offset_pair(&mut self, from: (usize, usize), to: (usize, usize)) {
        let point = |(x, y): (usize, usize)| (x as i32, y as i32);
        let (from, to) = (point(from), point(to));
        // Towards the other line.
        let (ox, oy) = if from.0 == to.0 { (1, 0) } else { (0, 1) };
        let beside = (from.0 + ox, from.1 + oy);
        let number = self.board.numbers[self.board.index(beside)];
        for diagonal in [
            (to.0 + ox + oy, to.1 + oy + ox),
            (to.0 + ox - oy, to.1 + oy - ox),
        ] {
            // If both are the same square, the pairs share it, and this proves nothing.
            if diagonal != beside
                && self.board.contains(diagonal)
                && self.board.numbers[self.board.index(diagonal)] == number
            {
                for square in [(diagonal.0, to.1), (to.0, diagonal.1)] {
                    let square = self.board.index(square);
                    self.add(square, Mark::Circle, "IP: next to offset-pair");
                }
            }
        }
    }

    /// A white square whose neighbours are black, but for one: that one is white, or the
    /// square would be cut off. Returns whether it found any.
    #[doc(alias = "solve_allblackbutone")]
    pub fn only_ways_out(&mut self) -> bool {
        let before = self.ops.len();
        for square in 0..self.board.marks.len() {
            if self.board.is_black(square) {
                continue;
            }
            let mut ways = self
                .board
                .neighbours(square)
                .filter(|&next| !self.board.is_black(next));
            let Some(way) = ways.next() else {
                self.is_impossible = true;
                return false;
            };
            if ways.next().is_none() && self.board.marks[way].is_none() {
                let reason = "CC/CE/QM: white cell with single non-black around it";
                self.add(way, Mark::Circle, reason);
            }
        }
        self.ops.len() > before
    }

    /// Whether the white squares are connected. Without any, the puzzle is impossible.
    #[doc(alias = "solve_hassinglewhiteregion")]
    fn is_connected(&mut self) -> bool {
        let count = self.board.marks.len();
        let mut whites = (0..count).filter(|&square| !self.board.is_black(square));
        let Some(first) = whites.next() else {
            self.is_impossible = true;
            return false;
        };
        let white_count = 1 + whites.count();
        self.reached.fill(false);
        self.reached[first] = true;
        self.scratch.clear();
        self.scratch.push(first);
        let mut next = 0;
        while let Some(&square) = self.scratch.get(next) {
            next += 1;
            for other in self.board.neighbours(square) {
                if !self.board.is_black(other) && !self.reached[other] {
                    self.reached[other] = true;
                    self.scratch.push(other);
                }
            }
        }
        self.scratch.len() == white_count
    }

    /// Squares diagonally next to a black one that would cut the white squares apart if
    /// they were black too. Returns whether it found any.
    #[doc(alias = "solve_removesplits")]
    pub fn splits(&mut self) -> bool {
        if !self.is_connected() {
            self.is_impossible = true;
            return false;
        }
        let before = self.ops.len();
        for square in 0..self.board.marks.len() {
            if !self.board.is_black(square) {
                continue;
            }
            let (x, y) = self.board.position(square);
            for diagonal in [
                (x - 1, y - 1),
                (x + 1, y - 1),
                (x + 1, y + 1),
                (x - 1, y + 1),
            ] {
                if !self.board.contains(diagonal) {
                    continue;
                }
                let diagonal = self.board.index(diagonal);
                if self.board.marks[diagonal].is_some() {
                    continue;
                }
                self.board.marks[diagonal] = Some(Mark::Black);
                let is_connected = self.is_connected();
                self.board.marks[diagonal] = None;
                if !is_connected {
                    let reason = "MC: black square here would split white region";
                    self.add(diagonal, Mark::Circle, reason);
                }
            }
        }
        self.ops.len() > before
    }

    /// Numbers that are only once in their row and column. In generated puzzles they are
    /// always white, but the rules of the game don't say so.
    #[doc(alias = "solve_sneaky")]
    fn unique_numbers(&mut self) {
        for square in 0..self.board.marks.len() {
            let number = self.board.numbers[square];
            let mut others = self.board.lines_through(square);
            if others.all(|other| self.board.numbers[other] != number) {
                let reason = "SNEAKY: only one of its number in row and col";
                self.add(square, Mark::Circle, reason);
            }
        }
    }

    /// Puts all marks on the grid that the rules of a difficulty find.
    ///
    /// `is_sneaky` allows a rule that works only for generated puzzles.
    #[doc(alias = "solve_specific")]
    pub fn solve(&mut self, difficulty: Difficulty, is_sneaky: bool) -> Outcome {
        if is_sneaky {
            self.unique_numbers();
        }
        // These only look at the numbers, so once is enough.
        self.between_equals();
        self.pairs();
        self.corners();
        if difficulty >= Difficulty::Tricky {
            self.offset_pairs();
        }
        loop {
            self.apply();
            if self.is_impossible {
                return Outcome::Impossible;
            }
            if self.only_ways_out() {
                continue;
            }
            if !self.is_impossible && difficulty >= Difficulty::Tricky && self.splits() {
                continue;
            }
            if self.is_impossible {
                return Outcome::Impossible;
            }
            break;
        }
        // A grid that fits the rules may still have squares that can be either.
        if self.board.marks.iter().all(Option::is_some) && self.board.check().is_solved {
            Outcome::Solved
        } else {
            Outcome::Unfinished
        }
    }
}
