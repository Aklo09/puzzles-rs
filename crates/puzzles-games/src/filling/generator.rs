//! Filling's generator: regions at random, and as few clues as give them
//! away.

use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::solver::solve;
use super::{EMPTY, Grid};

/// Makes a puzzle: a number per square, or [`EMPTY`].
// C: filling.c, new_game_desc()
pub fn generate(grid: Grid, rng: &mut RandomState) -> Vec<u8> {
    // A grid of 2 × 2 squares needs a region of three.
    let largest = grid.w.max(grid.h).clamp(3, 9);
    let mut numbers = make_regions(grid, largest, rng);
    grow_ones(grid, &mut numbers, largest);
    strip_clues(grid, &mut numbers, rng);
    numbers
}

/// Divides the grid into regions of at most `largest` squares, no two of the
/// same size next to each other, and gives each square the size of its own.
#[doc(alias = "make_board")]
fn make_regions(grid: Grid, largest: usize, rng: &mut RandomState) -> Vec<u8> {
    let n = grid.squares();
    let mut order: Vec<_> = (0..n).collect();
    let mut regions = Dsf::new(n);
    loop {
        regions.reset();
        rng.shuffle(&mut order);
        if merge_regions(grid, largest, &order, &mut regions, rng) {
            return (0..n)
                .map(|square| regions.set_size(square) as u8)
                .collect();
        }
    }
}

/// Merges regions next to others of the same size until there are none.
/// Returns `false` if one can't be merged with any.
fn merge_regions(
    grid: Grid,
    largest: usize,
    order: &[usize],
    regions: &mut Dsf,
    rng: &mut RandomState,
) -> bool {
    loop {
        let mut changed = false;
        for &square in order {
            let region = regions.find(square);
            let size = regions.set_size(region);
            let mut directions = [0, 1, 2, 3];
            rng.shuffle(&mut directions);

            let mut wrong = false;
            // The smallest neighbour, if merging wouldn't make too large a
            // region.
            let mut smallest = largest - size + 1;
            let mut merge = None;
            let around = grid.around(square);
            for next in directions.into_iter().filter_map(|d: usize| around[d]) {
                let neighbour = regions.find(next);
                if neighbour == region {
                    continue;
                }
                let neighbour_size = regions.set_size(neighbour);
                wrong |= neighbour_size == size;
                if neighbour_size < smallest && rng.upto(10) != 0 {
                    smallest = neighbour_size;
                    merge = Some(neighbour);
                }
            }
            if wrong {
                let Some(neighbour) = merge else {
                    return false;
                };
                regions.union(region, neighbour);
                changed = true;
            }
        }
        if !changed {
            return true;
        }
    }
}

/// Merges regions of one square into others where the rules allow it, as too
/// many of them make a puzzle dull.
#[doc(alias = "merge_ones")]
fn grow_ones(grid: Grid, numbers: &mut [u8], largest: usize) {
    loop {
        let mut changed = false;
        for square in 0..numbers.len() {
            if numbers[square] == 1 {
                changed |= grow_one(grid, numbers, square, largest);
            }
        }
        if !changed {
            return;
        }
    }
}

/// Merges a region of one square into the first neighbour that can take it.
/// Returns `false` if none can.
fn grow_one(grid: Grid, numbers: &mut [u8], square: usize, largest: usize) -> bool {
    for next in grid.neighbours(square) {
        let number = numbers[next];
        if usize::from(number) == largest {
            continue;
        }
        numbers[square] = number;
        let region = region_of(grid, numbers, square);
        let size = region.len();
        let fits = size <= largest
            && !region
                .iter()
                .flat_map(|&member| grid.neighbours(member))
                .any(|around| usize::from(numbers[around]) == size);
        if fits {
            for member in region {
                numbers[member] = size as u8;
            }
            return true;
        }
        numbers[square] = 1;
    }
    false
}

/// The connected squares with the same number as one of them.
#[doc(alias("region_size", "mark_region"))]
fn region_of(grid: Grid, numbers: &[u8], start: usize) -> Vec<usize> {
    let mut region = vec![start];
    let mut done = 0;
    while let Some(&square) = region.get(done) {
        done += 1;
        for next in grid.neighbours(square) {
            if numbers[next] == numbers[start] && !region.contains(&next) {
                region.push(next);
            }
        }
    }
    region
}

/// Takes away the clues that the solver can do without: first those of whole
/// regions, then one by one.
#[doc(alias = "minimize_clue_set")]
fn strip_clues(grid: Grid, numbers: &mut [u8], rng: &mut RandomState) {
    let n = grid.squares();
    let mut order: Vec<_> = (0..n).collect();
    rng.shuffle(&mut order);

    // Going through squares, not regions, tends to try large regions first.
    let mut regions = grid.regions(numbers);
    let mut tried = vec![false; n];
    for &square in &order {
        let region = regions.find(square);
        if std::mem::replace(&mut tried[region], true) {
            continue;
        }
        let members: Vec<_> = (0..n).filter(|&s| regions.find(s) == region).collect();
        strip(grid, numbers, &members);
    }
    for &square in &order {
        if numbers[square] != EMPTY {
            strip(grid, numbers, &[square]);
        }
    }
}

/// Takes away the clues of some squares with the same number, unless the
/// puzzle can't be solved then.
fn strip(grid: Grid, numbers: &mut [u8], squares: &[usize]) {
    let Some(&first) = squares.first() else {
        return;
    };
    let number = numbers[first];
    for &square in squares {
        numbers[square] = EMPTY;
    }
    if !solve(grid, numbers, &mut SolverLog::quiet()).complete {
        for &square in squares {
            numbers[square] = number;
        }
    }
}
