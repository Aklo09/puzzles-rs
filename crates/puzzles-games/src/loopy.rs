//! Port of third_party/puzzles-c/loopy.c (upstream 616da16).
//!
//! Loopy (Nikoli's Slitherlink): draw one closed loop along the edges of a grid. A number
//! in a face says how many of its edges are in the loop. The grid can have squares or one
//! of 17 other tilings, such as hexagons, Penrose tiles or hats.
//!
//! A left click on an edge draws a line, and a right click marks that there is none. The
//! same click again takes that back. With the preference "Auto-follow", a click also
//! changes the edges after it, as long as there is only one way to go on. There are no keys.
//!
//! Known C behaviour kept as is:
//! * a solved game stays solved, also when lines change;
//! * Solve on a puzzle without a unique solution draws the lines that the solver found, or
//!   one of the solutions;
//! * for sizes with very few faces, there may be no puzzle of a difficulty. The generator
//!   doesn't end then.
//!
//! Different from C:
//! * lines, dots and clues have colours of their own (see [`Col`]);
//! * the smallest Penrose grids can come out without any tile, and C aborts. The generator
//!   tries again here, and [`Game::validate_params`] refuses sizes where that never helps;
//! * on a puzzle without a solution, Solve draws some lines where C aborts.

mod board;
mod drawing;
mod generator;
mod solver;

use std::cmp::Ordering;
use std::fmt::Write as _;
use std::rc::Rc;

use board::Puzzle;
use puzzles_core::button::{Button, ButtonKind, Modifiers, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::Drawing;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameFlags, GameStatus, MoveParseError, MoveResult, NewDesc,
};
use puzzles_core::grid::{DotId, EdgeId, Grid, Tiling};
use puzzles_core::misc::env_bool;
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

pub use board::Line;
pub use drawing::DrawState;
pub use solver::Outcome;

const PREFERRED_TILE_SIZE: i32 = 32;
/// In seconds.
const FLASH_TIME: f32 = 0.5;

puzzles_core::palette! {
    /// Loopy's colours.
    pub enum Col {
        Background => Role(Background),
        /// Edges in the loop. C draws them, the clues and the dots in `COL_FOREGROUND`.
        #[doc(alias = "COL_FOREGROUND")]
        Line => Role(Ink),
        /// Edges that aren't decided.
        #[doc(alias = "COL_LINEUNKNOWN")]
        UnknownLine => Specific("unknown_line"),
        /// The loop in some frames of the flash.
        #[doc(alias = "COL_HIGHLIGHT")]
        Flash => Specific("flash"),
        /// Wrong lines and clues.
        #[doc(alias = "COL_MISTAKE")]
        Error => Role(Error),
        /// Clues with all their edges decided, and right.
        #[doc(alias = "COL_SATISFIED")]
        ClueDone => Role(Done),
        /// Edges that aren't in the loop.
        #[doc(alias = "COL_FAINT")]
        NoLine => Specific("no_line"),
        Clue => Role(Clue),
        /// Where edges meet.
        Dot => Role(Ink),
    }
}

/// How hard a puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// It takes the clues and dots themselves, and not closing a loop too early.
    Easy,
    /// It also takes remembering things about two edges next to each other.
    Normal,
    /// These go from one face or dot to others.
    Tricky,
    /// It also takes finding edges that must be the same or opposite.
    Hard,
}

impl Difficulty {
    const ALL: [Self; 4] = [Self::Easy, Self::Normal, Self::Tricky, Self::Hard];
    #[doc(alias = "diffnames")]
    const NAMES: &'static [&'static str] = &["Easy", "Normal", "Tricky", "Hard"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The letter in parameter strings.
    #[doc(alias = "diffchars")]
    const fn letter(self) -> char {
        match self {
            Self::Easy => 'e',
            Self::Normal => 'n',
            Self::Tricky => 't',
            Self::Hard => 'h',
        }
    }

    fn easier(self) -> Option<Self> {
        let index = (self as usize).checked_sub(1)?;
        Self::ALL.get(index).copied()
    }
}

