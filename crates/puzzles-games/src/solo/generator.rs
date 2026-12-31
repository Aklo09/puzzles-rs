//! Makes puzzles: fills a grid, then takes numbers away, or makes cages.

use puzzles_core::divvy::divvy_rectangle;
use puzzles_core::latin::Digit;
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::board::{Blocks, Board, Cages, Description};
use super::solver::{CageRules, Levels, Outcome, solve};
use super::{Difficulty, Params, Symmetry};

/// Makes a puzzle that needs a difficulty. Returns it with its solution.
#[doc(alias = "new_game_desc")]
pub(super) fn generate(params: &Params, rng: &mut RandomState) -> (Description, Vec<Digit>) {
    let (columns, rows) = (params.columns as usize, params.rows as usize);
    let size = columns * rows;
    // Puzzles this small are never harder.
    let is_small = (columns, rows) == (2, 2) || (rows == 1 && columns < 4);
    let difficulty = if is_small {
        Difficulty::Trivial
    } else {
        params.difficulty
    };

    loop {
        let blocks = (rows == 1)
            .then(|| Blocks::from_sets(&mut divvy_rectangle(size, size, size, rng), size));
        let board = Board::new(columns, rows, blocks, params.is_x);
        let cages = params.is_killer.then(|| make_cages(size, rng));
        let Some(solution) = fill(&board, cages.as_ref(), rng) else {
            continue;
        };
        let maker = Maker {
            board: &board,
            difficulty,
            solution: &solution,
        };
        let (grid, cages) = match cages {
            Some(cages) => match maker.use_cages(cages) {
                Some(cages) => (vec![0; board.area()], Some(cages)),
                None => continue,
            },
            None => match maker.take_numbers(params.symmetry, rng) {
                Some(grid) => (grid, None),
                None => continue,
            },
        };
        let puzzle = Description { board, cages, grid };
        return (puzzle, solution);
    }
}

/// Makes a puzzle from a solution.
struct Maker<'a> {
    board: &'a Board,
    difficulty: Difficulty,
    solution: &'a [Digit],
}

impl Maker<'_> {
    /// How hard a puzzle is, up to the difficulty.
    fn rate(&self, mut grid: Vec<Digit>, cages: Option<&Cages>) -> Levels {
        let log = &mut SolverLog::quiet();
        solve(self.board, cages, &mut grid, self.difficulty, log)
    }

    /// Takes numbers out of the solution, in groups that keep it symmetric, as long as it
    /// can be solved. Returns `None` if the puzzle is easier than it should be.
    fn take_numbers(&self, symmetry: Symmetry, rng: &mut RandomState) -> Option<Vec<Digit>> {
        let size = self.board.size;
        let group = |square: usize| {
            let places = symmetry.places(size, (square % size, square / size));
            places.into_iter().map(|(x, y)| y * size + x)
        };
        // The first square of each group.
        let mut order: Vec<_> = (0..self.board.area())
            .filter(|&square| group(square).all(|other| other >= square))
            .collect();
        rng.shuffle(&mut order);

        let most = Outcome::Solved(self.difficulty);
        let mut grid = self.solution.to_vec();
        for square in order {
            let mut fewer = grid.clone();
            group(square).for_each(|other| fewer[other] = 0);
            if self.rate(fewer.clone(), None).outcome <= most {
                grid = fewer;
            }
        }
        (self.rate(grid.clone(), None).outcome == most).then_some(grid)
    }

    /// Turns cages into a puzzle without any number given. Returns `None` if it is easier or
    /// harder than it should be.
    ///
    /// C means to join cages while the puzzle stays easy enough. But it never counts the
    /// pairs of cages that it finds for this, so it doesn't join any.
    // C: solo.c, merge_some_cages()
    fn use_cages(&self, blocks: Blocks) -> Option<Cages> {
        let cages = self.with_sums(blocks);
        let levels = self.rate(vec![0; self.board.area()], Some(&cages));
        let needed = Levels {
            outcome: Outcome::Solved(self.difficulty),
            cage_rules: CageRules::Leftovers,
        };
        (levels == needed).then_some(cages)
    }

    /// Adds up the numbers in each cage, for its first square.
    #[doc(alias = "compute_kclues")]
    fn with_sums(&self, blocks: Blocks) -> Cages {
        let mut clues = vec![0; self.board.area()];
        let mut firsts = vec![None; blocks.count()];
        for (square, number) in self.solution.iter().enumerate() {
            if let Some(first) = firsts.get_mut(blocks.of(square)) {
                clues[*first.get_or_insert(square)] += number;
            }
        }
        Cages { blocks, clues }
    }
}

impl Symmetry {
    /// The squares that go with one, itself first. Some may be there more than once.
    #[doc(alias = "symmetries")]
    fn places(self, size: usize, (x, y): (usize, usize)) -> Vec<(usize, usize)> {
        let last = size - 1;
        let (other_x, other_y) = (last - x, last - y);
        match self {
            Self::None => vec![(x, y)],
            Self::Rotate2 => vec![(x, y), (other_x, other_y)],
            Self::Rotate4 => vec![(x, y), (other_y, x), (y, other_x), (other_x, other_y)],
            Self::Mirror2 => vec![(x, y), (other_x, y)],
            Self::Diagonal2 => vec![(x, y), (y, x)],
            Self::Mirror4 => vec![(x, y), (other_x, y), (x, other_y), (other_x, other_y)],
            Self::Diagonal4 => vec![(x, y), (y, x), (other_x, other_y), (other_y, other_x)],
            Self::Mirror8 => vec![
                (x, y),
                (other_x, y),
                (x, other_y),
                (other_x, other_y),
                (y, x),
                (y, other_x),
                (other_y, x),
                (other_y, other_x),
            ],
        }
    }
}

