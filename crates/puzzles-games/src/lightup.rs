//! Port of third_party/puzzles-c/lightup.c (upstream 616da16).
//!
//! Light Up (Nikoli's Akari): put lights on white squares so that each white
//! square is lit. A light reaches along its row and column up to the next black
//! square, and no light may reach another. A number on a black square says how
//! many lights are beside it. A click puts a light on a square or takes it away,
//! and a right click marks a square that can't have one. With the keyboard,
//! Enter does the first, and Space or `i` the second.
//!
//! In C the solver writes its reasoning to standard output in the
//! `STANDALONE_SOLVER` build (`lightupsolver`), and more of it with `-v`; here
//! [`solve`] writes it to a [`SolverLog`], which the game itself keeps quiet.
//!
//! Known C behaviour kept as is:
//! * a solved game stays solved, also when its lights are taken away;
//! * parameters without a height, such as `10`, keep the height there was, and
//!   those without a difficulty are Easy.
//!
//! Different from C:
//! * Enter, Space and `i` show a hidden cursor at once. C says that they did
//!   nothing, so the cursor only appears with the next key;
//! * above 48 pixels a tile, the grid's lines and the outlines of lights and the
//!   cursor are wider than one pixel;
//! * numbers, marks, the outline of lights, the flash and the cursor on lit and
//!   on black squares have colours of their own (see [`Col`]).

mod board;
mod drawing;
mod generator;
mod solver;

use std::fmt::Write as _;

use puzzles_core::button::{Button, ButtonKind, CursorKey, Modifiers, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::Drawing;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameFlags, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use board::{Board, Size};
pub use board::{Mark, Square};
pub use drawing::DrawState;
use solver::{Rules, Solver};

const PREFERRED_TILE_SIZE: i32 = 32;
/// In seconds.
const FLASH_TIME: f32 = 0.3;

puzzles_core::palette! {
    /// Light Up's colours.
    pub enum Col {
        /// Also white squares that aren't lit.
        Background => Role(Background),
        /// The grid's lines.
        Grid => Role(Grid),
        /// Black squares.
        Black => Role(Filled),
        /// Lights.
        Light => Specific("light"),
        /// White squares that are lit.
        Lit => Specific("lit"),
        /// Lights that another one reaches.
        Error => Specific("error"),
        /// The cursor on a square that isn't lit.
        Cursor => Role(Cursor),
        /// The cursor on a lit square. C draws it in `COL_CURSOR`.
        LitCursor => Specific("lit_cursor"),
        /// The cursor on a black square. C draws it in `COL_CURSOR`.
        BlackCursor => Specific("black_cursor"),
        /// The numbers. C draws them in `COL_LIGHT`.
        Clue => Specific("clue"),
        /// Numbers with too many lights, or no room for enough. C draws them in
        /// `COL_ERROR`.
        ErrorClue => Specific("error_clue"),
        /// The outline of lights. C draws it in `COL_BLACK`.
        LightOutline => Specific("light_outline"),
        /// The spot on a square that can't have a light. C draws it in
        /// `COL_BLACK`.
        Mark => Role(Ink),
        /// The spot on a lit square. C draws it in `COL_BLACK`.
        LitMark => Specific("lit_mark"),
        /// Lit squares in some frames of the flash. C draws them in `COL_GRID`.
        Flash => Specific("flash"),
    }
}

/// How the black squares are arranged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Symmetry {
    /// Anywhere.
    #[doc(alias = "SYMM_NONE")]
    None,
    /// The lower half mirrors the upper one.
    #[doc(alias = "SYMM_REF2")]
    Mirror2,
    /// The same after half a turn.
    #[doc(alias = "SYMM_ROT2")]
    Rotate2,
    /// Mirrored both ways.
    #[doc(alias = "SYMM_REF4")]
    Mirror4,
    /// The same after a quarter turn. Only for square grids.
    #[doc(alias = "SYMM_ROT4")]
    Rotate4,
    /// A number in a parameter string that means nothing.
    Unknown(i32),
}

impl Symmetry {
    const ALL: [Self; 5] = [
        Self::None,
        Self::Mirror2,
        Self::Rotate2,
        Self::Mirror4,
        Self::Rotate4,
    ];
    const NAMES: &'static [&'static str] = &[
        "None",
        "2-way mirror",
        "2-way rotational",
        "4-way mirror",
        "4-way rotational",
    ];

    /// The symmetry with a number in parameter strings.
    fn from_number(number: i32) -> Self {
        let mut all = Self::ALL.into_iter();
        all.find(|s| s.number() == number)
            .unwrap_or(Self::Unknown(number))
    }

    const fn number(self) -> i32 {
        match self {
            Self::None => 0,
            Self::Mirror2 => 1,
            Self::Rotate2 => 2,
            Self::Mirror4 => 3,
            Self::Rotate4 => 4,
            Self::Unknown(number) => number,
        }
    }
}

