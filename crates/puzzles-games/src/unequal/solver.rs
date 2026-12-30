//! Finds the numbers from the signs or bars between them, on top of the solver for
//! Latin squares.

use std::fmt;

use puzzles_core::latin::{Deduction, Digit, LatinRules, LatinSolver, Levels, Outcome};
use puzzles_core::solver_log::SolverLog;

use super::{Difficulty, Mode, Side, Sides, neighbour};

/// What the solver for Latin squares does at each difficulty.
const LEVELS: Levels = Levels {
    simple: Difficulty::Trivial as usize,
    set: Difficulty::Tricky as usize,
    extreme_set: Difficulty::Extreme as usize,
    forcing: Difficulty::Extreme as usize,
    recursive: Difficulty::Recursive as usize,
};

/// How far a puzzle was solved.
pub(super) struct Solution {
    pub outcome: Outcome,
    /// The numbers, row by row, 0 for those that weren't found.
    pub digits: Vec<Digit>,
    /// The numbers that each square can still have, as bits from 0 for a 1.
    pub possible: Vec<u32>,
}

/// Fills in numbers as far as a difficulty goes.
///
/// The clues are the signs or bars of each square, row by row.
#[doc(alias = "solver_state")]
pub(super) fn solve(
    mode: Mode,
    clues: &[Sides],
    digits: Vec<Digit>,
    difficulty: Difficulty,
    log: &mut SolverLog,
) -> Solution {
    let size = digits.len().isqrt();
    let mut rules = Rules::new(mode, size, clues);
    let mut solver = LatinSolver::new(digits, size);
    std::mem::swap(&mut solver.log, log);
    let outcome = solver.solve(difficulty as usize, &LEVELS, &mut rules);
    std::mem::swap(&mut solver.log, log);
    let possible = (0..size * size).map(|square| {
        let numbers = (0..size).filter(|n| solver.is_possible(square % size, square / size, n + 1));
        numbers.fold(0, |set, n| set | 1 << n)
    });
    Solution {
        outcome,
        possible: possible.collect(),
        digits: solver.into_grid(),
    }
}

/// Column and row.
type Square = (usize, usize);

/// Two squares with a sign between them.
#[doc(alias = "solver_link")]
struct Link {
    greater: Square,
    lesser: Square,
}

/// The rules for signs and bars.
#[doc(alias = "solver_ctx")]
struct Rules<'a> {
    mode: Mode,
    /// Rows, columns and numbers.
    size: usize,
    clues: &'a [Sides],
    /// The signs. Bars aren't here.
    links: Vec<Link>,
}

/// A square, for the log: from 1, as the player counts.
struct Name(Square);

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({},{})", self.0.0 + 1, self.0.1 + 1)
    }
}

/// Rules out a number, if it wasn't yet, and logs why. Returns whether it did.
fn rule_out(solver: &mut LatinSolver, at: Square, n: usize, why: fmt::Arguments<'_>) -> bool {
    if !solver.is_possible(at.0, at.1, n) {
        return false;
    }
    solver.log.line(why);
    let name = Name(at);
    solver.log.line(format_args!("  ruling out {n} at {name}"));
    solver.rule_out(at.0, at.1, n);
    true
}

/// The least and the greatest number that a square can have. If it can have none,
/// the least is above all numbers, and the greatest is 1.
#[doc(alias = "solver_nminmax")]
fn range(solver: &LatinSolver, (x, y): Square) -> (usize, usize) {
    let size = solver.order();
    let digit = usize::from(solver.grid()[y * size + x]);
    if digit > 0 {
        return (digit, digit);
    }
    let mut possible = (1..=size).filter(|&n| solver.is_possible(x, y, n));
    let least = possible.next();
    let most = possible.next_back().or(least);
    (least.unwrap_or(size + 1), most.unwrap_or(1))
}

impl<'a> Rules<'a> {
    #[doc(alias = "new_ctx")]
    fn new(mode: Mode, size: usize, clues: &'a [Sides]) -> Self {
        let mut links = Vec::new();
        if mode == Mode::Unequal {
            for greater in squares(size) {
                for side in Side::ALL {
                    if clues[greater.1 * size + greater.0].has(side)
                        && let Some(lesser) = neighbour(size, greater, side)
                    {
                        links.push(Link { greater, lesser });
                    }
                }
            }
        }
        Self {
            mode,
            size,
            clues,
            links,
        }
    }

    /// The squares around one, and whether there is a bar between.
    fn around(&self, (x, y): Square) -> impl Iterator<Item = (Square, bool)> + use<> {
        let (size, clues) = (self.size, self.clues[y * self.size + x]);
        let sides = Side::ALL.into_iter();
        sides.filter_map(move |side| Some((neighbour(size, (x, y), side)?, clues.has(side))))
    }

