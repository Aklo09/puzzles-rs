//! Slant's solver (C: slant.c, `slant_solve()`), which the generator uses to
//! make sure that a puzzle has one solution.

use std::fmt;

use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::solver_log::SolverLog;

use super::{Difficulty, Slash, touching};

/// What the solver found out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// There is no solution.
    Impossible,
    /// It couldn't fill every square: there may be no solution, one that is
    /// too hard for it, or several.
    Unsure,
    /// It filled every square.
    Solved,
}

/// The clues contradict each other.
struct Contradiction;

// Shapes that two neighbouring squares may form, as bits: the first two for a
// square and the one to its right, the others for it and the one below.
const V_DOWN: u8 = 1; // \/
const V_UP: u8 = 2; // /\
const V_RIGHT: u8 = 4; // \ above /
const V_LEFT: u8 = 8; // / above \
const ACROSS: u8 = V_DOWN | V_UP;
const DOWN: u8 = V_RIGHT | V_LEFT;

/// Solves a grid of `w` × `h` squares as far as it can with the techniques of
/// a difficulty, writing its reasoning to `log`.
///
/// `clues` are those of the (`w` + 1) × (`h` + 1) points. Returns the outcome
/// and the squares.
///
/// C's standalone solver, whose reasoning this logs, gives up when a clue
/// asks for a line that closes a loop. The game's solver goes on, and so does
/// this one.
#[doc(alias = "slant_solve")]
pub fn solve(
    w: usize,
    h: usize,
    clues: &[Option<u8>],
    difficulty: Difficulty,
    log: &mut SolverLog,
) -> (Outcome, Vec<Option<Slash>>) {
    let mut solver = Solver::new(w, h, clues, log);
    let outcome = match solver.run(difficulty) {
        Err(Contradiction) => Outcome::Impossible,
        Ok(()) if solver.grid.contains(&None) => Outcome::Unsure,
        Ok(()) => Outcome::Solved,
    };
    (outcome, solver.grid)
}

/// The solver's knowledge (C's `struct solver_scratch`).
struct Solver<'a> {
    w: usize,
    h: usize,
    clues: &'a [Option<u8>],
    grid: Vec<Option<Slash>>,
    /// The points that lines connect.
    connected: Dsf,
    /// For the first point of each connected set, how many more lines can
    /// leave the set at the same time.
    exits: Vec<i32>,
    /// For the first point of each connected set, whether the set reaches the
    /// border.
    border: Vec<bool>,
    /// The squares known to have the same slash.
    equivalent: Dsf,
    /// For the first square of each equivalent set, its slash if known.
    slash_of: Vec<Option<Slash>>,
    /// Per square, the shapes it may form with the next ones.
    shapes: Vec<u8>,
    log: &'a mut SolverLog,
}

impl<'a> Solver<'a> {
    fn new(w: usize, h: usize, clues: &'a [Option<u8>], log: &'a mut SolverLog) -> Self {
        let on_border = |p: usize| {
            let (x, y) = (p % (w + 1), p / (w + 1));
            x == 0 || x == w || y == 0 || y == h
        };
        Self {
            w,
            h,
            clues,
            grid: vec![None; w * h],
            connected: Dsf::new(clues.len()),
            exits: clues.iter().map(|c| c.map_or(4, i32::from)).collect(),
            border: (0..clues.len()).map(on_border).collect(),
            equivalent: Dsf::new(w * h),
            slash_of: vec![None; w * h],
            shapes: vec![ACROSS | DOWN; w * h],
            log,
        }
    }

    /// Deduces what it can until nothing helps, starting again from the
    /// simplest technique after each success.
    fn run(&mut self, difficulty: Difficulty) -> Result<(), Contradiction> {
        let hard = difficulty > Difficulty::Easy;
        while self.check_clues(hard)? || self.check_squares(hard)? || (hard && self.check_shapes())
        {
        }
        Ok(())
    }

    /// Draws a line, and counts it in the connected sets.
    #[doc(alias = "fill_square")]
    fn fill(&mut self, square: usize, slash: Slash) {
        if self.grid[square] == Some(slash) {
            return;
        }
        let (x, y) = (square % self.w, square / self.w);
        self.log.line(format_args!("  placing {slash} in {x},{y}"));
        if let Some(there) = self.grid[square] {
            self.log
                .line(format_args!("  but there's already a {there} in it!"));
        }
        let (a, b) = slash.ends(self.w, x, y);
        let (a, b) = (self.connected.find(a), self.connected.find(b));
        if a == b {
            self.log.line(format_args!("  but it would make a loop!"));
        }

        self.grid[square] = Some(slash);
        let class = self.equivalent.find(square);
        self.slash_of[class] = Some(slash);

        // The line takes one exit of each set.
        let exits = self.exits[a] + self.exits[b] - 2;
        let border = self.border[a] || self.border[b];
        self.connected.union(a, b);
        let set = self.connected.find(a);
        self.exits[set] = exits;
        self.border[set] = border;

        // It blocks one of each of the other two points. The exits of a clue
        // only count the lines it still needs.
        let (a, b) = slash.other().ends(self.w, x, y);
        for point in [a, b] {
            if self.clues[point].is_none() {
                let set = self.connected.find(point);
                self.exits[set] -= 1;
            }
        }
    }

