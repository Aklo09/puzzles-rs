//! Finds the numbers from the clues of the blocks, on top of the solver for Latin
//! squares.

use puzzles_core::latin::{Deduction, Digit, LatinRules, LatinSolver, Levels, Outcome};
use puzzles_core::solver_log::SolverLog;

use super::Difficulty;
use super::blocks::{Block, Blocks, Clue, Op};

/// What the solver for Latin squares does at each difficulty.
const LEVELS: Levels = Levels {
    simple: Difficulty::Easy as usize,
    set: Difficulty::Hard as usize,
    extreme_set: Difficulty::Extreme as usize,
    forcing: Difficulty::Extreme as usize,
    recursive: Difficulty::Unreasonable as usize,
};

/// Fills in the grid as far as a difficulty goes. Returns how that ended, and the grid.
///
/// A puzzle that can be solved with less than `difficulty` may still count as needing
/// it. To find how hard it is, try each difficulty from the easiest.
#[doc(alias = "solver")]
pub(super) fn solve(
    blocks: &Blocks,
    difficulty: Difficulty,
    log: &mut SolverLog,
) -> (Outcome, Vec<Digit>) {
    let size = blocks.size;
    let mut solver = LatinSolver::new(vec![0; size * size], size);
    let mut rules = Rules { blocks, difficulty };
    std::mem::swap(&mut solver.log, log);
    let outcome = solver.solve(difficulty as usize, &LEVELS, &mut rules);
    std::mem::swap(&mut solver.log, log);
    (outcome, solver.into_grid())
}

/// Numbers as bits, from 1 for a 1.
type Numbers = u16;

fn numbers(set: Numbers) -> impl Iterator<Item = usize> {
    (1..Numbers::BITS as usize).filter(move |n| set & 1 << n != 0)
}

/// The rules for the clues.
#[doc(alias = "solver_ctx")]
struct Rules<'a> {
    blocks: &'a Blocks,
    /// Of the whole solve, not of a single deduction.
    difficulty: Difficulty,
}

/// A clue that can be used, with what is known about its block.
struct Known {
    clue: Clue,
    /// Column and row of each square.
    places: Vec<(usize, usize)>,
    /// The numbers that each square can still have.
    possible: Vec<Numbers>,
}

impl Known {
    fn new(solver: &LatinSolver, block: &Block) -> Option<Self> {
        let size = solver.order();
        let places = block.squares.iter().map(|&s| (s % size, s / size));
        let places: Vec<_> = places.collect();
        let possible = places.iter().map(|&(x, y)| {
            let possible = (1..=size).filter(|&n| solver.is_possible(x, y, n));
            possible.fold(0, |set, n| set | 1 << n)
        });
        Some(Self {
            clue: block.clue?,
            possible: possible.collect(),
            places,
        })
    }

    /// Finds every way to fill the block that fits the clue.
    fn each_way(&self, size: usize, mut found: impl FnMut(&[usize])) {
        let Clue { op, value } = self.clue;
        match op {
            Op::Add | Op::Mul => self.fill(&mut Vec::new(), value, &mut found),
            Op::Sub | Op::Div => {
                let &[first, second] = self.possible.as_slice() else {
                    return;
                };
                for low in 1..=size {
                    let high = match op {
                        Op::Sub => value.saturating_add(low as u64),
                        _ => value.saturating_mul(low as u64),
                    };
                    if !(1..=size as u64).contains(&high) {
                        continue;
                    }
                    let high = high as usize;
                    for (a, b) in [(low, high), (high, low)] {
                        if first & 1 << a != 0 && second & 1 << b != 0 {
                            found(&[a, b]);
                        }
                    }
                }
            }
        }
    }

    /// Fills the squares after some that are filled, for sums and products. What is
    /// `left` of the value has to come from them.
    fn fill(&self, filled: &mut Vec<usize>, left: u64, found: &mut impl FnMut(&[usize])) {
        let at = filled.len();
        let is_sum = self.clue.op == Op::Add;
        let (Some(&possible), Some(&(x, y))) = (self.possible.get(at), self.places.get(at)) else {
            if left == u64::from(!is_sum) {
                found(filled);
            }
            return;
        };
        for n in numbers(possible) {
            let value = n as u64;
            let left = if is_sum {
                left.checked_sub(value)
            } else {
                left.is_multiple_of(value).then(|| left / value)
            };
            let Some(left) = left else {
                continue;
            };
            let mut before = filled.iter().zip(&self.places);
            if before.any(|(&other, &(ox, oy))| other == n && (ox == x || oy == y)) {
                continue;
            }
            filled.push(n);
            self.fill(filled, left, found);
            filled.pop();
        }
    }

    /// Writes which clue is used, before the first thing that is found with it.
    fn log_once(&self, log: &mut SolverLog, is_logged: &mut bool) {
        if !std::mem::replace(is_logged, true) {
            let (x, y) = self.places[0];
            log.line(format_args!("using clue at ({},{}):", x + 1, y + 1));
        }
    }
}

