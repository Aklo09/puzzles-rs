//! Where in a face there is the most room, and which edge is nearest to a point.

use super::{Dot, EdgeId, FaceId, Grid};

/// The largest circle that fits in a face.
///
/// Its centre is the best place for a number or a symbol.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Incentre {
    /// How far to the right the centre is, in the grid's own units.
    pub x: i32,
    /// How far down the centre is.
    pub y: i32,
    /// The radius of the circle, before the centre was rounded.
    pub radius: f64,
}

/// A point that isn't rounded.
type Point = (f64, f64);

/// Something that a circle can touch.
#[derive(Clone, Copy)]
enum Limit {
    /// The line through two corners.
    Line(Point, Point),
    Corner(Point),
}

impl Grid {
    /// Finds the largest circle in a face.
    ///
    /// This takes a while for faces with many corners, so keep the result if you need it
    /// again. If several places are equally good, as in a long rectangle, it is one of
    /// them, not always the one in the middle.
    ///
    /// # Panics
    ///
    /// Panics if the face isn't in the grid.
    ///
    /// ```
    /// use puzzles_core::grid::{FaceId, Grid, Tiling};
    ///
    /// let grid = Grid::new(Tiling::Square, 3, 3, None)?;
    /// let middle = grid.incentre(FaceId::new(4));
    /// assert_eq!((middle.x, middle.y, middle.radius), (30, 30, 10.0));
    /// # Ok::<(), puzzles_core::game::GameError>(())
    /// ```
    #[doc(alias = "grid_find_incentre")]
    #[must_use]
    pub fn incentre(&self, face: FaceId) -> Incentre {
        let face = &self[face];
        let corners: Vec<_> = face.dots.iter().map(|&dot| point(&self[dot])).collect();
        let next = corners.iter().cycle().skip(1);
        let lines = corners.iter().zip(next);
        let lines = lines.map(|(&a, &b)| Limit::Line(a, b));
        let limits: Vec<_> = lines
            .chain(corners.iter().map(|&corner| Limit::Corner(corner)))
            .collect();
        // Unlike the lines above, these have the direction of the edge.
        let edges: Vec<_> = face
            .edges
            .iter()
            .map(|&edge| self[edge].dots.map(|dot| point(&self[dot])))
            .collect();

        // The best circle touches three of the limits. If it only touched two, there
        // would be room for a larger one next to it.
        let mut best = (0.0, 0.0);
        let mut most = 0.0;
        for (i, &first) in limits.iter().enumerate() {
            for (j, &second) in limits.iter().enumerate().skip(i + 1) {
                for &third in &limits[j + 1..] {
                    for centre in equidistant([first, second, third]).into_iter().flatten() {
                        if !is_inside(centre, &edges) {
                            continue;
                        }
                        let room = square_of_room(centre, &corners, &edges);
                        if most < room {
                            most = room;
                            best = centre;
                        }
                    }
                }
            }
        }
        Incentre {
            x: (best.0 + 0.5) as i32,
            y: (best.1 + 0.5) as i32,
            radius: most.sqrt(),
        }
    }

    /// Finds the edge that a click at a place means.
    ///
    /// Returns `None` if there is no edge beside the place, or if it is further away than
    /// half the edge's length.
    #[doc(alias = "grid_nearest_edge")]
    #[must_use]
    pub fn nearest_edge(&self, x: i32, y: i32) -> Option<EdgeId> {
        let square = |a: (i128, i128), b: (i128, i128)| (a.0 - b.0).pow(2) + (a.1 - b.1).pow(2);
        let click = (i128::from(x), i128::from(y));
        let mut nearest: Option<(EdgeId, f64)> = None;
        for (index, edge) in self.edges.iter().enumerate() {
            let [a, b] = edge
                .dots
                .map(|dot| (i128::from(self[dot].x), i128::from(self[dot].y)));
            // Beside the edge, the triangle with the click has no wide angle at its ends.
            let (length, to_a, to_b) = (square(a, b), square(a, click), square(b, click));
            if to_a >= length + to_b || to_b >= length + to_a {
                continue;
            }
            // Twice the area of the triangle.
            let area = a.0 * b.1 - b.0 * a.1 + b.0 * click.1 - click.0 * b.1 + click.0 * a.1
                - a.0 * click.1;
            let distance = area.abs() as f64 / (length as f64).sqrt();
            if 4.0 * (distance * distance) > length as f64 {
                continue;
            }
            if nearest.is_none_or(|(_, least)| distance < least) {
                nearest = Some((EdgeId::new(index), distance));
            }
        }
        nearest.map(|(edge, _)| edge)
    }
}

