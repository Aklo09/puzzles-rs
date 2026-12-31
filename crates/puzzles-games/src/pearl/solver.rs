//! Solves puzzles as a player would, without guessing.

use puzzles_core::dsf::{DisjointSets as _, Dsf};
use puzzles_core::solver_log::SolverLog;

use super::Difficulty;
use super::board::{Clue, Dir, Dirs, Puzzle};

/// How solving a puzzle ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// There is no solution.
    Impossible,
    /// This is the only solution.
    Solved,
    /// There can be several solutions, or the one that there is takes harder rules.
    Ambiguous,
}

/// What is known about the place where a line can connect two squares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Link {
    /// There is a line.
    On = 1,
    /// There is none.
    Off,
    Unknown,
}

/// The sets of lines that a square can still have. A bit for each, by its number.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct States(u16);

impl States {
    const EMPTY: Self = Self::only(Dirs::NONE);
    #[doc(alias("bLR", "bUD"))]
    const STRAIGHT: Self = Self((1 << 0b0101) | (1 << 0b1010));
    #[doc(alias("bLU", "bLD", "bRU", "bRD"))]
    const CORNER: Self = Self((1 << 0b0110) | (1 << 0b1100) | (1 << 0b0011) | (1 << 0b1001));
    const ANY: Self = Self(Self::EMPTY.0 | Self::STRAIGHT.0 | Self::CORNER.0);

    const fn only(lines: Dirs) -> Self {
        Self(1 << lines.number())
    }

    /// The two ways to turn in a square that a line comes into from a side.
    const fn corners_from(side: Dir) -> Self {
        // Every corner has either that side or the opposite one.
        Self(
            Self::CORNER.0
                & match side {
                    Dir::Right => (1 << 0b0011) | (1 << 0b1001),
                    Dir::Up => (1 << 0b0011) | (1 << 0b0110),
                    Dir::Left => (1 << 0b0110) | (1 << 0b1100),
                    Dir::Down => (1 << 0b1100) | (1 << 0b1001),
                },
        )
    }

    const fn is_none(self) -> bool {
        self.0 == 0
    }

    const fn has(self, lines: Dirs) -> bool {
        self.meets(Self::only(lines))
    }

    const fn meets(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    const fn keep(&mut self, other: Self) {
        self.0 &= other.0;
    }

    const fn remove(&mut self, lines: Dirs) {
        self.0 &= !Self::only(lines).0;
    }

    const fn is_within(self, other: Self) -> bool {
        self.0 & !other.0 == 0
    }

    /// The sets of lines, from the lowest number.
    fn iter(self) -> impl Iterator<Item = Dirs> {
        (0..16)
            .filter_map(Dirs::from_number)
            .filter(move |&lines| self.has(lines))
    }

    /// The lines, if there is only one possibility.
    fn single(self) -> Option<Dirs> {
        let mut all = self.iter();
        all.next().filter(|_| all.next().is_none())
    }
}

/// There is no solution.
struct Impossible;

/// Solves a puzzle with the rules of a difficulty.
///
/// Returns how that ended, and for each square its lines or `None` if they aren't known.
/// Only [`Outcome::Solved`] has lines for all of them. The log gets the text of C's
/// `pearlsolver -v`, without the result.
#[doc(alias = "pearl_solve")]
pub(super) fn solve(
    puzzle: &Puzzle,
    difficulty: Difficulty,
    log: &mut SolverLog,
) -> (Outcome, Vec<Option<Dirs>>) {
    let mut solver = Solver::new(puzzle, log);
    let outcome = solver.run(difficulty).unwrap_or(Outcome::Impossible);
    let lines = solver.states.iter().map(|states| states.single());
    (outcome, lines.collect())
}

struct Solver<'a> {
    puzzle: &'a Puzzle,
    log: &'a mut SolverLog,
    /// Per square.
    states: Vec<States>,
    /// The links between columns, with those at the edges of the grid: `w + 1` a row.
    across: Vec<Link>,
    /// The links between rows, with those at the edges of the grid: `w` a row.
    down: Vec<Link>,
    /// The squares that lines connect.
    dsf: Dsf,
    #[doc(alias = "done_something")]
    has_changed: bool,
}

