//! Pattern's solver. It looks at one column or row at a time and keeps what all
//! ways to place its runs have in common, until nothing more follows. It never
//! guesses.

use std::fmt::Write as _;

use puzzles_core::solver_log::SolverLog;

use super::{Clues, Colour};

/// What a square can be, as a set of these two bits. In a row that is being
/// solved, none of them means that nothing is known, and in the ways to fill it,
/// both that they differ.
#[doc(alias = "BLOCK")]
const BLACK: u8 = 1;
#[doc(alias = "DOT")]
const WHITE: u8 = 2;

/// Solves a puzzle as far as possible. Squares that it can't tell are `None`.
///
/// It knows the given squares that are black, but like C it ignores the white
/// ones.
#[doc(alias = "solve_puzzle")]
pub(super) fn solve(clues: &Clues, log: &mut SolverLog) -> Vec<Option<Colour>> {
    let (w, h) = (clues.w, clues.h);
    let mut squares: Vec<u8> = clues
        .given
        .iter()
        .map(|&given| u8::from(given == Some(Colour::Black)))
        .collect();
    let mut row = RowSolver::new(w.max(h));
    // For the log, the width of the longest list of numbers.
    let clue_width = if log.enabled() {
        let widths = clues.lines.iter().map(|runs| join(runs).len());
        widths.max().unwrap_or(0).max(1)
    } else {
        0
    };

    // How much each line may give: at first the squares that its runs cover in
    // any case and those already known, and then the squares that are new since
    // it was last looked at.
    let promise = |line: usize| {
        let len = clues.line_len(line);
        let runs = &clues.lines[line];
        let covered = if runs.is_empty() {
            len
        } else {
            let free = free_space(runs, len);
            runs.iter().map(|run| run.saturating_sub(free)).sum()
        };
        covered + clues.line(line).filter(|&s| squares[s] != 0).count()
    };
    let mut column_changes: Vec<usize> = (0..w).map(promise).collect();
    let mut row_changes: Vec<usize> = (w..w + h).map(promise).collect();
    let max = |changes: &[usize]| changes.iter().copied().max().unwrap_or(0);
    let mut most_in_row = max(&row_changes);
    let mut most_in_column = max(&column_changes);

    // The lines with the most changes come first.
    while most_in_row > 0 || most_in_column > 0 {
        while most_in_row > 0 && most_in_row >= most_in_column {
            for (y, changed) in row_changes.iter_mut().enumerate() {
                if *changed >= most_in_row {
                    let changes = &mut column_changes;
                    row.solve(clues, w + y, &mut squares, changes, clue_width, log);
                    *changed = 0;
                }
            }
            most_in_column = max(&column_changes);
            most_in_row -= 1;
        }
        while most_in_column > 0 && most_in_column >= most_in_row {
            for (x, changed) in column_changes.iter_mut().enumerate() {
                if *changed >= most_in_column {
                    let changes = &mut row_changes;
                    row.solve(clues, x, &mut squares, changes, clue_width, log);
                    *changed = 0;
                }
            }
            most_in_row = max(&row_changes);
            most_in_column -= 1;
        }
    }

    let colours = squares.into_iter().map(|square| match square {
        BLACK => Some(Colour::Black),
        WHITE => Some(Colour::White),
        _ => None,
    });
    colours.collect()
}

/// How many white squares a line has besides one between each two runs, for runs
/// that fit into it.
fn free_space(runs: &[usize], len: usize) -> usize {
    (len + 1).saturating_sub(runs.iter().map(|run| run + 1).sum())
}

/// Numbers with a space before each.
fn join(runs: &[usize]) -> String {
    let mut out = String::new();
    for run in runs {
        let _ = write!(out, " {run}");
    }
    out
}

/// Works on one line at a time. Keeps its memory between lines.
struct RowSolver {
    known: Vec<u8>,
    /// The way to fill the line that is being tried.
    row: Vec<u8>,
    /// What each square is in some way that fits.
    deduced: Vec<u8>,
    /// Per run, where it and those after it have been tried.
    done: Vec<Places>,
    /// Per run, where it and those after it fit.
    ok: Vec<Places>,
}

/// The first and last place where a run can start, or nowhere if the first is
/// after the last.
///
/// They are bytes, as in C, so in lines of more than 256 squares they wrap
/// round. The solver finds the same as C's there.
#[doc(alias("minpos_done", "maxpos_done", "minpos_ok", "maxpos_ok"))]
#[derive(Clone, Copy, Debug)]
struct Places {
    first: u8,
    last: u8,
}

impl Places {
    const fn nowhere(len: usize) -> Self {
        Self {
            first: (len - 1) as u8,
            last: 0,
        }
    }

    fn contains(self, place: usize) -> bool {
        (usize::from(self.first)..=usize::from(self.last)).contains(&place)
    }