fn point(dot: &Dot) -> Point {
    (f64::from(dot.x), f64::from(dot.y))
}

/// The centres of circles that touch three limits, of which lines come first.
///
/// The arithmetic is C's, step by step, so that the rounding is too.
fn equidistant(limits: [Limit; 3]) -> [Option<Point>; 2] {
    use Limit::{Corner, Line};
    match limits {
        [Line(a1, a2), Line(b1, b2), Line(c1, c2)] => {
            // (x - x1) dy - (y - y1) dx = r |(dx, dy)| for each line.
            let row = |a, b| {
                let (dx, dy) = minus(b, a);
                [dy, -dx, -length(dx, dy), a.0 * dy - a.1 * dx]
            };
            [solve3([row(a1, a2), row(b1, b2), row(c1, c2)]), None]
        }
        [Line(a1, a2), Line(b1, b2), Corner(corner)] => two_lines((a1, a2), (b1, b2), corner),
        [Line(a, b), Corner(c), Corner(d)] => line_and_corners((a, b), c, d),
        [Corner(a), Corner(b), Corner(c)] => {
            // 2x dx + 2y dy = dx² + dy² + 2 x1 dx + 2 y1 dy for the lines in the middle.
            let row = |a: Point, b: Point| {
                let (dx, dy) = minus(b, a);
                let sum = dx * dx + dy * dy + 2.0 * a.0 * dx + 2.0 * a.1 * dy;
                [2.0 * dx, 2.0 * dy, sum]
            };
            [solve2([row(a, b), row(b, c)]), None]
        }
        // They are in order.
        _ => [None, None],
    }
}

fn minus(a: Point, b: Point) -> Point {
    (a.0 - b.0, a.1 - b.1)
}

fn length(dx: f64, dy: f64) -> f64 {
    (dx * dx + dy * dy).sqrt()
}

/// A number that depends on `t`: the first part times `t`, plus the second.
type Linear = [f64; 2];

/// The centres of circles that touch two lines and a corner.
fn two_lines(a: (Point, Point), b: (Point, Point), corner: Point) -> [Option<Point>; 2] {
    // a x + b y + c r = d for both lines.
    let row = |(start, end): (Point, Point)| {
        let (dx, dy) = minus(end, start);
        [dy, -dx, -length(dx, dy), start.0 * dy - start.1 * dx]
    };
    let (a, b) = (row(a), row(b));
    // Without r, that is the line in the middle between them.
    let middle = [0, 1, 3].map(|i| a[i] * b[2] - b[i] * a[2]);
    // One of x and y is t.
    let (x, y): (Linear, Linear) = if middle[0].abs() < middle[1].abs() {
        ([1.0, 0.0], [-middle[0] / middle[1], middle[2] / middle[1]])
    } else {
        ([-middle[1] / middle[0], middle[2] / middle[0]], [1.0, 0.0])
    };
    let r = [
        -(a[0] * x[0] + a[1] * y[0]) / a[2],
        (a[3] - a[0] * x[1] - a[1] * y[1]) / a[2],
    ];
    // The distance from the corner is r too.
    let mut q = [-r[0] * r[0], -2.0 * r[0] * r[1], -r[1] * r[1]];
    for (along, corner) in [(x, corner.0), (y, corner.1)] {
        q[0] += along[0] * along[0];
        q[1] += 2.0 * along[0] * (along[1] - corner);
        q[2] += (along[1] - corner) * (along[1] - corner);
    }
    at_roots(q, x, y)
}

