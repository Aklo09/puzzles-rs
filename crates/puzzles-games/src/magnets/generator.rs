//! Magnets' generator. It lays dominoes at random, fills them in, and starts again
//! until the solver needs the right difficulty. Then it may take numbers away.

use puzzles_core::laydomino::domino_layout;
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::board::{Charge, Clues, Layout};
use super::solver::{Outcome, Solver, solve};
use super::{Difficulty, Params};

/// A puzzle with its solution.
pub(super) struct Puzzle {
    pub layout: Layout,
    pub clues: Clues,
    /// Per square.
    pub solution: Vec<Charge>,
}

/// Generates a puzzle, for valid parameters.
#[doc(alias("new_game_desc", "gen_game"))]
pub(super) fn generate(params: &Params, rng: &mut RandomState) -> Puzzle {
    let (w, h) = (params.w as usize, params.h as usize);
    loop {
        let layout = Layout {
            w,
            h,
            partner: domino_layout(w, h, rng),
        };
        let solution = loop {
            if let Some(solution) = fill(&layout, rng) {
                break solution;
            }
        };
        let mut clues = Clues::count(&layout, &solution);
        let Some(solved) = solve_exactly(&layout, &clues, params.difficulty) else {
            continue;
        };
        if params.strip_clues {
            strip(&layout, &mut clues, &solved, params.difficulty, rng);
        }
        return Puzzle {
            layout,
            clues,
            solution,
        };
    }
}

/// Makes some dominoes neutral and then puts a magnet on each of the others where
/// it can. Returns `None` if they don't fit.
#[doc(alias = "lay_dominoes")]
fn fill(layout: &Layout, rng: &mut RandomState) -> Option<Vec<Charge>> {
    let area = layout.area();
    let mut order: Vec<usize> = (0..area).collect();
    rng.shuffle(&mut order);
    // Too many magnets make a puzzle too easy, and too many neutral dominoes make
    // it unsolvable if it is large.
    let neutral_count = if area > 100 { 5 } else { area / 10 };

    let mut log = SolverLog::quiet();
    let mut solver = Solver::new(layout, &mut log);
    for (i, square) in order.into_iter().enumerate() {
        if solver.charges[square].is_some() {
            continue;
        }
        let mut poles = Charge::POLES.into_iter();
        let charge = poles
            .find(|&pole| i >= neutral_count && solver.is_possible(square, pole))
            .unwrap_or(Charge::Neutral);
        solver.fill(square, charge, "layout", None).ok()?;
        // C's `solve_unnumbered`.
        solver.fill_dominoes().ok()?;
    }
    solver.charges.into_iter().collect()
}

/// Solves a puzzle that needs the rules of a difficulty. Returns `None` if easier
/// ones are enough, or these aren't.
#[doc(alias = "check_difficulty")]
fn solve_exactly(
    layout: &Layout,
    clues: &Clues,
    difficulty: Difficulty,
) -> Option<Vec<Option<Charge>>> {
    let mut log = SolverLog::quiet();
    let mut start = vec![None; layout.area()];
    if difficulty == Difficulty::Tricky {
        let (outcome, charges) = solve(layout, clues, &start, Difficulty::Easy, &mut log);
        if outcome == Outcome::Solved {
            return None;
        }
        // C goes on from the magnets found so far.
        start = charges;
    }
    let (outcome, charges) = solve(layout, clues, &start, difficulty, &mut log);
    (outcome == Outcome::Solved).then_some(charges)
}

/// Takes away each number that the solver can do without, in random order.
fn strip(
    layout: &Layout,
    clues: &mut Clues,
    solution: &[Option<Charge>],
    difficulty: Difficulty,
    rng: &mut RandomState,
) {
    let mut log = SolverLog::quiet();
    let start = vec![None; layout.area()];
    let lines = clues.0.len();
    let mut order: Vec<usize> = (0..2 * lines).collect();
    rng.shuffle(&mut order);
    for i in order {
        let (pole, line) = (Charge::POLES[i / lines], i % lines);
        let before = clues.0[line];
        clues.0[line][pole as usize] = None;
        // It follows from the other two.
        clues.0[line][Charge::Neutral as usize] = None;
        let (outcome, charges) = solve(layout, clues, &start, difficulty, &mut log);
        if outcome != Outcome::Solved || charges != solution {
            clues.0[line] = before;
        }
    }
}
