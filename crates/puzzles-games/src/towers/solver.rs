//! Finds the heights of towers from the numbers around them, on top of the solver
//! for Latin squares.

use std::fmt;

use puzzles_core::latin::{Deduction, Digit, LatinRules, LatinSolver, Levels, Outcome};
use puzzles_core::solver_log::SolverLog;

use super::{Difficulty, Side, square_from};

/// What the solver for Latin squares does at each difficulty.
const LEVELS: Levels = Levels {
    simple: Difficulty::Easy as usize,
    set: Difficulty::Hard as usize,
    extreme_set: Difficulty::Extreme as usize,
    forcing: Difficulty::Extreme as usize,
    recursive: Difficulty::Unreasonable as usize,
};

/// Fills in a grid as far as a difficulty goes. Returns how that ended, and the
/// grid.
///
/// The numbers are around the grid (see [`square_from`]), 0 for none.
#[doc(alias = "solver")]
pub(super) fn solve(
    numbers: &[u8],
    grid: Vec<Digit>,
    difficulty: Difficulty,
    log: &mut SolverLog,
) -> (Outcome, Vec<Digit>) {
    let size = numbers.len() / 4;
    let mut rules = Rules {
        size,
        numbers,
        has_started: false,
    };
    let mut solver = LatinSolver::new(grid, size);
    std::mem::swap(&mut solver.log, log);
    let outcome = solver.solve(difficulty as usize, &LEVELS, &mut rules);
    std::mem::swap(&mut solver.log, log);
    (outcome, solver.into_grid())
}

/// The rules for the numbers.
#[doc(alias = "solver_ctx")]
struct Rules<'a> {
    /// Rows, columns and heights.
    size: usize,
    numbers: &'a [u8],
    /// The numbers that face each other were looked at, which is done once.
    has_started: bool,
}

/// The text before what a deduction finds, written with the first of that.
struct Heading<'a> {
    text: Option<fmt::Arguments<'a>>,
}

impl Heading<'_> {
    /// Rules out a height, if it wasn't yet.
    fn rule_out(&mut self, solver: &mut LatinSolver, (x, y): (usize, usize), n: usize) -> bool {
        if !solver.is_possible(x, y, n) {
            return false;
        }
        if solver.log.enabled() {
            if let Some(text) = self.text.take() {
                solver.log.line(text);
            }
            let (x, y) = (x + 1, y + 1);
            solver
                .log
                .line(format_args!("  ruling out {n} at ({x},{y})"));
        }
        solver.rule_out(x, y, n);
        true
    }
}

const fn progress(has_changed: bool) -> Deduction {
    if has_changed {
        Deduction::Progress
    } else {
        Deduction::None
    }
}

