//! Port of third_party/puzzles-c/untangle.c (upstream 616da16).
//!
//! Untangle: move the points, which are joined by lines, until no two lines cross.
//!
//! Drag points with the mouse. With the keyboard, the arrow keys go to the nearest
//! point in a direction, and Tab, Shift+Tab and Space to the next or the previous
//! one. Enter picks the point up, the arrow keys move it by half a square, and
//! Enter puts it down.
//!
//! Known C behaviour kept as is:
//! * a solved game stays solved, also when lines cross again;
//! * a drag that ends outside the board is cancelled;
//! * an arrow key without a selected point starts at the first one, but isn't used
//!   if there is no point in its direction;
//! * with points on a grid, a point picked up with the keyboard from outside the
//!   grid can move by a step more than it should;
//! * a typed-in graph has no Solve, as only the generator knows a solution.
//!
//! Different from C:
//! * above 64 pixels a tile, points, numbers and lines grow with the tile, and so
//!   does how close to a point a click has to be. C draws them the same at every
//!   size;
//! * C has a darker colour for the window around the board. Here that is up to the
//!   app;
//! * points shown as numbers have colours of their own (see [`Col`]);
//! * numbers have 64 bits on every system. C's `long` has 32 on Windows, where the
//!   arrow keys find the wrong point in large pictures.

mod generator;
mod geometry;

use std::fmt::Write as _;
use std::rc::Rc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, Modifiers, MouseAction};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::game::{
    Game, GameCtx, GameError, GameFlags, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, scan_long, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

pub use geometry::Point;
use geometry::{circle, do_cross};

const PREFERRED_TILE_SIZE: i32 = 64;
/// In seconds.
const FLASH_TIME: f32 = 0.3;
/// How long a move takes that wasn't a drag, in seconds.
const ANIM_TIME: f32 = 0.13;
/// How long Solve's move takes, in seconds.
const SOLVE_ANIM_TIME: f32 = 0.5;

puzzles_core::palette! {
    /// Untangle's colours.
    pub enum Col {
        Background => Role(Background),
        #[doc(alias = "COL_LINE")]
        Edge => Specific("edge"),
        /// A line that crosses another, if they are to be shown.
        #[doc(alias = "COL_CROSSEDLINE")]
        CrossedEdge => Role(Error),
        /// The outlines of points.
        Outline => Specific("outline"),
        Point => Specific("point"),
        /// The point that is moved.
        #[doc(alias = "COL_DRAGPOINT")]
        DraggedPoint => Specific("dragged_point"),
        /// The point selected with the keyboard.
        #[doc(alias = "COL_CURSORPOINT")]
        CursorPoint => Specific("cursor_point"),
        /// Points with a line to the one that is moved.
        #[doc(alias = "COL_NEIGHBOUR")]
        NeighbourPoint => Specific("neighbour_point"),
        /// The background in every other frame of the flash.
        Flash1 => Specific("flash1"),
        /// The background in the other frames of the flash.
        Flash2 => Specific("flash2"),
        /// A point shown as a number. C draws it in `COL_POINT`.
        Number => Specific("number"),
        /// A number that is moved. C draws it in `COL_DRAGPOINT`.
        DraggedNumber => Specific("dragged_number"),
        /// A number selected with the keyboard. C draws it in `COL_CURSORPOINT`.
        CursorNumber => Specific("cursor_number"),
        /// Numbers with a line to the one that is moved. C draws them in
        /// `COL_NEIGHBOUR`.
        NeighbourNumber => Specific("neighbour_number"),
    }
}

/// The size of the graph.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// How many points there are, at least 4.
    #[doc(alias = "n")]
    pub points: i32,
}

/// The width and height of the board in squares: about three for each point.
#[doc(alias = "COORDLIMIT")]
fn width(points: i32) -> i64 {
    (i64::from(points) * 3).isqrt()
}

/// A line between two points.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Edge {
    /// Less than `b`.
    a: usize,
    b: usize,
}

impl Edge {
    /// The ends are in any order.
    fn new(a: usize, b: usize) -> Self {
        Self {
            a: a.min(b),
            b: a.max(b),
        }
    }

    const fn has_end(self, point: usize) -> bool {
        self.a == point || self.b == point
    }

    const fn has_end_of(self, other: Self) -> bool {
        self.has_end(other.a) || self.has_end(other.b)
    }
}

