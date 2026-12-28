//! Magnets' solver. It rules charges out and fills dominoes in until nothing more
//! follows. It never guesses.

use puzzles_core::solver_log::SolverLog;

use super::Difficulty;
use super::board::{Charge, Clues, Layout, Line, Progress, Targets, check};

/// How far the solver got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// There is no solution.
    Impossible,
    /// There is one solution.
    Solved,
    /// There may be several solutions, or it takes harder rules.
    Stuck,
}

/// The puzzle has no solution.
#[derive(Debug)]
pub(super) struct Contradiction;

/// Whether a rule found something.
type Found = Result<bool, Contradiction>;

/// A rule about one column or row, from its numbers and how many squares of each
/// charge it has.
#[doc(alias = "rowcolfn")]
type LineRule<'a> = fn(&mut Solver<'a>, Line, &Targets, [i32; 3]) -> Found;

pub(super) struct Solver<'a> {
    layout: &'a Layout,
    /// The squares that are filled in.
    #[doc(alias("grid", "GS_SET"))]
    pub charges: Vec<Option<Charge>>,
    /// The charges that each square can't have.
    #[doc(alias("GS_NOTMASK", "GS_NOTPOSITIVE", "GS_NOTNEGATIVE", "GS_NOTNEUTRAL"))]
    ruled_out: Vec<[bool; 3]>,
    log: &'a mut SolverLog,
}

/// Solves a puzzle with the rules of a difficulty, from the magnets in `start`.
/// Returns also what it filled in, as far as it got.
///
/// Neutral dominoes in `start` don't count.
#[doc(alias = "solve_state")]
pub(super) fn solve(
    layout: &Layout,
    clues: &Clues,
    start: &[Option<Charge>],
    difficulty: Difficulty,
    log: &mut SolverLog,
) -> (Outcome, Vec<Option<Charge>>) {
    let mut solver = Solver::new(layout, log);
    let result = solver
        .fill_start(start)
        .and_then(|()| solver.run(clues, difficulty));
    let outcome = match result {
        Err(Contradiction) => Outcome::Impossible,
        Ok(()) => match check(layout, clues, &solver.charges) {
            Progress::Wrong => Outcome::Impossible,
            Progress::Incomplete => Outcome::Stuck,
            Progress::Done => Outcome::Solved,
        },
    };
    (outcome, solver.charges)
}

impl<'a> Solver<'a> {
    #[doc(alias = "solve_clearflags")]
    pub(super) fn new(layout: &'a Layout, log: &'a mut SolverLog) -> Self {
        let area = layout.area();
        Self {
            layout,
            charges: (0..area)
                .map(|i| layout.is_single(i).then_some(Charge::Neutral))
                .collect(),
            ruled_out: vec![[false; 3]; area],
            log,
        }
    }

    /// Fills in the magnets to start from, column by column.
    #[doc(alias = "solve_startflags")]
    fn fill_start(&mut self, start: &[Option<Charge>]) -> Result<(), Contradiction> {
        let (w, h) = (self.layout.w, self.layout.h);
        for square in (0..w).flat_map(|x| (0..h).map(move |y| y * w + x)) {
            if let Some(pole @ (Charge::Positive | Charge::Negative)) = start[square]
                && !self.layout.is_single(square)
            {
                self.fill(square, pole, "initial set-and-hold", None)?;
            }
        }
        Ok(())
    }

    /// Applies the first rule that finds something, until none does.
    fn run(&mut self, clues: &Clues, difficulty: Difficulty) -> Result<(), Contradiction> {
        let easy: [LineRule<'a>; 2] = [Self::count_squares, Self::fill_odd_stretch];
        let tricky: [LineRule<'a>; 4] = [
            Self::count_sure_magnets,
            Self::rule_out_neutral_dominoes,
            Self::rule_out_neutral_if_all_needed,
            Self::fill_needed_dominoes,
        ];
        let rules = match difficulty {
            Difficulty::Easy => &easy[..],
            Difficulty::Tricky => &[&easy[..], &tricky].concat(),
        };
        'restart: loop {
            self.fill_dominoes()?;
            for &rule in rules {
                if self.apply_to_lines(clues, rule)? {
                    continue 'restart;
                }
            }
            return Ok(());
        }
    }

    /// Fills in the dominoes that have one possibility left, without looking at
    /// the numbers.
    pub(super) fn fill_dominoes(&mut self) -> Result<(), Contradiction> {
        while self.fill_forced()? || self.fill_unmagnetic()? {}
        Ok(())
    }

