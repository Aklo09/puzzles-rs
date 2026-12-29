//! Light Up's solver. It places lights and rules squares out until nothing more
//! follows, and then, if it may, tries a square both ways.

use std::fmt;

use itertools::Itertools;
use puzzles_core::solver_log::SolverLog;

use super::Difficulty;
use super::board::{Board, Mark, Square};

/// The deepest guess inside a guess.
#[doc(alias = "MAXRECURSE")]
const MAX_DEPTH: usize = 5;

/// The verbosity at which a log gets what C's `lightupsolver` always writes.
const STEPS: u32 = 1;
/// What it writes with `-v`: also the grid after each step.
const GRIDS: u32 = 2;
/// What it writes with a second `-v`: also the sets of squares it looks at.
const SETS: u32 = 3;

/// Which rules the solver uses.
#[doc(alias("F_SOLVE_DISCOUNTSETS", "F_SOLVE_ALLOWRECURSE", "F_SOLVE_FORCEUNIQUE"))]
#[derive(Clone, Copy, Debug)]
pub(super) struct Rules {
    /// Rule out squares whose light would leave no place for one of a set.
    pub sets: bool,
    /// Try a square both ways when nothing else helps.
    pub guess: bool,
    /// Look for all solutions instead of stopping at the first.
    pub unique: bool,
}

impl Rules {
    /// The rules that a puzzle of a difficulty may need, to tell whether it has
    /// just one solution.
    #[doc(alias = "flags_from_difficulty")]
    pub(super) const fn of(difficulty: Difficulty) -> Self {
        Self {
            sets: !matches!(difficulty, Difficulty::Easy),
            guess: !matches!(difficulty, Difficulty::Easy | Difficulty::Tricky),
            unique: true,
        }
    }
}

/// A grid that is being solved.
#[derive(Clone, Debug)]
pub(super) struct Solver {
    pub board: Board,
    /// Whether each square's number was of use.
    #[doc(alias = "F_NUMBERUSED")]
    pub used: Vec<bool>,
}

/// A square of a set, and how many squares rule it out.
#[doc(alias = "setscratch")]
#[derive(Clone, Copy, Debug)]
struct Member {
    square: usize,
    count: usize,
}

impl Solver {
    /// Starts from the lights and marks on a board.
    pub(super) fn new(board: Board) -> Self {
        Self {
            used: vec![false; board.squares.len()],
            board,
        }
    }

    /// Solves the puzzle as far as the rules allow, and counts the solutions
    /// found: up to one unless `rules.unique`. If there are any, the board shows
    /// one of them. Returns `None` if the rules weren't enough.
    #[doc(alias = "dosolve")]
    pub(super) fn solve(&mut self, rules: Rules, log: &mut SolverLog) -> Option<u32> {
        self.used.fill(false);
        self.solve_at(rules, 0, log)
    }

    #[doc(alias = "solve_sub")]
    fn solve_at(&mut self, rules: Rules, depth: usize, log: &mut SolverLog) -> Option<u32> {
        log.raw(format_args!("solve_sub: depth = {depth}\n"));
        let solutions = self
            .deduce(rules, log)
            .unwrap_or_else(|| self.guess(rules, depth, log));
        match solutions {
            None => log.raw(format_args!(
                "solve_sub: depth = {depth} returning, ran out of recursion.\n"
            )),
            Some(count) => log.raw(format_args!(
                "solve_sub: depth = {depth} returning, {count} solutions.\n"
            )),
        }
        solutions
    }

    /// Applies the rules until none finds anything. Returns the number of
    /// solutions if that settles it, and `None` if there is still a choice.
    #[expect(clippy::option_option, reason = "the inner one is solve_at's result")]
    fn deduce(&mut self, rules: Rules, log: &mut SolverLog) -> Option<Option<u32>> {
        let size = self.board.size;
        loop {
            // This happens on a board that a player started wrong.
            if self.board.has_overlap() {
                return Some(Some(0));
            }
            if self.board.is_solved() {
                return Some(Some(1));
            }
            let mut has_room = false;
            let mut progress = false;
            for square in size.by_column() {
                has_room |= self.board.squares[square].has_room();
                progress |= self.light_dark_square(square, log);
                progress |= self.finish_clue(square, log);
            }
            if progress {
                continue;
            }
            if !has_room {
                return Some(Some(0));
            }
            if rules.sets
                && size
                    .by_column()
                    .any(|square| match self.board.squares[square] {
                        Square::White { lights: 0, .. } => self.reduce_dark_square(square, log),
                        Square::Black(Some(clue)) => self.reduce_clue(square, clue, log),
                        _ => false,
                    })
            {
                continue;
            }
            return None;
        }
    }

