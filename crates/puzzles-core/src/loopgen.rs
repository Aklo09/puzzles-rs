//! Port of `third_party/puzzles-c/loopgen.c` (upstream 616da16).
//!
//! Random closed loops along the edges of a [`Grid`], for Loopy and Pearl.
//!
//! A loop is found by colouring the faces: white ones are inside it, and black ones and the
//! space around the grid are outside. Both areas grow at random until every face has a
//! colour, and neither may surround a part of the other or touch itself at a corner.

use std::collections::BTreeSet;

use crate::grid::{Edge, FaceId, Grid};
use crate::random::RandomState;

/// Which side of a loop a face is on.
#[doc(alias = "face_colour")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Colour {
    /// Inside the loop.
    White,
    /// Not decided yet. Only a [`Bias`] function sees this.
    Grey,
    /// Outside the loop.
    Black,
}

impl Colour {
    /// Returns the colour of a face, or black for the outside of the grid.
    ///
    /// # Panics
    ///
    /// Panics if there is no such face.
    #[doc(alias = "FACE_COLOUR")]
    #[must_use]
    pub fn of(face: Option<FaceId>, colours: &[Self]) -> Self {
        face.map_or(Self::Black, |face| colours[face.index()])
    }
}

/// Rates the colours of unfinished loops, where a higher number is better.
///
/// It gets the colours of all faces, and the one face whose colour is different from the
/// last call. So it can keep track of what it needs instead of going over the whole grid.
/// Each face that could be next is coloured for one call and grey again in the call after,
/// whose result doesn't matter.
#[doc(alias = "loopgen_bias_fn_t")]
pub type Bias<'a> = dyn FnMut(&[Colour], FaceId) -> i32 + 'a;

/// Makes a random loop, and returns the colour of each face.
///
/// The loop consists of the edges between a white and a black face, where the outside of
/// the grid counts as black. It winds a lot, so that it is interesting to find. With a
/// `bias`, it is also likely to have what that function likes.
///
/// A grid without faces gives an empty list, and `rng` doesn't change. If the grid has
/// separate parts, the loop is in one of them. C aborts or never returns for both, and for
/// a grid with one face.
///
/// ```
/// use puzzles_core::grid::{Grid, Tiling};
/// use puzzles_core::loopgen::{generate_loop, is_on_loop};
/// use puzzles_core::random::RandomState;
///
/// let grid = Grid::new(Tiling::Square, 7, 7, None)?;
/// let colours = generate_loop(&grid, &mut RandomState::new(b"loop"), None);
///
/// // The loop goes through a dot once or not at all.
/// for dot in grid.dots() {
///     let edges = dot.edges.iter().map(|&edge| &grid[edge]);
///     let count = edges.filter(|edge| is_on_loop(edge, &colours)).count();
///     assert!(count == 0 || count == 2);
/// }
/// # Ok::<(), puzzles_core::game::GameError>(())
/// ```
#[must_use]
pub fn generate_loop(
    grid: &Grid,
    rng: &mut RandomState,
    mut bias: Option<&mut Bias<'_>>,
) -> Vec<Colour> {
    let count = grid.faces().len();
    if count == 0 {
        return Vec::new();
    }
    let mut board = Board {
        grid,
        around: around_faces(grid),
        colours: vec![Colour::Grey; count],
    };

    let ranks: Vec<_> = (0..count).map(|_| rng.bits(31)).collect();
    board.colours[rng.upto(count as u32) as usize] = Colour::White;

    let mut whites = Candidates::new(Colour::White, &ranks);
    let mut blacks = Candidates::new(Colour::Black, &ranks);
    for face in (0..count).map(FaceId::new) {
        whites.update(face, &board);
        blacks.update(face, &board);
    }

    // Give each face a colour. There are always candidates for both, until all are done.
    while !whites.faces.is_empty() && !blacks.faces.is_empty() {
        let candidates = if rng.upto(2) == 1 { &whites } else { &blacks };
        let mut faces = candidates.faces.iter().map(|&(_, _, face)| face);
        let colour = candidates.colour;
        let best = match &mut bias {
            None => faces.next(),
            Some(bias) => {
                let mut best: Option<(FaceId, i32)> = None;
                for face in faces {
                    board.colours[face.index()] = colour;
                    let score = bias(&board.colours, face);
                    board.colours[face.index()] = Colour::Grey;
                    bias(&board.colours, face);
                    if best.is_none_or(|(_, most)| score > most) {
                        best = Some((face, score));
                    }
                }
                best.map(|(face, _)| face)
            }
        };
        let Some(face) = best else { break };
        board.colours[face.index()] = colour;
        if let Some(bias) = &mut bias {
            bias(&board.colours, face);
        }
        whites.update(face, &board);
        blacks.update(face, &board);
        for &near in board.around[face.index()].iter().flatten() {
            whites.update(near, &board);
            blacks.update(near, &board);
        }
    }
    // Only for parts of a grid that aren't connected to the loop's.
    for colour in &mut board.colours {
        if *colour == Colour::Grey {
            *colour = Colour::Black;
        }
    }

    board.add_tendrils(rng);
    board.colours
}

