//! Makes puzzles: draws a loop, then takes away clues that aren't needed.

use puzzles_core::game::GameError;
use puzzles_core::grid::{DotId, FaceId, Grid, Tiling};
use puzzles_core::loopgen::{Colour, generate_loop, is_on_loop};
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::board::{Clue, Dir, Dirs, Puzzle};
use super::solver::{Outcome, solve};
use super::{Difficulty, Params};

/// Makes a puzzle that needs a difficulty. Returns it with the lines of its loop.
#[doc(alias = "new_clues")]
pub(super) fn generate(
    params: &Params,
    rng: &mut RandomState,
) -> Result<(Puzzle, Vec<Dirs>), GameError> {
    let (w, h) = (params.w as usize, params.h as usize);
    // The loop goes along the edges of this grid, so its dots are the puzzle's squares.
    let grid = Grid::new(Tiling::Square, params.w - 1, params.h - 1, None)?;
    loop {
        let mut puzzle = Puzzle {
            w,
            h,
            clues: vec![None; w * h],
        };
        let lines = draw_loop(&puzzle, &grid, rng);
        puzzle.clues = all_clues(&puzzle, &lines);
        if params.allows_unsoluble {
            return Ok((puzzle, lines));
        }
        let is_soluble = |puzzle: &Puzzle, difficulty| {
            solve(puzzle, difficulty, &mut SolverLog::quiet()).0 == Outcome::Solved
        };
        let is_too_easy = |puzzle: &Puzzle| match params.difficulty {
            Difficulty::Easy => false,
            Difficulty::Tricky => is_soluble(puzzle, Difficulty::Easy),
        };
        if !is_soluble(&puzzle, params.difficulty) || is_too_easy(&puzzle) {
            continue;
        }

        let straight = (0..w * h).filter(|&square| puzzle.clues[square] == Some(Clue::Straight));
        let mut order: Vec<usize> = straight.collect();
        rng.shuffle(&mut order);
        // C means to take away black clues too, but lists the white ones twice.
        rng.shuffle(&mut order.clone());
        for &square in order.iter().rev().chain(order.iter().rev()) {
            // The second time, some are gone. The others can go now in rare cases.
            if let Some(clue) = puzzle.clues[square].take()
                && !is_soluble(&puzzle, params.difficulty)
            {
                puzzle.clues[square] = Some(clue);
            }
        }
        return Ok((puzzle, lines));
    }
}

/// Draws a random loop with many places for black clues.
#[doc(alias = "pearl_loopgen")]
fn draw_loop(puzzle: &Puzzle, grid: &Grid, rng: &mut RandomState) -> Vec<Dirs> {
    let mut counter = ClueCounter::new(grid);
    let colours = generate_loop(
        grid,
        rng,
        Some(&mut |colours: &[Colour], face| counter.update(colours, face)),
    );
    let mut lines = vec![Dirs::NONE; puzzle.clues.len()];
    for edge in grid.edges() {
        if !is_on_loop(edge, &colours) {
            continue;
        }
        let [a, b] = edge.dots.map(|dot| {
            let (dot, size) = (&grid[dot], grid.tile_size());
            (dot.x / size, dot.y / size)
        });
        for (from, to) in [(a, b), (b, a)] {
            let mut dirs = Dir::ALL.into_iter();
            let dir = dirs.find(|dir| dir.delta() == (to.0 - from.0, to.1 - from.1));
            if let (Some(square), Some(dir)) = (puzzle.square_at(from), dir) {
                lines[square].insert(dir);
            }
        }
    }
    lines
}

/// All clues that can be given for a loop.
fn all_clues(puzzle: &Puzzle, lines: &[Dirs]) -> Vec<Option<Clue>> {
    let clue = |(square, here): (usize, &Dirs)| {
        let mut next = here
            .iter()
            .filter_map(|dir| puzzle.beside(square, dir))
            .map(|other| lines[other]);
        if here.is_straight() {
            next.any(Dirs::is_corner).then_some(Clue::Straight)
        } else if here.is_corner() {
            next.all(Dirs::is_straight).then_some(Clue::Corner)
        } else {
            None
        }
    };
    lines.iter().enumerate().map(clue).collect()
}

