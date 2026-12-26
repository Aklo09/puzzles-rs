//! Map's solver. It rules out colours until every region has only one left, and
//! at the highest difficulty also tries colours.

use puzzles_core::solver_log::SolverLog;

use super::graph::Graph;
use super::{COLOURS, Colour, Colouring, Difficulty};

/// What the solver found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Solution {
    /// The given colours contradict each other.
    Impossible,
    /// The colour of every region.
    Unique(Colouring),
    /// There is more than one solution, or it takes a higher difficulty to find
    /// the only one.
    Unknown,
}

impl Solution {
    /// How the log says it.
    const fn count(&self) -> &'static str {
        match self {
            Self::Impossible => "no solutions",
            Self::Unique(_) => "one solution",
            Self::Unknown => "multiple solutions",
        }
    }
}

/// A set of colours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Colours(u8);

impl Colours {
    const ALL: Self = Self((1 << COLOURS) - 1);

    const fn one(colour: Colour) -> Self {
        Self(1 << colour)
    }

    const fn len(self) -> u32 {
        self.0.count_ones()
    }

    const fn contains(self, colour: Colour) -> bool {
        self.0 & (1 << colour) != 0
    }

    const fn overlaps(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    const fn and(self, other: Self) -> Self {
        Self(self.0 & other.0)
    }

    const fn without(self, other: Self) -> Self {
        Self(self.0 & !other.0)
    }

    /// The lowest colour.
    const fn first(self) -> Option<Colour> {
        if self.0 == 0 {
            None
        } else {
            Some(self.0.trailing_zeros() as Colour)
        }
    }

    /// Removes the lowest colour and returns it.
    const fn pop(&mut self) -> Option<Colour> {
        let first = self.first();
        if let Some(colour) = first {
            *self = self.without(Self::one(colour));
        }
        first
    }
}

/// C's letters for the colours, such as `R,G`.
impl std::fmt::Display for Colours {
    #[doc(alias = "colourset")]
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut rest = *self;
        let mut separator = "";
        while let Some(colour) = rest.pop() {
            write!(f, "{separator}{}", letter(colour))?;
            separator = ",";
        }
        Ok(())
    }
}

#[doc(alias = "colnames")]
const fn letter(colour: Colour) -> char {
    ['R', 'Y', 'G', 'B'][colour as usize]
}

/// A log that indents like C, by two spaces for each colour being tried.
struct Report<'a> {
    log: &'a mut SolverLog,
    depth: usize,
}

impl Report<'_> {
    fn line(&mut self, args: std::fmt::Arguments<'_>) {
        if self.log.enabled() {
            let indent = 2 * self.depth;
            self.log.line(format_args!("{:indent$}{args}", ""));
        }
    }
}

/// Solves a puzzle with what a difficulty allows. Without one, it only checks
/// whether every region has a colour already.
#[doc(alias = "map_solver")]
pub(super) fn solve(
    graph: &Graph,
    clues: &Colouring,
    difficulty: Option<Difficulty>,
    log: &mut SolverLog,
) -> Solution {
    let log = &mut Report { log, depth: 0 };
    let mut board = Board {
        colouring: vec![None; clues.len()],
        possible: vec![Colours::ALL; clues.len()],
    };
    for (region, clue) in clues.iter().enumerate() {
        if let Some(clue) = *clue
            && !board.place(graph, region, clue, "initial clue:", log)
        {
            log.line(format_args!("initial clue set is inconsistent"));
            return Solution::Impossible;
        }
    }
    let mut solver = Solver {
        graph,
        difficulty,
        queue: Vec::new(),
        forced: Vec::new(),
        before: Vec::new(),
    };
    solver.solve(board, log)
}

/// The colours found, and those that regions can still have.
#[derive(Clone, Debug)]
struct Board {
    colouring: Colouring,
    possible: Vec<Colours>,
}

impl Board {
    /// Colours a region and rules the colour out next to it. Returns `false` if
    /// the region can't have the colour.
    #[doc(alias = "place_colour")]
    fn place(
        &mut self,
        graph: &Graph,
        region: usize,
        colour: Colour,
        verb: &str,
        log: &mut Report<'_>,
    ) -> bool {
        let name = letter(colour);
        if !self.possible[region].contains(colour) {
            log.line(format_args!("cannot place {name} in region {region}"));
            return false;
        }
        log.line(format_args!("{verb} {name} in region {region}"));
        self.possible[region] = Colours::one(colour);
        self.colouring[region] = Some(colour);
        for &next in graph.neighbours(region) {
            if self.possible[next].contains(colour) {
                log.line(format_args!("  ruling out {name} in region {next}"));
                self.possible[next] = self.possible[next].without(Colours::one(colour));
            }
        }
        true
    }