/// A kind of grid that the player can choose.
#[derive(Clone, Debug)]
struct GridType {
    tiling: Tiling,
    /// The least width and height.
    #[doc(alias = "amin")]
    least: i32,
    /// The least that one of the two must have.
    #[doc(alias = "omin")]
    least_of_one: i32,
    too_small: GameError,
    both_too_small: GameError,
}

macro_rules! grid_types {
    ($($name:literal, $tiling:ident, $least:literal, $least_of_one:literal;)*) => {
        /// Their positions are in parameter strings, so new ones can only go at the end.
        #[doc(alias = "GRIDLIST")]
        const GRID_TYPES: &[GridType] = &[$(GridType {
            tiling: Tiling::$tiling,
            least: $least,
            least_of_one: $least_of_one,
            too_small: GameError::new(concat!(
                "Width and height for this grid type must both be at least ",
                $least
            )),
            both_too_small: GameError::new(concat!(
                "At least one of width and height for this grid type must be at least ",
                $least_of_one
            )),
        }),*];
        const GRID_NAMES: &[&str] = &[$($name),*];
    };
}

grid_types! {
    "Squares", Square, 3, 3;
    "Triangular", Triangular, 3, 3;
    "Honeycomb", Honeycomb, 3, 3;
    "Snub-Square", SnubSquare, 3, 3;
    "Cairo", Cairo, 3, 4;
    "Great-Hexagonal", GreatHexagonal, 3, 3;
    "Octagonal", Octagonal, 3, 3;
    "Kites", Kites, 3, 3;
    "Floret", Floret, 1, 2;
    "Dodecagonal", Dodecagonal, 2, 2;
    "Great-Dodecagonal", GreatDodecagonal, 2, 2;
    "Penrose (kite/dart)", PenroseP2, 3, 3;
    "Penrose (rhombs)", PenroseP3, 3, 3;
    "Great-Great-Dodecagonal", GreatGreatDodecagonal, 2, 2;
    "Kagome", Kagome, 3, 3;
    "Compass-Dodecagonal", CompassDodecagonal, 2, 2;
    "Hats", Hats, 6, 6;
    "Spectres", Spectres, 6, 6;
}

/// The size and kind of the grid, and how hard puzzles are.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Columns. What that means depends on the grid.
    pub w: i32,
    /// Rows.
    pub h: i32,
    /// How hard the puzzle is.
    pub difficulty: Difficulty,
    /// The position in the list of grids, from 0 for squares. A parameter string can have
    /// one that isn't there, which [`Game::validate_params`] refuses.
    #[doc(alias = "type")]
    pub grid_type: i32,
}

impl Params {
    fn grid_type(&self) -> Option<&'static GridType> {
        GRID_TYPES.get(usize::try_from(self.grid_type).ok()?)
    }

    /// Makes the grid for a description of it.
    ///
    /// It has at least one face.
    #[doc(alias = "loopy_generate_grid")]
    fn grid(&self, desc: Option<&str>) -> Result<Grid, GameError> {
        let grid_type = self.grid_type().ok_or(NO_GRID_TYPE)?;
        let grid = Grid::new(grid_type.tiling, self.w, self.h, desc)?;
        if grid.faces().is_empty() {
            return Err(GameError::new("No tile fits into this grid"));
        }
        Ok(grid)
    }

    /// Makes a random grid, and its description if it needs one.
    fn new_grid(&self, rng: &mut RandomState) -> Result<(Option<String>, Grid), GameError> {
        let tiling = self.grid_type().ok_or(NO_GRID_TYPE)?.tiling;
        loop {
            let desc = tiling.new_desc(self.w, self.h, rng)?;
            let grid = Grid::new(tiling, self.w, self.h, desc.as_deref())?;
            if !grid.faces().is_empty() {
                return Ok((desc, grid));
            }
        }
    }
}

const NO_GRID_TYPE: GameError = GameError::new("Illegal grid type");

/// A position.
#[derive(Clone, Debug)]
pub struct State {
    puzzle: Rc<Puzzle>,
    lines: Vec<Line>,
    /// The edges that are shown as mistakes.
    #[doc(alias = "line_errors")]
    wrong: Vec<bool>,
    /// The lines are one loop and nothing else.
    #[doc(alias = "exactly_one_loop")]
    is_one_loop: bool,
    /// The puzzle was solved, now or before.
    #[doc(alias = "solved")]
    completed: bool,
    /// The player used Solve.
    #[doc(alias = "cheated")]
    used_solve: bool,
}

