//! Finds the missing numbers, and tells how hard that was.

use std::fmt;
use std::ops::Range;
use std::sync::LazyLock;

use puzzles_core::latin::Digit;
use puzzles_core::solver_log::SolverLog;

use super::Difficulty;
use super::board::{Blocks, Board, Cages, Place, RegionKind};

/// Which rules for the cages of a Killer puzzle it takes.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum CageRules {
    /// Cages with one empty square.
    #[doc(alias = "DIFF_KSINGLE")]
    Single,
    /// The highest and the lowest sums that the other squares allow.
    #[doc(alias = "DIFF_KMINMAX")]
    Extremes,
    /// The sets of numbers that have the sum.
    #[doc(alias = "DIFF_KSUMS")]
    Sums,
    /// The squares that cages leave of a row, column or block.
    #[doc(alias = "DIFF_KINTERSECT")]
    Leftovers,
}

/// How a solve ended, in the order in which C compares it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Outcome {
    /// With the hardest rule that it took.
    ///
    /// In a Killer puzzle that has no solution, or while guessing in one that has, the
    /// grid may still have empty squares, as in C.
    Solved(Difficulty),
    /// There are several solutions.
    #[doc(alias = "DIFF_AMBIGUOUS")]
    Ambiguous,
    /// There is no solution, or it takes more than was allowed.
    #[doc(alias = "DIFF_IMPOSSIBLE")]
    Impossible,
}

/// How hard a puzzle was.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Levels {
    /// How the solve ended, with the hardest rule that isn't about cages.
    pub outcome: Outcome,
    /// The hardest rule for cages that it took. [`CageRules::Single`] without cages.
    #[doc(alias = "kdiff")]
    pub cage_rules: CageRules,
}

/// Numbers as bits, from bit 1 for a 1.
type Numbers = u32;

const fn bit(number: Digit) -> Numbers {
    1 << number
}

fn numbers(set: Numbers) -> impl Iterator<Item = Digit> {
    (1..Numbers::BITS as Digit).filter(move |&number| set & bit(number) != 0)
}

/// The number of a set, if it has only one.
fn only(set: Numbers) -> Option<Digit> {
    set.is_power_of_two().then(|| set.trailing_zeros() as Digit)
}

/// Fills in the grid with rules up to a difficulty, and any rules for cages.
///
/// If there are several solutions, `grid` gets the first. If there is none, it is left as
/// far as it got.
#[doc(alias = "solver")]
pub(super) fn solve(
    board: &Board,
    cages: Option<&Cages>,
    grid: &mut [Digit],
    hardest: Difficulty,
    log: &mut SolverLog,
) -> Levels {
    let puzzle = Puzzle {
        board,
        cages,
        regions: board.regions().map(|kind| board.squares(kind)).collect(),
        hardest,
    };
    Solver::new(&puzzle, grid, log).run()
}

/// What stays the same while guessing.
struct Puzzle<'a> {
    board: &'a Board,
    cages: Option<&'a Cages>,
    /// The squares of each region, in the order of [`Board::regions`].
    regions: Vec<Vec<usize>>,
    /// The hardest rules to use.
    #[doc(alias = "maxdiff")]
    hardest: Difficulty,
}

/// Why solving stops early.
enum Stop {
    /// There is no solution.
    Contradiction,
    /// C notices that there is no solution, but doesn't report it.
    Unnoticed,
}

/// The empty squares of cages, with the sums they must have.
struct OpenCages {
    /// The puzzle's cages, some of them divided further.
    #[doc(alias = "kblocks")]
    blocks: Blocks,
    #[doc(alias = "kclues")]
    sums: Vec<Digit>,
    /// Squares of several cages whose sum is known too.
    #[doc(alias = "extra_cages")]
    deduced: Vec<(Vec<usize>, Digit)>,
}

