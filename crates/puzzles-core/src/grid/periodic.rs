//! The tilings that repeat: everything but Penrose tiles, hats and spectres.
//!
//! Each function adds the faces of a grid of `w` × `h` cells. The numbers are the
//! coordinates of corners. They are chosen as whole numbers, so that corners that touch
//! are at exactly the same place, and so the shapes are only nearly regular.

use super::builder::{Builder, Place};

/// Half the side of a triangle and its height, which is close to √3 times that.
const A: i32 = 15;
const B: i32 = 26;

/// The cells of a grid, row by row.
fn cells(w: i32, h: i32) -> impl Iterator<Item = (i32, i32)> {
    (0..h).flat_map(move |y| (0..w).map(move |x| (x, y)))
}

const fn is_odd(n: i32) -> bool {
    n % 2 != 0
}

pub(super) fn square(b: &mut Builder, w: i32, h: i32) {
    for (x, y) in cells(w, h) {
        b.face((20 * x, 20 * y), &[(0, 0), (20, 0), (20, 20), (0, 20)]);
    }
}

/// A hexagon with two sides level, around its centre.
const HEXAGON: [Place; 6] = [(-A, -B), (A, -B), (2 * A, 0), (A, B), (-A, B), (-2 * A, 0)];

pub(super) fn honeycomb(b: &mut Builder, w: i32, h: i32) {
    for (x, y) in cells(w, h) {
        let shift = if is_odd(x) { B } else { 0 };
        b.face((3 * A * x, 2 * B * y + shift), &HEXAGON);
    }
}

/// The triangles of old descriptions. Two corners of the grid have a triangle that
/// touches only one other.
pub(super) fn triangular_with_ears(b: &mut Builder, w: i32, h: i32) {
    let place = |x: i32, y: i32| (2 * A * x + if is_odd(y) { A } else { 0 }, B * y);
    for (x, y) in cells(w + 1, h + 1) {
        b.dot(place(x, y));
    }
    for (x, y) in cells(w, h) {
        let [here, right] = [place(x, y), place(x + 1, y)];
        let [below, below_right] = [place(x, y + 1), place(x + 1, y + 1)];
        if is_odd(y) {
            b.face((0, 0), &[here, below_right, below]);
            b.face((0, 0), &[here, right, below_right]);
        } else {
            b.face((0, 0), &[here, right, below]);
            b.face((0, 0), &[right, below_right, below]);
        }
    }
}

pub(super) fn triangular(b: &mut Builder, w: i32, h: i32) {
    for y in 0..h {
        // One more triangle points up in even rows, and down in odd ones.
        let is_down = is_odd(y);
        let (base, tip) = if is_down {
            (B * y, B * (y + 1))
        } else {
            (B * (y + 1), B * y)
        };
        let mut add = |left: i32, base: i32, tip: i32, is_down: bool| {
            // Dots are made from left to right, whichever way is clockwise.
            let [left, middle, right] =
                [(left, base), (left + A, tip), (left + 2 * A, base)].map(|place| b.dot(place));
            b.add_face(if is_down {
                vec![left, right, middle]
            } else {
                vec![left, middle, right]
            });
        };
        for x in 0..=w {
            // In the last row of an odd number, the outer ones would touch only one other.
            let is_ear = is_odd(h) && y == h - 1 && (x == 0 || x == w);
            if !is_ear {
                add(2 * A * x, base, tip, is_down);
            }
        }
        for x in 0..w {
            add(2 * A * x + A, tip, base, !is_down);
        }
    }
}

pub(super) fn snub_square(b: &mut Builder, w: i32, h: i32) {
    const C: i32 = A + B;
    for (x, y) in cells(w, h) {
        let at = (C * x, C * y);
        let is_odd = is_odd(x + y);
        b.face(
            at,
            &if is_odd {
                [(A, 0), (C, A), (B, C), (0, B)]
            } else {
                [(B, 0), (C, B), (A, C), (0, A)]
            },
        );
        // Up or down.
        if x > 0 {
            b.face(
                at,
                &if is_odd {
                    [(A, 0), (0, B), (-A, 0)]
                } else {
                    [(0, A), (A, C), (-A, C)]
                },
            );
        }
        // Left or right.
        if y > 0 {
            b.face(
                at,
                &if is_odd {
                    [(A, 0), (C, -A), (C, A)]
                } else {
                    [(0, -A), (B, 0), (0, A)]
                },
            );
        }
    }
}

