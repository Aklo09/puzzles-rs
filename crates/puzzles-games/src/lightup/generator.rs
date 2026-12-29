//! Light Up's generator. It places black squares and then lights at random,
//! gives every black square its number, and takes away as many numbers as the
//! solver can do without.

use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::board::{Board, Size, Square};
use super::solver::{Rules, Solver};
use super::{Difficulty, Symmetry};

/// How many grids to try before there are more black squares.
#[doc(alias = "MAX_GRIDGEN_TRIES")]
const TRIES: usize = 20;

/// Generates a puzzle: black squares and numbers, and white squares with
/// anything on them.
///
/// It never ends if no such puzzle can be found, as when all squares are black
/// and it shouldn't be Easy.
#[doc(alias = "new_game_desc")]
pub(super) fn generate(
    size: Size,
    mut black_percent: i32,
    symmetry: Symmetry,
    difficulty: Difficulty,
    rng: &mut RandomState,
) -> Vec<Square> {
    // C shuffles these once, so all grids lose their numbers in this order.
    let mut order: Vec<usize> = (0..size.area()).collect();
    rng.shuffle(&mut order);
    loop {
        for _ in 0..TRIES {
            let mut board = place_black(size, black_percent, symmetry, rng);
            place_lights(&mut board, rng);
            place_numbers(&mut board);
            if let Some(board) = remove_numbers(board, &order, difficulty) {
                return board.squares;
            }
        }
        if black_percent < 90 {
            black_percent += 5;
        }
    }
}

/// Makes some squares of an empty grid black.
#[doc(alias = "set_blacks")]
fn place_black(size: Size, black_percent: i32, symmetry: Symmetry, rng: &mut RandomState) -> Board {
    let Size { w, h } = size;
    // The part of the grid that is random. The rest is copied from it.
    let (part_w, part_h) = match symmetry {
        Symmetry::None | Symmetry::Unknown(_) => (w, h),
        Symmetry::Mirror2 | Symmetry::Rotate2 => (w, h.div_ceil(2)),
        Symmetry::Mirror4 => (w.div_ceil(2), h.div_ceil(2)),
        // Without the middle of an odd grid.
        Symmetry::Rotate4 => (w / 2, h.div_ceil(2)),
    };
    let mut is_black = vec![false; size.area()];
    let percent = u64::try_from(black_percent).unwrap_or(0);
    let count = (part_w * part_h) as u64 * percent / 100;
    for _ in 0..count {
        let square = loop {
            let x = rng.upto(part_w as u32) as usize;
            let y = rng.upto(part_h as u32) as usize;
            if !is_black[y * w + x] {
                break y * w + x;
            }
        };
        is_black[square] = true;
    }

    // Rows and columns in the middle are copied onto themselves, so the order
    // matters.
    for x in 0..part_w {
        for y in 0..part_h {
            let (right, below) = (w - 1 - x, h - 1 - y);
            let copies: &[(usize, usize)] = match symmetry {
                Symmetry::None | Symmetry::Unknown(_) => &[],
                Symmetry::Mirror2 => &[(x, below)],
                Symmetry::Rotate2 => &[(right, below)],
                Symmetry::Mirror4 => &[(right, y), (x, below), (right, below)],
                // Only for square grids.
                Symmetry::Rotate4 => &[(w - 1 - y, x), (right, below), (y, right)],
            };
            for &(copy_x, copy_y) in copies {
                is_black[copy_y * w + copy_x] = is_black[y * w + x];
            }
        }
    }
    if symmetry == Symmetry::Rotate4 && w % 2 == 1 && u64::from(rng.upto(100)) <= percent {
        is_black[h / 2 * w + w / 2] = true;
    }

    let squares = is_black.into_iter().map(|is_black| {
        if is_black {
            Square::Black(None)
        } else {
            Square::DARK
        }
    });
    Board {
        size,
        squares: squares.collect(),
    }
}

/// Lights every white square with lights that don't reach each other: puts one
/// on each, and takes away those that others make needless.
fn place_lights(board: &mut Board, rng: &mut RandomState) {
    let mut order: Vec<usize> = (0..board.size.area()).collect();
    rng.shuffle(&mut order);
    for square in 0..board.squares.len() {
        if !board.squares[square].is_black() {
            board.set_light(square, true);
        }
    }

    for &square in &order {
        if !board.squares[square].is_light() {
            continue;
        }
        let others = board.reach(square).others();
        let lights: Vec<usize> = others.filter(|&s| board.squares[s].is_light()).collect();
        if lights.is_empty() {
            continue;
        }
        if !lights.iter().any(|&light| is_needed(board, light)) {
            for light in lights {
                board.set_light(light, false);
            }
        }
        if !board.has_overlap() {
            return;
        }
    }
}

