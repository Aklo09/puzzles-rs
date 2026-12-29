//! Points with fractions as coordinates, and which lines between them cross.

use std::f64::consts::PI;

use super::PREFERRED_TILE_SIZE;

/// A point of the plane, in squares from the top left corner of the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Point {
    /// The numerator of the distance from the left.
    pub x: i64,
    /// The numerator of the distance from the top.
    pub y: i64,
    /// The denominator of both, above 0 on the board.
    #[doc(alias = "d")]
    pub denominator: i64,
}

impl Point {
    /// The numerators of the vector to another point. Its denominator is the
    /// product of both.
    fn to(self, other: Self) -> (i64, i64) {
        let scale = |a: i64, b: i64| {
            b.wrapping_mul(self.denominator)
                .wrapping_sub(a.wrapping_mul(other.denominator))
        };
        (scale(self.x, other.x), scale(self.y, other.y))
    }

    /// In pixels, for a number of pixels a square.
    pub(super) fn pixels(self, tilesize: i64) -> (i64, i64) {
        // Only a typed-in move that overflows can make the denominator 0.
        let scale = |v: i64| {
            let scaled = v.wrapping_mul(tilesize);
            scaled.checked_div(self.denominator).unwrap_or(0)
        };
        (scale(self.x), scale(self.y))
    }

    /// The point on the way to another at a part of the way, from 0 to 1.
    #[doc(alias = "mix")]
    pub(super) fn towards(self, other: Self, part: f32) -> Self {
        let (dx, dy) = self.to(other);
        let mix =
            |v: i64, d: i64| (v.wrapping_mul(other.denominator) as f32 + part * d as f32) as i64;
        Self {
            x: mix(self.x, dx),
            y: mix(self.y, dy),
            denominator: self.denominator.wrapping_mul(other.denominator),
        }
    }

    /// Which way another point is, and how far, squared and rounded down. `None`
    /// if it is in the same place.
    #[doc(alias = "normsq")]
    pub(super) fn direction(self, other: Self) -> Option<((i64, i64), f32)> {
        let (dx, dy) = self.to(other);
        if (dx, dy) == (0, 0) {
            return None;
        }
        let denominator = self.denominator.wrapping_mul(other.denominator);
        let square = dot((dx, dy), (dx, dy));
        let distance = square.checked_div(denominator.wrapping_mul(denominator));
        Some(((dx, dy), distance.unwrap_or(0) as f32))
    }
}

#[doc(alias = "dotprod64")]
const fn dot(a: (i64, i64), b: (i64, i64)) -> i64 {
    a.0.wrapping_mul(b.0).wrapping_add(a.1.wrapping_mul(b.1))
}

/// Whether two points are strictly on the same side of a line, and whether both
/// are on it.
fn sides(line: (Point, Point), points: (Point, Point)) -> (bool, bool) {
    let (dx, dy) = line.0.to(line.1);
    let normal = (dy.wrapping_neg(), dx);
    let a = dot(line.0.to(points.0), normal).signum();
    let b = dot(line.0.to(points.1), normal).signum();
    (a == b && a != 0, a == 0 && b == 0)
}

/// Whether two lines between points have a point in common, their ends included.
#[doc(alias = "cross")]
pub(super) fn do_cross(a: (Point, Point), b: (Point, Point)) -> bool {
    let (is_beside, is_along) = sides(a, b);
    if is_beside {
        return false;
    }
    if is_along {
        // Do they overlap?
        let line = a.0.to(a.1);
        let from = dot(a.0.to(b.0), line);
        let to = dot(a.0.to(b.1), line);
        let length = dot(line, line);
        if (from < 0 && to < 0) || (from > length && to > length) {
            return false;
        }
    }
    !sides(b, a).0
}

/// Points in a circle on a board of a width in squares, clockwise from the top.
///
/// `sin` and `cos` are the system's, as in C. On macOS they put one point a 64th of a
/// square lower than elsewhere, with 48, 54, 81, 84 and some numbers of points from
/// 210.
#[doc(alias = "make_circle")]
pub(super) fn circle(points: usize, width: i64) -> Vec<Point> {
    let denominator = i64::from(PREFERRED_TILE_SIZE);
    let centre = (denominator * width / 2) as f64;
    // Leaves some space outside.
    let radius = (denominator * width * 3 / 7) as f64;
    (0..points)
        .map(|i| {
            let angle = (i * 2) as f64 * PI / points as f64;
            let x = radius * angle.sin();
            let y = -radius * angle.cos();
            Point {
                x: (centre + x + 0.5) as i64,
                y: (centre + y + 0.5) as i64,
                denominator,
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::width;
    use super::*;

    fn at(x: i64, y: i64) -> Point {
        let denominator = 1;
        Point { x, y, denominator }
    }

    #[test]
    fn lines_that_touch_cross() {
        let line = (at(0, 0), at(4, 4));
        assert!(do_cross(line, (at(0, 4), at(4, 0))));
        assert!(do_cross(line, (at(2, 2), at(4, 0))), "an end on the line");
        assert!(do_cross(line, (at(3, 3), at(9, 9))), "an overlap");
        assert!(!do_cross(line, (at(5, 5), at(9, 9))), "a gap");
        assert!(!do_cross(line, (at(0, 1), at(3, 4))), "parallel");
        assert!(!do_cross(line, (at(9, 0), at(3, 2))), "too short");
        let half = Point {
            x: 1,
            y: 1,
            denominator: 2,
        };
        assert!(do_cross(line, (half, half)));
    }

    #[test]
    fn huge_coordinates_do_not_panic() {
        let huge = Point {
            x: i64::MAX,
            y: i64::MIN,
            denominator: i64::MAX,
        };
        let two_to_32 = Point {
            x: 1,
            y: 1,
            denominator: 1 << 32,
        };
        for a in [huge, two_to_32, at(1, 2)] {
            for b in [huge, two_to_32, at(1, 2)] {
                do_cross((a, b), (b, a));
                a.direction(b);
                a.towards(b, 0.5).pixels(64);
            }
        }
    }

    /// Pins the circles, so that a system whose `sin` or `cos` gives others shows.
    #[test]
    fn circles_are_the_systems() {
        let expected = if cfg!(target_os = "macos") {
            0xc116_b605_0f6c_195d
        } else {
            0x8f29_cfcf_8bed_1bbf_u64
        };
        let mut hash = 0xcbf2_9ce4_8422_2325_u64;
        for points in 4..=1000 {
            for p in circle(points, width(points as i32)) {
                for v in [p.x, p.y] {
                    hash = (hash ^ v as u64).wrapping_mul(0x0100_0000_01b3);
                }
            }
        }
        assert_eq!(hash, expected);
    }
}
