//! Port of third_party/puzzles-c/net.c (upstream 616da16).
//!
//! Rotate the tiles of a grid until their wires form one network without
//! loops that reaches every tile. Wires connected to the source, in the
//! middle at first, are powered. A click turns a tile, and the middle button
//! locks it. With the keyboard, a cursor turns tiles with A, S, D and F; the
//! arrow keys with Shift scroll a grid that wraps round, and with Ctrl move
//! the source. J jumbles every tile that isn't locked.
//!
//! Above 48 pixels a tile, wires and the outlines of boxes are wider than
//! C's, which look thin next to large tiles. Everything else about the drawing is C's at every size.
//!
//! C's other interface, which turns tiles by dragging (`USE_DRAGGING`, for
//! stylus-based builds), isn't ported.

mod generator;
mod solver;

use std::fmt::Write as _;
use std::rc::Rc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, Modifiers, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::Drawing;
use puzzles_core::findloop::LoopFinder;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameFlags, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::env_bool;
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atof, atoi, format_g, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

use crate::network::{
    self, Dir, Dirs, Size, Square, barrier_places, encode_desc, parse_desc, random_barriers,
};
use solver::Outcome;

const PREFERRED_TILE_SIZE: i32 = 32;
/// The width of the border around the grid, at every tile size.
const WINDOW_OFFSET: i32 = 16;
/// Seconds a turn takes.
const ROTATE_TIME: f32 = 0.13;
/// Seconds per frame of the completion flash.
const FLASH_FRAME: f32 = 0.07;

puzzles_core::palette! {
    /// Net's colours.
    ///
    /// C has only the first eight. It draws every outline and the source in
    /// the colour of unpowered wires, and the cursor in that of the tiles
    /// that aren't under it.
    pub enum Col {
        Background => Role(Background),
        /// The background of a locked tile, and of others in some frames of
        /// the flash.
        Locked => Derived(Background, Shade(0.75)),
        /// The lines between tiles.
        Border => Derived(Background, Shade(0.5)),
        /// A wire that isn't connected to the source.
        Wire => Role(Ink),
        /// The box on an endpoint that isn't connected to the source.
        Endpoint => Specific("endpoint"),
        /// A wire or an endpoint that is connected to the source.
        Powered => Specific("powered"),
        /// A barrier between two tiles.
        Barrier => Specific("barrier"),
        /// A wire in a loop, or one that ends at a locked tile or a barrier
        /// (C's `COL_ERR`).
        Error => Role(Error),
        /// The outline of a powered wire (C's `COL_WIRE`).
        PoweredOutline => Specific("powered_outline"),
        /// The outline of a wire with an error (C's `COL_WIRE`).
        ErrorOutline => Specific("error_outline"),
        /// The outline of a barrier (C's `COL_WIRE`).
        BarrierOutline => Specific("barrier_outline"),
        /// The outline of the boxes on endpoints and on the source (C's
        /// `COL_WIRE`).
        BoxOutline => Specific("box_outline"),
        /// The box on the source, where the power comes from (C's
        /// `COL_WIRE`).
        Source => Role(Ink),
        /// The cursor on a tile that isn't locked (C's `COL_LOCKED`).
        Cursor => Role(Cursor),
        /// The cursor on a locked tile (C's `COL_BACKGROUND`).
        CursorLocked => Specific("cursor_locked"),
    }
}

/// A turn of a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Turn {
    /// A quarter turn to the left.
    Anticlockwise,
    /// A quarter turn to the right.
    Clockwise,
    /// A half turn.
    Half,
}

impl Turn {
    /// Quarter turns anticlockwise, as C counts them for the animation.
    const fn quarters(self) -> i32 {
        match self {
            Self::Anticlockwise => 1,
            Self::Clockwise => -1,
            Self::Half => 2,
        }
    }
}

impl Dirs {
    #[doc(alias = "ROT")]
    fn turned(self, turn: Turn) -> Self {
        let mut turned = Self::default();
        for dir in Dir::ALL.into_iter().filter(|&dir| self.has(dir)) {
            turned.add(match turn {
                Turn::Anticlockwise => dir.anticlockwise(),
                Turn::Clockwise => dir.clockwise(),
                Turn::Half => dir.opposite(),
            });
        }
        turned
    }

    const fn remove(&mut self, dir: Dir) {
        self.0 &= !dir.bit();
    }
}

/// A tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Tile {
    wires: Dirs,
    /// The player, or the solver, is sure of it.
    locked: bool,
}

impl Tile {
    const fn unlocked(wires: Dirs) -> Self {
        Self {
            wires,
            locked: false,
        }
    }
}

/// Net's parameters.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Width in tiles.
    pub w: i32,
    /// Height in tiles. The grid has at least two tiles.
    pub h: i32,
    /// Whether wires may connect round the edges.
    pub wrapping: bool,
    /// Whether the generator makes sure that there is only one solution.
    pub unique: bool,
    /// The share of the places between unconnected tiles that get a
    /// barrier, from 0 to 1.
    pub barrier_probability: f32,
}

impl Params {
    const fn size(&self) -> Size {
        Size {
            w: self.w,
            h: self.h,
        }
    }
}

/// What a move does to one tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Action {
    /// Turn it: `A`, `C` or `F`. This also unlocks it.
    Turn(Turn),
    /// Lock it, or unlock it if it is locked: `L`.
    ToggleLock,
}

/// One step of a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Op {
    /// What to do.
    pub action: Action,
    /// The tile's column and row.
    pub square: (i32, i32),
}

impl Op {
    const fn new(action: Action, square: Square) -> Self {
        Self { action, square }
    }
}

