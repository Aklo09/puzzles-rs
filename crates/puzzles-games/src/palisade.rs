//! Port of third_party/puzzles-c/palisade.c (upstream 616da16).
//!
//! Palisade (Nikoli's Five Cells): divide the grid into regions of a given
//! size by drawing walls between squares. A number says how many of its
//! square's four sides are walls, the grid's own border included. A left
//! click on an edge draws or removes a wall, a right click marks the edge as
//! having none. The keyboard cursor moves by half squares, and Enter and Space
//! do the same as the two buttons.
//!
//! Known C behaviour kept as is:
//! * a click moves the hidden keyboard cursor to its edge, or near it at the
//!   grid's border, where the click does nothing else;
//! * a move read from a file can put a wall and a mark on the same edge.
//!   Clicks and keys then do nothing there;
//! * a solution read from a file can take away the grid's border.
//!
//! Different from C:
//! * C reads any character in a solution. It writes only `@` to `O`, and the
//!   port refuses others;
//! * if a damaged save file has an unusable solution as aux data, Solve uses
//!   the solver. C's assertion fails.

mod generator;
mod solver;

use std::fmt::Write as _;
use std::rc::Rc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, Modifiers, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::game::{
    Game, GameCtx, GameError, GameFlags, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::env_bool;
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

const PREFERRED_TILE_SIZE: i32 = 48;
const FLASH_TIME: f32 = 0.7;

puzzles_core::palette! {
    /// Palisade's colours.
    pub enum Col {
        Background => Role(Background),
        /// The squares in some frames of the flash.
        Flash => Role(Lowlight),
        /// The walls, and the dots where edges meet, which are the ends of the
        /// walls. This is C's `COL_GRID`.
        #[doc(alias("COL_GRID", "COL_LINE_YES"))]
        Wall => Role(Ink),
        /// An edge that is neither a wall nor marked.
        #[doc(alias = "COL_LINE_MAYBE")]
        Undecided => Specific("undecided"),
        /// An edge marked as having no wall.
        #[doc(alias = "COL_LINE_NO")]
        NoWall => Derived(Background, Shade(0.9)),
        /// Walls that can't be right, missing ones, and wrong numbers.
        Error => Role(Error),
        /// The numbers. C draws them in `COL_GRID` (its alias `COL_CLUE`).
        Clue => Role(Clue),
        /// The outline of the keyboard cursor. C draws it in `COL_GRID`.
        Cursor => Role(Cursor),
    }
}

/// The size of the grid and of its regions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Width in squares.
    pub w: i32,
    /// Height in squares.
    pub h: i32,
    /// The number of squares in each region.
    #[doc(alias = "k")]
    pub region: i32,
}

impl Params {
    const fn grid(&self) -> Grid {
        Grid {
            w: self.w as usize,
            h: self.h as usize,
        }
    }
}

/// A side of a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Up,
    Right,
    Down,
    Left,
}

impl Side {
    /// In C's order, which move strings and the solver's results depend on.
    const ALL: [Self; 4] = [Self::Up, Self::Right, Self::Down, Self::Left];

    #[doc(alias = "FLIP")]
    const fn opposite(self) -> Self {
        match self {
            Self::Up => Self::Down,
            Self::Right => Self::Left,
            Self::Down => Self::Up,
            Self::Left => Self::Right,
        }
    }

    /// Column and row steps to the square on that side.
    #[doc(alias("dx", "dy"))]
    const fn step(self) -> (i32, i32) {
        match self {
            Self::Up => (0, -1),
            Self::Right => (1, 0),
            Self::Down => (0, 1),
            Self::Left => (-1, 0),
        }
    }

    /// Its wall in [`Edges`].
    #[doc(alias = "BORDER")]
    const fn wall(self) -> u8 {
        1 << self as u8
    }

    /// Its mark in [`Edges`].
    #[doc(alias = "DISABLED")]
    const fn mark(self) -> u8 {
        self.wall() << 4
    }
}

/// The walls and marks around a square, as C's bits: the walls in the low
/// four, from [`Side::Up`] on, and the marks in the high four.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[doc(alias = "borderflag")]
struct Edges(u8);

impl Edges {
    #[doc(alias = "BORDER_MASK")]
    const WALLS: u8 = 0x0f;
    const MARKS: u8 = 0xf0;

    const fn has_wall(self, side: Side) -> bool {
        self.0 & side.wall() != 0
    }

    const fn has_mark(self, side: Side) -> bool {
        self.0 & side.mark() != 0
    }

    const fn walls(self) -> u32 {
        (self.0 & Self::WALLS).count_ones()
    }

    const fn marks(self) -> u32 {
        (self.0 & Self::MARKS).count_ones()
    }

    const fn add_wall(&mut self, side: Side) {
        self.0 |= side.wall();
    }
}

