//! Making puzzles.

use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::Params;
use super::board::{Dot, Kind, Point, Puzzle, Size};
use super::solver::{Outcome, Solver};

/// How many grids to make before the solver sees the one with the most corners.
/// This makes wiggly regions likely without promising them to the player.
#[doc(alias = "GENERATE_TRIES")]
const TRIES: usize = 10;

/// A puzzle and its solution.
pub(super) struct Generated {
    pub puzzle: Puzzle,
    /// Whether there is a line, by point.
    pub lines: Vec<bool>,
    /// The dot that each square belongs to, by point.
    pub homes: Vec<Option<Point>>,
}

/// Generates a puzzle of the given difficulty. This doesn't end if there are none
/// of this size, as in C.
#[doc(alias = "new_game_desc")]
pub(super) fn generate(params: &Params, rng: &mut RandomState) -> Generated {
    let size = params.size();
    let mut draft = Draft::new(size);
    loop {
        // C keeps the first of the most wiggly grids.
        let mut best: Option<(usize, Draft)> = None;
        for _ in 0..TRIES {
            loop {
                draft.fill(rng);
                if draft.dots().count() != 1 {
                    break;
                }
            }
            let wiggles = draft.wiggles();
            if best.as_ref().is_none_or(|&(most, _)| wiggles > most) {
                best = Some((wiggles, draft.clone()));
            }
        }
        let Some((_, best)) = best else { continue };

        let dots: Vec<_> = best.dots().map(|at| (at, Dot::White)).collect();
        let puzzle = Puzzle::new(size, &dots);
        let mut log = SolverLog::quiet();
        let homes = vec![None; size.points()];
        let mut solver = Solver::new(&puzzle, size.border_lines(), homes, &mut log);
        if solver.solve(params.difficulty) == Outcome::Solved(params.difficulty) {
            return Generated {
                lines: best.lines(),
                homes: best.homes,
                puzzle,
            };
        }
    }
}

/// A grid that is being filled with regions around dots.
#[derive(Clone)]
struct Draft {
    size: Size,
    /// By point.
    has_dot: Vec<bool>,
    /// How many squares belong to each dot, by point. Out of date where there is
    /// no dot.
    #[doc(alias = "nassoc")]
    counts: Vec<i32>,
    /// The dot that each square belongs to, by point.
    homes: Vec<Option<Point>>,
}

impl Draft {
    fn new(size: Size) -> Self {
        Self {
            size,
            has_dot: vec![false; size.points()],
            counts: vec![0; size.points()],
            homes: vec![None; size.points()],
        }
    }

    fn home(&self, square: Point) -> Option<Point> {
        self.homes[self.size.index(square)]
    }

    /// Row by row.
    fn dots(&self) -> impl Iterator<Item = Point> {
        let dots = self.has_dot.iter().enumerate();
        dots.filter(|&(_, &has_dot)| has_dot)
            .map(|(i, _)| self.size.point(i))
    }

    fn add_dot(&mut self, at: Point) {
        let index = self.size.index(at);
        self.has_dot[index] = true;
        self.counts[index] = 0;
    }

    /// Gives a square to a dot, and takes it from the one it belonged to.
    #[doc(alias("add_assoc", "remove_assoc"))]
    fn assign(&mut self, square: Point, dot: Point) {
        let home = self.homes[self.size.index(square)].replace(dot);
        if let Some(home) = home {
            self.counts[self.size.index(home)] -= 1;
        }
        self.counts[self.size.index(dot)] += 1;
    }

    /// Makes a new grid, where every square belongs to a dot.
    #[doc(alias("clear_game", "generate_pass"))]
    fn fill(&mut self, rng: &mut RandomState) {
        self.has_dot.fill(false);
        self.homes.fill(None);
        let mut order: Vec<usize> = (0..self.size.points()).collect();
        rng.shuffle(&mut order);
        for (i, index) in order.into_iter().enumerate() {
            let at = self.size.point(index);
            let block = match at.kind() {
                Kind::Square => Some((at, at)),
                Kind::VerticalEdge => Some((at.plus(-1, 0), at.plus(1, 0))),
                Kind::HorizontalEdge => Some((at.plus(0, -1), at.plus(0, 1))),
                // These would often give regions that are too large.
                Kind::Corner => None,
            };
            if let Some((first, last)) = block
                && self.try_block(rng, first, last)
            {
                continue;
            }
            // Dots on every edge would be too many.
            let is_skipped = at.is_edge() && i % 2 != 0;
            if !is_skipped && self.can_have_dot(at) {
                self.add_dot(at);
                for square in at.around().filter(|at| at.is_square()) {
                    self.assign(square, at);
                }
            }
        }
    }

    /// Whether a dot would only touch squares that belong to no dot, and that no
    /// other dot touches.
    #[doc(alias = "dot_is_possible")]
    fn can_have_dot(&self, at: Point) -> bool {
        let size = self.size;
        // How far the squares that it touches reach.
        let reach = |x: i32| if x % 2 == 0 { 2 } else { 1 };
        size.is_inside(at)
            && (-reach(at.x)..=reach(at.x))
                .flat_map(|dx| (-reach(at.y)..=reach(at.y)).map(move |dy| at.plus(dx, dy)))
                .map(|at| size.index(at))
                .all(|i| !self.has_dot[i] && self.homes[i].is_none())
    }

