//! Port of `third_party/puzzles-c/grid.c` (upstream 616da16).
//!
//! Planar grids: faces, the edges between them, and the dots where edges meet. Loopy,
//! Pearl and Mines play on them. A [`Tiling`] is a way to cover a rectangle with faces,
//! such as squares, hexagons or the aperiodic Penrose, hat and spectre tiles, and
//! [`Grid::new`] builds the [`Grid`] for one.
//!
//! The faces, edges and dots come out in C's order, and so do the lists that connect
//! them, because generators and solvers go through them in that order.
//!
//! ```
//! use puzzles_core::grid::{Grid, Tiling};
//!
//! let grid = Grid::new(Tiling::Honeycomb, 2, 1, None)?;
//! assert_eq!(grid.faces().len(), 2);
//! // The two hexagons share an edge.
//! assert_eq!(grid.edges().len(), 11);
//! let shared = grid.edges().iter().filter(|e| e.faces[1].is_some());
//! assert_eq!(shared.count(), 1);
//! # Ok::<(), puzzles_core::game::GameError>(())
//! ```
//!
//! Different from C:
//! * descriptions that C aborts on, and sizes that make its numbers overflow, give an
//!   error;
//! * if no Penrose tile, hat or spectre fits into a grid, it is empty, where C aborts;
//! * [`Grid::incentre`] doesn't remember its result.

mod aperiodic;
mod builder;
mod hat;
mod incentre;
mod penrose;
mod penrose_legacy;
mod periodic;
mod spectre;

use std::ops::Index;

use crate::game::GameError;
use crate::random::RandomState;
use builder::Builder;
pub use incentre::Incentre;
use penrose::Kind;

macro_rules! ids {
    ($($(#[$doc:meta])* $name:ident, $list:ident, $item:ident;)*) => {$(
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
        pub struct $name(u32);

        impl $name {
            /// Creates the id of the item at a position in its list.
            #[must_use]
            pub const fn new(index: usize) -> Self {
                Self(index as u32)
            }

            /// Returns the position in the list.
            #[must_use]
            pub const fn index(self) -> usize {
                self.0 as usize
            }
        }

        impl Index<$name> for Grid {
            type Output = $item;

            fn index(&self, id: $name) -> &$item {
                &self.$list[id.index()]
            }
        }
    )*};
}

ids! {
    /// The position of a face in [`Grid::faces`].
    FaceId, faces, Face;
    /// The position of an edge in [`Grid::edges`].
    EdgeId, edges, Edge;
    /// The position of a dot in [`Grid::dots`].
    DotId, dots, Dot;
}

/// A face of a grid, with its boundary in clockwise order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Face {
    /// The corners.
    pub dots: Vec<DotId>,
    /// The edges, each from the dot at the same position to the next one.
    pub edges: Vec<EdgeId>,
}

/// An edge of a grid, between two dots and two faces.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Edge {
    /// The two ends.
    pub dots: [DotId; 2],
    /// The faces on both sides, where `None` is the outside. The first is always a face.
    pub faces: [Option<FaceId>; 2],
}

impl Edge {
    /// Returns the face on the other side of the edge, or `None` for the outside.
    #[must_use]
    pub fn across(&self, face: FaceId) -> Option<FaceId> {
        if self.faces[0] == Some(face) {
            self.faces[1]
        } else {
            self.faces[0]
        }
    }

    /// Returns the other end of the edge.
    #[must_use]
    pub fn other_end(&self, dot: DotId) -> DotId {
        if self.dots[0] == dot {
            self.dots[1]
        } else {
            self.dots[0]
        }
    }
}

/// A dot of a grid, with what is around it in clockwise order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Dot {
    /// How far to the right it is, in the grid's own units.
    pub x: i32,
    /// How far down it is.
    pub y: i32,
    /// The edges that end here.
    pub edges: Vec<EdgeId>,
    /// The faces, each before the edge at the same position. `None` is the outside.
    pub faces: Vec<Option<FaceId>>,
}

