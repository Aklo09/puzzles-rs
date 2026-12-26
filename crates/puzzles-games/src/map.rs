//! Port of third_party/puzzles-c/map.c (upstream 616da16).
//!
//! Map: colour a map with four colours so that no two regions that touch have
//! the same one. Dragging from a region gives its colour to another; dragging
//! from an uncoloured one takes the colour away. With the right button, the
//! drag puts a mark of that colour on an uncoloured region, or removes it. The
//! keyboard cursor picks a colour up with Enter or Space and drops it with
//! Enter, or as a mark with Space. L shows the regions' numbers.
//!
//! The solver explains itself in a [`SolverLog`], which the game itself keeps
//! quiet.
//!
//! Known C behaviour kept as is:
//! * the cursor shows the marks that were last picked up, also after they were
//!   dropped;
//! * a move read from a file can colour the regions whose colour is given;
//! * the generator looks for a map that needs the difficulty asked for, however
//!   long it takes. Small maps with 9 to about 15 regions hardly ever need more
//!   than Normal, and none that is two squares wide needs more than Easy.
//!
//! Different from C:
//! * above 48 pixels a tile, lines are wider than one pixel;
//! * borders, numbers, the cursor and error marks have colours of their own on
//!   coloured regions (see [`Col`]);
//! * if a given region has another colour after such a move, Solve gives it
//!   the right one. C's assertion fails;
//! * if a damaged save file has an unusable solution as aux data, Solve uses
//!   the solver. C's assertion fails.

mod generator;
mod graph;
mod layout;
mod solver;

use std::fmt::Write as _;
use std::rc::Rc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::{Align, Blitter, Drawing, FontType};
use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::game::{
    Game, GameCtx, GameError, GameFlags, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use layout::{Layout, Quarters, Side};
pub use solver::Solution;

const PREFERRED_TILE_SIZE: i32 = 20;

/// The number of colours.
#[doc(alias = "FOUR")]
const COLOURS: usize = 4;

/// A colour, from 0 to 3.
pub type Colour = u8;

/// The colour of each region, if it has one.
pub type Colouring = Vec<Option<Colour>>;

puzzles_core::palette! {
    /// Map's colours.
    pub enum Col {
        /// Also the regions without a colour.
        Background => Role(Background),
        /// The borders of the map and of regions without a colour.
        Grid => Specific("grid"),
        Colour0 => Series(Pieces, 0),
        Colour1 => Series(Pieces, 1),
        Colour2 => Series(Pieces, 2),
        Colour3 => Series(Pieces, 3),
        /// The mark on the border of two regions with the same colour, which can
        /// be red ones.
        Error => Specific("error"),
        /// The exclamation mark on it.
        #[doc(alias = "COL_ERRTEXT")]
        ErrorText => Specific("error_text"),
        /// The number of a region without a colour. C draws it in `COL_GRID`.
        Number => Role(Ink),
        /// The number of a region with a colour. C draws it in `COL_GRID`.
        ColouredNumber => Specific("coloured_number"),
        /// The outline of the cursor, or of what is dragged, if it has no
        /// colour. C draws it in `COL_GRID`.
        Cursor => Role(Cursor),
        /// The same if it has a colour. C draws it in `COL_GRID`.
        ColouredCursor => Specific("coloured_cursor"),
        /// The borders of regions with a colour, and the outline of the error
        /// marks. C draws them in `COL_GRID`.
        ColouredGrid => Specific("coloured_grid"),
    }
}

impl Col {
    /// The fill for a region or a drag, of a colour or without one.
    const fn fill(colour: Option<Colour>) -> Self {
        match colour {
            None => Self::Background,
            Some(0) => Self::Colour0,
            Some(1) => Self::Colour1,
            Some(2) => Self::Colour2,
            Some(_) => Self::Colour3,
        }
    }

    /// The line beside a region.
    const fn border(is_coloured: bool) -> Self {
        if is_coloured {
            Self::ColouredGrid
        } else {
            Self::Grid
        }
    }
}

/// How hard a puzzle is: the solver techniques it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// Finding regions with one possible colour.
    Easy,
    /// Also pairs of regions that use up two colours between them.
    Normal,
    /// Also chains of regions where one colour forces the next.
    Hard,
    /// Trying colours. C calls it "Unreasonable".
    Recurse,
}

impl Difficulty {
    const ALL: [Self; 4] = [Self::Easy, Self::Normal, Self::Hard, Self::Recurse];
    #[doc(alias = "map_diffnames")]
    const NAMES: &'static [&'static str] = &["Easy", "Normal", "Hard", "Unreasonable"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The letter in parameter strings.
    #[doc(alias = "map_diffchars")]
    const fn letter(self) -> char {
        match self {
            Self::Easy => 'e',
            Self::Normal => 'n',
            Self::Hard => 'h',
            Self::Recurse => 'u',
        }
    }

    /// The next easier one, if there is one.
    const fn easier(self) -> Option<Self> {
        match self {
            Self::Easy => None,
            Self::Normal => Some(Self::Easy),
            Self::Hard => Some(Self::Normal),
            Self::Recurse => Some(Self::Hard),
        }
    }
}

/// The size of the map, and how hard it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Width in squares.
    pub w: i32,
    /// Height in squares.
    pub h: i32,
    /// The number of regions.
    #[doc(alias = "n")]
    pub regions: i32,
    /// What it takes to solve the puzzle.
    #[doc(alias = "diff")]
    pub difficulty: Difficulty,
}

