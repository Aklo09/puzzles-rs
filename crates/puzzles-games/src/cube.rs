//! Port of third_party/puzzles-c/cube.c (upstream 616da16).
//!
//! Roll a cube, or another of the Platonic solids, around a grid. Rolling
//! onto a square swaps the colours of the square and of the face that lands
//! on it; collecting every blue square on the solid's faces wins. The solid
//! rolls with the arrow keys, with the numeric keypad (which adds
//! diagonals, for triangles) or towards a click.
//!
//! The dodecahedron is missing because pentagons don't tile a grid.
//!
//! C draws lines one pixel wide at every size. Here they get wider with the
//! grid, by the formula of C's Net; up to 48 pixels a square the drawing is
//! C's.

use std::f64::consts::PI;
use std::sync::Arc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, Modifiers, MouseAction, MouseButton};
use puzzles_core::config::ConfigItem;
use puzzles_core::drawing::Drawing;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

mod solids;

use solids::{CUBE, ICOSAHEDRON, OCTAHEDRON, TETRAHEDRON};

/// Pixels per grid unit: the side of a square or of a triangle.
const PREFERRED_GRID_SCALE: i32 = 48;
/// Seconds a roll takes.
const ROLL_TIME: f32 = 0.13;
/// Two points closer than this, squared, are the same (C's `APPROXEQ`).
const NEAR: f32 = 0.1;

puzzles_core::palette! {
    /// Cube's colours.
    ///
    /// C has only the first three, and draws the solid in the colours of the
    /// grid, where it is hard to make out.
    pub enum Col {
        /// The background and white squares.
        Background => Role(Background),
        /// The lines of the grid.
        Border => Role(Grid),
        /// Blue squares.
        Blue => Specific("blue"),
        /// The solid's white faces (C's `COL_BACKGROUND`).
        Face => Specific("face"),
        /// The solid's blue faces (C's `COL_BLUE`).
        BlueFace => Specific("blue_face"),
        /// The solid's edges (C's `COL_BORDER`).
        Edge => Role(Ink),
    }
}

/// A point in the grid's plane.
type Point = (f32, f32);
/// A point or a direction in space, `z` upwards.
type Vec3 = [f32; 3];

/// A solid at rest on an up-pointing square of the grid, its centre at the
/// origin and its edges 1 long.
#[doc(alias = "struct solid")]
struct Polyhedron {
    vertices: &'static [Vec3],
    /// Each face's vertices, in order around it.
    faces: &'static [&'static [usize]],
    /// Each face's normal, 1 long.
    normals: &'static [Vec3],
    /// How far a point is drawn from its place per unit of height, up and
    /// left, so that the solid isn't seen from straight above.
    shear: f32,
    /// The width of the margin around the grid.
    border: f32,
}

impl Polyhedron {
    /// The face the solid rests on.
    fn lowest_face(&self) -> usize {
        let height = |face: &[usize]| face.iter().fold(0.0, |sum, &v| sum + self.vertices[v][2]);
        let mut best = (0, height(self.faces[0]));
        for (i, face) in self.faces.iter().enumerate() {
            let z = height(face);
            if best.1 > z {
                best = (i, z);
            }
        }
        best.0
    }

    /// The angle between the two faces that share an edge, as the solid
    /// turns when it rolls over it.
    fn roll_angle(&self, edge: [usize; 2]) -> Option<f32> {
        let mut beside = (0..self.faces.len()).filter(|&i| {
            let on_edge = self.faces[i].iter().filter(|v| edge.contains(v));
            on_edge.count() == 2
        });
        let (a, b) = (beside.next()?, beside.next()?);
        let dot = (0..3).fold(0.0, |sum, i| sum + self.normals[a][i] * self.normals[b][i]);
        Some(dot.acos())
    }
}

/// A solid turned some way.
struct Pose {
    vertices: Vec<Vec3>,
    normals: Vec<Vec3>,
}

impl Pose {
    /// Turns a solid that rests on a square by `angle` about one of its
    /// edges, given by two vertices.
    #[doc(alias = "transform_poly")]
    fn new(solid: &Polyhedron, flip: bool, edge: [usize; 2], angle: f32) -> Self {
        let mut pose = Self {
            vertices: solid.vertices.to_vec(),
            normals: solid.normals.to_vec(),
        };
        pose.flip(flip);

        // About the z axis to bring the edge into line with the x axis,
        // then about that, then back again.
        let [from, to] = edge.map(|v| pose.vertices[v]);
        let (vx, vy) = (to[0] - from[0], to[1] - from[1]);
        let (cos, sin) = (angle.cos(), angle.sin());
        let turns = [
            [[vx, vy, 0.0], [-vy, vx, 0.0], [0.0, 0.0, 1.0]],
            [[1.0, 0.0, 0.0], [0.0, cos, sin], [0.0, -sin, cos]],
            [[vx, -vy, 0.0], [vy, vx, 0.0], [0.0, 0.0, 1.0]],
        ];
        for v in pose.vertices.iter_mut().chain(&mut pose.normals) {
            for turn in &turns {
                *v = turn.map(|row| row[0] * v[0] + row[1] * v[1] + row[2] * v[2]);
            }
        }
        pose
    }