/// Solves a puzzle with the deductions of a difficulty, whatever lines are there already.
///
/// Returns how that ended, and the position with the lines that were found.
#[doc(alias = "solve_game_rec")]
#[must_use]
pub fn solve(state: &State, difficulty: Difficulty) -> (Outcome, State) {
    let (outcome, lines) = solver::solve(&state.puzzle, difficulty);
    let mut state = state.clone();
    state.lines = lines;
    (outcome, state)
}

/// Which edges a click changes too, which is a preference.
#[doc(alias = "autofollow")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Follow {
    #[doc(alias = "AF_OFF")]
    Off,
    /// Those after it, until there is more than one way in the grid.
    #[doc(alias = "AF_FIXED")]
    Fixed,
    /// The same, but edges that are marked to have no line aren't a way.
    #[doc(alias = "AF_ADAPTIVE")]
    Adaptive,
}

impl Follow {
    const ALL: [Self; 3] = [Self::Off, Self::Fixed, Self::Adaptive];
    const KEYWORDS: &'static [&'static str] = &["off", "fixed", "adaptive"];
}

/// The preferences.
#[derive(Clone, Debug)]
pub struct Ui {
    /// Edges that aren't in the loop are still shown, faintly.
    #[doc(alias = "draw_faint_lines")]
    shows_no_lines: bool,
    follow: Follow,
}

/// A move: edges, and what they become.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    /// It is the solver's (`S`).
    pub is_solve: bool,
    /// In order, such as `12y` for [`Line::Yes`], with `n` for no and `u` for unknown.
    pub changes: Vec<(EdgeId, Line)>,
}

/// Divides a description into the grid's, if there is one, and the clues.
#[doc(alias = "extract_grid_desc")]
fn split_desc(desc: &str) -> (Option<&str>, &str) {
    match desc.split_once('_') {
        Some((grid, clues)) => (Some(grid), clues),
        None => (None, desc),
    }
}

/// Reads the clues of a description.
fn parse_clues(faces: usize, desc: &str) -> Result<Vec<Option<u8>>, GameError> {
    let mut clues = Vec::new();
    let mut count = 0;
    for c in desc.bytes() {
        let (clue, length) = match c {
            b'0'..=b'9' => (Some(c - b'0'), 1),
            b'A'..=b'Z' => (Some(c - b'A' + 10), 1),
            // C takes the signs after `z` too.
            b'a'..=0x7f => (None, usize::from(c - b'a') + 1),
            _ => return Err(GameError::new("Unknown character in description")),
        };
        count += length;
        if count <= faces {
            clues.extend(std::iter::repeat_n(clue, length));
        }
    }
    match count.cmp(&faces) {
        Ordering::Less => Err(GameError::new("Description too short for board size")),
        Ordering::Greater => Err(GameError::new("Description too long for board size")),
        Ordering::Equal => Ok(clues),
    }
}

/// Writes clues, with `a` to `z` for 1 to 26 faces without one.
#[doc(alias = "state_to_text")]
fn encode_clues(clues: &[Option<u8>]) -> String {
    let mut desc = String::new();
    for run in clues.chunk_by(|a, b| a.is_none() && b.is_none()) {
        if let Some(clue) = run[0] {
            desc.push(clue_letter(clue));
        } else {
            let letter = |part: &[_]| char::from(b'a' - 1 + part.len() as u8);
            desc.extend(run.chunks(26).map(letter));
        }
    }
    desc
}

/// The clue as one character: a digit, or letters from 10 on.
#[doc(alias = "CLUE2CHAR")]
const fn clue_letter(clue: u8) -> char {
    match clue {
        0..=9 => (b'0' + clue) as char,
        _ => (b'A' + clue - 10) as char,
    }
}

/// The least height at which a grid of kites and darts with 3 columns can have a tile.
const LEAST_HEIGHT_OF_NARROW_KITES: i32 = 16;

/// See the [module docs](self).
#[derive(Debug)]
pub struct Loopy;

