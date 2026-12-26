//! Map's generator: a random map, coloured at random, of which as few regions
//! keep their colour as the solver needs.

use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::graph::Graph;
use super::solver::{Solution, solve};
use super::{COLOURS, Colour, Colouring, Difficulty, Params};

/// A generated puzzle.
pub(super) struct Generated {
    /// The region of each square, row by row.
    pub(super) map: Vec<usize>,
    /// The colours that are given.
    pub(super) clues: Colouring,
    /// The colour of every region.
    pub(super) solution: Vec<Colour>,
}

/// Makes a puzzle.
// C: map.c, new_game_desc()
pub(super) fn generate(params: &Params, rng: &mut RandomState) -> Generated {
    let (w, h, n) = (
        params.w as usize,
        params.h as usize,
        params.regions as usize,
    );
    // A puzzle must not be solvable with less than the difficulty asked for.
    // Some sizes hardly ever give one that needs it. For those any puzzle will
    // do in the end that isn't solved already.
    let mut wanted = params.difficulty;
    let mut tries = 50;
    loop {
        let map = random_map(w, h, n, rng);
        let graph = Graph::new(w, n, &map);
        let solution = colour(&graph, rng);

        let mut clues: Colouring = solution.iter().copied().map(Some).collect();
        let mut left = [0; COLOURS];
        for &colour in &solution {
            left[usize::from(colour)] += 1;
        }
        let mut order: Vec<_> = (0..n).collect();
        rng.shuffle(&mut order);
        for region in order {
            let colour = solution[region];
            // One region of every colour stays, to drag the colour from.
            if left[usize::from(colour)] == 1 {
                continue;
            }
            clues[region] = None;
            if is_solvable(&graph, &clues, Some(params.difficulty)) {
                left[usize::from(colour)] -= 1;
            } else {
                clues[region] = Some(colour);
            }
        }

        if !is_solvable(&graph, &clues, wanted.easier()) {
            return Generated {
                map,
                clues,
                solution,
            };
        }
        if wanted > Difficulty::Easy && (n < 9 || n > 2 * w * h / 3) {
            if tries <= 0 {
                wanted = Difficulty::Easy;
            }
            tries -= 1;
        }
    }
}

fn is_solvable(graph: &Graph, clues: &Colouring, difficulty: Option<Difficulty>) -> bool {
    let solution = solve(graph, clues, difficulty, &mut SolverLog::quiet());
    matches!(solution, Solution::Unique(_))
}

/// How often each of a list of things occurs, to pick one at random (a Fenwick
/// tree, which keeps changes and searches fast).
struct Frequencies {
    /// Entry `i` (from 1) is the sum of the last `i & -i` counts before it.
    sums: Vec<u32>,
    counts: Vec<u32>,
    total: u32,
}

impl Frequencies {
    #[doc(alias = "cf_init")]
    fn new(len: usize) -> Self {
        Self {
            sums: vec![0; len + 1],
            counts: vec![0; len],
            total: 0,
        }
    }

    /// Sets how often a thing occurs.
    #[doc(alias = "cf_add")]
    fn set(&mut self, index: usize, count: u32) {
        let old = std::mem::replace(&mut self.counts[index], count);
        self.total = self.total - old + count;
        let mut i = index + 1;
        while let Some(sum) = self.sums.get_mut(i) {
            *sum = *sum - old + count;
            i += i.isolate_lowest_one();
        }
    }

    /// With all occurrences in a row, the thing at a position below `total`,
    /// and which of its own occurrences that is.
    #[doc(alias("cf_whichsym", "cf_clookup"))]
    fn pick(&self, mut position: u32) -> (usize, u32) {
        let mut index = 0;
        let mut step = self.sums.len().next_power_of_two();
        while step > 0 {
            if let Some(&sum) = self.sums.get(index + step)
                && sum <= position
            {
                index += step;
                position -= sum;
            }
            step /= 2;
        }
        (index, position)
    }
}

/// The regions that can grow into an empty square without getting a hole, in
/// ascending order, each with its weight for the random choice: the more it
/// shortens the region's outline, the larger.
#[doc(alias = "extend_options")]
fn growths(
    w: usize,
    h: usize,
    map: &[Option<usize>],
    square: usize,
) -> impl Iterator<Item = (usize, u32)> + use<> {
    // Around the square, starting above it. The even ones share a side with it.
    const AROUND: [(isize, isize); 8] = [
        (0, -1),
        (1, -1),
        (1, 0),
        (1, 1),
        (0, 1),
        (-1, 1),
        (-1, 0),
        (-1, -1),
    ];
    let around = AROUND.map(|(dx, dy)| {
        let x = (square % w).checked_add_signed(dx).filter(|&x| x < w)?;
        let y = (square / w).checked_add_signed(dy).filter(|&y| y < h)?;
        map[y * w + x]
    });
    let mut beside = [around[0], around[2], around[4], around[6]];
    if map[square].is_some() {
        beside = [None; 4];
    }
    beside.sort_unstable();
    let regions = (0..4).filter_map(move |i| {
        let region = beside[i]?;
        (i == 0 || beside[i - 1] != beside[i]).then_some(region)
    });
    regions.filter_map(move |region| {
        let is_region = |i: usize| around[i % 8] == Some(region);
        // Apart from each other, two pieces would enclose something.
        let pieces = (0..8)
            .filter(|&i| is_region(i) && !is_region(i + 1))
            .count();
        let sides = beside.iter().filter(|&&r| r == Some(region)).count();
        let weight = match sides {
            1 => 2,
            2 => 3,
            _ => 4,
        };
        (pieces <= 1).then_some((region, weight))
    })
}