    /// Turns the solid by half a turn about the z axis, between resting on
    /// an up-pointing and on a down-pointing triangle.
    #[doc(alias = "flip_poly")]
    fn flip(&mut self, flip: bool) {
        if flip {
            for v in self.vertices.iter_mut().chain(&mut self.normals) {
                v[0] = -v[0];
                v[1] = -v[1];
            }
        }
    }
}

/// The solids.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Solid {
    /// Four triangles.
    Tetrahedron,
    /// Six squares, on a rectangular grid.
    Cube,
    /// Eight triangles.
    Octahedron,
    /// Twenty triangles.
    Icosahedron,
}

impl Solid {
    const ALL: [Self; 4] = [
        Self::Tetrahedron,
        Self::Cube,
        Self::Octahedron,
        Self::Icosahedron,
    ];
    const NAMES: &'static [&'static str] = &["Tetrahedron", "Cube", "Octahedron", "Icosahedron"];

    /// Its letter in parameter strings.
    const fn letter(self) -> char {
        match self {
            Self::Tetrahedron => 't',
            Self::Cube => 'c',
            Self::Octahedron => 'o',
            Self::Icosahedron => 'i',
        }
    }

    fn polyhedron(self) -> &'static Polyhedron {
        match self {
            Self::Tetrahedron => &TETRAHEDRON,
            Self::Cube => &CUBE,
            Self::Octahedron => &OCTAHEDRON,
            Self::Icosahedron => &ICOSAHEDRON,
        }
    }

    /// How many classes the squares fall into, such that a face can only
    /// ever land on squares of one class. Each class needs as many blue
    /// squares as it has faces.
    const fn classes(self) -> usize {
        match self {
            Self::Tetrahedron => 4,
            Self::Octahedron => 2,
            Self::Cube | Self::Icosahedron => 1,
        }
    }

    /// The class of a square.
    fn class_of(self, square: &GridSquare) -> usize {
        match self {
            Self::Tetrahedron => square.tetra_class,
            Self::Octahedron => usize::from(square.shape == Shape::Down),
            Self::Cube | Self::Icosahedron => 0,
        }
    }

    /// How many faces land on the squares of each class.
    fn faces_per_class(self) -> usize {
        self.polyhedron().faces.len() / self.classes()
    }
}

/// Cube's parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// The solid that rolls.
    pub solid: Solid,
    /// The width of a grid of squares. A grid of triangles is a hexagon
    /// whose top and two lower diagonal sides are `d1` long.
    pub d1: i32,
    /// The height of a grid of squares, or the length of the hexagon's other
    /// three sides. If either is 0, the hexagon is a triangle.
    pub d2: i32,
}

impl Params {
    /// The number of squares, if it fits C's `int`. The parameters must not
    /// be negative.
    #[doc(alias = "grid_area")]
    fn area(&self) -> Option<i32> {
        let (d1, d2) = (self.d1, self.d2);
        if self.solid == Solid::Cube {
            return d1.checked_mul(d2);
        }
        let rhombuses = d1.checked_mul(d2)?.checked_mul(4)?;
        d1.checked_mul(d1)?
            .checked_add(d2.checked_mul(d2)?)?
            .checked_add(rhombuses)
    }

    /// The squares of the grid, in the order descriptions number them.
    #[doc(alias = "enum_grid_squares")]
    fn squares(self) -> Box<dyn Iterator<Item = GridSquare>> {
        let Self { solid, d1, d2 } = self;
        if solid == Solid::Cube {
            return Box::new(
                (0..d2).flat_map(move |y| (0..d1).map(move |x| GridSquare::square(x, y))),
            );
        }
        // Classes are counted from the first triangle, which points down
        // unless the top side has no length.
        let first = if d1 > 0 { (1 - d1) & 3 } else { 3 };
        Box::new((0..d1 + d2).flat_map(move |row| {
            let (down, up) = if row < d2 {
                (row + d1, row + d1 + 1)
            } else {
                let down = 2 * d2 + d1 - row;
                (down, down - 1)
            };
            let row_of = move |shape, len: i32| {
                (0..len).map(move |i| GridSquare::triangle(shape, row, 2 * i - (len - 1), first))
            };
            row_of(Shape::Down, down).chain(row_of(Shape::Up, up))
        }))
    }

    /// The left, top, right and bottom of the grid.
    #[doc(alias = "find_bbox")]
    fn bounds(self) -> Bounds {
        self.squares().fold(Bounds::NOTHING, |bounds, square| {
            bounds.with(square.corners())
        })
    }

    /// The width and height in pixels of the grid and its margin.
    #[doc(alias("XSIZE", "YSIZE"))]
    fn pixels(self, bounds: &Bounds, scale: f32) -> (i32, i32) {
        let margin = 2.0 * self.solid.polyhedron().border;
        (
            ((bounds.right - bounds.left + margin) * scale) as i32,
            ((bounds.bottom - bounds.top + margin) * scale) as i32,
        )
    }
}

/// A box around some points.
#[doc(alias = "struct bbox")]
struct Bounds {
    left: f32,
    top: f32,
    right: f32,
    bottom: f32,
}

impl Bounds {
    /// Around no points at all.
    const NOTHING: Self = Self {
        left: f32::INFINITY,
        top: f32::INFINITY,
        right: f32::NEG_INFINITY,
        bottom: f32::NEG_INFINITY,
    };