    fn add_first(&mut self, place: usize) {
        if place < usize::from(self.first) {
            self.first = place as u8;
        }
    }

    fn add_last(&mut self, place: usize) {
        if place > usize::from(self.last) {
            self.last = place as u8;
        }
    }
}

impl RowSolver {
    fn new(max_len: usize) -> Self {
        let max_runs = max_len.div_ceil(2);
        Self {
            known: Vec::with_capacity(max_len),
            row: Vec::with_capacity(max_len),
            deduced: Vec::with_capacity(max_len),
            done: Vec::with_capacity(max_runs),
            ok: Vec::with_capacity(max_runs),
        }
    }

    /// Finds what it can in one line, and counts the new squares in `changes`,
    /// which has a number for each line that crosses it.
    #[doc(alias = "do_row")]
    fn solve(
        &mut self,
        clues: &Clues,
        line: usize,
        squares: &mut [u8],
        changes: &mut [usize],
        clue_width: usize,
        log: &mut SolverLog,
    ) {
        let runs = &clues.lines[line];
        let len = clues.line_len(line);
        self.known.clear();
        self.known.extend(clues.line(line).map(|s| squares[s]));
        self.deduced.clear();

        if runs.is_empty() {
            self.deduced.resize(len, WHITE);
        } else if runs[..] == [len] {
            self.deduced.resize(len, BLACK);
        } else {
            self.deduced.resize(len, 0);
            self.row.clear();
            self.row.resize(len, 0);
            for places in [&mut self.done, &mut self.ok] {
                places.clear();
                places.resize(runs.len(), Places::nowhere(len));
            }
            // White squares at the end need no trying.
            let is_white = |square: &&u8| **square == WHITE;
            let white = self.known.iter().rev().take_while(is_white).count();
            let free = free_space(runs, len).checked_sub(white);
            self.place(runs, 0, free, 0);
        }

        let mut progress = false;
        for (i, square) in clues.line(line).enumerate() {
            let deduced = self.deduced[i];
            if self.known[i] == 0 && matches!(deduced, BLACK | WHITE) {
                squares[square] = deduced;
                changes[i] += 1;
                progress = true;
            }
        }
        if progress && log.enabled() {
            let (name, number) = if line < clues.w {
                ("col", line + 1)
            } else {
                ("row", line - clues.w + 1)
            };
            let text = |squares: &mut dyn Iterator<Item = u8>| -> String {
                let text = squares.map(|square| match square {
                    BLACK => '#',
                    WHITE => '.',
                    _ => '?',
                });
                text.collect()
            };
            let before = text(&mut self.known.iter().copied());
            let after = text(&mut clues.line(line).map(|s| squares[s]));
            log.raw(format_args!(
                "{name} {number:2}: [{:>clue_width$} ] {before} -> {after}\n",
                join(runs),
            ));
        }
    }

    /// Tries all places for the runs from number `run` on, in the squares from
    /// `start` on, with `free` white squares more than needed between them.
    /// Adds each way that fits to `deduced`, and returns whether there is any.
    ///
    /// `free` is `None` if there is less than no room.
    #[doc(alias = "do_recurse")]
    fn place(&mut self, runs: &[usize], run: usize, free: Option<usize>, start: usize) -> bool {
        let len = self.known.len();
        let Some(&length) = runs.get(run) else {
            if self.known[start..].contains(&BLACK) {
                return false;
            }
            self.row[start..].fill(WHITE);
            for (deduced, &square) in self.deduced.iter_mut().zip(&self.row) {
                *deduced |= square;
            }
            return true;
        };
        if self.done[run].contains(start) {
            // The rest gives nothing new, but the squares before it may.
            let fits = self.ok[run].contains(start);
            if fits {
                for (deduced, &square) in self.deduced.iter_mut().zip(&self.row[..start]) {
                    *deduced |= square;
                }
            }
            return fits;
        }
        self.done[run].add_first(start);
        self.done[run].add_last(start);

        let Some(free) = free else {
            return self.ok[run].contains(start);
        };
        for skipped in 0..=free {
            let first = start + skipped;
            let end = first + length;
            if self.known[start..first].contains(&BLACK) {
                // No later place is better.
                break;
            }
            self.row[start..first].fill(WHITE);
            if self.known[first..end].contains(&WHITE) {
                continue;
            }
            self.row[first..end].fill(BLACK);
            if end < len {
                if self.known[end] == BLACK {
                    continue;
                }
                self.row[end] = WHITE;
            }
            if self.place(runs, run + 1, Some(free - skipped), (end + 1).min(len)) {
                self.ok[run].add_first(start);
                self.ok[run].add_last(first);
                self.done[run].add_last(first);
            }
        }
        self.ok[run].contains(start)
    }
}
