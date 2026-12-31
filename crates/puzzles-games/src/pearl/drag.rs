//! Drawing lines by dragging through squares.

use super::State;
use super::board::{Dir, Dirs, Puzzle};

/// A drag that has begun, by mouse or by keyboard.
#[derive(Clone, Debug)]
pub(super) struct Drag {
    /// The pixel where the button was pressed.
    #[doc(alias("clickx", "clicky"))]
    pub(super) clicked: (i32, i32),
    /// The squares so far, from the first, each next to the one before.
    #[doc(alias = "dragcoords")]
    path: Vec<usize>,
    /// It has left its first square, so it isn't a click any more, not even if it is back.
    pub(super) has_moved: bool,
}

/// A line to draw or take away.
#[derive(Clone, Copy, Debug)]
pub(super) struct Flip {
    pub(super) from: usize,
    pub(super) dir: Dir,
    pub(super) to: usize,
}

impl Drag {
    pub(super) fn new(square: usize, clicked: (i32, i32)) -> Self {
        Self {
            clicked,
            path: vec![square],
            has_moved: false,
        }
    }

    /// Drags on to a square.
    #[doc(alias = "update_ui_drag")]
    pub(super) fn go_to(&mut self, state: &State, square: usize) {
        let (first, last) = (self.path[0], self.path[self.path.len() - 1]);
        if square == last {
            return;
        }
        self.has_moved = true;

        // Going back takes away what came after, except at the start: a drag can close a
        // loop there, unless that gives the square more than two lines.
        if let Some(before) = self.path[1..].iter().position(|&other| other == square) {
            self.path.truncate(before + 2);
            return;
        }
        if square == first {
            self.path.push(square);
            let mut lines = state.lines[square];
            for flip in self.flips(&state.puzzle, &state.lines) {
                if flip.from == square {
                    lines.toggle(flip.dir);
                }
                if flip.to == square {
                    lines.toggle(flip.dir.opposite());
                }
            }
            self.path.pop();
            if lines.len() > 2 {
                self.path.truncate(1);
                return;
            }
        }

        // Fast drags can skip squares, but not go around a corner.
        let puzzle = &state.puzzle;
        let (from, to) = (puzzle.position(last), puzzle.position(square));
        if from.0 != to.0 && from.1 != to.1 {
            return;
        }
        let dir = direction(from, to);
        let mut at = last;
        while at != square && !state.marks[at].contains(dir) {
            let Some(next) = puzzle.beside(at, dir) else {
                break;
            };
            at = next;
            self.path.push(at);
        }
    }

    /// What the drag changes if it ends now.
    ///
    /// It takes away the lines that it goes along, but only up to where it first goes along
    /// none. From there on, it only draws.
    #[doc(alias = "interpret_ui_drag")]
    pub(super) fn flips(&self, puzzle: &Puzzle, lines: &[Dirs]) -> Vec<Flip> {
        let mut is_clearing = true;
        let steps = self.path.windows(2).filter_map(|step| {
            let (from, to) = (step[0], step[1]);
            let dir = direction(puzzle.position(from), puzzle.position(to));
            let has_line = lines[from].contains(dir);
            is_clearing &= has_line;
            (is_clearing || !has_line).then_some(Flip { from, dir, to })
        });
        steps.collect()
    }
}

/// The way to another square. Up and down come first if it isn't straight.
const fn direction(from: (i32, i32), to: (i32, i32)) -> Dir {
    if to.1 > from.1 {
        Dir::Down
    } else if to.1 < from.1 {
        Dir::Up
    } else if to.0 > from.0 {
        Dir::Right
    } else {
        Dir::Left
    }
}