/// Returns `true` if the loop of [`generate_loop`] goes along an edge.
///
/// # Panics
///
/// Panics if the colours are for a grid with fewer faces.
#[must_use]
pub fn is_on_loop(edge: &Edge, colours: &[Colour]) -> bool {
    let [a, b] = edge.faces.map(|face| Colour::of(face, colours));
    a != b
}

/// The faces of a grid while they get their colours.
struct Board<'a> {
    grid: &'a Grid,
    /// What is around each face.
    around: Vec<Vec<Option<FaceId>>>,
    colours: Vec<Colour>,
}

impl Board<'_> {
    /// How many edges a face shares with faces of a colour.
    #[doc(alias = "face_num_neighbours")]
    fn count_beside(&self, face: FaceId, colour: Colour) -> usize {
        let edges = self.grid[face].edges.iter();
        let beside = edges.map(|&edge| self.grid[edge].across(face));
        beside
            .filter(|&other| Colour::of(other, &self.colours) == colour)
            .count()
    }

    /// Whether a face of another colour can get this one.
    ///
    /// The area of that colour must be beside the face, and must stay in one piece without
    /// holes. So, going around the face, there has to be exactly one stretch of it.
    #[doc(alias = "can_colour_face")]
    fn can_colour(&self, face: FaceId, colour: Colour) -> bool {
        if self.count_beside(face, colour) == 0 {
            return false;
        }
        let around = &self.around[face.index()];
        let is_same = |&other: &Option<FaceId>| Colour::of(other, &self.colours) == colour;
        let Some(last) = around.last() else {
            return false;
        };
        let mut before = is_same(last);
        let changes = around.iter().filter(|other| {
            let now = is_same(other);
            std::mem::replace(&mut before, now) != now
        });
        changes.count() == 2
    }

    /// Lets each side grow into large areas of the other one.
    fn add_tendrils(&mut self, rng: &mut RandomState) {
        let mut faces: Vec<_> = (0..self.colours.len()).map(FaceId::new).collect();
        rng.shuffle(&mut faces);
        let mut is_last_pass = false;
        loop {
            let mut has_changed = false;
            for &face in &faces {
                let opposite = match self.colours[face.index()] {
                    Colour::White => Colour::Black,
                    _ => Colour::White,
                };
                if !self.can_colour(face, opposite) {
                    continue;
                }
                // Each of these changes makes the loop longer. So they come to an end, with
                // a loop that a player could tell from others. Random ones prevent that.
                let is_wanted = if is_last_pass {
                    rng.upto(10) == 0
                } else {
                    self.count_beside(face, opposite) == 1
                };
                if is_wanted {
                    self.colours[face.index()] = opposite;
                    has_changed = true;
                }
            }
            if is_last_pass {
                return;
            }
            is_last_pass = !has_changed;
        }
    }
}