#[doc(alias = "solver_usage")]
struct Solver<'a> {
    puzzle: &'a Puzzle<'a>,
    grid: &'a mut [Digit],
    /// The numbers each square can still have.
    #[doc(alias = "cube")]
    possible: Vec<Numbers>,
    /// The numbers that are filled in, for each region.
    #[doc(alias("row", "col", "blk", "diag"))]
    placed: Vec<Numbers>,
    cages: Option<OpenCages>,
    /// The hardest rules that were used.
    difficulty: Difficulty,
    cage_rules: CageRules,
    log: &'a mut SolverLog,
}

impl<'a> Solver<'a> {
    fn new(puzzle: &'a Puzzle<'a>, grid: &'a mut [Digit], log: &'a mut SolverLog) -> Self {
        let board = puzzle.board;
        let all = (1..=board.size as Digit).fold(0, |set, number| set | bit(number));
        let cages = puzzle.cages.map(|cages| OpenCages {
            blocks: cages.blocks.clone(),
            sums: (0..cages.blocks.count()).map(|c| cages.sum(c)).collect(),
            deduced: Vec::new(),
        });
        Self {
            puzzle,
            grid,
            possible: vec![all; board.area()],
            placed: vec![0; puzzle.regions.len()],
            cages,
            difficulty: Difficulty::Trivial,
            cage_rules: CageRules::Single,
            log,
        }
    }

    fn run(mut self) -> Levels {
        let outcome = match self.deduce() {
            Ok(()) => self.finish(),
            Err(Stop::Contradiction) => Outcome::Impossible,
            Err(Stop::Unnoticed) => Outcome::Solved(self.difficulty),
        };
        self.log.line(format_args!(
            "{} found",
            match outcome {
                Outcome::Solved(_) => "one solution",
                Outcome::Ambiguous => "multiple solutions",
                Outcome::Impossible => "no solution",
            }
        ));
        Levels {
            outcome,
            cage_rules: self.cage_rules,
        }
    }

    /// Uses all rules but guessing until none finds more.
    fn deduce(&mut self) -> Result<(), Stop> {
        for square in 0..self.grid.len() {
            let number = self.grid[square];
            if number != 0 {
                self.require(square, number)?;
                self.place(square, number);
            }
        }
        while self.step()? {}
        Ok(())
    }

