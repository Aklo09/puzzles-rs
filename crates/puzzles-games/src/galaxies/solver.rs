//! Galaxies' solver. It works out which dot each square belongs to, and guesses if
//! it may and nothing else helps.

use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::solver_log::SolverLog;

use super::Difficulty;
use super::board::{DIRECTIONS, Kind, Point, Puzzle, Size, is_solved};

/// How many guesses can depend on each other.
#[doc(alias = "MAXRECURSE")]
const MAX_DEPTH: usize = 5;

/// What the solver found.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// There is one solution, and finding it takes this difficulty.
    Solved(Difficulty),
    /// There is no solution.
    #[doc(alias = "DIFF_IMPOSSIBLE")]
    Impossible,
    /// There are several solutions. The solver found the first.
    #[doc(alias = "DIFF_AMBIGUOUS")]
    Ambiguous,
    /// There may be one or several solutions, but not with the rules of this
    /// difficulty, or not without too many guesses.
    #[doc(alias = "DIFF_UNFINISHED")]
    Unfinished,
}

/// The puzzle has no solution.
#[derive(Debug)]
pub(super) struct Contradiction;

/// Whether a rule found something.
type Found = Result<bool, Contradiction>;

/// Which dots an empty square can be connected to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reach {
    None,
    #[doc(alias = "F_REACHABLE")]
    One(Point),
    #[doc(alias = "F_MULTIPLE")]
    Several,
}

/// What is known about a puzzle, and the rules that find out more.
pub(super) struct Solver<'a> {
    puzzle: &'a Puzzle,
    /// Whether there is a line, by point.
    #[doc(alias = "F_EDGE_SET")]
    pub lines: Vec<bool>,
    /// The dot that each square belongs to, by point.
    #[doc(alias("F_TILE_ASSOC", "dotx", "doty"))]
    pub homes: Vec<Option<Point>>,
    /// How many guesses this depends on.
    depth: usize,
    log: &'a mut SolverLog,
}

impl<'a> Solver<'a> {
    pub(super) const fn new(
        puzzle: &'a Puzzle,
        lines: Vec<bool>,
        homes: Vec<Option<Point>>,
        log: &'a mut SolverLog,
    ) -> Self {
        Self {
            puzzle,
            lines,
            homes,
            depth: 0,
            log,
        }
    }

    const fn size(&self) -> Size {
        self.puzzle.size
    }

    fn home(&self, square: Point) -> Option<Point> {
        self.homes[self.size().index(square)]
    }

    fn has_line(&self, edge: Point) -> bool {
        self.lines[self.size().index(edge)]
    }

    /// Solves the puzzle from what is known so far, up to a difficulty. Afterwards
    /// `lines` and `homes` hold the solution if there is one.
    #[doc(alias = "solver_state")]
    pub(super) fn solve(&mut self, difficulty: Difficulty) -> Outcome {
        if let Err(Contradiction) = self.apply_rules() {
            Outcome::Impossible
        } else if is_solved(self.puzzle, &self.lines) {
            Outcome::Solved(Difficulty::Normal)
        } else if difficulty >= Difficulty::Unreasonable {
            self.guess(difficulty)
        } else {
            Outcome::Unfinished
        }
    }

    /// Applies the first rule that finds something, until none does.
    #[doc(alias = "solver_state_inner")]
    fn apply_rules(&mut self) -> Result<(), Contradiction> {
        self.fill_around_dots()?;
        let mut reach = vec![Reach::None; self.homes.len()];
        let mut dsf = Dsf::new(self.homes.len());
        while self.mirror_lines()?
            || self.fill_enclosed()?
            || self.fill_reachable(&mut reach)?
            || self.extend_exclaves(&mut dsf)?
        {}
        Ok(())
    }