/// Fills a grid at random. Returns `None` if that takes too long, or no solution fits
/// the cages.
#[doc(alias = "gridgen")]
fn fill(board: &Board, cages: Option<&Blocks>, rng: &mut RandomState) -> Option<Vec<Digit>> {
    let size = board.size;
    let area = board.area();
    let mut filler = Filler {
        board,
        cages,
        used: vec![0; board.regions().count()],
        // A cage can have a number that is higher than their count (see `Blocks`).
        used_in_cages: vec![0; if cages.is_some() { area } else { 0 }],
        grid: vec![0; area],
        empty: Vec::with_capacity(area),
        steps: area * area,
        rng,
    };
    // Any first row can be part of a solution.
    let mut first: Vec<_> = (1..=size as Digit).collect();
    filler.rng.shuffle(&mut first);
    for (square, number) in first.into_iter().enumerate() {
        filler.set(square, number, true);
    }
    for square in size..area {
        let tie_break = filler.rng.bits(31);
        filler.empty.push(Empty { square, tie_break });
    }
    filler.fill_rest().then_some(filler.grid)
}

/// A square to be filled.
#[derive(Clone, Copy, Debug)]
#[doc(alias = "gridgen_coord")]
struct Empty {
    square: usize,
    /// Of squares with as many numbers left, the one with the lowest comes first.
    #[doc(alias = "r")]
    tie_break: u32,
}

#[doc(alias = "gridgen_usage")]
struct Filler<'a> {
    board: &'a Board,
    cages: Option<&'a Blocks>,
    /// The numbers in each region, as bits from bit 1 for a 1.
    #[doc(alias("row", "col", "blk", "diag"))]
    used: Vec<u32>,
    #[doc(alias = "cge")]
    used_in_cages: Vec<u32>,
    grid: Vec<Digit>,
    #[doc(alias = "spaces")]
    empty: Vec<Empty>,
    /// How many more squares may be tried.
    steps: usize,
    rng: &'a mut RandomState,
}

impl Filler<'_> {
    /// Fills in a number or takes it out.
    #[doc(alias("gridgen_place", "gridgen_remove"))]
    fn set(&mut self, square: usize, number: Digit, is_there: bool) {
        let bit = 1 << number;
        let change = |used: &mut u32| {
            if is_there {
                *used |= bit;
            } else {
                *used &= !bit;
            }
        };
        for region in self.board.regions_of(square) {
            change(&mut self.used[self.board.index(region)]);
        }
        if let Some(cages) = self.cages {
            change(&mut self.used_in_cages[cages.of(square)]);
        }
        self.grid[square] = if is_there { number } else { 0 };
    }

    /// The numbers that can't go in a square.
    fn used_at(&self, square: usize) -> u32 {
        let regions = self.board.regions_of(square);
        let used = regions.fold(0, |used, region| used | self.used[self.board.index(region)]);
        used | self
            .cages
            .map_or(0, |cages| self.used_in_cages[cages.of(square)])
    }

    /// Fills all empty squares. Returns `false` if that isn't possible, or takes too long.
    #[doc(alias = "gridgen_real")]
    fn fill_rest(&mut self) -> bool {
        // The square with the fewest numbers left.
        let used = self.empty.iter().map(|empty| self.used_at(empty.square));
        let ranked = self.empty.iter().zip(used).enumerate();
        let best = ranked.min_by_key(|&(_, (empty, used))| {
            let most = self.board.size as u32;
            (most - used.count_ones(), empty.tie_break)
        });
        let Some((index, (&empty, used))) = best else {
            return true;
        };
        if self.steps == 0 {
            return false;
        }
        self.steps -= 1;
        // This changes the order for good, also if the square gets empty again.
        self.empty.swap_remove(index);

        let mut numbers: Vec<_> = (1..=self.board.size as Digit)
            .filter(|&number| used & 1 << number == 0)
            .collect();
        self.rng.shuffle(&mut numbers);
        for number in numbers {
            self.set(empty.square, number, true);
            if self.fill_rest() {
                return true;
            }
            self.set(empty.square, number, false);
        }
        self.empty.push(empty);
        false
    }
}

/// Divides the grid into cages of two squares, and joins those left over with others.
#[doc(alias = "gen_killer_cages")]
fn make_cages(size: usize, rng: &mut RandomState) -> Blocks {
    let area = size * size;
    let mut of = vec![None; area];
    let mut count = 0;
    for square in 0..area {
        if of[square].is_some() {
            continue;
        }
        of[square] = Some(count);
        let random = rng.bits(4);
        if square + 1 < area && random >= 4 {
            let below = square + size;
            let is_right_free = (square + 1) % size != 0 && of[square + 1].is_none();
            let other = if !is_right_free || (below < area && rng.bits(1) == 0) {
                below
            } else {
                square + 1
            };
            if let Some(other) = of.get_mut(other) {
                *other = Some(count);
            }
        }
        count += 1;
    }
    let of = of.into_iter().map(Option::unwrap_or_default).collect();
    let mut blocks = Blocks::new(of, count, size);

    let mut cage = 0;
    while cage < blocks.count() {
        let &[square] = blocks.squares(cage) else {
            cage += 1;
            continue;
        };
        let has_right = (square + 1) % size != 0;
        let has_below = square + size < area;
        let next = if square + 1 == area {
            square - 1
        } else if has_right && (!has_below || rng.bits(1) == 0) {
            square + 1
        } else {
            square + size
        };
        let other = blocks.of(next);
        blocks.merge(cage, other);
        if cage < other {
            cage += 1;
        }
    }
    blocks
}
