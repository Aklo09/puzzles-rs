//! Filling's solver: fills in the numbers that follow from the others.

use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::solver_log::SolverLog;

use super::{EMPTY, Grid};

/// The largest number the solver thinks of by itself.
const LARGEST: u8 = 9;

/// What the solver found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Solution {
    /// A number per square, row by row, or 0 where the solver was stuck.
    pub numbers: Vec<u8>,
    /// Whether every square has a number. They break the rules if the clues
    /// contradict each other.
    pub complete: bool,
}

/// Solves a puzzle as far as it can without guessing, writing its reasoning
/// to `log`.
pub fn solve(grid: Grid, clues: &[u8], log: &mut SolverLog) -> Solution {
    log.line(format_args!("trying to solve this:"));
    log_board(grid, clues, log);
    let mut solver = Solver::new(grid, clues, log);
    while solver.learn() && solver.empty > 0 {}
    solver.log.line(format_args!("best guess:"));
    log_board(grid, &solver.numbers, solver.log);
    Solution {
        complete: solver.empty == 0,
        numbers: solver.numbers,
    }
}

#[doc(alias = "print_board")]
fn log_board(grid: Grid, numbers: &[u8], log: &mut SolverLog) {
    if log.enabled() {
        log.line(format_args!("{}", grid.text(numbers)));
    }
}

struct Solver<'a> {
    grid: Grid,
    log: &'a mut SolverLog,
    numbers: Vec<u8>,
    /// How many squares are empty.
    empty: usize,
    /// The connected squares with the same number.
    regions: Dsf,
    /// The next square of the same region, in a circle.
    next: Vec<usize>,

    // Used by one technique each, and kept to save allocations: the generator
    // solves two puzzles per square.
    seen: Vec<bool>,
    queue: Vec<usize>,
    possible: Vec<u16>,
    rooms: Dsf,
    reach: Vec<usize>,
}

impl<'a> Solver<'a> {
    // C: filling.c, init_solver_state()
    fn new(grid: Grid, clues: &[u8], log: &'a mut SolverLog) -> Self {
        let n = grid.squares();
        let mut solver = Self {
            grid,
            log,
            numbers: clues.to_vec(),
            empty: 0,
            regions: Dsf::new(n),
            next: (0..n).collect(),
            seen: vec![false; n],
            queue: Vec::new(),
            possible: vec![0; n],
            rooms: Dsf::new(n),
            reach: vec![0; n],
        };
        for square in 0..n {
            if solver.numbers[square] == EMPTY {
                solver.empty += 1;
            } else {
                solver.join_neighbours(square);
            }
        }
        solver
    }

    /// Tries the techniques until one fills a square. The order matters if
    /// the clues contradict each other.
    fn learn(&mut self) -> bool {
        self.learn_only_way_out()
            || self.learn_needed_neighbours()
            || self.learn_needed_squares()
            || self.learn_only_number()
    }

    /// Joins a square's region with those next to it with the same number.
    #[doc(alias = "filled_square")]
    fn join_neighbours(&mut self, square: usize) {
        for next in self.grid.neighbours(square) {
            if self.numbers[next] != self.numbers[square] {
                continue;
            }
            let (a, b) = (self.regions.find(square), self.regions.find(next));
            if a != b {
                self.regions.union(a, b);
                self.next.swap(a, b);
            }
        }
    }

    fn fill(&mut self, square: usize, number: u8) {
        self.numbers[square] = number;
        self.empty -= 1;
        self.join_neighbours(square);
    }

    /// Gives an empty square the number of a region next to it.
    fn expand(&mut self, square: usize, from: usize) {
        let number = self.numbers[from];
        let ((x, y), (to_x, to_y)) = (self.grid.position(from), self.grid.position(square));
        self.log.line(format_args!(
            "learn: expanding {number} from ({x}, {y}) into ({to_x}, {to_y})"
        ));
        self.fill(square, number);
    }

