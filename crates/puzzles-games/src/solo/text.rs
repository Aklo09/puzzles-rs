//! Writes the grid as text.

use puzzles_core::latin::Digit;

use super::board::Board;

/// The sign for a number: a digit, or a letter from 10.
pub(super) fn sign(number: Digit) -> char {
    char::from(match number {
        0..=9 => b'0' + number,
        _ => (b'a' - 10).wrapping_add(number),
    })
}

/// Writes the numbers row by row, with lines between blocks.
///
/// Empty squares are dots, or `_` on the diagonals of an X puzzle. Digits next to each
/// other have room for a line between them only where one can be, which is everywhere in a
/// jigsaw.
#[doc(alias = "grid_text_format")]
pub(super) fn format(board: &Board, grid: &[Digit]) -> String {
    let size = board.size;
    let (width, height) = if board.is_jigsaw() {
        (1, 1)
    } else {
        (board.rows, board.columns)
    };
    let block = |x: usize, y: usize| board.blocks.of(y * size + x);
    let mut text = String::new();
    for y in 0..size {
        for x in 0..size {
            let square = y * size + x;
            text.push(match grid[square] {
                0 if board.is_on_x(square) => '_',
                0 => '.',
                number => sign(number),
            });
            if x + 1 == size {
                break;
            }
            text.push(' ');
            if (x + 1) % width == 0 {
                let is_joined = block(x, y) == block(x + 1, y);
                text.push(if is_joined { ' ' } else { '|' });
                text.push(' ');
            }
        }
        text.push('\n');
        if y + 1 == size || (y + 1) % height != 0 {
            continue;
        }

        for x in 0..size {
            // Below the digit and the spaces around it.
            let is_after_line = x > 0 && x % width == 0;
            let count = 1 + usize::from(x + 1 < size) + usize::from(is_after_line);
            let is_joined = block(x, y) == block(x, y + 1);
            let line = if is_joined { ' ' } else { '-' };
            text.extend(std::iter::repeat_n(line, count));
            if x + 1 == size || (x + 1) % width != 0 {
                continue;
            }
            let left = (block(x, y), block(x, y + 1));
            let right = (block(x + 1, y), block(x + 1, y + 1));
            text.push(match (left.0 == left.1, right.0 == right.1) {
                (true, true) if left == right => ' ',
                (true, true) => '|',
                _ if left == right => '-',
                _ => '+',
            });
        }
        text.push('\n');
    }
    text
}
