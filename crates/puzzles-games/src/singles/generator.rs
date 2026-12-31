//! The generator: black squares on a Latin rectangle, with numbers under them that the
//! solver can find.

use puzzles_core::latin::{self, Digit};
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::Difficulty;
use super::board::{Board, Mark};
use super::solver::{Outcome, Solver};

/// How often other numbers are tried under the same black squares.
const MAX_TRIES: usize = 20;

/// How often each number is in each row and column.
struct Counts {
    w: usize,
    /// The longer side, which is also the largest number.
    order: usize,
    rows: Vec<u32>,
    columns: Vec<u32>,
}

impl Counts {
    /// Counts the numbers on white squares.
    fn new(board: &Board) -> Self {
        let order = board.w.max(board.h);
        let mut counts = Self {
            w: board.w,
            order,
            rows: vec![0; board.h * order],
            columns: vec![0; board.w * order],
        };
        for (square, &number) in board.numbers.iter().enumerate() {
            if !board.is_black(square) {
                counts.add(square, usize::from(number) - 1);
            }
        }
        counts
    }

    /// Where the counts of a number, less one, are for the row and column of a square.
    const fn places(&self, square: usize, number: usize) -> (usize, usize) {
        let (x, y) = (square % self.w, square / self.w);
        (y * self.order + number, x * self.order + number)
    }

    fn get(&self, square: usize, number: usize) -> (u32, u32) {
        let (row, column) = self.places(square, number);
        (self.rows[row], self.columns[column])
    }

    fn add(&mut self, square: usize, number: usize) {
        let (row, column) = self.places(square, number);
        self.rows[row] += 1;
        self.columns[column] += 1;
    }

    /// Chooses a number for under a black square, and counts it.
    ///
    /// It must be in the row or column already: otherwise the square needn't be black.
    /// Best is a number that is once in both, which leaves fewer numbers that are there
    /// only once and so easy to tell.
    #[doc(alias = "best_black_col")]
    fn choose(&mut self, square: usize, rng: &mut RandomState) -> Digit {
        let mut numbers: Vec<usize> = (0..self.order).collect();
        rng.shuffle(&mut numbers);
        let find = |fits: fn((u32, u32)) -> bool| {
            let mut numbers = numbers.iter().copied();
            numbers.find(|&number| fits(self.get(square, number)))
        };
        // No row is all black, so there is always one.
        let number = find(|counts| counts == (1, 1))
            .or_else(|| find(|counts| counts != (0, 0)))
            .unwrap_or(0);
        self.add(square, number);
        number as Digit + 1
    }
}

/// Makes a Latin rectangle with as many black squares as fit.
fn blacken(w: usize, h: usize, rng: &mut RandomState) -> Board {
    loop {
        let board = Board::new(w, h, latin::generate_rect(w, h, rng));
        let mut squares: Vec<usize> = (0..w * h).collect();
        rng.shuffle(&mut squares);
        let mut log = SolverLog::quiet();
        let mut solver = Solver::new(board, &mut log);
        for square in squares {
            if solver.board.marks[square].is_some() {
                continue;
            }
            solver.add(square, Mark::Black, "Generator: adding random black cell");
            solver.apply();
            // The circles that follow keep later black squares from breaking a rule.
            solver.only_ways_out();
            solver.apply();
            solver.splits();
            solver.apply();
            if solver.is_impossible {
                break;
            }
        }
        // C would never end if it weren't, but the circles see to that.
        if !solver.is_impossible {
            return solver.board;
        }
    }
}

/// Whether a puzzle can be solved with the rules of its difficulty, and not with those of
/// the one below, even with the help of numbers that are there only once.
#[doc(alias = "new_game_is_good")]
fn is_good(board: &Board, difficulty: Difficulty) -> bool {
    let is_solved = |difficulty, is_sneaky| {
        let board = Board::new(board.w, board.h, board.numbers.clone());
        let mut log = SolverLog::quiet();
        Solver::new(board, &mut log).solve(difficulty, is_sneaky) == Outcome::Solved
    };
    is_solved(difficulty, false)
        && match difficulty {
            Difficulty::Easy => true,
            Difficulty::Tricky => !is_solved(Difficulty::Easy, true),
        }
}

/// Makes the numbers of a puzzle.
#[doc(alias = "new_game_desc")]
pub(super) fn generate(
    w: usize,
    h: usize,
    difficulty: Difficulty,
    rng: &mut RandomState,
) -> Vec<Digit> {
    // Smaller puzzles are never tricky.
    let difficulty = if w < 4 || h < 4 {
        Difficulty::Easy
    } else {
        difficulty
    };
    loop {
        let mut board = blacken(w, h, rng);
        // As in C, the numbers of earlier tries stay counted.
        let mut counts = Counts::new(&board);
        for _ in 0..=MAX_TRIES {
            for square in 0..w * h {
                if board.is_black(square) {
                    board.numbers[square] = counts.choose(square, rng);
                }
            }
            if is_good(&board, difficulty) {
                return board.numbers;
            }
        }
    }
}