/// Where a move comes from.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MoveKind {
    /// The player changed a tile. Such a move has at least one step.
    Play,
    /// The player jumbled the tiles: `J` before the steps. Not animated.
    Jumble,
    /// The solver's move: `S` before the steps. Not animated.
    Solve,
}

/// A move: steps such as `A3,4`, separated by semicolons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    /// Where it comes from.
    pub kind: MoveKind,
    /// The steps, in order.
    pub ops: Vec<Op>,
}

impl Move {
    fn play(action: Action, square: Square) -> Self {
        Self {
            kind: MoveKind::Play,
            ops: vec![Op::new(action, square)],
        }
    }
}

/// A position.
#[derive(Clone, Debug)]
pub struct State {
    size: Size,
    /// Whether any wire can go round the edge: `false` if there are barriers
    /// all round the grid, whatever the parameters say.
    wrapping: bool,
    /// Per square.
    tiles: Vec<Tile>,
    /// Per square, its sides with a barrier. Both squares beside a barrier
    /// have it.
    barriers: Rc<[Dirs]>,
    completed: bool,
    /// Solve was used (no completion flash).
    used_solve: bool,
    /// The tile that the last move turned and how, for the animation.
    last_turn: Option<(Square, Turn)>,
}

impl State {
    fn tile(&self, square: Square) -> Tile {
        self.tiles[self.size.index(square)]
    }

    /// Per square, whether it is connected to `source`.
    #[doc(alias = "compute_active")]
    fn powered(&self, source: Square) -> Vec<bool> {
        let mut powered = vec![false; self.size.area()];
        powered[self.size.index(source)] = true;
        let mut todo = vec![source];
        while let Some(square) = todo.pop() {
            let i = self.size.index(square);
            for dir in Dir::ALL {
                let next = self.size.neighbour(square, dir);
                let n = self.size.index(next);
                if self.tiles[i].wires.has(dir)
                    && self.tiles[n].wires.has(dir.opposite())
                    && !self.barriers[i].has(dir)
                    && !powered[n]
                {
                    powered[n] = true;
                    todo.push(next);
                }
            }
        }
        powered
    }

    /// Whether every tile with wires is connected to every other.
    fn is_complete(&self) -> bool {
        let has_wires = |square: &Square| self.tile(*square).wires != Dirs::default();
        self.size.rows().find(has_wires).is_none_or(|first| {
            let powered = self.powered(first);
            self.size
                .rows()
                .filter(has_wires)
                .all(|square| powered[self.size.index(square)])
        })
    }

    fn status_text(&self, source: Square, powered: &[bool]) -> String {
        let mut text = String::new();
        if self.used_solve {
            text += "Auto-solved. ";
        } else if self.completed {
            text += "COMPLETED! ";
        }
        // Nothing connects to a source without wires.
        if self.tile(source).wires != Dirs::default() {
            let active = powered.iter().filter(|&&p| p).count();
            let all = self.tiles.iter().filter(|t| t.wires != Dirs::default());
            let all = all.count();
            if text.is_empty() || active < all {
                let _ = write!(text, "Active: {active}/{all}");
            }
        }
        text
    }
}

/// Per square, its wires that are part of a loop.
///
/// Loops with a tile that isn't locked count only if `include_unlocked`.
#[doc(alias("compute_loops", "compute_loops_inner"))]
fn find_loops(
    size: Size,
    tiles: &[Tile],
    barriers: Option<&[Dirs]>,
    include_unlocked: bool,
) -> Vec<Dirs> {
    let squares: Vec<_> = size.rows().collect();
    // The connections of a tile, by their direction and the other tile.
    let links = |i: usize| {
        let square = squares[i];
        Dir::ALL.into_iter().filter_map(move |dir| {
            let next = size.index(size.neighbour(square, dir));
            (tiles[i].wires.has(dir)
                && !barriers.is_some_and(|b| b[i].has(dir))
                && (include_unlocked || (tiles[i].locked && tiles[next].locked))
                && tiles[next].wires.has(dir.opposite()))
            .then_some((dir, next))
        })
    };
    let mut finder = LoopFinder::new();
    finder.run(tiles.len(), |i| links(i).map(|(_, next)| next));
    (0..tiles.len())
        .map(|i| {
            let mut loops = Dirs::default();
            for (dir, next) in links(i) {
                if finder.is_loop_edge(i, next) {
                    loops.add(dir);
                }
            }
            loops
        })
        .collect()
}

/// The view of the grid, the cursor and a preference.
#[derive(Clone, Debug)]
pub struct Ui {
    /// The square shown at the top left, which moves if the grid wraps round.
    origin: Square,
    /// The square the power comes from.
    source: Square,
    cursor: Square,
    cursor_visible: bool,
    /// Jumbles the tiles.
    rng: RandomState,
    /// Whether loops are marked even if some of their tiles aren't locked.
    unlocked_loops: bool,
}

/// What a wire looks like.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Wire {
    Unpowered,
    Powered,
    Error,
}

/// The box in the middle of a tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum BoxKind {
    Unpowered,
    Powered,
    Source,
}

/// How a square looks. There is also one for each square around the grid,
/// which has the outer half of the barriers there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Look {
    barriers: Dirs,
    /// Corners that barriers of other squares end in. A direction stands for
    /// the corner between it and the next one anticlockwise.
    barrier_corners: Dirs,
    cursor: bool,
    /// Per direction.
    wires: [Option<Wire>; 4],
    /// Per direction, the wire of the next square that ends at this one.
    next_wires: [Option<Wire>; 4],
    centre: Option<BoxKind>,
    turning: bool,
    locked: bool,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    size: Size,
    tilesize: i32,
    /// Per square, including those around the grid, what was last drawn
    /// there, or `None` if nothing was.
    looks: Vec<Option<Look>>,
}