/// The grid's size, to find neighbours.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Grid {
    w: usize,
    h: usize,
}

impl Grid {
    const fn squares(self) -> usize {
        self.w * self.h
    }

    #[doc(alias = "OUT_OF_BOUNDS")]
    const fn contains(self, (x, y): (i32, i32)) -> bool {
        x >= 0 && y >= 0 && (x as usize) < self.w && (y as usize) < self.h
    }

    const fn index(self, (x, y): (i32, i32)) -> usize {
        y as usize * self.w + x as usize
    }

    /// The square on a side of another, or `None` outside the grid.
    fn next(self, square: usize, side: Side) -> Option<usize> {
        let (x, y) = (square % self.w, square / self.w);
        match side {
            Side::Up => (y > 0).then(|| square - self.w),
            Side::Right => (x + 1 < self.w).then_some(square + 1),
            Side::Down => (y + 1 < self.h).then_some(square + self.w),
            Side::Left => (x > 0).then(|| square - 1),
        }
    }

    /// Walls around the grid and nowhere else.
    #[doc(alias = "init_borders")]
    fn border(self) -> Vec<Edges> {
        (0..self.squares())
            .map(|square| {
                let mut edges = Edges::default();
                for side in Side::ALL {
                    if self.next(square, side).is_none() {
                        edges.add_wall(side);
                    }
                }
                edges
            })
            .collect()
    }

    /// The squares connected through edges for which `open` is true.
    #[doc(alias = "build_dsf")]
    fn regions(self, edges: &[Edges], open: impl Fn(Edges, Side) -> bool) -> Dsf {
        let mut regions = Dsf::new(self.squares());
        for (square, &around) in edges.iter().enumerate() {
            for side in [Side::Right, Side::Down] {
                if let Some(next) = self.next(square, side)
                    && open(around, side)
                {
                    regions.union(square, next);
                }
            }
        }
        regions
    }
}

/// Edges to change in one square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Toggle {
    /// Column and row.
    pub square: (i32, i32),
    /// C's bits for the walls and marks to add or remove. Only the low eight
    /// count, but a move read from a file keeps the others.
    pub edges: i32,
}

/// A move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// Adds or removes walls and marks. A move of the player's changes both
    /// squares next to an edge.
    Toggle(Vec<Toggle>),
    /// The solution: the four wall bits of every square.
    Solve(Vec<u8>),
}

/// The clues, and what the player drew.
#[derive(Clone, Debug)]
pub struct State {
    grid: Grid,
    /// The number of squares in each region.
    region: usize,
    clues: Rc<[Option<u8>]>,
    edges: Vec<Edges>,
    completed: bool,
    #[doc(alias = "cheated")]
    used_solve: bool,
}

/// Whether the walls divide the grid into regions of the right size, match the
/// clues, and are all between two regions.
fn is_solved(grid: Grid, region: usize, clues: &[Option<u8>], edges: &[Edges]) -> bool {
    let mut regions = grid.regions(edges, |around, side| !around.has_wall(side));
    let fits = |square: usize| {
        regions.set_size(square) == region
            && clues[square].is_none_or(|clue| edges[square].walls() == u32::from(clue))
    };
    if !(0..grid.squares()).all(fits) {
        return false;
    }
    (0..grid.squares()).all(|square| {
        [Side::Right, Side::Down].into_iter().all(|side| {
            grid.next(square, side)
                .is_none_or(|next| !edges[square].has_wall(side) || !regions.same_set(square, next))
        })
    })
}

/// The keyboard cursor and the preferences.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    /// In half squares: (0, 0) is the top left corner of the grid and (1, 1)
    /// the middle of the first square.
    cursor: (i32, i32),
    #[doc(alias = "show")]
    cursor_visible: bool,
    /// Whether the cursor moves by whole squares. Ctrl and Shift with an arrow
    /// key then change edges.
    #[doc(alias = "legacy_cursor")]
    full_grid: bool,
    /// Whether to show the undecided edges in regions of the right size as
    /// marked.
    clear_complete_regions: bool,
}

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    edges: Edges,
    /// The sides whose edge is wrong, as wall bits.
    #[doc(alias = "BORDER_ERROR")]
    errors: u8,
    clue_error: bool,
    flash: bool,
    /// Where the cursor is in or on the edge of this square, from (0, 0) to
    /// (2, 2). It is drawn over the squares, but they are redrawn when it
    /// moves.
    #[doc(alias = "CONTAINS_CURSOR")]
    cursor: Option<(i32, i32)>,
}

/// What was last drawn.
#[derive(Debug)]
pub struct DrawState {
    tilesize: i32,
    started: bool,
    /// Per square, or `None` if nothing was.
    looks: Vec<Option<Look>>,
}