/// Reads the lines of a description, in its order.
fn parse_edges(params: Params, desc: &str) -> Result<Vec<Edge>, &'static str> {
    let mut rest = desc.as_bytes();
    let mut edges = Vec::new();
    let point = |rest: &[u8]| {
        let point = usize::try_from(atoi(rest)).ok();
        point
            .filter(|&point| point < params.points as usize)
            .ok_or("Number out of range in game description")
    };
    while !rest.is_empty() {
        let a = point(rest)?;
        rest = skip_digits(rest)
            .strip_prefix(b"-")
            .ok_or("Expected '-' after number in game description")?;
        let b = point(rest)?;
        rest = skip_digits(rest);
        if !rest.is_empty() {
            rest = rest
                .strip_prefix(b",")
                .ok_or("Expected ',' after number in game description")?;
        }
        if a == b {
            return Err("Node linked to itself in game description");
        }
        edges.push(Edge::new(a, b));
    }
    Ok(edges)
}

/// Where the points are, and whether the game was won.
#[derive(Clone, Debug)]
pub struct State {
    /// The width and height of the board, in squares.
    width: i64,
    points: Vec<Point>,
    /// The lines, in order and each once.
    edges: Rc<Vec<Edge>>,
    /// For each line, whether it crosses another.
    #[doc(alias = "crosses")]
    is_crossed: Vec<bool>,
    /// No lines crossed at some time. This stays.
    completed: bool,
    /// The player used Solve. This stays too.
    cheated: bool,
    /// The last move was Solve's.
    just_solved: bool,
}

impl State {
    /// Finds the lines that cross, and whether the game is won.
    #[doc(alias = "mark_crossings")]
    fn find_crossings(&mut self) {
        self.is_crossed = vec![false; self.edges.len()];
        let mut is_solved = true;
        let line = |edge: Edge| (self.points[edge.a], self.points[edge.b]);
        for (i, &edge) in self.edges.iter().enumerate() {
            for (j, &other) in self.edges.iter().enumerate().skip(i + 1) {
                if !edge.has_end_of(other) && do_cross(line(other), line(edge)) {
                    is_solved = false;
                    self.is_crossed[i] = true;
                    self.is_crossed[j] = true;
                }
            }
        }
        self.completed |= is_solved;
    }

    #[doc(alias = "isedge")]
    fn is_joined(&self, a: usize, b: usize) -> bool {
        self.edges.binary_search(&Edge::new(a, b)).is_ok()
    }

    /// The point nearest to a pixel, if it is close enough.
    fn point_under_mouse(&self, ds: &DrawState, x: i32, y: i32) -> Option<usize> {
        let distance = |point: &Point| {
            let (px, py) = point.pixels(ds.tilesize.into());
            let dx = px.wrapping_sub(x.into());
            let dy = py.wrapping_sub(y.into());
            dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy))
        };
        let distances = self.points.iter().map(distance).enumerate();
        // The first of the nearest.
        let (point, distance) = distances.min_by_key(|&(_, distance)| distance)?;
        let most = i64::from(ds.drag_threshold());
        (distance <= most * most).then_some(point)
    }

    /// The nearest point in the direction of an arrow key.
    fn neighbour(&self, from: usize, key: CursorKey) -> Option<usize> {
        let mut best: Option<(usize, f32)> = None;
        for (i, &point) in self.points.iter().enumerate() {
            if i == from {
                continue;
            }
            let Some(((dx, dy), distance)) = self.points[from].direction(point) else {
                // The key could never leave a point in the same place.
                continue;
            };
            let minus_dx = dx.wrapping_neg();
            let is_that_way = match key {
                CursorKey::Up => dy <= minus_dx && dy <= dx,
                CursorKey::Down => dy >= minus_dx && dy >= dx,
                CursorKey::Left => dy >= dx && dy <= minus_dx,
                CursorKey::Right => dy <= dx && dy >= minus_dx,
                CursorKey::Select | CursorKey::Select2 => false,
            };
            if is_that_way && best.is_none_or(|(_, nearest)| distance < nearest) {
                best = Some((i, distance));
            }
        }
        best.map(|(i, _)| i)
    }

    /// The place on the board for a pixel.
    #[doc(alias = "place_dragged_point")]
    fn place_at(&self, ui: &Ui, ds: &DrawState, x: i32, y: i32) -> Point {
        let (x, y) = (i64::from(x), i64::from(y));
        let tilesize = i64::from(ds.tilesize);
        if ui.prefs.snaps_to_grid {
            // Every such graph can be drawn on a grid with this many points a side
            // (section 16.3 of David Eppstein's "Forbidden Configurations in
            // Discrete Geometry").
            let side = self.points.len() as i64 - 1;
            let snap = |v: i64| (side * v / (self.width * tilesize) * 2 + 1) * self.width;
            Point {
                x: snap(x),
                y: snap(y),
                denominator: side * 2,
            }
        } else {
            Point {
                x,
                y,
                denominator: tilesize,
            }
        }
    }

    /// The move that puts down a point, unless it is outside the board.
    fn drop_point(&self, ui: &mut Ui, point: usize, to: Point) -> MoveResult<Move> {
        let end = self.width.wrapping_mul(to.denominator);
        if !(0..end).contains(&to.x) || !(0..end).contains(&to.y) {
            return MoveResult::UiUpdate;
        }
        ui.just_dragged = true;
        let point = point as i32;
        MoveResult::Move(Move(vec![Step::Place { point, to }]))
    }
}