pub(super) fn cairo(b: &mut Builder, w: i32, h: i32) {
    // Their ratio is close to (4 + √7) / 3.
    const A: i32 = 14;
    const B: i32 = 31;
    const C: i32 = 2 * B;
    for (x, y) in cells(w, h) {
        let at = (C * x, C * y);
        let is_odd = is_odd(x + y);
        // Level.
        if y > 0 {
            b.face(
                at,
                &if is_odd {
                    [(A, -B), (C - A, -B), (C, 0), (B, A), (0, 0)]
                } else {
                    [(0, 0), (B, -A), (C, 0), (C - A, B), (A, B)]
                },
            );
        }
        // Upright.
        if x > 0 {
            b.face(
                at,
                &if is_odd {
                    [(0, 0), (B, A), (B, C - A), (0, C), (-A, B)]
                } else {
                    [(0, 0), (A, B), (0, C), (-B, C - A), (-B, A)]
                },
            );
        }
    }
}

pub(super) fn great_hexagonal(b: &mut Builder, w: i32, h: i32) {
    const C: i32 = A + B;
    const D: i32 = 2 * A + B;
    for (x, y) in cells(w, h) {
        let shift = if is_odd(x) { C } else { 0 };
        let at = ((3 * A + B) * x, 2 * C * y + shift);
        let (is_last_column, is_last_row) = (x == w - 1, y == h - 1);
        b.face(at, &HEXAGON);
        // Squares below, below right and below left.
        if !is_last_row {
            b.face(at, &[(-A, B), (A, B), (A, D), (-A, D)]);
        }
        if !is_last_column && (!is_odd(x) || !is_last_row) {
            b.face(at, &[(2 * A, 0), (D, A), (C, C), (A, B)]);
        }
        if x > 0 && (!is_odd(x) || !is_last_row) {
            b.face(at, &[(-2 * A, 0), (-A, B), (-C, C), (-D, A)]);
        }
        // Triangles below right and below left.
        if !is_last_column && !is_last_row {
            b.face(at, &[(A, B), (C, C), (A, D)]);
        }
        if x > 0 && !is_last_row {
            b.face(at, &[(-A, B), (-A, D), (-C, C)]);
        }
    }
}

pub(super) fn kagome(b: &mut Builder, w: i32, h: i32) {
    for (x, y) in cells(w, h) {
        let shift = if is_odd(y) { 2 * A } else { 0 };
        let at = (4 * A * x + shift, 2 * B * y);
        let (is_last_column, is_last_row) = (x == w - 1, y == h - 1);
        b.face(
            at,
            &[(A, -B), (2 * A, 0), (A, B), (-A, B), (-2 * A, 0), (-A, -B)],
        );
        // Triangles above right and below right.
        if !is_last_column || (!is_odd(y) && y > 0) {
            b.face(at, &[(3 * A, -B), (2 * A, 0), (A, -B)]);
        }
        if !is_last_column || (!is_odd(y) && !is_last_row) {
            b.face(at, &[(3 * A, B), (A, B), (2 * A, 0)]);
        }
        // Above left and below left.
        if x == 0 && is_odd(y) {
            b.face(at, &[(-A, -B), (-2 * A, 0), (-3 * A, -B)]);
            if !is_last_row {
                b.face(at, &[(-A, B), (-3 * A, B), (-2 * A, 0)]);
            }
        }
    }
}

/// An octagon in its bounding square, with corners of size `a` cut off sides of `b`.
const fn octagon(a: i32, b: i32) -> [Place; 8] {
    let (c, d) = (a + b, 2 * a + b);
    [
        (a, 0),
        (c, 0),
        (d, a),
        (d, c),
        (c, d),
        (a, d),
        (0, c),
        (0, a),
    ]
}

pub(super) fn octagonal(b: &mut Builder, w: i32, h: i32) {
    // Their ratio is close to √2.
    const A: i32 = 29;
    const B: i32 = 41;
    for (x, y) in cells(w, h) {
        let at = ((2 * A + B) * x, (2 * A + B) * y);
        b.face(at, &octagon(A, B));
        if x > 0 && y > 0 {
            b.face(at, &[(0, -A), (A, 0), (0, A), (-A, 0)]);
        }
    }
}

pub(super) fn octagonal2(b: &mut Builder, w: i32, h: i32) {
    const A: i32 = 18;
    const B: i32 = 41;
    for y in 0..h {
        let mut left = if is_odd(y) { A } else { 0 };
        for x in 0..w {
            let at = (left, (A + B) * y);
            if is_odd(x + y) {
                b.face(at, &[(0, A), (B, A), (B, A + B), (0, A + B)]);
                left += B;
            } else {
                b.face(at, &octagon(A, B));
                left += 2 * A + B;
            }
        }
    }
}

