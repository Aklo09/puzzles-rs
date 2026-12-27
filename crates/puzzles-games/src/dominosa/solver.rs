//! Dominosa's solver. It starts from every place each domino could be in and
//! rules places out by the rules of a difficulty until none applies. It never
//! guesses.

use std::cmp::Ordering;
use std::fmt::Write as _;

use puzzles_core::dsf::FlipDsf;
use puzzles_core::findloop::LoopFinder;
use puzzles_core::solver_log::SolverLog;
use puzzles_core::sort::heap_sort_by;

use super::{Difficulty, Step, domino_index, dominoes};

/// The most squares with one number that are analysed as sets.
const MAX_SET: usize = 16;

/// The places in a grid where a domino can be, and which of them overlap.
#[derive(Clone, Debug)]
pub(super) struct Places {
    w: usize,
    squares: usize,
    /// The two squares of each place. First all the upright places, row by row.
    ends: Vec<[usize; 2]>,
    /// The places that share a square with each: first the first one.
    overlaps: Vec<Vec<usize>>,
}

impl Places {
    #[doc(alias = "solver_make_scratch")]
    pub(super) fn new(w: usize, h: usize) -> Self {
        let squares = w * h;
        let upright = (0..squares - w).map(|square| [square, square + w]);
        let flat = (0..squares).filter(|square| (square + 1) % w > 0);
        let ends: Vec<_> = upright
            .chain(flat.map(|square| [square, square + 1]))
            .collect();
        let at = Self::by_square(squares, &ends);
        let overlaps = ends.iter().enumerate().map(|(place, ends)| {
            let around = ends.iter().flat_map(|&square| &at[square]);
            around.copied().filter(|&other| other != place).collect()
        });
        Self {
            w,
            squares,
            overlaps: overlaps.collect(),
            ends,
        }
    }

    /// The places that cover each square.
    fn by_square(squares: usize, ends: &[[usize; 2]]) -> Vec<Vec<usize>> {
        let mut at = vec![Vec::with_capacity(4); squares];
        for (place, ends) in ends.iter().enumerate() {
            for &square in ends {
                at[square].push(place);
            }
        }
        at
    }
}

/// How far the solver got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The numbers contradict each other.
    Impossible,
    /// There is one solution.
    Solved,
    /// There may be several solutions, or it takes harder rules.
    Stuck,
}

pub(super) struct Solver<'a> {
    places: &'a Places,
    numbers: &'a [usize],
    /// The numbers on each domino, the lower one first.
    dominoes: Vec<(usize, usize)>,
    /// The domino that fits each place.
    domino_at: Vec<usize>,
    /// Whether each place is still possible.
    active: Vec<bool>,
    /// The places that are still possible for each domino. The order in this
    /// and the next one decides which rule applies first, so it is C's.
    of_domino: Vec<Vec<usize>>,
    /// Those that are still possible on each square.
    on_square: Vec<Vec<usize>>,
    /// The squares with each number.
    with_number: Vec<Vec<usize>>,
    finder: LoopFinder,
    log: &'a mut SolverLog,
}

impl<'a> Solver<'a> {
    #[doc(alias = "solver_setup_grid")]
    pub(super) fn new(places: &'a Places, numbers: &'a [usize], log: &'a mut SolverLog) -> Self {
        // A grid for numbers up to n is n + 2 wide.
        let max = places.w - 2;
        let dominoes = dominoes(max);
        let domino_at: Vec<usize> = places
            .ends
            .iter()
            .map(|&[a, b]| domino_index(numbers[a], numbers[b]))
            .collect();
        let mut of_domino = vec![Vec::new(); dominoes.len()];
        for (place, &domino) in domino_at.iter().enumerate() {
            of_domino[domino].push(place);
        }
        let mut with_number = vec![Vec::new(); max + 1];
        for (square, &number) in numbers.iter().enumerate() {
            with_number[number].push(square);
        }
        Self {
            places,
            numbers,
            dominoes,
            active: vec![true; domino_at.len()],
            domino_at,
            of_domino,
            on_square: Places::by_square(places.squares, &places.ends),
            with_number,
            finder: LoopFinder::new(),
            log,
        }
    }

