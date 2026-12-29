//! Tracks' generator. It lays a random track and gives parts of it until the
//! solver finds the rest.

use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::board::{Board, Clues, Dir, Mark};
use super::solver::{self, Outcome};
use super::{Difficulty, Params};

/// Generates a puzzle, and returns the whole track with the given squares
/// marked.
pub(super) fn generate(params: &Params, rng: &mut RandomState) -> (Clues, Board) {
    let (w, h) = params.size();
    // There are no harder puzzles of this size.
    let difficulty = if (w, h) == (4, 4) {
        Difficulty::Easy
    } else {
        params.difficulty
    };
    loop {
        let (clues, mut board) = lay_track(w, h, rng);
        if clues.numbers.contains(&0) || params.avoid_ones && has_neighbouring_ones(&clues) {
            continue;
        }
        if add_clues(&mut board, &clues, difficulty, rng) {
            return (clues, board);
        }
    }
}

/// Whether two numbers beside each other are 1. The entrance and the exit count
/// as 1 too.
fn has_neighbouring_ones(clues: &Clues) -> bool {
    let numbers = &clues.numbers;
    numbers.first() == Some(&1)
        || numbers.last() == Some(&1)
        || numbers.windows(2).any(|n| n == [1, 1])
}

/// Lays a random track, and gives its first and last square.
#[doc(alias = "lay_path")]
fn lay_track(w: usize, h: usize, rng: &mut RandomState) -> (Clues, Board) {
    'start: loop {
        let mut board = Board::new(w, h);
        let entrance = rng.upto(h as u32) as usize;
        let mut square = entrance * w;
        board.set_edge(square, Dir::Left, Mark::Track);
        loop {
            let Some(dir) = random_direction(&board, square, rng) else {
                // No way on.
                continue 'start;
            };
            board.set_edge(square, dir, Mark::Track);
            let Some(next) = board.neighbour(square, dir) else {
                break;
            };
            square = next;
        }

        for square in &mut board.squares {
            square.is_track = !square.tracks.is_empty();
        }
        board.squares[entrance * w].is_clue = true;
        board.squares[square].is_clue = true;
        let numbers = (0..w + h).map(|line| {
            let squares = board.line(line);
            squares.filter(|&s| board.squares[s].is_track).count() as i32
        });
        let clues = Clues {
            numbers: numbers.collect(),
            entrance,
            exit: square % w,
        };
        return (clues, board);
    }
}

/// A random way on from a square: to one without a track, or out at the bottom.
#[doc(alias = "find_direction")]
fn random_direction(board: &Board, square: usize, rng: &mut RandomState) -> Option<Dir> {
    let mut dirs = [Dir::Up, Dir::Down, Dir::Left, Dir::Right];
    rng.shuffle(&mut dirs);
    dirs.into_iter()
        .find(|&dir| match board.neighbour(square, dir) {
            Some(next) => board.squares[next].tracks.is_empty(),
            None => dir == Dir::Down,
        })
}

/// Gives squares until the puzzle can be solved with just the rules of a
/// difficulty, and then takes back those that aren't needed. Returns `false` if
/// this doesn't work or if the puzzle is too easy from the start.
fn add_clues(
    board: &mut Board,
    clues: &Clues,
    difficulty: Difficulty,
    rng: &mut RandomState,
) -> bool {
    let mut positions: Vec<usize> = (0..board.squares.len())
        .filter(|&square| !board.squares[square].tracks.is_empty())
        .collect();
    let mut puzzle = board.clone();
    let solve =
        |puzzle: &mut Board| solver::solve(puzzle, clues, difficulty, &mut SolverLog::quiet());

    strip(board, &mut puzzle, None);
    let (outcome, needed) = solve(&mut puzzle);
    if needed < difficulty {
        return false;
    }
    if outcome == Outcome::Solved {
        return true;
    }
    let mut most_known = known(&puzzle);
    // What the solver finds with the squares given so far.
    let mut solved: Vec<bool> = vec![false; board.squares.len()];

    rng.shuffle(&mut positions);
    let mut is_solvable = false;
    for &square in &positions {
        if board.squares[square].is_clue || solved[square] {
            continue;
        }
        strip(board, &mut puzzle, Some(square));
        if has_phantom_track(&puzzle) {
            continue;
        }
        let (outcome, needed) = solve(&mut puzzle);
        if outcome == Outcome::Solved {
            if needed < difficulty {
                continue;
            }
            board.squares[square].is_clue = true;
            is_solvable = true;
            break;
        }
        let now_known = known(&puzzle);
        if now_known > most_known {
            most_known = now_known;
            board.squares[square].is_clue = true;
            for (solved, square) in solved.iter_mut().zip(&puzzle.squares) {
                *solved = square.tracks.len() == 2;
            }
        }
    }
    if !is_solvable {
        return false;
    }

    rng.shuffle(&mut positions);
    let ends = [
        clues.entrance * board.w,
        (board.h - 1) * board.w + clues.exit,
    ];
    for &square in &positions {
        if !board.squares[square].is_clue || ends.contains(&square) {
            continue;
        }
        strip(board, &mut puzzle, Some(square));
        if !has_phantom_track(&puzzle) && solve(&mut puzzle).0 == Outcome::Solved {
            board.squares[square].is_clue = false;
        }
    }
    true
}

/// Makes `puzzle` from the solution `board`: only the given squares keep their
/// tracks. First changes whether the square `flipped` is given.
#[doc(alias = "copy_and_strip")]
fn strip(board: &Board, puzzle: &mut Board, flipped: Option<usize>) {
    puzzle.squares.clone_from(&board.squares);
    if let Some(square) = flipped {
        let is_clue = &mut puzzle.squares[square].is_clue;
        *is_clue = !*is_clue;
    }
    for square in 0..puzzle.squares.len() {
        if puzzle.squares[square].is_clue {
            continue;
        }
        puzzle.squares[square].is_track = false;
        puzzle.squares[square].is_no_track = false;
        for dir in Dir::ALL {
            let next = puzzle.neighbour(square, dir);
            if !next.is_some_and(|next| puzzle.squares[next].is_clue) {
                puzzle.clear_edge(square, dir, Mark::Track);
                puzzle.clear_edge(square, dir, Mark::NoTrack);
            }
        }
    }
}

/// How many squares and edges the solver knows. Edges count from both sides.
#[doc(alias = "solve_progress")]
fn known(board: &Board) -> u32 {
    let known = board.squares.iter().map(|square| {
        u32::from(square.is_track)
            + u32::from(square.is_no_track)
            + square.tracks.len()
            + square.no_tracks.len()
    });
    known.sum()
}

/// Whether the given squares around another give away its track.
#[doc(alias = "check_phantom_moves")]
fn has_phantom_track(board: &Board) -> bool {
    let mut squares = board.squares.iter();
    squares.any(|square| !square.is_clue && square.tracks.len() > 1)
}