/// The centres of circles that touch a line and two corners.
fn line_and_corners((start, end): (Point, Point), a: Point, b: Point) -> [Option<Point>; 2] {
    // They are on the line in the middle between the corners.
    let (dx, dy) = minus(b, a);
    let apart = length(dx, dy);
    let x = [-dy / apart, f64::midpoint(a.0, b.0)];
    let y = [dx / apart, f64::midpoint(a.1, b.1)];
    let half = 0.5 * apart;
    // The distance from the line.
    let (dx, dy) = minus(end, start);
    let side = length(dx, dy);
    let r = [
        (x[0] * dy - y[0] * dx) / side,
        ((x[1] - start.0) * dy - (y[1] - start.1) * dx) / side,
    ];
    // The distance from the corners is the same.
    let q = [
        r[0] * r[0] - 1.0,
        2.0 * r[0] * r[1],
        r[1] * r[1] - half * half,
    ];
    at_roots(q, x, y)
}

/// The points at both `t` for which `q[0] t² + q[1] t + q[2]` is 0.
fn at_roots(q: [f64; 3], x: Linear, y: Linear) -> [Option<Point>; 2] {
    let discriminant = q[1] * q[1] - 4.0 * q[0] * q[2];
    // Not a number if `q` isn't.
    if discriminant >= 0.0 {
        let root = discriminant.sqrt();
        [root, -root].map(|root| {
            let t = (-q[1] + root) / (2.0 * q[0]);
            Some((x[0] * t + x[1], y[0] * t + y[1]))
        })
    } else {
        [None, None]
    }
}

/// Solves two equations `a x + b y = c`.
#[doc(alias = "solve_2x2_matrix")]
fn solve2([[a, b, u], [c, d, v]]: [[f64; 3]; 2]) -> Option<Point> {
    let det = a * d - b * c;
    if det == 0.0 {
        return None;
    }
    let inverse = [d / det, -b / det, -c / det, a / det];
    Some((
        inverse[0] * u + inverse[1] * v,
        inverse[2] * u + inverse[3] * v,
    ))
}

/// Solves three equations `a x + b y + c r = d` for `x` and `y`.
#[doc(alias = "solve_3x3_matrix")]
fn solve3([[a, b, c, u], [d, e, f, v], [g, h, i, w]]: [[f64; 4]; 3]) -> Option<Point> {
    let det = a * e * i + b * f * g + c * d * h - a * f * h - b * d * i - c * e * g;
    if det == 0.0 {
        return None;
    }
    let x = [
        (e * i - f * h) / det,
        (c * h - b * i) / det,
        (b * f - c * e) / det,
    ];
    let y = [
        (f * g - d * i) / det,
        (a * i - c * g) / det,
        (c * d - a * f) / det,
    ];
    Some((
        x[0] * u + x[1] * v + x[2] * w,
        y[0] * u + y[1] * v + y[2] * w,
    ))
}

/// Whether a point is in a face, which has an odd number of edges on its right then.
fn is_inside((x, y): Point, edges: &[[Point; 2]]) -> bool {
    let crossed = edges.iter().filter(|&&[start, end]| {
        if !((y >= start.1 && y < end.1) || (y >= end.1 && y < start.1)) {
            return false;
        }
        let (mut across, mut down) = minus(end, start);
        if down < 0.0 {
            (across, down) = (-across, -down);
        }
        (x - start.0) * down >= (y - start.1) * across
    });
    crossed.count() % 2 == 1
}

/// The square of the distance from a point to the nearest edge or corner.
fn square_of_room(point: Point, corners: &[Point], edges: &[[Point; 2]]) -> f64 {
    let mut least = f64::INFINITY;
    let mut limit = |room: f64| {
        if least > room {
            least = room;
        }
    };
    for &corner in corners {
        let (dx, dy) = minus(point, corner);
        limit(dx * dx + dy * dy);
    }
    for &[start, end] in edges {
        let (dx, dy) = minus(end, start);
        let (px, py) = minus(point, start);
        let along = px * dx + py * dy;
        let square = dx * dx + dy * dy;
        // Only if the nearest point of the line is between the ends.
        if 0.0 < along && along < square {
            let beside = px * dy - py * dx;
            limit(beside * beside / square);
        }
    }
    least
}