/// The rectangle that a grid is drawn in, in the grid's own units.
///
/// The dots of Penrose and spectre grids don't reach its edges.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Bounds {
    /// The left edge.
    pub left: i32,
    /// The top edge.
    pub top: i32,
    /// The right edge.
    pub right: i32,
    /// The bottom edge.
    pub bottom: i32,
}

/// The size of a grid's rectangle, in the grid's own units.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct GridSize {
    /// About the size of one face, such as the side of a square.
    pub tile_size: i32,
    /// The width of the rectangle.
    pub width: i32,
    /// The height of the rectangle.
    pub height: i32,
}

/// A planar grid. It doesn't change after it is made.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Grid {
    faces: Vec<Face>,
    edges: Vec<Edge>,
    dots: Vec<Dot>,
    bounds: Bounds,
    tile_size: i32,
}

/// A grid without faces.
impl Default for Grid {
    fn default() -> Self {
        Self {
            faces: Vec::new(),
            edges: Vec::new(),
            dots: Vec::new(),
            bounds: Bounds::default(),
            tile_size: 1,
        }
    }
}

/// The ways to cover a rectangle with faces, in C's order.
#[doc(alias = "grid_type")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Tiling {
    /// Squares.
    Square,
    /// Hexagons.
    Honeycomb,
    /// Triangles, six around a dot.
    Triangular,
    /// Squares and triangles, with two squares and three triangles around a dot.
    SnubSquare,
    /// Pentagons, in pairs that cross each other.
    Cairo,
    /// Hexagons, squares and triangles.
    GreatHexagonal,
    /// Hexagons and triangles.
    Kagome,
    /// Octagons, with small squares between them.
    Octagonal,
    /// Kites, six around a dot.
    Kites,
    /// Pentagons in flowers of six.
    Floret,
    /// Dodecagons and triangles.
    Dodecagonal,
    /// Dodecagons, hexagons and squares.
    GreatDodecagonal,
    /// Dodecagons, hexagons, squares and triangles.
    GreatGreatDodecagonal,
    /// Dodecagons in rows and columns, with squares and triangles between them.
    CompassDodecagonal,
    /// Penrose's kites and darts.
    PenroseP2,
    /// Penrose's thick and thin rhombs.
    PenroseP3,
    /// Hats, a shape that only covers the plane without repeating.
    Hats,
    /// Spectres, which also do that without being turned over.
    Spectres,
    /// Octagons and squares of a similar size.
    Octagonal2,
}

impl Tiling {
    /// Every tiling, in order.
    pub const ALL: [Self; 19] = [
        Self::Square,
        Self::Honeycomb,
        Self::Triangular,
        Self::SnubSquare,
        Self::Cairo,
        Self::GreatHexagonal,
        Self::Kagome,
        Self::Octagonal,
        Self::Kites,
        Self::Floret,
        Self::Dodecagonal,
        Self::GreatDodecagonal,
        Self::GreatGreatDodecagonal,
        Self::CompassDodecagonal,
        Self::PenroseP2,
        Self::PenroseP3,
        Self::Hats,
        Self::Spectres,
        Self::Octagonal2,
    ];
}

