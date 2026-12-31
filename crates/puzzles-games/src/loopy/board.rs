//! The grid with its clues, and whether lines solve it.

use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::grid::{Dot, EdgeId, Face, Grid};

/// What is known about an edge of the grid.
#[doc(alias = "line_state")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Line {
    /// It is a part of the loop.
    Yes,
    /// It isn't decided.
    Unknown,
    /// It isn't a part of the loop.
    No,
}

/// What stays the same during a game.
#[derive(Debug)]
pub(super) struct Puzzle {
    pub(super) grid: Grid,
    /// For each face, how many of its edges are in the loop, if it says so.
    pub(super) clues: Vec<Option<u8>>,
    /// The grid has squares, and can be written as text.
    pub(super) is_square: bool,
}

impl Puzzle {
    /// How many of some edges have a line of a kind.
    #[doc(alias("dot_order", "face_order"))]
    pub(super) fn count(edges: &[EdgeId], lines: &[Line], line: Line) -> usize {
        let same = edges.iter().filter(|edge| lines[edge.index()] == line);
        same.count()
    }

    /// The faces with a clue, which are the only ones that can be wrong.
    pub(super) fn clued_faces(&self) -> impl Iterator<Item = (usize, &Face, usize)> {
        let faces = self.grid.faces().iter().zip(&self.clues).enumerate();
        faces.filter_map(|(i, (face, clue))| Some((i, face, usize::from((*clue)?))))
    }
}

/// What [`check`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Check {
    /// The edges to show as mistakes.
    #[doc(alias = "line_errors")]
    pub(super) wrong: Vec<bool>,
    /// The lines are one loop and nothing else. It may not fit the clues.
    #[doc(alias = "exactly_one_loop")]
    pub(super) is_one_loop: bool,
    pub(super) is_solved: bool,
}

/// What the lines are that are connected to each other.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Component {
    #[doc(alias = "COMP_LOOP")]
    Loop,
    #[doc(alias = "COMP_PATH")]
    Path,
    /// It has a dot with too many lines, or a dead end.
    #[doc(alias = "COMP_SILLY")]
    Broken,
    /// A dot without lines.
    #[doc(alias = "COMP_EMPTY")]
    Empty,
}

/// Finds mistakes in lines, and whether they solve the puzzle.
///
/// A loop is what the player wants to draw, so not every loop is a mistake. If there is
/// more than one, or a loop and other lines, only the largest part counts as meant. All
/// loose paths together are one part.
// C: loopy.c, check_completion()
pub(super) fn check(puzzle: &Puzzle, lines: &[Line]) -> Check {
    let grid = &puzzle.grid;
    let count = |dot: &Dot, line| Puzzle::count(&dot.edges, lines, line);
    let mut wrong = vec![false; lines.len()];

    let mut dots = Dsf::new(grid.dots().len());
    for edge in loop_edges(lines) {
        let [a, b] = grid[edge].dots;
        dots.union(a.index(), b.index());
    }

    // Only for the dot that stands for each component.
    let mut components: Vec<_> = (0..grid.dots().len())
        .map(|dot| (dots.find(dot) == dot).then_some(Component::Loop))
        .collect();
    for (i, dot) in grid.dots().iter().enumerate() {
        let component = &mut components[dots.find(i)];
        match (count(dot, Line::Yes), count(dot, Line::Unknown)) {
            (0, _) => *component = Some(Component::Empty),
            (1, 0) | (3.., _) => {
                for edge in &dot.edges {
                    wrong[edge.index()] |= lines[edge.index()] == Line::Yes;
                }
                *component = Some(Component::Broken);
            }
            (1, _) if *component != Some(Component::Broken) => {
                *component = Some(Component::Path);
            }
            _ => {}
        }
    }

    let is = |kind| move |component: &&Option<Component>| **component == Some(kind);
    let loops = components.iter().filter(is(Component::Loop)).count();
    let has_paths = components.contains(&Some(Component::Path));
    let has_broken = components.contains(&Some(Component::Broken));

    if loops > 0 && loops + usize::from(has_paths) > 1 {
        let mut paths_size = 0;
        // The first of the largest ones.
        let mut largest: Option<(usize, usize)> = None;
        for (dot, component) in components.iter().enumerate() {
            let size = dots.set_size(dot);
            match component {
                Some(Component::Path) => paths_size += size,
                Some(Component::Loop) if largest.is_none_or(|(_, most)| size > most) => {
                    largest = Some((dot, size));
                }
                _ => {}
            }
        }
        // Or none, if it is the paths.
        let largest = largest
            .filter(|&(_, size)| size >= paths_size)
            .map(|(dot, _)| dot);
        for edge in loop_edges(lines) {
            let component = dots.find(grid[edge].dots[0].index());
            wrong[edge.index()] |= match components[component] {
                Some(Component::Path) => largest.is_some(),
                Some(Component::Loop) => largest != Some(component),
                _ => false,
            };
        }
    }

    let is_one_loop = loops == 1 && !has_paths && !has_broken;
    let fits = |(_, face, clue): (usize, &Face, usize)| {
        Puzzle::count(&face.edges, lines, Line::Yes) == clue
    };
    Check {
        wrong,
        is_one_loop,
        is_solved: is_one_loop && puzzle.clued_faces().all(fits),
    }
}

/// The edges that are in the loop, in order.
fn loop_edges(lines: &[Line]) -> impl Iterator<Item = EdgeId> {
    let all = lines.iter().enumerate();
    all.filter(|&(_, &line)| line == Line::Yes)
        .map(|(edge, _)| EdgeId::new(edge))
}