/// Whether a square would go dark without a light.
#[doc(alias = "check_dark")]
fn is_needed(board: &Board, light: usize) -> bool {
    let mut reach = board.reach(light).all();
    reach.any(|s| matches!(board.squares[s], Square::White { lights: 1, .. }))
}

/// Gives every black square its number.
fn place_numbers(board: &mut Board) {
    for square in 0..board.squares.len() {
        if board.squares[square].is_black() {
            // At most four.
            let count = board.lights_beside(square) as u8;
            board.squares[square] = Square::Black(Some(count));
        }
    }
}

/// Takes away the numbers that the solver doesn't need. Returns `None` if the
/// puzzle has several solutions, or isn't as hard as it should be.
fn remove_numbers(board: Board, order: &[usize], difficulty: Difficulty) -> Option<Board> {
    let mut solver = Solver::new(board);
    if !is_good(&mut solver, difficulty) {
        return None;
    }
    let mut fewer = solver.clone();
    for (square, used) in fewer.board.squares.iter_mut().zip(&fewer.used) {
        if !used && square.clue().is_some() {
            *square = Square::Black(None);
        }
    }
    if is_good(&mut fewer, difficulty) {
        solver = fewer;
    }

    for &square in order {
        let old = solver.board.squares[square];
        if old.clue().is_some() {
            solver.board.squares[square] = Square::Black(None);
            if !is_good(&mut solver, difficulty) {
                solver.board.squares[square] = old;
            }
        }
    }
    let easier = match difficulty {
        Difficulty::Easy => None,
        Difficulty::Tricky => Some(Difficulty::Easy),
        Difficulty::Hard | Difficulty::Unknown(_) => Some(Difficulty::Tricky),
    };
    let is_too_easy = easier.is_some_and(|easier| is_good(&mut solver, easier));
    (!is_too_easy).then_some(solver.board)
}

/// Whether the rules of a difficulty find just one solution, starting without
/// any lights.
#[doc(alias = "puzzle_is_good")]
fn is_good(solver: &mut Solver, difficulty: Difficulty) -> bool {
    clear(&mut solver.board);
    solver.solve(Rules::of(difficulty), &mut SolverLog::quiet()) == Some(1)
}

/// Takes everything off the white squares.
#[doc(alias = "unplace_lights")]
pub(super) fn clear(board: &mut Board) {
    for square in &mut board.squares {
        if !square.is_black() {
            *square = Square::DARK;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::board::Mark;
    use super::*;

    #[test]
    fn placed_lights_solve_the_puzzle() {
        let size = Size { w: 9, h: 7 };
        for seed in 0..50_u8 {
            let mut rng = RandomState::new(&[seed]);
            let mut board = place_black(size, 20, Symmetry::Mirror4, &mut rng);
            place_lights(&mut board, &mut rng);
            place_numbers(&mut board);
            assert!(board.is_solved(), "seed {seed}");
        }
    }

    #[test]
    fn grids_are_symmetric() {
        let size = Size { w: 7, h: 7 };
        for seed in 0..20_u8 {
            for (symmetry, image) in [
                (Symmetry::Mirror2, (|x, y| (x, 6 - y)) as fn(_, _) -> _),
                (Symmetry::Rotate2, |x, y| (6 - x, 6 - y)),
                (Symmetry::Mirror4, |x, y| (6 - x, y)),
                (Symmetry::Rotate4, |x, y| (6 - y, x)),
            ] {
                let board = place_black(size, 30, symmetry, &mut RandomState::new(&[seed]));
                for square in 0..size.area() {
                    let (x, y) = size.position(square);
                    let (to_x, to_y): (usize, usize) = image(x, y);
                    let to = board.squares[to_y * size.w + to_x];
                    assert_eq!(board.squares[square], to, "{symmetry:?} {x},{y}");
                }
            }
        }
    }

    #[test]
    fn marks_are_cleared() {
        let mut board = Board {
            size: Size { w: 2, h: 2 },
            squares: vec![Square::DARK; 4],
        };
        board.set_light(0, true);
        board.set_mark(3, Some(Mark::NonLight));
        clear(&mut board);
        assert_eq!(board.squares, [Square::DARK; 4]);
    }
}
