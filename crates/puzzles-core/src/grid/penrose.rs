//! Port of `third_party/puzzles-c/penrose.c` (upstream 616da16).
//!
//! Penrose tilings, by *combinatorial coordinates*: every triangle, which is half a tile,
//! is a part of a larger triangle, which is a part of an even larger one, and so on. The
//! list of their types says where in the infinite tiling a triangle is, and tables tell
//! how the list changes on the way to a neighbour. Simon Tatham describes the method at
//! <https://www.chiark.greenend.org.uk/~sgtatham/quasiblog/aperiodic-tilings/>.
//!
//! The edges of a triangle are numbered anticlockwise from its base.

use std::collections::{HashMap, VecDeque};
use std::ops::{Add, Mul, Sub};

use super::Grid;
use super::aperiodic::{Length, choose};
use super::builder::{Builder, Place};
use crate::game::GameError;
use crate::random::RandomState;

const TILE_SIZE: i32 = 100;

/// The two Penrose tilings.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Kind {
    /// Kites and darts.
    P2,
    /// Rhombs.
    P3,
}

impl Kind {
    /// Pixels for the units of the coordinates, across and down.
    ///
    /// Their ratio is close to that of the units, which isn't a fraction. The tiles of P2
    /// are larger, so that both kinds have about as many in a grid.
    const fn units(self) -> (i32, i32) {
        match self {
            Self::P2 => (44, 37),
            Self::P3 => (35, 30),
        }
    }

    const fn triangles(self) -> [Triangle; 4] {
        use Triangle::{A, B, C, D, U, V, X, Y};
        match self {
            Self::P2 => [A, B, U, V],
            Self::P3 => [C, D, X, Y],
        }
    }

    /// The area to fill, in the units of the coordinates.
    #[doc(alias = "api_size_penrose")]
    const fn area(self, w: i32, h: i32) -> Area {
        let (across, down) = self.units();
        // The tiling lies on its side: its x is down.
        Area {
            w: h as i64 * TILE_SIZE as i64 / down as i64,
            h: w as i64 * TILE_SIZE as i64 / across as i64,
        }
    }
}

/// Half a tile: of a kite (A, B), a dart (U, V), a thin rhomb (C, D) or a thick one
/// (X, Y). The two in each pair are mirror images.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Triangle {
    A,
    B,
    U,
    V,
    C,
    D,
    X,
    Y,
}

/// Where on an edge of a larger triangle a smaller one is.
#[derive(Clone, Copy, PartialEq, Eq)]
enum End {
    Left,
    /// The smaller triangle has all of the edge.
    Whole,
    Right,
}

/// What is on the other side of an edge.
enum Step {
    /// Another part of the same larger triangle, at one of its edges.
    Inside(Triangle, u8),
    /// The outside of the larger triangle, beyond one of its edges.
    Outside(u8, End),
}

impl Triangle {
    const fn letter(self) -> char {
        match self {
            Self::A => 'A',
            Self::B => 'B',
            Self::U => 'U',
            Self::V => 'V',
            Self::C => 'C',
            Self::D => 'D',
            Self::X => 'X',
            Self::Y => 'Y',
        }
    }

    /// The edge that is inside the tile, with the other half behind it.
    const fn inner_edge(self) -> u8 {
        match self {
            Self::A | Self::U => 2,
            Self::B | Self::V => 1,
            Self::C | Self::D | Self::X | Self::Y => 0,
        }
    }

