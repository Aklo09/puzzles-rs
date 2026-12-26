//! Signpost's generator (C: signpost.c, `new_game_desc()`): a random path
//! through every square, and just enough of its numbers to find it again.

use puzzles_core::random::RandomState;

use super::solver::{self, Outcome};
use super::{Direction, Grid, Square, State};

/// A path through every square: the number and the arrow of each.
struct Path {
    numbers: Vec<i64>,
    directions: Vec<Direction>,
}

/// Generates a puzzle. A grid of one square has only its number, 1.
#[doc(alias = "new_game_desc")]
pub fn generate(grid: Grid, corners: bool, rng: &mut RandomState) -> Vec<Square> {
    let squares = grid.squares();
    if squares == 1 {
        return vec![(1, Direction::NORTH)];
    }
    loop {
        let (head, tail) = if corners {
            (0, squares - 1)
        } else {
            loop {
                let head = rng.upto(squares as u32) as usize;
                let tail = rng.upto(squares as u32) as usize;
                if head != tail {
                    break (head, tail);
                }
            }
        };
        let Some(path) = random_path(grid, head, tail, rng) else {
            continue;
        };
        if let Some(given) = choose_given(grid, &path, rng) {
            return path.shown(&given).collect();
        }
    }
}

/// Builds a path from both ends at once, or returns `None` if one gets stuck
/// or the two don't meet.
#[doc(alias = "new_game_fill")]
fn random_path(
    grid: Grid,
    mut head: usize,
    mut tail: usize,
    rng: &mut RandomState,
) -> Option<Path> {
    let squares = grid.squares();
    let mut path = Path {
        numbers: vec![0; squares],
        directions: vec![Direction::NORTH; squares],
    };
    path.numbers[head] = 1;
    path.numbers[tail] = squares as i64;
    let mut filled = 2;

    // Each end goes on for as long as it has no choice.
    let mut free = Vec::new();
    while filled < squares {
        path.free_squares(grid, head, &mut free);
        loop {
            let (next, direction) = pick(&free, rng)?;
            path.directions[head] = direction;
            path.numbers[next] = path.numbers[head] + 1;
            filled += 1;
            head = next;
            path.free_squares(grid, head, &mut free);
            if free.len() != 1 {
                break;
            }
        }
        if filled == squares {
            break;
        }
        path.free_squares(grid, tail, &mut free);
        loop {
            let (previous, direction) = pick(&free, rng)?;
            path.directions[previous] = direction.opposite();
            path.numbers[previous] = path.numbers[tail] - 1;
            filled += 1;
            tail = previous;
            path.free_squares(grid, tail, &mut free);
            if free.len() != 1 {
                break;
            }
        }
    }
    path.directions[head] = grid.direction(head, tail)?;
    Some(path)
}

fn pick(free: &[(usize, Direction)], rng: &mut RandomState) -> Option<(usize, Direction)> {
    if free.is_empty() {
        return None;
    }
    Some(free[rng.upto(free.len() as u32) as usize])
}

impl Path {
    /// Lists the squares without a number that are in line with `square`, and
    /// the directions they are in.
    #[doc(alias = "cell_adj")]
    fn free_squares(&self, grid: Grid, square: usize, free: &mut Vec<(usize, Direction)>) {
        free.clear();
        for direction in Direction::ALL {
            free.extend(
                grid.ray(square, direction)
                    .filter(|&s| self.numbers[s] == 0)
                    .map(|s| (s, direction)),
            );
        }
    }

    /// The puzzle that shows the `given` numbers.
    fn shown(&self, given: &[bool]) -> impl Iterator<Item = Square> {
        let numbers = self.numbers.iter().zip(given);
        numbers
            .map(|(&number, &given)| if given { number } else { 0 })
            .zip(self.directions.iter().copied())
    }

    /// Solves the puzzle that shows the `given` numbers.
    fn solve(&self, grid: Grid, given: &[bool]) -> (Outcome, State) {
        let mut state = State::new(grid, self.shown(given));
        (solver::solve(&mut state), state)
    }
}

/// Chooses which numbers to show, or returns `None` if the puzzle can't be
/// solved with those it tried.
#[doc(alias = "new_game_strip")]
fn choose_given(grid: Grid, path: &Path, rng: &mut RandomState) -> Option<Vec<bool>> {
    let last = grid.squares() as i64;
    let is_end = |square: usize| [1, last].contains(&path.numbers[square]);
    let mut given: Vec<_> = (0..grid.squares()).map(is_end).collect();

    let (mut outcome, mut state) = path.solve(grid, &given);
    if outcome == Outcome::Solved {
        return Some(given);
    }
    let mut order: Vec<_> = (0..grid.squares()).collect();
    rng.shuffle(&mut order);

    // Show numbers the solver didn't find until it finds the rest.
    for &square in &order {
        if state.is_real(state.numbers[square]) {
            continue;
        }
        given[square] = true;
        (outcome, state) = path.solve(grid, &given);
        if outcome == Outcome::Solved {
            break;
        }
    }
    if outcome != Outcome::Solved {
        return None;
    }

    // Then hide those it can do without.
    for &square in &order {
        if given[square] && !is_end(square) {
            given[square] = false;
            given[square] = path.solve(grid, &given).0 != Outcome::Solved;
        }
    }
    Some(given)
}
