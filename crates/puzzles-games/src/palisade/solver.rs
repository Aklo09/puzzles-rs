//! Palisade's solver. It draws walls and joins squares by six rules until none
//! applies, and never guesses.

use puzzles_core::dsf::{DisjointSets, Dsf};

use super::{Edges, Grid, Side, is_solved};

/// Draws the walls that the clues give away. `edges` has the walls around the
/// grid. Returns `true` if they solve the puzzle.
#[doc(alias = "solver")]
pub(super) fn solve(grid: Grid, region: usize, clues: &[Option<u8>], edges: &mut [Edges]) -> bool {
    let mut solver = Solver {
        grid,
        region,
        clues,
        edges,
        joined: Dsf::new(grid.squares()),
    };
    solver.separate_clues();
    loop {
        let mut changed = solver.finish_clues();
        changed |= solver.separate_large_regions();
        changed |= solver.grow_small_regions();
        changed |= solver.continue_walls();
        changed |= solver.pair_edges();
        if !changed {
            break;
        }
    }
    is_solved(grid, region, clues, edges)
}

struct Solver<'a> {
    grid: Grid,
    /// The number of squares in each region.
    region: usize,
    clues: &'a [Option<u8>],
    edges: &'a mut [Edges],
    /// Squares known to be in the same region.
    joined: Dsf,
}