    /// Gives a square and its opposite to a dot. Says whether they weren't its
    /// already.
    #[doc(alias = "solver_add_assoc")]
    fn assign(&mut self, square: Point, dot: Point, why: &str) -> Found {
        let size = self.size();
        let (Point { x, y }, Point { x: dx, y: dy }) = (square, dot);
        if let Some(home) = self.home(square) {
            if home == dot {
                return Ok(false);
            }
            self.log.line(format_args!(
                "Set {x},{y} --> {dx},{dy} ({why}) impossible; already --> {},{}.",
                home.x, home.y
            ));
            return Err(Contradiction);
        }
        let Some(opposite) = size.opposite(square, dot) else {
            self.log.line(format_args!(
                "{x},{y} --> {dx},{dy} impossible, no opposite tile."
            ));
            return Err(Contradiction);
        };
        if let Some(home) = self.home(opposite)
            && home != dot
        {
            self.log.line(format_args!(
                "Set {x},{y} --> {dx},{dy} ({why}) impossible; opposite already --> {},{}.",
                home.x, home.y
            ));
            return Err(Contradiction);
        }
        self.homes[size.index(square)] = Some(dot);
        self.homes[size.index(opposite)] = Some(dot);
        self.log
            .line(format_args!("Setting {x},{y} --> {dx},{dy} ({why})."));
        self.log.line(format_args!(
            "Setting {},{} --> {dx},{dy} ({why}, opposite).",
            opposite.x, opposite.y
        ));
        Ok(true)
    }

    /// Gives each dot the squares that it touches.
    #[doc(alias("solver_obvious", "solver_obvious_dot"))]
    pub(super) fn fill_around_dots(&mut self) -> Found {
        let mut found = false;
        for &dot in self.puzzle.places() {
            for square in dot.around().filter(|at| at.is_square()) {
                found |= self.assign(square, dot, "next to dot")?;
            }
        }
        Ok(found)
    }

    /// Draws lines between squares of different dots, and opposite every line
    /// beside a square with a dot.
    fn mirror_lines(&mut self) -> Found {
        let size = self.size();
        // C looks at all horizontal edges even if a vertical one has no solution.
        let vertical = self.mirror_lines_at(size.vertical_edges());
        let horizontal = self.mirror_lines_at(size.horizontal_edges());
        Ok(vertical? | horizontal?)
    }

    #[doc(alias = "solver_lines_opposite_cb")]
    fn mirror_lines_at(&mut self, edges: impl Iterator<Item = Point>) -> Found {
        let size = self.size();
        let mut found = false;
        for edge in edges {
            let beside = edge.beside().map(|square| {
                let home = size.contains(square).then(|| self.home(square));
                home.flatten().map(|home| (square, home))
            });
            if !self.has_line(edge)
                && let [Some((_, one)), Some((_, other))] = beside
                && one != other
            {
                self.log.line(format_args!(
                    "Setting edge {},{} - tiles different dots.",
                    edge.x, edge.y
                ));
                self.lines[size.index(edge)] = true;
                found = true;
            }
            if !self.has_line(edge) {
                continue;
            }
            for (square, home) in beside.into_iter().flatten() {
                if size.opposite(square, home).is_none() {
                    self.log.line(format_args!(
                        "impossible: edge {},{} has assoc. tile {},{} with no opposite.",
                        edge.x, edge.y, square.x, square.y
                    ));
                    return Err(Contradiction);
                }
                // On the grid, like the opposite square.
                if let Some(opposite) = size.opposite(edge, home)
                    && !self.has_line(opposite)
                {
                    self.log.line(format_args!(
                        "Setting edge {},{} as opposite {},{}",
                        opposite.x, opposite.y, edge.x, edge.y
                    ));
                    self.lines[size.index(opposite)] = true;
                    found = true;
                }
            }
        }
        Ok(found)
    }

