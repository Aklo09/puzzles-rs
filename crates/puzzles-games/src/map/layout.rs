//! Where the regions of a map are, down to the quarters of its squares.

use puzzles_core::random::RandomState;

use super::graph::Graph;

/// A side of a square, or the quarter of the square next to it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

/// The regions of a square's four quarters, by [`Side`]. If they aren't all the
/// same, a diagonal divides the square between two regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Quarters([usize; 4]);

impl Quarters {
    pub(super) const fn at(&self, side: Side) -> usize {
        self.0[side as usize]
    }

    pub(super) const fn is_divided(&self) -> bool {
        self.at(Side::Top) != self.at(Side::Bottom)
    }
}

/// A map: its regions, which of them touch, and where to draw marks.
///
/// Points are in half squares: (0, 0) is the map's top left corner and (1, 1)
/// the middle of its first square.
#[derive(Debug)]
pub(super) struct Layout {
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) squares: Vec<Quarters>,
    pub(super) graph: Graph,
    /// For each edge of the graph, a point on the border of the two regions.
    pub(super) borders: Vec<Option<(i32, i32)>>,
    /// For each region, a point inside.
    pub(super) centres: Vec<Option<(i32, i32)>>,
}

impl Layout {
    /// Lays out a map given as the region of each square. The description is
    /// the seed for smoothing the borders.
    pub(super) fn new(w: usize, regions: usize, map: &[usize], desc: &str) -> Self {
        let mut layout = Self {
            w,
            h: map.len() / w,
            squares: map.iter().map(|&region| Quarters([region; 4])).collect(),
            graph: Graph::new(w, regions, map),
            borders: Vec::new(),
            centres: Vec::new(),
        };
        layout.smooth(&mut RandomState::new(desc.as_bytes()));
        layout.place_marks();
        layout
    }

    /// Divides squares by a diagonal where the border has a step.
    // C: map.c, new_game()
    fn smooth(&mut self, rng: &mut RandomState) {
        let mut order: Vec<_> = (0..self.squares.len()).collect();
        rng.shuffle(&mut order);
        loop {
            let mut changed = false;
            for &square in &order {
                let (x, y) = (square % self.w, square / self.w);
                let quarters = self.squares[square];
                if x == 0 || x == self.w - 1 || y == 0 || y == self.h - 1 || quarters.is_divided() {
                    continue;
                }
                let region = quarters.at(Side::Top);
                let above = self.squares[square - self.w].at(Side::Bottom);
                let below = self.squares[square + self.w].at(Side::Top);
                let left = self.squares[square - 1].at(Side::Right);
                let right = self.squares[square + 1].at(Side::Left);
                // Two sides next to each other touch one region and the other
                // two another, and the square belongs to one of the two.
                if above != below
                    && (above == region || below == region)
                    && ((left == above && right == below) || (left == below && right == above))
                {
                    self.squares[square] = Quarters([above, below, left, right]);
                    changed = true;
                }
            }
            if !changed {
                break;
            }
        }
    }

    /// Finds the point of every border and of every region that is closest to
    /// the average of its points.
    // C: map.c, new_game()
    fn place_marks(&mut self) {
        let (edges, regions) = (self.graph.edges(), self.graph.regions());
        let farthest = (2 * (self.w + self.h) + 1) as f32;
        let mut classes = vec![Class::new(farthest); edges + regions];

        // Both passes must visit the points in the same order, for the
        // rounding and to pick the first of equally close ones.
        self.for_each_point(|class, point| classes[class].add(point));
        for class in &mut classes {
            class.finish();
        }
        self.for_each_point(|class, point| classes[class].compare(point));

        let point = |class: usize| classes[class].closest;
        self.borders = self
            .graph
            .pairs()
            .enumerate()
            .map(|(edge, (a, b))| {
                // Borders are found from their lower region only.
                point(edge).or_else(|| self.graph.edge(b, a).and_then(point))
            })
            .collect();
        self.centres = (edges..edges + regions).map(point).collect();
    }

    /// Calls a function with every point on the border of two regions, and
    /// every point inside a region, that a mark can go to. The first argument
    /// is the edge's index, or for a region its number after all the edges.
    fn for_each_point(&self, mut visit: impl FnMut(usize, (i32, i32))) {
        let mut mark = |a: usize, b: usize, point| {
            let class = if a == b {
                Some(self.graph.edges() + a)
            } else {
                self.graph.edge(a.min(b), a.max(b))
            };
            if let Some(class) = class {
                visit(class, point);
            }
        };
        for (square, quarters) in self.squares.iter().enumerate() {
            let (x, y) = (square % self.w, square / self.w);
            let (left, top) = (2 * x as i32, 2 * y as i32);
            let right = (x + 1 < self.w).then(|| &self.squares[square + 1]);
            let below = self.squares.get(square + self.w);

            if let Some(right) = right {
                let point = (left + 2, top + 1);
                mark(quarters.at(Side::Right), right.at(Side::Left), point);
            }
            if let Some(below) = below {
                let point = (left + 1, top + 2);
                mark(quarters.at(Side::Bottom), below.at(Side::Top), point);
            }
            mark(
                quarters.at(Side::Top),
                quarters.at(Side::Bottom),
                (left + 1, top + 1),
            );
            if let (Some(right), Some(below)) = (right, below) {
                let diagonal = &self.squares[square + self.w + 1];
                let corner = [
                    quarters.at(Side::Right),
                    right.at(Side::Left),
                    right.at(Side::Bottom),
                    diagonal.at(Side::Top),
                    diagonal.at(Side::Left),
                    below.at(Side::Right),
                    below.at(Side::Top),
                    quarters.at(Side::Bottom),
                ];
                if let Some(other) = regions_at_corner(corner) {
                    mark(corner[0], other, (left + 2, top + 2));
                }
            }
        }
    }
}

/// Given the regions around a corner of the grid, the one besides the first if
/// a border runs through the corner, or the first if there is no other. `None`
/// if three or more regions meet there, or two borders.
fn regions_at_corner(around: [usize; 8]) -> Option<usize> {
    let first = around[0];
    let Some(other) = around.into_iter().find(|&region| region != first) else {
        return Some(first);
    };
    let changes = (0..8).filter(|&i| around[i] != around[(i + 1) % 8]);
    let two_regions = around.iter().all(|&r| r == first || r == other);
    (two_regions && changes.count() == 2).then_some(other)
}

/// The points of one border or region.
#[derive(Clone, Debug)]
struct Class {
    /// Their sum, and after `finish` their average.
    x: f32,
    y: f32,
    points: i32,
    distance: f32,
    closest: Option<(i32, i32)>,
}

impl Class {
    const fn new(farthest: f32) -> Self {
        Self {
            x: 0.0,
            y: 0.0,
            points: 0,
            distance: farthest,
            closest: None,
        }
    }

    fn add(&mut self, (x, y): (i32, i32)) {
        self.x += x as f32;
        self.y += y as f32;
        self.points += 1;
    }

    fn finish(&mut self) {
        if self.points > 0 {
            self.x /= self.points as f32;
            self.y /= self.points as f32;
        }
    }

    fn compare(&mut self, (x, y): (i32, i32)) {
        let (dx, dy) = (x as f32 - self.x, y as f32 - self.y);
        // Not `hypot`, which rounds differently from C.
        let distance = (dx * dx + dy * dy).sqrt();
        if distance < self.distance {
            self.distance = distance;
            self.closest = Some((x, y));
        }
    }
}