    /// The regions without a colour.
    fn open(&self) -> impl Iterator<Item = usize> + '_ {
        (0..self.colouring.len()).filter(|&region| self.colouring[region].is_none())
    }
}

/// A region whose colours are tried one after another.
struct Guess {
    before: Board,
    region: usize,
    /// The colour being tried.
    colour: Colour,
    /// Those to try next.
    rest: Colours,
    /// The solution that another colour led to.
    found: Option<Colouring>,
}

struct Solver<'a> {
    graph: &'a Graph,
    difficulty: Option<Difficulty>,
    /// The regions reached by the forcing chains being followed.
    #[doc(alias = "bfsqueue")]
    queue: Vec<usize>,
    /// For each region, the colours the chain leaves it, or `None` if it hasn't
    /// reached it.
    #[doc(alias = "bfscolour")]
    forced: Vec<Option<Colours>>,
    /// The region before it on the chain, for the log.
    #[doc(alias = "bfsprev")]
    before: Vec<Option<usize>>,
}

impl Solver<'_> {
    /// Solves a board. C tries colours by recursion; here the guesses are on a
    /// stack.
    fn solve(&mut self, mut board: Board, log: &mut Report<'_>) -> Solution {
        let mut guesses: Vec<Guess> = Vec::new();
        loop {
            let mut result = match self.deduce(&mut board, log) {
                Deduced::Impossible => Solution::Impossible,
                Deduced::Solved => {
                    log.line(format_args!("one solution found"));
                    Solution::Unique(board.colouring.clone())
                }
                Deduced::Stuck(_) if self.difficulty < Some(Difficulty::Recurse) => {
                    log.line(format_args!("unable to proceed further without recursion"));
                    return Solution::Unknown;
                }
                Deduced::Stuck(region) => {
                    log.line(format_args!("recursing on region {region}"));
                    let mut rest = board.possible[region];
                    // A region without a colour has some left.
                    let Some(colour) = rest.pop() else {
                        return Solution::Impossible;
                    };
                    guesses.push(Guess {
                        before: board.clone(),
                        region,
                        colour,
                        rest,
                        found: None,
                    });
                    log.depth = guesses.len();
                    board.place(self.graph, region, colour, "trying", log);
                    continue;
                }
            };

            // Back to the last guess that has a colour left.
            loop {
                let depth = guesses.len();
                let Some(guess) = guesses.last_mut() else {
                    return result;
                };
                log.depth = depth - 1;
                log.line(format_args!(
                    "retracting {} in region {}; found {}",
                    letter(guess.colour),
                    guess.region,
                    result.count()
                ));
                result = match (result, guess.found.take()) {
                    (Solution::Unknown, _) | (Solution::Unique(_), Some(_)) => Solution::Unknown,
                    (Solution::Unique(colouring), None)
                    | (Solution::Impossible, Some(colouring)) => Solution::Unique(colouring),
                    (Solution::Impossible, None) => Solution::Impossible,
                };
                if result != Solution::Unknown
                    && let Some(colour) = guess.rest.pop()
                {
                    if let Solution::Unique(colouring) = result {
                        guess.found = Some(colouring);
                    }
                    guess.colour = colour;
                    board = guess.before.clone();
                    log.depth = depth;
                    board.place(self.graph, guess.region, colour, "trying", log);
                    break;
                }
                guesses.pop();
                if guesses.is_empty() {
                    log.line(format_args!("{} found", result.count()));
                }
            }
        }
    }

    /// Applies the rules, the easiest first, until none applies.
    fn deduce(&mut self, board: &mut Board, log: &mut Report<'_>) -> Deduced {
        loop {
            let mut changed = false;
            if self.difficulty >= Some(Difficulty::Easy) {
                match self.fill_forced(board, log) {
                    Some(filled) => changed = filled,
                    None => return Deduced::Impossible,
                }
            }
            if !changed && self.difficulty >= Some(Difficulty::Normal) {
                changed = self.use_pairs(board, log);
            }
            if !changed && self.difficulty >= Some(Difficulty::Hard) {
                changed = self.follow_chains(board, log);
            }
            if !changed {
                break;
            }
        }
        // The first of the regions with the fewest colours left.
        match board
            .open()
            .min_by_key(|&region| board.possible[region].len())
        {
            Some(region) => Deduced::Stuck(region),
            None => Deduced::Solved,
        }
    }

    /// Colours the regions that have only one possible colour. Returns whether
    /// there were any, or `None` if a region has none left.
    fn fill_forced(&self, board: &mut Board, log: &mut Report<'_>) -> Option<bool> {
        let mut changed = false;
        for region in 0..board.colouring.len() {
            if board.colouring[region].is_some() {
                continue;
            }
            let possible = board.possible[region];
            let Some(colour) = possible.first() else {
                log.line(format_args!("region {region} has no possible colours left"));
                return None;
            };
            if possible.len() == 1 {
                board.place(self.graph, region, colour, "placing", log);
                changed = true;
            }
        }
        Some(changed)
    }

    /// Two regions that touch and have the same two possible colours use both,
    /// so that no region next to both can have either.
    fn use_pairs(&self, board: &mut Board, log: &mut Report<'_>) -> bool {
        let mut changed = false;
        for (a, b) in self.graph.pairs() {
            let pair = board.possible[a];
            if a > b
                || board.colouring[a].is_some()
                || board.colouring[b].is_some()
                || pair != board.possible[b]
                || pair.len() != 2
            {
                continue;
            }
            let mut logged = false;
            for &next in self.graph.neighbours(a) {
                let shared = board.possible[next].and(pair);
                if self.graph.touches(next, b) && shared.len() > 0 {
                    if !logged {
                        log.line(format_args!(
                            "adjacent regions {a},{b} share colours {pair}"
                        ));
                        logged = true;
                    }
                    log.line(format_args!("  ruling out {shared} in region {next}"));
                    board.possible[next] = board.possible[next].without(pair);
                    changed = true;
                }
            }
        }
        changed
    }

    /// Follows chains of regions with two possible colours each, where the
    /// colour of one forces that of the next. If a region without some colour
    /// forces another to have it, then one of the two has it, and no region
    /// next to both can.
    fn follow_chains(&mut self, board: &mut Board, log: &mut Report<'_>) -> bool {
        let mut changed = false;
        for start in 0..board.colouring.len() {
            if board.colouring[start].is_some() || board.possible[start].len() != 2 {
                continue;
            }
            for colour in 0..COLOURS as Colour {
                // This can change while the first colour's chains are followed.
                if board.possible[start].contains(colour) {
                    changed |= self.follow_chain(board, start, Colours::one(colour), log);
                }
            }
        }
        changed
    }

    /// Follows the chains from a region if it doesn't have a colour.
    fn follow_chain(
        &mut self,
        board: &mut Board,
        start: usize,
        excluded: Colours,
        log: &mut Report<'_>,
    ) -> bool {
        let regions = board.colouring.len();
        let mut changed = false;
        self.queue.clear();
        self.queue.push(start);
        self.forced.clear();
        self.forced.resize(regions, None);
        self.forced[start] = Some(board.possible[start].without(excluded));
        self.before.clear();
        self.before.resize(regions, None);

        let mut head = 0;
        while let Some(&region) = self.queue.get(head) {
            head += 1;
            let Some(current) = self.forced[region] else {
                continue;
            };
            for &next in self.graph.neighbours(region) {
                if self.forced[next].is_none()
                    && board.colouring[next].is_none()
                    && board.possible[next].len() == 2
                    && board.possible[next].overlaps(current)
                {
                    self.queue.push(next);
                    self.forced[next] = Some(board.possible[next].without(current));
                    self.before[next] = Some(region);
                }
                if current == excluded
                    && self.graph.touches(next, start)
                    && board.possible[next].overlaps(current)
                {
                    if log.log.enabled() {
                        let chain = std::iter::successors(Some(region), |&r| self.before[r]);
                        let chain: Vec<_> = chain.map(|r| r.to_string()).collect();
                        let chain = chain.join("-");
                        log.line(format_args!("forcing chain, colour {excluded}, {chain}"));
                        log.line(format_args!("  ruling out {excluded} in region {next}"));
                    }
                    board.possible[next] = board.possible[next].without(excluded);
                    changed = true;
                }
            }
        }
        changed
    }
}

/// How far the rules got.
enum Deduced {
    Impossible,
    Solved,
    /// Not solved. This region has the fewest colours left.
    Stuck(usize),
}
