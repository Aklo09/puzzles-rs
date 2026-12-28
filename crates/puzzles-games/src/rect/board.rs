//! The grid, its edges, and which rectangles on it are right.

use std::ops::{Index, IndexMut};

/// The size of a grid. Squares are numbered row by row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Size {
    pub w: usize,
    pub h: usize,
}

impl Size {
    pub(super) const fn area(self) -> usize {
        self.w * self.h
    }

    /// The number of a square.
    #[doc(alias = "INDEX")]
    pub(super) const fn square(self, x: usize, y: usize) -> usize {
        y * self.w + x
    }

    /// The column and row of a square.
    pub(super) const fn position(self, square: usize) -> (usize, usize) {
        (square % self.w, square / self.w)
    }

    /// Whether an edge is between two squares of the grid.
    #[doc(alias("HRANGE", "VRANGE"))]
    pub(super) const fn contains(self, edge: Edge) -> bool {
        match edge {
            Edge::Above(x, y) => x < self.w && y > 0 && y < self.h,
            Edge::Before(x, y) => x > 0 && x < self.w && y < self.h,
        }
    }

    /// The edges around and inside a block, without those on the border of the
    /// grid, and whether each is on the block's outline.
    pub(super) fn edges_of(self, block: Block) -> impl Iterator<Item = (Edge, bool)> {
        let Block { x, y, w, h } = block;
        let above = (x..x + w).flat_map(move |column| {
            (y..=y + h).map(move |row| (Edge::Above(column, row), row == y || row == y + h))
        });
        let before = (y..y + h).flat_map(move |row| {
            (x..=x + w).map(move |column| {
                let is_outline = column == x || column == x + w;
                (Edge::Before(column, row), is_outline)
            })
        });
        above
            .chain(before)
            .filter(move |&(edge, _)| self.contains(edge))
    }
}

/// An edge of a square, given by the square's column and row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Edge {
    /// The horizontal edge at the top of the square.
    #[doc(alias = "hedge")]
    Above(usize, usize),
    /// The vertical edge at the left of the square.
    #[doc(alias = "vedge")]
    Before(usize, usize),
}

/// A rectangle of squares. It can have no width or no height, and is then a
/// line along an edge of the grid's squares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Block {
    /// The first column.
    pub x: usize,
    /// The first row.
    pub y: usize,
    /// Columns.
    pub w: usize,
    /// Rows.
    pub h: usize,
}

impl Block {
    pub(super) const fn contains(self, x: usize, y: usize) -> bool {
        x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h
    }

    /// The columns and rows of its squares, row by row.
    pub(super) fn squares(self) -> impl Iterator<Item = (usize, usize)> {
        (self.y..self.y + self.h).flat_map(move |y| (self.x..self.x + self.w).map(move |x| (x, y)))
    }
}

/// Something for each edge between two squares.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Edges<T> {
    size: Size,
    /// By square; those of the first row aren't used.
    above: Vec<T>,
    /// By square; those of the first column aren't used.
    before: Vec<T>,
}

impl<T: Copy> Edges<T> {
    pub(super) fn new(size: Size, value: T) -> Self {
        Self {
            size,
            above: vec![value; size.area()],
            before: vec![value; size.area()],
        }
    }

    pub(super) fn map<U>(&self, f: impl Fn(T) -> U) -> Edges<U> {
        Edges {
            size: self.size,
            above: self.above.iter().map(|&value| f(value)).collect(),
            before: self.before.iter().map(|&value| f(value)).collect(),
        }
    }

    pub(super) const fn size(&self) -> Size {
        self.size
    }

    /// `None` for an edge on the border of the grid or outside it.
    pub(super) fn get(&self, edge: Edge) -> Option<T> {
        self.size.contains(edge).then(|| self[edge])
    }
}

impl<T> Index<Edge> for Edges<T> {
    type Output = T;

    fn index(&self, edge: Edge) -> &T {
        match edge {
            Edge::Above(x, y) => &self.above[self.size.square(x, y)],
            Edge::Before(x, y) => &self.before[self.size.square(x, y)],
        }
    }
}

impl<T> IndexMut<Edge> for Edges<T> {
    fn index_mut(&mut self, edge: Edge) -> &mut T {
        match edge {
            Edge::Above(x, y) => &mut self.above[self.size.square(x, y)],
            Edge::Before(x, y) => &mut self.before[self.size.square(x, y)],
        }
    }
}

/// The order of the edges in a solution's text: the vertical ones row by row,
/// then the horizontal ones.
pub(super) fn all_edges(size: Size) -> impl Iterator<Item = Edge> {
    let before = (0..size.h).flat_map(move |y| (1..size.w).map(move |x| Edge::Before(x, y)));
    let above = (1..size.h).flat_map(move |y| (0..size.w).map(move |x| Edge::Above(x, y)));
    before.chain(above)
}

/// Finds the squares in rectangles that have no lines inside and just one
/// number, which is their area.
#[doc(alias = "get_correct")]
pub(super) fn find_correct(numbers: &[i32], edges: &Edges<bool>) -> Vec<bool> {
    let size = edges.size();
    let mut correct: Vec<Option<bool>> = vec![None; size.area()];
    for x in 0..size.w {
        for y in 0..size.h {
            if correct[size.square(x, y)].is_some() {
                continue;
            }
            // As far as there is no line along the first row and column.
            let is_open = |edge| edges.get(edge) == Some(false);
            let w = (x + 1..).take_while(|&x| is_open(Edge::Before(x, y)));
            let h = (y + 1..).take_while(|&y| is_open(Edge::Above(x, y)));
            let (w, h) = (1 + w.count(), 1 + h.count());
            let block = Block { x, y, w, h };
            if (size.edges_of(block)).any(|(edge, is_outline)| edges[edge] != is_outline) {
                // Another square may still be the corner of a rectangle.
                correct[size.square(x, y)] = Some(false);
                continue;
            }
            let is_correct = has_its_area(size, numbers, block);
            for (x, y) in block.squares() {
                correct[size.square(x, y)] = Some(is_correct);
            }
        }
    }
    (correct.into_iter())
        .map(|correct| correct == Some(true))
        .collect()
}

/// Whether a block has just one number, which is its area.
fn has_its_area(size: Size, numbers: &[i32], block: Block) -> bool {
    let mut found = 0;
    // Down each column, as C does: with a number too large for C's `int`, which
    // can be negative, the order makes a difference.
    for x in block.x..block.x + block.w {
        for y in block.y..block.y + block.h {
            let number = numbers[size.square(x, y)];
            if number != 0 {
                if found > 0 {
                    return false;
                }
                found = number;
            }
        }
    }
    usize::try_from(found) == Ok(block.w * block.h)
}
