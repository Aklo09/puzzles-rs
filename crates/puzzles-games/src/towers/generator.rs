//! Makes puzzles: takes away heights and numbers for as long as the rest can be
//! solved.

use puzzles_core::latin::{self, Digit, Outcome};
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::solver::{count_seen, solve};
use super::{Difficulty, square_from};

/// A puzzle and its solution.
pub(super) struct Generated {
    /// Around the grid (see [`square_from`]), 0 for none.
    pub numbers: Vec<u8>,
    /// The heights that are given, 0 for none.
    pub given: Vec<Digit>,
    pub solution: Vec<Digit>,
}

/// Makes a puzzle that needs a difficulty. No smaller one is enough.
#[doc(alias = "new_game_desc")]
pub(super) fn generate(size: usize, difficulty: Difficulty, rng: &mut RandomState) -> Generated {
    // Puzzles this small are never harder.
    let difficulty = if size <= 3 {
        difficulty.min(Difficulty::Hard)
    } else {
        difficulty
    };
    let needs = |numbers: &[u8], given: &[Digit]| {
        let log = &mut SolverLog::quiet();
        match solve(numbers, given.to_vec(), difficulty, log).0 {
            Outcome::Solved { difficulty } => Some(difficulty),
            _ => None,
        }
    };

    loop {
        let solution = latin::generate(size, rng);
        let mut numbers: Vec<_> = (0..4 * size)
            .map(|clue| {
                let heights = (0..size).map(|i| {
                    let (x, y) = square_from(size, clue, i);
                    solution[y * size + x]
                });
                count_seen(heights) as u8
            })
            .collect();

        // Small easy grids can be empty, which is nice.
        if difficulty == Difficulty::Easy
            && size <= 5
            && needs(&numbers, &vec![0; size * size]).is_none()
        {
            continue;
        }

        let mut given = solution.clone();
        let mut order: Vec<_> = (0..size * size).collect();
        rng.shuffle(&mut order);
        for square in order {
            let height = std::mem::take(&mut given[square]);
            if needs(&numbers, &given).is_none() {
                given[square] = height;
            }
        }
        // Easy puzzles keep all numbers.
        if difficulty > Difficulty::Easy {
            let mut order: Vec<_> = (0..4 * size).collect();
            rng.shuffle(&mut order);
            for clue in order {
                let number = std::mem::take(&mut numbers[clue]);
                if needs(&numbers, &given).is_none() {
                    numbers[clue] = number;
                }
            }
        }

        if needs(&numbers, &given) == Some(difficulty as usize) {
            return Generated {
                numbers,
                given,
                solution,
            };
        }
    }
}