impl Rules<'_> {
    /// Rules out numbers in the blocks that no way to fill them has.
    ///
    /// The easy way doesn't look at which square of the block a number is in.
    #[doc(alias = "solver_common")]
    fn deduce_inside(&self, solver: &mut LatinSolver, is_easy: bool) -> Deduction {
        let size = self.blocks.size;
        let mut result = Deduction::None;
        for block in &self.blocks.list {
            let Some(known) = Known::new(solver, block) else {
                continue;
            };
            let mut found = vec![0; block.squares.len()];
            known.each_way(size, |way| {
                for (set, &n) in found.iter_mut().zip(way) {
                    *set |= 1 << n;
                }
            });
            if is_easy {
                let all = found.iter().fold(0, |all, set| all | set);
                found.fill(all);
            }

            let mut is_logged = false;
            for ((&(x, y), possible), found) in known.places.iter().zip(&known.possible).zip(found)
            {
                for n in numbers(possible & !found) {
                    known.log_once(&mut solver.log, &mut is_logged);
                    let (at_x, at_y) = (x + 1, y + 1);
                    solver
                        .log
                        .line(format_args!("  ruling out {n} at ({at_x},{at_y})"));
                    solver.rule_out(x, y, n);
                    result = Deduction::Progress;
                }
            }
        }
        result
    }

    /// Rules out numbers in the rest of a column or row that every way to fill a block
    /// has there.
    #[doc(alias = "solver_common")]
    fn deduce_outside(&self, solver: &mut LatinSolver) -> Deduction {
        let size = self.blocks.size;
        for (index, block) in self.blocks.list.iter().enumerate() {
            let Some(known) = Known::new(solver, block) else {
                continue;
            };
            // The columns, then the rows.
            let all: Numbers = (1..=size).fold(0, |set, n| set | 1 << n);
            let mut needed = vec![all; 2 * size];
            known.each_way(size, |way| {
                let mut has = vec![0; 2 * size];
                for (&n, &(x, y)) in way.iter().zip(&known.places) {
                    has[x] |= 1 << n;
                    has[size + y] |= 1 << n;
                }
                for (needed, has) in needed.iter_mut().zip(has) {
                    *needed &= has;
                }
            });

            let mut is_logged = false;
            for (line, needed) in needed.into_iter().enumerate() {
                for n in numbers(needed) {
                    let mut is_line_logged = false;
                    for i in 0..size {
                        let (x, y) = if line < size {
                            (line, i)
                        } else {
                            (i, line - size)
                        };
                        let is_inside = self.blocks.of[y * size + x] == index;
                        if is_inside || !solver.is_possible(x, y, n) {
                            continue;
                        }
                        known.log_once(&mut solver.log, &mut is_logged);
                        if !std::mem::replace(&mut is_line_logged, true) {
                            let name = if line < size { "column" } else { "row" };
                            let number = line % size + 1;
                            solver
                                .log
                                .line(format_args!("  this clue requires {n} in {name} {number}:"));
                        }
                        let (at_x, at_y) = (x + 1, y + 1);
                        solver
                            .log
                            .line(format_args!("   ruling out {n} at ({at_x},{at_y})"));
                        solver.rule_out(x, y, n);
                    }
                }
            }
            if is_logged {
                // Easier deductions may go on from here.
                return Deduction::Progress;
            }
        }
        Deduction::None
    }
}

impl LatinRules for Rules<'_> {
    #[doc(alias("solver_easy", "solver_normal", "solver_hard"))]
    fn deduce(&mut self, solver: &mut LatinSolver, level: usize) -> Deduction {
        const EASY: usize = Difficulty::Easy as usize;
        const NORMAL: usize = Difficulty::Normal as usize;
        const HARD: usize = Difficulty::Hard as usize;
        match level {
            // The next level finds all that this does.
            EASY if self.difficulty > Difficulty::Easy => Deduction::None,
            EASY => self.deduce_inside(solver, true),
            NORMAL => self.deduce_inside(solver, false),
            HARD => self.deduce_outside(solver),
            _ => Deduction::None,
        }
    }

    #[doc(alias = "keen_valid")]
    fn is_valid(&mut self, solver: &mut LatinSolver) -> bool {
        let size = self.blocks.size;
        for block in &self.blocks.list {
            let Some(Clue { op, value }) = block.clue else {
                continue;
            };
            let numbers: Vec<_> = block.squares.iter().map(|&s| solver.grid()[s]).collect();
            if op.result(&numbers) == Some(value) {
                continue;
            }
            if solver.log.enabled() {
                let (x, y) = (block.squares[0] % size + 1, block.squares[0] / size + 1);
                let log = &mut solver.log;
                log.line(format_args!("clue at ({x},{y}) is violated"));
                let name = match op {
                    Op::Add => "addition",
                    Op::Sub => "subtraction",
                    Op::Mul => "multiplication",
                    Op::Div => "division",
                };
                let numbers: Vec<_> = numbers.iter().map(ToString::to_string).collect();
                let numbers = numbers.join(" ");
                log.line(format_args!(
                    "  ({name} clue with target {value} containing [ {numbers} ]"
                ));
            }
            return false;
        }
        true
    }
}