    fn with(self, points: &[Point]) -> Self {
        points.iter().fold(self, |bounds, &(x, y)| Self {
            left: bounds.left.min(x),
            top: bounds.top.min(y),
            right: bounds.right.max(x),
            bottom: bounds.bottom.max(y),
        })
    }
}

/// The ways the solid can roll. A square has all four; a triangle has three.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// `L`.
    Left,
    /// `R`.
    Right,
    /// `U`.
    Up,
    /// `D`.
    Down,
}

/// What a key asks for: a direction, or a diagonal, which on triangles means
/// one of the directions.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Heading {
    Straight(Dir),
    UpLeft,
    UpRight,
    DownLeft,
    DownRight,
}

/// The shape of a square of the grid, whatever its shape.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shape {
    Square,
    /// A triangle pointing up.
    Up,
    /// A triangle pointing down (C's `flip`).
    Down,
}

impl Shape {
    /// The corners at the ends of the side in a direction, or `None` if
    /// there is no side.
    #[doc(alias = "directions")]
    const fn side(self, dir: Dir) -> Option<[usize; 2]> {
        match (self, dir) {
            (Self::Square | Self::Down, Dir::Left) | (Self::Up, Dir::Right) => Some([0, 1]),
            (Self::Square, Dir::Right) => Some([2, 3]),
            (Self::Square, Dir::Up) => Some([0, 3]),
            (Self::Square, Dir::Down) | (Self::Up, Dir::Left) | (Self::Down, Dir::Right) => {
                Some([1, 2])
            }
            (Self::Up, Dir::Down) | (Self::Down, Dir::Up) => Some([0, 2]),
            (Self::Up, Dir::Up) | (Self::Down, Dir::Down) => None,
        }
    }

    /// The direction a key stands for here, if there is a side that way.
    fn direction(self, heading: Heading) -> Option<Dir> {
        let dir = match (heading, self) {
            (Heading::Straight(dir), _) => dir,
            (_, Self::Square) => return None,
            // The side at the top, or the two that slope down to the point.
            (Heading::UpLeft | Heading::UpRight, Self::Down) => Dir::Up,
            (Heading::DownLeft | Heading::DownRight, Self::Up) => Dir::Down,
            (Heading::UpLeft | Heading::DownLeft, _) => Dir::Left,
            (Heading::UpRight | Heading::DownRight, _) => Dir::Right,
        };
        self.side(dir).map(|_| dir)
    }

    /// The direction of a click, as the angle clockwise from the right, in
    /// `-PI..=PI`.
    fn towards(self, angle: f64) -> Dir {
        match self {
            Self::Square => {
                if angle.abs() > 3.0 * PI / 4.0 {
                    Dir::Left
                } else if angle.abs() < PI / 4.0 {
                    Dir::Right
                } else if angle > 0.0 {
                    Dir::Down
                } else {
                    Dir::Up
                }
            }
            Self::Up => {
                if angle < -PI / 2.0 || angle > 5.0 * PI / 6.0 {
                    Dir::Left
                } else if angle > PI / 6.0 {
                    Dir::Down
                } else {
                    Dir::Right
                }
            }
            Self::Down => {
                if angle > PI / 2.0 || angle < -5.0 * PI / 6.0 {
                    Dir::Left
                } else if angle < -PI / 6.0 {
                    Dir::Up
                } else {
                    Dir::Right
                }
            }
        }
    }
}

/// A square of the grid, or a triangle.
#[derive(Clone, Debug)]
struct GridSquare {
    centre: Point,
    shape: Shape,
    /// Its corners; a triangle has only the first three.
    corners: [Point; 4],
    /// Which face of a tetrahedron can land here.
    tetra_class: usize,
}

impl GridSquare {
    fn square(x: i32, y: i32) -> Self {
        let (x, y) = (x as f32, y as f32);
        Self {
            centre: (x, y),
            shape: Shape::Square,
            corners: [
                (x - 0.5, y - 0.5),
                (x - 0.5, y + 0.5),
                (x + 0.5, y + 0.5),
                (x + 0.5, y - 0.5),
            ],
            tetra_class: 0,
        }
    }

    /// A triangle `ix` half units right of the middle. Classes are counted
    /// from `first`.
    fn triangle(shape: Shape, row: i32, ix: i32, first: i32) -> Self {
        let height = (3.0_f64.sqrt() / 2.0) as f32;
        let x = ix as f32 * 0.5;
        let y = height * row as f32;
        let (centre, corners) = if shape == Shape::Down {
            (
                (x, y + height / 3.0),
                [(x - 0.5, y), (x, y + height), (x + 0.5, y)],
            )
        } else {
            (
                (x, y + 2.0 * height / 3.0),
                [(x + 0.5, y + height), (x, y), (x - 0.5, y + height)],
            )
        };
        let [a, b, c] = corners;
        let ix = ix - first;
        Self {
            centre,
            shape,
            corners: [a, b, c, c],
            tetra_class: (((row + (ix & 1)) & 2) ^ (ix & 3)) as usize,
        }
    }

    fn corners(&self) -> &[Point] {
        match self.shape {
            Shape::Square => &self.corners,
            Shape::Up | Shape::Down => &self.corners[..3],
        }
    }