/// A step of a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The steps after this are the solution (`S`).
    Solve,
    /// Gives a region a colour, such as `2:15`, or takes it away, `C:15`. Its
    /// marks go.
    Colour(usize, Option<Colour>),
    /// Adds or removes a mark, such as `p2:15`, or removes all, `pC:15`.
    Mark(usize, Option<Colour>),
}

/// A move: steps separated by semicolons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move(pub Vec<Step>);

/// A set of colours marked on a region, one bit each.
type Marks = u8;

/// The map, and what the player drew on it.
#[derive(Clone, Debug)]
pub struct State {
    layout: Rc<Layout>,
    /// Whether a region's colour is given.
    #[doc(alias = "immutable")]
    given: Rc<[bool]>,
    colouring: Colouring,
    #[doc(alias = "pencil")]
    marks: Vec<Marks>,
    completed: bool,
    #[doc(alias = "cheated")]
    used_solve: bool,
}

impl State {
    /// Whether every region has a colour that none next to it has.
    fn is_solved(&self) -> bool {
        self.colouring.iter().all(Option::is_some)
            && self
                .layout
                .graph
                .pairs()
                .all(|(a, b)| self.colouring[a] != self.colouring[b])
    }

    /// The region at a point in a square, given by its distance from the
    /// square's middle. `None` outside the map.
    #[doc(alias = "region_from_logical_coords")]
    fn region_at(&self, (x, y): (i32, i32), (dx, dy): (i32, i32)) -> Option<usize> {
        let (w, h) = (self.layout.w, self.layout.h);
        let x = usize::try_from(x).ok().filter(|&x| x < w)?;
        let y = usize::try_from(y).ok().filter(|&y| y < h)?;
        let side = match (dx > dy, -dx > dy) {
            (false, false) => Side::Bottom,
            (false, true) => Side::Left,
            (true, false) => Side::Right,
            (true, true) => Side::Top,
        };
        Some(self.layout.squares[y * w + x].at(side))
    }

    #[doc(alias = "region_from_ui_cursor")]
    fn region_at_cursor(&self, ui: &Ui) -> Option<usize> {
        self.region_at(ui.cursor, ui.nudge())
    }

    fn colour_of(&self, region: Option<usize>) -> Option<Colour> {
        region.and_then(|region| self.colouring[region])
    }
}

/// How the map flashes when it is finished.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flash {
    /// The regions swap their colours.
    Cyclic,
    /// One colour after another vanishes.
    EachToWhite,
    /// All colours vanish and come back.
    AllToWhite,
}

impl Flash {
    const ALL: [Self; 3] = [Self::Cyclic, Self::EachToWhite, Self::AllToWhite];

    /// In seconds.
    #[doc(alias = "flash_length")]
    const fn length(self) -> f32 {
        match self {
            Self::EachToWhite => 0.5,
            Self::Cyclic | Self::AllToWhite => 0.3,
        }
    }

    /// The colour that a colour is shown as at a time during the flash.
    fn show(self, colour: Option<Colour>, time: f32) -> Option<Colour> {
        let colour = colour?;
        match self {
            Self::EachToWhite => {
                let frame = (time * COLOURS as f32 / self.length()) as i32;
                (i32::from(colour) != frame).then_some(colour)
            }
            Self::Cyclic | Self::AllToWhite => {
                let frame = 1 + (time * (COLOURS - 1) as f32 / self.length()) as i32;
                if self == Self::Cyclic {
                    Some(((i32::from(colour) + frame) % COLOURS as i32) as Colour)
                } else {
                    (frame % 2 == 0).then_some(colour)
                }
            }
        }
    }
}

/// A colour being dragged, or `None` to take colours away.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drag(Option<Colour>);

/// The drag, the keyboard cursor and the preferences.
#[allow(clippy::struct_excessive_bools, reason = "independent, as C's flags")]
#[derive(Clone, Debug, PartialEq)]
pub struct Ui {
    /// The drag, with the mouse or the cursor.
    #[doc(alias = "drag_colour")]
    drag: Option<Drag>,
    /// The marks being dragged. They stay after the drag, and the cursor shows
    /// them.
    #[doc(alias = "drag_pencil")]
    drag_marks: Marks,
    /// Where the mouse dragged to, in pixels.
    #[doc(alias("dragx", "dragy"))]
    pointer: (i32, i32),
    /// Column and row.
    cursor: (i32, i32),
    cursor_visible: bool,
    /// Whether the cursor moved since it picked something up.
    cursor_moved: bool,
    /// The way it last moved. In a divided square, it is on the far side.
    #[doc(alias = "cur_lastmove")]
    last_key: Option<CursorKey>,
    #[doc(alias = "flash_type")]
    flash: Flash,
    show_numbers: bool,
    #[doc(alias = "large_stipples")]
    large_marks: bool,
}

impl Ui {
    /// How far the cursor is from the middle of its square, in pixels.
    #[doc(alias("EPSILON_X", "EPSILON_Y"))]
    const fn nudge(&self) -> (i32, i32) {
        match self.last_key {
            Some(CursorKey::Up) => (0, -1),
            Some(CursorKey::Down) => (0, 1),
            Some(CursorKey::Left) => (-1, 0),
            Some(CursorKey::Right) => (1, 0),
            _ => (0, 0),
        }
    }
}

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    /// The colours of its top and bottom quarters.
    colours: [Option<Colour>; 2],
    marks: [Marks; 2],
    /// The places of error marks that reach into it, one bit each for the
    /// corners, the middles of the sides and the middle, row by row.
    errors: u16,
    numbers: bool,
}

