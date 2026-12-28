//! Port of third_party/puzzles-c/tents.c (upstream 616da16).
//!
//! Tents: put a tent next to each tree, above, below or beside it. No two tents
//! touch, not even at a corner, and the numbers say how many tents are in each
//! column and row. A click puts a tent on an empty square, a right click grass,
//! where no tent can be, and either clears a square that has one of these.
//! Dragging along a row or column with the right button puts grass on its empty
//! squares. With the keyboard, Enter and Space do the same as the two buttons,
//! T, N and B put a tent, grass or nothing, and an arrow key with Shift leaves
//! grass on empty squares on its way, or with Ctrl also on tents.
//!
//! In C the solver writes its reasoning to standard output in the
//! `STANDALONE_SOLVER` build (`tentssolver -v`); here [`solve`] writes it to a
//! [`SolverLog`], which the game itself keeps quiet.
//!
//! Known C behaviour kept as is:
//! * a solution only has to have some pairing of tents and trees, while
//!   generated puzzles have just one;
//! * a solved game stays solved, also when its tents are taken away;
//! * numbers above 999 in a typed-in puzzle are left out of the text format.
//!
//! Different from C:
//! * the grid's lines don't cross the warnings where tents touch. C draws them
//!   again on every redraw;
//! * above 48 pixels a tile, the grid's lines and the outlines of the cursor and
//!   of warnings are wider than one pixel;
//! * the numbers, the cursor and the outline of warnings have colours of their
//!   own (see [`Col`]);
//! * a typed-in puzzle can end with `z`, for 25 empty squares, instead of a
//!   letter that would put a tree after the last square. C accepts it, and then
//!   stops at an assertion;
//! * if a damaged save file has an unusable solution, Solve uses the solver.
//!   C's assertion fails.

mod board;
mod drawing;
mod generator;
mod solver;

use std::fmt::Write as _;
use std::rc::Rc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, Modifiers, MouseAction, MouseButton};
use puzzles_core::config::ConfigItem;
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

use board::Size;
pub use board::Square;
pub use drawing::DrawState;
pub use solver::Outcome;

const PREFERRED_TILE_SIZE: i32 = 32;
/// In seconds.
const FLASH_TIME: f32 = 0.3;

puzzles_core::palette! {
    /// Tents' colours.
    pub enum Col {
        /// Also the squares with nothing on them.
        Background => Role(Background),
        /// The grid's lines, which are also between squares with grass.
        Grid => Specific("grid"),
        /// Squares with a tree, a tent or grass.
        Grass => Specific("grass"),
        #[doc(alias = "COL_TREETRUNK")]
        Trunk => Specific("trunk"),
        #[doc(alias = "COL_TREELEAF")]
        Leaf => Specific("leaf"),
        Tent => Specific("tent"),
        /// The leaves of trees that can't have a tent, tents without a tree, and
        /// the warnings where tents touch.
        Error => Specific("error"),
        /// The exclamation mark in warnings.
        #[doc(alias = "COL_ERRTEXT")]
        ErrorMark => Specific("error_mark"),
        /// The trunk of trees that can't have a tent.
        #[doc(alias = "COL_ERRTRUNK")]
        ErrorTrunk => Specific("error_trunk"),
        /// The numbers of tents. C draws them in `COL_GRID`.
        Clue => Role(Clue),
        /// The numbers of columns and rows with too many tents, or too little
        /// room for them. C draws them in `COL_ERROR`.
        ErrorClue => Role(Error),
        /// The cursor on a square with nothing on it. C draws it in `COL_GRID`.
        Cursor => Specific("cursor"),
        /// The cursor on grass, a tree or a tent. C draws it in `COL_GRID`.
        GrassCursor => Specific("grass_cursor"),
        /// The outline of warnings. C draws it in `COL_GRID`.
        ErrorOutline => Specific("error_outline"),
    }
}