    /// Fills the squares around clues that need all or none of those left. If
    /// `hard`, also finds neighbouring squares that must be the same, as one
    /// of the two has to touch a clue. Returns whether it filled any.
    fn check_clues(&mut self, hard: bool) -> Result<bool, Contradiction> {
        let mut progress = false;
        for point in 0..self.clues.len() {
            if let Some(clue) = self.clues[point] {
                progress |= self.check_clue(point, clue, hard)?;
            }
        }
        Ok(progress)
    }

    fn check_clue(&mut self, point: usize, clue: u8, hard: bool) -> Result<bool, Contradiction> {
        let w = self.w;
        let (x, y) = (point % (w + 1), point / (w + 1));
        // The squares around the point, in order, and the slash in each that
        // touches it.
        let around: Vec<_> = touching(w, self.h, x, y).collect();

        // How many squares are empty and how many lines are missing. Two
        // empty neighbours with the same slash make one line together; only
        // the first such pair counts, as two could overlap.
        let mut empty = 0;
        let mut missing = i32::from(clue);
        let mut pair = None;
        let mut last = around[around.len() - 1].0;
        let mut last_class = self.grid[last]
            .is_none()
            .then(|| self.equivalent.find(last));
        for &(square, touching) in &around {
            if let Some(slash) = self.grid[square] {
                last_class = None;
                missing -= i32::from(slash == touching);
            } else {
                empty += 1;
                if hard && pair.is_none() {
                    let class = Some(self.equivalent.find(square));
                    if class == last_class && last != square {
                        pair = Some((last, square));
                        missing -= 1;
                        empty -= 2;
                    } else {
                        last_class = class;
                    }
                }
            }
            last = square;
        }

        if missing < 0 || missing > empty {
            self.log.line(format_args!(
                "need {missing} / {empty} lines around clue point at {x},{y}!"
            ));
            return Err(Contradiction);
        }

        let in_pair = |square| pair.is_some_and(|(a, b)| square == a || square == b);
        let at = |square: usize| At(square % w, square / w);
        if empty > 0 && (missing == 0 || missing == empty) {
            if let Some((a, b)) = pair {
                self.log
                    .raw(format_args!("partially (since {} == {}) ", at(a), at(b)));
            }
            let verb = if missing > 0 { "filling" } else { "emptying" };
            self.log
                .line(format_args!("{verb} around clue point at {x},{y}"));
            for &(square, touching) in &around {
                if self.grid[square].is_none() && !in_pair(square) {
                    let slash = if missing > 0 {
                        touching
                    } else {
                        touching.other()
                    };
                    self.fill(square, slash);
                }
            }
            return Ok(true);
        }

        if hard && empty == 2 && missing == 1 {
            // One of two squares touches the clue. If they are neighbours,
            // they have the same slash.
            let left: Vec<_> = (0..around.len())
                .filter(|&i| self.grid[around[i].0].is_none() && !in_pair(around[i].0))
                .collect();
            if let [i, j] = left[..]
                && (j == i + 1 || (i, j) == (0, 3))
            {
                let (a, b) = (around[i].0, around[j].0);
                if let Some((a, b)) = pair {
                    self.log.raw(format_args!("since {} == {}, ", at(a), at(b)));
                }
                self.log.line(format_args!(
                    "clue point at {x},{y} implies {} == {}",
                    at(a),
                    at(b)
                ));
                let (a, b) = (self.equivalent.find(a), self.equivalent.find(b));
                let slashes = (self.slash_of[a], self.slash_of[b]);
                if let (Some(a), Some(b)) = slashes
                    && a != b
                {
                    self.log.line(format_args!(
                        "merged two equivalence classes with different slash values!"
                    ));
                    return Err(Contradiction);
                }
                self.equivalent.union(a, b);
                let class = self.equivalent.find(a);
                self.slash_of[class] = slashes.0.or(slashes.1);
            }
        }
        Ok(false)
    }

    /// Fills the squares where one slash would close a loop. If `hard`, also
    /// where it would cut a part off from the border, and those known to be
    /// the same as a filled one. Returns whether it filled any.
    fn check_squares(&mut self, hard: bool) -> Result<bool, Contradiction> {
        let mut progress = false;
        for square in 0..self.grid.len() {
            if self.grid[square].is_some() {
                continue;
            }
            let (x, y) = (square % self.w, square / self.w);
            let known = if hard {
                self.slash_of[self.equivalent.find(square)]
            } else {
                None
            };
            let mut reason = "";
            let mut must_be = |slash: Slash| {
                let mut must = false;
                let (a, b) = slash.other().ends(self.w, x, y);
                let (a, b) = (self.connected.find(a), self.connected.find(b));
                if a == b {
                    must = true;
                    reason = "simple loop avoidance";
                }
                let dead_end = |set: usize| !self.border[set] && self.exits[set] <= 1;
                if hard && dead_end(a) && dead_end(b) {
                    must = true;
                    reason = "dead end avoidance";
                }
                if known == Some(slash) {
                    must = true;
                    reason = "equivalence to an already filled square";
                }
                must
            };
            let slash = match (must_be(Slash::Forward), must_be(Slash::Back)) {
                (true, true) => {
                    self.log
                        .line(format_args!("{x},{y} has no consistent slash!"));
                    return Err(Contradiction);
                }
                (true, false) => Slash::Forward,
                (false, true) => Slash::Back,
                (false, false) => continue,
            };
            self.log.line(format_args!("employing {reason}"));
            self.fill(square, slash);
            progress = true;
        }
        Ok(progress)
    }