    /// The squares of a region, from one of them.
    fn region(&self, start: usize) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(Some(start), move |&square| {
            Some(self.next[square]).filter(|&next| next != start)
        })
    }

    /// The size of the region that a number in an empty square would make.
    #[doc(alias = "expandsize")]
    fn size_with(&mut self, square: usize, number: u8) -> usize {
        let mut joined = [None; 4];
        let mut size = 1;
        for (i, next) in self.grid.neighbours(square).enumerate() {
            if self.numbers[next] != number {
                continue;
            }
            let region = Some(self.regions.find(next));
            if joined.contains(&region) {
                continue;
            }
            joined[i] = region;
            let part = self.regions.set_size(next);
            let (x, y) = self.grid.position(next);
            self.log
                .line(format_args!("\t  ({x}, {y}) contrib {part} to size"));
            size += part;
        }
        size
    }

    /// Whether the region of a square can reach its full size without using
    /// an empty square.
    #[doc(alias("check_capacity", "flood_count"))]
    fn has_room_without(&mut self, start: usize, blocked: usize) -> bool {
        let number = self.numbers[start];
        let size = usize::from(number);
        self.queue.clear();
        self.queue.push(start);
        self.seen[start] = true;
        self.seen[blocked] = true;
        let mut done = 0;
        while self.queue.len() < size
            && let Some(&square) = self.queue.get(done)
        {
            done += 1;
            for next in self.grid.neighbours(square) {
                if !self.seen[next] && [EMPTY, number].contains(&self.numbers[next]) {
                    self.seen[next] = true;
                    self.queue.push(next);
                }
            }
        }
        for &square in &self.queue {
            self.seen[square] = false;
        }
        self.seen[blocked] = false;
        self.queue.len() >= size
    }

    /// Gives an empty square the number of a region next to it that can't do
    /// without it, or a 1 if no neighbour can grow there.
    #[doc(alias = "learn_expand_or_one")]
    fn learn_needed_neighbours(&mut self) -> bool {
        let mut learned = false;
        for square in 0..self.numbers.len() {
            if self.numbers[square] != EMPTY {
                continue;
            }
            let mut one = true;
            let mut region = None;
            for next in self.grid.neighbours(square) {
                let number = self.numbers[next];
                if number == EMPTY {
                    one = false;
                    continue;
                }
                if one && (number == 1 || usize::from(number) >= self.size_with(square, number)) {
                    one = false;
                }
                if self.regions.set_size(next) != usize::from(number)
                    && !self.has_room_without(next, square)
                {
                    region = Some(next);
                    break;
                }
            }
            if let Some(region) = region {
                self.log.line(format_args!("learn: expanding in one"));
                self.expand(square, region);
                learned = true;
            } else if one {
                let (x, y) = self.grid.position(square);
                self.log.line(format_args!("learn: one at ({x}, {y})"));
                self.fill(square, 1);
                learned = true;
            }
        }
        learned
    }

    /// Extends each region that can only grow into one square.
    #[doc(alias = "learn_blocked_expansion")]
    fn learn_only_way_out(&mut self) -> bool {
        let mut learned = false;
        for start in 0..self.numbers.len() {
            let number = self.numbers[start];
            if number == EMPTY
                || self.regions.find(start) != start
                || self.regions.set_size(start) == usize::from(number)
            {
                continue;
            }
            if let Some(square) = self.only_way_out(start) {
                self.log.line(format_args!("learning to expand"));
                self.expand(square, start);
                learned = true;
            }
        }
        learned
    }

    /// The empty square next to a region that it can grow into without
    /// getting too large, if there is exactly one.
    fn only_way_out(&mut self, start: usize) -> Option<usize> {
        let number = self.numbers[start];
        let mut found = None;
        let mut square = start;
        loop {
            let (x, y) = self.grid.position(square);
            self.log.line(format_args!("  looking at ({x}, {y})"));
            for next in self.grid.neighbours(square) {
                if self.numbers[next] != EMPTY || found == Some(next) {
                    continue;
                }
                let (x, y) = self.grid.position(next);
                self.log
                    .line(format_args!("\ttrying to expand onto ({x}, {y})"));
                let size = self.size_with(next, number);
                self.log
                    .line(format_args!("\tthat would give a size of {size}"));
                if size > usize::from(number) {
                    continue;
                }
                if found.is_some() {
                    return None;
                }
                found = Some(next);
            }
            square = self.next[square];
            if square == start {
                return found;
            }
        }
    }

    /// Fills the squares, next to a region or not, that it can't do without.
    #[doc(alias = "learn_critical_square")]
    fn learn_needed_squares(&mut self) -> bool {
        let mut learned = false;
        for start in 0..self.numbers.len() {
            let number = self.numbers[start];
            if number == EMPTY || self.regions.find(start) != start {
                continue;
            }
            let missing = usize::from(number).saturating_sub(self.regions.set_size(start));
            if missing == 0 {
                continue;
            }
            for square in 0..self.numbers.len() {
                if self.numbers[square] != EMPTY {
                    continue;
                }
                let grid = self.grid;
                let near = |from: usize| grid.distance(from, square) <= missing;
                // C means to skip only what is out of the region's reach, but
                // skips what is near its first square too. Puzzles depend on
                // that.
                if near(start) || !self.region(start).any(near) {
                    continue;
                }
                if !self.has_room_without(start, square) {
                    let ((x, y), (to_x, to_y)) = (grid.position(start), grid.position(square));
                    self.log.line(format_args!(
                        "learn: ds {number} at ({to_x}, {to_y}) blocking ({x}, {y})"
                    ));
                    self.fill(square, number);
                    learned = true;
                }
            }
        }
        learned
    }

    /// Fills the squares where only one number is possible. This finds
    /// regions without any clue.
    #[doc(alias = "learn_bitmap_deductions")]
    fn learn_only_number(&mut self) -> bool {
        self.find_new_regions();
        self.find_reachable();
        let mut learned = false;
        for square in 0..self.numbers.len() {
            let possible = self.possible[square];
            if self.numbers[square] == EMPTY && possible.is_power_of_two() {
                let number = possible.trailing_zeros() as u8;
                let (x, y) = self.grid.position(square);
                self.log.line(format_args!(
                    "learn: {number} is only possibility at ({x}, {y})"
                ));
                self.fill(square, number);
                learned = true;
            }
        }
        learned
    }

    /// Sets, as bits in `possible`, the numbers of new regions that each
    /// empty square could be part of: not next to a square with the number,
    /// and with enough such squares around.
    fn find_new_regions(&mut self) {
        let grid = self.grid;
        self.possible.fill((1 << (LARGEST + 1)) - (1 << 1));
        for (square, &number) in self.numbers.iter().enumerate() {
            if number != EMPTY {
                self.possible[square] = 0;
                // Clues may be larger than any number here.
                let bit = 1_u16.checked_shl(number.into()).unwrap_or(0);
                for next in grid.neighbours(square) {
                    self.possible[next] &= !bit;
                }
            }
        }
        for number in 1..=LARGEST {
            let bit = 1 << number;
            self.rooms.reset();
            for (a, b) in grid.pairs() {
                if self.possible[a] & self.possible[b] & bit != 0 {
                    self.rooms.union(a, b);
                }
            }
            for (square, possible) in self.possible.iter_mut().enumerate() {
                if *possible & bit != 0 && self.rooms.set_size(square) < usize::from(number) {
                    *possible &= !bit;
                }
            }
        }
    }

    /// Adds to `possible` the numbers of regions that could grow as far as
    /// each square.
    fn find_reachable(&mut self) {
        for number in 1..=LARGEST {
            let full = usize::from(number);
            // The least size of a region that includes each square, or
            // anything above `full`.
            for square in 0..self.numbers.len() {
                self.reach[square] = if self.numbers[square] == number {
                    self.regions.set_size(square)
                } else {
                    full + 1
                };
            }
            for size in 1..full {
                for square in 0..self.numbers.len() {
                    if self.reach[square] == size {
                        for next in self.grid.neighbours(square) {
                            self.reach[next] = self.reach[next].min(size + 1);
                        }
                    }
                }
            }
            for (possible, &reach) in self.possible.iter_mut().zip(&self.reach) {
                if reach <= full {
                    *possible |= 1 << number;
                }
            }
        }
    }
}