impl Game for Loopy {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Loopy";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::STYLUS_SUPPORT;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            w: 10,
            h: 10,
            difficulty: Difficulty::Easy,
            grid_type: 0,
        }
    }

    #[doc(alias("loopy_presets_top", "loopy_presets_more"))]
    fn presets() -> PresetMenu<Params> {
        use Difficulty::{Easy, Hard, Normal};
        let add = |menu: &mut PresetMenu<Params>, (w, h, difficulty, tiling)| {
            let mut all = GRID_TYPES.iter();
            let Some(grid_type) = all.position(|grid_type| grid_type.tiling == tiling) else {
                return;
            };
            let (grid, level) = (GRID_NAMES[grid_type], Difficulty::name(difficulty));
            // Height first, unlike everywhere else.
            menu.add_preset(
                format!("{h}x{w} {grid} - {level}"),
                Params {
                    w,
                    h,
                    difficulty,
                    grid_type: grid_type as i32,
                },
            );
        };
        let mut menu = PresetMenu::new();
        for preset in [
            (7, 7, Easy, Tiling::Square),
            (10, 10, Easy, Tiling::Square),
            (7, 7, Normal, Tiling::Square),
            (10, 10, Normal, Tiling::Square),
            (7, 7, Hard, Tiling::Square),
            (10, 10, Hard, Tiling::Square),
            (12, 10, Hard, Tiling::Triangular),
            (7, 7, Hard, Tiling::SnubSquare),
            (9, 9, Hard, Tiling::Cairo),
            (5, 5, Hard, Tiling::Kites),
            (10, 10, Hard, Tiling::PenroseP2),
            (10, 10, Hard, Tiling::PenroseP3),
        ] {
            add(&mut menu, preset);
        }
        let more = menu.add_submenu("More...");
        for preset in [
            (10, 10, Hard, Tiling::Honeycomb),
            (5, 4, Hard, Tiling::GreatHexagonal),
            (5, 4, Hard, Tiling::Kagome),
            (7, 7, Hard, Tiling::Octagonal),
            (5, 5, Hard, Tiling::Floret),
            (5, 4, Hard, Tiling::Dodecagonal),
            (5, 4, Hard, Tiling::GreatDodecagonal),
            (5, 3, Hard, Tiling::GreatGreatDodecagonal),
            (5, 4, Hard, Tiling::CompassDodecagonal),
            (10, 10, Hard, Tiling::Hats),
            (10, 10, Hard, Tiling::Spectres),
        ] {
            add(more, preset);
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let s = s.as_bytes();
        params.w = atoi(s);
        params.h = params.w;
        params.difficulty = Difficulty::Easy;
        let mut rest = skip_digits(s);
        if let Some(after) = rest.strip_prefix(b"x") {
            params.h = atoi(after);
            rest = skip_digits(after);
        }
        if let Some(after) = rest.strip_prefix(b"t") {
            params.grid_type = atoi(after);
            rest = skip_digits(after);
        }
        if let Some(&letter) = rest.strip_prefix(b"d").and_then(<[u8]>::first) {
            let mut all = Difficulty::ALL.into_iter();
            if let Some(difficulty) = all.find(|d| d.letter() == char::from(letter)) {
                params.difficulty = difficulty;
            }
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = format!("{}x{}t{}", params.w, params.h, params.grid_type);
        if full {
            s.push('d');
            s.push(params.difficulty.letter());
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        let grid_type = usize::try_from(params.grid_type).unwrap_or(0);
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::choices("Grid type", GRID_NAMES, grid_type),
            ConfigItem::choices("Difficulty", Difficulty::NAMES, params.difficulty as usize),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [w, h, grid_type, difficulty] = config
            && let (Some(w), Some(h)) = (w.as_str(), h.as_str())
            && let Some(grid_type) = grid_type.selected()
            && let Some(&difficulty) = difficulty.selected().and_then(|i| Difficulty::ALL.get(i))
        {
            Ok(Params {
                w: atoi(w.as_bytes()),
                h: atoi(h.as_bytes()),
                difficulty,
                grid_type: grid_type as i32,
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, full: bool) -> Result<(), GameError> {
        let (w, h) = (params.w, params.h);
        let grid_type = params.grid_type().ok_or(NO_GRID_TYPE)?;
        if w.min(h) < grid_type.least {
            return Err(grid_type.too_small.clone());
        }
        if w.max(h) < grid_type.least_of_one {
            return Err(grid_type.both_too_small.clone());
        }
        grid_type.tiling.validate_size(w, h)?;
        if full
            && grid_type.tiling == Tiling::PenroseP2
            && w == 3
            && h < LEAST_HEIGHT_OF_NARROW_KITES
        {
            return Err(GameError::new("Width for this grid type is too small"));
        }
        Ok(())
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let Ok((grid_desc, grid)) = params.new_grid(rng) else {
            // Every size that is valid has a grid.
            return NewDesc::new("");
        };
        let puzzle = generator::generate(grid, params.grid_type == 0, params.difficulty, rng);
        let clues = encode_clues(&puzzle.clues);
        NewDesc::new(match grid_desc {
            Some(grid) => format!("{grid}_{clues}"),
            None => clues,
        })
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let (grid, clues) = split_desc(desc);
        parse_clues(params.grid(grid)?.faces().len(), clues).map(drop)
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let (grid_desc, clues) = split_desc(desc);
        let grid = params.grid(grid_desc).unwrap_or_default();
        let faces = grid.faces().len();
        let clues = parse_clues(faces, clues).unwrap_or_else(|_| vec![None; faces]);
        let edges = grid.edges().len();
        State {
            puzzle: Rc::new(Puzzle {
                grid,
                clues,
                is_square: params.grid_type == 0,
            }),
            lines: vec![Line::Unknown; edges],
            wrong: vec![false; edges],
            is_one_loop: false,
            completed: false,
            used_solve: false,
        }
    }

    fn solve(original: &State, _current: &State, _aux: Option<&str>) -> Result<Move, GameError> {
        let (_, solved) = solve(original, Difficulty::Hard);
        let lines = solved.lines.into_iter().enumerate();
        let known = lines.filter(|&(_, line)| line != Line::Unknown);
        Ok(Move {
            is_solve: true,
            changes: known
                .map(|(edge, line)| (EdgeId::new(edge), line))
                .collect(),
        })
    }

    fn can_format_as_text_now(params: &Params) -> bool {
        params.grid_type == 0
    }

    fn text_format(state: &State) -> Option<String> {
        state.puzzle.is_square.then(|| format_grid(state))
    }

    fn status(state: &State) -> GameStatus {
        if state.completed {
            GameStatus::Won
        } else {
            GameStatus::Ongoing
        }
    }

    #[doc(alias = "legacy_prefs_override")]
    fn new_ui(_state: Option<&State>) -> Ui {
        let follow = std::env::var_os("LOOPY_AUTOFOLLOW").and_then(|value| {
            let mut all = Follow::KEYWORDS.iter().zip(Follow::ALL);
            all.find(|&(&keyword, _)| value == keyword)
        });
        Ui {
            shows_no_lines: env_bool("LOOPY_FAINT_LINES").unwrap_or(true),
            follow: follow.map_or(Follow::Off, |(_, follow)| follow),
        }
    }

    fn prefs(ui: &Ui) -> Vec<ConfigItem> {
        vec![
            ConfigItem {
                name: "Draw excluded grid lines faintly",
                keyword: Some("draw-faint-lines"),
                value: ConfigValue::Bool(ui.shows_no_lines),
            },
            ConfigItem {
                name: "Auto-follow unique paths of edges",
                keyword: Some("auto-follow"),
                value: ConfigValue::Choices {
                    names: &["No", "Based on grid only", "Based on grid and game state"],
                    keywords: Some(Follow::KEYWORDS),
                    selected: ui.follow as usize,
                },
            },
        ]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        if let [shows_no_lines, follow] = config {
            if let Some(shows_no_lines) = shows_no_lines.as_bool() {
                ui.shows_no_lines = shows_no_lines;
            }
            if let Some(&follow) = follow.selected().and_then(|i| Follow::ALL.get(i)) {
                ui.follow = follow;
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
        let ButtonKind::Mouse(mouse, MouseAction::Press) = button.kind else {
            return MoveResult::Unused;
        };
        let grid = &state.puzzle.grid;
        let (x, y) = ds.layout().grid_point(grid, x, y);
        let Some(edge) = grid.nearest_edge(x, y) else {
            return MoveResult::Unused;
        };
        let is_stylus = button.mods.contains(Modifiers::STYLUS);
        let line = match (mouse, state.lines[edge.index()]) {
            (MouseButton::Left, Line::Unknown) => Line::Yes,
            (MouseButton::Right, Line::Unknown) => Line::No,
            // A stylus has only one button, so it goes through all three.
            (MouseButton::Left, Line::Yes) if is_stylus => Line::No,
            (MouseButton::Right, Line::No) if is_stylus => Line::Yes,
            _ => Line::Unknown,
        };
        let edges = follow(state, ui.follow, edge);
        MoveResult::Move(Move {
            is_solve: false,
            changes: edges.into_iter().map(|edge| (edge, line)).collect(),
        })
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        state.used_solve |= mv.is_solve;
        for &(edge, line) in &mv.changes {
            *state.lines.get_mut(edge.index())? = line;
        }
        let check = board::check(&state.puzzle, &state.lines);
        state.wrong = check.wrong;
        state.is_one_loop = check.is_one_loop;
        state.completed |= check.is_solved;
        Some(state)
    }

    #[doc(alias = "encode_solve_move")]
    fn encode_move(mv: &Move, out: &mut String) {
        if mv.is_solve {
            out.push('S');
        }
        for (edge, line) in &mv.changes {
            let letter = match line {
                Line::Yes => 'y',
                Line::Unknown => 'u',
                Line::No => 'n',
            };
            let _ = write!(out, "{}{letter}", edge.index());
        }
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        let text = text.as_bytes();
        let (is_solve, mut rest) = match text.strip_prefix(b"S") {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let mut changes = Vec::new();
        while !rest.is_empty() {
            let edge = usize::try_from(atoi(rest)).map_err(|_| MoveParseError)?;
            if edge >= state.lines.len() {
                return Err(MoveParseError);
            }
            let (line, after) = match skip_digits(rest) {
                [b'y', after @ ..] => (Line::Yes, after),
                [b'n', after @ ..] => (Line::No, after),
                [b'u', after @ ..] => (Line::Unknown, after),
                _ => return Err(MoveParseError),
            };
            changes.push((EdgeId::new(edge), line));
            rest = after;
        }
        Ok(Move { is_solve, changes })
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let Some(grid_type) = params.grid_type() else {
            return (0, 0);
        };
        let size = grid_type.tiling.size(params.w, params.h);
        let layout = drawing::Layout { tile: tilesize };
        let length = |length| layout.length(length, size.tile_size);
        (length(size.width), length(size.height))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(&state.puzzle)
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.set_tilesize(tilesize);
    }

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
        let is_flash = flash_time > 0.0
            && (flash_time <= FLASH_TIME / 3.0 || flash_time >= FLASH_TIME * 2.0 / 3.0);
        drawing::redraw(dr, ds, state, ui, is_flash);
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if !old.completed && new.completed && !old.used_solve && !new.used_solve {
            FLASH_TIME
        } else {
            0.0
        }
    }
}

/// The edges that a click on one changes.
///
/// From both of its ends, that goes on to the next edge while there is only one, and it
/// looks the same as the first. If the edges are a loop, all but the first are there twice,
/// once from each end. C means to avoid that, but doesn't.
fn follow(state: &State, follow: Follow, first: EdgeId) -> Vec<EdgeId> {
    let mut edges = vec![first];
    if follow == Follow::Off {
        return edges;
    }
    let grid = &state.puzzle.grid;
    let line = |edge: EdgeId| state.lines[edge.index()];
    let is_way =
        |edge| follow == Follow::Fixed || line(first) == Line::No || line(edge) != Line::No;
    for mut dot in grid[first].dots {
        let mut last = first;
        loop {
            let around = grid[dot].edges.iter().copied();
            let mut ways = around.filter(|&edge| edge != last && is_way(edge));
            let (Some(next), None) = (ways.next(), ways.next()) else {
                break;
            };
            if line(next) != line(first) || next == first {
                break;
            }
            edges.push(next);
            dot = grid[next].other_end(dot);
            last = next;
        }
    }
    edges
}

/// Draws a grid of squares with characters: clues, with `-` and `|` for lines and `x` for
/// edges without one.
#[doc(alias = "game_text_format")]
fn format_grid(state: &State) -> String {
    let grid = &state.puzzle.grid;
    let (bounds, tile) = (grid.bounds(), grid.tile_size());
    // Twice the column and row, so that the middle between two dots has a place too.
    let columns = (2 * (bounds.right - bounds.left) / tile) as usize + 1;
    let rows = (2 * (bounds.bottom - bounds.top) / tile) as usize + 1;
    let mut text = vec![vec![' '; columns]; rows];
    let middle = |a: DotId, b: DotId| {
        let (a, b) = (&grid[a], &grid[b]);
        let x = (a.x + b.x - 2 * bounds.left) / tile;
        let y = (a.y + b.y - 2 * bounds.top) / tile;
        (y as usize, x as usize)
    };
    for (edge, line) in grid.edges().iter().zip(&state.lines) {
        let [a, b] = edge.dots;
        let (row, column) = middle(a, b);
        text[row][column] = match line {
            Line::Yes if grid[a].y == grid[b].y => '-',
            Line::Yes => '|',
            Line::No => 'x',
            Line::Unknown => ' ',
        };
    }
    for (face, clue) in grid.faces().iter().zip(&state.puzzle.clues) {
        let (row, column) = middle(face.dots[0], face.dots[2]);
        text[row][column] = clue.map_or(' ', clue_letter);
    }
    let lines = text.into_iter().map(|row| row.into_iter().chain(['\n']));
    lines.flatten().collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn params(text: &str) -> Params {
        let mut p = Loopy::default_params();
        Loopy::decode_params(&mut p, text);
        p
    }

    fn game(id: &str) -> State {
        let (text, desc) = id.split_once(':').expect("a description");
        let p = params(text);
        Loopy::validate_params(&p, false).expect("valid parameters");
        Loopy::validate_desc(&p, desc).expect("a valid description");
        Loopy::new_game(&mut GameCtx::new(), &p, desc)
    }

    fn play(state: &State, text: &str) -> State {
        let mv = Loopy::decode_move(state, text).expect("a valid move");
        Loopy::execute_move(&mut GameCtx::new(), state, &mv).expect("a legal move")
    }

    /// The text of a move that gives all these edges the same letter.
    fn set(edges: impl IntoIterator<Item = usize>, letter: char) -> String {
        let steps: Vec<_> = (edges.into_iter())
            .map(|edge| format!("{edge}{letter}"))
            .collect();
        steps.concat()
    }

    /// The edges around a face, all with the same letter.
    fn around(state: &State, face: usize, letter: char) -> String {
        let edges = &state.puzzle.grid.faces()[face].edges;
        set(edges.iter().map(|edge| edge.index()), letter)
    }

    fn count_wrong(state: &State) -> usize {
        state.wrong.iter().filter(|&&wrong| wrong).count()
    }

    /// C's descriptions, so that a change shows without the C code too.
    #[test]
    fn descriptions_match_c() {
        for (id, expected) in [
            ("5x5t0dh", "a212323e2212b12b1a2"),
            ("4x4t3dt", "3b2c102a0a2a1b3g20a2a2a1a211b"),
            ("6x6t11dn", "81BABAVVBB_2a0c1210b33b3b"),
            ("6x6t16dh", "5,1,1,4,1,H_b4a07a0a55c2a"),
        ] {
            let mut rng = RandomState::new(b"12345");
            assert_eq!(Loopy::new_desc(&params(id), &mut rng, true).desc, expected);
        }
    }

    /// In C, three of four seeds abort here.
    #[test]
    fn small_penrose_grids_have_tiles() {
        for seed in 0..20_u8 {
            let p = params("3x3t12de");
            let desc = Loopy::new_desc(&p, &mut RandomState::new(&[seed]), true).desc;
            assert_eq!(Loopy::validate_desc(&p, &desc), Ok(()));
        }
        for text in ["3x3t11de", "3x15t11de"] {
            assert!(Loopy::validate_params(&params(text), true).is_err());
            assert!(Loopy::validate_params(&params(text), false).is_ok());
        }
        assert!(Loopy::validate_params(&params("4x3t11de"), true).is_ok());
    }

    #[test]
    fn a_puzzle_can_contradict_itself() {
        let state = game("2x2t15dh:aa2212a2a");
        assert_eq!(solve(&state, Difficulty::Hard).0, Outcome::Contradiction);
        let mv = Loopy::solve(&state, &state, None).expect("always a move");
        let solved = Loopy::execute_move(&mut GameCtx::new(), &state, &mv).expect("legal");
        assert_eq!(Loopy::status(&solved), GameStatus::Ongoing);
    }

    #[test]
    fn only_the_right_loop_wins() {
        let state = game("3x3t0:a4g");
        let small = play(&state, &around(&state, 0, 'y'));
        assert!(small.is_one_loop && count_wrong(&small) == 0);
        assert_eq!(Loopy::status(&small), GameStatus::Ongoing);
        let right = play(&state, &around(&state, 1, 'y'));
        assert_eq!(Loopy::status(&right), GameStatus::Won);
        // It stays solved.
        let changed = play(&right, &around(&state, 1, 'u'));
        assert_eq!(Loopy::status(&changed), GameStatus::Won);
    }

    #[test]
    fn the_smaller_part_is_wrong() {
        // Two loops of the same size: the first counts as meant.
        let state = game("5x5t0:y");
        let first = play(&state, &around(&state, 0, 'y'));
        let two = play(&first, &around(&state, 24, 'y'));
        assert_eq!(count_wrong(&two), 4);
        let edges = &state.puzzle.grid.faces()[24].edges;
        assert!(edges.iter().all(|edge| two.wrong[edge.index()]));

        // A dead end, where all other edges are marked.
        let edge = state.puzzle.grid.faces()[12].edges[0];
        let dot = &state.puzzle.grid[state.puzzle.grid[edge].dots[0]];
        let others = dot.edges.iter().filter(|&&other| other != edge);
        let marks = set(others.map(|edge| edge.index()), 'n');
        let text = marks + &set([edge.index()], 'y');
        assert_eq!(count_wrong(&play(&state, &text)), 1);
    }

    #[test]
    fn clicks_follow_the_only_way() {
        let state = game("3x3t0:i");
        // The first square is in a corner, so two of its edges go on to each other.
        let edges = &state.puzzle.grid.faces()[0].edges;
        let corner: Vec<_> = (edges.iter().copied())
            .filter(|&edge| state.puzzle.grid[edge].faces[1].is_none())
            .collect();
        assert_eq!(corner.len(), 2);
        assert_eq!(follow(&state, Follow::Off, corner[0]), [corner[0]]);
        let mut followed = follow(&state, Follow::Fixed, corner[0]);
        followed.sort_unstable();
        assert_eq!(followed, corner);

        // With everything else marked, the edges of a square are a loop. As in C, all but
        // the first are there from both ends.
        let all = set(0..state.lines.len(), 'n');
        let state = play(&play(&state, &all), &around(&state, 4, 'u'));
        let first = state.puzzle.grid.faces()[4].edges[0];
        assert_eq!(follow(&state, Follow::Adaptive, first).len(), 7);
        assert_eq!(follow(&state, Follow::Fixed, first).len(), 1);
    }

    #[test]
    fn odd_moves_are_refused() {
        let state = game("3x3t0:i");
        for text in ["24y", "-1y", "0", "0z", "0y;1y", "SS", "0y é"] {
            assert!(Loopy::decode_move(&state, text).is_err(), "{text}");
        }
        assert!(Loopy::decode_move(&state, "S23n0u").is_ok());
    }

    #[test]
    fn text_shows_lines_and_clues() {
        let state = game("3x3t0:3a2a1d");
        let state = play(&state, &around(&state, 0, 'y'));
        let state = play(&state, &around(&state, 8, 'n'));
        let text = Loopy::text_format(&state).expect("squares");
        assert_eq!(
            text,
            " -     \n|3|  2 \n -     \n   1   \n     x \n    x x\n     x \n"
        );
    }
}
