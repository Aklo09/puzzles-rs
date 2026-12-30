//! Makes puzzles: adds numbers and signs to an empty grid until it can be solved,
//! then takes away those that aren't needed.

use puzzles_core::latin::{self, Digit, Outcome};
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::solver::{self, Solution};
use super::{Difficulty, Mode, Side, Sides, neighbour};

/// How many puzzles to make before one that is too easy will do.
#[doc(alias = "MAXTRIES")]
const MAX_TRIES: usize = 50;

/// A puzzle and its solution, row by row.
pub(super) struct Generated {
    /// The numbers that are given, 0 for none.
    pub given: Vec<Digit>,
    /// The signs or bars of each square.
    pub clues: Vec<Sides>,
    pub solution: Vec<Digit>,
}

/// Something that a puzzle can tell, with the index of the square.
#[derive(Clone, Copy)]
enum Clue {
    Number(usize),
    /// The square is greater than the one on this side.
    Sign(usize, Side),
}

impl Clue {
    const fn square(self) -> usize {
        match self {
            Self::Number(square) | Self::Sign(square, _) => square,
        }
    }
}

/// Makes a puzzle that needs a difficulty, or an easier one if that takes too long.
#[doc(alias = "new_game_desc")]
pub(super) fn generate(
    size: usize,
    mode: Mode,
    difficulty: Difficulty,
    rng: &mut RandomState,
) -> Generated {
    let area = size * size;
    let signs = [Side::Left, Side::Down, Side::Right, Side::Up];
    let signs = signs
        .iter()
        .flat_map(|&side| (0..area).map(move |square| Clue::Sign(square, side)));
    let mut order: Vec<_> = (0..area).map(Clue::Number).chain(signs).collect();

    let mut tries = 1;
    loop {
        let solution = latin::generate(size, rng);
        let (numbers, signs) = order.split_at_mut(area);
        rng.shuffle(numbers);
        rng.shuffle(signs);

        let mut puzzle = Generated {
            given: vec![0; area],
            clues: match mode {
                Mode::Unequal => vec![Sides::empty(); area],
                Mode::Adjacent => bars(size, &solution),
            },
            solution,
        };
        puzzle.assemble(mode, &order, difficulty);
        puzzle.strip(mode, &order, difficulty);

        let is_too_easy = difficulty.easier().is_some_and(|easier| {
            let outcome = puzzle.solve(mode, puzzle.given.clone(), easier).outcome;
            matches!(outcome, Outcome::Solved { .. } | Outcome::Ambiguous)
        });
        if !is_too_easy || tries == MAX_TRIES {
            return puzzle;
        }
        tries += 1;
    }
}

/// The bars between all numbers that are one apart.
#[doc(alias = "add_adjacent_flags")]
fn bars(size: usize, solution: &[Digit]) -> Vec<Sides> {
    let bars = solution.iter().enumerate().map(|(square, &digit)| {
        let mut bars = Sides::empty();
        for side in Side::ALL {
            let next = neighbour(size, (square % size, square / size), side);
            if next.is_some_and(|(x, y)| solution[y * size + x].abs_diff(digit) == 1) {
                bars.toggle(side.flag());
            }
        }
        bars
    });
    bars.collect()
}

impl Generated {
    fn size(&self) -> usize {
        self.solution.len().isqrt()
    }

    fn solve(&self, mode: Mode, digits: Vec<Digit>, difficulty: Difficulty) -> Solution {
        let log = &mut SolverLog::quiet();
        solver::solve(mode, &self.clues, digits, difficulty, log)
    }

    /// Whether a sign is right and not there yet.
    fn fits_sign(&self, square: usize, side: Side) -> bool {
        let size = self.size();
        let next = neighbour(size, (square % size, square / size), side);
        !self.clues[square].has(side)
            && next.is_some_and(|(x, y)| self.solution[square] > self.solution[y * size + x])
    }

    /// Adds clues where the most numbers are possible, until the solver is done.
    #[doc(alias("game_assemble", "gg_best_clue", "gg_place_clue"))]
    fn assemble(&mut self, mode: Mode, order: &[Clue], difficulty: Difficulty) {
        let size = self.size();
        // Guessing could find another solution.
        let difficulty = difficulty.min(Difficulty::Extreme);
        let mut known = self.given.clone();
        loop {
            let found = self.solve(mode, known, difficulty);
            known = found.digits;
            if matches!(found.outcome, Outcome::Solved { .. }) {
                return;
            }
            let fits = |clue: &Clue| match *clue {
                Clue::Number(square) => known[square] == 0,
                Clue::Sign(square, side) => mode == Mode::Unequal && self.fits_sign(square, side),
            };
            let best = order.iter().filter(|clue| fits(clue)).max_by_key(|clue| {
                let square = clue.square();
                // C looks at the square with row and column swapped.
                let possible = found.possible[square % size * size + square / size];
                let fewer_signs = 4 - self.clues[square].bits().count_ones();
                (possible.count_ones(), fewer_signs)
            });
            match best {
                Some(&Clue::Number(square)) => {
                    self.given[square] = self.solution[square];
                    known[square] = self.solution[square];
                }
                Some(&Clue::Sign(square, side)) => self.clues[square].toggle(side.flag()),
                // Not while anything is unsolved.
                None => return,
            }
        }
    }

    /// Takes away each clue without which the puzzle can still be solved.
    #[doc(alias("game_strip", "gg_remove_clue"))]
    fn strip(&mut self, mode: Mode, order: &[Clue], difficulty: Difficulty) {
        for &clue in order {
            match clue {
                Clue::Number(square) if self.given[square] > 0 => self.given[square] = 0,
                Clue::Sign(square, side)
                    if mode == Mode::Unequal && self.clues[square].has(side) =>
                {
                    self.clues[square].toggle(side.flag());
                }
                _ => continue,
            }
            let outcome = self.solve(mode, self.given.clone(), difficulty).outcome;
            if matches!(outcome, Outcome::Solved { .. }) {
                continue;
            }
            match clue {
                Clue::Number(square) => self.given[square] = self.solution[square],
                Clue::Sign(square, side) => self.clues[square].toggle(side.flag()),
            }
        }
    }
}