    /// Fills in squares with lines or squares of one dot on every side.
    #[doc(alias = "solver_spaces_oneposs_cb")]
    fn fill_enclosed(&mut self) -> Found {
        let mut found = false;
        'squares: for square in self.size().squares() {
            if self.home(square).is_some() {
                continue;
            }
            let mut only = None;
            for (dx, dy) in DIRECTIONS {
                if self.has_line(square.plus(dx, dy)) {
                    continue;
                }
                match self.home(square.plus(2 * dx, 2 * dy)) {
                    Some(home) if only.is_none_or(|only| only == home) => only = Some(home),
                    _ => continue 'squares,
                }
            }
            let Some(dot) = only else {
                self.log.line(format_args!(
                    "impossible: empty tile {},{} has 4 edges",
                    square.x, square.y
                ));
                return Err(Contradiction);
            };
            found |= self.assign(square, dot, "rest are edges")?;
        }
        Ok(found)
    }

    /// Fills in the squares that only one dot can grow to.
    #[doc(alias("solver_expand_dots", "solver_expand_postcb"))]
    fn fill_reachable(&mut self, reach: &mut [Reach]) -> Found {
        let size = self.size();
        reach.fill(Reach::None);
        let mut seen = vec![false; self.homes.len()];
        for &dot in self.puzzle.places() {
            self.expand_from(dot, reach, &mut seen);
        }
        let mut found = false;
        for square in size.squares() {
            if self.home(square).is_some() {
                continue;
            }
            match reach[size.index(square)] {
                Reach::None => {
                    self.log.line(format_args!(
                        "impossible: space ({},{}) can reach no dots.",
                        square.x, square.y
                    ));
                    return Err(Contradiction);
                }
                Reach::One(dot) => {
                    found |= self.assign(square, dot, "single possible dot after expansion")?;
                }
                Reach::Several => {}
            }
        }
        Ok(found)
    }

    /// Notes the empty squares that a dot can grow to, always by a square and its
    /// opposite. The squares that the dot touches must be its own.
    #[doc(alias = "solver_expand_fromdot")]
    fn expand_from(&self, dot: Point, reach: &mut [Reach], seen: &mut [bool]) {
        let size = self.size();
        seen.fill(false);
        let start = match dot.kind() {
            Kind::Square => [dot, dot],
            Kind::VerticalEdge | Kind::HorizontalEdge => dot.beside(),
            Kind::Corner => [dot.plus(-1, -1), dot.plus(1, 1)],
        };
        for square in start {
            seen[size.index(square)] = true;
        }
        let can_take = |square: Point| self.home(square).is_none_or(|home| home == dot);
        let mut pairs = vec![start];
        let mut done = 0;
        while let Some(&[square, _]) = pairs.get(done) {
            done += 1;
            // With the lines of a player, which can be anywhere, it matters that
            // only the first square's sides are looked at.
            for (dx, dy) in DIRECTIONS {
                let next = square.plus(2 * dx, 2 * dy);
                if self.has_line(square.plus(dx, dy)) || seen[size.index(next)] {
                    continue;
                }
                seen[size.index(next)] = true;
                let Some(opposite) = size.opposite(next, dot) else {
                    continue;
                };
                seen[size.index(opposite)] = true;
                if can_take(next) && can_take(opposite) {
                    pairs.push([next, opposite]);
                }
            }
        }
        for square in pairs.into_iter().flatten() {
            if self.home(square).is_none() {
                let reach = &mut reach[size.index(square)];
                *reach = match reach {
                    Reach::None => Reach::One(dot),
                    Reach::One(_) | Reach::Several => Reach::Several,
                };
            }
        }
    }

    /// Extends squares that aren't connected to their dot yet and have only one
    /// way on.
    #[doc(alias = "solver_extend_exclaves")]
    fn extend_exclaves(&mut self, dsf: &mut Dsf) -> Found {
        /// A connected part of a region.
        #[derive(Clone, Copy, Default)]
        struct Part {
            /// How many empty squares it touches.
            #[doc(alias = "iscratch")]
            liberties: usize,
            /// The last of them.
            last: Option<Point>,
        }

        let size = self.size();
        dsf.reset();
        for square in size.squares_by_column() {
            let Some(home) = self.home(square) else {
                continue;
            };
            for (dx, dy) in [(2, 0), (0, 2)] {
                let next = square.plus(dx, dy);
                if size.contains(next) && self.home(next) == Some(home) {
                    dsf.union(size.index(square), size.index(next));
                }
            }
        }

        // By the point that stands for the part in `dsf`.
        let mut parts: Vec<Option<Part>> = vec![None; self.homes.len()];
        for square in size.squares() {
            if self.home(square).is_some() {
                parts[dsf.find(size.index(square))] = Some(Part::default());
            }
        }
        for square in size.squares_by_column() {
            if self.home(square).is_some() {
                continue;
            }
            for (dx, dy) in DIRECTIONS {
                let next = square.plus(2 * dx, 2 * dy);
                if !size.contains(next) || self.home(next).is_none() {
                    continue;
                }
                // Each square counts once.
                if let Some(part) = &mut parts[dsf.find(size.index(next))]
                    && part.last != Some(square)
                {
                    part.liberties += 1;
                    part.last = Some(square);
                }
            }
        }

        let mut found = false;
        // The order decides which part comes first.
        for square in size.squares_by_column() {
            let index = size.index(square);
            let (Some(part), Some(home)) = (parts[index], self.home(square)) else {
                continue;
            };
            // A square that the dot touches.
            let own = Point::new(home.x | 1, home.y | 1);
            if dsf.find(size.index(own)) == index {
                continue;
            }
            match (part.liberties, part.last) {
                (1, Some(last)) => {
                    // Another part may have been extended there already.
                    if self.home(last).is_none() {
                        found |= self.assign(last, home, "to connect exclave")?;
                    }
                }
                (0, _) => {
                    self.log.line(format_args!(
                        "Exclave at {},{} has no liberties!",
                        square.x, square.y
                    ));
                    return Err(Contradiction);
                }
                _ => {}
            }
        }
        Ok(found)
    }

    /// Whether an empty square and its opposite could belong to a dot.
    #[doc(alias = "dotfortile")]
    fn can_assign(&self, square: Point, dot: Point) -> bool {
        self.size()
            .opposite(square, dot)
            .is_some_and(|opposite| self.home(opposite).is_none_or(|home| home == dot))
    }

    /// Tries each dot for the square with the most possible ones.
    #[doc(alias("solver_recurse", "solver_recurse_cb"))]
    fn guess(&mut self, difficulty: Difficulty) -> Outcome {
        let puzzle = self.puzzle;
        if self.depth >= MAX_DEPTH {
            // Never indented in C.
            self.log.raw(format_args!(
                "Limiting recursion to {MAX_DEPTH}, returning.\n"
            ));
            return Outcome::Unfinished;
        }
        let mut best: Option<(Point, usize)> = None;
        for square in puzzle.size.squares() {
            if self.home(square).is_none() {
                let dots = puzzle.places().iter();
                let count = dots.filter(|&&dot| self.can_assign(square, dot)).count();
                if count > best.map_or(0, |(_, count)| count) {
                    best = Some((square, count));
                }
            }
        }
        let Some((square, count)) = best else {
            return Outcome::Impossible;
        };
        self.log.line(format_args!(
            "Recursing around {},{}, with {count} possible dots.",
            square.x, square.y
        ));

        let before = (self.lines.clone(), self.homes.clone());
        let mut first_solution = None;
        let mut outcome = Outcome::Impossible;
        for &dot in puzzle.places() {
            self.lines.clone_from(&before.0);
            self.homes.clone_from(&before.1);
            if !self.can_assign(square, dot) {
                continue;
            }
            let guess = match self.assign(square, dot, "Attempting for recursion") {
                Ok(_) => self.solve_nested(difficulty),
                Err(Contradiction) => Outcome::Impossible,
            };
            if guess == Outcome::Impossible {
                continue;
            }
            if first_solution.is_none() {
                first_solution = Some((self.lines.clone(), self.homes.clone()));
            }
            outcome = match (guess, outcome) {
                (Outcome::Solved(_), Outcome::Impossible) => {
                    Outcome::Solved(Difficulty::Unreasonable)
                }
                (Outcome::Solved(_), _) => Outcome::Ambiguous,
                (guess, _) => guess,
            };
            if matches!(outcome, Outcome::Ambiguous | Outcome::Unfinished) {
                break;
            }
        }
        if let Some((lines, homes)) = first_solution {
            self.lines = lines;
            self.homes = homes;
        }
        outcome
    }

    /// Solves what is left after a guess.
    fn solve_nested(&mut self, difficulty: Difficulty) -> Outcome {
        self.log.nested(|log| {
            let mut nested = Solver {
                puzzle: self.puzzle,
                lines: std::mem::take(&mut self.lines),
                homes: std::mem::take(&mut self.homes),
                depth: self.depth + 1,
                log,
            };
            let outcome = nested.solve(difficulty);
            (self.lines, self.homes) = (nested.lines, nested.homes);
            outcome
        })
    }
}
