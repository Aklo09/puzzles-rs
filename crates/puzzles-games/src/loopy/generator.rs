//! Making puzzles: a random loop with all clues, and then as few of them as it takes.

use puzzles_core::grid::Grid;
use puzzles_core::loopgen::{generate_loop, is_on_loop};
use puzzles_core::random::RandomState;

use super::Difficulty;
use super::board::Puzzle;
use super::solver::{Outcome, solve};

/// Makes a puzzle that takes the difficulty's deductions to solve.
///
/// It doesn't return if a grid has no such puzzle. That can only be with a few faces.
// C: loopy.c, new_game_desc()
pub(super) fn generate(
    grid: Grid,
    is_square: bool,
    difficulty: Difficulty,
    rng: &mut RandomState,
) -> Puzzle {
    let clues = vec![None; grid.faces().len()];
    let mut puzzle = Puzzle {
        grid,
        clues,
        is_square,
    };
    loop {
        puzzle.clues = all_clues(&puzzle.grid, rng);
        if !has_one_solution(&puzzle, difficulty) {
            continue;
        }
        remove_clues(&mut puzzle, difficulty, rng);
        let is_too_easy = difficulty
            .easier()
            .is_some_and(|easier| has_one_solution(&puzzle, easier));
        if !is_too_easy {
            return puzzle;
        }
    }
}

/// The clues of all faces for a new random loop.
#[doc(alias = "add_full_clues")]
fn all_clues(grid: &Grid, rng: &mut RandomState) -> Vec<Option<u8>> {
    let colours = generate_loop(grid, rng, None);
    let clue = |face: &puzzles_core::grid::Face| {
        let edges = face.edges.iter().map(|&edge| &grid[edge]);
        Some(edges.filter(|edge| is_on_loop(edge, &colours)).count() as u8)
    };
    grid.faces().iter().map(clue).collect()
}

#[doc(alias = "game_has_unique_soln")]
fn has_one_solution(puzzle: &Puzzle, difficulty: Difficulty) -> bool {
    solve(puzzle, difficulty).0 == Outcome::Solved
}

/// Goes through the clues at random, and takes each one away that isn't needed.
fn remove_clues(puzzle: &mut Puzzle, difficulty: Difficulty, rng: &mut RandomState) {
    let mut faces: Vec<_> = (0..puzzle.clues.len()).collect();
    rng.shuffle(&mut faces);
    for face in faces {
        let clue = puzzle.clues[face].take();
        if !has_one_solution(puzzle, difficulty) {
            puzzle.clues[face] = clue;
        }
    }
}