/// How hard a puzzle is: the rules it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Difficulty {
    /// One square or number at a time.
    Easy,
    /// Also which lights would leave a square dark or a number short.
    Tricky,
    /// Also trying a square both ways.
    Hard,
    /// A number in a parameter string that means nothing.
    Unknown(i32),
}

impl Difficulty {
    const ALL: [Self; 3] = [Self::Easy, Self::Tricky, Self::Hard];
    const NAMES: &'static [&'static str] = &["Easy", "Tricky", "Hard"];

    /// The difficulty with a number in parameter strings.
    fn from_number(number: i32) -> Self {
        let mut all = Self::ALL.into_iter();
        all.find(|d| d.number() == number)
            .unwrap_or(Self::Unknown(number))
    }

    const fn number(self) -> i32 {
        match self {
            Self::Easy => 0,
            Self::Tricky => 1,
            Self::Hard => 2,
            Self::Unknown(number) => number,
        }
    }
}

/// The size of the grid, and what kind of puzzle to make.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Columns, at least 2.
    pub w: i32,
    /// Rows, at least 2.
    pub h: i32,
    /// How many of a hundred squares are black, from 5 to 100. There are more if
    /// no puzzle is found.
    #[doc(alias = "blackpc")]
    pub black_percent: i32,
    /// How the black squares are arranged.
    #[doc(alias = "symm")]
    pub symmetry: Symmetry,
    /// The rules that the puzzle needs.
    pub difficulty: Difficulty,
}

impl Params {
    /// The size of the grid, for valid parameters.
    const fn size(self) -> Size {
        Size {
            w: self.w as usize,
            h: self.h as usize,
        }
    }
}

/// A step of a move. Squares are given by column and row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The steps after this are from the solver (`S`).
    Solve,
    /// Puts a light on a square or takes it away, such as `L0,1`.
    Light(i32, i32),
    /// Marks a square that can't have a light, or takes the mark away, such as
    /// `I0,1`.
    NonLight(i32, i32),
}

/// A move: steps separated by semicolons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move(pub Vec<Step>);

/// The grid.
#[derive(Clone, Debug)]
pub struct State {
    board: Board,
    completed: bool,
    used_solve: bool,
}

/// The keyboard cursor, and a preference.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    /// Column and row.
    #[doc(alias("cur_x", "cur_y"))]
    cursor: (i32, i32),
    #[doc(alias = "cur_visible")]
    cursor_visible: bool,
    /// Whether to draw the marks of squares that can't have a light also on lit
    /// squares, which can't have one anyway.
    #[doc(alias = "draw_blobs_when_lit")]
    show_marks_when_lit: bool,
}

/// The Light Up puzzle.
#[derive(Clone, Copy, Debug)]
pub struct LightUp;