impl DrawState {
    /// The index in [`looks`](Self::looks) of a square of the grid or around
    /// it.
    fn index(size: Size, (x, y): Square) -> usize {
        (y + 1) as usize * (size.w as usize + 2) + (x + 1) as usize
    }

    /// The width in pixels of the lines between tiles, and the unit for
    /// barriers.
    #[doc(alias = "LINE_THICK")]
    const fn line(&self) -> i32 {
        line_width(self.tilesize)
    }

    /// The unit for the widths of wires and of the outlines of boxes: a wire
    /// with its outline is one pixel less than four of these.
    ///
    /// As [`line`](Self::line) up to 48 pixels a tile, as in C, and about a
    /// 32nd of the tile above, where C goes on with `line`.
    const fn wire(&self) -> i32 {
        if self.tilesize <= 48 {
            self.line()
        } else {
            (self.tilesize + 16) / 32
        }
    }
}

const fn line_width(tilesize: i32) -> i32 {
    (tilesize + 47) / 48
}

/// The Net puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Net;

/// The steps from one position of a tile to another: unlock it if it is
/// locked, turn it, lock it.
fn solving_ops(square: Square, from: Tile, to: Tile, ops: &mut Vec<Op>) {
    if from == to {
        return;
    }
    if from.locked {
        ops.push(Op::new(Action::ToggleLock, square));
    }
    // A tile that looks the same after a turn is turned, too, as in C.
    let turn = [Turn::Anticlockwise, Turn::Clockwise, Turn::Half]
        .into_iter()
        .find(|&turn| from.wires.turned(turn) == to.wires);
    if let Some(turn) = turn {
        ops.push(Op::new(Action::Turn(turn), square));
    }
    if to.locked {
        ops.push(Op::new(Action::ToggleLock, square));
    }
}

/// Reads the solution the generator left: a hex digit per tile. `None` if it
/// can't be one of these tiles.
fn parse_solution(tiles: &[Tile], aux: &str) -> Option<Vec<Tile>> {
    let digits = aux.as_bytes().get(..tiles.len())?;
    tiles
        .iter()
        .zip(digits)
        .map(|(tile, &digit)| {
            let wires = Dirs::from_hex(digit)?;
            let turns = [Turn::Anticlockwise, Turn::Clockwise, Turn::Half];
            let fits =
                wires == tile.wires || turns.iter().any(|&turn| tile.wires.turned(turn) == wires);
            fits.then_some(Tile {
                wires,
                locked: true,
            })
        })
        .collect()
}

/// Reads the column and row of a square as C's `sscanf("%d,%d")`. Returns
/// them and the rest of the text.
fn scan_square(s: &[u8]) -> Option<(Square, &[u8])> {
    let (x, rest) = scan_int(s)?;
    let (y, rest) = scan_int(rest.strip_prefix(b",")?)?;
    Some(((x, y), rest))
}

fn skip_semicolon(s: &[u8]) -> &[u8] {
    s.strip_prefix(b";").unwrap_or(s)
}

impl Game for Net {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Net";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::STYLUS_SUPPORT;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const WANTS_STATUSBAR: bool = true;