    /// Finds which vertex of a solid that rests on the square is at each of
    /// its corners. `None` if the solid isn't aligned with the square.
    #[doc(alias = "align_poly")]
    fn align(&self, vertices: &[Vec3]) -> Option<[usize; 4]> {
        let square = |x: f32| x * x;
        let flip = if self.shape == Shape::Down { -1.0 } else { 1.0 };
        let lowest = vertices.iter().fold(0.0_f32, |low, v| low.min(v[2]));
        let mut found = [0; 4];
        for (corner, vertex) in self.corners().iter().zip(&mut found) {
            let mut here = vertices.iter().enumerate().filter(|(_, v)| {
                let distance = square(v[0] * flip - corner.0 + self.centre.0)
                    + square(v[1] * flip - corner.1 + self.centre.1)
                    + square(v[2] - lowest);
                distance < NEAR
            });
            *vertex = here.next()?.0;
            if here.next().is_some() {
                return None;
            }
        }
        Some(found)
    }
}

/// A roll, for the animation.
#[derive(Clone, Debug)]
struct Roll {
    /// The square it started from.
    from: usize,
    /// The corners of that square the solid rolled over.
    corners: [usize; 2],
    /// The solid's vertices at those corners.
    vertices: [usize; 2],
    /// How far it turned.
    angle: f32,
}

/// A position.
#[derive(Clone, Debug)]
pub struct State {
    params: Params,
    grid: Arc<[GridSquare]>,
    /// Which squares are blue.
    blue: Vec<bool>,
    /// Which faces are blue. Faces are numbered by where they are, not by
    /// which face of the solid came to be there.
    #[doc(alias = "facecolours")]
    blue_faces: Vec<bool>,
    /// The square the solid is on.
    current: usize,
    /// The roll that led here; `None` at the start.
    last_roll: Option<Roll>,
    /// The move count when the puzzle was completed; 0 until then.
    completed: i32,
    move_count: i32,
}

impl State {
    fn here(&self) -> &GridSquare {
        &self.grid[self.current]
    }

    /// The square next to the solid's in a direction, and the corners of the
    /// solid's square that both share.
    #[doc(alias = "find_move_dest")]
    fn neighbour(&self, dir: Dir) -> Option<(usize, [usize; 2])> {
        let here = self.here();
        let side = here.shape.side(dir)?;
        let ends = side.map(|corner| here.corners[corner]);
        let shares = |square: &GridSquare| {
            let square_of = |x: f32| x * x;
            let near = |a: Point, b: Point| square_of(a.0 - b.0) + square_of(a.1 - b.1) < NEAR;
            let shared = square
                .corners()
                .iter()
                .map(|&corner| ends.iter().filter(|&&end| near(corner, end)).count());
            shared.sum::<usize>() == 2
        };
        let next = (0..self.grid.len()).find(|&i| i != self.current && shares(&self.grid[i]))?;
        Some((next, side))
    }

    /// Rolls the solid. `None` if there is no square that way.
    fn roll(&self, dir: Dir) -> Option<Self> {
        let solid = self.params.solid.polyhedron();
        let (current, corners) = self.neighbour(dir)?;
        let (from, to) = (self.here(), &self.grid[current]);

        // The two vertices that stay in place, and the turn about them.
        let resting = from.align(solid.vertices)?;
        let vertices = corners.map(|corner| resting[corner]);
        let mut angle = solid.roll_angle(vertices)?;

        // Which way round to turn: the way that lands on the square. Both do
        // for a cube, where C goes by the direction, as found by trial and
        // error.
        if self.params.solid == Solid::Cube && dir == Dir::Up {
            angle = -angle;
        }
        let (angle, pose) = [angle, -angle].into_iter().find_map(|angle| {
            let mut pose = Pose::new(solid, from.shape == Shape::Down, vertices, angle);
            pose.flip(to.shape == Shape::Down);
            to.align(&pose.vertices)?;
            Some((angle, pose))
        })?;

        // The solid now looks as before, but with its faces permuted.
        let permuted = solid.normals.iter().map(|normal| {
            let same = |other: &Vec3| {
                let distance = (0..3).fold(0.0, |sum, i| {
                    let d = other[i] - normal[i];
                    sum + d * d
                });
                distance * distance < NEAR
            };
            let face = pose.normals.iter().position(same)?;
            Some(self.blue_faces[face])
        });
        let mut state = Self {
            blue_faces: permuted.collect::<Option<_>>()?,
            current,
            last_roll: Some(Roll {
                from: self.current,
                corners,
                vertices,
                angle,
            }),
            move_count: self.move_count + 1,
            ..self.clone()
        };

        // The square and the face on it swap colours. Not once the puzzle is
        // completed: the blue solid may roll around the grid as a reward.
        if state.completed == 0 {
            let lowest = solid.lowest_face();
            std::mem::swap(&mut state.blue_faces[lowest], &mut state.blue[current]);
            if state.blue_faces.iter().all(|&blue| blue) {
                state.completed = state.move_count;
            }
        }
        Some(state)
    }
}

/// The size and place of what is drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    /// Pixels per grid unit.
    scale: f32,
    /// The pixel at the grid's origin.
    origin: (i32, i32),
    /// The size of the picture in pixels.
    size: (i32, i32),
}

impl DrawState {
    /// The width of every line in pixels: 1 up to 48 pixels a grid unit, as
    /// in C at every size, and one more for every 48 pixels after that.
    fn line(&self) -> i32 {
        ((self.scale as i32 + 47) / 48).max(1)
    }

