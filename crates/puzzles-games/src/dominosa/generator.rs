//! Dominosa's generator. It lays the dominoes at random, puts numbers on them,
//! and starts again until the solver needs the right difficulty.

use puzzles_core::laydomino::domino_layout;
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::solver::{Outcome, Places, Solver};
use super::{Difficulty, domino_index, dominoes};

/// The numbers in the squares, and for each square the other one of its domino.
pub(super) struct Puzzle {
    pub numbers: Vec<usize>,
    pub layout: Vec<usize>,
}

/// Generates a puzzle with numbers up to `n`.
#[doc(alias = "new_game_desc")]
pub(super) fn generate(n: usize, difficulty: Difficulty, rng: &mut RandomState) -> Puzzle {
    // Small grids have no harder puzzles.
    let difficulty = match (difficulty, n) {
        (Difficulty::Ambiguous, _) => difficulty,
        (_, 1) => Difficulty::Trivial,
        (_, 2) => difficulty.min(Difficulty::Basic),
        _ => difficulty,
    };
    let places = Places::new(n + 2, n + 1);
    let mut log = SolverLog::quiet();
    loop {
        let mut draft = Draft::new(n, rng);
        let is_numbered = match difficulty {
            Difficulty::Ambiguous => {
                draft.number_freely(rng);
                true
            }
            Difficulty::Trivial | Difficulty::Basic => draft.number_uniquely(rng),
            Difficulty::Hard | Difficulty::Extreme => draft.number_deceptively(rng),
        };
        if !is_numbered {
            continue;
        }
        let numbers: Vec<usize> = draft.numbers.iter().flatten().copied().collect();
        if difficulty != Difficulty::Ambiguous {
            if difficulty >= Difficulty::Hard {
                // The basic rules shouldn't find a single domino.
                let mut solver = Solver::new(&places, &numbers, &mut log);
                let (outcome, _) = solver.run(Difficulty::Basic);
                if outcome != Outcome::Stuck || !solver.has_no_start() {
                    continue;
                }
            }
            let (outcome, hardest) = Solver::new(&places, &numbers, &mut log).run(difficulty);
            if outcome == Outcome::Stuck || hardest < difficulty {
                continue;
            }
        }
        return Puzzle {
            numbers,
            layout: draft.layout,
        };
    }
}

/// A layout of dominoes that is getting its numbers.
struct Draft {
    n: usize,
    w: usize,
    h: usize,
    /// For each square, the other one of its domino.
    layout: Vec<usize>,
    /// The squares of each domino in the layout.
    #[doc(alias = "locs")]
    slots: Vec<[usize; 2]>,
    /// The numbers on each domino of the set, the lower one first.
    #[doc(alias = "vals")]
    dominoes: Vec<(usize, usize)>,
    numbers: Vec<Option<usize>>,
}

impl Draft {
    #[doc(alias = "alloc_make_layout")]
    fn new(n: usize, rng: &mut RandomState) -> Self {
        let (w, h) = (n + 2, n + 1);
        let layout = domino_layout(w, h, rng);
        let slots = layout
            .iter()
            .enumerate()
            .filter(|&(square, &other)| other > square)
            .map(|(square, &other)| [square, other])
            .collect();
        Self {
            n,
            w,
            h,
            layout,
            slots,
            dominoes: dominoes(n),
            numbers: vec![None; w * h],
        }
    }

    /// Puts a domino into a slot, with the lower number at one end.
    fn place(&mut self, domino: usize, slot: usize, low_end: usize) {
        let (lo, hi) = self.dominoes[domino];
        let slot = self.slots[slot];
        self.numbers[slot[low_end]] = Some(lo);
        self.numbers[slot[1 - low_end]] = Some(hi);
    }

    fn shuffled(count: usize, rng: &mut RandomState) -> Vec<usize> {
        let mut items: Vec<usize> = (0..count).collect();
        rng.shuffle(&mut items);
        items
    }

    /// Numbers the dominoes at random.
    #[doc(alias = "alloc_trivial")]
    fn number_freely(&mut self, rng: &mut RandomState) {
        for (slot, domino) in Self::shuffled(self.dominoes.len(), rng)
            .into_iter()
            .enumerate()
        {
            let low_end = rng.upto(2) as usize;
            self.place(domino, slot, low_end);
        }
    }

    /// The square on one side of a domino's first square and the one beside its
    /// second, if those are a domino too. Which side depends on the order.
    #[doc(alias = "alloc_find_neighbour")]
    fn beside(&self, first: usize, second: usize) -> Option<(usize, usize)> {
        let (w, h) = (self.w as i32, self.h as i32);
        let at = |square: usize| (square as i32 % w, square as i32 / w);
        let ((x0, y0), (x1, y1)) = (at(first), at(second));
        let (dx, dy) = (x1 - x0, y1 - y0);
        let (x0, y0, x1, y1) = (x0 + dy, y0 - dx, x1 + dy, y1 - dx);
        // As in C, the second one can't be in the first row or column.
        let is_inside = (0..w).contains(&x0)
            && (0..h).contains(&y0)
            && (1..w).contains(&x1)
            && (1..h).contains(&y1);
        if !is_inside {
            return None;
        }
        let (first, second) = ((y0 * w + x0) as usize, (y1 * w + x1) as usize);
        (self.layout[first] == second).then_some((first, second))
    }

