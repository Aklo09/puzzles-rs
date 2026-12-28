//! The grid, its dots and lines, and which regions on it are finished.

use puzzles_core::dsf::{DisjointSets, Dsf};

/// A place on the grid, in halves of a square: the middle of a square has an odd
/// column and row, a corner has even ones, and the middle of an edge has one of
/// each. The top left corner of the grid is `(0, 0)`.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Point {
    /// Half squares from the left edge of the grid.
    pub x: i32,
    /// Half squares from the top edge of the grid.
    pub y: i32,
}

/// What is at a [`Point`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Kind {
    /// The middle of a square.
    #[doc(alias = "s_tile")]
    Square,
    /// The middle of the edge between a square and the one to its right.
    #[doc(alias("s_edge", "IS_VERTICAL_EDGE"))]
    VerticalEdge,
    /// The middle of the edge between a square and the one below it.
    HorizontalEdge,
    #[doc(alias = "s_vertex")]
    Corner,
}

impl Point {
    pub(super) const fn new(x: i32, y: i32) -> Self {
        Self { x, y }
    }

    pub(super) const fn plus(self, dx: i32, dy: i32) -> Self {
        Self::new(self.x + dx, self.y + dy)
    }

    pub(super) const fn kind(self) -> Kind {
        match (self.x % 2 != 0, self.y % 2 != 0) {
            (true, true) => Kind::Square,
            (false, true) => Kind::VerticalEdge,
            (true, false) => Kind::HorizontalEdge,
            (false, false) => Kind::Corner,
        }
    }

    pub(super) const fn is_square(self) -> bool {
        matches!(self.kind(), Kind::Square)
    }

    pub(super) const fn is_edge(self) -> bool {
        matches!(self.kind(), Kind::VerticalEdge | Kind::HorizontalEdge)
    }

    /// The two squares beside an edge: the left or upper one comes first. They can
    /// be outside the grid.
    #[doc(alias = "tiles_from_edge")]
    pub(super) const fn beside(self) -> [Self; 2] {
        if let Kind::VerticalEdge = self.kind() {
            [self.plus(-1, 0), self.plus(1, 0)]
        } else {
            [self.plus(0, -1), self.plus(0, 1)]
        }
    }

    /// The points up to half a square away, itself included, column by column.
    pub(super) fn around(self) -> impl Iterator<Item = Self> {
        (-1..=1).flat_map(move |dx| (-1..=1).map(move |dy| self.plus(dx, dy)))
    }
}

/// Left, right, up and down, in half squares.
pub(super) const DIRECTIONS: [(i32, i32); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

/// The size of a grid in squares.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Size {
    pub w: i32,
    pub h: i32,
}

impl Size {
    /// How many points there are in a row, border included.
    #[doc(alias = "sx")]
    pub(super) const fn columns(self) -> i32 {
        2 * self.w + 1
    }

    /// How many rows of points there are, border included.
    #[doc(alias = "sy")]
    pub(super) const fn rows(self) -> i32 {
        2 * self.h + 1
    }

    /// How many points there are, border included.
    pub(super) const fn points(self) -> usize {
        self.columns() as usize * self.rows() as usize
    }

    /// The number of squares.
    pub(super) const fn area(self) -> usize {
        self.w as usize * self.h as usize
    }

    /// Whether a point is on the grid or its border.
    #[doc(alias = "INGRID")]
    pub(super) const fn contains(self, at: Point) -> bool {
        at.x >= 0 && at.y >= 0 && at.x < self.columns() && at.y < self.rows()
    }

    /// Whether a point is on the grid and not on its border.
    #[doc(alias = "INUI")]
    pub(super) const fn is_inside(self, at: Point) -> bool {
        at.x > 0 && at.y > 0 && at.x < self.columns() - 1 && at.y < self.rows() - 1
    }

    /// The number of a point on the grid, row by row.
    pub(super) const fn index(self, at: Point) -> usize {
        at.y as usize * self.columns() as usize + at.x as usize
    }

    /// The point with a number.
    pub(super) const fn point(self, index: usize) -> Point {
        let columns = self.columns() as usize;
        Point::new((index % columns) as i32, (index / columns) as i32)
    }

    /// The point on the other side of `centre`, equally far away. `None` if it is
    /// outside the grid.
    #[doc(alias = "space_opposite_dot")]
    pub(super) const fn opposite(self, at: Point, centre: Point) -> Option<Point> {
        let opposite = Point::new(2 * centre.x - at.x, 2 * centre.y - at.y);
        if self.contains(opposite) {
            Some(opposite)
        } else {
            None
        }
    }

    /// Every other point of every other row, row by row, from a first one.
    #[doc(alias = "foreach_sub")]
    fn every_other(self, first: Point) -> impl Iterator<Item = Point> {
        (first.y..self.rows())
            .step_by(2)
            .flat_map(move |y| (first.x..self.columns()).step_by(2).map(move |x| (x, y)))
            .map(|(x, y)| Point::new(x, y))
    }

    /// The squares, row by row.
    #[doc(alias = "foreach_tile")]
    pub(super) fn squares(self) -> impl Iterator<Item = Point> {
        self.every_other(Point::new(1, 1))
    }

    /// The squares, column by column.
    pub(super) fn squares_by_column(self) -> impl Iterator<Item = Point> {
        (1..self.columns())
            .step_by(2)
            .flat_map(move |x| (1..self.rows()).step_by(2).map(move |y| Point::new(x, y)))
    }

