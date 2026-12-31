//! Port of `third_party/puzzles-c/penrose-legacy.c` (upstream 616da16).
//!
//! Penrose tilings as old versions of the C program made them, for game IDs that have
//! one. The grid is a part of a large triangle, which is divided into smaller and smaller
//! ones. Simon Tatham describes the method at
//! <https://www.chiark.greenend.org.uk/~sgtatham/quasiblog/aperiodic-tilings/>.

use super::builder::{Builder, Place};
use super::penrose::Kind;
use super::{Bounds, Grid};
use crate::game::GameError;
use crate::parse::scan_int;

const TILE_SIZE: i32 = 100;
// C has only this many digits, and the grid depends on them.
#[expect(clippy::approx_constant, reason = "the exact one gives other grids")]
const PHI: f64 = 1.618_033_988_7;

/// A point as the sum of four directions, which are 36° apart.
///
/// The fifth direction is `-a + b - c + d`, and the others are opposite to these five.
#[derive(Clone, Copy, Default)]
struct Vector {
    a: i64,
    b: i64,
    c: i64,
    d: i64,
}

impl Vector {
    fn x(self) -> f64 {
        (self.a + self.d) as f64 * 0.587_785_2 + (self.b + self.c) as f64 * 0.951_056_5
    }

    fn y(self) -> f64 {
        (self.a - self.d) as f64 * 0.809_016_9 + (self.b - self.c) as f64 * 0.309_016_9
    }

    const fn plus(self, other: Self) -> Self {
        Self {
            a: self.a + other.a,
            b: self.b + other.b,
            c: self.c + other.c,
            d: self.d + other.d,
        }
    }

    /// Turns by a multiple of 36°, clockwise if it is negative.
    fn turned(self, tenths: i32) -> Self {
        (0..(-tenths).rem_euclid(10)).fold(self, |v, _| Self {
            a: -v.d,
            b: v.d + v.a,
            c: -v.d + v.b,
            d: v.d + v.c,
        })
    }

    /// Makes it longer by the golden ratio.
    const fn grown(self) -> Self {
        Self {
            a: self.a + self.b - self.d,
            b: self.c + self.d,
            c: self.a + self.b,
            d: self.c + self.d - self.a,
        }
    }

    /// Makes it shorter by the golden ratio.
    const fn shrunk(self) -> Self {
        Self {
            a: self.b - self.d,
            b: self.c + self.d - self.b,
            c: self.a + self.b - self.c,
            d: self.c - self.a,
        }
    }
}

/// Which part of a description's tiling to show, and how large it is.
struct Patch {
    /// Middle of the grid.
    centre: (i32, i32),
    /// The direction of the large triangle, in multiples of 36°.
    turn: i32,
    start_size: i64,
    depth: u32,
}

impl Patch {
    fn parse(desc: &str, kind: Kind, w: i32, h: i32) -> Result<Self, GameError> {
        let numbers = || {
            let rest = desc.as_bytes().strip_prefix(b"G")?;
            let (x, rest) = scan_int(rest)?;
            let (y, rest) = scan_int(rest.strip_prefix(b",")?)?;
            let (angle, _) = scan_int(rest.strip_prefix(b",")?)?;
            Some((x, y, angle))
        };
        let (x, y, angle) =
            numbers().ok_or(GameError::new("Invalid format grid description string."))?;

        // Large enough for a circle that has room for the grid in any direction.
        let (w, h) = (i64::from(w), i64::from(h));
        let tile = f64::from(match kind {
            Kind::P2 => TILE_SIZE * 3 / 2,
            Kind::P3 => TILE_SIZE * 5 / 4,
        });
        let across = ((w * w + h * h) as f64).sqrt();
        let radius = tile * 3.11 * across;
        let mut size = tile;
        let mut depth = 0;
        while size * 0.22426 < radius {
            depth += 1;
            size *= PHI;
        }

        let offset = (f64::from(x) * f64::from(x) + f64::from(y) * f64::from(y)).sqrt();
        if offset > (radius - across).trunc() {
            return Err(GameError::new("Patch offset out of bounds."));
        }
        if angle % 36 != 0 || !(0..360).contains(&angle) {
            return Err(GameError::new("Angle offset out of bounds."));
        }
        Ok(Self {
            centre: (x, y),
            turn: angle / 36,
            start_size: size as i64,
            depth,
        })
    }
}

/// Makes the grid of an old description, which starts with a `G`.
#[doc(alias = "grid_new_penrose_legacy")]
pub(super) fn build(kind: Kind, w: i32, h: i32, desc: &str) -> Result<Grid, GameError> {
    let patch = Patch::parse(desc, kind, w, h)?;
    let (width, height) = (w * TILE_SIZE, h * TILE_SIZE);
    let (x, y) = patch.centre;
    let mut tiles = Tiles {
        builder: Builder::default(),
        window: Bounds {
            left: x - width / 2,
            top: y - height / 2,
            right: x + width / 2,
            bottom: y + height / 2,
        },
    };
    let corner = Vector {
        b: -patch.start_size,
        c: -patch.start_size,
        ..Vector::default()
    };
    let corner = corner.shrunk().shrunk().turned(patch.turn);
    let side = Vector {
        b: patch.start_size,
        ..Vector::default()
    };
    let side = side.turned(patch.turn);
    let start = Half {
        corner,
        side,
        is_flipped: false,
    };
    match kind {
        Kind::P2 => tiles.kite(start, patch.depth),
        Kind::P3 => tiles.thin(start, patch.depth),
    }

    let Tiles {
        mut builder,
        window,
    } = tiles;
    builder.trim();
    if builder.is_empty() {
        let message = "Patch coordinates do not identify a usable grid fragment";
        return Err(GameError::new(message));
    }
    let mut grid = builder.finish(TILE_SIZE)?;
    grid.centre_in(window.right - window.left, window.bottom - window.top);
    Ok(grid)
}