    fn default_params() -> Params {
        Params {
            w: 5,
            h: 5,
            wrapping: false,
            unique: true,
            barrier_probability: 0.0,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for wrapping in [false, true] {
            for (w, h) in [(5, 5), (7, 7), (9, 9), (11, 11), (13, 11)] {
                menu.add_preset(
                    format!("{w}x{h}{}", if wrapping { " wrapping" } else { "" }),
                    Params {
                        w,
                        h,
                        wrapping,
                        ..Self::default_params()
                    },
                );
            }
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let mut s = s.as_bytes();
        params.w = atoi(s);
        params.h = params.w;
        s = skip_digits(s);
        if let Some(rest) = s.strip_prefix(b"x") {
            params.h = atoi(rest);
            s = skip_digits(rest);
        }
        while let Some((letter, rest)) = s.split_first() {
            s = rest;
            match letter {
                b'w' => params.wrapping = true,
                b'b' => {
                    params.barrier_probability = atof(rest) as f32;
                    let digits = rest
                        .iter()
                        .take_while(|b| b.is_ascii_digit() || **b == b'.');
                    s = &rest[digits.count()..];
                }
                b'a' => params.unique = false,
                _ => {}
            }
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut out = format!("{}x{}", params.w, params.h);
        if params.wrapping {
            out.push('w');
        }
        if full && params.barrier_probability != 0.0 {
            out.push('b');
            out += &format_g(params.barrier_probability.into());
        }
        if full && !params.unique {
            out.push('a');
        }
        out
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::boolean("Walls wrap around", params.wrapping),
            ConfigItem::string(
                "Barrier probability",
                format_g(params.barrier_probability.into()),
            ),
            ConfigItem::boolean("Ensure unique solution", params.unique),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        use ConfigValue::{Bool, String};
        let values: Vec<_> = config.iter().map(|item| &item.value).collect();
        let [
            String(w),
            String(h),
            Bool(wrapping),
            String(barrier_probability),
            Bool(unique),
        ] = values[..]
        else {
            return Err(GameError::new("Unexpected configuration fields"));
        };
        Ok(Params {
            w: atoi(w.as_bytes()),
            h: atoi(h.as_bytes()),
            wrapping: *wrapping,
            unique: *unique,
            barrier_probability: atof(barrier_probability.as_bytes()) as f32,
        })
    }

    fn validate_params(params: &Params, full: bool) -> Result<(), GameError> {
        let error = if params.w <= 0 || params.h <= 0 {
            "Width and height must both be greater than zero"
        } else if params.w <= 1 && params.h <= 1 {
            "At least one of width and height must be greater than one"
        } else if params.w > i32::MAX / params.h {
            "Width times height must not be unreasonably large"
        } else if params.barrier_probability < 0.0 {
            "Barrier probability may not be negative"
        } else if params.barrier_probability > 1.0 {
            "Barrier probability may not be greater than 1"
        } else if full && params.unique && params.wrapping && (params.w == 2 || params.h == 2) {
            // Some row of a grid two tiles wide is connected either across
            // the middle or round the edge, never both or neither for every
            // row. Swapping the two gives another solution.
            "No wrapping puzzle with a width or height of 2 can have a unique solution"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    // C: net.c, new_game_desc()
    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let (size, wrapping) = (params.size(), params.wrapping);
        let network = generator::solution(size, wrapping, params.unique, rng);
        let places = barrier_places(size, wrapping, &network);
        let tiles = generator::shuffle(size, &network, rng);
        // The barriers come last, so that the same seed with another barrier
        // probability gives the same tiles, and a higher one more barriers in
        // addition to those of a lower one.
        let barriers = random_barriers(size, params.barrier_probability, places, rng);
        NewDesc {
            aux: Some(network.iter().map(|wires| wires.to_hex()).collect()),
            ..NewDesc::new(encode_desc(size, wrapping, &tiles, &barriers))
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        network::validate_desc(params.size(), desc)
    }

    // C: net.c, new_game()
    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let size = params.size();
        let (tiles, barriers) = parse_desc(size, params.wrapping, desc);
        let wrapping = size.rows().any(|(x, y)| {
            Dir::ALL.into_iter().any(|dir| {
                !size.contains(network::beside((x, y), dir))
                    && !barriers[size.index((x, y))].has(dir)
            })
        });
        State {
            size,
            wrapping,
            tiles: tiles.into_iter().map(Tile::unlocked).collect(),
            barriers: barriers.into(),
            completed: false,
            used_solve: false,
            last_turn: None,
        }
    }

    // C: net.c, solve_game()
    fn solve(original: &State, current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        // A damaged save file can hold any aux data; the solver does without.
        let solution = aux.and_then(|aux| parse_solution(&original.tiles, aux));
        let solution = if let Some(solution) = solution {
            solution
        } else {
            let mut tiles = original.tiles.clone();
            let barriers = Some(&original.barriers[..]);
            let outcome = solver::solve(original.size, original.wrapping, &mut tiles, barriers);
            if outcome == Outcome::Impossible {
                return Err(GameError::new("No solution exists for this puzzle"));
            }
            tiles
        };
        let mut ops = Vec::new();
        for ((square, &from), &to) in original.size.rows().zip(&current.tiles).zip(&solution) {
            solving_ops(square, from, to, &mut ops);
        }
        Ok(Move {
            kind: MoveKind::Solve,
            ops,
        })
    }

    fn status(state: &State) -> GameStatus {
        if state.completed {
            GameStatus::Won
        } else {
            GameStatus::Ongoing
        }
    }

    fn new_ui(state: Option<&State>) -> Ui {
        let centre = state.map_or((0, 0), |state| state.size.centre());
        Ui {
            origin: (0, 0),
            source: centre,
            cursor: centre,
            cursor_visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
            rng: RandomState::new(b""),
            unlocked_loops: true,
        }
    }

    fn seed_ui(ui: &mut Ui, seed: &[u8]) {
        ui.rng = RandomState::new(seed);
    }

    fn prefs(ui: &Ui) -> Vec<ConfigItem> {
        vec![ConfigItem {
            name: "Highlight loops involving unlocked squares",
            keyword: Some("unlocked-loops"),
            value: ConfigValue::Bool(ui.unlocked_loops),
        }]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        if let Some(unlocked_loops) = config.first().and_then(ConfigItem::as_bool) {
            ui.unlocked_loops = unlocked_loops;
        }
    }

    fn encode_ui(ui: &Ui) -> Option<String> {
        let ((ox, oy), (cx, cy)) = (ui.origin, ui.source);
        Some(format!("O{ox},{oy};C{cx},{cy}"))
    }

    fn decode_ui(ui: &mut Ui, encoding: &str, state: &State) {
        let parse = |s: &[u8]| {
            let (origin, rest) = scan_square(s.strip_prefix(b"O")?)?;
            let (source, _) = scan_square(rest.strip_prefix(b";C")?)?;
            Some((origin, source))
        };
        if let Some((origin, source)) = parse(encoding.as_bytes()) {
            if state.size.contains(origin) {
                ui.origin = origin;
            }
            if state.size.contains(source) {
                ui.source = source;
            }
        }
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        if !button.mods.is_empty() {
            return None;
        }
        match (button.kind, state.tile(ui.cursor).locked) {
            (ButtonKind::Cursor(CursorKey::Select), false) => Some("Rotate"),
            (ButtonKind::Cursor(CursorKey::Select2), false) => Some("Lock"),
            (ButtonKind::Cursor(CursorKey::Select2), true) => Some("Unlock"),
            _ => None,
        }
    }

    // C: net.c, interpret_move()
    fn interpret_move(
        state: &State,
        ui: &mut Ui,
        ds: &DrawState,
        x: i32,
        y: i32,
        button: Button,
    ) -> MoveResult<Move> {
        use Action::ToggleLock;
        use CursorKey::{Down, Left, Right, Select, Select2, Up};

        let size = state.size;
        // What happened if there is no move.
        let mut otherwise = MoveResult::Unused;
        let (square, action) = match button.kind {
            ButtonKind::Mouse(mouse, MouseAction::Press) => {
                if ui.cursor_visible {
                    ui.cursor_visible = false;
                    otherwise = MoveResult::UiUpdate;
                }
                let (ts, line) = (ds.tilesize, line_width(ds.tilesize));
                let (x, y) = (x - (WINDOW_OFFSET + line), y - (WINDOW_OFFSET + line));
                let shown = (x.div_euclid(ts), y.div_euclid(ts));
                let on_line = |pixel: i32| pixel.rem_euclid(ts) >= ts - line;
                if !size.contains(shown) || on_line(x) || on_line(y) {
                    return otherwise;
                }
                let square = (
                    (shown.0 + ui.origin.0) % size.w,
                    (shown.1 + ui.origin.1) % size.h,
                );
                let action = match mouse {
                    MouseButton::Left => Action::Turn(Turn::Anticlockwise),
                    MouseButton::Right if !button.mods.contains(Modifiers::STYLUS) => {
                        Action::Turn(Turn::Clockwise)
                    }
                    MouseButton::Middle | MouseButton::Right => ToggleLock,
                };
                (square, action)
            }
            ButtonKind::Cursor(key @ (Up | Down | Left | Right)) => {
                let dir = match key {
                    Up => Dir::Up,
                    Down => Dir::Down,
                    Left => Dir::Left,
                    _ => Dir::Right,
                };
                let shift = button.mods.contains(Modifiers::SHIFT);
                let ctrl = button.mods.contains(Modifiers::CTRL);
                if shift {
                    if !state.wrapping {
                        return MoveResult::Unused;
                    }
                    ui.origin = size.neighbour(ui.origin, dir);
                }
                if ctrl {
                    ui.source = size.neighbour(ui.source, dir);
                }
                if !shift && !ctrl {
                    ui.cursor = size.neighbour(ui.cursor, dir);
                    ui.cursor_visible = true;
                }
                return MoveResult::UiUpdate;
            }
            ButtonKind::Key('j' | 'J') => return MoveResult::Move(jumble(state, &mut ui.rng)),
            kind => {
                let action = match kind {
                    ButtonKind::Key('a' | 'A') | ButtonKind::Cursor(Select) => {
                        Action::Turn(Turn::Anticlockwise)
                    }
                    ButtonKind::Key('s' | 'S') | ButtonKind::Cursor(Select2) => ToggleLock,
                    ButtonKind::Key('d' | 'D') => Action::Turn(Turn::Clockwise),
                    ButtonKind::Key('f' | 'F') => Action::Turn(Turn::Half),
                    _ => return MoveResult::Unused,
                };
                ui.cursor_visible = true;
                (ui.cursor, action)
            }
        };

        if action != ToggleLock && state.tile(square).locked {
            otherwise
        } else {
            MoveResult::Move(Move::play(action, square))
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        state.used_solve |= mv.kind == MoveKind::Solve;
        let mut last_turn = None;
        for &Op { action, square } in &mv.ops {
            if !state.size.contains(square) {
                return None;
            }
            let i = state.size.index(square);
            let tile = &mut state.tiles[i];
            match action {
                Action::Turn(turn) => {
                    *tile = Tile::unlocked(tile.wires.turned(turn));
                    last_turn = Some(turn);
                }
                Action::ToggleLock => tile.locked = !tile.locked,
            }
        }
        state.last_turn = None;
        if mv.kind == MoveKind::Play {
            // In a longer move, from a file, C animates the last tile with
            // the last turn, even if that turned another tile.
            let last = mv.ops.last()?;
            state.last_turn = last_turn.map(|turn| (last.square, turn));
        }
        state.completed |= state.is_complete();
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        out.push_str(match mv.kind {
            MoveKind::Play => "",
            MoveKind::Jumble => "J",
            MoveKind::Solve => "S",
        });
        for (i, &Op { action, square }) in mv.ops.iter().enumerate() {
            if i > 0 || mv.kind != MoveKind::Play {
                out.push(';');
            }
            let letter = match action {
                Action::Turn(Turn::Anticlockwise) => 'A',
                Action::Turn(Turn::Clockwise) => 'C',
                Action::Turn(Turn::Half) => 'F',
                Action::ToggleLock => 'L',
            };
            let _ = write!(out, "{letter}{},{}", square.0, square.1);
        }
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        // As C's execute_move: a semicolon may follow the first letter and
        // each step, but needn't.
        let text = text.as_bytes();
        let (kind, mut rest) = match text.split_first() {
            Some((b'J', rest)) => (MoveKind::Jumble, rest),
            Some((b'S', rest)) => (MoveKind::Solve, rest),
            _ => (MoveKind::Play, text),
        };
        if kind != MoveKind::Play {
            rest = skip_semicolon(rest);
        }
        let mut ops = Vec::new();
        while let Some((letter, after)) = rest.split_first() {
            let action = match letter {
                b'A' => Action::Turn(Turn::Anticlockwise),
                b'C' => Action::Turn(Turn::Clockwise),
                b'F' => Action::Turn(Turn::Half),
                b'L' => Action::ToggleLock,
                _ => return Err(MoveParseError),
            };
            let (square, after) = scan_square(after).ok_or(MoveParseError)?;
            if !state.size.contains(square) {
                return Err(MoveParseError);
            }
            ops.push(Op::new(action, square));
            rest = skip_semicolon(after);
        }
        if kind == MoveKind::Play && ops.is_empty() {
            return Err(MoveParseError);
        }
        Ok(Move { kind, ops })
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let pixels = |tiles: i32| WINDOW_OFFSET * 2 + tilesize * tiles + line_width(tilesize);
        (pixels(params.w), pixels(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        let Size { w, h } = state.size;
        DrawState {
            size: state.size,
            tilesize: 0,
            looks: vec![None; (w as usize + 2) * (h as usize + 2)],
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
    }

    // C: net.c, game_redraw()
    fn redraw(
        dr: &mut Drawing<'_>,
        ds: &mut DrawState,
        old: Option<&State>,
        state: &State,
        dir: i32,
        ui: &Ui,
        anim_time: f32,
        flash_time: f32,
    ) {
        // A turn, or the undo of one, is drawn by turning the tile of the
        // position before.
        let turned = if dir == -1 {
            old.and_then(|old| old.last_turn)
        } else {
            state.last_turn
        };
        let (state, turning, angle) = match (old, turned) {
            (Some(old), Some((square, turn))) if anim_time < ROTATE_TIME => {
                let angle = (turn.quarters() * dir) as f32 * 90.0 * (anim_time / ROTATE_TIME);
                (old, Some(square), angle)
            }
            _ => (state, None, 0.0),
        };
        let frame = if flash_time > 0.0 {
            (flash_time / FLASH_FRAME) as i32
        } else {
            0
        };

        let powered = state.powered(ui.source);
        let looks = looks(state, ui, &powered, turning, frame);
        for y in -1..=state.size.h {
            for x in -1..=state.size.w {
                let i = DrawState::index(state.size, (x, y));
                let look = looks[i];
                let turns = look.turning || ds.looks[i].is_some_and(|last| last.turning);
                if ds.looks[i] != Some(look) || turns {
                    draw_tile(dr, ds, (x, y), &look, angle);
                    ds.looks[i] = Some(look);
                }
            }
        }
        dr.status_bar(&state.status_text(ui.source, &powered));
    }

    fn anim_length(old: &State, new: &State, dir: i32, _ui: &mut Ui) -> f32 {
        let turned = if dir == -1 { old } else { new }.last_turn;
        if turned.is_some() { ROTATE_TIME } else { 0.0 }
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if !old.completed && new.completed && !old.used_solve && !new.used_solve {
            FLASH_FRAME * (new.size.w.max(new.size.h) + 4) as f32
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        // As in C, this doesn't follow the grid when it is scrolled.
        ui.cursor_visible.then_some(Rect {
            x: WINDOW_OFFSET + ds.tilesize * ui.cursor.0,
            y: WINDOW_OFFSET + ds.tilesize * ui.cursor.1,
            w: ds.tilesize,
            h: ds.tilesize,
        })
    }
}

/// Turns every tile that isn't locked at random.
fn jumble(state: &State, rng: &mut RandomState) -> Move {
    let mut ops = Vec::new();
    for square in state.size.rows() {
        if state.tile(square).locked {
            continue;
        }
        let turn = match rng.upto(4) {
            1 => Turn::Anticlockwise,
            2 => Turn::Half,
            3 => Turn::Clockwise,
            _ => continue,
        };
        ops.push(Op::new(Action::Turn(turn), square));
    }
    Move {
        kind: MoveKind::Jumble,
        ops,
    }
}

/// How every square of the grid and around it looks, by [`DrawState::index`].
fn looks(
    state: &State,
    ui: &Ui,
    powered: &[bool],
    turning: Option<Square>,
    frame: i32,
) -> Vec<Look> {
    let size = state.size;
    let loops = find_loops(size, &state.tiles, Some(&state.barriers), ui.unlocked_loops);
    let mut looks = vec![Look::default(); (size.w as usize + 2) * (size.h as usize + 2)];
    // Where the source is shown.
    let source = (
        (ui.source.0 - ui.origin.0).rem_euclid(size.w),
        (ui.source.1 - ui.origin.1).rem_euclid(size.h),
    );
    for shown in size.rows() {
        let square = (
            (shown.0 + ui.origin.0) % size.w,
            (shown.1 + ui.origin.1) % size.h,
        );
        let i = size.index(square);
        let tile = state.tiles[i];
        let at = |square| DrawState::index(size, square);

        for dir in Dir::ALL {
            let ahead = network::beside(shown, dir);
            if state.barriers[i].has(dir) {
                looks[at(shown)].barriers.add(dir);
                looks[at(ahead)].barriers.add(dir.opposite());
                // Its ends, in the squares beside these two.
                let (left, right) = (dir.anticlockwise(), dir.clockwise());
                for (square, corner) in [
                    (network::beside(shown, left), right),
                    (network::beside(ahead, left), dir.opposite()),
                    (network::beside(shown, right), dir),
                    (network::beside(ahead, right), left),
                ] {
                    looks[at(square)].barrier_corners.add(corner);
                }
            }

            if !tile.wires.has(dir) {
                continue;
            }
            // A locked wire is wrong if a barrier or a locked tile stops it.
            let next = state.tile(size.neighbour(square, dir));
            let stopped =
                state.barriers[i].has(dir) || (next.locked && !next.wires.has(dir.opposite()));
            let wire = if loops[i].has(dir) || (tile.locked && stopped) {
                Wire::Error
            } else if powered[i] {
                Wire::Powered
            } else {
                Wire::Unpowered
            };
            looks[at(shown)].wires[dir as usize] = Some(wire);
            if turning != Some(square) {
                looks[at(ahead)].next_wires[dir.opposite() as usize] = Some(wire);
            }
        }

        let look = &mut looks[at(shown)];
        look.cursor = ui.cursor_visible && square == ui.cursor;
        look.turning = turning == Some(square);
        look.centre = if square == ui.source {
            Some(BoxKind::Source)
        } else if tile.wires.len() != 1 {
            None
        } else if powered[i] {
            Some(BoxKind::Powered)
        } else {
            Some(BoxKind::Unpowered)
        };
        // The flash spreads from the source: two inverted frames per tile.
        let distance = (shown.0 - source.0).abs().max((shown.1 - source.1).abs());
        look.locked = tile.locked ^ matches!(frame - distance, 1 | 3);
    }
    looks
}

/// A rotation about the middle of a tile, or none.
struct Rotation {
    middle: (f32, f32),
    cos: f32,
    sin: f32,
}

impl Rotation {
    /// The pixel for a point given relative to the middle.
    #[doc(alias = "rotated_coords")]
    fn apply(&self, (x, y): (f32, f32)) -> (i32, i32) {
        let rx = self.cos * x + self.sin * y + self.middle.0;
        let ry = -self.sin * x + self.cos * y + self.middle.1;
        ((0.5 + rx) as i32, (0.5 + ry) as i32)
    }
}

/// Draws the wires of a tile that `included` picks, from its middle, as one
/// shape, `side` pixels wide on each side of the middle.
fn draw_wires(
    dr: &mut Drawing<'_>,
    rotation: &Rotation,
    radius: i32,
    look: &Look,
    included: impl Fn(Wire) -> bool,
    side: i32,
    colour: Col,
) {
    let mut points = Vec::with_capacity(12);
    let mut any = false;
    let point = |along: (i32, i32), a: i32, across: (i32, i32), b: i32| {
        rotation.apply((
            (a * along.0 + b * across.0) as f32,
            (a * along.1 + b * across.1) as f32,
        ))
    };
    for dir in Dir::ALL {
        let along = dir.delta();
        let (left, right) = (dir.anticlockwise().delta(), dir.clockwise().delta());
        points.push(point(along, side, right, side));
        if look.wires[dir as usize].is_some_and(&included) {
            points.push(point(along, radius, right, side));
            points.push(point(along, radius, left, side));
            any = true;
        }
    }
    if any {
        dr.polygon(&points, Some(colour), colour);
    }
}

/// Draws a square of the grid, or the part of one around it that barriers
/// reach into.
fn draw_tile(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): Square, look: &Look, angle: f32) {
    let ts = ds.tilesize;
    let line = ds.line();
    // The parts of a line between tiles to its right and left, which belong
    // to different tiles.
    let line_br = line / 2;
    let line_tl = line - line_br;
    let barrier_outline = (line + 1) / 2;

    // The square, and the part of it that is drawn.
    let tx = WINDOW_OFFSET + ts * x + line_br;
    let ty = WINDOW_OFFSET + ts * y + line_br;
    let part = |x: i32, tiles: i32, tx: i32| {
        if x == -1 {
            (tx + ts - line_br - barrier_outline, tx + ts)
        } else if x == tiles {
            (tx, tx + line_tl + barrier_outline)
        } else {
            (tx, tx + ts)
        }
    };
    let (left, right) = part(x, ds.size.w, tx);
    let (top, bottom) = part(y, ds.size.h, ty);
    dr.clip(left, top, right - left, bottom - top);

    let background = if look.locked {
        Col::Locked
    } else {
        Col::Background
    };
    dr.rect(left, top, right - left, bottom - top, background);

    // The lines between tiles.
    let line_part = |x: i32, tiles: i32, tx: i32| {
        if x == -1 {
            (tx + ts - line_br, line_br)
        } else if x == tiles {
            (tx, line_tl)
        } else {
            (tx, ts)
        }
    };
    let (lx, lw) = line_part(x, ds.size.w, tx);
    let (ly, lh) = line_part(y, ds.size.h, ty);
    if x >= 0 {
        dr.rect(tx, ly, line_tl, lh, Col::Border);
    }
    if y >= 0 {
        dr.rect(lx, ty, lw, line_tl, Col::Border);
    }
    if x < ds.size.w {
        dr.rect(tx + ts - line_br, ly, line_br, lh, Col::Border);
    }
    if y < ds.size.h {
        dr.rect(lx, ty + ts - line_br, lw, line_br, Col::Border);
    }

    if look.cursor {
        let colour = if look.locked {
            Col::CursorLocked
        } else {
            Col::Cursor
        };
        for (inset, colour) in [(ts / 8, colour), (ts / 8 + line, background)] {
            let size = ts - 2 * inset;
            dr.rect(tx + inset, ty + inset, size, size, colour);
        }
    }

    let radius = (ts + 1) / 2;
    let middle = (tx + radius, ty + radius);
    // Pixels on each side of the middle one.
    let (wire_side, outline_side) = (ds.wire() - 1, 2 * ds.wire() - 1);

    // The ends of the neighbours' wires, on this square's half of the lines.
    for dir in Dir::ALL {
        let Some(wire) = look.next_wires[dir as usize] else {
            continue;
        };
        if !look.turning && look.wires[dir as usize].is_some() {
            continue; // this tile's own wire covers it
        }
        let (colour, outline) = match wire {
            Wire::Unpowered => (Col::Wire, Col::Wire),
            Wire::Powered => (Col::Powered, Col::PoweredOutline),
            Wire::Error => (Col::Error, Col::ErrorOutline),
        };
        let (dx, dy) = dir.delta();
        for (side, colour) in [(outline_side, outline), (wire_side, colour)] {
            let span = |d: i32, start: i32, middle: i32| match d {
                -1 => (start, line_tl),
                1 => (start + ts - line_br, line_br),
                _ => (middle - side, 2 * side + 1),
            };
            let (wx, ww) = span(dx, tx, middle.0);
            let (wy, wh) = span(dy, ty, middle.1);
            dr.rect(wx, wy, ww, wh, colour);
        }
    }

    let (cos, sin) = if look.turning {
        let angle = angle * std::f32::consts::PI / 180.0;
        (angle.cos(), angle.sin())
    } else {
        (1.0, 0.0)
    };
    let rotation = Rotation {
        middle: (middle.0 as f32, middle.1 as f32),
        cos,
        sin,
    };

    let has = |wire| look.wires.contains(&Some(wire));
    let outline = if has(Wire::Unpowered) {
        Col::Wire
    } else if has(Wire::Powered) {
        Col::PoweredOutline
    } else {
        Col::ErrorOutline
    };
    let mut wires = |included: fn(Wire) -> bool, side, colour| {
        draw_wires(dr, &rotation, radius + 1, look, included, side, colour);
    };
    wires(|_| true, outline_side, outline);
    wires(|w| w == Wire::Powered, wire_side, Col::Powered);
    wires(|w| w == Wire::Error, wire_side, Col::Error);

    if let Some(kind) = look.centre {
        let fill = match kind {
            BoxKind::Unpowered => Col::Endpoint,
            BoxKind::Powered => Col::Powered,
            BoxKind::Source => Col::Source,
        };
        for (extra, fill) in [(wire_side, Col::BoxOutline), (0, fill)] {
            let r = ts as f32 * 0.24 + extra as f32;
            let points = [(r, r), (r, -r), (-r, -r), (-r, r)].map(|p| rotation.apply(p));
            dr.polygon(&points, Some(fill), Col::BoxOutline);
        }
    }

    for (extra, colour) in [(barrier_outline, Col::BarrierOutline), (0, Col::Barrier)] {
        let (tl, br) = (line_tl + extra, line_br + extra);
        let (x2, y2) = (tx + ts - br, ty + ts - br);
        for (dir, (x, y, w, h)) in [
            (Dir::Left, (tx, ty, tl, ts)),
            (Dir::Right, (x2, ty, br, ts)),
            (Dir::Up, (tx, ty, ts, tl)),
            (Dir::Down, (tx, y2, ts, br)),
        ] {
            if look.barriers.has(dir) {
                dr.rect(x, y, w, h, colour);
            }
        }
        for (corner, (x, y, w, h)) in [
            (Dir::Right, (x2, ty, br, tl)),
            (Dir::Up, (tx, ty, tl, tl)),
            (Dir::Left, (tx, y2, tl, br)),
            (Dir::Down, (x2, y2, br, br)),
        ] {
            if look.barrier_corners.has(corner) {
                dr.rect(x, y, w, h, colour);
            }
        }
    }

    dr.unclip();
    dr.update(left, top, right - left, bottom - top);
}

#[cfg(test)]
mod tests {
    use puzzles_core::midend::{Midend, MidendOptions};

    use super::*;

    /// The seed of the mid-end decides how J turns the tiles, also in a
    /// loaded game.
    #[test]
    fn jumbling_uses_the_midends_seed() {
        let start = |seed: &[u8]| {
            let mut midend = Midend::<Net>::new(seed, true, MidendOptions::default());
            midend.game_id("9x9#1").unwrap();
            midend.new_game();
            midend
        };
        let save = |midend: &Midend<Net>| {
            let mut saved = Vec::new();
            midend.serialise(&mut saved).unwrap();
            saved
        };
        let jumbled = |midend: &mut Midend<Net>| {
            midend.process_key(0, 0, Button::key('j'));
            save(midend)
        };
        assert_eq!(jumbled(&mut start(b"a")), jumbled(&mut start(b"a")));
        assert_ne!(jumbled(&mut start(b"a")), jumbled(&mut start(b"b")));

        let unplayed = save(&start(b"c"));
        let mut loaded = start(b"a");
        loaded.deserialise(&mut unplayed.as_slice()).unwrap();
        assert_eq!(jumbled(&mut loaded), jumbled(&mut start(b"a")));
    }

    /// C asserts on some of these, which only a damaged save file holds.
    #[test]
    fn a_damaged_solution_is_ignored() {
        let params = Net::default_params();
        let new = Net::new_desc(&params, &mut RandomState::new(b"1"), true);
        let state = Net::new_game(&mut GameCtx::default(), &params, &new.desc);
        let aux = new.aux.unwrap();
        let known = Net::solve(&state, &state, Some(&aux)).unwrap();
        for damaged in ["", "é", &aux[1..], &"f".repeat(25), &"g".repeat(25)] {
            let solved = Net::solve(&state, &state, Some(damaged)).unwrap();
            assert_eq!(solved, known, "{damaged:?}");
        }
    }

    /// C never finishes most of these: a tile there can have the same
    /// neighbour on two sides, which its loop finder can't handle.
    #[test]
    fn grids_two_tiles_wide_can_be_made_drawn_and_solved() {
        for id in ["2x9", "9x2", "2x30a", "2x7wa", "7x2wab0.5", "2x3b1"] {
            let mut params = Net::default_params();
            Net::decode_params(&mut params, id);
            Net::validate_params(&params, true).unwrap();
            for seed in 0..100 {
                let mut rng = RandomState::new(format!("{seed}").as_bytes());
                let new = Net::new_desc(&params, &mut rng, true);
                Net::validate_desc(&params, &new.desc).unwrap();
                let mut ctx = GameCtx::default();
                let state = Net::new_game(&mut ctx, &params, &new.desc);
                let ui = Net::new_ui(Some(&state));
                looks(&state, &ui, &state.powered(ui.source), None, 0);
                let aux = if params.unique { None } else { new.aux };
                let mv = Net::solve(&state, &state, aux.as_deref()).unwrap();
                let solved = Net::execute_move(&mut ctx, &state, &mv).unwrap();
                assert!(solved.completed, "{id}#{seed}");
            }
        }
    }
}