    /// Applies the rules of a difficulty until none does. Also returns the
    /// hardest of them that was needed.
    #[doc(alias = "run_solver")]
    pub(super) fn run(&mut self, max: Difficulty) -> (Outcome, Difficulty) {
        let mut hardest = Difficulty::Trivial;
        self.log_places("Initial");
        while let Some(difficulty) = self.apply_easiest(max) {
            hardest = hardest.max(difficulty);
        }
        self.log_places("Final");

        let outcome = if self.of_domino.iter().any(Vec::is_empty) {
            Outcome::Impossible
        } else if self.of_domino.iter().any(|places| places.len() > 1) {
            Outcome::Stuck
        } else {
            Outcome::Solved
        };
        (outcome, hardest)
    }

    /// Applies the easiest rule that rules something out, everywhere. Returns
    /// its difficulty.
    fn apply_easiest(&mut self, max: Difficulty) -> Option<Difficulty> {
        let (squares, dominoes) = (0..self.places.squares, 0..self.dominoes.len());
        let places = 0..self.active.len();
        // Not `any`, which would stop at the first.
        let all = |done: bool, now: bool| done | now;

        if dominoes
            .clone()
            .map(|d| self.only_place(d))
            .fold(false, all)
            || squares.clone().map(|s| self.only_cover(s)).fold(false, all)
        {
            return Some(Difficulty::Trivial);
        }
        if max < Difficulty::Basic {
            return None;
        }
        if squares.map(|s| self.only_domino(s)).fold(false, all)
            || dominoes.map(|d| self.always_overlaps(d)).fold(false, all)
            || places.clone().map(|p| self.repeats(p)).fold(false, all)
            || places.map(|p| self.repeats_twice(p)).fold(false, all)
            || self.splits_oddly()
        {
            return Some(Difficulty::Basic);
        }
        if max < Difficulty::Hard {
            return None;
        }
        if self.find_sets(false) {
            return Some(Difficulty::Hard);
        }
        if max < Difficulty::Extreme {
            return None;
        }
        (self.find_sets(true) || self.follow_chains()).then_some(Difficulty::Extreme)
    }

    /// The move that shows what the solver found: lines where no domino can
    /// be, and the dominoes with one place left.
    #[doc(alias = "solution_move_string")]
    pub(super) fn steps(&self) -> Vec<Step> {
        let places = || self.places.ends.iter().zip(&self.active).enumerate();
        let lines = places()
            .filter(|(_, (_, active))| !**active)
            .map(|(_, (&[a, b], _))| Step::Line(a, b));
        let found = places()
            .filter(|&(place, (_, &active))| {
                active && self.of_domino[self.domino_at[place]].len() == 1
            })
            .map(|(_, (&[a, b], _))| Step::Domino(a, b));
        [Step::Solve]
            .into_iter()
            .chain(lines)
            .chain(found)
            .collect()
    }

    /// Whether every domino has at least two places left.
    pub(super) fn has_no_start(&self) -> bool {
        self.of_domino.iter().all(|places| places.len() > 1)
    }

    fn rule_out(&mut self, place: usize) {
        let domino = self.domino_at[place];
        if self.log.enabled() {
            let (place, domino) = (self.place_name(place), self.domino_name(domino));
            self.log.line(format_args!(
                "  ruling out placement {place} for domino {domino}"
            ));
        }
        self.active[place] = false;
        // As in C, the last place takes the free position.
        let remove = |places: &mut Vec<usize>| {
            if let Some(i) = places.iter().position(|&other| other == place) {
                places.swap_remove(i);
            }
        };
        remove(&mut self.of_domino[domino]);
        for square in self.places.ends[place] {
            remove(&mut self.on_square[square]);
        }
    }

    /// The square of a place that isn't part of another it overlaps.
    #[doc(alias = "common_square_index")]
    fn square_outside(&self, place: usize, other: usize) -> usize {
        let [a, b] = self.places.ends[place];
        if self.places.ends[other].contains(&a) {
            b
        } else {
            a
        }
    }

    /// If a domino has one place left, rules out those that overlap it.
    #[doc(alias = "deduce_domino_single_placement")]
    fn only_place(&mut self, domino: usize) -> bool {
        let [place] = self.of_domino[domino][..] else {
            return false;
        };
        let places = self.places;
        let mut changed = false;
        for &other in &places.overlaps[place] {
            if self.active[other] {
                if !changed && self.log.enabled() {
                    let (domino, place) = (self.domino_name(domino), self.place_name(place));
                    self.log
                        .line(format_args!("domino {domino} has unique placement {place}"));
                }
                changed = true;
                self.rule_out(other);
            }
        }
        changed
    }