/// Half a tile: a triangle with a corner, a side that starts there, and another side on
/// its left or, if it is flipped, on its right.
#[derive(Clone, Copy)]
struct Half {
    corner: Vector,
    side: Vector,
    is_flipped: bool,
}

impl Half {
    /// Turns away from the other side, by multiples of 36°.
    fn turned_side(&self, tenths: i32) -> Vector {
        self.side
            .turned(if self.is_flipped { -tenths } else { tenths })
    }

    /// The point at the end of a vector from the corner.
    const fn at(&self, vector: Vector) -> Vector {
        self.corner.plus(vector)
    }

    /// A smaller triangle inside this one.
    const fn part(&self, corner: Vector, side: Vector, is_same_way: bool) -> Self {
        Self {
            corner,
            side: side.shrunk(),
            is_flipped: self.is_flipped == is_same_way,
        }
    }
}

/// The tiles of a grid so far.
struct Tiles {
    builder: Builder,
    /// Only tiles in here are added.
    window: Bounds,
}

/// These divide a triangle until the depth is 0. Only one half of a tile adds it.
impl Tiles {
    /// Half a kite.
    #[doc(alias = "penrose_p2_large")]
    fn kite(&mut self, half: Half, depth: u32) {
        if depth == 0 {
            let [right, left] = [-1, 1].map(|turn| half.at(half.side.turned(turn)));
            self.add(half, [half.corner, right, half.at(half.side), left]);
            return;
        }
        let corner = half.at(half.turned_side(-1));
        let side = half.turned_side(3);
        self.dart(half.part(half.corner, half.side, true), depth - 1);
        self.kite(half.part(corner, side, true), depth - 1);
        self.kite(half.part(corner, side, false), depth - 1);
    }

    /// Half a dart.
    #[doc(alias = "penrose_p2_small")]
    fn dart(&mut self, half: Half, depth: u32) {
        if depth == 0 {
            let far = half.at(half.side.turned(-2));
            let inner = half.at(half.side.shrunk().turned(-1));
            self.add(half, [half.corner, far, inner, half.at(half.side)]);
            return;
        }
        self.kite(
            half.part(half.corner, half.turned_side(-1), false),
            depth - 1,
        );
        self.dart(
            half.part(half.at(half.side), half.turned_side(-4), true),
            depth - 1,
        );
    }

    /// Half a thick rhomb.
    #[doc(alias = "penrose_p3_large")]
    fn thick(&mut self, half: Half, depth: u32) {
        if depth == 0 {
            let [right, left] = [-1, 1].map(|turn| half.at(half.side.turned(turn)));
            self.add(half, [half.corner, right, half.at(half.side.grown()), left]);
            return;
        }
        self.end_of_rhomb(half, depth);
        let corner = half.at(half.side.grown());
        self.thick(half.part(corner, half.turned_side(-4), true), depth - 1);
    }

    /// Half a thin rhomb.
    #[doc(alias = "penrose_p3_small")]
    fn thin(&mut self, half: Half, depth: u32) {
        if depth == 0 {
            let turned = half.side.turned(-1);
            let near = half.at(half.side);
            self.add(
                half,
                [half.corner, half.at(turned), near.plus(turned), near],
            );
            return;
        }
        self.end_of_rhomb(half, depth);
    }

    /// The parts that both kinds of rhomb have.
    fn end_of_rhomb(&mut self, half: Half, depth: u32) {
        let corner = half.at(half.side);
        self.thick(half.part(corner, half.side.turned(5), false), depth - 1);
        self.thin(half.part(corner, half.turned_side(-3), true), depth - 1);
    }

    /// Adds a tile, if this is the half for it and it is in the window.
    #[doc(alias = "penrose_legacy_set_faces")]
    fn add(&mut self, half: Half, corners: [Vector; 4]) {
        if half.is_flipped {
            return;
        }
        // To the nearest number, and away from 0 in the middle between two.
        let round = |r: f64| {
            if r > 0.0 {
                (r + 0.5).floor()
            } else {
                (r - 0.5).ceil()
            }
        };
        let places: [Place; 4] = corners.map(|v| (round(v.x()) as i32, round(v.y()) as i32));
        let window = self.window;
        let is_in_window = places.iter().all(|&(x, y)| {
            (window.left..=window.right).contains(&x) && (window.top..=window.bottom).contains(&y)
        });
        if is_in_window {
            self.builder.face((0, 0), &places);
        }
    }
}