/// The point that the player selected.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Selected {
    None,
    /// With the keyboard.
    #[doc(alias = "cursorpoint")]
    Cursor(usize),
    /// Is being moved, by the mouse or the keyboard.
    #[doc(alias = "dragpoint")]
    Dragged {
        point: usize,
        /// Where it is now.
        #[doc(alias = "newpoint")]
        to: Point,
    },
}

impl Selected {
    /// The point that is being moved.
    const fn dragged(self) -> Option<usize> {
        match self {
            Self::Dragged { point, .. } => Some(point),
            Self::None | Self::Cursor(_) => None,
        }
    }

    const fn cursor(self) -> Option<usize> {
        match self {
            Self::Cursor(point) => Some(point),
            Self::None | Self::Dragged { .. } => None,
        }
    }
}

/// What the player prefers.
#[derive(Clone, Copy, Debug, Default)]
struct Prefs {
    snaps_to_grid: bool,
    shows_crossed_edges: bool,
    #[doc(alias = "vertex_numbers")]
    has_numbers: bool,
}

/// The selected point, and the preferences.
#[derive(Clone, Debug)]
pub struct Ui {
    selected: Selected,
    /// The next change of state is the end of a drag.
    just_dragged: bool,
    /// The last change of state was the end of a drag, so the point is already
    /// there.
    just_moved: bool,
    /// Of the current move, in seconds.
    anim_length: f32,
    prefs: Prefs,
}

/// One part of a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The move is Solve's.
    Solve,
    /// Puts a point somewhere.
    Place {
        /// Counted from 0.
        point: i32,
        /// Where it goes.
        to: Point,
    },
}

/// Some points that go somewhere at the same time.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move(pub Vec<Step>);

/// Reads `P0:1,2/3`, without the `P`. The denominator is above 0.
fn scan_place(text: &[u8]) -> Option<(Step, &[u8])> {
    let (point, rest) = scan_int(text)?;
    let (x, rest) = scan_long(rest.strip_prefix(b":")?)?;
    let (y, rest) = scan_long(rest.strip_prefix(b",")?)?;
    let (denominator, rest) = scan_long(rest.strip_prefix(b"/")?)?;
    let to = Point { x, y, denominator };
    (denominator > 0).then_some((Step::Place { point, to }, rest))
}

fn write_place(out: &mut String, point: impl std::fmt::Display, to: Point) {
    let Point { x, y, denominator } = to;
    let _ = write!(out, "P{point}:{x},{y}/{denominator}");
}

/// Reads the places of the points in the solution that the generator saved.
fn parse_solution(points: usize, aux: &str) -> Option<Vec<Point>> {
    let mut rest = aux.as_bytes().get(1..)?;
    let mut places = Vec::new();
    for i in 0..points {
        let (point, after) = scan_int(rest.strip_prefix(b";P")?)?;
        let (x, after) = scan_long(after.strip_prefix(b":")?)?;
        let (y, after) = scan_long(after.strip_prefix(b",")?)?;
        let (denominator, after) = scan_long(after.strip_prefix(b"/")?)?;
        if usize::try_from(point) != Ok(i) {
            return None;
        }
        places.push(Point { x, y, denominator });
        rest = after;
    }
    Some(places)
}

