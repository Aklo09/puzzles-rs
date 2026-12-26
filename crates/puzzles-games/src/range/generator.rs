//! Range's generator: black squares at random, and as few clues as give them
//! away.

use puzzles_core::random::RandomState;

use super::solver::solve;
use super::{BLACK, Board, Direction, EMPTY, Square, WHITE};

/// Makes a puzzle of `w` × `h` squares, whose clues look the same upside
/// down.
///
/// Never returns for grids of 1 × 1, 1 × 2, 2 × 1 and 2 × 2 squares, which
/// have no puzzles.
// C: range.c, new_game_desc()
pub fn generate(w: usize, h: usize, rng: &mut RandomState) -> Board {
    let mut order: Vec<_> = (0..w * h).collect();
    loop {
        rng.shuffle(&mut order);
        let mut board = choose_black_squares(w, h, &order);
        add_clues(&mut board);
        rng.shuffle(&mut order);
        if strip_clues(&mut board, &mut order) {
            return board;
        }
    }
}

/// Blackens up to a third of the squares, in the given order, leaving out
/// those that would touch another or cut the white squares in two.
#[doc(alias = "newdesc_choose_black_squares")]
fn choose_black_squares(w: usize, h: usize, order: &[usize]) -> Board {
    let n = w * h;
    let mut board = Board::new(w, h, vec![WHITE; n]);
    let mut blacks = 0;
    for &square in &order[..n / 3] {
        let touches = Direction::ALL
            .into_iter()
            .filter_map(|direction| board.step(square, direction))
            .any(|next| board.squares[next] == BLACK);
        if touches {
            continue;
        }
        board.squares[square] = BLACK;
        // The last square is always white.
        if blacks + 1 + count_white(&board, order[n - 1]) == n {
            blacks += 1;
        } else {
            board.squares[square] = WHITE;
        }
    }
    board
}

/// How many white squares are connected to one of them.
#[doc(alias = "dfs_count_white")]
fn count_white(board: &Board, start: usize) -> usize {
    let mut seen = vec![false; board.squares.len()];
    seen[start] = true;
    let mut to_visit = vec![start];
    let mut count = 0;
    while let Some(square) = to_visit.pop() {
        count += 1;
        for direction in Direction::ALL {
            if let Some(next) = board.step(square, direction)
                && board.squares[next] == WHITE
                && !seen[next]
            {
                seen[next] = true;
                to_visit.push(next);
            }
        }
    }
    count
}

/// Puts a clue on every white square.
#[doc(alias = "newdesc_compute_clues")]
fn add_clues(board: &mut Board) {
    let clues: Vec<_> = (0..board.squares.len())
        .map(|square| match board.squares[square] {
            // At most `w` + `h` - 1, which is at most 127.
            WHITE => Square::Clue(board.visible(square) as u8),
            other => other,
        })
        .collect();
    board.squares = clues;
}

/// Takes the colours away, the clues opposite a black square, and then what
/// pairs of clues the puzzle can do without, in the given order. Returns
/// whether that left a puzzle the solver can solve.
#[doc(alias = "newdesc_strip_clues")]
fn strip_clues(board: &mut Board, order: &mut [usize]) -> bool {
    let n = order.len();
    let opposite = |square: usize| n - 1 - square;

    // Move the clues opposite a black square to the front of the order, and
    // the black squares to its end.
    let (mut left, mut right) = (0, n);
    let mut k = 0;
    loop {
        while k < right && board.squares[order[k]] == BLACK {
            right -= 1;
            order.swap(right, k);
        }
        if k >= right {
            break;
        }
        if board.squares[opposite(order[k])] == BLACK {
            order.swap(k, left);
            left += 1;
        }
        k += 1;
    }
    for &square in order[..left].iter().chain(&order[right..]) {
        board.squares[square] = EMPTY;
    }

    let mut empty = left + (n - right);
    if solve(board).len() < empty {
        return false;
    }

    for &square in &order[left..right] {
        let other = opposite(square);
        // Its opposite's turn may have come, and taken both away. C tries
        // again, which never works: it expects two more squares to be solved
        // than are empty.
        if board.squares[square] == EMPTY {
            continue;
        }
        let clues = (board.squares[square], board.squares[other]);
        board.squares[square] = EMPTY;
        board.squares[other] = EMPTY;
        let more = if square == other { 1 } else { 2 };
        if solve(board).len() == empty + more {
            empty += more;
        } else {
            (board.squares[square], board.squares[other]) = clues;
        }
    }
    true
}