/// Divides a grid into `n` regions at random, numbered in the order in which
/// their first squares come.
#[doc(alias = "genmap")]
fn random_map(w: usize, h: usize, n: usize, rng: &mut RandomState) -> Vec<usize> {
    let squares = w * h;
    let mut map = vec![None; squares];
    let mut free: Vec<_> = (0..squares).collect();
    for region in 0..n {
        let seed = rng.upto(free.len() as u32) as usize;
        map[free.swap_remove(seed)] = Some(region);
    }

    let weight = |map: &[Option<usize>], square| growths(w, h, map, square).map(|(_, w)| w).sum();
    let mut weights = Frequencies::new(squares);
    for square in 0..squares {
        weights.set(square, weight(&map, square));
    }
    while weights.total > 0 {
        let (square, mut position) = weights.pick(rng.upto(weights.total));
        let mut chosen = None;
        for (region, weight) in growths(w, h, &map, square) {
            if position < weight {
                chosen = Some(region);
                break;
            }
            position -= weight;
        }
        map[square] = chosen;

        let (x, y) = (square % w, square / w);
        for y in y.saturating_sub(1)..(y + 2).min(h) {
            for x in x.saturating_sub(1)..(x + 2).min(w) {
                weights.set(y * w + x, weight(&map, y * w + x));
            }
        }
    }

    let mut numbers = vec![None; n];
    let mut next = 0;
    map.into_iter()
        .map(|region| {
            // Every square has a region by now: C asserts it.
            let number = &mut numbers[region.unwrap_or(0)];
            *number.get_or_insert_with(|| {
                next += 1;
                next - 1
            })
        })
        .collect()
}

/// Which colours the neighbours of a region have.
#[derive(Clone, Copy)]
struct Around {
    /// The number of neighbours with each colour.
    with: [usize; COLOURS],
}

impl Around {
    fn free(&self) -> impl Iterator<Item = Colour> + use<'_> {
        (0..)
            .zip(&self.with)
            .filter(|(_, n)| **n == 0)
            .map(|(c, _)| c)
    }
}

/// A region being coloured, and the colours that weren't tried yet. The last is
/// next.
struct Attempt {
    region: usize,
    colours: Vec<Colour>,
}

/// Colours a map at random so that no two regions that touch have the same
/// colour.
///
/// C does it by recursion. Here the regions coloured so far are on a stack.
#[doc(alias("fourcolour", "fourcolour_recurse"))]
fn colour(graph: &Graph, rng: &mut RandomState) -> Vec<Colour> {
    let n = graph.regions();
    let mut colouring: Colouring = vec![None; n];
    let mut around = vec![Around { with: [0; COLOURS] }; n];
    let mut attempts: Vec<Attempt> = Vec::new();

    while let Some(region) = most_constrained(&colouring, &around, rng) {
        let mut colours: Vec<_> = around[region].free().collect();
        rng.shuffle(&mut colours);
        attempts.push(Attempt { region, colours });

        while let Some(Attempt { region, colours }) = attempts.last_mut() {
            if let Some(old) = colouring[*region].take() {
                for &next in graph.neighbours(*region) {
                    around[next].with[usize::from(old)] -= 1;
                }
            }
            if let Some(colour) = colours.pop() {
                colouring[*region] = Some(colour);
                for &next in graph.neighbours(*region) {
                    around[next].with[usize::from(colour)] += 1;
                }
                break;
            }
            attempts.pop();
        }
        if attempts.is_empty() {
            // The four colour theorem says that this can't happen.
            break;
        }
    }
    colouring
        .into_iter()
        .map(Option::unwrap_or_default)
        .collect()
}

/// One of the regions without a colour that have the fewest to choose from, at
/// random. `None` if every region has a colour.
fn most_constrained(
    colouring: &Colouring,
    around: &[Around],
    rng: &mut RandomState,
) -> Option<usize> {
    let free = |region: usize| around[region].free().count();
    let open = || (0..colouring.len()).filter(|&region| colouring[region].is_none());
    let fewest = open().map(free).min()?;
    let candidates: Vec<_> = open().filter(|&region| free(region) == fewest).collect();
    Some(candidates[rng.upto(candidates.len() as u32) as usize])
}