    /// If one place is left that covers a square, rules out the others of its
    /// domino.
    #[doc(alias = "deduce_square_single_placement")]
    fn only_cover(&mut self, square: usize) -> bool {
        let [place] = self.on_square[square][..] else {
            return false;
        };
        let domino = self.domino_at[place];
        if self.of_domino[domino].len() <= 1 {
            return false;
        }
        if self.log.enabled() {
            let (square, domino) = (self.square_name(square), self.domino_name(domino));
            let place = self.place_name(place);
            self.log.line(format_args!(
                "square {square} has unique placement {place} (domino {domino})"
            ));
        }
        while let [first, second, ..] = self.of_domino[domino][..] {
            self.rule_out(if first == place { second } else { first });
        }
        true
    }

    /// If only one domino can cover a square, rules out its places elsewhere.
    #[doc(alias = "deduce_square_single_domino")]
    fn only_domino(&mut self, square: usize) -> bool {
        let on_square = &self.on_square[square];
        // With one place, `only_cover` explains it better.
        let [first, _, ..] = on_square[..] else {
            return false;
        };
        let domino = self.domino_at[first];
        if on_square.iter().any(|&p| self.domino_at[p] != domino)
            || self.of_domino[domino].len() <= on_square.len()
        {
            return false;
        }
        if self.log.enabled() {
            let (square, domino) = (self.square_name(square), self.domino_name(domino));
            self.log.line(format_args!(
                "square {square} can only contain domino {domino}"
            ));
        }
        for i in (0..self.of_domino[domino].len()).rev() {
            let place = self.of_domino[domino][i];
            if !self.places.ends[place].contains(&square) {
                self.rule_out(place);
            }
        }
        true
    }

    /// Rules out the places that overlap every place of a domino.
    #[doc(alias = "deduce_domino_must_overlap")]
    fn always_overlaps(&mut self, domino: usize) -> bool {
        let [first, ref others @ ..] = self.of_domino[domino][..] else {
            return false;
        };
        if others.is_empty() {
            return false;
        }
        let overlaps = &self.places.overlaps;
        let mut common = overlaps[first].clone();
        common.retain(|&place| {
            self.active[place] && others.iter().all(|&other| overlaps[other].contains(&place))
        });
        for &place in &common {
            if self.log.enabled() {
                let mut line = format!(
                    "placement {} of domino {} overlaps all placements of domino {}:",
                    self.place_name(place),
                    self.domino_name(self.domino_at[place]),
                    self.domino_name(domino),
                );
                self.add_names(&mut line, &self.of_domino[domino]);
                self.log.line(format_args!("{line}"));
            }
            self.rule_out(place);
        }
        !common.is_empty()
    }

    /// Rules out a place if a square next to it could then only get another
    /// copy of the same domino.
    #[doc(alias = "deduce_local_duplicate")]
    fn repeats(&mut self, place: usize) -> bool {
        if !self.active[place] {
            return false;
        }
        let places = self.places;
        let domino = self.domino_at[place];
        for &other in &places.overlaps[place] {
            if !self.active[other] {
                continue;
            }
            let square = self.square_outside(other, place);
            let mut left = self.on_square[square].iter();
            if left.all(|&p| p == other || self.domino_at[p] == domino) {
                if self.log.enabled() {
                    let (place, domino) = (self.place_name(place), self.domino_name(domino));
                    let square = self.square_name(square);
                    self.log.line(format_args!(
                        "placement {place} of domino {domino} would force another copy of \
                         {domino} in square {square}"
                    ));
                }
                self.rule_out(place);
                return true;
            }
        }
        false
    }