/// The size of a tile, and what was drawn last.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    /// `None` before the first frame.
    drawn: Option<Frame>,
}

/// What a frame shows, but for the lines, which don't change.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Frame {
    background: Col,
    dragged: Option<usize>,
    cursor: Option<usize>,
    /// The points, in pixels.
    points: Vec<(i64, i64)>,
}

impl DrawState {
    /// A length in pixels at the preferred size, which grows with larger tiles.
    fn scaled(&self, length: i32) -> i32 {
        length.saturating_mul(self.tilesize.max(PREFERRED_TILE_SIZE)) / PREFERRED_TILE_SIZE
    }

    /// The radius of a point in pixels.
    #[doc(alias = "CIRCLE_RADIUS")]
    fn radius(&self) -> i32 {
        self.scaled(6)
    }

    /// How far from a point a click still finds it, in pixels.
    #[doc(alias = "DRAG_THRESHOLD")]
    fn drag_threshold(&self) -> i32 {
        self.radius() * 2
    }

    /// The width of lines and outlines: one pixel as in C, but wider above 64 pixels
    /// a tile.
    const fn line_width(&self) -> i32 {
        if self.tilesize <= PREFERRED_TILE_SIZE {
            1
        } else {
            (self.tilesize + 24) / 48
        }
    }
}

/// How a point looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Look {
    Plain,
    Neighbour,
    Cursor,
    Dragged,
}

impl Look {
    /// The last are on top.
    #[doc(alias = "draw_order")]
    const ALL: [Self; 4] = [Self::Plain, Self::Neighbour, Self::Cursor, Self::Dragged];

    fn new(state: &State, selected: Selected, point: usize) -> Self {
        let is_neighbour = |dragged| state.is_joined(dragged, point);
        if selected.dragged() == Some(point) {
            Self::Dragged
        } else if selected.cursor() == Some(point) {
            Self::Cursor
        } else if selected.dragged().is_some_and(is_neighbour) {
            Self::Neighbour
        } else {
            Self::Plain
        }
    }

    const fn point_colour(self) -> Col {
        match self {
            Self::Plain => Col::Point,
            Self::Neighbour => Col::NeighbourPoint,
            Self::Cursor => Col::CursorPoint,
            Self::Dragged => Col::DraggedPoint,
        }
    }

    const fn number_colour(self) -> Col {
        match self {
            Self::Plain => Col::Number,
            Self::Neighbour => Col::NeighbourNumber,
            Self::Cursor => Col::CursorNumber,
            Self::Dragged => Col::DraggedNumber,
        }
    }
}

fn draw_edge(dr: &mut Drawing<'_>, ds: &DrawState, from: (i32, i32), to: (i32, i32), colour: Col) {
    let width = ds.line_width();
    if width == 1 {
        dr.line(from.0, from.1, to.0, to.1, colour);
    } else {
        // Through the middle of the pixels.
        let [x1, y1, x2, y2] = [from.0, from.1, to.0, to.1].map(|v| v as f32 + 0.5);
        dr.thick_line(width as f32, x1, y1, x2, y2, colour);
    }
}

fn draw_point(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32), colour: Col) {
    let (radius, width) = (ds.radius(), ds.line_width());
    if width == 1 {
        dr.circle(x, y, radius, Some(colour), Col::Outline);
    } else {
        dr.circle(x, y, radius, Some(Col::Outline), Col::Outline);
        dr.circle(x, y, radius - width, Some(colour), colour);
    }
}

/// See the [module docs](self).
#[derive(Debug)]
pub struct Untangle;

impl Game for Untangle {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Untangle";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::SOLVE_ANIMATES;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;

