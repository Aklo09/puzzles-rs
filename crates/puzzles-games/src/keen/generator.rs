//! Makes puzzles: divides a solution into blocks, and gives each a clue.

use puzzles_core::dsf::{DisjointSets, MinDsf};
use puzzles_core::latin::{self, Digit, Outcome};
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::Difficulty;
use super::blocks::{Blocks, Clue, Op};
use super::solver::solve;

/// The most squares in a block.
///
/// In larger ones, products get too long for the square, and there are too many ways
/// to fill them.
#[doc(alias = "MAXBLK")]
const MAX_BLOCK: usize = 6;

/// Makes a puzzle that needs a difficulty. Returns it with its solution.
#[doc(alias = "new_game_desc")]
pub(super) fn generate(
    size: usize,
    difficulty: Difficulty,
    multiplication_only: bool,
    rng: &mut RandomState,
) -> (Blocks, Vec<Digit>) {
    // Puzzles this small are never harder.
    let difficulty = if size == 3 {
        difficulty.min(Difficulty::Normal)
    } else {
        difficulty
    };
    let chooser = Chooser {
        size,
        difficulty,
        multiplication_only,
    };

    loop {
        let solution = latin::generate(size, rng);
        let mut order: Vec<_> = (0..size * size).collect();
        rng.shuffle(&mut order);
        let Some(mut blocks) = divide(size, &order, rng) else {
            continue;
        };
        rng.shuffle(&mut order);
        chooser.choose(&mut blocks, &order, &solution);

        let needs = |difficulty| {
            let (outcome, _) = solve(&blocks, difficulty, &mut SolverLog::quiet());
            match outcome {
                Outcome::Solved { difficulty } => Some(difficulty),
                _ => None,
            }
        };
        if difficulty.easier().is_some_and(|d| needs(d).is_some()) {
            continue;
        }
        if needs(difficulty) == Some(difficulty as usize) {
            return (blocks, solution);
        }
    }
}

/// The squares next to one, to the left, right, above and below.
fn neighbours(size: usize, square: usize) -> impl Iterator<Item = usize> {
    let (x, y) = (square % size, square / size);
    [
        (x > 0).then(|| square - 1),
        (x + 1 < size).then_some(square + 1),
        (y > 0).then(|| square - size),
        (y + 1 < size).then_some(square + size),
    ]
    .into_iter()
    .flatten()
}

/// Divides the grid into blocks, many of them of two squares, which can have any clue.
///
/// Where a square can go with several others, it takes the one that comes first in
/// `order`. Returns `None` if a square is left on its own.
fn divide(size: usize, order: &[usize], rng: &mut RandomState) -> Option<Blocks> {
    let area = size * size;
    let mut rank = vec![0; area];
    for (i, &square) in order.iter().enumerate() {
        rank[square] = i;
    }
    let mut sets = MinDsf::new(area);
    let mut is_single = vec![true; area];

    for square in 0..area {
        if !is_single[square] {
            continue;
        }
        let others = neighbours(size, square).filter(|&other| is_single[other]);
        // Three out of four, so that there are enough left for larger blocks.
        if let Some(other) = others.min_by_key(|&other| rank[other])
            && rng.upto(4) > 0
        {
            is_single[square] = false;
            is_single[other] = false;
            sets.union(square, other);
        }
    }
    for square in 0..area {
        if !is_single[square] {
            continue;
        }
        let others = neighbours(size, square).filter(|&other| sets.set_size(other) < MAX_BLOCK);
        let other = others.min_by_key(|&other| rank[other])?;
        is_single[square] = false;
        is_single[other] = false;
        sets.union(square, other);
    }
    Some(Blocks::new(size, &mut sets))
}

/// How good a kind of clue is for a block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Quality {
    Good,
    /// It tells too much.
    #[doc(alias = "BAD_SHIFT")]
    Poor,
}

/// Chooses clues.
struct Chooser {
    size: usize,
    difficulty: Difficulty,
    multiplication_only: bool,
}

impl Chooser {
    /// How good a kind of clue is for a block with some numbers. `None` if it can't be
    /// used.
    fn quality(&self, op: Op, numbers: &[Digit]) -> Option<Quality> {
        if self.multiplication_only {
            return (op == Op::Mul).then_some(Quality::Good);
        }
        let &[a, b] = numbers else {
            return matches!(op, Op::Add | Op::Mul).then_some(Quality::Good);
        };
        let (high, low) = (usize::from(a.max(b)), usize::from(a.min(b)));
        let size = self.size;
        let good_if = |is_good| {
            if is_good {
                Quality::Good
            } else {
                Quality::Poor
            }
        };
        match op {
            // Not the sums that only two numbers have.
            Op::Add => Some(good_if((5..2 * size - 2).contains(&(high + low)))),
            Op::Mul => {
                let product = high * low;
                let factors = (1..=size).filter(|n| {
                    product.is_multiple_of(*n) && product / n <= size && product / n != *n
                });
                let has_choice = factors.count() > 2;
                Some(good_if(has_choice || self.difficulty <= Difficulty::Normal))
            }
            Op::Sub => (high - low < size - 1).then_some(Quality::Good),
            Op::Div => {
                (high.is_multiple_of(low) && 2 * (high / low) <= size).then_some(Quality::Good)
            }
        }
    }

    /// Gives every block a clue, as many of each kind as possible.
    ///
    /// Blocks get their turn when their first squares come in `order`.
    fn choose(&self, blocks: &mut Blocks, order: &[usize], solution: &[Digit]) {
        let numbers: Vec<Vec<_>> = blocks
            .list
            .iter()
            .map(|block| block.squares.iter().map(|&s| solution[s]).collect())
            .collect();
        let is_first = |&square: &usize| blocks.list[blocks.of[square]].squares[0] == square;
        let firsts = order.iter().copied().filter(is_first);
        let mut left: Vec<_> = firsts.map(|square| blocks.of[square]).collect();
        // Each round finds one, since all blocks can have a sum or a product.
        while !left.is_empty() {
            for op in [Op::Div, Op::Sub, Op::Mul, Op::Add] {
                let find = |quality| {
                    let mut blocks = left.iter();
                    blocks.position(|&block| self.quality(op, &numbers[block]) == Some(quality))
                };
                if let Some(found) = find(Quality::Good).or_else(|| find(Quality::Poor)) {
                    let block = left.remove(found);
                    let value = op.result(&numbers[block]);
                    blocks.list[block].clue = value.map(|value| Clue { op, value });
                }
            }
        }
    }
}