/// How hard a puzzle is: the rules it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// What is next to each tree and tent, and the number of one column or row
    /// at a time.
    Easy,
    /// Also what the tents of a column or row would do to those beside it, and
    /// what two places for a tree's tent would do to the square between them.
    Tricky,
}

impl Difficulty {
    const ALL: [Self; 2] = [Self::Easy, Self::Tricky];
    #[doc(alias = "tents_diffnames")]
    const NAMES: &'static [&'static str] = &["Easy", "Tricky"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The letter in parameter strings.
    #[doc(alias = "tents_diffchars")]
    const fn letter(self) -> char {
        match self {
            Self::Easy => 'e',
            Self::Tricky => 't',
        }
    }
}

/// The size of the grid, and how hard the puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Columns, at least 4.
    pub w: i32,
    /// Rows, at least 4.
    pub h: i32,
    /// 4 × 4 puzzles are always Easy.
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
    /// Puts grass on every square without a tree; the steps after this are a
    /// solution (`S`).
    Solve,
    /// Clears a square, such as `B0,1`.
    Clear(i32, i32),
    /// Puts a tent on a square, such as `T0,1`.
    Tent(i32, i32),
    /// Puts grass on a square, such as `N0,1`.
    NonTent(i32, i32),
}

impl Step {
    /// The step that puts something on a square, but `None` for a tree.
    const fn put(square: Square, (x, y): (i32, i32)) -> Option<Self> {
        match square {
            Square::Blank => Some(Self::Clear(x, y)),
            Square::Tree => None,
            Square::Tent => Some(Self::Tent(x, y)),
            Square::NonTent => Some(Self::NonTent(x, y)),
        }
    }
}

/// A move: steps separated by semicolons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move(pub Vec<Step>);

/// The grid and its numbers.
#[derive(Clone, Debug)]
pub struct State {
    size: Size,
    /// Row by row.
    #[doc(alias = "grid")]
    squares: Vec<Square>,
    /// The number of tents in each column, then in each row.
    numbers: Rc<[i32]>,
    completed: bool,
    used_solve: bool,
}

/// A mouse button that is held down, and where.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drag {
    #[doc(alias = "drag_button")]
    is_right: bool,
    is_stylus: bool,
    /// Column and row.
    #[doc(alias("dsx", "dsy"))]
    start: (i32, i32),
    /// In the same column or row as the start. The last square, if the pointer
    /// left the grid.
    #[doc(alias("dex", "dey"))]
    end: (i32, i32),
    /// Whether the pointer is on the grid. Letting go elsewhere does nothing.
    #[doc(alias = "drag_ok")]
    is_inside: bool,
}

impl Drag {
    /// The first and the last square that change.
    fn range(&self) -> ((i32, i32), (i32, i32)) {
        let (start, end) = (self.start, self.end);
        // Dragging with the left button of a mouse is only a click.
        if !self.is_right && !self.is_stylus {
            return (start, start);
        }
        (
            (start.0.min(end.0), start.1.min(end.1)),
            (start.0.max(end.0), start.1.max(end.1)),
        )
    }

    /// What letting go now makes of a square.
    #[doc(alias = "drag_xform")]
    fn result(&self, (x, y): (i32, i32), square: Square) -> Square {
        use Square::{Blank, NonTent, Tent, Tree};
        let (first, last) = self.range();
        if !(first.0..=last.0).contains(&x) || !(first.1..=last.1).contains(&y) {
            return square;
        }
        if first != last {
            return if square == Blank { NonTent } else { square };
        }
        match (square, self.is_stylus, self.is_right) {
            (Tree, _, _) => Tree,
            (Blank, _, false) | (NonTent, true, true) => Tent,
            (Blank, _, true) | (Tent, true, false) => NonTent,
            _ => Blank,
        }
    }
}

/// The mouse button that is held down, and the keyboard cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    drag: Option<Drag>,
    /// Column and row.
    #[doc(alias("cx", "cy"))]
    cursor: (i32, i32),
    #[doc(alias = "cdisp")]
    cursor_visible: bool,
}

/// The Tents puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Tents;