    /// The larger triangles that this can be a part of.
    #[doc(alias = "penrose_valid_parents")]
    const fn parents(self) -> &'static [Self] {
        use Triangle::{A, B, C, D, U, V, X, Y};
        match self {
            A => &[A, B, V],
            B => &[A, B, U],
            U => &[A, U],
            V => &[B, V],
            C => &[C, X],
            D => &[D, Y],
            X => &[D, X, Y],
            Y => &[C, X, Y],
        }
    }

    /// How common it is in the tiling. The ratio of the two numbers, which follow each
    /// other in the Fibonacci sequence, is almost the golden ratio.
    const fn weight(self) -> u32 {
        match self {
            Self::A | Self::B | Self::X | Self::Y => 63_245_986,
            Self::C | Self::D | Self::U | Self::V => 39_088_169,
        }
    }

    /// What is beyond an edge of a part of this triangle. `None` if it has no such part.
    #[doc(alias = "transition")]
    const fn step(self, part: Self, edge: u8) -> Option<Step> {
        use End::{Left, Right, Whole};
        use Step::{Inside, Outside};
        use Triangle::{A, B, C, D, U, V, X, Y};
        let steps = match (self, part) {
            (A, A) => [Outside(2, Left), Outside(0, Whole), Inside(B, 1)],
            (A, B) => [Inside(U, 1), Inside(A, 2), Outside(1, Right)],
            (A, U) => [Outside(2, Right), Inside(B, 0), Outside(1, Left)],
            (B, A) => [Inside(V, 2), Outside(2, Left), Inside(B, 1)],
            (B, B) => [Outside(1, Right), Inside(A, 2), Outside(0, Whole)],
            (B, V) => [Outside(1, Left), Outside(2, Right), Inside(A, 0)],
            (U, B) => [Inside(U, 1), Outside(2, Whole), Outside(0, Right)],
            (U, U) => [Outside(1, Whole), Inside(B, 0), Outside(0, Left)],
            (V, A) => [Inside(V, 2), Outside(0, Left), Outside(1, Whole)],
            (V, V) => [Outside(2, Whole), Outside(0, Right), Inside(A, 0)],
            (C, C) => [Outside(1, Right), Inside(Y, 1), Outside(0, Whole)],
            (C, Y) => [Outside(2, Whole), Inside(C, 1), Outside(1, Left)],
            (D, D) => [Outside(2, Left), Outside(0, Whole), Inside(X, 2)],
            (D, X) => [Outside(1, Whole), Outside(2, Right), Inside(D, 2)],
            (X, C) => [Outside(2, Right), Inside(Y, 1), Inside(X, 1)],
            (X, X) => [Outside(1, Whole), Inside(C, 2), Outside(0, Left)],
            (X, Y) => [Outside(0, Right), Inside(C, 1), Outside(2, Left)],
            (Y, D) => [Outside(1, Left), Inside(Y, 2), Inside(X, 2)],
            (Y, X) => [Outside(0, Left), Outside(1, Right), Inside(D, 2)],
            (Y, Y) => [Outside(2, Whole), Outside(0, Right), Inside(D, 1)],
            _ => return None,
        };
        let [base, right, left] = steps;
        Some(match edge {
            0 => base,
            1 => right,
            _ => left,
        })
    }

    /// The part of this triangle at one of its edges, and which edge of the part that is.
    ///
    /// The end is that of the triangle on the other side. `None` if the edge isn't
    /// divided in this way.
    #[doc(alias = "transition_in")]
    #[expect(clippy::match_same_arms, reason = "a table, which is in order")]
    const fn part_at(self, edge: u8, end: End) -> Option<(Self, u8)> {
        use End::{Left, Right, Whole};
        use Triangle::{A, B, C, D, U, V, X, Y};
        Some(match (self, edge, end) {
            (A, 0, Whole) => (A, 1),
            (A, 1, Left) => (B, 2),
            (A, 1, Right) => (U, 2),
            (A, 2, Left) => (U, 0),
            (A, 2, Right) => (A, 0),
            (B, 0, Whole) => (B, 2),
            (B, 1, Left) => (B, 0),
            (B, 1, Right) => (V, 0),
            (B, 2, Left) => (V, 1),
            (B, 2, Right) => (A, 1),
            (U, 0, Left) => (B, 2),
            (U, 0, Right) => (U, 2),
            (U, 1, Whole) => (U, 0),
            (U, 2, Whole) => (B, 1),
            (V, 0, Left) => (V, 1),
            (V, 0, Right) => (A, 1),
            (V, 1, Whole) => (A, 2),
            (V, 2, Whole) => (V, 0),
            (C, 0, Whole) => (C, 2),
            (C, 1, Left) => (C, 0),
            (C, 1, Right) => (Y, 2),
            (C, 2, Whole) => (Y, 0),
            (D, 0, Whole) => (D, 1),
            (D, 1, Whole) => (X, 0),
            (D, 2, Left) => (X, 1),
            (D, 2, Right) => (D, 0),
            (X, 0, Left) => (Y, 0),
            (X, 0, Right) => (X, 2),
            (X, 1, Whole) => (X, 0),
            (X, 2, Left) => (C, 0),
            (X, 2, Right) => (Y, 2),
            (Y, 0, Right) => (X, 0),
            (Y, 0, Left) => (Y, 1),
            (Y, 1, Left) => (X, 1),
            (Y, 1, Right) => (D, 0),
            (Y, 2, Whole) => (Y, 0),
            _ => return None,
        })
    }

    /// The direction and length of its base, if its tile's long sides are 1.
    const fn base(self) -> Point {
        Point(match self {
            Self::A | Self::B | Self::C | Self::D => [0, 0, 1, -1],
            Self::U | Self::V => [1, 0, 0, 0],
            Self::X | Self::Y => [1, 0, 1, -1],
        })
    }

    /// How the direction and length change after an edge.
    #[doc(alias = "penrose_triangle_post_edge")]
    const fn turn_after(self, edge: usize) -> Point {
        Point(match self {
            Self::A | Self::B | Self::C | Self::D => {
                [[-1, 1, 0, 1], [-1, 1, -1, 1], [-1, 1, 0, 0]][edge]
            }
            Self::U | Self::V | Self::X | Self::Y => {
                [[0, -1, 1, 0], [0, 0, 1, 0], [-1, 0, 0, 1]][edge]
            }
        })
    }
}