impl<'a> Solver<'a> {
    fn new(puzzle: &'a Puzzle, log: &'a mut SolverLog) -> Self {
        let (w, h) = (puzzle.w, puzzle.h);
        let link = |i, last| {
            if i == 0 || i == last {
                Link::Off
            } else {
                Link::Unknown
            }
        };
        let states = puzzle.clues.iter().map(|clue| match clue {
            Some(Clue::Corner) => States::CORNER,
            Some(Clue::Straight) => States::STRAIGHT,
            None => States::ANY,
        });
        Self {
            puzzle,
            log,
            states: states.collect(),
            across: (0..h).flat_map(|_| (0..=w).map(|x| link(x, w))).collect(),
            down: (0..=h)
                .flat_map(|y| std::iter::repeat_n(link(y, h), w))
                .collect(),
            dsf: Dsf::new(w * h),
            has_changed: false,
        }
    }

    fn link(&mut self, square: usize, dir: Dir) -> &mut Link {
        let w = self.puzzle.w;
        let left = square + square / w;
        match dir {
            Dir::Right => &mut self.across[left + 1],
            Dir::Up => &mut self.down[square],
            Dir::Left => &mut self.across[left],
            Dir::Down => &mut self.down[square + w],
        }
    }

    fn run(&mut self, difficulty: Difficulty) -> Result<Outcome, Impossible> {
        loop {
            self.has_changed = false;
            self.log_grid();
            self.rule_out_states()?;
            self.settle_links();
            if self.has_changed {
                continue;
            }
            self.use_clues();
            if self.has_changed {
                continue;
            }
            let (loop_root, lined) = self.connect()?;
            if let Some(root) = loop_root {
                self.blank_all_but(root)?;
                return Ok(Outcome::Solved);
            }
            if difficulty > Difficulty::Easy {
                self.avoid_short_loops(lined);
            }
            if !self.has_changed {
                return Ok(Outcome::Ambiguous);
            }
        }
    }

    /// Rules out what squares can't have because of the links around them.
    fn rule_out_states(&mut self) -> Result<(), Impossible> {
        for square in 0..self.states.len() {
            for lines in self.states[square].iter() {
                let mut dirs = Dir::ALL.into_iter();
                let clash = dirs.find(|&dir| {
                    let has_line = lines.contains(dir);
                    *self.link(square, dir) == if has_line { Link::Off } else { Link::On }
                });
                if let Some(dir) = clash {
                    self.states[square].remove(lines);
                    self.has_changed = true;
                    if self.log.enabled() {
                        let ((x, y), link) = (self.puzzle.position(square), self.name(square, dir));
                        let state = lines.number();
                        self.log.line(format_args!(
                            "edge {link} rules out state {state} for square ({x},{y})"
                        ));
                    }
                }
            }
            if self.states[square].is_none() {
                let (x, y) = self.puzzle.position(square);
                self.log
                    .line(format_args!("edge check at ({x},{y}): inconsistency"));
                return Err(Impossible);
            }
        }
        Ok(())
    }

    /// Settles links that are the same in all that a square beside them can have.
    fn settle_links(&mut self) {
        for square in 0..self.states.len() {
            let states = self.states[square];
            for dir in Dir::ALL {
                if *self.link(square, dir) != Link::Unknown {
                    continue;
                }
                let (link, name) = if !states.iter().any(|lines| lines.contains(dir)) {
                    (Link::Off, "disconnected")
                } else if states.iter().all(|lines| lines.contains(dir)) {
                    (Link::On, "connected")
                } else {
                    continue;
                };
                *self.link(square, dir) = link;
                self.has_changed = true;
                if self.log.enabled() {
                    let ((x, y), link) = (self.puzzle.position(square), self.name(square, dir));
                    self.log.line(format_args!(
                        "possible states of square ({x},{y}) force edge {link} to be {name}"
                    ));
                }
            }
        }
    }

    /// Uses what clues say about the squares next to them.
    fn use_clues(&mut self) {
        for square in 0..self.states.len() {
            match self.puzzle.clues[square] {
                Some(Clue::Corner) => self.use_corner(square),
                Some(Clue::Straight) => self.use_straight(square),
                None => {}
            }
        }
    }