impl Game for Tents {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Tents";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::REQUIRE_RBUTTON.union(GameFlags::STYLUS_SUPPORT);
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            w: 8,
            h: 8,
            difficulty: Difficulty::Easy,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for size in [8, 10, 15] {
            for difficulty in Difficulty::ALL {
                menu.add_preset(
                    format!("{size}x{size} {}", difficulty.name()),
                    Params {
                        w: size,
                        h: size,
                        difficulty,
                    },
                );
            }
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        params.w = atoi(s.as_bytes());
        params.h = params.w;
        let mut rest = skip_digits(s.as_bytes());
        if let Some(h) = rest.strip_prefix(b"x") {
            params.h = atoi(h);
            rest = skip_digits(h);
        }
        if let [b'd', letter, ..] = rest {
            let mut all = Difficulty::ALL.into_iter();
            if let Some(difficulty) = all.find(|d| d.letter() == char::from(*letter)) {
                params.difficulty = difficulty;
            }
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = format!("{}x{}", params.w, params.h);
        if full {
            let _ = write!(s, "d{}", params.difficulty.letter());
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::choices("Difficulty", Difficulty::NAMES, params.difficulty as usize),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [w, h, difficulty] = config
            && let (Some(w), Some(h)) = (w.as_str(), h.as_str())
            && let Some(&difficulty) = difficulty.selected().and_then(|i| Difficulty::ALL.get(i))
        {
            Ok(Params {
                w: atoi(w.as_bytes()),
                h: atoi(h.as_bytes()),
                difficulty,
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        if params.w < 4 || params.h < 4 {
            Err(GameError::new(
                "Width and height must both be at least four",
            ))
        } else if params.w > (i32::MAX - 1) / params.h {
            Err(GameError::new(
                "Width times height must not be unreasonably large",
            ))
        } else {
            Ok(())
        }
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let size = params.size();
        let puzzle = generator::generate(size, params.difficulty, rng);
        let mut desc = encode_trees(&puzzle.squares);
        for number in &puzzle.numbers {
            let _ = write!(desc, ",{number}");
        }
        let mut aux = String::new();
        Self::encode_move(&solution(size, &puzzle.squares), &mut aux);
        NewDesc {
            desc,
            aux: Some(aux),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let size = params.size();
        let desc = desc.as_bytes();
        let end = desc.iter().position(|&c| c == b',').unwrap_or(desc.len());
        let (trees, mut rest) = desc.split_at(end);

        // The number of squares, with one more for the tree after the last.
        let mut area = 0_usize;
        for &c in trees {
            area += match c {
                b'_' => 1,
                b'a'..=b'y' => usize::from(c - b'a') + 2,
                b'z' => 25,
                b'!' | b'-' if (1..=size.area()).contains(&area) => 0,
                b'!' | b'-' => {
                    return Err(GameError::new("Tent or non-tent placed off the grid"));
                }
                _ => {
                    return Err(GameError::new("Invalid character in grid specification"));
                }
            };
        }
        if area <= size.area() {
            return Err(GameError::new("Not enough data to fill grid"));
        } else if area > size.area() + 1 {
            return Err(GameError::new("Too much data to fill grid"));
        }

        for _ in 0..size.w + size.h {
            rest = match rest {
                [] => {
                    return Err(GameError::new(
                        "Not enough numbers given after grid specification",
                    ));
                }
                [b',', number @ ..] => skip_digits(number),
                _ => return Err(GameError::new("Invalid character in number list")),
            };
        }
        if rest.is_empty() {
            Ok(())
        } else {
            Err(GameError::new(
                "Unexpected additional data at end of game description",
            ))
        }
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let size = params.size();
        let mut parts = desc.split(',');
        let mut squares = vec![Square::Blank; size.area()];
        let mut next = 0_usize;
        // Descriptions have passed `validate_desc`. The tree after the last square
        // is put nowhere.
        for c in parts.next().unwrap_or_default().bytes() {
            let (at, square) = match c {
                b'!' => (next.wrapping_sub(1), Square::Tent),
                b'-' => (next.wrapping_sub(1), Square::NonTent),
                b'z' => {
                    next += 25;
                    continue;
                }
                _ => {
                    // `_` is the character before `a`.
                    next += usize::from(c.saturating_sub(b'a' - 1)) + 1;
                    (next - 1, Square::Tree)
                }
            };
            if let Some(there) = squares.get_mut(at) {
                *there = square;
            }
        }
        let numbers = parts.map(|number| atoi(number.as_bytes()));
        let mut numbers: Vec<i32> = numbers.collect();
        numbers.resize(size.w + size.h, 0);
        State {
            size,
            squares,
            numbers: numbers.into(),
            completed: false,
            used_solve: false,
        }
    }

    fn solve(original: &State, _current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        if let Some(mv) = aux.and_then(|aux| Self::decode_move(original, aux).ok()) {
            return Ok(mv);
        }
        let Solution { outcome, squares } =
            solve(original, Difficulty::Tricky, &mut SolverLog::quiet());
        match outcome {
            Outcome::Solved => Ok(solution(original.size, &squares)),
            Outcome::Impossible => Err(GameError::new("This puzzle is not self-consistent")),
            Outcome::Stuck => Err(GameError::new(
                "Unable to find a unique solution for this puzzle",
            )),
        }
    }

    fn can_format_as_text_now(params: &Params) -> bool {
        params.w <= 1998 && params.h <= 1998
    }

    fn text_format(state: &State) -> Option<String> {
        Some(format_board(state))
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
            cursor: (0, 0),
            cursor_visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
        }
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        let ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) = button.kind else {
            return None;
        };
        if !button.mods.is_empty() || !ui.cursor_visible {
            return None;
        }
        match state.squares[state.size.square(ui.cursor)?] {
            Square::Blank if key == CursorKey::Select => Some("Tent"),
            Square::Blank => Some("Green"),
            Square::Tent | Square::NonTent => Some("Clear"),
            Square::Tree => None,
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
            ) => {
                let square = ds.square_at(x, y);
                if state.size.square(square).is_none() {
                    return MoveResult::Unused;
                }
                ui.drag = Some(Drag {
                    is_right: mouse == MouseButton::Right,
                    is_stylus: button.mods.contains(Modifiers::STYLUS),
                    start: square,
                    end: square,
                    is_inside: true,
                });
                ui.cursor_visible = false;
                MoveResult::UiUpdate
            }
            ButtonKind::Mouse(_, action @ (MouseAction::Drag | MouseAction::Release)) => {
                let Some(drag) = &mut ui.drag else {
                    return MoveResult::Unused;
                };
                let (x, y) = ds.square_at(x, y);
                drag.is_inside = state.size.square((x, y)).is_some();
                if drag.is_inside {
                    // Along the row or column in which the pointer is further away.
                    let start = drag.start;
                    drag.end = if x.abs_diff(start.0) < y.abs_diff(start.1) {
                        (start.0, y)
                    } else {
                        (x, start.1)
                    };
                }
                if action == MouseAction::Drag {
                    return MoveResult::UiUpdate;
                }
                let drag = *drag;
                ui.drag = None;
                let steps = if drag.is_inside {
                    drag_steps(state, &drag)
                } else {
                    Vec::new()
                };
                if steps.is_empty() {
                    MoveResult::UiUpdate
                } else {
                    MoveResult::Move(Move(steps))
                }
            }
            ButtonKind::Cursor(
                key @ (CursorKey::Up | CursorKey::Down | CursorKey::Left | CursorKey::Right),
            ) => {
                let from = ui.cursor;
                let ((x, y), visible) = (&mut ui.cursor, &mut ui.cursor_visible);
                let (w, h) = (state.size.w as i32, state.size.h as i32);
                let result = move_cursor(Button::cursor(key), x, y, w, h, false, Some(visible));

                let is_control = button.mods.contains(Modifiers::CTRL);
                if !is_control && !button.mods.contains(Modifiers::SHIFT) {
                    return result;
                }
                let to = Some(ui.cursor).filter(|&to| to != from);
                let steps: Vec<Step> = [Some(from), to]
                    .into_iter()
                    .flatten()
                    .filter(|&at| match state.at(at) {
                        Some(Square::Blank) => true,
                        Some(Square::Tent) => is_control,
                        _ => false,
                    })
                    .map(|(x, y)| Step::NonTent(x, y))
                    .collect();
                if steps.is_empty() {
                    result
                } else {
                    MoveResult::Move(Move(steps))
                }
            }
            ButtonKind::Cursor(_) if !ui.cursor_visible => {
                ui.cursor_visible = true;
                MoveResult::UiUpdate
            }
            ButtonKind::Cursor(_) | ButtonKind::Key('T' | 'N' | 'B') if ui.cursor_visible => {
                let square = match (button.kind, state.at(ui.cursor)) {
                    (_, None | Some(Square::Tree)) => return MoveResult::Unused,
                    (ButtonKind::Key('T'), _) => Square::Tent,
                    (ButtonKind::Key('N'), _) => Square::NonTent,
                    (ButtonKind::Cursor(key), Some(Square::Blank)) => {
                        if key == CursorKey::Select {
                            Square::Tent
                        } else {
                            Square::NonTent
                        }
                    }
                    _ => Square::Blank,
                };
                match Step::put(square, ui.cursor) {
                    Some(step) => MoveResult::Move(Move(vec![step])),
                    None => MoveResult::Unused,
                }
            }
            _ => MoveResult::Unused,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        for step in &mv.0 {
            let (at, square) = match *step {
                Step::Solve => {
                    state.used_solve = true;
                    for square in &mut state.squares {
                        if *square != Square::Tree {
                            *square = Square::NonTent;
                        }
                    }
                    continue;
                }
                Step::Clear(x, y) => ((x, y), Square::Blank),
                Step::Tent(x, y) => ((x, y), Square::Tent),
                Step::NonTent(x, y) => ((x, y), Square::NonTent),
            };
            let there = &mut state.squares[from.size.square(at)?];
            if *there == Square::Tree {
                return None;
            }
            *there = square;
        }
        state.completed |= board::is_solved(state.size, &state.squares, &state.numbers);
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        for (i, step) in mv.0.iter().enumerate() {
            if i > 0 {
                out.push(';');
            }
            let _ = match *step {
                Step::Solve => write!(out, "S"),
                Step::Clear(x, y) => write!(out, "B{x},{y}"),
                Step::Tent(x, y) => write!(out, "T{x},{y}"),
                Step::NonTent(x, y) => write!(out, "N{x},{y}"),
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
        Ok(Move(steps))
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let pixels = |squares: i32| {
            squares
                .saturating_mul(tilesize)
                .saturating_add(drawing::margins(tilesize))
        };
        (pixels(params.w), pixels(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(state.size)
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
        // Trees and tents go away in the first and the last third.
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
        Some(self.squares[self.size.square(position)?])
    }
}

/// What [`solve`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Solution {
    /// Whether there is one solution.
    pub outcome: Outcome,
    /// What the solver found out about each square, row by row.
    pub squares: Vec<Square>,
}

/// Solves a puzzle with the rules of a difficulty.
///
/// It starts from what is on the squares of `state`: give it the start of a
/// game, or it takes the player's tents and grass as given. The log gets the
/// text of C's `tentssolver -v`.
#[must_use]
pub fn solve(state: &State, difficulty: Difficulty, log: &mut SolverLog) -> Solution {
    let (outcome, squares) = solver::solve(
        state.size,
        &state.squares,
        &state.numbers,
        Some(difficulty),
        log,
    );
    Solution { outcome, squares }
}

/// The move that solves a puzzle, from where the tents are.
fn solution(size: Size, squares: &[Square]) -> Move {
    let tents = (0..squares.len())
        .filter(|&i| squares[i] == Square::Tent)
        .map(|i| {
            let (x, y) = size.position(i);
            Step::Tent(x as i32, y as i32)
        });
    Move([Step::Solve].into_iter().chain(tents).collect())
}

/// The steps that a drag makes when the button is let go.
fn drag_steps(state: &State, drag: &Drag) -> Vec<Step> {
    let (first, last) = drag.range();
    let mut steps = Vec::new();
    for y in first.1..=last.1 {
        for x in first.0..=last.0 {
            if let Some(old) = state.at((x, y)) {
                let new = drag.result((x, y), old);
                if new != old {
                    steps.extend(Step::put(new, (x, y)));
                }
            }
        }
    }
    steps
}

/// Writes where the trees are: `a` to `y` for 1 to 25 other squares and then a
/// tree, `_` for a tree at once, and `z` for 25 other squares. The last letter
/// puts a tree after the last square.
fn encode_trees(squares: &[Square]) -> String {
    let mut out = String::new();
    let mut run = 0_u8;
    for square in squares.iter().chain([&Square::Tree]) {
        if *square == Square::Tree {
            out.push(match run {
                0 => '_',
                _ => char::from(b'a' - 1 + run),
            });
            run = 0;
        } else {
            run += 1;
            if run > 25 {
                out.push('z');
                run -= 25;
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
        b'B' => Some((Step::Clear(x, y), rest)),
        b'T' => Some((Step::Tent(x, y), rest)),
        b'N' => Some((Step::NonTent(x, y), rest)),
        _ => None,
    }
}

/// The width and height of a square as text.
const TEXT_SQUARE: (usize, usize) = (4, 2);

/// Draws the board with characters, and the numbers to its right and below.
#[doc(alias = "game_text_format")]
fn format_board(state: &State) -> String {
    let Size { w, h } = state.size;
    let (cell_w, cell_h) = TEXT_SQUARE;
    let line = (w + 1) * cell_w + 2;
    let end = line * ((h + 1) * cell_h + 1);
    // C's last line is one character shorter than the others.
    let mut board = vec![b' '; end - 1];
    for y in 0..=h {
        for x in 0..=w {
            let corner = y * cell_h * line + x * cell_w;
            let middle = corner + line + cell_w / 2;
            let number = match (x == w, y == h) {
                (true, true) => None,
                (true, false) => Some(state.numbers[w + y]),
                (false, true) => Some(state.numbers[x]),
                (false, false) => {
                    match state.squares[y * w + x] {
                        Square::Blank => board[middle] = b'.',
                        Square::Tree => board[middle] = b'T',
                        Square::Tent => board[middle - 1..=middle + 1].copy_from_slice(br"//\"),
                        Square::NonTent => {}
                    }
                    None
                }
            };
            // A number too large for C's `int` can be negative.
            let digit = |number: i32| (i32::from(b'0') + number % 10) as u8;
            match number {
                Some(number) if number < 100 => {
                    board[middle] = digit(number);
                    if number >= 10 {
                        board[middle - 1] = digit(number / 10);
                    }
                }
                Some(number) if number < 1000 => {
                    board[middle + 1] = digit(number);
                    board[middle] = digit(number / 10);
                    board[middle - 1] = digit(number / 100);
                }
                _ => {}
            }
            board[corner] = b'+';
            board[corner + 1..corner + cell_w].fill(b'-');
            board[corner + line] = b'|';
        }
        for (row, edge) in [(0, b'+'), (1, if y < h { b'|' } else { b' ' })] {
            let last = (y * cell_h + row + 1) * line - 1;
            board[last - 1] = edge;
            board[last] = b'\n';
        }
    }
    let bottom = end - line;
    board[bottom..bottom + w * cell_w].fill(b'-');
    for x in 0..=w {
        board[bottom + x * cell_w] = b'+';
    }
    if let Some(last) = board.last_mut() {
        *last = b'\n';
    }
    board.into_iter().map(char::from).collect()
}
