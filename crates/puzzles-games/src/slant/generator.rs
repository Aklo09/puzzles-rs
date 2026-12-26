//! Slant's generator: a random maze, and as few clues as give it away.

use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::solver::{Outcome, solve};
use super::{Difficulty, Slash, touching};

/// Makes a puzzle of `w` × `h` squares. Returns its clues, per point, and its
/// solution, per square.
// C: slant.c, new_game_desc()
pub fn generate(
    w: usize,
    h: usize,
    difficulty: Difficulty,
    rng: &mut RandomState,
) -> (Vec<Option<u8>>, Vec<Slash>) {
    let solves = |clues: &[Option<u8>], difficulty| {
        solve(w, h, clues, difficulty, &mut SolverLog::quiet()).0
    };
    let points = (w + 1) * (h + 1);
    loop {
        let grid = fill(w, h, rng);
        // With every clue there is one solution, and it is easy to find: from
        // left to right and top to bottom, each clue gives away a square.
        let mut clues: Vec<_> = (0..points)
            .map(|point| {
                let (x, y) = (point % (w + 1), point / (w + 1));
                let lines = touching(w, h, x, y).filter(|&(square, slash)| grid[square] == slash);
                Some(lines.count() as u8)
            })
            .collect();

        // Take away what clues it can. In a hard puzzle, try the obvious
        // places to start first.
        let mut order: Vec<_> = (0..points).collect();
        rng.shuffle(&mut order);
        for obvious in [true, false] {
            for &point in &order {
                let (x, y) = (point % (w + 1), point / (w + 1));
                let (side, end) = (x == 0 || x == w, y == 0 || y == h);
                let clue = clues[point];
                let is_obvious = difficulty == Difficulty::Easy
                    || match clue {
                        Some(0 | 4) => true,
                        Some(1) => side && end,
                        Some(2) => side || end,
                        _ => false,
                    };
                if is_obvious == obvious {
                    clues[point] = None;
                    if solves(&clues, difficulty) != Outcome::Solved {
                        clues[point] = clue;
                    }
                }
            }
        }

        // It must not be easier than asked for.
        if difficulty == Difficulty::Easy || solves(&clues, Difficulty::Easy) == Outcome::Unsure {
            return (clues, grid);
        }
    }
}

/// Fills a grid at random without closing a loop.
#[doc(alias = "slant_generate")]
fn fill(w: usize, h: usize, rng: &mut RandomState) -> Vec<Slash> {
    let mut grid = vec![Slash::Back; w * h];
    let mut connected = Dsf::new((w + 1) * (h + 1));
    let mut order: Vec<_> = (0..w * h).collect();
    rng.shuffle(&mut order);
    for square in order {
        let (x, y) = (square % w, square / w);
        // At most one slash closes a loop. If both did, a path between two
        // opposite corners would cross one between the other two. But paths
        // only meet at points, and those of the two paths are of different
        // colours on a chessboard.
        let mut closes_loop = |slash: Slash| {
            let (a, b) = slash.ends(w, x, y);
            connected.same_set(a, b)
        };
        let slash = if closes_loop(Slash::Back) {
            Slash::Forward
        } else if closes_loop(Slash::Forward) || rng.upto(2) == 0 {
            Slash::Back
        } else {
            Slash::Forward
        };
        let (a, b) = slash.ends(w, x, y);
        connected.union(a, b);
        grid[square] = slash;
    }
    grid
}