impl Game for LightUp {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Light Up";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::STYLUS_SUPPORT;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            w: 7,
            h: 7,
            black_percent: 20,
            symmetry: Symmetry::Rotate4,
            difficulty: Difficulty::Easy,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (size, symmetry) in [
            (7, Symmetry::Rotate4),
            (10, Symmetry::Rotate2),
            (14, Symmetry::Rotate2),
        ] {
            for (difficulty, name) in Difficulty::ALL.into_iter().zip(["easy", "tricky", "hard"]) {
                menu.add_preset(
                    format!("{size}x{size} {name}"),
                    Params {
                        w: size,
                        h: size,
                        black_percent: 20,
                        symmetry,
                        difficulty,
                    },
                );
            }
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let s = s.as_bytes();
        params.w = atoi(s);
        let mut rest = skip_digits(s);
        let mut number_after = |prefix: &[u8]| {
            let text = rest.strip_prefix(prefix)?;
            rest = skip_digits(text);
            Some(atoi(text))
        };
        if let Some(h) = number_after(b"x") {
            params.h = h;
        }
        if let Some(percent) = number_after(b"b") {
            params.black_percent = percent;
        }
        if let Some(symmetry) = number_after(b"s") {
            params.symmetry = Symmetry::from_number(symmetry);
        } else if params.symmetry == Symmetry::Rotate4 && params.w != params.h {
            // For parameters such as 18x10.
            params.symmetry = Symmetry::Rotate2;
        }
        params.difficulty = Difficulty::Easy;
        // Older versions wrote `r` for puzzles that need guesses.
        if let Some(after) = rest.strip_prefix(b"r") {
            params.difficulty = Difficulty::Hard;
            rest = after;
        }
        if let Some(difficulty) = rest.strip_prefix(b"d") {
            params.difficulty = Difficulty::from_number(atoi(difficulty));
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = format!("{}x{}", params.w, params.h);
        if full {
            let _ = write!(
                s,
                "b{}s{}d{}",
                params.black_percent,
                params.symmetry.number(),
                params.difficulty.number()
            );
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        let index = |number: i32| usize::try_from(number).unwrap_or(0);
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::string("%age of black squares", params.black_percent.to_string()),
            ConfigItem::choices("Symmetry", Symmetry::NAMES, index(params.symmetry.number())),
            ConfigItem::choices(
                "Difficulty",
                Difficulty::NAMES,
                index(params.difficulty.number()),
            ),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [w, h, black_percent, symmetry, difficulty] = config
            && let (Some(w), Some(h)) = (w.as_str(), h.as_str())
            && let Some(black_percent) = black_percent.as_str()
            && let Some(&symmetry) = symmetry.selected().and_then(|i| Symmetry::ALL.get(i))
            && let Some(&difficulty) = difficulty.selected().and_then(|i| Difficulty::ALL.get(i))
        {
            Ok(Params {
                w: atoi(w.as_bytes()),
                h: atoi(h.as_bytes()),
                black_percent: atoi(black_percent.as_bytes()),
                symmetry,
                difficulty,
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, full: bool) -> Result<(), GameError> {
        let &Params { w, h, symmetry, .. } = params;
        if w < 2 || h < 2 {
            return Err(GameError::new("Width and height must be at least 2"));
        } else if w > i32::MAX / h {
            return Err(GameError::new(
                "Width times height must not be unreasonably large",
            ));
        }
        if !full {
            return Ok(());
        }
        Err(GameError::new(
            if !(5..=100).contains(&params.black_percent) {
                "Percentage of black squares must be between 5% and 100%"
            } else if w != h && symmetry == Symmetry::Rotate4 {
                "4-fold symmetry is only available with square grids"
            } else if matches!(symmetry, Symmetry::Rotate4 | Symmetry::Mirror4) && w < 3 && h < 3 {
                "Width or height must be at least 3 for 4-way symmetry"
            } else if matches!(symmetry, Symmetry::Unknown(_)) {
                "Unknown symmetry type"
            } else if matches!(params.difficulty, Difficulty::Unknown(_)) {
                "Unknown difficulty level"
            } else {
                return Ok(());
            },
        ))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let squares = generator::generate(
            params.size(),
            params.black_percent,
            params.symmetry,
            params.difficulty,
            rng,
        );
        NewDesc {
            desc: encode_squares(&squares),
            aux: None,
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let area = params.size().area();
        let mut desc = desc.bytes();
        let mut squares = 0;
        while squares < area {
            squares += match desc.next() {
                Some(b'0'..=b'4' | b'B') => 1,
                Some(c @ b'a'..=b'z') => usize::from(c - b'a') + 1,
                Some(_) => {
                    return Err(GameError::new(
                        "Game description contained unexpected character",
                    ));
                }
                None => return Err(GameError::new("Game description shorter than expected")),
            };
        }
        if desc.next().is_some() || squares > area {
            return Err(GameError::new("Game description longer than expected"));
        }
        Ok(())
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let size = params.size();
        let mut squares = Vec::with_capacity(size.area());
        // Descriptions have passed `validate_desc`.
        for c in desc.bytes() {
            match c {
                b'0'..=b'4' => squares.push(Square::Black(Some(c - b'0'))),
                b'a'..=b'z' => {
                    squares.extend(std::iter::repeat_n(Square::DARK, usize::from(c - b'a') + 1));
                }
                _ => squares.push(Square::Black(None)),
            }
        }
        squares.resize(size.area(), Square::DARK);
        State {
            board: Board { size, squares },
            completed: false,
            used_solve: false,
        }
    }

    fn solve(original: &State, current: &State, _aux: Option<&str>) -> Result<Move, GameError> {
        // Any solution will do. The player's lights may lead to one of their own,
        // or to none.
        let rules = Rules {
            sets: true,
            guess: true,
            unique: false,
        };
        let solved = [current, original].into_iter().find_map(|state| {
            let mut solver = Solver::new(state.board.clone());
            let solutions = solver.solve(rules, &mut SolverLog::quiet());
            solutions.is_some_and(|n| n > 0).then_some(solver.board)
        });
        let Some(solved) = solved else {
            return Err(GameError::new("Unable to find a solution to this puzzle."));
        };

        let size = current.board.size;
        let changes = size.by_column().filter_map(|i| {
            let (old, new) = (current.board.squares[i], solved.squares[i]);
            let (x, y) = size.position(i);
            let (x, y) = (x as i32, y as i32);
            if old.is_light() != new.is_light() {
                Some(Step::Light(x, y))
            } else if is_marked(old) != is_marked(new) {
                Some(Step::NonLight(x, y))
            } else {
                None
            }
        });
        Ok(Move([Step::Solve].into_iter().chain(changes).collect()))
    }

    fn text_format(state: &State) -> Option<String> {
        Some(format_board(&state.board))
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
            cursor: (0, 0),
            cursor_visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
            show_marks_when_lit: env_bool("LIGHTUP_LIT_BLOBS").unwrap_or(true),
        }
    }

    fn prefs(ui: &Ui) -> Vec<ConfigItem> {
        vec![ConfigItem {
            name: "Draw non-light marks even when lit",
            keyword: Some("show-lit-blobs"),
            value: ConfigValue::Bool(ui.show_marks_when_lit),
        }]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        if let Some(show) = config.first().and_then(ConfigItem::as_bool) {
            ui.show_marks_when_lit = show;
        }
    }

    fn changed_state(ui: &mut Ui, _old: &State, new: &State) {
        if new.completed {
            ui.cursor_visible = false;
        }
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        let ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) = button.kind else {
            return None;
        };
        if !button.mods.is_empty() || !ui.cursor_visible {
            return None;
        }
        let Square::White { mark, .. } = state.at(ui.cursor)? else {
            return None;
        };
        match (key, mark) {
            (CursorKey::Select, None) => Some("Light"),
            (CursorKey::Select2, None) => Some("Mark"),
            (CursorKey::Select, Some(Mark::Light)) | (CursorKey::Select2, Some(Mark::NonLight)) => {
                Some("Clear")
            }
            _ => None,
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
        let mut otherwise = MoveResult::NoEffect;
        let (at, puts_light) = match button.kind {
            ButtonKind::Mouse(
                mouse @ (MouseButton::Left | MouseButton::Right),
                MouseAction::Press,
            ) => {
                if ui.cursor_visible {
                    otherwise = MoveResult::UiUpdate;
                }
                ui.cursor_visible = false;
                (ds.square_at(x, y), mouse == MouseButton::Left)
            }
            ButtonKind::Cursor(CursorKey::Select | CursorKey::Select2)
            | ButtonKind::Key('i' | 'I') => {
                if !ui.cursor_visible {
                    ui.cursor_visible = true;
                    return MoveResult::UiUpdate;
                }
                let is_select = button.kind == ButtonKind::Cursor(CursorKey::Select);
                (ui.cursor, is_select)
            }
            ButtonKind::Cursor(key) => {
                let ((x, y), visible) = (&mut ui.cursor, &mut ui.cursor_visible);
                let (w, h) = (state.board.size.w as i32, state.board.size.h as i32);
                return move_cursor(Button::cursor(key), x, y, w, h, false, Some(visible));
            }
            _ => return MoveResult::Unused,
        };

        let Some(Square::White { mark, .. }) = state.at(at) else {
            return otherwise;
        };
        let is_light = if button.mods.contains(Modifiers::STYLUS) {
            // With a stylus, each button goes through all three.
            mark.is_none() == puts_light
        } else {
            match mark {
                Some(Mark::Light) if !puts_light => return otherwise,
                Some(Mark::NonLight) if puts_light => return otherwise,
                _ => puts_light,
            }
        };
        MoveResult::Move(Move(vec![if is_light {
            Step::Light(at.0, at.1)
        } else {
            Step::NonLight(at.0, at.1)
        }]))
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        for step in &mv.0 {
            let (at, new) = match *step {
                Step::Solve => {
                    state.used_solve = true;
                    continue;
                }
                Step::Light(x, y) => ((x, y), Mark::Light),
                Step::NonLight(x, y) => ((x, y), Mark::NonLight),
            };
            let board = &mut state.board;
            let square = board.size.square(at)?;
            let Square::White { mark: old, .. } = board.squares[square] else {
                return None;
            };
            let new = (old != Some(new)).then_some(new);
            board.set_light(square, new == Some(Mark::Light));
            board.set_mark(square, new);
        }
        state.completed |= state.board.is_solved();
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        for (i, step) in mv.0.iter().enumerate() {
            if i > 0 {
                out.push(';');
            }
            let _ = match *step {
                Step::Solve => write!(out, "S"),
                Step::Light(x, y) => write!(out, "L{x},{y}"),
                Step::NonLight(x, y) => write!(out, "I{x},{y}"),
            };
        }
    }

    fn decode_move(_state: &State, text: &str) -> Result<Move, MoveParseError> {
        let mut steps = Vec::new();
        let mut rest = text.as_bytes();
        while !rest.is_empty() {
            let step;
            (step, rest) = scan_step(rest).ok_or(MoveParseError)?;
            steps.push(step);
            if !rest.is_empty() {
                rest = rest.strip_prefix(b";").ok_or(MoveParseError)?;
            }
        }
        if steps.is_empty() {
            return Err(MoveParseError);
        }
        Ok(Move(steps))
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let pixels = |squares: i32| {
            squares
                .saturating_mul(tilesize)
                .saturating_add(drawing::margin(tilesize).saturating_mul(2))
        };
        (pixels(params.w), pixels(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(state.board.size)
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
        // The lights seem to go out in the first and the last third.
        let is_flash = flash_time > 0.0 && (flash_time * 3.0 / FLASH_TIME) as i32 != 1;
        drawing::redraw(dr, ds, state, ui, is_flash);
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if !old.completed && new.completed && !old.used_solve && !new.used_solve {
            FLASH_TIME
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        ui.cursor_visible.then(|| ds.square_rect(ui.cursor))
    }
}

impl State {
    fn at(&self, position: (i32, i32)) -> Option<Square> {
        Some(self.board.squares[self.board.size.square(position)?])
    }
}

const fn is_marked(square: Square) -> bool {
    matches!(
        square,
        Square::White {
            mark: Some(Mark::NonLight),
            ..
        }
    )
}

/// What [`solve`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Solution {
    /// How many solutions there are, or `None` if the rules weren't enough to
    /// tell.
    pub count: Option<u32>,
    /// What the solver put on each square, row by row: a solution if there is
    /// any.
    pub squares: Vec<Square>,
}

/// Solves a puzzle with the rules of a difficulty, whatever the player put on
/// it.
///
/// The log gets the text of C's `lightupsolver`: what it always writes at a
/// verbosity of 1, and with one or two `-v` at 2 or 3.
#[must_use]
pub fn solve(state: &State, difficulty: Difficulty, log: &mut SolverLog) -> Solution {
    let mut solver = Solver::new(state.board.clone());
    generator::clear(&mut solver.board);
    let count = solver.solve(Rules::of(difficulty), log);
    Solution {
        count,
        squares: solver.board.squares,
    }
}

/// Writes the black squares: `0` to `4` for one with a number, `B` for one
/// without, and `a` to `z` for 1 to 26 white squares.
fn encode_squares(squares: &[Square]) -> String {
    let mut out = String::new();
    for run in squares.chunk_by(|a, b| !a.is_black() && !b.is_black()) {
        match run[0] {
            Square::Black(None) => out.push('B'),
            Square::Black(Some(clue)) => out.push(char::from(b'0' + clue)),
            Square::White { .. } => {
                let part = |part: &[Square]| char::from(b'a' - 1 + part.len() as u8);
                out.extend(run.chunks(26).map(part));
            }
        }
    }
    out
}

/// Reads one step of a move and returns what follows.
fn scan_step(text: &[u8]) -> Option<(Step, &[u8])> {
    let (&kind, rest) = text.split_first()?;
    if kind == b'S' {
        return Some((Step::Solve, rest));
    }
    let (x, rest) = scan_int(rest)?;
    let (y, rest) = scan_int(rest.strip_prefix(b",")?)?;
    match kind {
        b'L' => Some((Step::Light(x, y), rest)),
        b'I' => Some((Step::NonLight(x, y), rest)),
        _ => None,
    }
}

/// Draws the board with characters.
#[doc(alias = "game_text_format")]
fn format_board(board: &Board) -> String {
    let edge = format!("{}+\n", "+-".repeat(board.size.w));
    let mut out = edge.clone();
    for row in board.squares.chunks(board.size.w) {
        for square in row {
            out.push('|');
            out.push(match *square {
                Square::Black(Some(clue)) => char::from(b'0' + clue),
                Square::Black(None) => '#',
                Square::White { mark, lights } => match mark {
                    // `O` would look like a 0.
                    Some(Mark::Light) => 'L',
                    Some(Mark::NonLight) => 'x',
                    None if lights > 0 => '.',
                    None => ' ',
                },
            });
        }
        out.push_str("|\n");
        out.push_str(&edge);
    }
    out
}