pub(super) fn kites(b: &mut Builder, w: i32, h: i32) {
    for (x, y) in cells(w, h) {
        let shift = if is_odd(y) { 2 * B } else { 0 };
        // Where six kites meet.
        let at = (4 * B * x + shift, 6 * A * y);
        b.face(at, &[(0, 0), (2 * B, 0), (2 * B, 2 * A), (B, 3 * A)]);
        b.face(at, &[(0, 0), (B, 3 * A), (0, 4 * A), (-B, 3 * A)]);
        b.face(at, &[(0, 0), (-B, 3 * A), (-2 * B, 2 * A), (-2 * B, 0)]);
        b.face(at, &[(0, 0), (-2 * B, 0), (-2 * B, -2 * A), (-B, -3 * A)]);
        b.face(at, &[(0, 0), (-B, -3 * A), (0, -4 * A), (B, -3 * A)]);
        b.face(at, &[(0, 0), (B, -3 * A), (2 * B, -2 * A), (2 * B, 0)]);
    }
}

pub(super) fn floret(b: &mut Builder, w: i32, h: i32) {
    // Sides in three directions, 60° apart. They lean a bit, so that the flowers are in
    // straight rows.
    const P: Place = (75, -26);
    const Q: Place = (60, 52);
    const R: Place = (Q.0 - P.0, Q.1 - P.1);
    const ACROSS: i32 = 3 * P.0 + 3 * Q.0 / 2;
    const DOWN: i32 = 5 * Q.1 - 4 * P.1;
    const fn minus((x, y): Place) -> Place {
        (-x, -y)
    }
    for (x, y) in cells(w, h) {
        if !is_odd(x) && y > 0 && y == h - 1 && w > 1 {
            // The grid looks better without these.
            continue;
        }
        let shift = if is_odd(x) { DOWN / 2 } else { 0 };
        let centre = (ACROSS * x, shift - DOWN * y);
        // Each petal is between two directions, going around the flower.
        let petals = [
            (R, Q),
            (Q, P),
            (P, minus(R)),
            (minus(R), minus(Q)),
            (minus(Q), minus(P)),
            (minus(P), R),
        ];
        for (index, (from, to)) in petals.into_iter().enumerate() {
            let corner = |i: i32, j: i32| {
                let along = |centre: i32, from: i32, to: i32| centre + i * from + j * to;
                (along(centre.0, from.0, to.0), along(centre.1, from.1, to.1))
            };
            // Dots are made in this order, which is anticlockwise.
            let dots = [
                corner(0, 0),
                corner(2, 0),
                corner(2, 1),
                corner(1, 2),
                corner(0, 2),
            ];
            let mut dots = dots.map(|place| b.dot(place)).to_vec();
            dots.reverse();
            if index >= 4 {
                dots.rotate_right(1);
            }
            b.add_face(dots);
        }
    }
}

/// How far the corners of a dodecagon are from its centre lines.
const C: i32 = A + B;
const D: i32 = 2 * A + B;

const DODECAGON: [Place; 12] = [
    (A, -D),
    (C, -C),
    (D, -A),
    (D, A),
    (C, C),
    (A, D),
    (-A, D),
    (-C, C),
    (-D, A),
    (-D, -A),
    (-C, -C),
    (-A, -D),
];

pub(super) fn dodecagonal(b: &mut Builder, w: i32, h: i32) {
    for (x, y) in cells(w, h) {
        let shift = if is_odd(y) { D } else { 0 };
        let at = (2 * D * x + shift, (3 * A + 2 * B) * y);
        let has_neighbours = (x < w - 1 || !is_odd(y)) && (x > 0 || is_odd(y));
        b.face(at, &DODECAGON);
        // Triangles below and above.
        if y < h - 1 && has_neighbours {
            b.face(at, &[(A, D), (0, D + B), (-A, D)]);
        }
        if y > 0 && has_neighbours {
            b.face(at, &[(-A, -D), (0, -D - B), (A, -D)]);
        }
    }
}