    /// Tries the square that would light the most dark ones, without and with a
    /// light.
    fn guess(&mut self, rules: Rules, depth: usize, log: &mut SolverLog) -> Option<u32> {
        if !rules.guess || depth >= MAX_DEPTH {
            return None;
        }
        let board = &self.board;
        let mut best = None;
        let mut best_count = 0;
        for square in board.size.by_column() {
            if board.squares[square].has_room() {
                let reach = board.reach(square).all();
                let count = reach.filter(|&s| board.squares[s].is_dark()).count();
                if count > best_count {
                    best = Some(square);
                    best_count = count;
                }
            }
        }
        let best = best?;

        let at = self.at(best);
        let mut lit = self.clone();
        log.raw(format_args!("Recursing #1: trying {at} as IMPOSSIBLE\n"));
        self.board.set_mark(best, Some(Mark::NonLight));
        let without = self.solve_at(rules, depth + 1, log);
        if !rules.unique && without.is_some_and(|count| count > 0) {
            return without;
        }

        log.raw(format_args!("Recursing #2: trying {at} as LIGHT\n"));
        lit.board.set_light(best, true);
        let with = lit.solve_at(rules, depth + 1, log);
        // There may be solutions that weren't found.
        if rules.unique && (without.is_none() || with.is_none()) {
            return None;
        }
        match (without, with) {
            (_, None | Some(0)) => without,
            (None | Some(0), Some(_)) => {
                *self = lit;
                with
            }
            (Some(without), Some(with)) => Some(without + with),
        }
    }

    /// Puts a light in the only square from which one can reach a dark square.
    #[doc(alias = "try_solve_light")]
    fn light_dark_square(&mut self, square: usize, log: &mut SolverLog) -> bool {
        let board = &mut self.board;
        if !board.squares[square].is_dark() {
            return false;
        }
        let mut places = board
            .reach(square)
            .all()
            .filter(|&s| board.squares[s].has_room());
        let (Some(place), None) = (places.next(), places.next()) else {
            return false;
        };
        drop(places);
        board.set_light(place, true);
        let (at, from) = (self.at(square), self.at(place));
        log.raw(format_args!(
            "{at} can only be lit from {from}; setting to LIGHT\n"
        ));
        self.log_grid(GRIDS, log);
        true
    }

    /// Fills the squares beside a number if it needs all of them, or none.
    #[doc(alias = "try_solve_number")]
    fn finish_clue(&mut self, square: usize, log: &mut SolverLog) -> bool {
        let Some(clue) = self.board.squares[square].clue() else {
            return false;
        };
        let around = self.board.size.neighbours(square);
        let places: Vec<usize> = around
            .filter(|&s| self.board.squares[s].has_room())
            .collect();
        if places.is_empty() {
            return false;
        }
        // With too many lights it is less than none.
        let missing = usize::from(clue).checked_sub(self.board.lights_beside(square));
        let what = if missing == Some(0) {
            for place in places {
                self.board.set_mark(place, Some(Mark::NonLight));
            }
            "full; setting unlit to IMPOSSIBLE"
        } else if missing == Some(places.len()) {
            for place in places {
                self.board.set_light(place, true);
            }
            "trivial; setting unlit to LIGHT"
        } else {
            return false;
        };
        self.used[square] = true;
        let at = self.at(square);
        log.raw(format_args!("Clue at {at} {what}.\n"));
        self.log_grid(GRIDS, log);
        true
    }

    /// Looks for lights that would leave a square dark. One of the squares from
    /// which it can be lit must have a light.
    #[doc(alias = "discount_unlit")]
    fn reduce_dark_square(&mut self, square: usize, log: &mut SolverLog) -> bool {
        let at = self.at(square);
        if log.verbosity() >= GRIDS {
            log.raw(format_args!(
                "Trying to discount for unlit square at {at}.\n"
            ));
        }
        self.log_grid(SETS, log);
        let reach = self.board.reach(square).all();
        let set: Vec<usize> = reach
            .filter(|&s| self.board.squares[s].has_room())
            .collect();
        let progress = self.reduce_set(&set, log);
        if progress {
            log.raw(format_args!("  [from unlit square at {at}].\n"));
        }
        progress
    }

    /// Looks for lights that would leave a number without enough room. If it
    /// needs M lights in N places, each N - M + 1 of these must have a light.
    #[doc(alias = "discount_clue")]
    fn reduce_clue(&mut self, square: usize, clue: u8, log: &mut SolverLog) -> bool {
        if clue == 0 {
            return false;
        }
        let at = self.at(square);
        if log.verbosity() >= GRIDS {
            log.raw(format_args!("Trying to discount for sets at clue {at}.\n"));
        }
        self.log_grid(SETS, log);
        let around = self.board.size.neighbours(square);
        let places: Vec<usize> = around
            .filter(|&s| self.board.squares[s].has_room())
            .collect();
        let missing = usize::from(clue).checked_sub(self.board.lights_beside(square));
        let Some(missing) = missing.filter(|&m| !places.is_empty() && m <= places.len()) else {
            return false;
        };
        let mut progress = false;
        for set in places
            .iter()
            .copied()
            .combinations(places.len() - missing + 1)
        {
            progress |= self.reduce_set(&set, log);
        }
        if progress {
            log.raw(format_args!("  [from clue at {at}].\n"));
        }
        progress
    }