impl Solver<'_> {
    /// Draws a wall between two squares next to each other.
    #[doc(alias = "disconnect")]
    fn separate(&mut self, square: usize, next: usize, side: Side) {
        self.edges[square].add_wall(side);
        self.edges[next].add_wall(side.opposite());
    }

    /// The square on a side, if there could be a wall in between or not.
    #[doc(alias = "maybe")]
    fn undecided(&mut self, square: usize, side: Side) -> Option<usize> {
        let next = self.grid.next(square, side)?;
        (!self.edges[square].has_wall(side) && !self.joined.same_set(square, next)).then_some(next)
    }

    /// The square on a side, if it is known to be in the same region and there
    /// is no wall in between.
    fn joined_next(&mut self, square: usize, side: Side) -> Option<usize> {
        let next = self.grid.next(square, side)?;
        (!self.edges[square].has_wall(side) && self.joined.same_set(square, next)).then_some(next)
    }

    /// Two squares with clues that are in one region say how large it is at
    /// least, and two threes exactly. Separates them if that doesn't fit.
    #[doc(alias = "solver_connected_clues_versus_region_size")]
    fn separate_clues(&mut self) {
        for square in 0..self.clues.len() {
            let Some(clue) = self.clues[square] else {
                continue;
            };
            for side in Side::ALL {
                if let Some(next) = self.grid.next(square, side)
                    && !self.edges[square].has_wall(side)
                    && let Some(other) = self.clues[next]
                    && (usize::from(8 - clue - other) > self.region
                        || (clue == 3 && other == 3 && self.region != 2))
                {
                    self.separate(square, next, side);
                }
            }
        }
    }

    /// Once a clue has all its walls, or all its open edges, decides the
    /// others.
    #[doc(alias = "solver_number_exhausted")]
    fn finish_clues(&mut self) -> bool {
        let mut changed = false;
        for square in 0..self.clues.len() {
            let Some(clue) = self.clues[square] else {
                continue;
            };
            if self.edges[square].walls() == u32::from(clue) {
                for side in Side::ALL {
                    if let Some(next) = self.undecided(square, side) {
                        self.joined.union(square, next);
                        changed = true;
                    }
                }
                continue;
            }
            let open = Side::ALL
                .into_iter()
                .filter(|&side| self.joined_next(square, side).is_some())
                .count();
            if usize::from(clue) + open == 4 {
                for side in Side::ALL {
                    if let Some(next) = self.undecided(square, side) {
                        self.separate(square, next, side);
                        changed = true;
                    }
                }
            }
        }
        changed
    }

    /// Separates regions that would be too large together.
    #[doc(alias = "solver_not_too_big")]
    fn separate_large_regions(&mut self) -> bool {
        let mut changed = false;
        for square in 0..self.clues.len() {
            let size = self.joined.set_size(square);
            for side in Side::ALL {
                if let Some(next) = self.undecided(square, side)
                    && size + self.joined.set_size(next) > self.region
                {
                    self.separate(square, next, side);
                    changed = true;
                }
            }
        }
        changed
    }

    /// Joins a region that isn't complete to the only other it can grow into.
    #[doc(alias = "solver_not_too_small")]
    fn grow_small_regions(&mut self) -> bool {
        /// Where a region can grow.
        #[derive(Clone, Copy)]
        enum Growth {
            Nowhere,
            Into(usize),
            Several,
        }

        let mut growth = vec![Growth::Nowhere; self.clues.len()];
        for square in 0..self.clues.len() {
            let region = self.joined.find(square);
            if self.joined.set_size(region) == self.region {
                continue;
            }
            for side in Side::ALL {
                if let Some(next) = self.undecided(square, side) {
                    let next = self.joined.find(next);
                    growth[region] = match growth[region] {
                        Growth::Nowhere => Growth::Into(next),
                        Growth::Into(other) if other == next => Growth::Into(next),
                        _ => Growth::Several,
                    };
                }
            }
        }

        let mut changed = false;
        for (region, growth) in growth.into_iter().enumerate() {
            if let Growth::Into(next) = growth
                && self.joined.find(region) == region
            {
                self.joined.union(region, next);
                changed = true;
            }
        }
        changed
    }

    /// Where four squares meet and two of the edges have no wall, the other
    /// two are both walls or neither is.
    #[doc(alias = "solver_no_dangling_edges")]
    fn continue_walls(&mut self) -> bool {
        let mut changed = false;
        for y in 1..self.grid.h {
            for x in 1..self.grid.w {
                let after = y * self.grid.w + x;
                let before = after - self.grid.w - 1;
                // The four edges, each as a square and the next one.
                let edges = [
                    (after, Side::Up, after - self.grid.w),
                    (before, Side::Right, before + 1),
                    (before, Side::Down, before + self.grid.w),
                    (after, Side::Left, after - 1),
                ];
                let mut separate = edges
                    .into_iter()
                    .filter(|&(square, _, next)| !self.joined.same_set(square, next));
                // There can't be only one: the other three would join all four
                // squares.
                let (Some(first), Some(second), None) =
                    (separate.next(), separate.next(), separate.next())
                else {
                    continue;
                };
                let has_wall =
                    [first, second].map(|(square, side, _)| self.edges[square].has_wall(side));
                let (square, side, next) = match has_wall {
                    [true, false] => second,
                    [false, true] => first,
                    _ => continue,
                };
                self.separate(square, next, side);
                changed = true;
            }
        }
        changed
    }

    /// Two squares of one region next to the same clue have both a wall
    /// towards it or neither. Decides both if one of these doesn't fit the
    /// clue.
    #[doc(alias = "solver_equivalent_edges")]
    fn pair_edges(&mut self) -> bool {
        let mut changed = false;
        for square in 0..self.clues.len() {
            let Some(clue @ 1..=3) = self.clues[square] else {
                continue;
            };
            let (mut walls, mut open) = (0, 0);
            // A 1 or a 3 doesn't need them.
            if clue == 2 {
                walls = self.edges[square].walls();
                open = Side::ALL
                    .into_iter()
                    .filter(|&side| self.joined_next(square, side).is_some())
                    .count();
            }

            for (i, side) in Side::ALL.into_iter().enumerate() {
                let Some(next) = self.undecided(square, side) else {
                    continue;
                };
                for &other_side in &Side::ALL[i + 1..] {
                    let Some(other) = self.undecided(square, other_side) else {
                        continue;
                    };
                    if !self.joined.same_set(next, other) {
                        continue;
                    }
                    if walls + 2 > u32::from(clue) {
                        self.joined.union(square, next);
                        self.joined.union(square, other);
                        changed = true;
                    } else if open + 2 > 4 - usize::from(clue) {
                        self.separate(square, next, side);
                        self.separate(square, other, other_side);
                        changed = true;
                    }
                }
            }
        }
        changed
    }
}