    /// The loop goes straight on through the squares next to a corner clue.
    fn use_corner(&mut self, square: usize) {
        let (x, y) = self.puzzle.position(square);
        for dir in Dir::ALL {
            let Some(next) = self.puzzle.beside(square, dir) else {
                continue;
            };
            let (nx, ny) = self.puzzle.position(next);
            let straight = Dirs::along(dir);
            let state = straight.number();
            let link = *self.link(square, dir);
            match link {
                Link::On if self.states[next] != States::only(straight) => {
                    self.states[next] = States::only(straight);
                    self.has_changed = true;
                    self.log.line(format_args!(
                        "corner clue at ({x},{y}) forces square ({nx},{ny}) into state {state}"
                    ));
                }
                Link::Unknown if !self.states[next].has(straight) => {
                    *self.link(square, dir) = Link::Off;
                    self.has_changed = true;
                    if self.log.enabled() {
                        let link = self.name(square, dir);
                        self.log.line(format_args!(
                            "corner clue at ({x},{y}), plus square ({nx},{ny}) not being state \
                             {state}, disconnects edge {link}"
                        ));
                    }
                }
                _ => {}
            }
        }
    }

    /// The loop turns in at least one of the squares next to a straight clue.
    fn use_straight(&mut self, square: usize) {
        let (x, y) = self.puzzle.position(square);
        for dir in [Dir::Right, Dir::Up] {
            let straight = Dirs::along(dir);
            let Some((next, before)) = self.both_sides(square, dir) else {
                continue;
            };
            if self.states[square].has(straight)
                && !self.states[next].meets(States::corners_from(dir.opposite()))
                && !self.states[before].meets(States::corners_from(dir))
            {
                self.states[square].remove(straight);
                self.has_changed = true;
                let ((nx, ny), (bx, by)) =
                    (self.puzzle.position(next), self.puzzle.position(before));
                let state = straight.number();
                self.log.line(format_args!(
                    "straight clue at ({x},{y}) cannot corner at ({nx},{ny}) or ({bx},{by}) so is \
                     not state {state}"
                ));
            }
        }
        for dir in Dir::ALL {
            let Some((next, before)) = self.both_sides(square, dir) else {
                continue;
            };
            if self.states[square] == States::only(Dirs::along(dir))
                && self.states[next].is_within(States::STRAIGHT)
                && !self.states[before].is_within(States::CORNER)
            {
                self.states[before].keep(States::CORNER);
                self.has_changed = true;
                let ((nx, ny), (bx, by)) =
                    (self.puzzle.position(next), self.puzzle.position(before));
                self.log.line(format_args!(
                    "straight clue at ({x},{y}) connecting to straight at ({nx},{ny}) makes \
                     ({bx},{by}) a corner"
                ));
            }
        }
    }

    /// The next square in a direction and the one in the opposite direction.
    fn both_sides(&self, square: usize, dir: Dir) -> Option<(usize, usize)> {
        let next = self.puzzle.beside(square, dir)?;
        Some((next, self.puzzle.beside(square, dir.opposite())?))
    }

    /// Finds the squares that lines connect.
    ///
    /// Returns the root in the dsf of the squares of a loop, if there is one, and how many
    /// squares surely have lines.
    fn connect(&mut self) -> Result<(Option<usize>, usize), Impossible> {
        self.dsf.reset();
        let mut loop_root = None;
        for place in places(self.puzzle) {
            let Place::Link(square, dir) = place else {
                continue;
            };
            let Some(other) = self.puzzle.beside(square, dir) else {
                continue;
            };
            if *self.link(square, dir) != Link::On {
                continue;
            }
            if !self.dsf.same_set(square, other) {
                self.dsf.union(square, other);
            } else if loop_root.is_some() {
                self.log.line(format_args!("two loops found in grid!"));
                return Err(Impossible);
            } else {
                loop_root = Some(self.dsf.find(square));
            }
        }
        let lined = self.states.iter().filter(|s| !s.meets(States::EMPTY));
        Ok((loop_root, lined.count()))
    }

    /// Once there is a loop, all other squares are empty.
    fn blank_all_but(&mut self, root: usize) -> Result<(), Impossible> {
        self.log.line(format_args!("loop found in grid!"));
        for square in 0..self.states.len() {
            if self.dsf.find(square) == root {
                continue;
            }
            if !self.states[square].meets(States::EMPTY) {
                let (x, y) = self.puzzle.position(square);
                self.log.line(format_args!(
                    "non-blank square ({x},{y}) found outside loop!"
                ));
                return Err(Impossible);
            }
            self.states[square] = States::EMPTY;
        }
        Ok(())
    }