    /// Rules out a place if two squares next to it could then only get the
    /// same domino, one copy each.
    #[doc(alias = "deduce_local_duplicate_2")]
    fn repeats_twice(&mut self, place: usize) -> bool {
        if !self.active[place] {
            return false;
        }
        let places = self.places;
        let overlaps = &places.overlaps[place];
        for (i, &one) in overlaps.iter().enumerate() {
            if !self.active[one] {
                continue;
            }
            let one_square = self.square_outside(one, place);
            // The only domino that the square can still get.
            let mut left = self.on_square[one_square].iter().filter(|&&p| p != one);
            let Some(domino) = left.next().map(|&p| self.domino_at[p]) else {
                continue;
            };
            if left.any(|&p| self.domino_at[p] != domino) {
                continue;
            }
            for (j, &two) in overlaps.iter().enumerate() {
                if j == i || !self.active[two] {
                    continue;
                }
                let two_square = self.square_outside(two, place);
                let left = self.on_square[two_square].iter().filter(|&&p| p != two);
                let mut count = 0;
                let is_same = left
                    .inspect(|_| count += 1)
                    .all(|&p| self.domino_at[p] == domino && !places.ends[p].contains(&one_square));
                if !is_same || count == 0 {
                    continue;
                }
                if self.log.enabled() {
                    let line = format!(
                        "placement {} of domino {} would force squares {} and {} to both be \
                         domino {}",
                        self.place_name(place),
                        self.domino_name(self.domino_at[place]),
                        self.square_name(one_square),
                        self.square_name(two_square),
                        self.domino_name(domino),
                    );
                    self.log.line(format_args!("{line}"));
                }
                self.rule_out(place);
                return true;
            }
        }
        false
    }

    /// Rules out the places that would leave two separate areas with an odd
    /// number of squares.
    #[doc(alias = "deduce_parity")]
    fn splits_oddly(&mut self) -> bool {
        let ends = &self.places.ends;
        let (on_square, finder) = (&self.on_square, &mut self.finder);
        finder.run(self.places.squares, |square| {
            on_square[square]
                .iter()
                .map(move |&place| ends[place][0] + ends[place][1] - square)
        });
        let mut changed = false;
        for place in 0..self.active.len() {
            let [a, b] = ends[place];
            // Each area includes one of the domino's squares.
            if self.active[place]
                && let Some((one, two)) = self.finder.is_bridge(a, b)
                && one % 2 == 0
                && two % 2 == 0
            {
                if self.log.enabled() {
                    let domino = self.domino_name(self.domino_at[place]);
                    let place = self.place_name(place);
                    self.log.line(format_args!(
                        "placement {place} of domino {domino} would create two odd-sized areas"
                    ));
                }
                self.rule_out(place);
                changed = true;
            }
        }
        changed
    }

    /// Looks for squares with the same number that use up a set of dominoes
    /// between them, and rules those out elsewhere. With `doubles`, also if two
    /// of the squares could be covered by one domino.
    #[doc(alias = "deduce_set")]
    fn find_sets(&mut self, doubles: bool) -> bool {
        let mut changed = false;
        for number in 0..self.with_number.len() {
            if self.with_number[number].len() <= MAX_SET {
                changed |= self.find_sets_of(number, doubles);
            }
        }
        changed
    }

    /// Sets of squares and of dominoes are bit masks. A domino's bit is its
    /// number other than `number`.
    fn find_sets_of(&mut self, number: usize, doubles: bool) -> bool {
        let squares = self.with_number[number].clone();
        let count = squares.len();
        let position = |square: usize| squares.iter().position(|&other| other == square);

        // The dominoes each square can get, and the squares it could share one
        // with.
        let mut covers = [0_u32; MAX_SET];
        let mut adjacent = [0_u32; MAX_SET];
        for (i, &square) in squares.iter().enumerate() {
            for &place in &self.on_square[square] {
                let [a, b] = self.places.ends[place];
                let other = a + b - square;
                covers[i] |= 1 << self.numbers[other];
                if let Some(j) = position(other) {
                    adjacent[i] |= 1 << j;
                    adjacent[j] |= 1 << i;
                }
            }
        }

        let mut changed = false;
        let mut done = 0_u32;
        for set in 0..1_u32 << count {
            // Finding a set again with more squares would explain less.
            if set & done != 0 {
                continue;
            }
            let members = || (0..count).filter(|i| set & (1 << i) != 0);
            let found = members().fold(0, |found, i| found | covers[i]);
            let shares = members().any(|i| adjacent[i] & set != 0);
            let (set_size, found_size) = (set.count_ones(), found.count_ones());
            let Some(kind) = SetKind::new(set_size, found_size, shares, doubles) else {
                continue;
            };
            // Simpler rules find those.
            if found_size <= 1 || found_size as usize + 1 >= count {
                continue;
            }
            if kind != SetKind::DoubleOnly {
                done |= set;
            }

            let mut reported = false;
            for other in (0..count).filter(|other| found & (1 << other) != 0) {
                let domino = domino_index(number, other);
                for i in (0..self.of_domino[domino].len()).rev() {
                    let place = self.of_domino[domino][i];
                    let used = self.places.ends[place]
                        .iter()
                        .filter_map(|&square| position(square))
                        .filter(|i| set & (1 << i) != 0)
                        .count();
                    if kind.allows(other == number, used) {
                        continue;
                    }
                    if !reported {
                        reported = true;
                        done |= set;
                        self.log_set(number, &squares, set, found, kind);
                    }
                    self.rule_out(place);
                    changed = true;
                }
            }
        }
        changed
    }