    fn default_params() -> Params {
        Params { points: 10 }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for points in [6, 10, 15, 20, 25] {
            menu.add_preset(format!("{points} points"), Params { points });
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        params.points = atoi(s.as_bytes());
    }

    fn encode_params(params: &Params, _full: bool) -> String {
        params.points.to_string()
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        let points = params.points.to_string();
        Some(vec![ConfigItem::string("Number of points", points)])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [points] = config
            && let Some(points) = points.as_str()
        {
            let points = atoi(points.as_bytes());
            Ok(Params { points })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        Err(GameError::new(if params.points < 4 {
            "Number of points must be at least four"
        } else if params.points > i32::MAX / 3 {
            "Number of points must not be unreasonably large"
        } else {
            return Ok(());
        }))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let solved = generator::generate(params.points as usize, rng);
        let mut desc = String::new();
        for (i, edge) in solved.edges.iter().enumerate() {
            let comma = if i > 0 { "," } else { "" };
            let _ = write!(desc, "{comma}{}-{}", edge.a, edge.b);
        }
        let mut aux = String::from("S");
        for (i, &point) in solved.points.iter().enumerate() {
            aux.push(';');
            write_place(&mut aux, i, point);
        }
        NewDesc {
            desc,
            aux: Some(aux),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        parse_edges(*params, desc).map(drop).map_err(GameError::new)
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let width = width(params.points);
        let mut edges = parse_edges(*params, desc).unwrap_or_default();
        edges.sort_unstable();
        edges.dedup();
        let mut state = State {
            width,
            points: circle(params.points as usize, width),
            edges: Rc::new(edges),
            is_crossed: Vec::new(),
            completed: false,
            cheated: false,
            just_solved: false,
        };
        state.find_crossings();
        state
    }

    fn solve(original: &State, current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        let aux = aux.ok_or_else(|| GameError::new("Solution not known for this puzzle"))?;
        let points = parse_solution(original.points.len(), aux)
            .ok_or_else(|| GameError::new("Internal error: aux_info badly formatted"))?;
        let centre = current.width as f32 / 2.0;
        let coords = |p: &Point| {
            let denominator = p.denominator as f32;
            (p.x as f32 / denominator, p.y as f32 / denominator)
        };
        // Turned or mirrored in one of eight ways.
        let turned = |way: u8, p: &Point| {
            let (x, y) = coords(p);
            let (x, y) = (x - centre, y - centre);
            let sign = |bit: u8| if way & bit != 0 { 1.0 } else { -1.0 };
            let (a, b) = (sign(2), sign(4));
            let (x, y) = if way & 1 == 0 {
                (a * x, b * y)
            } else {
                (a * y, b * x)
            };
            (x + centre, y + centre)
        };

        // The way that is nearest to where the points are now.
        let mut best = (0, f32::INFINITY);
        for way in 0..8 {
            let mut distance = 0.0;
            for (to, from) in points.iter().zip(&current.points) {
                let ((x, y), (from_x, from_y)) = (turned(way, to), coords(from));
                let (dx, dy) = (x - from_x, y - from_y);
                distance += dx * dx + dy * dy;
            }
            if way == 0 || best.1 > distance {
                best = (way, distance);
            }
        }

        let places = points.iter().zip(0..).map(|(p, point)| {
            let (x, y) = turned(best.0, p);
            // They are in the middle of squares.
            let to = Point {
                x: (x * 2.0 + 0.5) as i64,
                y: (y * 2.0 + 0.5) as i64,
                denominator: 2,
            };
            Step::Place { point, to }
        });
        Ok(Move([Step::Solve].into_iter().chain(places).collect()))
    }

    fn status(state: &State) -> GameStatus {
        if state.completed {
            GameStatus::Won
        } else {
            GameStatus::Ongoing
        }
    }

    fn new_ui(_state: Option<&State>) -> Ui {
        Ui {
            selected: Selected::None,
            just_dragged: false,
            just_moved: false,
            anim_length: ANIM_TIME,
            prefs: Prefs::default(),
        }
    }

    fn prefs(ui: &Ui) -> Vec<ConfigItem> {
        vec![
            ConfigItem {
                name: "Snap points to a grid",
                keyword: Some("snap-to-grid"),
                value: ConfigValue::Bool(ui.prefs.snaps_to_grid),
            },
            ConfigItem {
                name: "Show edges that cross another edge",
                keyword: Some("show-crossed-edges"),
                value: ConfigValue::Bool(ui.prefs.shows_crossed_edges),
            },
            ConfigItem {
                name: "Display style for vertices",
                keyword: Some("vertex-style"),
                value: ConfigValue::Choices {
                    names: &["Circles", "Numbers"],
                    keywords: Some(&["circle", "number"]),
                    selected: usize::from(ui.prefs.has_numbers),
                },
            },
        ]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        if let [snaps, crossed, style] = config {
            if let Some(snaps) = snaps.as_bool() {
                ui.prefs.snaps_to_grid = snaps;
            }
            if let Some(crossed) = crossed.as_bool() {
                ui.prefs.shows_crossed_edges = crossed;
            }
            if let Some(style) = style.selected() {
                ui.prefs.has_numbers = style == 1;
            }
        }
    }

    fn changed_state(ui: &mut Ui, _old: &State, _new: &State) {
        if ui.selected.dragged().is_some() {
            ui.selected = Selected::None;
        }
        ui.just_moved = ui.just_dragged;
        ui.just_dragged = false;
    }

    fn interpret_move(
        state: &State,
        ui: &mut Ui,
        ds: &DrawState,
        x: i32,
        y: i32,
        button: Button,
    ) -> MoveResult<Move> {
        // Space and Tab go to the next point, or with Shift to the previous one.
        if matches!(
            button.kind,
            ButtonKind::Cursor(CursorKey::Select2) | ButtonKind::Key('\t')
        ) {
            let count = state.points.len();
            ui.selected = Selected::Cursor(match ui.selected {
                Selected::Dragged { .. } => return MoveResult::NoEffect,
                Selected::None => 0,
                Selected::Cursor(point) if button.mods.contains(Modifiers::SHIFT) => {
                    (point + count - 1) % count
                }
                Selected::Cursor(point) => (point + 1) % count,
            });
            return MoveResult::UiUpdate;
        }
        if !button.mods.is_empty() {
            return MoveResult::Unused;
        }
        match (button.kind, ui.selected) {
            (ButtonKind::Mouse(_, MouseAction::Press), _) => {
                let Some(point) = state.point_under_mouse(ds, x, y) else {
                    return MoveResult::NoEffect;
                };
                let to = state.place_at(ui, ds, x, y);
                ui.selected = Selected::Dragged { point, to };
                MoveResult::UiUpdate
            }
            (ButtonKind::Mouse(_, MouseAction::Drag), Selected::Dragged { point, .. }) => {
                let to = state.place_at(ui, ds, x, y);
                ui.selected = Selected::Dragged { point, to };
                MoveResult::UiUpdate
            }
            (ButtonKind::Mouse(_, MouseAction::Release), Selected::Dragged { point, to }) => {
                ui.selected = Selected::None;
                state.drop_point(ui, point, to)
            }
            (ButtonKind::Mouse(..), _) => MoveResult::NoEffect,

            (ButtonKind::Cursor(CursorKey::Select), selected) => {
                ui.selected = match selected {
                    Selected::None => Selected::Cursor(0),
                    Selected::Cursor(point) => {
                        let denominator = i64::from(ds.tilesize);
                        let (x, y) = state.points[point].pixels(denominator);
                        let to = Point { x, y, denominator };
                        Selected::Dragged { point, to }
                    }
                    Selected::Dragged { point, to } => {
                        ui.selected = Selected::Cursor(point);
                        return state.drop_point(ui, point, to);
                    }
                };
                MoveResult::UiUpdate
            }
            (ButtonKind::Cursor(key), Selected::Dragged { point, to }) => {
                let step = ds.tilesize / 2;
                let (dx, dy) = match key {
                    CursorKey::Up => (0, -step),
                    CursorKey::Down => (0, step),
                    CursorKey::Left => (-step, 0),
                    CursorKey::Right => (step, 0),
                    CursorKey::Select | CursorKey::Select2 => (0, 0),
                };
                let (x, y) = to.pixels(ds.tilesize.into());
                let (x, y) = ((x as i32).wrapping_add(dx), (y as i32).wrapping_add(dy));
                let to = state.place_at(ui, ds, x, y);
                ui.selected = Selected::Dragged { point, to };
                MoveResult::UiUpdate
            }
            (ButtonKind::Cursor(key), selected) => {
                let from = selected.cursor().unwrap_or(0);
                let next = state.neighbour(from, key);
                ui.selected = Selected::Cursor(next.unwrap_or(from));
                if next.is_some() {
                    MoveResult::UiUpdate
                } else {
                    MoveResult::Unused
                }
            }
            _ => MoveResult::Unused,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        state.just_solved = false;
        for step in &mv.0 {
            match *step {
                Step::Solve => {
                    state.cheated = true;
                    state.just_solved = true;
                }
                Step::Place { point, to } => {
                    let point = usize::try_from(point).ok()?;
                    *state.points.get_mut(point)? = to;
                }
            }
        }
        state.find_crossings();
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        for (i, step) in mv.0.iter().enumerate() {
            if i > 0 {
                out.push(';');
            }
            match *step {
                Step::Solve => out.push('S'),
                Step::Place { point, to } => write_place(out, point, to),
            }
        }
    }

    fn decode_move(_state: &State, text: &str) -> Result<Move, MoveParseError> {
        let mut steps = Vec::new();
        let mut rest = text.as_bytes();
        while !rest.is_empty() {
            // A place has to follow.
            if let Some(after) = rest.strip_prefix(b"S") {
                steps.push(Step::Solve);
                rest = after.strip_prefix(b";").unwrap_or(after);
            }
            let step;
            (step, rest) = rest
                .strip_prefix(b"P")
                .and_then(scan_place)
                .ok_or(MoveParseError)?;
            steps.push(step);
            rest = rest.strip_prefix(b";").unwrap_or(rest);
        }
        Ok(Move(steps))
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let size = (width(params.points) as i32).saturating_mul(tilesize);
        (size, size)
    }

    fn new_drawstate(_state: &State) -> DrawState {
        DrawState {
            tilesize: 0,
            drawn: None,
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
    }

    fn redraw(
        dr: &mut Drawing<'_>,
        ds: &mut DrawState,
        old: Option<&State>,
        state: &State,
        _dir: i32,
        ui: &Ui,
        anim_time: f32,
        flash_time: f32,
    ) {
        let background = if flash_time == 0.0 {
            Col::Background
        } else if (flash_time * 4.0 / FLASH_TIME) as i32 % 2 == 0 {
            Col::Flash1
        } else {
            Col::Flash2
        };
        let place = |(i, &place): (usize, &Point)| {
            let place = match ui.selected {
                Selected::Dragged { point, to } if point == i => to,
                _ => place,
            };
            let place = old.map_or(place, |old| {
                old.points[i].towards(place, anim_time / ui.anim_length)
            });
            place.pixels(ds.tilesize.into())
        };
        let frame = Frame {
            background,
            dragged: ui.selected.dragged(),
            cursor: ui.selected.cursor(),
            points: state.points.iter().enumerate().map(place).collect(),
        };
        if ds.drawn.as_ref() == Some(&frame) {
            return;
        }
        let frame = ds.drawn.insert(frame).clone();
        let centre = |point: usize| {
            let (x, y) = frame.points[point];
            (x as i32, y as i32)
        };

        let size = (state.width as i32).saturating_mul(ds.tilesize);
        dr.rect(0, 0, size, size, background);
        let is_crossed = &old.unwrap_or(state).is_crossed;
        for (edge, &is_crossed) in state.edges.iter().zip(is_crossed) {
            let colour = if ui.prefs.shows_crossed_edges && is_crossed {
                Col::CrossedEdge
            } else {
                Col::Edge
            };
            draw_edge(dr, ds, centre(edge.a), centre(edge.b), colour);
        }
        for look in Look::ALL {
            for point in 0..state.points.len() {
                if Look::new(state, ui.selected, point) != look {
                    continue;
                }
                let (x, y) = centre(point);
                if ui.prefs.has_numbers {
                    let radius = ds.drag_threshold();
                    dr.circle(x, y, radius, Some(background), background);
                    dr.text(
                        x,
                        y,
                        FontType::Variable,
                        radius * 3 / 2,
                        Align::CENTRE,
                        look.number_colour(),
                        &point.to_string(),
                    );
                } else {
                    draw_point(dr, ds, (x, y), look.point_colour());
                }
            }
        }
        dr.update(0, 0, size, size);
    }

    fn anim_length(old: &State, new: &State, dir: i32, ui: &mut Ui) -> f32 {
        if ui.just_moved {
            return 0.0;
        }
        let state = if dir < 0 { old } else { new };
        ui.anim_length = if state.just_solved {
            SOLVE_ANIM_TIME
        } else {
            ANIM_TIME
        };
        ui.anim_length
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if !old.completed && new.completed && !old.cheated && !new.cheated {
            FLASH_TIME
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, state: &State, _params: &Params) -> Option<Rect> {
        let point = match ui.selected {
            Selected::None => return None,
            Selected::Cursor(point) => state.points[point],
            Selected::Dragged { to, .. } => to,
        };
        let (x, y) = point.pixels(ds.tilesize.into());
        let radius = ds.radius();
        Some(Rect {
            x: x as i32 - radius,
            y: y as i32 - radius,
            w: 2 * radius + 1,
            h: 2 * radius + 1,
        })
    }
}