pub(super) fn great_dodecagonal(b: &mut Builder, w: i32, h: i32) {
    const E: i32 = D + B;
    const F: i32 = D + 2 * B;
    const G: i32 = C + B;
    for (x, y) in cells(w, h) {
        let shift = if is_odd(y) { 3 * A + B } else { 0 };
        let at = ((6 * A + 2 * B) * x + shift, 3 * C * y);
        let is_last_column = x == w - 1;
        let has_neighbours = (!is_last_column || !is_odd(y)) && (x > 0 || is_odd(y));
        b.face(at, &DODECAGON);
        // Hexagons below and above.
        if y < h - 1 && has_neighbours {
            b.face(
                at,
                &[(A, D), (2 * A, E), (A, F), (-A, F), (-2 * A, E), (-A, D)],
            );
        }
        if y > 0 && has_neighbours {
            b.face(
                at,
                &[
                    (-A, -D),
                    (-2 * A, -E),
                    (-A, -F),
                    (A, -F),
                    (2 * A, -E),
                    (A, -D),
                ],
            );
        }
        // Squares on the right, above right and above left.
        if !is_last_column {
            b.face(at, &[(D, -A), (D + 2 * A, -A), (D + 2 * A, A), (D, A)]);
        }
        if y > 0 && (!is_last_column || !is_odd(y)) {
            b.face(at, &[(A, -D), (2 * A, -E), (D, -G), (C, -C)]);
        }
        if y > 0 && (x > 0 || is_odd(y)) {
            b.face(at, &[(-C, -C), (-D, -G), (-2 * A, -E), (-A, -D)]);
        }
    }
}

pub(super) fn great_great_dodecagonal(b: &mut Builder, w: i32, h: i32) {
    const E: i32 = D + 2 * A;
    const F: i32 = C + 4 * A;
    const G: i32 = A + 2 * B;
    const H: i32 = 2 * C;
    for (x, y) in cells(w, h) {
        let shift = if is_odd(y) { H } else { 0 };
        let at = (2 * H * x + shift, (6 * A + 2 * B) * y);
        let (is_last_column, is_last_row) = (x == w - 1, y == h - 1);
        let has_right = !is_last_column || !is_odd(y);
        let has_neighbours = has_right && (x > 0 || is_odd(y));
        b.face(at, &DODECAGON);
        // Hexagons above right, on the right and below right.
        if y > 0 && has_right {
            b.face(at, &[(G, -E), (G, -D), (C, -C), (A, -D), (A, -E), (C, -F)]);
        }
        if !is_last_column {
            let far = D + 2 * B;
            b.face(
                at,
                &[
                    (far, -A),
                    (far, A),
                    (H, 2 * A),
                    (D, A),
                    (D, -A),
                    (H, -2 * A),
                ],
            );
        }
        if !is_last_row && has_right {
            b.face(at, &[(G, D), (G, E), (C, F), (A, E), (A, D), (C, C)]);
        }
        // Squares above right, below right, below, below left, above left and above.
        if y > 0 && !is_last_column {
            b.face(at, &[(G, -D), (H, -2 * A), (D, -A), (C, -C)]);
        }
        if !is_last_row && !is_last_column {
            b.face(at, &[(H, 2 * A), (G, D), (C, C), (D, A)]);
        }
        if !is_last_row && has_neighbours {
            b.face(at, &[(A, D), (A, E), (-A, E), (-A, D)]);
        }
        if x > 0 && !is_last_row {
            b.face(at, &[(-D, A), (-C, C), (-G, D), (-H, 2 * A)]);
        }
        if x > 0 && y > 0 {
            b.face(at, &[(-C, -C), (-D, -A), (-H, -2 * A), (-G, -D)]);
        }
        if y > 0 && has_neighbours {
            b.face(at, &[(A, -E), (A, -D), (-A, -D), (-A, -E)]);
        }
        // Triangles that point down and up.
        if y > 0 && !is_last_column {
            b.face(at, &[(H + A, -D), (H, -2 * A), (G, -D)]);
        }
        if !is_last_row && !is_last_column {
            b.face(at, &[(H + A, D), (G, D), (H, 2 * A)]);
        }
    }
}

pub(super) fn compass_dodecagonal(b: &mut Builder, w: i32, h: i32) {
    const E: i32 = C + 2 * A;
    const F: i32 = E + B;
    for (x, y) in cells(w, h) {
        let at = (2 * D * x, 2 * D * y);
        b.face(at, &DODECAGON);
        if x < w - 1 && y < h - 1 {
            // Triangles at the top, right, bottom and left, with a square between them.
            b.face(at, &[(D, A), (E, C), (C, C)]);
            b.face(at, &[(F, D), (E, E), (E, C)]);
            b.face(at, &[(E, E), (D, F), (C, E)]);
            b.face(at, &[(C, C), (C, E), (A, D)]);
            b.face(at, &[(E, C), (E, E), (C, E), (C, C)]);
        }
    }
}