    /// Rules out what would close a loop without all of the `lined` squares that surely have
    /// lines.
    fn avoid_short_loops(&mut self, lined: usize) {
        for place in places(self.puzzle) {
            match place {
                Place::Link(square, dir) => {
                    let Some(other) = self.puzzle.beside(square, dir) else {
                        continue;
                    };
                    if *self.link(square, dir) == Link::Unknown
                        && self.dsf.same_set(square, other)
                        && self.dsf.set_size(square) < lined
                    {
                        *self.link(square, dir) = Link::Off;
                        self.has_changed = true;
                        if self.log.enabled() {
                            let link = self.name(square, dir);
                            self.log.line(format_args!(
                                "edge {link} would create a shortcut loop, hence must be \
                                 disconnected"
                            ));
                        }
                    }
                }
                Place::Square(square) => {
                    for lines in self.states[square].iter().filter(|l| !l.is_empty()) {
                        if self
                            .loop_size(square, lines)
                            .is_some_and(|size| size < lined)
                        {
                            self.states[square].remove(lines);
                            self.has_changed = true;
                            let (x, y) = self.puzzle.position(square);
                            let state = lines.number();
                            self.log.line(format_args!(
                                "square ({x},{y}) would create a shortcut loop in state {state}, \
                                 hence cannot be"
                            ));
                        }
                    }
                }
            }
        }
    }

    /// The length of the loop that a square with these lines would close.
    ///
    /// Returns `None` if they close none, or both lines are there already.
    fn loop_size(&mut self, square: usize, lines: Dirs) -> Option<usize> {
        let mut root = None;
        let mut is_new = false;
        for dir in lines.iter() {
            is_new |= *self.link(square, dir) != Link::On;
            let next = self.dsf.find(self.puzzle.beside(square, dir)?);
            if *root.get_or_insert(next) != next {
                return None;
            }
        }
        let root = root.filter(|_| is_new)?;
        let is_part = self.dsf.find(square) == root;
        Some(self.dsf.set_size(root) + usize::from(!is_part))
    }

    /// The name in the log of a link beside a square: the two corners where it would cross
    /// the grid's lines.
    fn name(&self, square: usize, dir: Dir) -> String {
        let (x, y) = self.puzzle.position(square);
        let (x, y) = match dir {
            Dir::Right => (x + 1, y),
            Dir::Down => (x, y + 1),
            Dir::Up | Dir::Left => (x, y),
        };
        if dir.is_horizontal() {
            format!("({x},{y})-({x},{})", y + 1)
        } else {
            format!("({x},{y})-({},{y})", x + 1)
        }
    }

    /// Writes all states and links to the log, as hexadecimal numbers.
    fn log_grid(&mut self) {
        if !self.log.enabled() {
            return;
        }
        let w = self.puzzle.w;
        for (y, down) in self.down.chunks(w).enumerate() {
            for &link in down {
                self.log.raw(format_args!(" 0{:5x}", link as u8));
            }
            self.log.raw(format_args!(" 0\n"));
            if let Some(states) = self.states.chunks(w).nth(y) {
                let across = &self.across[y * (w + 1)..][..=w];
                for (&link, states) in across.iter().zip(states) {
                    self.log
                        .raw(format_args!("{:2x}{:5x}", link as u8, states.0));
                }
                self.log.raw(format_args!("{:2x}\n", across[w] as u8));
            }
        }
    }
}

/// A square, or the place of a link between two.
#[derive(Clone, Copy, Debug)]
enum Place {
    Square(usize),
    /// Of a square to the one in that direction, right or down.
    Link(usize, Dir),
}

/// All squares and the links between them, line by line, in the order in which C looks for
/// loops.
fn places(puzzle: &Puzzle) -> impl Iterator<Item = Place> + use<> {
    let (w, h) = (puzzle.w, puzzle.h);
    (0..h).flat_map(move |y| {
        let row = y * w..(y + 1) * w;
        let last = row.end - 1;
        let squares = row.clone().flat_map(move |square| {
            let link = (square < last).then_some(Place::Link(square, Dir::Right));
            [Some(Place::Square(square)), link].into_iter().flatten()
        });
        let below = row.filter(move |_| y + 1 < h);
        squares.chain(below.map(|square| Place::Link(square, Dir::Down)))
    })
}