/// What was last drawn.
#[derive(Debug)]
pub struct DrawState {
    tilesize: i32,
    started: bool,
    /// Per square, or `None` if nothing was.
    looks: Vec<Option<Look>>,
    /// What the cursor or the drag covers.
    covered: Option<Blitter>,
    /// The top left corner of that picture, if there is one.
    dragged: Option<(i32, i32)>,
}

impl DrawState {
    /// The width of lines: one pixel as in C, but wider above 48 pixels a tile.
    const fn line_width(&self) -> i32 {
        (self.tilesize + 47) / 48
    }

    /// The left or top edge in pixels of a column or row. The margin is as wide
    /// as a square.
    const fn coord(&self, x: i32) -> i32 {
        x * self.tilesize + self.tilesize
    }

    /// The column or row a pixel is in; negative or too large outside the map.
    const fn square_at(&self, x: i32) -> i32 {
        x / self.tilesize - 1
    }

    /// The region a pixel is in.
    #[doc(alias = "region_from_coords")]
    fn region_at(&self, state: &State, (x, y): (i32, i32)) -> Option<usize> {
        let square = (self.square_at(x), self.square_at(y));
        let half = self.tilesize / 2;
        let from_middle = (
            x - self.coord(square.0) - half,
            y - self.coord(square.1) - half,
        );
        state.region_at(square, from_middle)
    }
}

/// The Map puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Map;

impl Game for Map {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Map";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::REQUIRE_RBUTTON;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;