    /// Rules out each square whose light would rule out all of a set.
    #[doc(alias = "discount_set")]
    fn reduce_set(&mut self, set: &[usize], log: &mut SolverLog) -> bool {
        let mut set: Vec<Member> = (set.iter())
            .map(|&square| Member { square, count: 0 })
            .collect();
        self.log_set("discount_set", &set, log);
        if set.is_empty() {
            return false;
        }
        for member in &mut set {
            self.for_each_ruled_out(member.square, |_| member.count += 1);
        }
        self.log_set("discount_set after count", &set, log);

        // Only the squares that rule out one of them come into question. C looks
        // outside its array if each has as many as `w + h` of these.
        let Some(&best) = set.iter().min_by_key(|member| member.count) else {
            return false;
        };
        let at = self.at(best.square);
        if log.verbosity() >= SETS {
            log.raw(format_args!("best square {at} with n{}.\n", best.count));
        }
        let mut candidates = Vec::with_capacity(best.count);
        self.for_each_ruled_out(best.square, |s| candidates.push(s));
        let mut progress = false;
        for candidate in candidates {
            // One that is next to two numbers can be there twice.
            if !self.board.squares[candidate].has_room() {
                continue;
            }
            let from = self.at(candidate);
            if log.verbosity() >= GRIDS {
                log.raw(format_args!(
                    "Checking whether light at {from} rules out everything in scratch.\n"
                ));
            }
            for member in &mut set {
                member.count = 0;
            }
            self.for_each_ruled_out(candidate, |s| {
                if log.verbosity() >= GRIDS {
                    log.raw(format_args!("discount cb: light at {}\n", self.at(s)));
                }
                if let Some(member) = set.iter_mut().find(|member| member.square == s) {
                    member.count = 1;
                }
            });
            if set.iter().all(|member| member.count > 0) {
                self.board.set_mark(candidate, Some(Mark::NonLight));
                log.raw(format_args!("Set reduction discounted square at {from}:\n"));
                self.log_grid(GRIDS, log);
                progress = true;
            }
        }
        if progress {
            log.raw(format_args!(" [from square {at}]\n"));
        }
        progress
    }

    /// Calls `f` with each square that couldn't have a light if another had
    /// one: those that it would light, and those next to a number that would
    /// then be complete. A square can come up more than once.
    #[doc(alias = "try_rule_out")]
    fn for_each_ruled_out(&self, square: usize, mut f: impl FnMut(usize)) {
        let board = &self.board;
        for s in board.reach(square).others() {
            if board.squares[s].has_room() {
                f(s);
            }
        }
        for beside in board.size.neighbours(square) {
            let Some(clue) = board.squares[beside].clue() else {
                continue;
            };
            if board.lights_beside(beside) + 1 == usize::from(clue) {
                for s in board.size.neighbours(beside) {
                    if s != square && board.squares[s].has_room() {
                        f(s);
                    }
                }
            }
        }
    }

    /// A square's place, for the log.
    fn at(&self, square: usize) -> Place {
        let (x, y) = self.board.size.position(square);
        Place(x, y)
    }

    #[doc(alias = "debug_scratch")]
    fn log_set(&self, title: &str, set: &[Member], log: &mut SolverLog) {
        if log.verbosity() >= SETS {
            log.raw(format_args!("{title} scratch ({} elements):\n", set.len()));
            for member in set {
                let at = self.at(member.square);
                log.raw(format_args!("  {at} n{}\n", member.count));
            }
        }
    }

    /// Writes the grid twice: what is on each square, and how many lights reach
    /// it, as a letter that is a capital for lights.
    #[doc(alias = "debug_state")]
    fn log_grid(&self, verbosity: u32, log: &mut SolverLog) {
        debug_assert!(verbosity >= STEPS);
        if log.verbosity() < verbosity {
            return;
        }
        for row in self.board.squares.chunks(self.board.size.w) {
            let content = row.iter().map(|square| match *square {
                Square::Black(None) => '#',
                Square::Black(Some(clue)) => char::from(b'0' + clue),
                Square::White { mark, .. } => match mark {
                    None => '.',
                    Some(Mark::Light) => 'O',
                    Some(Mark::NonLight) => 'X',
                },
            });
            let lights = row.iter().map(|square| match *square {
                Square::Black(_) => '#',
                Square::White { mark, lights } => {
                    let zero = if mark == Some(Mark::Light) {
                        b'A'
                    } else {
                        b'a'
                    };
                    char::from(zero.wrapping_add(lights as u8))
                }
            });
            let (content, lights) = (content.collect::<String>(), lights.collect::<String>());
            log.raw(format_args!("{content}     {lights}\n"));
        }
    }
}

/// A column and row, in brackets.
#[derive(Clone, Copy, Debug)]
struct Place(usize, usize);

impl fmt::Display for Place {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "({},{})", self.0, self.1)
    }
}