/// Counts the places for black clues while a loop grows, on the outlines of both the white
/// and the black faces.
///
/// The loop generator prefers loops with more of them. Those are more often soluble.
#[doc(alias = "pearl_loopgen_bias_ctx")]
struct ClueCounter<'a> {
    grid: &'a Grid,
    outlines: [Outline; 2],
    count: i32,
    is_new: bool,
}

/// The outline of the faces of one colour. It never touches itself.
#[doc(alias = "pearl_loopgen_bias_ctx_boundary")]
struct Outline {
    colour: Colour,
    /// Per dot, how the outline goes through it, or `None` if it doesn't.
    #[doc(alias("vertextypes", "neighbour"))]
    bends: Vec<Option<Bend>>,
    /// Per dot, if a black clue can be there.
    #[doc(alias = "blackclues")]
    clues: Vec<bool>,
    /// Dots whose clue may have changed.
    #[doc(alias = "blackclues_todo")]
    todo: Vec<DotId>,
}

/// How an outline goes through a dot.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Bend {
    /// The dots before and after.
    ends: [DotId; 2],
    is_corner: bool,
}

impl<'a> ClueCounter<'a> {
    fn new(grid: &'a Grid) -> Self {
        let count = grid.dots().len();
        let outline = |colour| Outline {
            colour,
            bends: vec![None; count],
            clues: vec![false; count],
            todo: Vec::new(),
        };
        Self {
            grid,
            outlines: [outline(Colour::White), outline(Colour::Black)],
            count: 0,
            is_new: true,
        }
    }

    /// Returns the count after a face has got another colour.
    #[doc(alias = "pearl_loopgen_bias")]
    fn update(&mut self, colours: &[Colour], face: FaceId) -> i32 {
        let is_new = std::mem::replace(&mut self.is_new, false);
        for outline in &mut self.outlines {
            if is_new {
                for dot in (0..self.grid.dots().len()).map(DotId::new) {
                    outline.update_bend(self.grid, colours, dot);
                }
            } else {
                for &dot in &self.grid[face].dots {
                    outline.update_bend(self.grid, colours, dot);
                }
            }
            self.count += outline.update_clues();
        }
        self.count
    }
}

impl Outline {
    fn update_bend(&mut self, grid: &Grid, colours: &[Colour], dot: DotId) {
        let new = self.bend(grid, colours, dot);
        let old = std::mem::replace(&mut self.bends[dot.index()], new);
        if new != old {
            self.todo.push(dot);
            let ends = [old, new].into_iter().flatten().flat_map(|bend| bend.ends);
            self.todo.extend(ends);
        }
    }

    fn bend(&self, grid: &Grid, colours: &[Colour], dot: DotId) -> Option<Bend> {
        let mut ends = grid[dot]
            .edges
            .iter()
            .map(|&edge| &grid[edge])
            .filter(|edge| {
                let [a, b] = edge
                    .faces
                    .map(|face| Colour::of(face, colours) == self.colour);
                a != b
            })
            .map(|edge| edge.other_end(dot));
        let ends = [ends.next()?, ends.next()?];
        let [a, b] = ends.map(|end| (grid[end].x, grid[end].y));
        Some(Bend {
            ends,
            is_corner: a.0 != b.0 && a.1 != b.1,
        })
    }

    /// Looks at the dots to do. Returns by how much the number of clues has changed.
    fn update_clues(&mut self) -> i32 {
        let mut change = 0;
        while let Some(dot) = self.todo.pop() {
            let is_corner = |bend: Option<Bend>| bend.is_some_and(|bend| bend.is_corner);
            let is_clue = self.bends[dot.index()].is_some_and(|bend| {
                let mut ends = bend.ends.iter().map(|end| self.bends[end.index()]);
                bend.is_corner && !ends.any(is_corner)
            });
            let was_clue = std::mem::replace(&mut self.clues[dot.index()], is_clue);
            change += i32::from(is_clue) - i32::from(was_clue);
        }
        change
    }
}