impl Grid {
    /// Makes the grid of a tiling that covers a rectangle.
    ///
    /// The width and height count cells, which can have several faces. Some tilings also
    /// need a description, which [`Tiling::new_desc`] makes.
    ///
    /// Small grids can come out empty for tilings with a random description, because only
    /// whole faces count, and only those that aren't dull to play on.
    ///
    /// # Errors
    ///
    /// Returns the message of [`Tiling::validate_size`] or [`Tiling::validate_desc`] if the
    /// size or the description is wrong. It also returns one for the few descriptions that
    /// only fail while the grid is made. They are always hand-made ones.
    #[doc(alias = "grid_new")]
    pub fn new(
        tiling: Tiling,
        width: i32,
        height: i32,
        desc: Option<&str>,
    ) -> Result<Self, GameError> {
        tiling.validate_size(width, height)?;
        let (tile_size, right, bottom) = tiling.extent(width, height);
        if right.max(bottom) > i64::from(i32::MAX) {
            return Err(TOO_LARGE);
        }

        let (w, h) = (width, height);
        let kind = match tiling {
            Tiling::PenroseP2 => Kind::P2,
            Tiling::PenroseP3 => Kind::P3,
            Tiling::Hats => return hat::build(w, h, desc.ok_or(MISSING_DESC)?),
            Tiling::Spectres => return spectre::build(w, h, desc.ok_or(MISSING_DESC)?),
            _ => {
                tiling.validate_desc(w, h, desc)?;
                let mut builder = Builder::default();
                let build = match tiling {
                    Tiling::Honeycomb => periodic::honeycomb,
                    Tiling::Triangular if desc.is_none() => periodic::triangular_with_ears,
                    Tiling::Triangular => periodic::triangular,
                    Tiling::SnubSquare => periodic::snub_square,
                    Tiling::Cairo => periodic::cairo,
                    Tiling::GreatHexagonal => periodic::great_hexagonal,
                    Tiling::Kagome => periodic::kagome,
                    Tiling::Octagonal => periodic::octagonal,
                    Tiling::Octagonal2 => periodic::octagonal2,
                    Tiling::Kites => periodic::kites,
                    Tiling::Floret => periodic::floret,
                    Tiling::Dodecagonal => periodic::dodecagonal,
                    Tiling::GreatDodecagonal => periodic::great_dodecagonal,
                    Tiling::GreatGreatDodecagonal => periodic::great_great_dodecagonal,
                    Tiling::CompassDodecagonal => periodic::compass_dodecagonal,
                    _ => periodic::square,
                };
                build(&mut builder, w, h);
                return builder.finish(tile_size);
            }
        };
        let desc = desc.ok_or(MISSING_DESC)?;
        if desc.starts_with('G') {
            penrose_legacy::build(kind, w, h, desc)
        } else {
            penrose::build(kind, w, h, desc)
        }
    }

    /// Returns the faces, in the order in which generators and solvers use them.
    #[must_use]
    pub fn faces(&self) -> &[Face] {
        &self.faces
    }

    /// Returns the edges, in order.
    #[must_use]
    pub fn edges(&self) -> &[Edge] {
        &self.edges
    }

    /// Returns the dots, in order.
    #[must_use]
    pub fn dots(&self) -> &[Dot] {
        &self.dots
    }

    /// Returns the rectangle to draw the grid in.
    #[must_use]
    pub const fn bounds(&self) -> Bounds {
        self.bounds
    }

    /// Returns about the size of one face, in the units of the dots' places.
    #[must_use]
    pub const fn tile_size(&self) -> i32 {
        self.tile_size
    }
}

const TOO_LARGE: GameError = GameError::new("Grid must not be unreasonably large");
const MISSING_DESC: GameError = GameError::new("Missing grid description string.");

