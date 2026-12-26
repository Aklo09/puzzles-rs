//! Range's solver (C: range.c, `do_solve()`), which gives hints and makes
//! sure that a generated puzzle has one solution.

use super::{BLACK, Board, Colour, Direction, EMPTY, Square};

/// Colours as many empty squares as it can deduce, in the order it finds them.
///
/// The puzzle is solved if that is all of them. If the clues contradict each
/// other or the colours already there, the result breaks some rule: the
/// solver doesn't notice.
///
/// C has a fourth technique for when the others are stuck: to guess a square
/// and see whether that leads to a contradiction. As nothing in C reports
/// contradictions, a guess never teaches it anything, but trying them all
/// takes time exponential in the number of empty squares. It is left out
/// here, which changes no result.
#[doc(alias = "solve_internal")]
pub fn solve(board: &Board) -> Vec<(usize, Colour)> {
    let clues = board
        .squares
        .iter()
        .enumerate()
        .filter_map(|(i, &square)| match square {
            Square::Clue(clue) => Some((i, i32::from(clue))),
            Square::Open(_) => None,
        })
        .collect();
    let mut solver = Solver {
        board: board.clone(),
        clues,
        moves: Vec::new(),
    };
    loop {
        let before = solver.moves.len();
        solver.check_clues();
        solver.check_adjacency();
        solver.check_connectedness();
        if solver.moves.len() == before {
            return solver.moves;
        }
    }
}

struct Solver {
    board: Board,
    /// The squares with a clue, and the clues.
    clues: Vec<(usize, i32)>,
    /// The squares it has coloured.
    moves: Vec<(usize, Colour)>,
}

/// What can be seen from a clue in one direction, up to the first black
/// square.
struct Run {
    /// White squares next to the clue, counting other clues.
    white: i32,
    /// Empty squares after those.
    empty: i32,
    /// White squares after those.
    beyond: i32,
    /// All of them, and any others up to the black square; or fewer, if they
    /// can't all be white. Below zero if the clue already sees too much.
    space: i32,
}

/// A square of the search for cut points.
struct Visit {
    square: usize,
    /// The directions still to look in.
    directions: std::slice::Iter<'static, Direction>,
    /// The least depth reached from here without going back.
    lowpoint: usize,
    /// How many squares were first reached from here.
    children: usize,
}

impl Visit {
    fn new(square: usize, depth: usize) -> Self {
        Self {
            square,
            directions: Direction::ALL.iter(),
            lowpoint: depth,
            children: 0,
        }
    }
}

impl Solver {
    /// Colours a square if it is empty.
    #[doc(alias = "solver_makemove")]
    fn paint(&mut self, square: usize, colour: Colour) {
        if self.board.squares[square] == EMPTY {
            self.board.squares[square] = Square::Open(Some(colour));
            self.moves.push((square, colour));
        }
    }

    fn run(&self, clue: usize, direction: Direction) -> Run {
        let mut squares = self
            .board
            .ray(clue, direction)
            .map(|i| self.board.squares[i])
            .take_while(|&square| square != BLACK)
            .peekable();
        let mut count = |empty: bool| {
            std::iter::from_fn(|| squares.next_if(|&square| (square == EMPTY) == empty)).count()
                as i32
        };
        let (white, empty, beyond) = (count(false), count(true), count(false));
        Run {
            white,
            empty,
            beyond,
            space: white + empty + beyond + squares.count() as i32,
        }
    }

    /// Ends a clue's view where going on would show too much, and extends it
    /// where the other directions can't show enough.
    #[doc(alias = "solver_reasoning_not_too_big")]
    fn check_clues(&mut self) {
        for i in 0..self.clues.len() {
            let (square, clue) = self.clues[i];
            let mut runs = Direction::ALL.map(|direction| self.run(square, direction));
            let white = 1 + runs.iter().map(|run| run.white).sum::<i32>();

            for (run, direction) in runs.iter_mut().zip(Direction::ALL) {
                let too_big = white + run.empty + run.beyond > clue;
                if white == clue || (run.empty == 1 && too_big) {
                    let end = self.board.ray(square, direction).nth(run.white as usize);
                    if let Some(end) = end {
                        self.paint(end, Colour::Black);
                    }
                } else if too_big {
                    // One of the empty squares must be black.
                    run.space = run.white + run.empty - 1;
                }
            }

            let space = 1 + runs.iter().map(|run| run.space).sum::<i32>();
            for (run, direction) in runs.iter().zip(Direction::ALL) {
                let needed = clue - (space - run.space);
                let mut end = square;
                for _ in 0..needed {
                    let Some(next) = self.board.step(end, direction) else {
                        break;
                    };
                    self.paint(next, Colour::White);
                    end = next;
                }
            }
        }
    }

    /// Colours the neighbours of black squares white.
    #[doc(alias = "solver_reasoning_adjacency")]
    fn check_adjacency(&mut self) {
        for square in 0..self.board.squares.len() {
            if self.board.squares[square] == BLACK {
                for direction in Direction::ALL {
                    if let Some(next) = self.board.step(square, direction) {
                        self.paint(next, Colour::White);
                    }
                }
            }
        }
    }

    /// Colours the squares white that connect parts of the grid: the cut
    /// points of the squares that aren't black, found by depth-first search.
    #[doc(alias = "solver_reasoning_connectedness")]
    #[doc(alias = "dfs_biconnect_visit")]
    fn check_connectedness(&mut self) {
        let squares = &self.board.squares;
        // C writes past the end of its arrays if every square is black.
        let Some(root) = squares.iter().position(|&square| square != BLACK) else {
            return;
        };
        // The square each was first reached from, and how far from the root.
        // C recurses, which could need too much stack on a large grid.
        let mut reached: Vec<Option<(usize, usize)>> = vec![None; squares.len()];
        reached[root] = Some((root, 0));
        let mut path = vec![Visit::new(root, 0)];
        while let Some(depth) = path.len().checked_sub(1) {
            let visit = &mut path[depth];
            let square = visit.square;
            if let Some(&direction) = visit.directions.next() {
                let Some(next) = self.board.step(square, direction) else {
                    continue;
                };
                if self.board.squares[next] == BLACK {
                    continue;
                }
                match reached[next] {
                    None => {
                        reached[next] = Some((square, depth + 1));
                        path.push(Visit::new(next, depth + 1));
                    }
                    Some((_, next_depth)) => {
                        if reached[square].is_some_and(|(parent, _)| parent != next) {
                            visit.lowpoint = visit.lowpoint.min(next_depth);
                        }
                    }
                }
                continue;
            }

            let (lowpoint, children) = (visit.lowpoint, visit.children);
            path.pop();
            if let Some(parent) = path.last_mut() {
                parent.lowpoint = parent.lowpoint.min(lowpoint);
                parent.children += 1;
                let (above, parent) = (depth - 1, parent.square);
                if above > 0 && lowpoint >= above {
                    self.paint(parent, Colour::White);
                }
            } else if children >= 2 {
                self.paint(square, Colour::White);
            }
        }
    }
}