    fn log_set(&mut self, number: usize, squares: &[usize], set: u32, found: u32, kind: SetKind) {
        if !self.log.enabled() {
            return;
        }
        let in_mask = |mask: u32| (0..squares.len()).filter(move |i| mask & (1 << i) != 0);
        let names: Vec<_> = in_mask(set).map(|i| self.square_name(squares[i])).collect();
        let dominoes: Vec<_> = in_mask(found)
            .map(|other| self.domino_name(domino_index(number, other)))
            .collect();
        self.log.line(format_args!(
            "squares {{{}}} can contain only dominoes {{{}}}, so rule out {}",
            names.join(","),
            dominoes.join(","),
            kind.ruled_out()
        ));
    }

    /// Follows chains of places where each forces the next, because a square
    /// has only two left.
    #[doc(alias = "deduce_forcing_chain")]
    fn follow_chains(&mut self) -> bool {
        let count = self.active.len();
        let mut links = FlipDsf::new(count);
        for places in &self.on_square {
            if let [a, b] = places[..] {
                links.union(a, b, true);
            }
        }
        // Chains that differ in the lowest bit are opposite: one is right.
        let chains: Vec<usize> = (0..count)
            .map(|place| {
                let (root, is_opposite) = links.find_with_flip(place);
                2 * root + usize::from(is_opposite)
            })
            .collect();
        self.drop_chains_with_repeats(&chains)
            || self.drop_chains_that_block(&chains) | self.use_opposite_chains(&chains)
    }

    /// All places, in some order.
    fn sorted_places(&self, compare: impl Fn(usize, usize) -> Ordering) -> Vec<usize> {
        let mut places: Vec<usize> = (0..self.active.len()).collect();
        // The order of equal ones is that of C's sort.
        heap_sort_by(&mut places, |&a, &b| compare(a, b));
        places
    }

    /// Rules out chains that contain a domino twice.
    fn drop_chains_with_repeats(&mut self, chains: &[usize]) -> bool {
        let key = |place: usize| (chains[place], self.domino_at[place]);
        let sorted = self.sorted_places(|a, b| key(a).cmp(&key(b)));
        let mut changed = false;
        for chain in sorted.chunk_by(|&a, &b| chains[a] == chains[b]) {
            let repeated = chain
                .windows(2)
                .map(|pair| (self.domino_at[pair[0]], self.domino_at[pair[1]]))
                .find(|(a, b)| a == b);
            let Some((domino, _)) = repeated else {
                continue;
            };
            if self.log.enabled() {
                let mut line = format!(
                    "domino {} occurs more than once in forced chain:",
                    self.domino_name(domino)
                );
                self.add_names(&mut line, chain);
                self.log.line(format_args!("{line}"));
            }
            for &place in chain {
                self.rule_out(place);
            }
            changed = true;
        }
        changed
    }

    /// Rules out chains that contain every domino that could cover some square
    /// elsewhere.
    fn drop_chains_that_block(&mut self, chains: &[usize]) -> bool {
        // The chains that each domino is in, in ascending order.
        let key = |place: usize| (self.domino_at[place], chains[place]);
        let mut of_domino = vec![Vec::new(); self.dominoes.len()];
        for place in self.sorted_places(|a, b| key(a).cmp(&key(b))) {
            of_domino[self.domino_at[place]].push(place);
        }

        let mut changed = false;
        for square in 0..self.places.squares {
            let on_square = &self.on_square[square];
            if on_square.len() < 2 {
                continue;
            }
            let own: Vec<usize> = on_square.iter().map(|&place| chains[place]).collect();
            let mut blocking: Option<Vec<usize>> = None;
            for &place in on_square {
                let mut with_domino: Vec<usize> = of_domino[self.domino_at[place]]
                    .iter()
                    .filter(|&&place| self.active[place])
                    .map(|&place| chains[place])
                    .filter(|chain| !own.contains(chain))
                    .collect();
                if let Some(blocking) = &blocking {
                    with_domino.retain(|chain| blocking.contains(chain));
                }
                blocking = Some(with_domino);
            }
            for chain in blocking.unwrap_or_default() {
                let places = (0..chains.len()).filter(|&place| chains[place] == chain);
                let places: Vec<usize> = places.collect();
                if self.log.enabled() {
                    let mut line = format!(
                        "all choices for square {} would be ruled out by forced chain:",
                        self.square_name(square)
                    );
                    self.add_names(&mut line, &places);
                    self.log.line(format_args!("{line}"));
                }
                for place in places {
                    self.rule_out(place);
                }
                changed = true;
            }
        }
        changed
    }