impl DrawState {
    const fn margin(&self) -> i32 {
        self.tilesize / 2
    }

    /// The width of an edge.
    #[doc(alias = "WIDTH")]
    const fn thickness(&self) -> i32 {
        let width = 3 * self.tilesize / 32;
        if width > 1 { width } else { 1 }
    }

    /// The width of the cursor's lines. Up to 48 pixels a tile it is C's, one
    /// pixel.
    const fn thin(&self) -> i32 {
        (self.tilesize + 47) / 48
    }

    /// The left or top edge in pixels of a column or row.
    const fn coord(&self, x: i32) -> i32 {
        self.margin() + self.tilesize * x
    }

    /// From there to the middle of the square.
    #[doc(alias = "CENTER")]
    const fn centre(&self) -> i32 {
        self.tilesize / 2 + self.thickness() / 2
    }

    /// The width and height of the picture.
    const fn size(&self, w: i32, h: i32) -> (i32, i32) {
        let around = self.thickness() + 2 * self.margin();
        (w * self.tilesize + around, h * self.tilesize + around)
    }

    /// The middle and the size of the cursor's outline.
    // C: palisade.c, get_cursor_location()
    const fn cursor(&self, (x, y): (i32, i32)) -> ((i32, i32), (i32, i32)) {
        (
            (self.cursor_middle(x), self.cursor_middle(y)),
            (self.cursor_length(x), self.cursor_length(y)),
        )
    }

    /// The middle of the cursor's outline in one direction.
    const fn cursor_middle(&self, half: i32) -> i32 {
        let offset = if half % 2 == 0 {
            self.thickness() / 2
        } else {
            self.centre()
        };
        self.coord(half / 2) + offset
    }

    /// The length of the cursor's outline in one direction: twice as long in
    /// squares as on edges.
    const fn cursor_length(&self, half: i32) -> i32 {
        if half % 2 == 0 {
            self.tilesize / 3
        } else {
            2 * self.tilesize / 3
        }
    }
}

/// The Palisade puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Palisade;

impl Game for Palisade {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Palisade";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::REQUIRE_RBUTTON;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;
    const WANTS_STATUSBAR: bool = true;