    fn pixel(&self, (x, y): Point) -> (i32, i32) {
        (
            (x * self.scale) as i32 + self.origin.0,
            (y * self.scale) as i32 + self.origin.1,
        )
    }
}

/// Cube, the game.
#[derive(Debug)]
pub struct Cube;

impl Game for Cube {
    type Params = Params;
    type State = State;
    type Ui = ();
    type DrawState = DrawState;
    type Move = Dir;

    const NAME: &'static str = "Cube";
    const PREFERRED_TILESIZE: i32 = PREFERRED_GRID_SCALE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const WANTS_STATUSBAR: bool = true;

    fn default_params() -> Params {
        Params {
            solid: Solid::Cube,
            d1: 4,
            d2: 4,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (name, solid, d1, d2) in [
            ("Cube", Solid::Cube, 4, 4),
            ("Tetrahedron", Solid::Tetrahedron, 1, 2),
            ("Octahedron", Solid::Octahedron, 2, 2),
            ("Icosahedron", Solid::Icosahedron, 3, 3),
        ] {
            menu.add_preset(name, Params { solid, d1, d2 });
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let mut s = s.as_bytes();
        if let Some((&letter, rest)) = s.split_first()
            && let Some(solid) = Solid::ALL
                .into_iter()
                .find(|solid| solid.letter() == char::from(letter))
        {
            params.solid = solid;
            s = rest;
        }
        params.d1 = atoi(s);
        params.d2 = params.d1;
        if let Some(rest) = skip_digits(s).strip_prefix(b"x") {
            params.d2 = atoi(rest);
        }
    }

    fn encode_params(params: &Params, _full: bool) -> String {
        let Params { solid, d1, d2 } = params;
        format!("{}{d1}x{d2}", solid.letter())
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::choices("Type of solid", Solid::NAMES, params.solid as usize),
            ConfigItem::string("Width / top", params.d1.to_string()),
            ConfigItem::string("Height / bottom", params.d2.to_string()),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        let wrong = || GameError::new("Unexpected configuration fields");
        let [solid, d1, d2] = config else {
            return Err(wrong());
        };
        let number =
            |item: &ConfigItem| item.as_str().map(|s| atoi(s.as_bytes())).ok_or_else(wrong);
        Ok(Params {
            solid: solid
                .selected()
                .and_then(|i| Solid::ALL.get(i).copied())
                .ok_or_else(wrong)?,
            d1: number(d1)?,
            d2: number(d2)?,
        })
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        let &Params { solid, d1, d2 } = params;
        let too_large = GameError::new("Grid area must not be unreasonably large");
        if d1 < 0 || d2 < 0 {
            return Err(GameError::new("Grid dimensions may not be negative"));
        }
        if solid == Solid::Cube {
            if d1 <= 1 || d2 <= 1 {
                return Err(GameError::new(
                    "Both grid dimensions must be greater than one",
                ));
            }
        } else if d1 == 0 && d2 == 0 {
            return Err(GameError::new(
                "At least one grid dimension must be greater than zero",
            ));
        } else if d2 > 0
            && d1
                .checked_mul(d1)
                .zip(d2.checked_mul(d2))
                .and_then(|(a, b)| i32::MAX.checked_sub(a)?.checked_sub(b))
                .is_none_or(|room| i64::from(d1) * i64::from(d2) > i64::from(room / d2))
        {
            // C's check divides by `d2` where 4 would do, so it rejects some
            // grids that would fit.
            return Err(too_large);
        }
        let Some(area) = params.area() else {
            return Err(too_large);
        };

        // Every class needs a blue square for each of its faces. Stops as
        // soon as there are enough: a grid can have 2^31 squares.
        let mut missing = vec![solid.faces_per_class(); solid.classes()];
        for square in params.squares() {
            let class = &mut missing[solid.class_of(&square)];
            *class = class.saturating_sub(1);
            if missing.iter().all(|&n| n == 0) {
                break;
            }
        }
        if missing.iter().any(|&n| n > 0) {
            return Err(GameError::new(
                "Not enough grid space to place all blue faces",
            ));
        }
        if area as usize <= solid.polyhedron().faces.len() {
            return Err(GameError::new(
                "Not enough space to place the solid on an empty square",
            ));
        }
        Ok(())
    }

    // C: cube.c, new_game_desc()
    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let solid = params.solid;
        let mut classes = vec![Vec::new(); solid.classes()];
        let mut area = 0;
        for square in params.squares() {
            classes[solid.class_of(&square)].push(area);
            area += 1;
        }

        let mut blue = vec![false; area];
        for class in &mut classes {
            for _ in 0..solid.faces_per_class() {
                let pick = rng.upto(class.len() as u32) as usize;
                blue[class.remove(pick)] = true;
            }
        }

        // The blue squares as hex digits, four squares each, the first the
        // highest bit. Then the square the solid starts on, which is white.
        let mut desc = String::with_capacity(area / 4 + 12);
        for four in blue.chunks(4) {
            let digit = (0..4).fold(0, |digit, i| {
                digit << 1 | usize::from(four.get(i).is_some_and(|&blue| blue))
            });
            desc.push(char::from(b"0123456789ABCDEF"[digit]));
        }
        let white: Vec<usize> = (0..area).filter(|&i| !blue[i]).collect();
        let start = white[rng.upto(white.len() as u32) as usize];
        NewDesc::new(format!("{desc},{start}"))
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let digits = params.area().unwrap_or(0) as usize;
        let digits = digits.div_ceil(4);
        let desc = desc.as_bytes();
        let hex = desc
            .iter()
            .take(digits)
            .take_while(|b| b.is_ascii_hexdigit());
        if hex.count() < digits {
            return Err(GameError::new("Not enough hex digits at start of string"));
        }
        let Some(start) = desc[digits..].strip_prefix(b",") else {
            return Err(GameError::new("Expected ',' after hex digits"));
        };
        if start.is_empty() || !start.iter().all(u8::is_ascii_digit) {
            return Err(GameError::new("Expected decimal integer after ','"));
        }
        Ok(())
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let grid: Arc<[GridSquare]> = params.squares().collect();
        let (digits, start) = desc.split_once(',').unwrap_or((desc, ""));
        let blue = digits
            .chars()
            .flat_map(|c| {
                let digit = c.to_digit(16).unwrap_or(0);
                [8, 4, 2, 1].map(|bit| digit & bit != 0)
            })
            .chain(std::iter::repeat(false))
            .take(grid.len())
            .collect();
        // A square that isn't there means the first.
        let current = usize::try_from(atoi(start.as_bytes()))
            .ok()
            .filter(|&i| i < grid.len())
            .unwrap_or(0);
        State {
            params: *params,
            blue,
            blue_faces: vec![false; params.solid.polyhedron().faces.len()],
            current,
            grid,
            last_roll: None,
            completed: 0,
            move_count: 0,
        }
    }

    fn status(state: &State) -> GameStatus {
        if state.completed != 0 {
            GameStatus::Won
        } else {
            GameStatus::Ongoing
        }
    }

    fn new_ui(_state: Option<&State>) {}

    // C: cube.c, interpret_move()
    fn interpret_move(
        state: &State,
        _ui: &mut (),
        ds: &DrawState,
        x: i32,
        y: i32,
        button: Button,
    ) -> MoveResult<Dir> {
        use Heading::{DownLeft, DownRight, Straight, UpLeft, UpRight};

        let here = state.here();
        let keypad = button.mods.contains(Modifiers::NUM_KEYPAD);
        let heading = match button.kind {
            ButtonKind::Cursor(CursorKey::Up) if !keypad => Straight(Dir::Up),
            ButtonKind::Cursor(CursorKey::Down) if !keypad => Straight(Dir::Down),
            ButtonKind::Cursor(CursorKey::Left) if !keypad => Straight(Dir::Left),
            ButtonKind::Cursor(CursorKey::Right) if !keypad => Straight(Dir::Right),
            ButtonKind::Key('8') if keypad => Straight(Dir::Up),
            ButtonKind::Key('2') if keypad => Straight(Dir::Down),
            ButtonKind::Key('4') if keypad => Straight(Dir::Left),
            ButtonKind::Key('6') if keypad => Straight(Dir::Right),
            ButtonKind::Key('7') if keypad => UpLeft,
            ButtonKind::Key('1') if keypad => DownLeft,
            ButtonKind::Key('9') if keypad => UpRight,
            ButtonKind::Key('3') if keypad => DownRight,
            ButtonKind::Mouse(MouseButton::Left, MouseAction::Press) if !keypad => {
                let (cx, cy) = ds.pixel(here.centre);
                if (x, y) == (cx, cy) {
                    return MoveResult::NoEffect;
                }
                let (dx, dy) = (f64::from(x) - f64::from(cx), f64::from(y) - f64::from(cy));
                Straight(here.shape.towards(dy.atan2(dx)))
            }
            _ => return MoveResult::Unused,
        };
        here.shape
            .direction(heading)
            .filter(|&dir| state.neighbour(dir).is_some())
            .map_or(MoveResult::NoEffect, MoveResult::Move)
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, &dir: &Dir) -> Option<State> {
        from.roll(dir)
    }

    fn encode_move(mv: &Dir, out: &mut String) {
        out.push(match mv {
            Dir::Left => 'L',
            Dir::Right => 'R',
            Dir::Up => 'U',
            Dir::Down => 'D',
        });
    }

    fn decode_move(state: &State, text: &str) -> Result<Dir, MoveParseError> {
        // As C, which ignores whatever follows the letter.
        let dir = match text.as_bytes().first() {
            Some(b'L') => Dir::Left,
            Some(b'R') => Dir::Right,
            Some(b'U') => Dir::Up,
            Some(b'D') => Dir::Down,
            _ => return Err(MoveParseError),
        };
        state.neighbour(dir).map(|_| dir).ok_or(MoveParseError)
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &()) -> (i32, i32) {
        params.pixels(&params.bounds(), tilesize as f32)
    }

    fn new_drawstate(_state: &State) -> DrawState {
        DrawState {
            scale: 0.0,
            origin: (0, 0),
            size: (0, 0),
        }
    }

    fn set_size(ds: &mut DrawState, params: &Params, tilesize: i32) {
        let bounds = params.bounds();
        let border = params.solid.polyhedron().border;
        ds.scale = tilesize as f32;
        ds.origin = (
            (-(bounds.left - border) * ds.scale) as i32,
            (-(bounds.top - border) * ds.scale) as i32,
        );
        ds.size = params.pixels(&bounds, ds.scale);
    }

    // C: cube.c, game_redraw()
    fn redraw(
        dr: &mut Drawing<'_>,
        ds: &mut DrawState,
        old: Option<&State>,
        state: &State,
        dir: i32,
        _ui: &(),
        anim_time: f32,
        _flash_time: f32,
    ) {
        let (width, height) = ds.size;
        dr.rect(0, 0, width, height, Col::Background);

        // A roll shows the position before it until it ends. An undo shows
        // the roll it undoes backwards.
        let (shown, rolling, time) = match old {
            None => (state, None, 0.0),
            Some(old) if dir < 0 => (state, Some(old), ROLL_TIME - anim_time),
            Some(old) => (old, Some(state), anim_time),
        };
        for (square, &blue) in shown.grid.iter().zip(&shown.blue) {
            let corners: Vec<_> = square.corners().iter().map(|&p| ds.pixel(p)).collect();
            let fill = if blue { Col::Blue } else { Col::Background };
            draw_face(dr, ds, &corners, fill, Col::Border);
        }
        let roll = rolling.and_then(|state| state.last_roll.as_ref());
        draw_solid(dr, ds, shown, roll, time);

        dr.update(0, 0, width, height);
        dr.status_bar(&format!(
            "{}Moves: {}",
            if shown.completed != 0 {
                "COMPLETED! "
            } else {
                ""
            },
            if shown.completed != 0 {
                shown.completed
            } else {
                shown.move_count
            }
        ));
    }

    fn anim_length(_old: &State, _new: &State, _dir: i32, _ui: &mut ()) -> f32 {
        ROLL_TIME
    }

    fn cursor_location(_ui: &(), ds: &DrawState, state: &State, _params: &Params) -> Option<Rect> {
        let bounds = Bounds::NOTHING.with(state.here().corners());
        let (x, y) = ds.pixel((bounds.left, bounds.top));
        Some(Rect {
            x,
            y,
            w: ((bounds.right - bounds.left) * ds.scale) as i32,
            h: ((bounds.bottom - bounds.top) * ds.scale) as i32,
        })
    }
}

/// Draws the solid at rest, or `time` seconds into a roll.
fn draw_solid(dr: &mut Drawing<'_>, ds: &DrawState, state: &State, roll: Option<&Roll>, time: f32) {
    let solid = state.params.solid.polyhedron();
    let (square, corners, vertices, angle) = if let Some(roll) = roll {
        (
            &state.grid[roll.from],
            roll.corners,
            roll.vertices,
            roll.angle * time / ROLL_TIME,
        )
    } else {
        let here = state.here();
        // Aligned unless the grid is so large that `f32` can't tell its
        // squares apart.
        let [a, b, ..] = here.align(solid.vertices).unwrap_or([0, 1, 2, 3]);
        (here, [0, 1], [a, b], 0.0)
    };
    let mut pose = Pose::new(solid, square.shape == Shape::Down, vertices, angle);

    // Put the two vertices it turns about on their corners.
    let ends = corners.map(|corner| square.corners[corner]);
    let shift: Vec3 = std::array::from_fn(|axis| {
        let mut sum = 0.0;
        for (&(x, y), vertex) in ends.iter().zip(vertices) {
            sum += [x, y, 0.0][axis] - pose.vertices[vertex][axis];
        }
        sum / 2.0
    });
    for vertex in &mut pose.vertices {
        for (coordinate, by) in vertex.iter_mut().zip(shift) {
            *coordinate += by;
        }
    }

    for (face, &blue) in solid.faces.iter().zip(&state.blue_faces) {
        let points: Vec<Point> = face
            .iter()
            .map(|&v| {
                let [x, y, z] = pose.vertices[v];
                (x - z * solid.shear, y - z * solid.shear)
            })
            .collect();
        // The corners of a face that looks away go round the other way.
        let [a, b, c, ..] = points[..] else { continue };
        let turn = (b.0 - a.0) * (c.1 - b.1) - (b.1 - a.1) * (c.0 - b.0);
        if turn <= 0.0 {
            continue;
        }
        let pixels: Vec<_> = points
            .iter()
            .map(|&(x, y)| {
                (
                    (x * ds.scale).floor() as i32 + ds.origin.0,
                    (y * ds.scale).floor() as i32 + ds.origin.1,
                )
            })
            .collect();
        let fill = if blue { Col::BlueFace } else { Col::Face };
        draw_face(dr, ds, &pixels, fill, Col::Edge);
    }
}

/// Draws a square of the grid or a face of the solid, with its outline.
fn draw_face(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    corners: &[(i32, i32)],
    fill: Col,
    outline: Col,
) {
    dr.polygon(corners, Some(fill), outline);
    let width = ds.line();
    if width > 1 {
        // Through the middle of the pixels the polygon's own outline takes.
        let middle = |(x, y): (i32, i32)| (x as f32 + 0.5, y as f32 + 0.5);
        for (i, &from) in corners.iter().enumerate() {
            let (x1, y1) = middle(from);
            let (x2, y2) = middle(corners[(i + 1) % corners.len()]);
            dr.thick_line(width as f32, x1, y1, x2, y2, outline);
        }
    }
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn params(id: &str) -> Params {
        let mut p = Cube::default_params();
        Cube::decode_params(&mut p, id);
        p
    }

    fn game(id: &str) -> State {
        let (p, desc) = id.split_once(':').expect("params:desc");
        let p = params(p);
        Cube::validate_params(&p, true).expect("valid parameters");
        Cube::validate_desc(&p, desc).expect("a valid description");
        Cube::new_game(&mut GameCtx::new(), &p, desc)
    }

    fn play(state: &State, moves: &str) -> State {
        moves.chars().fold(state.clone(), |state, letter| {
            let dir = Cube::decode_move(&state, &letter.to_string()).expect("a move");
            state.roll(dir).expect("a legal move")
        })
    }

    #[test]
    fn solids_are_regular() {
        for solid in Solid::ALL {
            let p = solid.polyhedron();
            // Euler: V - E + F = 2, with every edge on two faces.
            let sides: usize = p.faces.iter().map(|face| face.len()).sum();
            assert_eq!(p.vertices.len() + p.faces.len(), sides / 2 + 2, "{solid:?}");
            assert_eq!(p.faces.len(), p.normals.len());
            for face in p.faces {
                for (i, &v) in face.iter().enumerate() {
                    let edge = [v, face[(i + 1) % face.len()]];
                    assert!(p.roll_angle(edge).is_some(), "{solid:?} {edge:?}");
                }
            }
        }
    }

    #[test]
    fn a_square_and_the_face_on_it_swap_colours() {
        // Blue squares 1 and 2; the cube starts on 0.
        let start = game("c4x4:6000,0");
        let picked = play(&start, "R");
        assert_eq!(picked.current, 1);
        assert!(!picked.blue[1]);
        assert_eq!(picked.blue_faces.iter().filter(|&&b| b).count(), 1);
        // Four rolls on, the same face lands again and puts the blue down.
        let dropped = play(&picked, "DDDUUU");
        assert_eq!(dropped.current, 1);
        assert!(play(&start, "D").blue_faces.iter().all(|&b| !b));
    }

    #[test]
    fn rolling_back_undoes_a_roll() {
        for id in [
            "c4x4:6A31,0",
            "t1x2:3C88,0",
            "o2x2:F00F00,9",
            "i3x3:F0F0F0F0F0F0F0,5",
        ] {
            let start = game(id);
            for (dir, back) in [("L", "R"), ("R", "L"), ("U", "D"), ("D", "U")] {
                if Cube::decode_move(&start, dir).is_err() {
                    continue;
                }
                let state = play(&play(&start, dir), back);
                assert_eq!(state.current, start.current, "{id} {dir}");
            }
        }
    }

    #[test]
    fn diagonals_are_for_triangles() {
        use Heading::{DownLeft, UpLeft, UpRight};
        assert_eq!(Shape::Square.direction(UpLeft), None);
        assert_eq!(Shape::Down.direction(UpLeft), Some(Dir::Up));
        assert_eq!(Shape::Down.direction(DownLeft), Some(Dir::Left));
        assert_eq!(Shape::Up.direction(DownLeft), Some(Dir::Down));
        assert_eq!(Shape::Up.direction(UpRight), Some(Dir::Right));
        assert_eq!(Shape::Up.direction(Heading::Straight(Dir::Up)), None);
    }

    #[test]
    fn a_grid_has_its_area() {
        for solid in ["c", "t"] {
            for d1 in 0..6 {
                for d2 in 0..6 {
                    let p = params(&format!("{solid}{d1}x{d2}"));
                    assert_eq!(p.squares().count(), p.area().unwrap() as usize, "{p:?}");
                }
            }
        }
    }

    #[test]
    fn huge_grids_are_rejected_or_checked_quickly() {
        let error = |id| {
            Cube::validate_params(&params(id), true)
                .err()
                .map(|e| e.message().to_owned())
        };
        let too_large = Some("Grid area must not be unreasonably large".to_owned());
        assert_eq!(error("c46341x46341"), too_large);
        assert_eq!(error("t46341x0"), too_large);
        assert_eq!(error("o2147483647x2147483647"), too_large);
        // C's area overflows here.
        assert_eq!(error("i46339x1"), too_large);
        assert_eq!(error("c46340x46340"), None);
        assert_eq!(error("t0x46340"), None);
    }

    proptest! {
        /// Whatever a save file holds, playing it doesn't panic, and the
        /// number of blue squares and faces stays the same.
        #[test]
        fn blue_is_never_lost(
            solid in prop::sample::select(Solid::ALL.to_vec()),
            d1 in 0..5,
            d2 in 0..5,
            seed: [u8; 4],
            moves in "[LRUD]{0,40}",
        ) {
            let p = Params { solid, d1, d2 };
            prop_assume!(Cube::validate_params(&p, true).is_ok());
            let desc = Cube::new_desc(&p, &mut RandomState::new(&seed), false).desc;
            let mut state = Cube::new_game(&mut GameCtx::new(), &p, &desc);
            let blue = |s: &State| {
                s.blue.iter().chain(&s.blue_faces).filter(|&&b| b).count()
            };
            for letter in moves.chars() {
                if let Ok(dir) = Cube::decode_move(&state, &letter.to_string()) {
                    state = state.roll(dir).expect("an aligned solid");
                    prop_assert_eq!(blue(&state), solid.polyhedron().faces.len());
                }
            }
        }
    }
}