    /// Rules out numbers that are too low or too high for a sign.
    #[doc(alias = "solver_links")]
    fn deduce_links(&self, solver: &mut LatinSolver) -> usize {
        let mut count = 0;
        for &Link { greater, lesser } in &self.links {
            let most = range(solver, greater).1;
            let least = range(solver, lesser).0;
            let (high, low) = (Name(greater), Name(lesser));
            let mut rule_out = |at, n| {
                let why = format_args!("link elimination, {high} > {low}:");
                count += usize::from(rule_out(solver, at, n, why));
            };
            for n in 1..=self.size {
                if n <= least {
                    rule_out(greater, n);
                }
                if n >= most {
                    rule_out(lesser, n);
                }
            }
        }
        count
    }

    /// Rules out numbers next to those that are known.
    #[doc(alias = "solver_adjacent")]
    fn deduce_adjacent(&self, solver: &mut LatinSolver) -> usize {
        let mut count = 0;
        for at in squares(self.size) {
            let digit = usize::from(solver.grid()[at.1 * self.size + at.0]);
            if digit == 0 {
                continue;
            }
            for (next, has_bar) in self.around(at) {
                let bar = if has_bar { "|" } else { "!|" };
                for n in (1..=self.size).filter(|n| (n.abs_diff(digit) == 1) != has_bar) {
                    let (at, next_name) = (Name(at), Name(next));
                    let why = format_args!("adjacent elimination, {at}:{digit} {bar} {next_name}:");
                    count += usize::from(rule_out(solver, next, n, why));
                }
            }
        }
        count
    }

    /// Rules out numbers that go with none that the square next to them can have.
    #[doc(alias = "solver_adjacent_set")]
    fn deduce_adjacent_sets(&self, solver: &mut LatinSolver) -> usize {
        let mut count = 0;
        for at in squares(self.size) {
            for (next, has_bar) in self.around(at) {
                let bar = if has_bar { "|" } else { "!|" };
                for n in 1..=self.size {
                    let mut others = (1..=self.size).filter(|&other| other != n);
                    if others.any(|other| {
                        (n.abs_diff(other) == 1) == has_bar && solver.is_possible(at.0, at.1, other)
                    }) {
                        continue;
                    }
                    let (at, next_name) = (Name(at), Name(next));
                    let why =
                        format_args!("adjacent possible elimination, {at} {bar} {next_name}:");
                    count += usize::from(rule_out(solver, next, n, why));
                }
            }
        }
        count
    }
}

/// All squares, column by column.
fn squares(size: usize) -> impl Iterator<Item = Square> {
    (0..size).flat_map(move |x| (0..size).map(move |y| (x, y)))
}

impl LatinRules for Rules<'_> {
    #[doc(alias("solver_easy", "solver_set"))]
    fn deduce(&mut self, solver: &mut LatinSolver, level: usize) -> Deduction {
        let count = if level == Difficulty::Easy as usize {
            match self.mode {
                Mode::Unequal => self.deduce_links(solver),
                Mode::Adjacent => self.deduce_adjacent(solver),
            }
        } else if level == Difficulty::Tricky as usize && self.mode == Mode::Adjacent {
            self.deduce_adjacent_sets(solver)
        } else {
            0
        };
        count.into()
    }

    #[doc(alias = "unequal_valid")]
    fn is_valid(&mut self, solver: &mut LatinSolver) -> bool {
        let size = self.size;
        let digit = |solver: &LatinSolver, (x, y): Square| solver.grid()[y * size + x];
        for &Link { greater, lesser } in &self.links {
            let (high, low) = (digit(solver, greater), digit(solver, lesser));
            if high <= low {
                let (greater, lesser) = (Name(greater), Name(lesser));
                solver.log.line(format_args!(
                    "{greater}:{high} should be greater than {lesser}:{low}, but is not"
                ));
                return false;
            }
        }
        if self.mode == Mode::Unequal {
            return true;
        }
        // C leaves out the last row and column, so bars along them aren't checked.
        for at in squares(size).filter(|&(x, y)| x + 1 < size && y + 1 < size) {
            let n = digit(solver, at);
            for (next, has_bar) in self.around(at) {
                let other = digit(solver, next);
                if (n.abs_diff(other) == 1) == has_bar {
                    continue;
                }
                let (at, next) = (Name(at), Name(next));
                let what = if has_bar {
                    "do not have adjacent values, but should"
                } else {
                    "have adjacent values, but should not"
                };
                solver
                    .log
                    .line(format_args!("{at}:{n} and {next}:{other} {what}"));
                return false;
            }
        }
        true
    }
}
