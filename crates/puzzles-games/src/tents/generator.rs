//! Tents' generator. It places tents at random, finds each a square for its
//! tree, and starts again until the solver needs the right difficulty.

use puzzles_core::matching::Matcher;
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::Difficulty;
use super::board::{Size, Square, count_tents};
use super::solver::{Outcome, solve};

/// A puzzle with its solution.
pub(super) struct Puzzle {
    /// The trees and tents.
    pub squares: Vec<Square>,
    /// The number of tents in each column, then in each row.
    pub numbers: Vec<i32>,
}

/// Generates a puzzle of at least 4 × 4 squares.
#[doc(alias = "new_game_desc")]
pub(super) fn generate(size: Size, difficulty: Difficulty, rng: &mut RandomState) -> Puzzle {
    // 4 × 4 has no Tricky puzzles.
    let difficulty = if size.w <= 4 && size.h <= 4 {
        Difficulty::Easy
    } else {
        difficulty
    };
    let easier = match difficulty {
        Difficulty::Easy => None,
        Difficulty::Tricky => Some(Difficulty::Easy),
    };
    let mut matcher = Matcher::new();
    let mut log = SolverLog::quiet();
    loop {
        let Some(squares) = place(size, &mut matcher, rng) else {
            continue;
        };
        // An empty column or row would only look ugly.
        if (size.lines()).any(|mut line| line.all(|i| squares[i] == Square::Blank)) {
            continue;
        }
        let numbers: Vec<i32> = (count_tents(size, &squares).into_iter())
            .map(|count| count as i32)
            .collect();
        let puzzle: Vec<Square> = (squares.iter())
            .map(|&square| match square {
                Square::Tree => Square::Tree,
                _ => Square::Blank,
            })
            .collect();
        let mut outcome = |rules| solve(size, &puzzle, &numbers, rules, &mut log).0;
        if outcome(easier) == Outcome::Stuck && outcome(Some(difficulty)) == Outcome::Solved {
            return Puzzle { squares, numbers };
        }
    }
}

/// Places a tent for every five squares, none next to another, and a tree for
/// each. Returns `None` if they don't fit.
fn place(size: Size, matcher: &mut Matcher, rng: &mut RandomState) -> Option<Vec<Square>> {
    let area = size.area();
    let mut missing = area / 5;
    let mut squares = vec![Square::Blank; area];
    let mut order: Vec<usize> = (0..area).collect();
    // The squares next to tents, numbered as they are found, for the trees.
    let mut places = vec![None; area];
    let mut place_count = 0;
    for i in 0..area {
        if missing == 0 {
            break;
        }
        if i + missing > area {
            return None;
        }
        order.swap(i, i + rng.upto((area - i) as u32) as usize);
        let square = order[i];
        if size.around(square).any(|i| squares[i] == Square::Tent) {
            continue;
        }
        squares[square] = Square::Tent;
        for (_, next) in size.neighbours(square) {
            if places[next].is_none() {
                places[next] = Some(place_count);
                place_count += 1;
            }
        }
        missing -= 1;
    }
    if missing > 0 {
        return None;
    }

    let tents: Vec<usize> = (0..area).filter(|&i| squares[i] == Square::Tent).collect();
    let pairs = matcher.run(
        tents.len(),
        place_count,
        |tent| {
            let around = size.neighbours(tents[tent]);
            around.filter_map(|(_, next)| places[next])
        },
        Some(rng),
    );
    if pairs < tents.len() {
        return None;
    }
    let tent_of = matcher.right_to_left();
    for (square, place) in squares.iter_mut().zip(&places) {
        if place.is_some_and(|place: usize| tent_of[place].is_some()) {
            *square = Square::Tree;
        }
    }
    Some(squares)
}