    /// If a domino has a place in both of two opposite chains, rules out its
    /// others.
    fn use_opposite_chains(&mut self, chains: &[usize]) -> bool {
        let mut changed = false;
        for domino in 0..self.dominoes.len() {
            let places = self.of_domino[domino].clone();
            if places.len() <= 2 {
                continue;
            }
            let pairs = (0..places.len()).flat_map(|j| (j + 1..places.len()).map(move |k| (j, k)));
            let mut opposite = pairs.filter(|&(j, k)| chains[places[j]] ^ chains[places[k]] == 1);
            let Some((j, k)) = opposite.next() else {
                continue;
            };
            if self.log.enabled() {
                let mut line = format!(
                    "domino {} occurs in both complementary forced chains:",
                    self.domino_name(domino)
                );
                let of_chain = |chain: usize| -> Vec<usize> {
                    let all = 0..chains.len();
                    all.filter(|&place| chains[place] == chain).collect()
                };
                self.add_names(&mut line, &of_chain(chains[places[j]]));
                line.push_str(" and");
                self.add_names(&mut line, &of_chain(chains[places[k]]));
                self.log.line(format_args!("{line}"));
            }
            for (i, &place) in places.iter().enumerate().rev() {
                if i != j && i != k {
                    self.rule_out(place);
                }
            }
            changed = true;
        }
        changed
    }

    fn log_places(&mut self, when: &str) {
        if !self.log.enabled() {
            return;
        }
        self.log.line(format_args!("{when} possible placements:"));
        for domino in 0..self.dominoes.len() {
            let mut line = format!("  {}:", self.domino_name(domino));
            self.add_names(&mut line, &self.of_domino[domino]);
            self.log.line(format_args!("{line}"));
        }
    }

    fn add_names(&self, line: &mut String, places: &[usize]) {
        for &place in places {
            let _ = write!(line, " {}", self.place_name(place));
        }
    }

    fn domino_name(&self, domino: usize) -> String {
        let (lo, hi) = self.dominoes[domino];
        format!("{hi}-{lo}")
    }

    fn square_name(&self, square: usize) -> String {
        let w = self.places.w;
        format!("({},{})", square % w, square / w)
    }

    fn place_name(&self, place: usize) -> String {
        let [a, b] = self.places.ends[place];
        let (x, y) = (a % self.places.w, a / self.places.w);
        if b == a + 1 {
            format!("({x}-{},{y})", x + 1)
        } else {
            format!("({x},{y}-{})", y + 1)
        }
    }
}

/// What follows from a set of squares and the dominoes they can get.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SetKind {
    /// Each square gets one of the dominoes.
    Exact,
    /// One domino fewer than squares, so the double covers two of them.
    DoubleUsesTwo,
    /// As many dominoes as squares, but two of them could share the double. One
    /// of them has it in any case.
    DoubleOnly,
}

impl SetKind {
    fn new(squares: u32, dominoes: u32, shares: bool, doubles: bool) -> Option<Self> {
        match (shares, doubles) {
            (false, _) if dominoes == squares => Some(Self::Exact),
            (true, true) if dominoes + 1 == squares => Some(Self::DoubleUsesTwo),
            (true, true) if dominoes == squares => Some(Self::DoubleOnly),
            _ => None,
        }
    }

    /// Whether one of the dominoes can be in a place that covers `used` of the
    /// squares.
    const fn allows(self, is_double: bool, used: usize) -> bool {
        match self {
            Self::DoubleUsesTwo if is_double => used >= 2,
            Self::DoubleOnly if !is_double => true,
            _ => used >= 1,
        }
    }

    const fn ruled_out(self) -> &'static str {
        match self {
            Self::Exact => "all of them elsewhere",
            Self::DoubleUsesTwo => {
                "all of them elsewhere (including the double if it fails to use both)"
            }
            Self::DoubleOnly => "the double elsewhere",
        }
    }
}