/// Lists what is around each face in clockwise order, at its edges and corners.
///
/// What is at several corners is there several times in a row.
fn around_faces(grid: &Grid) -> Vec<Vec<Option<FaceId>>> {
    let faces = grid.faces().iter().enumerate();
    let around = faces.map(|(index, face)| {
        let this = Some(FaceId::new(index));
        let corners = face.dots.iter().map(|&dot| &grid[dot].faces);
        let others = corners.flat_map(|faces| {
            let at = faces.iter().position(|&face| face == this).unwrap_or(0);
            let (before, after) = faces.split_at(at);
            after.iter().skip(1).chain(before).copied()
        });
        others.collect()
    });
    around.collect()
}

/// The faces that can get a colour next.
struct Candidates<'a> {
    colour: Colour,
    /// They are in order: first those beside the fewest faces of the colour, which make a
    /// loop wind more, and among these at random.
    faces: BTreeSet<(usize, u32, FaceId)>,
    /// A random number for each face.
    ranks: &'a [u32],
    /// How many faces of the colour were beside each face when it was added.
    counts: Vec<usize>,
}

impl<'a> Candidates<'a> {
    fn new(colour: Colour, ranks: &'a [u32]) -> Self {
        Self {
            colour,
            faces: BTreeSet::new(),
            ranks,
            counts: vec![0; ranks.len()],
        }
    }

    /// Adds, moves or removes a face after something around it has changed.
    fn update(&mut self, face: FaceId, board: &Board<'_>) {
        let index = face.index();
        let rank = self.ranks[index];
        self.faces.remove(&(self.counts[index], rank, face));
        if board.colours[index] == Colour::Grey && board.can_colour(face, self.colour) {
            self.counts[index] = board.count_beside(face, self.colour);
            self.faces.insert((self.counts[index], rank, face));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::grid::Tiling;

    fn random_grid(tiling: Tiling, w: i32, h: i32, rng: &mut RandomState) -> Grid {
        let desc = tiling.new_desc(w, h, rng).unwrap();
        Grid::new(tiling, w, h, desc.as_deref()).unwrap()
    }

    /// Follows the loop from one of its edges, and checks that this is all of it.
    fn check(grid: &Grid, colours: &[Colour]) {
        assert!(!colours.contains(&Colour::Grey));
        let is_on = |edge: &Edge| is_on_loop(edge, colours);
        let total = grid.edges().iter().filter(|edge| is_on(edge)).count();
        let first = grid.edges().iter().position(is_on).expect("has a loop");
        let first = &grid.edges()[first];
        let mut edge = first;
        let mut dot = first.dots[1];
        let mut count = 1;
        while dot != first.dots[0] {
            let edges = grid[dot].edges.iter().map(|&edge| &grid[edge]);
            let on_loop: Vec<_> = edges.filter(|edge| is_on(edge)).collect();
            assert_eq!(on_loop.len(), 2);
            edge = if on_loop[0] == edge {
                on_loop[1]
            } else {
                on_loop[0]
            };
            dot = edge.other_end(dot);
            count += 1;
        }
        assert_eq!(count, total);
    }

    #[test]
    fn there_is_one_loop() {
        let mut rng = RandomState::new(b"one loop");
        for tiling in Tiling::ALL {
            for w in 1..=7 {
                for h in 1..=7 {
                    let grid = random_grid(tiling, w, h, &mut rng);
                    let colours = generate_loop(&grid, &mut rng, None);
                    if grid.faces().is_empty() {
                        assert_eq!(colours, []);
                    } else {
                        check(&grid, &colours);
                    }
                }
            }
        }
    }

    #[test]
    fn a_bias_changes_the_loop() {
        let mut rng = RandomState::new(b"bias");
        let grid = random_grid(Tiling::Square, 9, 9, &mut rng);
        // The more edges of the outside the loop has, the better.
        let count = |colours: &[Colour]| {
            let outer = grid.edges().iter().filter(|edge| edge.faces[1].is_none());
            outer.filter(|edge| is_on_loop(edge, colours)).count()
        };
        let (mut with, mut without) = (0, 0);
        for _ in 0..20 {
            let mut bias = |colours: &[Colour], _: FaceId| count(colours) as i32;
            let colours = generate_loop(&grid, &mut rng, Some(&mut bias));
            check(&grid, &colours);
            with += count(&colours);
            without += count(&generate_loop(&grid, &mut rng, None));
        }
        assert!(with > without, "{with} with, {without} without");
    }
}