/// A point in the plane, as a complex number: the sum of these times 1, t, t² and t³,
/// where t is a tenth of a turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
struct Point([i32; 4]);

impl Point {
    const ONE: Self = Self([1, 0, 0, 0]);

    /// Turns by a tenth, where t⁴ = t³ - t² + t - 1.
    const fn turned(self) -> Self {
        let [a, b, c, d] = self.0;
        Self([-d, a + d, b - d, c + d])
    }

    /// How far to the right it is.
    const fn x(self) -> Length<5> {
        let [a, b, c, d] = self.0;
        Length(4 * a + b - c + d, b + c - d)
    }

    /// How far up it is.
    const fn y(self) -> Length<5> {
        let [_, b, c, d] = self.0;
        Length(2 * b + c + d, c + d)
    }
}

impl Add for Point {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + other.0[i]))
    }
}

impl Sub for Point {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] - other.0[i]))
    }
}

impl Mul for Point {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        let scaled = |by: i32| Self(self.0.map(|n| n * by));
        let [a, b, c, d] = other.0.map(scaled);
        ((d.turned() + c).turned() + b).turned() + a
    }
}

/// The rectangle to fill, whose middle is at 0.
struct Area {
    w: i64,
    h: i64,
}

impl Area {
    fn contains(&self, triangle: &Placed) -> bool {
        let (left, top) = (-(self.w / 2), self.h / 2);
        let is_inside = |corner: &Point| {
            corner.x().is_within(left, left + self.w) && corner.y().is_within(top - self.h, top)
        };
        triangle.corners.iter().all(is_inside)
    }
}

/// Where the first triangle is: what a grid description says.
#[doc(alias = "PenrosePatchParams")]
struct Start {
    /// The direction of the first triangle's base, in tenths of a turn.
    direction: u8,
    /// The corner of the first triangle that is in the middle of the grid.
    corner: u8,
    /// The first triangle, and the larger ones that it is a part of.
    levels: Vec<Triangle>,
}

impl Start {
    fn parse(desc: &str, kind: Kind) -> Result<Self, GameError> {
        let mut chars = desc.chars();
        let direction = chars
            .next()
            .ok_or(GameError::new("empty grid description"))?;
        let direction = direction.to_digit(10).ok_or(GameError::new(
            "expected digit at start of grid description",
        ))?;
        let corner = chars.next().and_then(|c| c.to_digit(3));
        let corner = corner.ok_or(GameError::new(
            "expected digit as second char of grid description",
        ))?;
        let levels = chars.map(|c| {
            let triangles = kind.triangles();
            triangles
                .into_iter()
                .find(|triangle| triangle.letter() == c)
        });
        let levels = levels.collect::<Option<Vec<_>>>();
        let levels = levels.ok_or(GameError::new("expected tile letter in grid description"))?;
        if levels.is_empty() {
            return Err(GameError::new("expected at least one coordinate"));
        }
        if !levels.is_sorted_by(|part, parent| part.parents().contains(parent)) {
            return Err(GameError::new("invalid pair of consecutive coordinates"));
        }
        Ok(Self {
            direction: direction as u8,
            corner: corner as u8,
            levels,
        })
    }