    fn default_params() -> Params {
        Params {
            w: 5,
            h: 5,
            region: 5,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (w, h, region) in [(5, 5, 5), (8, 6, 6), (10, 8, 8), (15, 12, 10)] {
            menu.add_preset(
                format!("{w} x {h}, regions of size {region}"),
                Params { w, h, region },
            );
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let mut rest = s.as_bytes();
        let size = atoi(rest);
        *params = Params {
            w: size,
            h: size,
            region: size,
        };
        rest = skip_digits(rest);
        if let Some(height) = rest.strip_prefix(b"x") {
            params.h = atoi(height);
            rest = skip_digits(height);
        }
        if let Some(region) = rest.strip_prefix(b"n") {
            params.region = atoi(region);
        }
    }

    fn encode_params(params: &Params, _full: bool) -> String {
        format!("{}x{}n{}", params.w, params.h, params.region)
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::string("Region size", params.region.to_string()),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [w, h, region] = config
            && let (Some(w), Some(h), Some(region)) = (w.as_str(), h.as_str(), region.as_str())
        {
            Ok(Params {
                w: atoi(w.as_bytes()),
                h: atoi(h.as_bytes()),
                region: atoi(region.as_bytes()),
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, full: bool) -> Result<(), GameError> {
        let &Params { w, h, region } = params;
        let error = if region < 1 {
            "Region size must be at least one"
        } else if w < 1 {
            "Width must be at least one"
        } else if h < 1 {
            "Height must be at least one"
        } else if w > i32::MAX / h {
            "Width times height must not be unreasonably large"
        } else if w * h % region != 0 {
            "Region size must divide grid area"
        } else if full && region == w * h {
            "Region size must be less than the grid area"
        } else if full && region == 2 && w != 1 && h != 1 {
            // Two dominoes side by side that both have a 3 in each square
            // could also be the other way round.
            "Region size can't be two unless width or height is one"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let (clues, solution) = generator::generate(params.grid(), params.region as usize, rng);
        let mut aux = String::new();
        Self::encode_move(&Move::Solve(solution), &mut aux);
        NewDesc {
            desc: encode_clues(&clues),
            aux: Some(aux),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let mut squares = 0;
        for c in desc.bytes() {
            squares += match c {
                b'a'..=b'z' => usize::from(c - b'a') + 1,
                b'0'..=b'4' => 1,
                b'5'..=b'9' => {
                    let digit = char::from(c);
                    return Err(format!("Invalid (too large) number: '{digit}'").into());
                }
                b' '..=b'~' => {
                    let c = char::from(c);
                    return Err(format!("Invalid character in data: '{c}'").into());
                }
                _ => {
                    return Err(GameError::new("Invalid (unprintable) character in data"));
                }
            };
        }
        if squares > params.grid().squares() {
            return Err(GameError::new("Data describes too many squares"));
        }
        Ok(())
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let grid = params.grid();
        let mut clues = Vec::with_capacity(grid.squares());
        for c in desc.bytes() {
            match c {
                b'0'..=b'9' => clues.push(Some(c - b'0')),
                b'a'..=b'z' => clues.extend((b'a'..=c).map(|_| None)),
                _ => {}
            }
        }
        // A description can stop early.
        clues.resize(grid.squares(), None);
        let region = params.region as usize;
        State {
            grid,
            region,
            clues: clues.into(),
            edges: grid.border(),
            completed: region == grid.squares(),
            used_solve: false,
        }
    }

    fn solve(original: &State, _current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        if let Some(mv) = aux.and_then(|aux| Self::decode_move(original, aux).ok()) {
            return Ok(mv);
        }
        let mut edges = original.grid.border();
        if solver::solve(original.grid, original.region, &original.clues, &mut edges) {
            Ok(Move::Solve(
                edges.iter().map(|edges| edges.0 & Edges::WALLS).collect(),
            ))
        } else {
            Err(GameError::new("Sorry, I can't solve this puzzle"))
        }
    }

    fn text_format(state: &State) -> Option<String> {
        let mut out = String::new();
        for (row, clues) in state
            .edges
            .chunks(state.grid.w)
            .zip(state.clues.chunks(state.grid.w))
        {
            write_edges_above(row, &mut out);
            for (edges, clue) in row.iter().zip(clues) {
                out.push(match edges {
                    edges if edges.has_wall(Side::Left) => '|',
                    edges if edges.has_mark(Side::Left) => 'x',
                    _ => ' ',
                });
                out.push(' ');
                out.push(clue.map_or(' ', |clue| char::from(b'0' + clue)));
                out.push(' ');
            }
            out.push_str("|\n");
        }
        // The last line is a copy of the first.
        write_edges_above(&state.edges[..state.grid.w], &mut out);
        Some(out)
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
            cursor: (1, 1),
            cursor_visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
            full_grid: false,
            clear_complete_regions: false,
        }
    }

    fn prefs(ui: &Ui) -> Vec<ConfigItem> {
        vec![
            ConfigItem {
                name: "Cursor mode",
                keyword: Some("cursor-mode"),
                value: ConfigValue::Choices {
                    names: &["Half-grid", "Full-grid"],
                    keywords: Some(&["half", "full"]),
                    selected: usize::from(ui.full_grid),
                },
            },
            ConfigItem {
                name: "Automatically clear edges in completed regions",
                keyword: Some("clear-complete-regions"),
                value: ConfigValue::Bool(ui.clear_complete_regions),
            },
        ]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        if let [cursor_mode, clear] = config {
            if let Some(mode) = cursor_mode.selected() {
                ui.full_grid = mode != 0;
            }
            if let ConfigValue::Bool(clear) = clear.value {
                ui.clear_complete_regions = clear;
            }
        }
    }

    fn interpret_move(
        state: &State,
        ui: &mut Ui,
        ds: &DrawState,
        x: i32,
        y: i32,
        button: Button,
    ) -> MoveResult<Move> {
        match button.kind {
            ButtonKind::Mouse(
                mouse @ (MouseButton::Left | MouseButton::Right),
                MouseAction::Press,
            ) => click(state, ui, ds, (x, y), mouse == MouseButton::Right),
            ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) => {
                select(state, ui, key == CursorKey::Select2)
            }
            ButtonKind::Cursor(key) => {
                let side = match key {
                    CursorKey::Up => Side::Up,
                    CursorKey::Right => Side::Right,
                    CursorKey::Down => Side::Down,
                    CursorKey::Left | CursorKey::Select | CursorKey::Select2 => Side::Left,
                };
                let wall = button.mods.contains(Modifiers::CTRL);
                let mark = button.mods.contains(Modifiers::SHIFT);
                if ui.full_grid && (wall || mark) {
                    change_edge(state, ui, side, wall, mark)
                } else {
                    move_cursor(state.grid, ui, side);
                    MoveResult::UiUpdate
                }
            }
            _ => MoveResult::Unused,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        match mv {
            Move::Solve(walls) => {
                if walls.len() != state.edges.len() {
                    return None;
                }
                for (edges, walls) in state.edges.iter_mut().zip(walls) {
                    let walls = walls & Edges::WALLS;
                    *edges = Edges(walls | (!walls << 4));
                }
                state.used_solve = true;
                state.completed = true;
            }
            Move::Toggle(toggles) => {
                for toggle in toggles {
                    if !state.grid.contains(toggle.square) {
                        return None;
                    }
                    let square = state.grid.index(toggle.square);
                    let change = Edges(toggle.edges as u8);
                    // The walls around the grid stay.
                    if Side::ALL.into_iter().any(|side| {
                        change.has_wall(side) && state.grid.next(square, side).is_none()
                    }) {
                        return None;
                    }
                    state.edges[square].0 ^= change.0;
                }
                state.completed = state.completed
                    || is_solved(state.grid, state.region, &state.clues, &state.edges);
            }
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        match mv {
            Move::Solve(walls) => {
                out.push('S');
                out.extend(walls.iter().map(|&walls| char::from(b'@' | walls)));
            }
            Move::Toggle(toggles) => {
                for Toggle {
                    square: (x, y),
                    edges,
                } in toggles
                {
                    let _ = write!(out, "F{x},{y},{edges}");
                }
            }
        }
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        let mut rest = text.as_bytes();
        if let Some(solution) = rest.strip_prefix(b"S") {
            let is_solution = solution.len() == state.edges.len()
                && solution.iter().all(|c| (b'@'..=b'O').contains(c));
            return if is_solution {
                Ok(Move::Solve(
                    solution.iter().map(|c| c & Edges::WALLS).collect(),
                ))
            } else {
                Err(MoveParseError)
            };
        }
        let mut toggles = Vec::new();
        while !rest.is_empty() {
            let toggle;
            (toggle, rest) = scan_toggle(rest).ok_or(MoveParseError)?;
            if !state.grid.contains(toggle.square) {
                return Err(MoveParseError);
            }
            toggles.push(toggle);
        }
        Ok(Move::Toggle(toggles))
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let ds = DrawState {
            tilesize,
            started: false,
            looks: Vec::new(),
        };
        ds.size(params.w, params.h)
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState {
            tilesize: 0,
            started: false,
            looks: vec![None; state.grid.squares()],
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
    }

    // C: palisade.c, game_redraw()
    fn redraw(
        dr: &mut Drawing<'_>,
        ds: &mut DrawState,
        _old: Option<&State>,
        state: &State,
        _dir: i32,
        ui: &Ui,
        _anim_time: f32,
        flash_time: f32,
    ) {
        let (w, h) = (state.grid.w as i32, state.grid.h as i32);
        if !ds.started {
            ds.started = true;
            for y in 0..=h {
                for x in 0..=w {
                    let size = ds.thickness();
                    dr.rect(ds.coord(x), ds.coord(y), size, size, Col::Wall);
                }
            }
            let (width, height) = ds.size(w, h);
            dr.update(0, 0, width, height);
            dr.status_bar(&format!("Region size: {}", state.region));
        }

        let flash = (flash_time * 5.0 / FLASH_TIME) as i32 % 2 != 0;
        for (square, look) in looks(state, ui, flash).into_iter().enumerate() {
            if ds.looks[square] != Some(look) {
                let at = (square as i32 % w, square as i32 / w);
                draw_square(dr, ds, at, look, state.clues[square]);
                ds.looks[square] = Some(look);
            }
        }
        if ui.cursor_visible {
            draw_cursor(dr, ds, ui);
        }
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if new.completed && !new.used_solve && !old.completed {
            FLASH_TIME
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        ui.cursor_visible.then(|| {
            let ((x, y), (w, h)) = ds.cursor(ui.cursor);
            Rect {
                x: x - w / 2,
                y: y - h / 2,
                w,
                h,
            }
        })
    }
}

/// Reads one `F<x>,<y>,<edges>` and returns what follows.
fn scan_toggle(text: &[u8]) -> Option<(Toggle, &[u8])> {
    let (x, rest) = scan_int(text.strip_prefix(b"F")?)?;
    let (y, rest) = scan_int(rest.strip_prefix(b",")?)?;
    let (edges, rest) = scan_int(rest.strip_prefix(b",")?)?;
    let square = (x, y);
    Some((Toggle { square, edges }, rest))
}

/// Writes the clues, with letters from `a` to `z` for up to 26 squares without
/// one. Squares after the last clue are left out.
fn encode_clues(clues: &[Option<u8>]) -> String {
    let mut out = String::new();
    let mut run = 0;
    for clue in clues {
        let Some(clue) = clue else {
            run += 1;
            continue;
        };
        while run > 0 {
            let letter = run.min(26);
            out.push(char::from(b'a' - 1 + letter));
            run -= letter;
        }
        out.push(char::from(b'0' + clue));
    }
    out
}

/// Writes a line of the text format: the upper edges of a row of squares.
fn write_edges_above(row: &[Edges], out: &mut String) {
    for edges in row {
        out.push_str(if edges.has_wall(Side::Up) {
            "+---"
        } else if edges.has_mark(Side::Up) {
            "+ x "
        } else {
            "+   "
        });
    }
    out.push_str("+\n");
}

/// What a click or a select key does to an edge: the first button draws or
/// removes a wall and the second a mark. Both remove what is there. Returns
/// `None` if there are both a wall and a mark.
fn toggle_edge(state: &State, from: (i32, i32), side: Side, second: bool) -> Option<Move> {
    let edges = state.edges[state.grid.index(from)];
    let wall = match (edges.has_wall(side), edges.has_mark(side)) {
        (false, false) => !second,
        (true, false) => true,
        (false, true) => false,
        (true, true) => return None,
    };
    Some(edge_move(from, side, wall, !wall))
}

/// The move that adds or removes the wall, the mark or both of an edge, in the
/// squares on its two sides.
fn edge_move(from: (i32, i32), side: Side, wall: bool, mark: bool) -> Move {
    let bits = |side: Side| {
        let wall = if wall { side.wall() } else { 0 };
        let mark = if mark { side.mark() } else { 0 };
        i32::from(wall | mark)
    };
    let (dx, dy) = side.step();
    Move::Toggle(vec![
        Toggle {
            square: from,
            edges: bits(side),
        },
        Toggle {
            square: (from.0 + dx, from.1 + dy),
            edges: bits(side.opposite()),
        },
    ])
}

/// Moves the cursor by half squares, but never to the grid's border.
const fn cursor_near(grid: Grid, (x, y): (i32, i32)) -> (i32, i32) {
    const fn within(v: i32, size: usize) -> i32 {
        let last = 2 * size as i32 - 1;
        if v < 1 {
            1
        } else if v > last {
            last
        } else {
            v
        }
    }
    (within(x, grid.w), within(y, grid.h))
}

/// A click changes the nearest edge of the square it is in.
fn click(
    state: &State,
    ui: &mut Ui,
    ds: &DrawState,
    (x, y): (i32, i32),
    second: bool,
) -> MoveResult<Move> {
    let ts = ds.tilesize;
    // As C divides towards zero, the first column and row reach a square
    // further out.
    let square = ((x - ds.margin()) / ts, (y - ds.margin()) / ts);
    if !state.grid.contains(square) {
        return MoveResult::Unused;
    }
    let (px, py) = ((x - ds.margin()) % ts, (y - ds.margin()) % ts);
    let across = if 2 * px < ts { Side::Left } else { Side::Right };
    let along = if 2 * py < ts { Side::Up } else { Side::Down };
    let side = if px.min(ts - px) < py.min(ts - py) {
        across
    } else {
        along
    };

    let (dx, dy) = side.step();
    ui.cursor = cursor_near(state.grid, (2 * square.0 + 1 + dx, 2 * square.1 + 1 + dy));
    if !state.grid.contains((square.0 + dx, square.1 + dy)) {
        return MoveResult::Unused;
    }
    ui.cursor_visible = false;
    toggle_edge(state, square, side, second).map_or(MoveResult::Unused, MoveResult::Move)
}

/// Enter and Space do what clicks do, if the cursor is on an edge. If it is
/// hidden they show it.
fn select(state: &State, ui: &mut Ui, second: bool) -> MoveResult<Move> {
    if !ui.cursor_visible {
        ui.cursor_visible = true;
        return MoveResult::UiUpdate;
    }
    let (x, y) = ui.cursor;
    let side = match (x % 2 == 0, y % 2 == 0) {
        (true, false) => Side::Left,
        (false, true) => Side::Up,
        // A corner, or the middle of a square.
        _ => return MoveResult::NoEffect,
    };
    toggle_edge(state, (x / 2, y / 2), side, second).map_or(MoveResult::Unused, MoveResult::Move)
}

/// Shows the cursor and moves it, by half squares or by whole ones.
const fn move_cursor(grid: Grid, ui: &mut Ui, side: Side) {
    ui.cursor_visible = true;
    let (dx, dy) = side.step();
    let (x, y) = ui.cursor;
    ui.cursor = if ui.full_grid {
        cursor_near(grid, ((x | 1) + 2 * dx, (y | 1) + 2 * dy))
    } else {
        cursor_near(grid, (x + dx, y + dy))
    };
}

/// Adds or removes the wall, the mark or both on a side of the cursor's
/// square, unless that would leave both there.
fn change_edge(state: &State, ui: &mut Ui, side: Side, wall: bool, mark: bool) -> MoveResult<Move> {
    ui.cursor_visible = true;
    let from = (ui.cursor.0 / 2, ui.cursor.1 / 2);
    let square = state.grid.index(from);
    if state.grid.next(square, side).is_none() {
        return MoveResult::Unused;
    }
    let edges = state.edges[square];
    if edges.has_wall(side) != wall && edges.has_mark(side) != mark {
        return MoveResult::Unused;
    }
    MoveResult::Move(edge_move(from, side, wall, mark))
}

/// How every square looks.
fn looks(state: &State, ui: &Ui, flash: bool) -> Vec<Look> {
    let State {
        grid,
        region,
        clues,
        edges,
        ..
    } = state;
    // The squares not separated by walls, and those joined by marks.
    let mut unwalled = grid.regions(edges, |around, side| !around.has_wall(side));
    let mut joined = grid.regions(edges, Edges::has_mark);

    (0..grid.squares())
        .map(|square| {
            let around = edges[square];
            let clear = ui.clear_complete_regions && unwalled.set_size(square) == *region;
            let walls = around.walls();
            let marks = if clear { 4 - walls } else { around.marks() };
            let clue_error = clues[square]
                .map(u32::from)
                .is_some_and(|clue| walls > clue || clue > 4 - marks);

            let mut errors = 0;
            for side in Side::ALL {
                let Some(next) = grid.next(square, side) else {
                    continue;
                };
                let same_joined = joined.same_set(square, next);
                let same_unwalled = unwalled.same_set(square, next);
                let sizes = |regions: &mut Dsf| (regions.set_size(square), regions.set_size(next));
                let (joined_size, unwalled_size) = (sizes(&mut joined), sizes(&mut unwalled));
                let too_large =
                    !same_joined && (joined_size.0 > *region || joined_size.1 > *region);
                let too_small =
                    !same_unwalled && (unwalled_size.0 < *region || unwalled_size.1 < *region);
                // A wall inside a region: a path without walls, or one of
                // marked edges, goes around it.
                let stray = around.has_wall(side)
                    && (same_joined || (same_unwalled && unwalled_size.0 <= *region));
                if too_large || too_small || stray {
                    errors |= side.wall();
                }
            }

            let at = (
                ui.cursor.0 - 2 * (square % grid.w) as i32,
                ui.cursor.1 - 2 * (square / grid.w) as i32,
            );
            let has_cursor =
                ui.cursor_visible && (0..=2).contains(&at.0) && (0..=2).contains(&at.1);
            Look {
                edges: Edges(around.0 | if clear { Edges::MARKS } else { 0 }),
                errors,
                clue_error,
                flash,
                cursor: has_cursor.then_some(at),
            }
        })
        .collect()
}

// C: palisade.c, draw_tile()
fn draw_square(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    look: Look,
    clue: Option<u8>,
) {
    let (ts, thick) = (ds.tilesize, ds.thickness());
    let (x, y) = (ds.coord(x), ds.coord(y));
    let length = ts - thick;

    dr.clip(x, y, ts + thick, ts + thick);
    let background = if look.flash {
        Col::Flash
    } else {
        Col::Background
    };
    dr.rect(x + thick, y + thick, length, length, background);
    if let Some(clue) = clue {
        dr.text(
            x + ds.centre(),
            y + ds.centre(),
            FontType::Variable,
            ts / 2,
            Align::CENTRE,
            if look.clue_error {
                Col::Error
            } else {
                Col::Clue
            },
            &clue.to_string(),
        );
    }

    for side in Side::ALL {
        let colour = if look.errors & side.wall() != 0 {
            Col::Error
        } else if look.edges.has_wall(side) {
            Col::Wall
        } else if look.edges.has_mark(side) {
            Col::NoWall
        } else {
            Col::Undecided
        };
        let (x, y, w, h) = match side {
            Side::Up => (x + thick, y, length, thick),
            Side::Right => (x + ts, y + thick, thick, length),
            Side::Down => (x + thick, y + ts, length, thick),
            Side::Left => (x, y + thick, thick, length),
        };
        dr.rect(x, y, w, h, colour);
    }
    dr.unclip();
    dr.update(x, y, ts + thick, ts + thick);
}

/// Draws the cursor: an outline, or corners in the middle of a square if it
/// moves by whole squares.
fn draw_cursor(dr: &mut Drawing<'_>, ds: &DrawState, ui: &Ui) {
    let ((cx, cy), (w, h)) = ds.cursor(ui.cursor);
    let (x, y) = (cx - w / 2, cy - h / 2);
    if ui.full_grid && ui.cursor.0 % 2 != 0 && ui.cursor.1 % 2 != 0 {
        corners(dr, (cx, cy), ds.tilesize / 3, ds.thin());
    } else {
        outline(dr, (x, y), (w, h), ds.thin());
    }
    dr.update(x, y, w, h);
}

/// Draws the cursor as an outline whose lines are `thin` pixels wide.
fn outline(dr: &mut Drawing<'_>, (x, y): (i32, i32), (w, h): (i32, i32), thin: i32) {
    if thin == 1 {
        dr.rect_outline(x, y, w, h, Col::Cursor);
        return;
    }
    dr.rect(x, y, w, thin, Col::Cursor);
    dr.rect(x, y + h - thin, w, thin, Col::Cursor);
    dr.rect(x, y, thin, h, Col::Cursor);
    dr.rect(x + w - thin, y, thin, h, Col::Cursor);
}

/// Draws the cursor as the corners of a square of half-size `r`, with lines
/// `thin` pixels wide.
fn corners(dr: &mut Drawing<'_>, (cx, cy): (i32, i32), r: i32, thin: i32) {
    if thin == 1 {
        dr.rect_corners(cx, cy, r, Col::Cursor);
        return;
    }
    let length = r - r / 2 + 1;
    let far = 2 * r + 1;
    let (x, y) = (cx - r, cy - r);
    for top in [true, false] {
        for left in [true, false] {
            let from = |near: bool, size: i32| if near { 0 } else { far - size };
            let (dx, dy) = (from(left, length), from(top, thin));
            dr.rect(x + dx, y + dy, length, thin, Col::Cursor);
            let (dx, dy) = (from(left, thin), from(top, length));
            dr.rect(x + dx, y + dy, thin, length, Col::Cursor);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(text: &str) -> Params {
        let mut p = Palisade::default_params();
        Palisade::decode_params(&mut p, text);
        p
    }

    fn game(p: &str, desc: &str) -> State {
        let p = params(p);
        assert_eq!(Palisade::validate_desc(&p, desc), Ok(()));
        Palisade::new_game(&mut GameCtx::new(), &p, desc)
    }

    fn play(state: &State, text: &str) -> Option<State> {
        let mv = Palisade::decode_move(state, text).ok()?;
        let next = Palisade::execute_move(&mut GameCtx::new(), state, &mv)?;
        let mut encoded = String::new();
        Palisade::encode_move(&mv, &mut encoded);
        assert_eq!(encoded, text);
        Some(next)
    }

    #[test]
    fn generated_puzzles_have_their_solution() {
        for p in ["5x5n5", "8x6n6", "6x1n2", "3x4n4"] {
            let new = Palisade::new_desc(&params(p), &mut RandomState::new(b"palisade"), true);
            let state = game(p, &new.desc);
            let solved = Palisade::solve(&state, &state, None).expect("a solution");
            assert_eq!(
                Palisade::solve(&state, &state, new.aux.as_deref()),
                Ok(solved.clone()),
                "{p}:{}",
                new.desc
            );
            let Move::Solve(walls) = solved else {
                panic!("not a solution");
            };
            let edges: Vec<_> = walls.into_iter().map(Edges).collect();
            assert!(is_solved(state.grid, state.region, &state.clues, &edges));
        }
    }

    #[test]
    fn descriptions_stop_after_the_last_clue() {
        let clues = [vec![None; 27], vec![Some(3)], vec![None; 5]].concat();
        assert_eq!(encode_clues(&clues), "za3");
        assert_eq!(encode_clues(&[None; 3]), "");
        assert_eq!(game("4x2n4", "a3").clues.len(), 8);
        assert!(Palisade::validate_desc(&params("4x2n4"), "h1").is_err());
    }

    #[test]
    fn a_wall_wins_but_a_solution_does_not_flash() {
        let start = game("4x1n2", "");
        let won = play(&start, "F1,0,2F2,0,8").expect("a move");
        assert!(won.completed);
        assert!(Palisade::flash_length(&start, &won, 1, &mut Palisade::new_ui(None)) > 0.0);
        let solved = play(&start, "SMGMG").expect("a solution");
        assert!(solved.completed);
        assert!(Palisade::flash_length(&start, &solved, 1, &mut Palisade::new_ui(None)) <= 0.0);
    }

    #[test]
    fn the_grids_border_cannot_be_changed() {
        let start = game("4x1n2", "");
        for text in ["F0,0,8", "F0,0,1", "F3,0,2"] {
            assert!(play(&start, text).is_none(), "{text}");
        }
        // C allows marks there.
        assert!(play(&start, "F0,0,128").is_some());
    }

    #[test]
    fn damaged_moves_are_refused() {
        let start = game("4x1n2", "");
        for text in [
            "S", "SMGM", "SMGMGM", "SMGMg", "SMGé", "F", "F1,0", "F1,0,", "F4,0,2", "F0,-1,2",
            "F1,0,2x", "x",
        ] {
            assert_eq!(
                Palisade::decode_move(&start, text),
                Err(MoveParseError),
                "{text}"
            );
        }
    }

    #[test]
    fn damaged_aux_data_is_ignored() {
        let state = game("2x1n1", "44");
        let expected = Palisade::solve(&state, &state, None);
        assert!(expected.is_ok());
        for aux in ["S", "S~~", "junk"] {
            assert_eq!(Palisade::solve(&state, &state, Some(aux)), expected);
        }
    }
}