    fn default_params() -> Params {
        Params {
            w: 20,
            h: 15,
            regions: 30,
            difficulty: Difficulty::Normal,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (w, h, regions, difficulty) in [
            (20, 15, 30, Difficulty::Easy),
            (20, 15, 30, Difficulty::Normal),
            (20, 15, 30, Difficulty::Hard),
            (20, 15, 30, Difficulty::Recurse),
            (30, 25, 75, Difficulty::Normal),
            (30, 25, 75, Difficulty::Hard),
        ] {
            menu.add_preset(
                format!("{w}x{h}, {regions} regions, {}", difficulty.name()),
                Params {
                    w,
                    h,
                    regions,
                    difficulty,
                },
            );
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let mut rest = s.as_bytes();
        params.w = atoi(rest);
        params.h = params.w;
        rest = skip_digits(rest);
        if let Some(height) = rest.strip_prefix(b"x") {
            params.h = atoi(height);
            rest = skip_digits(height);
        }
        if let Some(regions) = rest.strip_prefix(b"n") {
            params.regions = atoi(regions);
            let is_number = |c: &&u8| **c == b'.' || c.is_ascii_digit();
            rest = &regions[regions.iter().take_while(is_number).count()..];
        } else if params.w > 0
            && params.h > 0
            && let Some(squares) = params.w.checked_mul(params.h)
        {
            params.regions = squares / 8;
        }
        if let [b'd', letter, ..] = rest {
            let mut all = Difficulty::ALL.into_iter();
            if let Some(difficulty) = all.find(|d| d.letter() == char::from(*letter)) {
                params.difficulty = difficulty;
            }
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = format!("{}x{}n{}", params.w, params.h, params.regions);
        if full {
            let _ = write!(s, "d{}", params.difficulty.letter());
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::string("Regions", params.regions.to_string()),
            ConfigItem {
                name: "Difficulty",
                keyword: None,
                value: ConfigValue::Choices {
                    names: Difficulty::NAMES,
                    keywords: None,
                    selected: params.difficulty as usize,
                },
            },
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [w, h, regions, difficulty] = config
            && let (Some(w), Some(h), Some(regions)) = (w.as_str(), h.as_str(), regions.as_str())
            && let Some(&difficulty) = difficulty.selected().and_then(|i| Difficulty::ALL.get(i))
        {
            Ok(Params {
                w: atoi(w.as_bytes()),
                h: atoi(h.as_bytes()),
                regions: atoi(regions.as_bytes()),
                difficulty,
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        let &Params { w, h, regions, .. } = params;
        let error = if w < 2 || h < 2 {
            "Width and height must be at least two"
        } else if w > i32::MAX / 2 / h {
            "Width times height must not be unreasonably large"
        } else if regions < 5 {
            "Must have at least five regions"
        } else if regions > w * h {
            "Too many regions to fit in grid"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let generated = generator::generate(params, rng);
        let mut desc = encode_borders(params.w as usize, &generated.map);
        desc.push(',');
        encode_clues(&generated.clues, &mut desc);

        let colours = (0..).zip(&generated.solution);
        let steps = colours.map(|(region, &colour)| Step::Colour(region, Some(colour)));
        let solution = Move(std::iter::once(Step::Solve).chain(steps).collect());
        let mut aux = String::new();
        Self::encode_move(&solution, &mut aux);
        NewDesc {
            desc,
            aux: Some(aux),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let (borders, clues) = split_desc(desc);
        parse_borders(params, borders)?;
        let Some(clues) = clues else {
            return Err(GameError::new("Expected comma before clue list"));
        };
        let mut regions = 0;
        for c in clues.bytes() {
            regions += match c {
                b'0'..=b'3' => 1,
                b'a'..=b'z' => usize::from(c - b'a') + 1,
                _ => return Err(GameError::new("Unexpected character in clue list")),
            };
        }
        match regions.cmp(&(params.regions as usize)) {
            std::cmp::Ordering::Less => Err(GameError::new("Too little data in clue list")),
            std::cmp::Ordering::Equal => Ok(()),
            std::cmp::Ordering::Greater => Err(GameError::new("Too much data in clue list")),
        }
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let (w, h, n) = (
            params.w as usize,
            params.h as usize,
            params.regions as usize,
        );
        let (borders, clues) = split_desc(desc);
        // Descriptions have passed `validate_desc`.
        let map = parse_borders(params, borders).unwrap_or_else(|_| vec![0; w * h]);
        let mut colouring = Vec::with_capacity(n);
        for c in clues.unwrap_or_default().bytes() {
            match c {
                b'0'..=b'3' => colouring.push(Some(c - b'0')),
                b'a'..=b'z' => colouring.extend((b'a'..=c).map(|_| None)),
                _ => {}
            }
        }
        colouring.resize(n, None);
        State {
            layout: Rc::new(Layout::new(w, n, &map, desc)),
            given: colouring.iter().map(Option::is_some).collect(),
            colouring,
            marks: vec![0; n],
            completed: false,
            used_solve: false,
        }
    }

    fn solve(original: &State, current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        if let Some(mv) = aux.and_then(|aux| Self::decode_move(original, aux).ok()) {
            return Ok(mv);
        }
        let solution = match solve(original, Difficulty::Recurse, &mut SolverLog::quiet()) {
            Solution::Impossible => return Err(GameError::new("Puzzle is inconsistent")),
            Solution::Unknown => {
                return Err(GameError::new(
                    "Unable to find a unique solution for this puzzle",
                ));
            }
            Solution::Unique(solution) => solution,
        };
        let steps = (0..)
            .zip(solution)
            .filter(|&(region, colour)| current.colouring[region] != colour)
            .map(|(region, colour)| Step::Colour(region, colour));
        Ok(Move(std::iter::once(Step::Solve).chain(steps).collect()))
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
            drag: None,
            drag_marks: 0,
            pointer: (-1, -1),
            cursor: (0, 0),
            cursor_visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
            cursor_moved: false,
            last_key: None,
            flash: if std::env::var_os("MAP_ALTERNATIVE_FLASH").is_some() {
                Flash::EachToWhite
            } else {
                Flash::Cyclic
            },
            show_numbers: false,
            large_marks: false,
        }
    }

    fn prefs(ui: &Ui) -> Vec<ConfigItem> {
        vec![
            ConfigItem {
                name: "Victory flash effect",
                keyword: Some("flash-type"),
                value: ConfigValue::Choices {
                    names: &["Cyclic", "Each to white", "All to white"],
                    keywords: Some(&["cyclic", "each-white", "all-white"]),
                    selected: ui.flash as usize,
                },
            },
            ConfigItem {
                name: "Number regions",
                keyword: Some("show-numbers"),
                value: ConfigValue::Bool(ui.show_numbers),
            },
            ConfigItem {
                name: "Display style for stipple marks",
                keyword: Some("stipple-style"),
                value: ConfigValue::Choices {
                    names: &["Small", "Large"],
                    keywords: Some(&["small", "large"]),
                    selected: usize::from(ui.large_marks),
                },
            },
        ]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        if let [flash, numbers, marks] = config {
            if let Some(&flash) = flash.selected().and_then(|i| Flash::ALL.get(i)) {
                ui.flash = flash;
            }
            if let ConfigValue::Bool(show) = numbers.value {
                ui.show_numbers = show;
            }
            if let Some(style) = marks.selected() {
                ui.large_marks = style != 0;
            }
        }
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        let ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) = button.kind else {
            return None;
        };
        if !ui.cursor_visible || !button.mods.is_empty() {
            return None;
        }
        let Some(Drag(colour)) = ui.drag else {
            return Some("Pick");
        };
        let region = state.region_at_cursor(ui)?;
        let has_marks = ui.drag_marks != 0;
        Some(if state.given[region] {
            "Cancel"
        } else if !ui.cursor_moved {
            if has_marks { "Cancel" } else { "Clear" }
        } else if key == CursorKey::Select2 && state.colouring[region].is_some() {
            "Cancel"
        } else if has_marks || (key == CursorKey::Select2 && colour.is_some()) {
            "Stipple"
        } else if colour.is_some() {
            "Fill"
        } else {
            "Clear"
        })
    }

    fn interpret_move(
        state: &State,
        ui: &mut Ui,
        ds: &DrawState,
        x: i32,
        y: i32,
        button: Button,
    ) -> MoveResult<Move> {
        if !button.mods.is_empty() {
            return MoveResult::Unused;
        }
        match button.kind {
            ButtonKind::Key('l' | 'L') => {
                ui.show_numbers = !ui.show_numbers;
                MoveResult::UiUpdate
            }
            ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) => {
                if !ui.cursor_visible {
                    ui.cursor_visible = true;
                    return MoveResult::UiUpdate;
                }
                let region = state.region_at_cursor(ui);
                let Some(Drag(colour)) = ui.drag.take() else {
                    pick_up(state, ui, region);
                    ui.cursor_moved = false;
                    return MoveResult::UiUpdate;
                };
                // Dropped where it was picked up, it takes the colour away.
                let colour = colour.filter(|_| ui.cursor_moved);
                drop_drag(
                    state,
                    colour,
                    ui.drag_marks,
                    region,
                    key == CursorKey::Select2,
                )
            }
            ButtonKind::Cursor(key) => {
                let (w, h) = (state.layout.w as i32, state.layout.h as i32);
                let (x, y) = (&mut ui.cursor.0, &mut ui.cursor.1);
                let _: MoveResult<Move> = move_cursor(button, x, y, w, h, false, None);
                ui.cursor_visible = true;
                ui.cursor_moved = true;
                ui.last_key = Some(key);
                MoveResult::UiUpdate
            }
            ButtonKind::Mouse(button @ (MouseButton::Left | MouseButton::Right), action) => {
                match action {
                    MouseAction::Press => {
                        pick_up(state, ui, ds.region_at(state, (x, y)));
                        ui.pointer = (x, y);
                        ui.cursor_visible = false;
                        MoveResult::UiUpdate
                    }
                    MouseAction::Drag if ui.drag.is_some() => {
                        ui.pointer = (x, y);
                        MoveResult::UiUpdate
                    }
                    MouseAction::Release if let Some(Drag(colour)) = ui.drag.take() => {
                        let region = ds.region_at(state, (x, y));
                        let as_mark = button == MouseButton::Right;
                        drop_drag(state, colour, ui.drag_marks, region, as_mark)
                    }
                    MouseAction::Drag | MouseAction::Release => MoveResult::Unused,
                }
            }
            _ => MoveResult::Unused,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        for step in &mv.0 {
            match *step {
                Step::Solve => state.used_solve = true,
                Step::Colour(region, colour) => {
                    *state.colouring.get_mut(region)? = colour;
                    state.marks[region] = 0;
                }
                Step::Mark(region, colour) => {
                    if state.colouring.get(region)?.is_some() {
                        return None;
                    }
                    match colour {
                        Some(colour) => state.marks[region] ^= 1 << colour,
                        None => state.marks[region] = 0,
                    }
                }
            }
        }
        state.completed = state.completed || state.is_solved();
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        let mut separator = "";
        for step in &mv.0 {
            out.push_str(separator);
            separator = ";";
            let (prefix, region, colour) = match *step {
                Step::Solve => {
                    out.push('S');
                    continue;
                }
                Step::Colour(region, colour) => ("", region, colour),
                Step::Mark(region, colour) => ("p", region, colour),
            };
            let colour = colour.map_or('C', |colour| char::from(b'0' + colour));
            let _ = write!(out, "{prefix}{colour}:{region}");
        }
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        let mut steps = Vec::new();
        let mut rest = text.as_bytes();
        while !rest.is_empty() {
            let step;
            (step, rest) = scan_step(rest, state.colouring.len()).ok_or(MoveParseError)?;
            steps.push(step);
            if !rest.is_empty() {
                rest = rest.strip_prefix(b";").ok_or(MoveParseError)?;
            }
        }
        Ok(Move(steps))
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let pixels = |squares: i32| {
            squares
                .saturating_add(2)
                .saturating_mul(tilesize)
                .saturating_add(1)
        };
        (pixels(params.w), pixels(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState {
            tilesize: PREFERRED_TILE_SIZE,
            started: false,
            looks: vec![None; state.layout.squares.len()],
            covered: None,
            dragged: None,
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
        ds.covered = Some(Blitter::new(tilesize + 3, tilesize + 3));
    }

    // C: map.c, game_redraw()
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
        let ts = ds.tilesize;
        let (w, h) = (state.layout.w as i32, state.layout.h as i32);
        if let (Some((x, y)), Some(covered)) = (ds.dragged.take(), &ds.covered) {
            dr.blitter_load(covered, x, y);
            dr.update(x, y, ts + 3, ts + 3);
        }
        if !ds.started {
            let line = ds.line_width();
            let (width, height) = (w * ts + line, h * ts + line);
            dr.rect(ds.coord(0), ds.coord(0), width, height, Col::Grid);
            dr.update(ds.coord(0), ds.coord(0), width, height);
            ds.started = true;
        }

        let flash = (flash_time != 0.0).then_some(flash_time);
        for (square, look) in looks(state, ui, flash).into_iter().enumerate() {
            if ds.looks[square] != Some(look) {
                draw_square(dr, ds, &state.layout, square, look, ui.large_marks);
                ds.looks[square] = Some(look);
            }
        }

        if (ui.drag.is_some() || ui.cursor_visible)
            && let Some(covered) = &ds.covered
        {
            let (x, y) = if ui.cursor_visible {
                let (dx, dy) = ui.nudge();
                (
                    ds.coord(ui.cursor.0) + ts / 2 + dx,
                    ds.coord(ui.cursor.1) + ts / 2 + dy,
                )
            } else {
                ui.pointer
            };
            let corner = (x - ts / 2 - 2, y - ts / 2 - 2);
            dr.blitter_save(covered, corner.0, corner.1);
            ds.dragged = Some(corner);
            draw_drag(dr, ds, state, ui, (x, y));
            dr.update(corner.0, corner.1, ts + 3, ts + 3);
        }
    }

    fn flash_length(old: &State, new: &State, _dir: i32, ui: &mut Ui) -> f32 {
        if !old.completed && new.completed && !old.used_solve && !new.used_solve {
            ui.flash.length()
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        ui.cursor_visible.then(|| Rect {
            x: ds.coord(ui.cursor.0),
            y: ds.coord(ui.cursor.1),
            w: ds.tilesize,
            h: ds.tilesize,
        })
    }
}

/// Solves a puzzle from its given colours, with what a difficulty allows.
///
/// The log gets the text of C's `mapsolver -v`.
#[must_use]
pub fn solve(state: &State, difficulty: Difficulty, log: &mut SolverLog) -> Solution {
    let given = state.given.iter().zip(&state.colouring);
    let clues = given
        .map(|(&given, &colour)| colour.filter(|_| given))
        .collect();
    solver::solve(&state.layout.graph, &clues, Some(difficulty), log)
}

/// Starts a drag from a region, or from outside the map, which has no colour.
fn pick_up(state: &State, ui: &mut Ui, region: Option<usize>) {
    let colour = state.colour_of(region);
    ui.drag = Some(Drag(colour));
    ui.drag_marks = match (region, colour) {
        (Some(region), None) => state.marks[region],
        _ => 0,
    };
}

/// The move that ends a drag of a colour or of marks in a region. Without one,
/// only the drag has ended.
fn drop_drag(
    state: &State,
    colour: Option<Colour>,
    marks: Marks,
    region: Option<usize>,
    as_mark: bool,
) -> MoveResult<Move> {
    let Some(region) = region.filter(|&region| !state.given[region]) else {
        return MoveResult::UiUpdate;
    };
    let (old_colour, old_marks) = (state.colouring[region], state.marks[region]);
    if (old_colour, old_marks) == (colour, marks) {
        return MoveResult::UiUpdate;
    }
    let (colour, marks) = match colour {
        _ if as_mark && old_colour.is_some() => return MoveResult::UiUpdate,
        Some(colour) if as_mark => (None, old_marks ^ (1 << colour)),
        _ => (colour, marks),
    };

    let mut steps = Vec::new();
    let mut left = old_marks;
    if colour != old_colour {
        steps.push(Step::Colour(region, colour));
        if colour.is_some() {
            left = 0;
        }
    }
    for mark in 0..COLOURS as Colour {
        if (left ^ marks) & (1 << mark) != 0 {
            steps.push(Step::Mark(region, Some(mark)));
        }
    }
    MoveResult::Move(Move(steps))
}

/// Reads one step of a move and returns what follows.
fn scan_step(text: &[u8], regions: usize) -> Option<(Step, &[u8])> {
    let (is_mark, text) = match text.strip_prefix(b"p") {
        Some(rest) => (true, rest),
        None => (false, text),
    };
    let (&kind, rest) = text.split_first()?;
    let colour = match kind {
        // As in C, also after a `p`.
        b'S' => return Some((Step::Solve, rest)),
        b'C' => None,
        b'0'..=b'3' => Some(kind - b'0'),
        _ => return None,
    };
    let (region, rest) = scan_int(rest.strip_prefix(b":")?)?;
    let region = usize::try_from(region).ok().filter(|&r| r < regions)?;
    let step = if is_mark {
        Step::Mark(region, colour)
    } else {
        Step::Colour(region, colour)
    };
    Some((step, rest))
}

/// The borders and the clues of a description.
fn split_desc(desc: &str) -> (&str, Option<&str>) {
    match desc.split_once(',') {
        Some((borders, clues)) => (borders, Some(clues)),
        None => (desc, None),
    }
}

/// The pairs of squares between which there can be a border, in the order of
/// descriptions: those above each other row by row, then those side by side
/// column by column.
fn edges(w: usize, h: usize) -> impl Iterator<Item = (usize, usize)> {
    let above = (0..w * (h - 1)).map(move |square| (square, square + w));
    let beside = (0..w - 1).flat_map(move |x| (0..h).map(move |y| (y * w + x, y * w + x + 1)));
    above.chain(beside)
}

/// Writes the borders as runs of edges with and without one, in turns. Letters
/// from `a` to `y` are runs from 1 to 25, and `z` is 25 edges of a run that goes
/// on. The first run has no borders and is one edge longer than it should be, so
/// that it is never empty.
fn encode_borders(w: usize, map: &[usize]) -> String {
    let mut out = String::new();
    let mut run = 1;
    let mut last = false;
    for (a, b) in edges(w, map.len() / w) {
        let border = map[a] != map[b];
        if border != last {
            out.push(char::from(b'a' - 1 + run));
            run = 1;
            last = border;
            continue;
        }
        if run == 25 {
            out.push('z');
            run = 0;
        }
        run += 1;
    }
    out.push(char::from(b'a' - 1 + run));
    out
}

/// Reads the borders: the region of each square, row by row. Regions are
/// numbered in the order of their first squares.
#[doc(alias = "parse_edge_list")]
fn parse_borders(params: &Params, text: &str) -> Result<Vec<usize>, GameError> {
    let (w, h) = (params.w as usize, params.h as usize);
    let squares = w * h;
    let all_edges = 2 * squares - w - h;
    let run_length = |c: u8| match c {
        b'z' => 25,
        _ => usize::from(c - b'a') + 1,
    };

    // Before anything is allocated, as the size can be huge.
    let mut length = 0;
    for c in text.bytes() {
        if !c.is_ascii_lowercase() {
            return Err(GameError::new("Unexpected character in edge list"));
        }
        length += run_length(c);
        if length > all_edges + 1 {
            return Err(GameError::new("Too much data in edge list"));
        }
    }
    if length < all_edges + 1 {
        return Err(GameError::new("Too little data in edge list"));
    }

    let mut border = false;
    let borders = text.bytes().flat_map(|c| {
        let run = std::iter::repeat_n(border, run_length(c));
        border ^= c != b'z';
        run
    });
    let mut joined = Dsf::new(squares);
    for ((a, b), border) in edges(w, h).zip(borders.skip(1)) {
        if !border {
            joined.union(a, b);
        }
    }

    let mut numbers = vec![None; squares];
    let mut regions = 0;
    let map = (0..squares)
        .map(|square| {
            *numbers[joined.find(square)].get_or_insert_with(|| {
                regions += 1;
                regions - 1
            })
        })
        .collect();
    if regions == params.regions as usize {
        Ok(map)
    } else {
        Err(GameError::new(
            "Edge list defines the wrong number of regions",
        ))
    }
}

/// Writes the given colours, with letters from `a` to `z` for up to 26 regions
/// without one.
fn encode_clues(clues: &Colouring, out: &mut String) {
    let mut run = 0;
    let end_run = |run: &mut u8, out: &mut String| {
        if *run > 0 {
            out.push(char::from(b'a' - 1 + *run));
            *run = 0;
        }
    };
    for clue in clues {
        if let Some(colour) = clue {
            end_run(&mut run, out);
            out.push(char::from(b'0' + colour));
        } else {
            if run == 26 {
                end_run(&mut run, out);
            }
            run += 1;
        }
    }
    end_run(&mut run, out);
}

/// How every square looks.
fn looks(state: &State, ui: &Ui, flash: Option<f32>) -> Vec<Look> {
    let show = |region: usize| {
        let colour = state.colouring[region];
        flash.map_or(colour, |time| ui.flash.show(colour, time))
    };
    let marks = |region: usize| match state.colouring[region] {
        Some(_) => 0,
        None => state.marks[region],
    };
    let halves = |quarters: &Quarters| [quarters.at(Side::Top), quarters.at(Side::Bottom)];
    let mut looks: Vec<_> = state
        .layout
        .squares
        .iter()
        .map(|quarters| Look {
            colours: halves(quarters).map(show),
            marks: halves(quarters).map(marks),
            errors: 0,
            numbers: ui.show_numbers,
        })
        .collect();

    for ((a, b), point) in state.layout.graph.pairs().zip(&state.layout.borders) {
        let (Some(colour), Some((x, y))) = (state.colouring[a], *point) else {
            continue;
        };
        if state.colouring[b] != Some(colour) {
            continue;
        }
        // The mark reaches into every square around its point: one if that is
        // in the middle of a square, up to four if it is on a corner.
        let around = |v: i32| {
            let (square, half) = (v / 2, v % 2);
            let before = (half == 0).then_some((square - 1, 2));
            std::iter::once((square, half)).chain(before)
        };
        for (row, half_y) in around(y) {
            for (column, half_x) in around(x) {
                let square = row as usize * state.layout.w + column as usize;
                looks[square].errors |= 1 << (half_y * 3 + half_x);
            }
        }
    }
    looks
}

// C: map.c, draw_square()
fn draw_square(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    layout: &Layout,
    square: usize,
    look: Look,
    large_marks: bool,
) {
    let ts = ds.tilesize;
    let (column, row) = (square % layout.w, square / layout.w);
    let (x, y) = (ds.coord(column as i32), ds.coord(row as i32));
    let quarters = &layout.squares[square];
    let [top, bottom] = look.colours;
    let top_left = quarters.at(Side::Left) == quarters.at(Side::Top);

    dr.clip(x, y, ts, ts);
    dr.rect(x, y, ts, ts, Col::fill(top));
    if quarters.is_divided() {
        let is_coloured = top.is_some() && bottom.is_some();
        draw_diagonal(
            dr,
            (x, y),
            (ts, ds.line_width()),
            top_left,
            Col::fill(bottom),
            Col::border(is_coloured),
        );
    }
    draw_marks(dr, (x, y), ts, quarters, look.marks, large_marks);
    draw_borders(dr, ds, (x, y), layout, square, top.is_some());

    for place in 0..9 {
        if look.errors & (1 << place) != 0 {
            let (half_x, half_y) = (place % 3, place / 3);
            draw_error(dr, ds, (x + ts * half_x / 2, y + ts * half_y / 2));
        }
    }

    if look.numbers {
        let halves = [quarters.at(Side::Top), quarters.at(Side::Bottom)];
        let count = if quarters.is_divided() { 2 } else { 1 };
        for (region, colour) in halves.into_iter().zip(look.colours).take(count) {
            let Some((point_x, point_y)) = layout.centres[region] else {
                continue;
            };
            let half_x = point_x - 2 * column as i32;
            let half_y = point_y - 2 * row as i32;
            if (0..=2).contains(&half_x) && (0..=2).contains(&half_y) {
                dr.text(
                    x + ts * half_x / 2,
                    y + ts * half_y / 2,
                    FontType::Variable,
                    3 * ts / 5,
                    Align::CENTRE,
                    if colour.is_some() {
                        Col::ColouredNumber
                    } else {
                        Col::Number
                    },
                    &region.to_string(),
                );
            }
        }
    }
    dr.unclip();
    dr.update(x, y, ts, ts);
}

/// Draws the colours marked in the top and the bottom half of a square: up to
/// four dots, each with a place of its own.
fn draw_marks(
    dr: &mut Drawing<'_>,
    (x, y): (i32, i32),
    ts: i32,
    quarters: &Quarters,
    marks: [Marks; 2],
    large: bool,
) {
    let top = quarters.at(Side::Top);
    // Column and row of each colour's dot, and the quarter it is in.
    let places = [
        (1, 0, Side::Top),
        (3, 1, Side::Right),
        (0, 2, Side::Left),
        (2, 3, Side::Bottom),
    ];
    for (colour, (column, row, side)) in (0..).zip(places) {
        let half = usize::from(quarters.at(side) != top);
        if marks[half] & (1 << colour) != 0 {
            dr.circle(
                x + (column + 1) * ts / 5,
                y + (row + 1) * ts / 5,
                if large { ts / 4 } else { ts / 7 },
                Some(Col::fill(Some(colour))),
                Col::fill(Some(colour)),
            );
        }
    }
}

/// Draws the lower half of a divided square and the diagonal above it, which
/// goes down from the upper left corner, or up from the lower left one.
fn draw_diagonal(
    dr: &mut Drawing<'_>,
    (x, y): (i32, i32),
    (ts, line): (i32, i32),
    goes_up: bool,
    fill: Col,
    border: Col,
) {
    // The other borders are on the left and upper edges of squares, and the
    // diagonal's ends are in their middle. That moves a rising one down, and
    // the fill has to follow. A falling one only moves along itself.
    let shift = if goes_up { line / 2 } else { 0 };
    let (left, right) = (x - 1 + shift, x + ts + 1 + shift);
    let (upper, lower) = (y - 1 + shift, y + ts + 1 + shift);
    let corner = if goes_up { right } else { left };
    let points = [(left, lower), (corner, upper), (right, lower)];
    if line == 1 {
        dr.polygon(&points, Some(fill), border);
        return;
    }
    dr.polygon(&points, Some(fill), fill);
    let half = line as f32 / 2.0;
    let (left, right) = (x as f32 + half, (x + ts) as f32 + half);
    let (upper, lower) = (y as f32 + half, (y + ts) as f32 + half);
    let (start, end) = if goes_up {
        (lower, upper)
    } else {
        (upper, lower)
    };
    dr.thick_line(line as f32, left, start, right, end, border);
}

/// Draws the borders on the left and upper edges of a square, and in its
/// corner.
fn draw_borders(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    layout: &Layout,
    square: usize,
    is_coloured: bool,
) {
    let (ts, line) = (ds.tilesize, ds.line_width());
    let quarters = &layout.squares[square];
    let left = (!square.is_multiple_of(layout.w)).then(|| &layout.squares[square - 1]);
    let above = square
        .checked_sub(layout.w)
        .map(|above| &layout.squares[above]);
    // The map's own border has one colour all around.
    let border = |next: Option<&Quarters>| Col::border(is_coloured && next.is_some());
    if left.is_none_or(|left| left.at(Side::Right) != quarters.at(Side::Left)) {
        dr.rect(x, y, line, ts, border(left));
    }
    if above.is_none_or(|above| above.at(Side::Bottom) != quarters.at(Side::Top)) {
        dr.rect(x, y, ts, line, border(above));
    }
    let corner = left
        .and(above)
        .map(|_| &layout.squares[square - layout.w - 1]);
    if corner.is_none_or(|corner| {
        corner.at(Side::Right) != quarters.at(Side::Top)
            || corner.at(Side::Bottom) != quarters.at(Side::Left)
    }) {
        dr.rect(x, y, line, line, border(corner));
    }
}

/// Draws an error mark: a diamond with an exclamation mark.
fn draw_error(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32)) {
    let (ts, line) = (ds.tilesize, ds.line_width());
    let r = ts * 2 / 5;
    let diamond = |r: i32| [(x - r, y), (x, y - r), (x + r, y), (x, y + r)];
    if line == 1 {
        dr.polygon(&diamond(r), Some(Col::Error), Col::ColouredGrid);
    } else {
        dr.polygon(&diamond(r), Some(Col::ColouredGrid), Col::ColouredGrid);
        // Its sides are diagonal, so that the tips are farther apart.
        dr.polygon(&diamond(r - line * 3 / 2), Some(Col::Error), Col::Error);
    }

    // As text it would look off-centre.
    let half_w = ts / 16;
    let half_h = r - (half_w * 2 + 2);
    let width = half_w * 2 + 1;
    let height = half_h * 2 + 1 - half_w * 3;
    dr.rect(x - half_w, y - half_h, width, height, Col::ErrorText);
    let dot = y + half_h - half_w * 2 + 1;
    dr.rect(x - half_w, dot, width, half_w * 2, Col::ErrorText);
}

/// Draws the cursor, or the colour and the marks being dragged.
fn draw_drag(dr: &mut Drawing<'_>, ds: &DrawState, state: &State, ui: &Ui, (x, y): (i32, i32)) {
    let (ts, line) = (ds.tilesize, ds.line_width());
    let (colour, radius) = match ui.drag {
        Some(Drag(colour)) => (colour, ts / 2),
        None => (state.colour_of(state.region_at_cursor(ui)), ts / 4),
    };
    let fill = Col::fill(colour);
    let outline = if colour.is_some() {
        Col::ColouredCursor
    } else {
        Col::Cursor
    };
    if line == 1 {
        dr.circle(x, y, radius, Some(fill), outline);
    } else {
        dr.circle(x, y, radius, Some(outline), outline);
        dr.circle(x, y, radius - line, Some(fill), fill);
    }
    for mark in 0..COLOURS as Colour {
        if ui.drag_marks & (1 << mark) != 0 {
            let place = i32::from(mark);
            dr.circle(
                x + ((place * 4 + 2) % 10 - 3) * ts / 10,
                y + (place * 2 - 3) * ts / 10,
                ts / 8,
                Some(Col::fill(Some(mark))),
                Col::fill(Some(mark)),
            );
        }
    }
}