    /// The vertical edges row by row, border included.
    pub(super) fn vertical_edges(self) -> impl Iterator<Item = Point> {
        self.every_other(Point::new(0, 1))
    }

    /// The horizontal edges row by row, border included.
    pub(super) fn horizontal_edges(self) -> impl Iterator<Item = Point> {
        self.every_other(Point::new(1, 0))
    }

    /// The number of a square among the squares, row by row.
    pub(super) const fn square_index(self, square: Point) -> usize {
        (square.y / 2) as usize * self.w as usize + (square.x / 2) as usize
    }

    /// The lines of a puzzle that isn't played yet: only the border.
    #[doc(alias = "blank_game")]
    pub(super) fn border_lines(self) -> Vec<bool> {
        (0..self.points())
            .map(|i| {
                let at = self.point(i);
                at.is_edge() && !self.is_inside(at)
            })
            .collect()
    }
}

/// The colour of a dot, and of the finished region around it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dot {
    /// All dots of generated puzzles are white.
    White,
    /// Only for puzzles that make a picture.
    #[doc(alias = "F_DOT_BLACK")]
    Black,
}

/// The dots of a puzzle, which never change.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Puzzle {
    pub size: Size,
    /// By point.
    dots: Vec<Option<Dot>>,
    /// Row by row.
    #[doc(alias = "dots")]
    places: Vec<Point>,
}

impl Puzzle {
    /// A puzzle with dots at the given places, row by row. They must be inside the
    /// grid.
    pub(super) fn new(size: Size, dots: &[(Point, Dot)]) -> Self {
        let mut by_point = vec![None; size.points()];
        for &(at, dot) in dots {
            by_point[size.index(at)] = Some(dot);
        }
        Self {
            size,
            dots: by_point,
            places: dots.iter().map(|&(at, _)| at).collect(),
        }
    }

    pub(super) fn dot(&self, at: Point) -> Option<Dot> {
        self.dots[self.size.index(at)]
    }

    /// Where the dots are, row by row.
    pub(super) fn places(&self) -> &[Point] {
        &self.places
    }
}

/// Finds the finished regions: those with a dot in the middle and no other dot,
/// that look the same upside down and have no lines inside. Returns the dot's
/// colour for each square in one, row by row.
#[doc(alias = "check_complete")]
pub(super) fn finished_regions(puzzle: &Puzzle, lines: &[bool]) -> Vec<Option<Dot>> {
    /// What the squares without lines in between make up.
    #[derive(Clone, Copy)]
    struct Region {
        /// The first and the last column and row, in half squares.
        #[doc(alias("minx", "miny"))]
        first: Point,
        #[doc(alias("maxx", "maxy"))]
        last: Point,
        /// The dot in the middle, unless something is wrong.
        #[doc(alias("valid", "colour"))]
        dot: Option<Dot>,
    }

    impl Region {
        /// The middle, if it is symmetric.
        #[doc(alias("cx", "cy"))]
        const fn centre(&self) -> Point {
            Point::new(
                i32::midpoint(self.first.x, self.last.x),
                i32::midpoint(self.first.y, self.last.y),
            )
        }
    }

    let size = puzzle.size;
    let has_line = |at: Point| lines[size.index(at)];
    let mut dsf = Dsf::new(size.area());
    for square in size.squares() {
        for (dx, dy) in [(0, 1), (1, 0)] {
            // The border always has lines.
            if !has_line(square.plus(dx, dy)) {
                let next = square.plus(2 * dx, 2 * dy);
                dsf.union(size.square_index(square), size.square_index(next));
            }
        }
    }
    let ids: Vec<usize> = (0..size.area()).map(|i| dsf.find(i)).collect();
    let id = |square: Point| ids[size.square_index(square)];

    let mut regions: Vec<Option<Region>> = vec![None; size.area()];
    for square in size.squares() {
        let region = regions[id(square)].get_or_insert(Region {
            first: square,
            last: square,
            dot: None,
        });
        region.first.x = region.first.x.min(square.x);
        region.first.y = region.first.y.min(square.y);
        region.last.x = region.last.x.max(square.x);
        region.last.y = region.last.y.max(square.y);
    }
    for (i, region) in regions.iter_mut().enumerate() {
        let Some(region) = region else { continue };
        let centre = region.centre();
        let mut touched = centre.around().filter(|at| at.is_square());
        if touched.all(|square| id(square) == i) {
            region.dot = puzzle.dot(centre);
        }
    }

    // Dots elsewhere than in the middle.
    for &at in puzzle.places() {
        for square in at.around().filter(|at| at.is_square()) {
            if let Some(region) = &mut regions[id(square)]
                && region.centre() != at
            {
                region.dot = None;
            }
        }
    }
    // Lines inside a region.
    for edge in size.vertical_edges().chain(size.horizontal_edges()) {
        if size.is_inside(edge) && has_line(edge) {
            let [one, other] = edge.beside();
            if id(one) == id(other)
                && let Some(region) = &mut regions[id(one)]
            {
                region.dot = None;
            }
        }
    }
    // Squares without a counterpart.
    for square in size.squares() {
        let i = id(square);
        if let Some(region) = &mut regions[i]
            && size
                .opposite(square, region.centre())
                .is_none_or(|opposite| id(opposite) != i)
        {
            region.dot = None;
        }
    }

    ids.iter()
        .map(|&i| regions[i].and_then(|region| region.dot))
        .collect()
}

/// Whether every square is in a finished region.
pub(super) fn is_solved(puzzle: &Puzzle, lines: &[bool]) -> bool {
    finished_regions(puzzle, lines).iter().all(Option::is_some)
}