    /// Rules out shapes of two neighbouring squares. Two that can't form any
    /// have the same slash. Returns whether it found out anything.
    fn check_shapes(&mut self) -> bool {
        let w = self.w;
        let mut progress = false;
        for square in 0..self.grid.len() {
            let (x, y) = (square % w, square / w);

            if let Some(slash) = self.grid[square] {
                let back = slash == Slash::Back;
                let either = |if_back, if_forward| if back { if_back } else { if_forward };
                let why = format_args!("contradicts known edge at ({x},{y})");
                if x > 0 {
                    progress |= self.rule_out(square - 1, either(V_DOWN, V_UP), why);
                }
                if x + 1 < w {
                    progress |= self.rule_out(square, either(V_UP, V_DOWN), why);
                }
                if y > 0 {
                    progress |= self.rule_out(square - w, either(V_RIGHT, V_LEFT), why);
                }
                if y + 1 < self.h {
                    progress |= self.rule_out(square, either(V_LEFT, V_RIGHT), why);
                }
            }

            if x + 1 < w && self.shapes[square] & ACROSS == 0 {
                progress |= self.same_slash(square, square + 1);
            }
            if y + 1 < self.h && self.shapes[square] & DOWN == 0 {
                progress |= self.same_slash(square, square + w);
            }

            // The clue at the top left corner, if inside the grid.
            if x == 0 || y == 0 {
                continue;
            }
            let (above, left) = (square - w, square - 1);
            let above_left = above - 1;
            match self.clues[y * (w + 1) + x] {
                Some(1) => {
                    // No shape points at it.
                    let why = format_args!("points at 1 clue at ({x},{y})");
                    progress |= self.rule_out(above_left, V_DOWN | V_RIGHT, why);
                    progress |= self.rule_out(left, V_UP, why);
                    progress |= self.rule_out(above, V_LEFT, why);
                }
                Some(3) => {
                    // No shape points away from it.
                    let why = format_args!("points away from 3 clue at ({x},{y})");
                    progress |= self.rule_out(above_left, V_UP | V_LEFT, why);
                    progress |= self.rule_out(left, V_DOWN, why);
                    progress |= self.rule_out(above, V_RIGHT, why);
                }
                Some(2) => {
                    // A shape ruled out on one side of it is ruled out on
                    // the other.
                    let why = format_args!("propagated by 2 clue at ({x},{y})");
                    for (to, from, shapes) in [
                        (above_left, left, ACROSS),
                        (above_left, above, DOWN),
                        (left, above_left, ACROSS),
                        (above, above_left, DOWN),
                    ] {
                        progress |= self.rule_out(to, !self.shapes[from] & shapes, why);
                    }
                }
                _ => {}
            }
        }
        progress
    }

    /// Rules out some shapes of a square and the next. Returns whether any
    /// was still possible.
    #[doc(alias = "vbitmap_clear")]
    fn rule_out(&mut self, square: usize, shapes: u8, why: fmt::Arguments<'_>) -> bool {
        let new = self.shapes[square] & shapes;
        let (x, y) = (square % self.w, square / self.w);
        for (shape, symbol) in [(V_DOWN, 'v'), (V_UP, '^'), (V_RIGHT, '>'), (V_LEFT, '<')] {
            if new & shape != 0 {
                let next = if shape & ACROSS != 0 {
                    At(x + 1, y)
                } else {
                    At(x, y + 1)
                };
                self.log.line(format_args!(
                    "ruling out {symbol} shape at ({x},{y})-({next}) ({why})"
                ));
            }
        }
        self.shapes[square] &= !shapes;
        new != 0
    }

    /// Notes that two neighbouring squares have the same slash. Returns
    /// whether that is new.
    fn same_slash(&mut self, a: usize, b: usize) -> bool {
        if self.equivalent.same_set(a, b) {
            return false;
        }
        // As in C, a slash known for only one of the sets may get lost here.
        // It is found again through the shapes it rules out.
        self.equivalent.union(a, b);
        let at = |square: usize| At(square % self.w, square / self.w);
        self.log.line(format_args!(
            "({}) and ({}) must be equivalent because both v-shapes are ruled out",
            at(a),
            at(b)
        ));
        true
    }
}

/// A square as the log shows it.
struct At(usize, usize);

impl fmt::Display for At {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{},{}", self.0, self.1)
    }
}