impl Tiling {
    /// Checks that a grid of a size can be made.
    ///
    /// Large sizes are only refused if their numbers don't fit in 32 bits, as in C. Such
    /// grids can take a lot of memory.
    ///
    /// # Errors
    ///
    /// Returns C's message if the width or height isn't positive or is too large.
    #[doc(alias = "grid_validate_params")]
    pub fn validate_size(self, width: i32, height: i32) -> Result<(), GameError> {
        if width <= 0 || height <= 0 {
            return Err(GameError::new("Width and height must both be positive"));
        }
        // Roughly the width and height in the grid's units, and the number of dots.
        let (w, h) = (i128::from(width), i128::from(height));
        let corners = (w + 1) * (h + 1);
        let needs = match self {
            Self::Square => [20 * w, 20 * h, corners],
            Self::Honeycomb => [45 * w + 15, 52 * h + 26, 2 * corners],
            Self::Triangular => [30 * (w + 1), 26 * h, 4 * corners],
            Self::SnubSquare => [41 * w, 41 * (h + 1), (3 * w * h).max(2 * corners)],
            Self::Cairo => [62 * w, 62 * h, (2 * w * h).max(3 * corners)],
            Self::GreatHexagonal => [71 * w - 11, 82 * h + 11, 6 * corners],
            Self::Kagome => [60 * w + 30, 52 * h, 6 * corners],
            Self::Octagonal => [99 * w, 99 * h, 4 * corners],
            Self::Octagonal2 => [59 * w + 36, 59 * h + 36, 4 * corners],
            Self::Kites => [104 * w + 52, 90 * h + 30, 6 * corners],
            Self::Floret => [315 * w + 105, 364 * h - 156, 9 * corners],
            Self::Dodecagonal => [112 * w + 56, 97 * h + 15, 14 * w * h],
            Self::GreatDodecagonal => [142 * w + 41, 123 * h - 11, 200 * w * h],
            Self::GreatGreatDodecagonal => [164 * w + 30, 142 * h - 30, 300 * w * h],
            Self::CompassDodecagonal => [112 * w, 112 * h, 18 * w * h],
            Self::PenroseP2 | Self::PenroseP3 => [100 * w, 100 * h, 36 * w * h],
            Self::Hats => [32 * w, 32 * h, 6 * w * h],
            Self::Spectres => [56 * w, 56 * h, 49 * w * h],
        };
        if needs.iter().all(|&need| need <= i128::from(i32::MAX)) {
            return Ok(());
        }
        Err(match self {
            Self::CompassDodecagonal
            | Self::PenroseP2
            | Self::PenroseP3
            | Self::Hats
            | Self::Spectres => TOO_LARGE,
            _ => GameError::new("Grid size must not be unreasonably large"),
        })
    }

    /// Returns the size of the rectangle for a grid, without making the grid.
    ///
    /// Lengths that don't fit in 32 bits are cut off.
    #[doc(alias = "grid_compute_size")]
    #[must_use]
    pub fn size(self, width: i32, height: i32) -> GridSize {
        let (tile_size, width, height) = self.extent(width, height);
        let fit = |length: i64| i32::try_from(length).unwrap_or(i32::MAX);
        GridSize {
            tile_size,
            width: fit(width),
            height: fit(height),
        }
    }

    /// The tile size, and the width and height of the rectangle for a grid.
    fn extent(self, width: i32, height: i32) -> (i32, i64, i64) {
        let (w, h) = (i64::from(width), i64::from(height));
        match self {
            Self::Square => (20, 20 * w, 20 * h),
            Self::Honeycomb => (45, 45 * w + 15, 52 * h + 26),
            Self::Triangular => (18, 30 * (w + 1), 26 * h),
            Self::SnubSquare => (18, 41 * w, 41 * h),
            Self::Cairo => (40, 62 * w, 62 * h),
            Self::GreatHexagonal => (18, 71 * w - 11, 82 * h + 11),
            Self::Kagome => (18, 60 * w + 30, 52 * h),
            Self::Octagonal => (40, 99 * w, 99 * h),
            Self::Octagonal2 => {
                // Rows that start with a square are indented.
                let along = |n: i64, other: i64| {
                    let indent = if other > 1 { 18 } else { 0 };
                    36 * ((n + 1) / 2) + 41 * n + indent
                };
                (55, along(w, h), along(h, w))
            }
            Self::Kites => (40, 104 * w + 52, 90 * h + 30),
            Self::Floret => {
                let extra = if h == 1 { 182 } else { 0 };
                (150, 315 * w + 105, 364 * h + 52 + extra)
            }
            Self::Dodecagonal => (26, 112 * w + 56, 97 * h + 15),
            Self::GreatDodecagonal => (26, 142 * w + 41, 123 * h - 11),
            Self::GreatGreatDodecagonal => (26, 164 * w + 30, 142 * h - 30),
            Self::CompassDodecagonal => (26, 112 * w, 112 * h),
            Self::PenroseP2 | Self::PenroseP3 => (100, 100 * w, 100 * h),
            Self::Hats => (32, 56 * w, 48 * h),
            Self::Spectres => (32, 56 * w, 56 * h),
        }
    }