    fn random(kind: Kind, rng: &mut RandomState) -> Self {
        let triangles = kind.triangles();
        let first = choose(&triangles, Triangle::weight, rng).unwrap_or(triangles[0]);
        let corner = rng.upto(3) as u8;
        let direction = rng.upto(10) as u8;
        Self {
            direction,
            corner,
            levels: vec![first],
        }
    }
}

/// Makes a random description of a grid.
#[doc(alias = "grid_new_desc_penrose")]
pub(super) fn new_desc(kind: Kind, w: i32, h: i32, rng: &mut RandomState) -> String {
    let start = Start::random(kind, rng);
    let head = format!("{}{}", start.direction, start.corner);
    // Going over the whole grid finds out how many levels it needs.
    let mut walker = Walker {
        levels: start.levels.clone(),
        rng: Some(rng),
        spare: None,
    };
    // Only wrong tables could make this fail.
    let _ = walker.visit(&start, &kind.area(w, h), |_| ());
    let levels = walker.levels.iter().map(|triangle| triangle.letter());
    head + &levels.collect::<String>()
}

/// Checks a description without making its grid.
#[doc(alias = "grid_validate_desc_penrose")]
pub(super) fn validate_desc(kind: Kind, desc: &str) -> Result<(), GameError> {
    Start::parse(desc, kind).map(drop)
}

/// Makes the grid of a description.
#[doc(alias = "grid_new_penrose")]
pub(super) fn build(kind: Kind, w: i32, h: i32, desc: &str) -> Result<Grid, GameError> {
    let start = Start::parse(desc, kind)?;
    let area = kind.area(w, h);
    let (across, down) = kind.units();
    let (left, top) = ((area.w / 2) as i32, (area.h / 2) as i32);
    let mut builder = Builder::default();
    let mut walker = Walker {
        levels: start.levels.clone(),
        rng: None,
        spare: None,
    };
    let is_done = walker.visit(&start, &area, |corners| {
        let place = |corner: Point| -> Place {
            (
                top * across + corner.y().pixels(across),
                left * down + corner.x().pixels(down),
            )
        };
        let mut dots = corners.map(|corner| builder.dot(place(corner))).to_vec();
        // Lying on its side turned the tiling over.
        dots.reverse();
        builder.add_face(dots);
    });
    is_done.ok_or(GameError::new("invalid coordinates"))?;
    builder.trim();
    let mut grid = builder.finish(TILE_SIZE)?;
    grid.centre_in(w * TILE_SIZE, h * TILE_SIZE);
    Ok(grid)
}

/// A triangle in the plane.
struct Placed {
    corners: [Point; 3],
    /// Its type and those of the larger triangles, as far as they were needed.
    levels: Vec<Triangle>,
    /// Whether its tile is done.
    is_reported: bool,
}

impl Placed {
    /// Places a triangle with the start and end of one of its edges.
    #[doc(alias = "penrose_place")]
    fn new(levels: Vec<Triangle>, edge: usize, start: Point, end: Point) -> Self {
        let mut corners = [start; 3];
        let mut side = end - start;
        let mut corner = start;
        for i in 0..3 {
            let edge = (edge + i) % 3;
            corners[edge] = corner;
            corner = corner + side;
            side = side * levels[0].turn_after(edge);
        }
        Self {
            corners,
            levels,
            is_reported: false,
        }
    }

    /// The two corners after the inner edge's start, going around the tile.
    fn outer_corners(&self) -> [Point; 2] {
        let edge = usize::from(self.levels[0].inner_edge());
        [1, 2].map(|i| self.corners[(edge + i) % 3])
    }
}

/// Finds the neighbours of triangles.
#[doc(alias = "PenroseContext")]
struct Walker<'a> {
    /// The levels of the first triangle. All others have the same ones further up, so
    /// that what was once chosen stays so.
    levels: Vec<Triangle>,
    /// Chooses levels that aren't known yet.
    rng: Option<&'a mut RandomState>,
    /// The same for descriptions with too few levels.
    spare: Option<RandomState>,
}