impl Rules<'_> {
    /// All numbers, with their index.
    fn numbers(&self) -> impl Iterator<Item = (usize, usize)> + use<'_> {
        let numbers = self.numbers.iter().map(|&number| usize::from(number));
        numbers.enumerate().filter(|&(_, number)| number > 0)
    }

    /// Places the highest tower where two numbers face each other that together are
    /// one more than the size: then it is as far from each as the number says.
    fn start(&self, solver: &mut LatinSolver) -> Deduction {
        let size = self.size;
        let mut found = Deduction::None;
        for clue in (0..size).chain(2 * size..3 * size) {
            let number = usize::from(self.numbers[clue]);
            let facing = usize::from(self.numbers[clue + size]);
            if number == 0 || facing == 0 || number + facing != size + 1 {
                continue;
            }
            let (x, y) = square_from(size, clue, number - 1);
            if !solver.is_possible(x, y, size) {
                found = Deduction::Contradiction;
                continue;
            }
            if solver.log.enabled() {
                let line = if clue < size { "column" } else { "row" };
                let index = clue % size + 1;
                solver
                    .log
                    .line(format_args!("facing clues on {line} {index} are maximal:"));
                let (x, y) = (x + 1, y + 1);
                solver
                    .log
                    .line(format_args!("  placing {size} at ({x},{y})"));
            }
            solver.place(x, y, size);
            found = Deduction::Progress;
        }
        found
    }

    /// Rules out heights that are too low next to a number, or too high near it.
    #[doc(alias = "solver_easy")]
    fn deduce_easy(&mut self, solver: &mut LatinSolver) -> Deduction {
        if !self.has_started {
            self.has_started = true;
            let found = self.start(solver);
            if found != Deduction::None {
                return found;
            }
        }

        let size = self.size;
        let mut has_changed = false;
        for (clue, number) in self.numbers() {
            let square = |i| square_from(size, clue, i);
            let name = Name { size, clue };
            // Where each height is, from the number, or `size`.
            let mut place = vec![size; size + 1];
            for i in 0..size {
                let (x, y) = square(i);
                place[usize::from(solver.grid()[y * size + x])] = i;
            }

            // The highest towers in view, down to the first that isn't placed.
            let mut nearest = size;
            let mut seen = 0;
            for n in (1..=size).rev() {
                if place[n] == size {
                    break;
                }
                if place[n] < nearest {
                    nearest = place[n];
                    seen += 1;
                }
            }
            if number == seen + 1 && nearest > 1 {
                // Only one more is in view, so it is right at the number, and higher
                // than all before the next in view.
                let mut heading = Heading {
                    text: Some(format_args!("clue {name} is nearly filled:")),
                };
                let lower = (1..=size).filter(|&n| place[n] == size || place[n] < nearest);
                for n in lower.take(nearest - 1) {
                    has_changed |= heading.rule_out(solver, square(0), n);
                }
            }
            if has_changed {
                return Deduction::Progress;
            }

            // A high tower too near would hide too many. Each next lower one can be a
            // square nearer, but for those behind a higher one, which don't count.
            let mut heading = Heading {
                text: Some(format_args!("lower bounds for clue {name}:")),
            };
            let mut hidden = number - 1;
            for n in (1..=size).rev() {
                // C doesn't look at the next higher one.
                let is_behind = |higher: usize| place[higher] < place[n];
                if place[n] < size && (n + 2..=size).any(is_behind) {
                    continue;
                }
                for i in 0..hidden {
                    has_changed |= heading.rule_out(solver, square(i), n);
                }
                hidden = hidden.saturating_sub(1);
            }
        }
        progress(has_changed)
    }

    /// Rules out heights that no way to fill a line has, for each number.
    #[doc(alias = "solver_hard")]
    fn deduce_hard(&self, solver: &mut LatinSolver) -> Deduction {
        let size = self.size;
        for (clue, number) in self.numbers() {
            let squares: Vec<_> = (0..size).map(|i| square_from(size, clue, i)).collect();
            let possible: Vec<_> = squares
                .iter()
                .map(|&(x, y)| {
                    let heights = (1..=size).filter(|&n| solver.is_possible(x, y, n));
                    heights.fold(0, |set, n| set | 1 << n)
                })
                .collect();
            let mut found = vec![0; size];
            let line = Line {
                used: 0,
                highest: 0,
                left: number,
            };
            line.fill(&possible, &mut found);

            let name = Name { size, clue };
            let mut heading = Heading {
                text: Some(format_args!("exhaustive analysis of clue {name}:")),
            };
            for (&square, set) in squares.iter().zip(found) {
                let mut has_changed = false;
                for n in (1..=size).filter(|n| set & 1 << n == 0) {
                    has_changed |= heading.rule_out(solver, square, n);
                }
                if has_changed {
                    // Easier deductions may go on from here.
                    return Deduction::Progress;
                }
            }
        }
        Deduction::None
    }
}

impl LatinRules for Rules<'_> {
    fn deduce(&mut self, solver: &mut LatinSolver, level: usize) -> Deduction {
        if level == Difficulty::Easy as usize {
            self.deduce_easy(solver)
        } else if level == Difficulty::Hard as usize {
            self.deduce_hard(solver)
        } else {
            Deduction::None
        }
    }

    #[doc(alias = "towers_valid")]
    fn is_valid(&mut self, solver: &mut LatinSolver) -> bool {
        let size = self.size;
        for (clue, number) in self.numbers() {
            let heights = (0..size).map(|i| {
                let (x, y) = square_from(size, clue, i);
                solver.grid()[y * size + x]
            });
            if count_seen(heights) != number {
                let name = Name { size, clue };
                solver.log.line(format_args!("clue {name} is violated"));
                return false;
            }
        }
        true
    }
}

/// How many towers are in view: those higher than all before.
pub(super) fn count_seen(heights: impl Iterator<Item = Digit>) -> usize {
    let mut highest = 0;
    let mut seen = 0;
    for height in heights {
        if height > highest {
            highest = height;
            seen += 1;
        }
    }
    seen
}

/// The squares of a line that are filled, from its number on.
#[derive(Clone, Copy)]
struct Line {
    /// The heights that are there, as bits.
    used: u16,
    highest: usize,
    /// How many more towers have to be in view.
    left: usize,
}

impl Line {
    /// Fills the squares left in every way that is possible, and adds the heights of
    /// each to `found`. Returns whether there is one.
    fn fill(self, possible: &[u16], found: &mut [u16]) -> bool {
        let ([first, rest @ ..], [found, found_after @ ..]) = (possible, found) else {
            return self.left == 0;
        };
        let mut is_possible = false;
        for n in (1..u16::BITS as usize).filter(|n| first & !self.used & 1 << n != 0) {
            let mut next = self;
            next.used |= 1 << n;
            if n > self.highest {
                if self.left == 0 {
                    break;
                }
                next.highest = n;
                next.left -= 1;
            }
            if next.fill(rest, found_after) {
                *found |= 1 << n;
                is_possible = true;
            }
        }
        is_possible
    }
}

/// Which number it is, for the log.
#[doc(alias = "cluepos")]
struct Name {
    size: usize,
    clue: usize,
}

impl fmt::Display for Name {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let side = match Side::of(self.size, self.clue) {
            Side::Top => "above column",
            Side::Bottom => "below column",
            Side::Left => "left of row",
            Side::Right => "right of row",
        };
        write!(f, "{side} {}", self.clue % self.size + 1)
    }
}