    /// Makes a random description for a grid of a size, if the tiling needs one.
    ///
    /// Penrose tiles, hats and spectres never repeat, so a description says which part of
    /// the tiling a grid shows. The one of triangles only says that the grid isn't in the
    /// style of old versions.
    ///
    /// ```
    /// use puzzles_core::grid::{Grid, Tiling};
    /// use puzzles_core::random::RandomState;
    ///
    /// let mut rng = RandomState::new(b"12345");
    /// let desc = Tiling::Hats.new_desc(5, 5, &mut rng)?;
    /// let grid = Grid::new(Tiling::Hats, 5, 5, desc.as_deref())?;
    /// assert!(grid.faces().iter().all(|face| face.dots.len() == 14));
    ///
    /// assert_eq!(Tiling::Square.new_desc(5, 5, &mut rng)?, None);
    /// # Ok::<(), puzzles_core::game::GameError>(())
    /// ```
    ///
    /// # Errors
    ///
    /// Returns the message of [`validate_size`](Self::validate_size) if the size is wrong.
    #[doc(alias = "grid_new_desc")]
    pub fn new_desc(
        self,
        width: i32,
        height: i32,
        rng: &mut RandomState,
    ) -> Result<Option<String>, GameError> {
        self.validate_size(width, height)?;
        let (w, h) = (width, height);
        Ok(match self {
            Self::Triangular => Some("0".to_owned()),
            Self::PenroseP2 => Some(penrose::new_desc(Kind::P2, w, h, rng)),
            Self::PenroseP3 => Some(penrose::new_desc(Kind::P3, w, h, rng)),
            Self::Hats => Some(hat::new_desc(w, h, rng)),
            Self::Spectres => Some(spectre::new_desc(w, h, rng)),
            _ => None,
        })
    }