    #[doc(alias = "solve_rowcols")]
    fn apply_to_lines(&mut self, clues: &Clues, rule: LineRule<'a>) -> Found {
        let mut found = false;
        for line in self.layout.lines() {
            let mut counts = [0; 3];
            for charge in line.squares().filter_map(|i| self.charges[i]) {
                counts[charge as usize] += 1;
            }
            found |= rule(self, line, &clues.0[line.index], counts)?;
        }
        Ok(found)
    }

    /// Whether nothing rules out a charge for a square.
    #[doc(alias = "POSSIBLE")]
    pub(super) fn is_possible(&self, square: usize, charge: Charge) -> bool {
        !self.ruled_out[square][charge as usize]
    }

    fn is_empty(&self, square: usize) -> bool {
        self.charges[square].is_none()
    }

    /// Whether a square and the next in its line are the two halves of a domino.
    fn is_first_half(&self, line: Line, square: usize) -> bool {
        self.layout.partner[square] == square + line.step
    }

    /// Whether a square and the one before in its line are the two halves of a
    /// domino.
    fn is_second_half(&self, line: Line, square: usize) -> bool {
        self.layout.partner[square] + line.step == square
    }

    /// Rules a charge out for a square, and the opposite one for the other half
    /// of its domino.
    #[doc(alias = "solve_unflag")]
    fn rule_out(
        &mut self,
        square: usize,
        charge: Charge,
        why: &str,
        line: Option<Line>,
    ) -> Result<(), Contradiction> {
        let (other, opposite) = (self.layout.partner[square], charge.opposite());
        if other == square {
            return Ok(());
        }
        if self.charges[square] == Some(charge) || self.charges[other] == Some(opposite) {
            return Err(Contradiction);
        }
        let is_news = self.is_possible(square, charge) || self.is_possible(other, opposite);
        self.ruled_out[square][charge as usize] = true;
        self.ruled_out[other][opposite as usize] = true;
        if is_news && self.log.enabled() {
            self.log_square(square, line);
            let (x, y) = self.layout.position(other);
            let (charge, opposite) = (charge.name(), opposite.name());
            self.log.raw(format_args!(
                " cannot be {charge} ({why}); opposite ({x},{y}) not {opposite}.\n"
            ));
        }
        Ok(())
    }

    /// Fills in a domino, given the charge of one half, and rules out equal poles
    /// next to it. If the domino is filled in already it only checks the charge.
    #[doc(alias("solve_set", "solve_unflag_surrounds"))]
    pub(super) fn fill(
        &mut self,
        square: usize,
        charge: Charge,
        why: &str,
        line: Option<Line>,
    ) -> Result<(), Contradiction> {
        let (other, opposite) = (self.layout.partner[square], charge.opposite());
        if let Some(there) = self.charges[square] {
            return if there == charge {
                Ok(())
            } else {
                Err(Contradiction)
            };
        }
        if !self.is_possible(square, charge) || !self.is_possible(other, opposite) {
            return Err(Contradiction);
        }
        if self.log.enabled() {
            self.log_square(square, line);
            let (x, y) = self.layout.position(other);
            let (charge, opposite) = (charge.name(), opposite.name());
            self.log.raw(format_args!(
                " set to {charge} ({why}), opposite ({x},{y}) set to {opposite}.\n"
            ));
        }
        if charge != Charge::Neutral {
            for (square, charge) in [(square, charge), (other, opposite)] {
                for next in self.layout.neighbours(square) {
                    self.rule_out(next, charge, "adjacent to set cell", None)?;
                }
            }
        }
        self.charges[square] = Some(charge);
        self.charges[other] = Some(opposite);
        Ok(())
    }

    /// Starts a line of the log with a square and the column or row that the rule
    /// is about.
    fn log_square(&mut self, square: usize, line: Option<Line>) {
        let (x, y) = self.layout.position(square);
        self.log.raw(format_args!("({x},{y})"));
        if let Some(Line { name, number, .. }) = line {
            self.log.raw(format_args!(" in {name} {number}"));
        }
    }