impl Walker<'_> {
    /// Gives a triangle at least `count` levels.
    #[doc(alias = "penrosectx_extend_coords")]
    fn extend(&mut self, levels: &mut Vec<Triangle>, count: usize) {
        while let Some(last) = self.levels.last().filter(|_| self.levels.len() < count) {
            let rng = match &mut self.rng {
                Some(rng) => rng,
                None => self.spare.get_or_insert_with(|| RandomState::new(b"dummy")),
            };
            let parents = last.parents();
            let parent = choose(parents, Triangle::weight, rng).unwrap_or(parents[0]);
            self.levels.push(parent);
        }
        if levels.len() < count {
            levels.extend_from_slice(&self.levels[levels.len()..count]);
        }
    }

    /// Changes the levels of a triangle to those of its neighbour at an edge. Returns
    /// which edge of the neighbour that is.
    #[doc(alias = "penrosectx_step")]
    fn step(&mut self, levels: &mut Vec<Triangle>, mut edge: u8) -> Option<u8> {
        // Go up until both have the same larger triangle.
        let mut ends = Vec::new();
        loop {
            let depth = ends.len();
            self.extend(levels, depth + 2);
            match levels[depth + 1].step(levels[depth], edge)? {
                Step::Inside(part, its_edge) => {
                    levels[depth] = part;
                    edge = its_edge;
                    break;
                }
                Step::Outside(its_edge, end) => {
                    ends.push(end);
                    edge = its_edge;
                }
            }
        }
        while let Some(end) = ends.pop() {
            let depth = ends.len();
            (levels[depth], edge) = levels[depth + 1].part_at(edge, end)?;
        }
        Some(edge)
    }

    /// Goes to all triangles in the area, starting in the middle, and reports each tile
    /// when both of its halves are found.
    ///
    /// `None` if a triangle has no neighbour, which valid levels always have.
    #[doc(alias = "penrosectx_generate")]
    fn visit(
        &mut self,
        start: &Start,
        area: &Area,
        mut report: impl FnMut([Point; 4]),
    ) -> Option<()> {
        let base = (0..start.direction).fold(Point::ONE, |p, _| p.turned());
        let base = start.levels[0].base() * base;
        let mut first = Placed::new(start.levels.clone(), 0, Point::default(), base);
        let origin = first.corners[usize::from(start.corner)];
        first.corners = first.corners.map(|corner| corner - origin);
        if !area.contains(&first) {
            return Some(());
        }

        // Two corners tell where a triangle is.
        let key = |placed: &Placed| [placed.corners[0], placed.corners[1]];
        let mut found = HashMap::from([(key(&first), 0)]);
        let mut all = vec![first];
        let mut queue = VecDeque::from([0]);
        while let Some(index) = queue.pop_front() {
            let inner_edge = all[index].levels[0].inner_edge();
            for edge in 0..3 {
                let here = &all[index];
                let mut levels = here.levels.clone();
                let its_edge = self.step(&mut levels, edge)?;
                let edge_start = usize::from(edge);
                let (start, end) = (here.corners[edge_start], here.corners[(edge_start + 1) % 3]);
                let next = Placed::new(levels, usize::from(its_edge), end, start);
                if !area.contains(&next) {
                    continue;
                }
                let Some(&other) = found.get(&key(&next)) else {
                    found.insert(key(&next), all.len());
                    queue.push_back(all.len());
                    all.push(next);
                    continue;
                };
                if edge == inner_edge && !here.is_reported && !all[other].is_reported {
                    let [a, b] = here.outer_corners();
                    let [c, d] = all[other].outer_corners();
                    report([a, b, c, d]);
                    all[index].is_reported = true;
                    all[other].is_reported = true;
                }
            }
        }
        Some(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn steps_can_be_undone() {
        let mut rng = RandomState::new(b"steps");
        for round in 0..100 {
            let kind = if round % 2 == 0 { Kind::P2 } else { Kind::P3 };
            let mut levels = Start::random(kind, &mut rng).levels;
            let mut choices = rng.clone();
            let mut walker = Walker {
                levels: levels.clone(),
                rng: Some(&mut rng),
                spare: None,
            };
            for _ in 0..200 {
                let edge = choices.upto(3) as u8;
                let before = levels.clone();
                let its_edge = walker.step(&mut levels, edge).unwrap();
                let mut again = levels.clone();
                assert_eq!(walker.step(&mut again, its_edge), Some(edge), "{before:?}");
                assert!(again.starts_with(&before), "{before:?}");
                // The inner edge of a tile leads to its other half.
                let is_inner = edge == before[0].inner_edge();
                assert_eq!(is_inner, its_edge == levels[0].inner_edge());
            }
        }
    }
}