    /// Tries the rules from the easiest. Returns whether one found something.
    fn step(&mut self) -> Result<bool, Stop> {
        let hardest = self.puzzle.hardest;
        let mut rules = [
            (Difficulty::Trivial, Self::place_in_blocks as Rule<'a>),
            (Difficulty::Trivial, Self::use_cages),
            (Difficulty::Basic, Self::place_in_lines),
            (Difficulty::Basic, Self::fill_squares),
            (Difficulty::Intermediate, |s| Ok(s.intersect_all())),
            (Difficulty::Advanced, Self::find_sets),
            (Difficulty::Extreme, Self::find_number_sets),
            (Difficulty::Extreme, |s| Ok(s.find_chain())),
        ]
        .into_iter()
        .take_while(|&(difficulty, _)| difficulty <= hardest);
        rules
            .find_map(|(difficulty, rule)| match rule(self) {
                Ok(false) => None,
                Ok(true) => {
                    self.difficulty = self.difficulty.max(difficulty);
                    Some(Ok(true))
                }
                Err(stop) => Some(Err(stop)),
            })
            .unwrap_or(Ok(false))
    }

    /// Checks that a square can have a number.
    fn require(&self, square: usize, number: Digit) -> Result<(), Stop> {
        if self.possible[square] & bit(number) == 0 {
            Err(Stop::Contradiction)
        } else {
            Ok(())
        }
    }

    /// Fills in a number, and rules it out in the regions of the square.
    #[doc(alias = "solver_place")]
    fn place(&mut self, square: usize, number: Digit) {
        let Puzzle { board, regions, .. } = self.puzzle;
        for region in board.regions_of(square) {
            let region = board.index(region);
            for &other in &regions[region] {
                self.possible[other] &= !bit(number);
            }
            self.placed[region] |= bit(number);
        }
        self.possible[square] = bit(number);
        self.grid[square] = number;
    }

    fn rule_out(&mut self, square: usize, number: Digit) {
        self.possible[square] &= !bit(number);
        let place = self.puzzle.board.place(square);
        self.log
            .line(format_args!("  ruling out {number} at {place}"));
    }

    /// Logs a rule and that it found a contradiction.
    fn contradict(&mut self, rule: fmt::Arguments<'_>, what: &str) -> Stop {
        self.log.line(format_args!("{rule}:"));
        self.log.line(format_args!("  {what}"));
        Stop::Contradiction
    }

    /// Fills in the only possibility that is left, if it isn't filled in yet.
    #[doc(alias = "solver_elim")]
    fn place_only(&mut self, square: usize, number: Digit, rule: fmt::Arguments<'_>) -> bool {
        if self.grid[square] != 0 {
            return false;
        }
        let place = self.puzzle.board.place(square);
        self.log.line(format_args!("{rule}:"));
        self.log.line(format_args!("  placing {number} at {place}"));
        self.place(square, number);
        true
    }

    fn place_in_blocks(&mut self) -> Result<bool, Stop> {
        self.place_in(0..self.puzzle.board.size)
    }

    fn place_in_lines(&mut self) -> Result<bool, Stop> {
        self.place_in(self.puzzle.board.size..self.puzzle.regions.len())
    }

    /// Finds a number with only one square in a region.
    fn place_in(&mut self, regions: Range<usize>) -> Result<bool, Stop> {
        let puzzle = self.puzzle;
        let board = puzzle.board;
        let kinds = board.regions().skip(regions.start);
        for (region, kind) in regions.zip(kinds) {
            let squares = &puzzle.regions[region];
            for number in 1..=board.size as Digit {
                if self.placed[region] & bit(number) != 0 {
                    continue;
                }
                let name = board.name(kind);
                let rule = format_args!("positional elimination, {number} in {name}");
                let mut fits = squares
                    .iter()
                    .filter(|&&square| self.possible[square] & bit(number) != 0);
                match (fits.next(), fits.next()) {
                    (None, _) => return Err(self.contradict(rule, "no possibilities available")),
                    (Some(&square), None) if self.place_only(square, number, rule) => {
                        return Ok(true);
                    }
                    _ => {}
                }
            }
        }
        Ok(false)
    }

    /// Finds a square with only one possible number.
    fn fill_squares(&mut self) -> Result<bool, Stop> {
        let board = self.puzzle.board;
        for x in 0..board.size {
            for y in 0..board.size {
                let square = y * board.size + x;
                if self.grid[square] != 0 {
                    continue;
                }
                let place = board.place(square);
                let rule = format_args!("numeric elimination at {place}");
                if self.possible[square] == 0 {
                    return Err(self.contradict(rule, "no possibilities available"));
                }
                if let Some(number) = only(self.possible[square])
                    && self.place_only(square, number, rule)
                {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Finds a number that a region must have where it overlaps with another.
    fn intersect_all(&mut self) -> bool {
        let board = self.puzzle.board;
        let size = board.size;
        for (line, kind) in board.regions().enumerate().skip(size) {
            for block in 0..size {
                let block_kind = RegionKind::Block(block);
                for number in 1..=size as Digit {
                    if (self.placed[line] | self.placed[block]) & bit(number) != 0 {
                        continue;
                    }
                    if self.intersect(kind, block_kind, number)
                        || self.intersect(block_kind, kind, number)
                    {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// Rules a number out in the rest of `other`, if in `region` it only fits where both
    /// overlap.
    #[doc(alias = "solver_intersect")]
    fn intersect(&mut self, region: RegionKind, other: RegionKind, number: Digit) -> bool {
        let puzzle = self.puzzle;
        let board = puzzle.board;
        let squares = |region| puzzle.regions[board.index(region)].iter().copied();
        let fits = |possible: &[Numbers], square: usize| possible[square] & bit(number) != 0;
        if squares(region).any(|s| fits(&self.possible, s) && !board.contains(other, s)) {
            return false;
        }
        let mut found = false;
        for square in squares(other) {
            if !fits(&self.possible, square) || board.contains(region, square) {
                continue;
            }
            if !found {
                let (region, other) = (board.name(region), board.name(other));
                self.log.line(format_args!(
                    "intersectional analysis, {number} in {region} vs {other}:"
                ));
            }
            found = true;
            self.rule_out(square, number);
        }
        found
    }

    /// Finds sets of numbers and squares in regions.
    fn find_sets(&mut self) -> Result<bool, Stop> {
        let Puzzle { board, regions, .. } = self.puzzle;
        for (squares, kind) in regions.iter().zip(board.regions()) {
            let rows: Vec<_> = squares.iter().map(|&s| self.possible[s]).collect();
            let cell = |i: usize, number| (squares[i], number);
            let name = board.name(kind);
            if self.find_set(&rows, cell, format_args!("set elimination, {name}"))? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Finds sets of rows and columns for a number.
    fn find_number_sets(&mut self) -> Result<bool, Stop> {
        let size = self.puzzle.board.size;
        for number in 1..=size as Digit {
            let rows = self.possible.chunks(size).map(|row| {
                let columns = (1..).zip(row);
                let columns = columns.filter(|&(_, &set)| set & bit(number) != 0);
                columns.fold(0, |set, (column, _)| set | bit(column))
            });
            let rows: Vec<_> = rows.collect();
            let cell = |y: usize, column: Digit| (y * size + usize::from(column) - 1, number);
            let rule = format_args!("positional set elimination, number {number}");
            if self.find_set(&rows, cell, rule)? {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Finds as many rows as columns, so that these rows have bits only in these columns.
    /// Then the other rows can't have them there.
    ///
    /// `cell` gives the square and the number that a row and a bit stand for.
    #[doc(alias = "solver_set")]
    fn find_set(
        &mut self,
        rows: &[Numbers],
        cell: impl Fn(usize, Digit) -> (usize, Digit),
        rule: fmt::Arguments<'_>,
    ) -> Result<bool, Stop> {
        if rows.contains(&0) {
            return Err(self.contradict(rule, "solver_set: impossible on entry"));
        }
        // Leave out rows with one bit, and the columns of these.
        let done = rows.iter().filter(|row| row.is_power_of_two());
        let done = done.fold(0, |done, row| done | row);
        let is_open = |&(_, row): &(usize, &Numbers)| !row.is_power_of_two();
        let open_rows: Vec<_> = rows.iter().enumerate().filter(is_open).collect();
        let columns: Vec<_> = (1..=rows.len() as Digit)
            .filter(|&column| done & bit(column) == 0)
            .collect();
        let n = columns.len();
        if open_rows.len() != n {
            // Two squares with the same only number, which other rules find first.
            return Err(Stop::Contradiction);
        }
        // The first column is the highest bit, so that sets come in C's order.
        let place = |i: usize| 1_u32 << (n - 1 - i);
        let grid: Vec<_> = open_rows
            .iter()
            .map(|&(_, &row)| {
                let set = (0..n).filter(|&i| row & bit(columns[i]) != 0);
                set.fold(0, |set, i| set | place(i))
            })
            .collect();

        for set in 0..1_u32 << n {
            let count = set.count_ones() as usize;
            if count <= 1 || count + 1 >= n {
                continue;
            }
            // Rows without a bit in the set have only the other columns.
            let outside = grid.iter().filter(|&row| row & set == 0).count();
            if outside + count > n {
                return Err(self.contradict(rule, "contradiction reached"));
            }
            if outside + count < n {
                continue;
            }
            let mut found = false;
            for (row, &(index, _)) in grid.iter().zip(&open_rows) {
                if row & set == 0 {
                    continue;
                }
                for i in (0..n).filter(|&i| row & !set & place(i) != 0) {
                    if !found {
                        self.log.line(format_args!("{rule}:"));
                    }
                    found = true;
                    let (square, number) = cell(index, columns[i]);
                    self.rule_out(square, number);
                }
            }
            if found {
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Finds a chain of squares with two possible numbers each, one end of which must have
    /// a number, so that no square in line with both ends can have it.
    ///
    /// If the first square doesn't have the number, each square in the chain forces the
    /// next, until the last has it.
    #[doc(alias = "solver_forcing")]
    fn find_chain(&mut self) -> bool {
        const NONE: Digit = 0;
        let board = self.puzzle.board;
        let pair = |set: Numbers| (set.count_ones() == 2).then_some(set);
        for start in 0..board.area() {
            let Some(both) = pair(self.possible[start]) else {
                continue;
            };
            for number in numbers(both) {
                // The number that each square in the chain is forced to have, and the
                // square before it.
                let mut forced = vec![NONE; board.area()];
                let mut before = vec![start; board.area()];
                forced[start] = only(both & !bit(number)).unwrap_or(NONE);
                let mut queue = vec![start];
                let mut head = 0;
                while let Some(&square) = queue.get(head) {
                    head += 1;
                    let current = forced[square];
                    for next in self.neighbours(square) {
                        let set = self.possible[next];
                        if forced[next] != NONE || set & bit(current) == 0 {
                            continue;
                        }
                        if let Some(set) = pair(set) {
                            queue.push(next);
                            before[next] = square;
                            forced[next] = only(set & !bit(current)).unwrap_or(NONE);
                        }
                        if current == number && board.are_in_line(next, start) {
                            self.log_chain(number, square, &before);
                            self.rule_out(next, number);
                            return true;
                        }
                    }
                }
            }
        }
        false
    }

    /// The squares in line with a square and itself, some more than once.
    fn neighbours(&self, square: usize) -> impl Iterator<Item = usize> + use<'a> {
        let puzzle = self.puzzle;
        let board = puzzle.board;
        // C's order: the column, the row, the block, and the diagonals.
        let mut kinds: Vec<_> = board.regions_of(square).collect();
        kinds[..3].reverse();
        let regions = kinds.into_iter().map(|kind| board.index(kind));
        regions.flat_map(|region| puzzle.regions[region].iter().copied())
    }

    fn log_chain(&mut self, number: Digit, last: usize, before: &[usize]) {
        if !self.log.enabled() {
            return;
        }
        let mut squares = vec![last];
        let mut square = last;
        while before[square] != square {
            square = before[square];
            squares.push(square);
        }
        let places = squares.iter().map(|&s| self.puzzle.board.place(s));
        let places: Vec<_> = places.map(|place| place.to_string()).collect();
        let places = places.join("-");
        self.log
            .line(format_args!("forcing chain, {number} at ends of {places}"));
    }

    /// Tries the rules for cages, from the easiest.
    fn use_cages(&mut self) -> Result<bool, Stop> {
        if self.cages.is_none() {
            return Ok(false);
        }
        // C checks them in this order, though the second is the hardest.
        for (rules, find) in [
            (CageRules::Single, Self::fill_cages as Rule<'a>),
            (CageRules::Leftovers, Self::deduce_cages),
            (CageRules::Extremes, |s| Ok(s.use_extremes())),
            (CageRules::Sums, Self::use_sums),
        ] {
            if find(self)? {
                self.cage_rules = self.cage_rules.max(rules);
                return Ok(true);
            }
        }
        Ok(false)
    }

    /// Takes filled squares out of cages, and fills those with one square left.
    fn fill_cages(&mut self) -> Result<bool, Stop> {
        let Some(cages) = &mut self.cages else {
            return Ok(false);
        };
        for (cage, sum) in cages.sums.iter_mut().enumerate() {
            for i in (0..cages.blocks.squares(cage).len()).rev() {
                let square = cages.blocks.squares(cage)[i];
                let number = self.grid[square];
                if number == 0 {
                    continue;
                }
                cages.blocks.remove(square);
                *sum = sum.checked_sub(number).ok_or(Stop::Contradiction)?;
                // Numbers in a cage are different.
                for &other in cages.blocks.squares(cage) {
                    self.possible[other] &= !bit(number);
                }
            }
        }

        let single = cages.blocks.iter().zip(&cages.sums);
        let single = single.filter_map(|(squares, &sum)| match *squares {
            [square] => Some((square, sum)),
            _ => None,
        });
        let single: Vec<_> = single.collect();
        let size = self.puzzle.board.size;
        for &(square, sum) in &single {
            if !(1..=size).contains(&usize::from(sum)) {
                return Err(Stop::Contradiction);
            }
            self.require(square, sum)?;
            self.place(square, sum);
            // C logs all of them in the first row.
            let place = Place(square % size + 1, 1);
            let action = format_args!("placing {sum} at {place}");
            log_padded(self.log, "killer single-square cage", action);
        }
        Ok(!single.is_empty())
    }

    /// Finds the sums of squares that whole cages leave of a row, column or block.
    fn deduce_cages(&mut self) -> Result<bool, Stop> {
        let board = self.puzzle.board;
        let size = board.size;
        let mut has_placed = false;
        if let Some(cages) = &mut self.cages {
            cages.deduced.clear();
        }
        // First rows, then columns, then blocks.
        for region in (size..3 * size).chain(0..size) {
            let mut left = self.puzzle.regions[region].clone();
            let covered = self.take_whole_cages(&mut left);
            if left.len() == size || left.is_empty() {
                continue;
            }
            let sum = (size * (size + 1) / 2) as i32 - covered;
            let Some(sum) = Digit::try_from(sum).ok().filter(|&sum| sum > 0) else {
                // C forgets to say so when it may guess, and aborts otherwise.
                return Err(match self.puzzle.hardest {
                    Difficulty::Unreasonable => Stop::Unnoticed,
                    _ => Stop::Contradiction,
                });
            };
            if let [square] = *left {
                if usize::from(sum) > size {
                    return Err(Stop::Contradiction);
                }
                self.require(square, sum)?;
                self.place(square, sum);
                has_placed = true;
                let place = board.place(square);
                let action = format_args!("placing {sum} at {place}");
                log_padded(self.log, "killer single-square deduced cage", action);
            }
            let Some(cages) = &mut self.cages else {
                continue;
            };
            let cage = cages.blocks.of(left[0]);
            if left.iter().all(|&square| cages.blocks.of(square) == cage) {
                cages.blocks.split_off(&left);
                // A sum that is too low wraps, as in C.
                cages.sums[cage] = cages.sums[cage].wrapping_sub(sum);
                cages.sums.push(sum);
            } else {
                cages.deduced.push((left, sum));
            }
        }
        Ok(has_placed)
    }

    /// Takes out filled squares, and cages that are completely among the squares. Returns
    /// the sum of what was taken out.
    #[doc(alias = "filter_whole_cages")]
    fn take_whole_cages(&self, squares: &mut Vec<usize>) -> i32 {
        let mut sum = 0;
        squares.retain(|&square| {
            sum += i32::from(self.grid[square]);
            self.grid[square] == 0
        });
        let Some(cages) = &self.cages else {
            return sum;
        };
        // The squares before this are of cages that are not completely there.
        let mut kept = 0;
        for (cage, &cage_sum) in cages.blocks.iter().zip(&cages.sums) {
            if kept >= squares.len() {
                break;
            }
            // Bring the squares of the cage together.
            let mut end = kept;
            for square in cage {
                if let Some(at) = squares[kept..].iter().position(|s| s == square) {
                    squares.swap(end, kept + at);
                    end += 1;
                }
            }
            if end - kept == cage.len() {
                squares.drain(kept..end);
                if !cage.is_empty() {
                    sum += i32::from(cage_sum);
                }
            } else {
                kept = end;
            }
        }
        sum
    }

    /// Rules out numbers that are too high or too low for the sum of a cage, whatever the
    /// other squares have.
    fn use_extremes(&mut self) -> bool {
        let Some(cages) = &self.cages else {
            return false;
        };
        let shown = cages.blocks.iter().zip(&cages.sums);
        let shown = shown.map(|(squares, &sum)| (squares, sum, ""));
        let deduced = cages.deduced.iter();
        let deduced = deduced.map(|(squares, sum)| (&**squares, *sum, "using deduced cages"));
        let mut found = false;
        for (squares, sum, note) in shown.chain(deduced) {
            found |= rule_out_extremes(
                &mut self.possible,
                self.puzzle.board,
                (squares, i32::from(sum)),
                note,
                self.log,
            );
        }
        found
    }

    /// Rules out numbers that are in no set with the sum of a cage.
    fn use_sums(&mut self) -> Result<bool, Stop> {
        let Some(cages) = &self.cages else {
            return Ok(false);
        };
        let board = self.puzzle.board;
        let shown = cages.blocks.iter().zip(&cages.sums);
        let shown = shown.map(|(squares, &sum)| (squares, sum, "regular clues"));
        // In deduced cages, numbers can be the same if they aren't in line.
        let are_different = |squares: &[usize]| {
            !(2..=4).contains(&squares.len())
                || board.regions_of(squares[0]).take(3).any(|region| {
                    let mut others = squares.iter();
                    others.all(|&square| board.contains(region, square))
                })
        };
        let deduced = cages.deduced.iter();
        let deduced = deduced.filter(|(squares, _)| are_different(squares));
        let deduced = deduced.map(|(squares, sum)| (&**squares, *sum, "deduced clues"));
        let mut found = false;
        for (squares, sum, name) in shown.chain(deduced) {
            found |= rule_out_by_sums(&mut self.possible, board, (squares, sum), name, self.log)?;
        }
        Ok(found)
    }

    /// Guesses if there are empty squares and it is allowed.
    fn finish(&mut self) -> Outcome {
        let is_empty = |&square: &usize| self.grid[square] == 0;
        let empty = (0..self.grid.len()).filter(is_empty);
        // The first square with the fewest numbers.
        let Some(square) = empty.min_by_key(|&s| self.possible[s].count_ones()) else {
            return Outcome::Solved(self.difficulty);
        };
        if self.puzzle.hardest < Difficulty::Unreasonable {
            return Outcome::Impossible;
        }

        let place = self.puzzle.board.place(square);
        let choices = self.possible[square];
        if self.log.enabled() {
            let names: Vec<_> = numbers(choices).map(|number| number.to_string()).collect();
            let names = names.join(" or ");
            self.log
                .line(format_args!("recursing on {place} [{names}]"));
        }
        let start = self.grid.to_vec();
        let mut outcome = Outcome::Impossible;
        for number in numbers(choices) {
            let mut grid = start.clone();
            grid[square] = number;
            self.log.line(format_args!("guessing {number} at {place}"));
            let puzzle = self.puzzle;
            let result = self
                .log
                .nested(|log| Solver::new(puzzle, &mut grid, log).run());
            self.log
                .line(format_args!("retracting {number} at {place}"));
            if outcome == Outcome::Impossible && result.outcome != Outcome::Impossible {
                self.grid.copy_from_slice(&grid);
            }
            outcome = match (outcome, result.outcome) {
                (_, Outcome::Impossible) => outcome,
                (Outcome::Impossible, Outcome::Solved(_)) => {
                    Outcome::Solved(Difficulty::Unreasonable)
                }
                _ => return Outcome::Ambiguous,
            };
        }
        outcome
    }
}

/// Uses one rule. Returns whether it found something.
type Rule<'a> = fn(&mut Solver<'a>) -> Result<bool, Stop>;

/// Logs what a rule for cages did.
///
/// C pads the name of the rule to the indentation instead of indenting the line.
fn log_padded(log: &mut SolverLog, rule: &str, action: fmt::Arguments<'_>) {
    let width = 4 * log.depth();
    log.raw(format_args!("{rule:>width$}  {action}\n"));
}

#[doc(alias = "solver_killer_minmax")]
fn rule_out_extremes(
    possible: &mut [Numbers],
    board: &Board,
    (squares, sum): (&[usize], i32),
    note: &str,
    log: &mut SolverLog,
) -> bool {
    if sum == 0 {
        return false;
    }
    let lowest = |set: Numbers| numbers(set).next().map_or(0, i32::from);
    let highest = |set: Numbers| set.checked_ilog2().unwrap_or(0) as i32;
    let mut found = false;
    for &square in squares {
        let others = squares.iter().filter(|&&other| other != square);
        let (least, most) = others.fold((0, 0), |(least, most), &other| {
            let set = possible[other];
            (least + lowest(set), most + highest(set))
        });
        for number in numbers(possible[square]) {
            let value = i32::from(number);
            for (is_out, what) in [(most + value < sum, "low"), (least + value > sum, "high")] {
                if is_out {
                    found = true;
                    possible[square] &= !bit(number);
                    let place = board.place(square);
                    let action =
                        format_args!("ruling out {number} at {place} as too {what} {note}");
                    log_padded(log, "killer minmax analysis", action);
                }
            }
        }
    }
    found
}

/// The sets of 2, 3 and 4 different numbers up to 9, by how many there are and their sum.
#[doc(alias("sum_bits2", "sum_bits3", "sum_bits4", "precompute_sum_bits"))]
static SETS: LazyLock<[Vec<Vec<Numbers>>; 5]> = LazyLock::new(|| {
    let mut sets: [Vec<Vec<Numbers>>; 5] = std::array::from_fn(|_| vec![Vec::new(); 31]);
    for set in (0..1 << 9).map(|set| set << 1) {
        let sum: usize = numbers(set).map(usize::from).sum();
        if let Some(sets) = sets.get_mut(set.count_ones() as usize)
            && let Some(sets) = sets.get_mut(sum)
        {
            sets.push(set);
        }
    }
    sets
});

/// Rules out numbers that are in no set with a sum, in squares that all have to be
/// different. It doesn't look at more than four squares.
#[doc(alias = "solver_killer_sums")]
fn rule_out_by_sums(
    possible: &mut [Numbers],
    board: &Board,
    (squares, sum): (&[usize], Digit),
    name: &str,
    log: &mut SolverLog,
) -> Result<bool, Stop> {
    let count = squares.len();
    match (count, sum) {
        (0, 0) => return Ok(false),
        (0, _) => {
            log.line(format_args!("killer: cage has no usable squares left"));
            return Err(Stop::Contradiction);
        }
        // C aborts here.
        (_, 0) => return Err(Stop::Contradiction),
        (2..=4, _) => {}
        _ => return Ok(false),
    }
    // Sets with numbers that are too high for the grid count too, as in C.
    let too_high = Numbers::MAX << (board.size + 1);
    let fits = |set: &&Numbers| {
        let mut squares = squares.iter();
        squares.all(|&square| **set & (possible[square] | too_high) != 0)
    };
    let sets = SETS[count].get(usize::from(sum));
    let allowed = sets.into_iter().flatten().filter(fits);
    let allowed = allowed.fold(0, |allowed, set| allowed | set);
    if allowed == 0 {
        return Err(Stop::Contradiction);
    }

    let mut found = false;
    for &square in squares {
        for number in numbers(possible[square] & !allowed) {
            found = true;
            possible[square] &= !bit(number);
            log_padded(log, "killer sums analysis", format_args!("using {name}"));
            let place = board.place(square);
            log.line(format_args!(
                "  ruling out {number} at {place} due to impossible {count}-sum"
            ));
        }
    }
    Ok(found)
}