    /// Fills in the squares that can have only one charge.
    #[doc(alias = "solve_force")]
    fn fill_forced(&mut self) -> Found {
        let mut found = false;
        for square in 0..self.layout.area() {
            if !self.is_empty(square) {
                continue;
            }
            let only = match self.ruled_out[square] {
                [false, true, true] => Charge::Neutral,
                [true, false, true] => Charge::Positive,
                [true, true, false] => Charge::Negative,
                _ => continue,
            };
            self.fill(square, only, "forced by flags", None)?;
            found = true;
        }
        Ok(found)
    }

    /// Makes the dominoes neutral of which neither half can have one of the poles.
    #[doc(alias = "solve_neither")]
    fn fill_unmagnetic(&mut self) -> Found {
        let mut found = false;
        for square in 0..self.layout.area() {
            let other = self.layout.partner[square];
            let is_nowhere =
                |&pole: &Charge| !self.is_possible(square, pole) && !self.is_possible(other, pole);
            if self.is_empty(square) && Charge::POLES.iter().any(is_nowhere) {
                self.fill(square, Charge::Neutral, "neither tile magnet", None)?;
                found = true;
            }
        }
        Ok(found)
    }

    /// If a column or row has all its squares of a charge, no other one has it. If
    /// it needs all those that can have the charge, they do.
    #[doc(alias = "solve_checkfull")]
    fn count_squares(&mut self, line: Line, targets: &Targets, counts: [i32; 3]) -> Found {
        let room = Charge::ALL.map(|charge| {
            let is_room = |&i: &usize| self.is_empty(i) && self.is_possible(i, charge);
            line.squares().filter(is_room).count() as i32
        });
        let mut found = false;
        for charge in Charge::ALL {
            let Some(target) = targets[charge as usize] else {
                continue;
            };
            let missing = target - counts[charge as usize];
            if missing < 0 {
                return Err(Contradiction);
            }
            if missing != 0 && missing != room[charge as usize] {
                continue;
            }
            for square in line.squares() {
                if !self.is_empty(square) || !self.is_possible(square, charge) {
                    continue;
                }
                if missing == 0 {
                    self.rule_out(square, charge, "row/col full", Some(line))?;
                } else {
                    self.fill(square, charge, "row/col needs all unset", Some(line))?;
                }
                found = true;
            }
        }
        Ok(found)
    }

    /// If only magnets are missing, with one more of one pole, then a stretch with
    /// an odd number of empty squares starts and ends with that pole, if there is
    /// just one such stretch.
    #[doc(alias = "solve_oddlength")]
    fn fill_odd_stretch(&mut self, line: Line, targets: &Targets, counts: [i32; 3]) -> Found {
        let missing = |charge: Charge| Some(targets[charge as usize]? - counts[charge as usize]);
        let (Some(0), Some(positive), Some(negative)) = (
            missing(Charge::Neutral),
            missing(Charge::Positive),
            missing(Charge::Negative),
        ) else {
            return Ok(false);
        };
        let extra = match positive - negative {
            1 => Charge::Positive,
            -1 => Charge::Negative,
            _ => return Ok(false),
        };

        let mut odd_starts = Vec::new();
        let mut stretch: Option<(usize, usize)> = None;
        for square in line.squares().map(Some).chain([None]) {
            match (square.filter(|&i| self.is_empty(i)), &mut stretch) {
                (Some(_), Some((_, length))) => *length += 1,
                (Some(square), None) => stretch = Some((square, 1)),
                (None, _) => {
                    let ended = stretch.take().filter(|(_, length)| length % 2 == 1);
                    odd_starts.extend(ended.map(|(start, _)| start));
                }
            }
        }
        if let [start] = odd_starts[..] {
            self.fill(start, extra, "odd-length section start", Some(line))?;
            Ok(true)
        } else {
            Ok(false)
        }
    }

    /// Counts the dominoes along the line that must be magnets as one of each
    /// pole. If that is all of one, no other square there has it.
    #[doc(alias = "solve_advancedfull")]
    fn count_sure_magnets(&mut self, line: Line, targets: &Targets, counts: [i32; 3]) -> Found {
        let has_all = |pole: Charge, more: i32| {
            targets[pole as usize].is_some_and(|target| counts[pole as usize] + more == target)
        };
        if Charge::POLES.iter().all(|&pole| has_all(pole, 0)) {
            return Ok(false);
        }

        let is_sure = |i: usize| self.is_empty(i) && self.ruled_out[i] == [true, false, false];
        let sure: Vec<usize> = (line.squares())
            .filter(|&i| self.is_first_half(line, i) && is_sure(i) && is_sure(i + line.step))
            .collect();
        if sure.is_empty() {
            return Ok(false);
        }
        let full = Charge::POLES.map(|pole| has_all(pole, sure.len() as i32));

        let mut found = false;
        for square in line.squares() {
            let is_marked = (sure.iter()).any(|&i| square == i || square == i + line.step);
            if !self.is_empty(square) || is_marked {
                continue;
            }
            for ((pole, is_full), why) in Charge::POLES
                .into_iter()
                .zip(full)
                .zip(["row/col full (+ve) [tricky]", "row/col full (-ve) [tricky]"])
            {
                if is_full && self.is_possible(square, pole) {
                    self.rule_out(square, pole, why, Some(line))?;
                    found = true;
                }
            }
        }
        Ok(found)
    }