    /// Whether a domino would have a number diagonally opposite the same number
    /// on the one beside it. The two could then be laid the other way too.
    fn is_ambiguous(&self, domino: usize, slot: usize, low_end: usize) -> bool {
        let (lo, hi) = self.dominoes[domino];
        let slot = self.slots[slot];
        self.beside(slot[low_end], slot[1 - low_end])
            .is_some_and(|(a, b)| self.numbers[a] == Some(hi) || self.numbers[b] == Some(lo))
    }

    /// Numbers the dominoes at random, but without the commonest reason for a
    /// second solution. Returns `false` if that fails.
    #[doc(alias = "alloc_try_unique")]
    fn number_uniquely(&mut self, rng: &mut RandomState) -> bool {
        let dominoes = Self::shuffled(self.dominoes.len(), rng);
        let slots = Self::shuffled(self.dominoes.len(), rng);
        for (domino, slot) in dominoes.into_iter().zip(slots) {
            let low_end = match [0, 1].map(|end| !self.is_ambiguous(domino, slot, end)) {
                [false, false] => return false,
                [true, true] => rng.upto(2) as usize,
                [true, false] => 0,
                [false, true] => 1,
            };
            self.place(domino, slot, low_end);
        }
        true
    }

    /// The squares above, below and beside a square.
    fn around(&self, square: usize) -> impl Iterator<Item = usize> + use<> {
        let (w, x, y) = (self.w, square % self.w, square / self.w);
        [
            (x + 1 < w).then_some(square + 1),
            (y + 1 < self.h).then_some(square + w),
            (x > 0).then(|| square - 1),
            (y > 0).then(|| square - w),
        ]
        .into_iter()
        .flatten()
    }

    /// Numbers the dominoes so that each could also be in a wrong place.
    /// Returns `false` if that fails.
    #[doc(alias = "alloc_try_hard")]
    fn number_deceptively(&mut self, rng: &mut RandomState) -> bool {
        let slots = Self::shuffled(self.dominoes.len(), rng);

        // The doubles come first, so that every number is there. C shuffles
        // them and then takes them in order.
        Self::shuffled(self.n + 1, rng);
        for (number, &slot) in (0..=self.n).zip(&slots) {
            self.numbers[self.slots[slot][0]] = Some(number);
            self.numbers[self.slots[slot][1]] = Some(number);
        }

        // Which dominoes have a wrong place.
        let mut is_elsewhere = vec![false; self.dominoes.len()];
        for square in 0..self.numbers.len() {
            for other in self.around(square) {
                if let (Some(a), Some(b)) = (self.numbers[square], self.numbers[other])
                    && self.layout[square] != other
                {
                    is_elsewhere[domino_index(a, b)] = true;
                }
            }
        }

        let mut left: Vec<usize> = (0..=self.n)
            .flat_map(|hi| (0..hi).map(move |lo| domino_index(hi, lo)))
            .collect();
        rng.shuffle(&mut left);
        while !left.is_empty() {
            let before = left.len();
            left.retain(|&domino| {
                let place = self.find_deceptive_place(domino, &slots, &is_elsewhere, rng);
                let Some((slot, low_end)) = place else {
                    return true;
                };
                self.place(domino, slot, low_end);
                let ends = self.slots[slot];
                for (square, own) in [(ends[0], ends[1]), (ends[1], ends[0])] {
                    for other in self.around(square).filter(|&other| other != own) {
                        if let (Some(a), Some(b)) = (self.numbers[square], self.numbers[other]) {
                            is_elsewhere[domino_index(a, b)] = true;
                        }
                    }
                }
                false
            });
            if left.len() == before {
                break;
            }
        }
        left.is_empty() && is_elsewhere.into_iter().all(|is_elsewhere| is_elsewhere)
    }

    /// A slot for a domino, and the end for its lower number, where it gives
    /// another domino its first wrong place, if any still needs one.
    fn find_deceptive_place(
        &self,
        domino: usize,
        slots: &[usize],
        is_elsewhere: &[bool],
        rng: &mut RandomState,
    ) -> Option<(usize, usize)> {
        let (lo, hi) = self.dominoes[domino];
        let is_done = is_elsewhere.iter().all(|&is_elsewhere| is_elsewhere);
        for &slot in slots {
            let ends = self.slots[slot];
            if self.numbers[ends[0]].is_some() {
                continue;
            }
            let flip = rng.upto(2) as usize;
            for low_end in [flip, 1 - flip] {
                // As in C, this doesn't try the other way round.
                if self.is_ambiguous(domino, slot, low_end) {
                    break;
                }
                let helps = [(ends[low_end], lo), (ends[1 - low_end], hi)]
                    .into_iter()
                    .any(|(square, number)| {
                        self.around(square)
                            .filter_map(|other| self.numbers[other])
                            .any(|other| !is_elsewhere[domino_index(number, other)])
                    });
                if is_done || helps {
                    return Some((slot, low_end));
                }
            }
        }
        None
    }
}