    /// Adds a block of up to two squares to a region beside it. Does nothing and
    /// returns `false` if there is none that can take it.
    #[doc(alias = "generate_try_block")]
    fn try_block(&mut self, rng: &mut RandomState, first: Point, last: Point) -> bool {
        let size = self.size;
        if !size.contains(first) || !size.contains(last) {
            return false;
        }
        // Regions have up to about twice the square root of the grid's area.
        let largest = f64::from(size.w * size.h).sqrt() as i32 * 2;

        let columns = || (first.x..=last.x).step_by(2);
        let rows = || (first.y..=last.y).step_by(2);
        let block: Vec<Point> = columns()
            .flat_map(|x| rows().map(move |y| Point::new(x, y)))
            .collect();
        if block.iter().any(|&square| self.home(square).is_some()) {
            return false;
        }
        let above_and_below = columns()
            .flat_map(|x| [first.y - 2, last.y + 2].map(|y| Point::new(x, y)))
            .collect::<Vec<_>>();
        let beside = rows().flat_map(|y| [first.x - 2, last.x + 2].map(|x| Point::new(x, y)));
        let mut neighbours: Vec<Point> = above_and_below
            .into_iter()
            .chain(beside)
            .filter(|&square| size.contains(square))
            .collect();
        rng.shuffle(&mut neighbours);
        for neighbour in neighbours {
            if let Some(dot) = self.home(neighbour)
                && self.counts[size.index(dot)] < largest
                && (self.expand(dot, &block) || self.move_dot(dot, &block))
            {
                return true;
            }
        }
        false
    }

    /// Adds squares and their opposites to a region, if the opposites are free.
    #[doc(alias = "dot_expand_or_move")]
    fn expand(&mut self, dot: Point, block: &[Point]) -> bool {
        let mut opposites = Vec::with_capacity(block.len());
        for &square in block {
            match self.size.opposite(square, dot) {
                Some(opposite) if self.home(opposite).is_none() => opposites.push(opposite),
                _ => return false,
            }
        }
        for (&square, opposite) in block.iter().zip(opposites) {
            self.assign(square, dot);
            self.assign(opposite, dot);
        }
        true
    }

    /// Adds squares to a region by moving its dot to the new centre of gravity, if
    /// the region is or can be made symmetric around it.
    #[doc(alias("dot_expand_or_move", "movedot_cb"))]
    fn move_dot(&mut self, dot: Point, block: &[Point]) -> bool {
        let size = self.size;
        let old_count = self.counts[size.index(dot)];
        let count = old_count + block.len() as i32;
        let x = dot.x * old_count + block.iter().map(|square| square.x).sum::<i32>();
        let y = dot.y * old_count + block.iter().map(|square| square.y).sum::<i32>();
        if x % count != 0 || y % count != 0 {
            return false;
        }
        let centre = Point::new(x / count, y / count);

        let mut squares: Vec<Point> = size
            .squares()
            .filter(|&square| self.home(square) == Some(dot))
            .collect();
        squares.extend(block);
        let mut opposites = Vec::with_capacity(squares.len());
        for &square in &squares {
            match size.opposite(square, centre) {
                Some(opposite) if self.home(opposite).is_none_or(|home| home == dot) => {
                    opposites.push(opposite);
                }
                _ => return false,
            }
        }
        self.has_dot[size.index(dot)] = false;
        self.add_dot(centre);
        for (square, opposite) in squares.into_iter().zip(opposites) {
            self.assign(square, centre);
            self.assign(opposite, centre);
        }
        true
    }

    /// Counts the inward corners of the regions.
    #[doc(alias("measure_wiggliness", "is_wiggle"))]
    fn wiggles(&self) -> usize {
        let size = self.size;
        let is_wiggle = |square: Point, (dx, dy): (i32, i32)| {
            let one = square.plus(2 * dx, 2 * dy);
            let other = square.plus(-2 * dy, 2 * dx);
            size.contains(one)
                && size.contains(other)
                && self.home(one) == self.home(other)
                && self.home(one) != self.home(square)
        };
        size.squares()
            // C leaves out the last row.
            .filter(|square| square.y + 2 < size.rows())
            .map(|square| {
                let turns = [(0, 1), (0, -1), (1, 0), (-1, 0)];
                (turns.into_iter())
                    .filter(|&turn| is_wiggle(square, turn))
                    .count()
            })
            .sum()
    }

    /// The lines around the regions.
    #[doc(alias = "outline_tile_fordot")]
    fn lines(&self) -> Vec<bool> {
        let size = self.size;
        let mut lines = size.border_lines();
        for edge in size.vertical_edges().chain(size.horizontal_edges()) {
            if size.is_inside(edge) {
                let [one, other] = edge.beside();
                lines[size.index(edge)] = self.home(one) != self.home(other);
            }
        }
        lines
    }
}