    /// If one neutral square is missing, no domino along the line is neutral.
    #[doc(alias = "solve_nonneutral")]
    fn rule_out_neutral_dominoes(
        &mut self,
        line: Line,
        targets: &Targets,
        counts: [i32; 3],
    ) -> Found {
        let neutral = Charge::Neutral as usize;
        if targets[neutral] != Some(counts[neutral] + 1) {
            return Ok(false);
        }
        let why = "single neutral in row/col [tricky]";
        self.rule_out_neutral(line, why, |solver, i| solver.is_first_half(line, i))
    }

    /// If as many of one pole are missing as there are empty dominoes, all of
    /// them are magnets.
    #[doc(alias = "solve_countdominoes_neutral")]
    fn rule_out_neutral_if_all_needed(
        &mut self,
        line: Line,
        targets: &Targets,
        counts: [i32; 3],
    ) -> Found {
        let is_empty_domino = |&i: &usize| self.is_empty(i) && !self.is_second_half(line, i);
        let dominoes = line.squares().filter(is_empty_domino).count() as i32;
        let is_needed = |&pole: &Charge| {
            targets[pole as usize].is_some_and(|target| target - counts[pole as usize] == dominoes)
        };
        if !Charge::POLES.iter().any(is_needed) {
            return Ok(false);
        }
        self.rule_out_neutral(line, "all dominoes +/- [tricky]", |_, _| true)
    }

    /// Rules neutral out for some of the empty squares of a line.
    fn rule_out_neutral(
        &mut self,
        line: Line,
        why: &str,
        is_included: impl Fn(&Self, usize) -> bool,
    ) -> Found {
        let mut found = false;
        for square in line.squares() {
            if self.is_empty(square)
                && self.is_possible(square, Charge::Neutral)
                && is_included(self, square)
            {
                self.rule_out(square, Charge::Neutral, why, Some(line))?;
                found = true;
            }
        }
        Ok(found)
    }

    /// If as many of one pole are missing as there are dominoes that can have it
    /// in this line, those with only one square for it have it there.
    #[doc(alias = "solve_countdominoes_nonneutral")]
    fn fill_needed_dominoes(&mut self, line: Line, targets: &Targets, counts: [i32; 3]) -> Found {
        let mut found = false;
        // C doesn't start again at 0 for the negative poles, so for these the rule
        // finds less than it could. Which puzzles have which difficulty depends on
        // that.
        let mut dominoes = 0;
        for pole in Charge::POLES {
            let Some(target) = targets[pole as usize] else {
                continue;
            };
            let has_place = |&i: &usize| !self.places_in_domino(line, i, pole).is_empty();
            dominoes += line.squares().filter(has_place).count() as i32;
            if target - counts[pole as usize] != dominoes {
                continue;
            }
            for square in line.squares() {
                if let [place] = self.places_in_domino(line, square, pole)[..] {
                    let why = "all empty dominoes need +/- [tricky]";
                    self.fill(place, pole, why, Some(line))?;
                    found = true;
                }
            }
        }
        Ok(found)
    }

    /// The squares in this line where the empty domino that starts at a square can
    /// have a pole. None if another square of the line comes first in the domino.
    #[doc(alias = "solve_domino_count")]
    fn places_in_domino(&self, line: Line, square: usize, pole: Charge) -> Vec<usize> {
        if !self.is_empty(square) || self.is_second_half(line, square) {
            return Vec::new();
        }
        let next = self.is_first_half(line, square);
        let halves = [Some(square), next.then_some(square + line.step)];
        (halves.into_iter().flatten())
            .filter(|&i| self.is_possible(i, pole))
            .collect()
    }
}