    /// Checks a description for a grid of a size.
    ///
    /// This is fast, except for the descriptions of Penrose tilings from old versions,
    /// which start with a `G`: it makes their grid.
    ///
    /// # Errors
    ///
    /// Returns C's message if the description is wrong, or if there is one for a tiling
    /// that has none. Also returns an error if the size is wrong.
    #[doc(alias = "grid_validate_desc")]
    pub fn validate_desc(
        self,
        width: i32,
        height: i32,
        desc: Option<&str>,
    ) -> Result<(), GameError> {
        self.validate_size(width, height)?;
        let kind = match self {
            Self::PenroseP2 => Kind::P2,
            Self::PenroseP3 => Kind::P3,
            Self::Hats => return hat::validate_desc(desc.ok_or(MISSING_DESC)?),
            Self::Spectres => return spectre::validate_desc(desc.ok_or(MISSING_DESC)?),
            Self::Triangular if matches!(desc, None | Some("0")) => return Ok(()),
            Self::Triangular => {
                return Err(GameError::new("Unrecognised grid description."));
            }
            _ if desc.is_none() => return Ok(()),
            _ => {
                let message = "Grid description strings not used with this grid type";
                return Err(GameError::new(message));
            }
        };
        let desc = desc.ok_or(MISSING_DESC)?;
        if desc.starts_with('G') {
            penrose_legacy::build(kind, width, height, desc).map(drop)
        } else {
            penrose::validate_desc(kind, desc)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use proptest::prelude::*;

    /// A grid with a random description, if the tiling has one.
    fn random_grid(tiling: Tiling, w: i32, h: i32, seed: &[u8]) -> Grid {
        let desc = tiling.new_desc(w, h, &mut RandomState::new(seed)).unwrap();
        Grid::new(tiling, w, h, desc.as_deref()).unwrap()
    }

    /// That everything a grid says about its parts fits together.
    fn check(grid: &Grid) {
        for (index, face) in grid.faces().iter().enumerate() {
            let this = FaceId::new(index);
            let count = face.dots.len();
            assert!(count >= 3 && count == face.edges.len());
            let mut area = 0;
            for i in 0..count {
                let ends = [face.dots[i], face.dots[(i + 1) % count]];
                let edge = &grid[face.edges[i]];
                assert_eq!(edge.other_end(ends[0]), ends[1]);
                assert_eq!(edge.other_end(ends[1]), ends[0]);
                assert!(edge.faces.contains(&Some(this)));
                assert_ne!(edge.across(this), Some(this));
                let [a, b] = ends.map(|dot| &grid[dot]);
                area += i64::from(a.x) * i64::from(b.y) - i64::from(b.x) * i64::from(a.y);
            }
            assert!(area > 0, "a face isn't clockwise");
        }
        for (index, dot) in grid.dots().iter().enumerate() {
            let this = DotId::new(index);
            let count = dot.edges.len();
            assert!(count >= 2 && count == dot.faces.len());
            assert!(dot.faces.iter().filter(|face| face.is_none()).count() <= 1);
            for i in 0..count {
                let edge = &grid[dot.edges[i]];
                assert!(edge.dots.contains(&this));
                let sides = [dot.faces[i], dot.faces[(i + 1) % count]];
                assert!(edge.faces == sides || edge.faces == [sides[1], sides[0]]);
            }
            let bounds = grid.bounds();
            assert!((bounds.left..=bounds.right).contains(&dot.x));
            assert!((bounds.top..=bounds.bottom).contains(&dot.y));
        }
    }

    #[test]
    fn all_tilings_fit_together() {
        for tiling in Tiling::ALL {
            for w in 1..=8 {
                for h in 1..=8 {
                    let grid = random_grid(tiling, w, h, b"fits");
                    check(&grid);
                    // Euler's formula, with the outside as a face.
                    let [faces, edges, dots] =
                        [grid.faces.len(), grid.edges.len(), grid.dots.len()];
                    if w > 1 && h > 1 && faces > 0 {
                        assert_eq!(faces + 1 + dots, edges + 2, "{tiling:?} {w}x{h}");
                    }
                }
            }
        }
    }

    #[test]
    fn grids_are_as_large_as_promised() {
        for tiling in Tiling::ALL {
            for (w, h) in [(5, 5), (6, 9), (11, 4)] {
                let bounds = random_grid(tiling, w, h, b"size").bounds();
                let size = tiling.size(w, h);
                let (width, height) = (bounds.right - bounds.left, bounds.bottom - bounds.top);
                assert!(
                    width <= size.width && height <= size.height,
                    "{tiling:?} {w}x{h}"
                );
                assert!(
                    2 * width > size.width && 2 * height > size.height,
                    "{tiling:?} {w}x{h}"
                );
            }
        }
    }

    /// C's numbers for some grids, so that a change shows without the C code too.
    #[test]
    fn descriptions_match_c() {
        let descs = [
            Tiling::PenroseP2,
            Tiling::PenroseP3,
            Tiling::Hats,
            Tiling::Spectres,
        ]
        .map(|tiling| {
            let mut rng = RandomState::new(b"12345");
            let desc = tiling.new_desc(10, 10, &mut rng).unwrap().unwrap();
            let grid = Grid::new(tiling, 10, 10, Some(&desc)).unwrap();
            (
                desc,
                grid.faces().len(),
                grid.edges().len(),
                grid.dots().len(),
            )
        });
        let expected = [
            ("81BABAVVBB", 64, 147, 84),
            ("81XXYCXYCCCC", 68, 152, 85),
            ("5,1,1,4,1,1,H", 57, 462, 406),
            ("312000D", 50, 411, 362),
        ];
        let expected =
            expected.map(|(desc, faces, edges, dots)| (desc.to_owned(), faces, edges, dots));
        assert_eq!(descs, expected);
    }

    #[test]
    fn nearest_edge_needs_a_place_beside_an_edge() {
        let grid = Grid::new(Tiling::Square, 1, 1, None).unwrap();
        let near = |x, y| grid.nearest_edge(x, y).map(EdgeId::index);
        assert_eq!(near(10, 1), Some(0));
        assert_eq!(near(19, 10), Some(1));
        assert_eq!(near(10, -10), Some(0));
        assert_eq!(near(10, -11), None);
        assert_eq!(near(-1, -1), None);
        assert_eq!(near(i32::MAX, i32::MIN), None);
    }

    #[test]
    fn incentre_can_be_away_from_the_middle() {
        // An L, whose corner has the most room.
        let mut builder = Builder::default();
        builder.face(
            (0, 0),
            &[(0, 0), (90, 0), (90, 30), (30, 30), (30, 90), (0, 90)],
        );
        let grid = builder.finish(30).unwrap();
        let centre = grid.incentre(FaceId::new(0));
        assert_eq!((centre.x, centre.y), (18, 18));
        assert!((centre.radius - 30.0 * (2.0 - 2.0_f64.sqrt())).abs() < 1e-9);
    }

    /// Sizes that pass C's checks, but not the ones here.
    #[test]
    fn sizes_that_do_not_fit_are_an_error() {
        assert!(Tiling::Hats.validate_size(60_000_000, 1).is_ok());
        assert!(Grid::new(Tiling::Hats, 60_000_000, 1, Some("0,0,0,H")).is_err());
        assert_eq!(Tiling::Hats.size(60_000_000, 1).width, i32::MAX);
        for tiling in Tiling::ALL {
            assert!(Grid::new(tiling, i32::MAX, i32::MAX, None).is_err());
            assert!(Grid::new(tiling, 0, 1, None).is_err());
        }
    }

    /// A valid description that is much longer than it needs to be.
    #[test]
    fn long_descriptions_do_not_use_up_the_stack() {
        for (tiling, desc) in [
            (Tiling::PenroseP2, format!("00{}", "A".repeat(100_000))),
            (Tiling::PenroseP3, format!("00{}", "X".repeat(100_000))),
            (Tiling::Hats, format!("0,0,{}H", "0,".repeat(100_000))),
            (Tiling::Spectres, format!("00{}G", "2".repeat(100_000))),
        ] {
            assert!(Grid::new(tiling, 2, 2, Some(&desc)).is_ok());
        }
    }

    proptest! {
        #[test]
        fn random_grids_fit_together(
            tiling in proptest::sample::select(Tiling::ALL.to_vec()),
            (w, h) in (1..=12_i32, 1..=12_i32),
            seed in proptest::collection::vec(any::<u8>(), 0..8),
        ) {
            check(&random_grid(tiling, w, h, &seed));
        }

        /// Whatever a description says, there is no panic. A valid one makes a grid.
        #[test]
        fn descriptions_never_panic(
            tiling in proptest::sample::select(Tiling::ALL.to_vec()),
            (w, h) in (1..=5_i32, 1..=5_i32),
            desc in prop_oneof![
                "[0-9]{0,3}[A-Z]{0,12}",
                "[0-9AB][0-9]{1,12}[GDJLXPSFY]",
                "[0-9][0-2][ABUV]{1,8}",
                "[0-9][0-2][CDXY]{1,8}",
                "([0-7],[0-3],([0-9]|1[0-2]),){1,5}[HTPF]",
                "[0-7],[0-3],(([0-9]|1[0-2]),){1,5}[HTPF]",
                "G-?[0-9]{1,12},-?[0-9]{1,4},-?[0-9]{1,4}",
                "G[ -9]{0,12}",
                any::<String>(),
            ],
        ) {
            let is_valid = tiling.validate_desc(w, h, Some(&desc)).is_ok();
            let grid = Grid::new(tiling, w, h, Some(&desc));
            prop_assert_eq!(grid.is_ok(), is_valid);
            if let Ok(grid) = grid {
                check(&grid);
            }
        }
    }
}
