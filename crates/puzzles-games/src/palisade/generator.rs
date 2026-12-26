//! Palisade's generator: regions at random that the solver can find, and as
//! few clues as it needs.

use puzzles_core::divvy::divvy_rectangle;
use puzzles_core::dsf::DisjointSets;
use puzzles_core::random::RandomState;

use super::solver::solve;
use super::{Edges, Grid, Side};

/// Makes a puzzle: its clues, and the wall bits of every square.
// C: palisade.c, new_game_desc()
pub(super) fn generate(
    grid: Grid,
    region: usize,
    rng: &mut RandomState,
) -> (Vec<Option<u8>>, Vec<u8>) {
    let mut order: Vec<_> = (0..grid.squares()).collect();
    rng.shuffle(&mut order);

    let (mut clues, solution) = loop {
        let solution = random_walls(grid, region, rng);
        let clues: Vec<_> = solution
            .iter()
            .map(|edges| Some(edges.walls() as u8))
            .collect();
        if solve(grid, region, &clues, &mut grid.border()) {
            break (clues, solution);
        }
    };
    for square in order {
        let clue = clues[square].take();
        if !solve(grid, region, &clues, &mut grid.border()) {
            clues[square] = clue;
        }
    }
    (clues, solution.iter().map(|edges| edges.0).collect())
}

/// Divides the grid at random, and puts walls around the regions.
fn random_walls(grid: Grid, region: usize, rng: &mut RandomState) -> Vec<Edges> {
    let mut regions = divvy_rectangle(grid.w, grid.h, region, rng);
    (0..grid.squares())
        .map(|square| {
            let mut edges = Edges::default();
            for side in Side::ALL {
                if grid
                    .next(square, side)
                    .is_none_or(|next| !regions.same_set(square, next))
                {
                    edges.add_wall(side);
                }
            }
            edges
        })
        .collect()
}
