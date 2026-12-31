//! Port of third_party/puzzles-c/pearl.c (upstream 616da16).
//!
//! Pearl (Nikoli's Masyu): draw one closed loop through the centres of squares. At a black
//! circle it turns, and goes straight through the squares before and after. At a white one
//! it goes straight on, and turns in the square before, after, or both.
//!
//! A left click near an edge of a square draws a line across it or takes one away, and a
//! right click marks that there is none. A drag draws a longer line. It can close a loop,
//! and going back shortens it. With the keyboard, Enter begins and ends a drag; Ctrl and
//! an arrow key draw a line, and Shift and an arrow key mark that there is none.
//!
//! The preference "Loopy-style" draws lines between circles and dots instead of between
//! the centres of squares.
//!
//! The solver can explain what it does (C's `pearlsolver -v`) through a [`SolverLog`],
//! which the game itself keeps quiet.
//!
//! Known C behaviour kept as is:
//! * a solved game stays solved, also when lines change;
//! * the generator never takes away black clues, as it tries the white ones twice instead;
//! * Solve takes away all lines if the solver can't finish the puzzle. That is possible for
//!   a game ID with a description, as the solution isn't known then.

//!
//! Different from C:
//! * from 49 pixels a tile, the grid's lines, crosses and the outlines of circles get
//!   wider;
//! * black circles, outlines and crosses have colours of their own (see [`Col`]);
//! * a drag can close a loop that goes through all squares. C writes past the end of its
//!   list of squares then;
//! * a save file can have lines or marks with only one half. Moves that go wrong because of
//!   them do nothing, where C aborts.

mod board;
mod drag;
mod drawing;
mod generator;
mod solver;

use std::cmp::Ordering;
use std::fmt::Write as _;
use std::rc::Rc;

use board::{Puzzle, Wrong};
use drag::Drag;
use drawing::Layout;
use puzzles_core::button::{Button, ButtonKind, CursorKey, Modifiers, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::Drawing;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

pub use board::{Clue, Dir, Dirs};
pub use drawing::DrawState;
pub use solver::Outcome;

const PREFERRED_TILE_SIZE: i32 = 31;
/// In seconds.
const FLASH_TIME: f32 = 0.5;

puzzles_core::palette! {
    /// Pearl's colours.
    pub enum Col {
        Background => Role(Background),
        /// The square with the keyboard cursor.
        #[doc(alias = "COL_CURSOR_BACKGROUND")]
        CursorSquare => Specific("cursor_square"),
        /// Lines.
        Line => Role(Ink),
        /// White circles.
        Straight => Specific("straight"),
        /// Wrong lines, and the rings around wrong circles.
        Error => Role(Error),
        Grid => Role(Grid),
        /// Lines and circles in some frames of the flash.
        Flash => Specific("flash"),
        /// Lines that a drag draws.
        #[doc(alias = "COL_DRAGON")]
        DragOn => Specific("drag_on"),
        /// Lines that a drag takes away.
        #[doc(alias = "COL_DRAGOFF")]
        DragOff => Specific("drag_off"),
        /// Black circles. C draws them, the outlines and the crosses in `COL_BLACK`, as
        /// lines.
        Corner => Specific("corner"),
        CornerOutline => Specific("corner_outline"),
        StraightOutline => Specific("straight_outline"),
        /// The marks that there is no line.
        Cross => Role(Ink),
    }
}

/// How hard a puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// It takes looking at the squares next to each other.
    Easy,
    /// It also takes seeing which lines would close a loop too early.
    Tricky,
}

impl Difficulty {
    const ALL: [Self; 2] = [Self::Easy, Self::Tricky];
    #[doc(alias = "pearl_diffnames")]
    const NAMES: &'static [&'static str] = &["Easy", "Tricky"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The letter in parameter strings.
    #[doc(alias = "pearl_diffchars")]
    const fn letter(self) -> char {
        match self {
            Self::Easy => 'e',
            Self::Tricky => 't',
        }
    }
}

/// The size of the grid, and how to make puzzles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Columns, at least 5.
    pub w: i32,
    /// Rows, at least 5.
    pub h: i32,
    /// How hard the puzzle is.
    pub difficulty: Difficulty,
    /// Give all possible clues, without checking that there is only one solution.
    #[doc(alias = "nosolve")]
    pub allows_unsoluble: bool,
}

/// A position.
#[derive(Clone, Debug)]
pub struct State {
    puzzle: Rc<Puzzle>,
    /// The lines from the centre of each square.
    lines: Vec<Dirs>,
    /// The sides of each square that are marked to have no line.
    marks: Vec<Dirs>,
    #[doc(alias = "errors")]
    wrong: Vec<Wrong>,
    /// The puzzle was solved, now or before.
    completed: bool,
    /// The player used Solve.
    used_solve: bool,
}

impl State {
    /// Draws the lines that are known, and takes away those with only one half.
    fn draw_known(&mut self, known: &[Option<Dirs>]) {
        for (lines, known) in self.lines.iter_mut().zip(known) {
            if let Some(known) = *known {
                *lines = known;
            }
        }
        for square in 0..self.lines.len() {
            for dir in self.lines[square].iter() {
                let next = self.puzzle.beside(square, dir);
                if !next.is_some_and(|next| self.lines[next].contains(dir.opposite())) {
                    self.lines[square].remove(dir);
                }
            }
        }
    }
}

/// Solves a puzzle with the rules of a difficulty, whatever lines are there already.
///
/// Returns how that ended, and the position with the lines that were found.
/// [`Outcome::Ambiguous`] at [`Difficulty::Tricky`] can also mean that the puzzle takes
/// more than this solver knows. The log gets the text of C's `pearlsolver -v`, without the
/// result.
#[must_use]
pub fn solve(state: &State, difficulty: Difficulty, log: &mut SolverLog) -> (Outcome, State) {
    let (outcome, known) = solver::solve(&state.puzzle, difficulty, log);
    let mut state = state.clone();
    state.draw_known(&known);
    (outcome, state)
}

/// How the puzzle looks, which is a preference.
#[doc(alias = "gui_style")]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Style {
    /// Circles and lines are in squares.
    #[doc(alias = "GUI_MASYU")]
    Traditional,
    /// Circles are where the grid's lines cross, and the loop goes along these lines.
    #[doc(alias = "GUI_LOOPY")]
    Loopy,
}

/// A drag, the keyboard cursor and the preference.
#[derive(Clone, Debug)]
pub struct Ui {
    drag: Option<Drag>,
    /// Column and row.
    #[doc(alias("curx", "cury"))]
    cursor: (i32, i32),
    #[doc(alias = "cursor_active")]
    is_cursor_visible: bool,
    style: Style,
}

/// How a move changes the lines or marks of a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Change {
    /// Draws lines (`L`).
    Add,
    /// Takes lines away (`N`).
    Remove,
    /// Takes all lines away, and draws others (`R`).
    Replace,
    /// Draws lines that aren't there, and takes away those that are (`F`).
    Flip,
    /// Marks sides that have no mark, and takes it away from those that have one (`M`).
    Mark,
}

impl Change {
    const ALL: [Self; 5] = [
        Self::Add,
        Self::Remove,
        Self::Replace,
        Self::Flip,
        Self::Mark,
    ];

    const fn letter(self) -> char {
        match self {
            Self::Add => 'L',
            Self::Remove => 'N',
            Self::Replace => 'R',
            Self::Flip => 'F',
            Self::Mark => 'M',
        }
    }
}

/// A part of a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The move is the solver's (`S`).
    Solve,
    /// Draws all lines that the solver can find (`H`). It is always the last step.
    Hint,
    /// Changes one square, such as `F1,3,4`: the letter, the number of the directions,
    /// column and row.
    Change(Change, Dirs, (i32, i32)),
}

/// A move: steps with `;` in between.
///
/// A line belongs to two squares, so there are two steps for each.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move(pub Vec<Step>);

/// Reads the clues of a description.
fn parse_desc(params: &Params, desc: &str) -> Result<Vec<Option<Clue>>, GameError> {
    let area = params.w as usize * params.h as usize;
    let mut clues = Vec::new();
    let mut count = 0;
    for c in desc.bytes() {
        let (clue, length) = match c {
            b'a'..=b'z' => (None, usize::from(c - b'a') + 1),
            b'B' => (Some(Clue::Corner), 1),
            b'W' => (Some(Clue::Straight), 1),
            _ => return Err(GameError::new("unrecognised character in string")),
        };
        count += length;
        if count <= area {
            clues.extend(std::iter::repeat_n(clue, length));
        }
    }
    match count.cmp(&area) {
        Ordering::Greater => Err(GameError::new("string too long")),
        Ordering::Less => Err(GameError::new("string too short")),
        Ordering::Equal => Ok(clues),
    }
}

/// Writes clues as letters, with `a` to `z` for 1 to 26 squares without one.
fn encode_clues(clues: &[Option<Clue>]) -> String {
    let mut desc = String::new();
    for run in clues.chunk_by(|a, b| a.is_none() && b.is_none()) {
        match run[0] {
            Some(Clue::Corner) => desc.push('B'),
            Some(Clue::Straight) => desc.push('W'),
            None => {
                let letter = |part: &[_]| char::from(b'a' - 1 + part.len() as u8);
                desc.extend(run.chunks(26).map(letter));
            }
        }
    }
    desc
}

/// See the [module docs](self).
#[derive(Debug)]
pub struct Pearl;

impl Game for Pearl {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Pearl";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            w: 8,
            h: 8,
            difficulty: Difficulty::Tricky,
            allows_unsoluble: false,
        }
    }

    #[doc(alias = "pearl_presets")]
    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (w, h) in [(6, 6), (8, 8), (10, 10), (12, 8)] {
            for difficulty in Difficulty::ALL {
                menu.add_preset(
                    format!("{w}x{h} {}", difficulty.name()),
                    Params {
                        w,
                        h,
                        difficulty,
                        allows_unsoluble: false,
                    },
                );
            }
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let s = s.as_bytes();
        params.w = atoi(s);
        params.h = params.w;
        let mut rest = skip_digits(s);
        if let Some(after) = rest.strip_prefix(b"x") {
            params.h = atoi(after);
            rest = skip_digits(after);
        }
        params.difficulty = Difficulty::Easy;
        if let Some(after) = rest.strip_prefix(b"d") {
            let mut all = Difficulty::ALL.into_iter();
            let letter = after.first().map(|&c| char::from(c));
            if let Some(difficulty) = all.find(|d| Some(d.letter()) == letter) {
                params.difficulty = difficulty;
            }
            rest = after.get(1..).unwrap_or_default();
        }
        params.allows_unsoluble = rest.starts_with(b"n");
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = format!("{}x{}", params.w, params.h);
        if full {
            s.push('d');
            s.push(params.difficulty.letter());
            if params.allows_unsoluble {
                s.push('n');
            }
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::choices("Difficulty", Difficulty::NAMES, params.difficulty as usize),
            ConfigItem::boolean("Allow unsoluble", params.allows_unsoluble),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [w, h, difficulty, allows_unsoluble] = config
            && let (Some(w), Some(h)) = (w.as_str(), h.as_str())
            && let Some(&difficulty) = difficulty.selected().and_then(|i| Difficulty::ALL.get(i))
            && let Some(allows_unsoluble) = allows_unsoluble.as_bool()
        {
            Ok(Params {
                w: atoi(w.as_bytes()),
                h: atoi(h.as_bytes()),
                difficulty,
                allows_unsoluble,
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        Err(GameError::new(if params.w < 5 {
            "Width must be at least five"
        } else if params.h < 5 {
            "Height must be at least five"
        } else if params.w > i32::MAX / params.h {
            "Width times height must not be unreasonably large"
        } else if params.difficulty >= Difficulty::Tricky && params.w == 5 && params.h == 5 {
            "Width or height must be at least six for Tricky"
        } else {
            return Ok(());
        }))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let Ok((puzzle, lines)) = generator::generate(params, rng) else {
            // Every size that is valid has a grid.
            return NewDesc::new("");
        };
        let digit = |lines: Dirs| char::from(b"0123456789ABCDEF"[usize::from(lines.number())]);
        NewDesc {
            desc: encode_clues(&puzzle.clues),
            aux: Some(lines.into_iter().map(digit).collect()),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        parse_desc(params, desc).map(drop)
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let (w, h) = (params.w as usize, params.h as usize);
        let clues = parse_desc(params, desc).unwrap_or_else(|_| vec![None; w * h]);
        State {
            puzzle: Rc::new(Puzzle { w, h, clues }),
            lines: vec![Dirs::NONE; w * h],
            marks: vec![Dirs::NONE; w * h],
            wrong: vec![Wrong::default(); w * h],
            completed: false,
            used_solve: false,
        }
    }

    // C: pearl.c, solve_game() and solve_for_diff()
    fn solve(original: &State, current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        let solved = if let Some(aux) = aux {
            let lines = aux.bytes().map(|c| match c {
                b'0'..=b'9' => Dirs::from_number(i32::from(c - b'0')),
                b'A'..=b'F' => Dirs::from_number(i32::from(c - b'A') + 10),
                _ => None,
            });
            let lines: Option<Vec<_>> = lines.collect();
            // Only a changed save file has a solution of another size.
            lines
                .filter(|lines| lines.len() == original.lines.len())
                .ok_or(GameError::new("invalid char in aux"))?
        } else {
            match solve(original, Difficulty::Tricky, &mut SolverLog::quiet()) {
                (Outcome::Impossible, _) => {
                    return Err(GameError::new("Unable to find solution"));
                }
                (Outcome::Solved, solved) => solved.lines,
                (Outcome::Ambiguous, _) => original.lines.clone(),
            }
        };
        let changes = solved
            .iter()
            .zip(&current.lines)
            .enumerate()
            .filter(|(_, (solved, current))| solved != current)
            .map(|(square, (&solved, _))| {
                Step::Change(Change::Replace, solved, original.puzzle.position(square))
            });
        Ok(Move([Step::Solve].into_iter().chain(changes).collect()))
    }

    fn text_format(state: &State) -> Option<String> {
        Some(format_grid(state))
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
            is_cursor_visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
            style: if env_bool("PEARL_GUI_LOOPY").unwrap_or(false) {
                Style::Loopy
            } else {
                Style::Traditional
            },
        }
    }

    fn prefs(ui: &Ui) -> Vec<ConfigItem> {
        vec![ConfigItem {
            name: "Puzzle appearance",
            keyword: Some("appearance"),
            value: ConfigValue::Choices {
                names: &["Traditional", "Loopy-style"],
                keywords: Some(&["traditional", "loopy"]),
                selected: ui.style as usize,
            },
        }]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        ui.style = match config.first().and_then(ConfigItem::selected) {
            Some(0) => Style::Traditional,
            Some(1) => Style::Loopy,
            _ => return,
        };
    }

    fn current_key_label(ui: &Ui, _state: &State, button: Button) -> Option<&'static str> {
        if !ui.is_cursor_visible || !button.mods.is_empty() {
            return None;
        }
        match (button.kind, &ui.drag) {
            (ButtonKind::Cursor(CursorKey::Select), None) => Some("Start"),
            (ButtonKind::Cursor(CursorKey::Select), Some(_)) => Some("Stop"),
            (ButtonKind::Cursor(CursorKey::Select2), Some(_)) => Some("Cancel"),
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
        match press(state, ui, ds.layout(ui.style), (x, y), button) {
            // With lines or marks that have only one half, from an odd save file, C makes
            // moves that it refuses itself, and aborts.
            MoveResult::Move(mv)
                if Self::execute_move(&mut GameCtx::new(), state, &mv).is_none() =>
            {
                MoveResult::UiUpdate
            }
            result => result,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        for &step in &mv.0 {
            match step {
                Step::Solve => state.used_solve = true,
                Step::Hint => {
                    let log = &mut SolverLog::quiet();
                    state = solve(&state, Difficulty::Tricky, log).1;
                    for (marks, &lines) in state.marks.iter_mut().zip(&state.lines) {
                        marks.remove_all(lines);
                    }
                }
                Step::Change(change, dirs, at) => {
                    let square = state.puzzle.square_at(at)?;
                    let lines = &mut state.lines[square];
                    let marks = &mut state.marks[square];
                    match change {
                        Change::Add => lines.insert_all(dirs),
                        Change::Remove => lines.remove_all(dirs),
                        Change::Replace => {
                            *lines = dirs;
                            marks.remove_all(dirs);
                        }
                        Change::Flip => lines.toggle_all(dirs),
                        Change::Mark => marks.toggle_all(dirs),
                    }
                    // A line can't cross a mark.
                    if dirs
                        .iter()
                        .any(|dir| lines.contains(dir) && marks.contains(dir))
                    {
                        return None;
                    }
                }
            }
        }
        let check = board::check(&state.puzzle, &state.lines)?;
        state.wrong = check.wrong;
        state.completed |= check.is_solved;
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        for (i, step) in mv.0.iter().enumerate() {
            if i > 0 {
                out.push(';');
            }
            match step {
                Step::Solve => out.push('S'),
                Step::Hint => out.push('H'),
                Step::Change(change, dirs, (x, y)) => {
                    let _ = write!(out, "{}{},{x},{y}", change.letter(), dirs.number());
                }
            }
        }
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        let mut steps = Vec::new();
        let mut rest = text.as_bytes();
        while let Some((&letter, after)) = rest.split_first() {
            let (step, after) = match letter {
                b'S' => (Step::Solve, after),
                b'H' if after.is_empty() => (Step::Hint, after),
                _ => {
                    let mut all = Change::ALL.into_iter();
                    let change = all.find(|change| change.letter() == char::from(letter));
                    let change = change.ok_or(MoveParseError)?;
                    let (dirs, at, after) = scan_change(after).ok_or(MoveParseError)?;
                    if !state.puzzle.contains(at) {
                        return Err(MoveParseError);
                    }
                    (Step::Change(change, dirs, at), after)
                }
            };
            steps.push(step);
            // The last one may have a `;` after it too.
            rest = match after {
                [b';', after @ ..] => after,
                [] => after,
                _ => return Err(MoveParseError),
            };
        }
        Ok(Move(steps))
    }

    fn compute_size(params: &Params, tilesize: i32, ui: &Ui) -> (i32, i32) {
        let layout = Layout::new(tilesize, ui.style);
        (layout.length(params.w), layout.length(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(state.lines.len())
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

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        ui.is_cursor_visible
            .then(|| ds.layout(ui.style).square_rect(ui.cursor))
    }
}

/// Handles a click, a part of a drag, or a key.
#[doc(alias = "interpret_move")]
fn press(
    state: &State,
    ui: &mut Ui,
    layout: Layout,
    at: (i32, i32),
    button: Button,
) -> MoveResult<Move> {
    let square = state.puzzle.square_at(layout.square_at(at));
    match button.kind {
        ButtonKind::Mouse(_, MouseAction::Press) => {
            ui.is_cursor_visible = false;
            ui.drag = square.map(|square| Drag::new(square, at));
            MoveResult::UiUpdate
        }
        ButtonKind::Mouse(MouseButton::Left, MouseAction::Drag) => match &mut ui.drag {
            Some(drag) => {
                if let Some(square) = square {
                    drag.go_to(state, square);
                }
                MoveResult::UiUpdate
            }
            None => MoveResult::Unused,
        },
        ButtonKind::Mouse(mouse, MouseAction::Release) => match ui.drag.take() {
            Some(drag) => end_drag(state, layout, &drag, mouse == MouseButton::Left),
            None => MoveResult::Unused,
        },
        ButtonKind::Cursor(CursorKey::Select | CursorKey::Select2) if !ui.is_cursor_visible => {
            ui.is_cursor_visible = true;
            MoveResult::UiUpdate
        }
        ButtonKind::Cursor(CursorKey::Select) => {
            if let Some(drag) = ui.drag.take() {
                return end_drag(state, layout, &drag, false);
            }
            let square = state.puzzle.square_at(ui.cursor);
            ui.drag = square.map(|square| Drag::new(square, layout.centre(ui.cursor)));
            MoveResult::UiUpdate
        }
        ButtonKind::Cursor(CursorKey::Select2) | ButtonKind::Key('\x1b' | '\x08') => {
            match ui.drag.take() {
                Some(_) => MoveResult::UiUpdate,
                None => MoveResult::NoEffect,
            }
        }
        ButtonKind::Cursor(key) => press_arrow(state, ui, key, button.mods),
        ButtonKind::Key('h' | 'H') => MoveResult::Move(Move(vec![Step::Hint])),
        _ => MoveResult::Unused,
    }
}

/// Moves the cursor, with Ctrl drawing a line and with Shift marking that there is none.
fn press_arrow(state: &State, ui: &mut Ui, key: CursorKey, mods: Modifiers) -> MoveResult<Move> {
    if !ui.is_cursor_visible {
        ui.is_cursor_visible = true;
        return MoveResult::UiUpdate;
    }
    let puzzle = &state.puzzle;
    let step = |cursor: &mut (i32, i32)| {
        let (w, h) = (puzzle.w as i32, puzzle.h as i32);
        let (x, y) = cursor;
        move_cursor::<Move>(Button::cursor(key), x, y, w, h, false, None);
    };
    let has_ctrl = mods.contains(Modifiers::CTRL);
    let has_shift = mods.contains(Modifiers::SHIFT);
    if !has_ctrl && !has_shift {
        step(&mut ui.cursor);
        if let (Some(drag), Some(square)) = (&mut ui.drag, puzzle.square_at(ui.cursor)) {
            drag.go_to(state, square);
        }
        return MoveResult::UiUpdate;
    }
    if ui.drag.as_ref().is_some_and(|drag| drag.has_moved) {
        return MoveResult::NoEffect;
    }
    ui.drag = None;
    let dir = match key {
        CursorKey::Down => Dir::Down,
        CursorKey::Up => Dir::Up,
        CursorKey::Left => Dir::Left,
        _ => Dir::Right,
    };
    let result = change_link(state, ui.cursor, dir, has_ctrl);
    if has_ctrl && !has_shift && matches!(result, MoveResult::Move(_)) {
        step(&mut ui.cursor);
    }
    result
}

/// Ends a drag, which can also be a click. Only a click with the left button is a line.
fn end_drag(state: &State, layout: Layout, drag: &Drag, is_left: bool) -> MoveResult<Move> {
    let puzzle = &state.puzzle;
    if drag.has_moved {
        let mut steps = Vec::new();
        for flip in drag.flips(puzzle, &state.lines) {
            for (square, dir) in [(flip.from, flip.dir), (flip.to, flip.dir.opposite())] {
                let at = puzzle.position(square);
                steps.push(Step::Change(Change::Flip, Dirs::of(dir), at));
            }
        }
        return if steps.is_empty() {
            MoveResult::UiUpdate
        } else {
            MoveResult::Move(Move(steps))
        };
    }
    // A click counts where the button was pressed, which is easier to aim than letting go.
    let (x, y) = drag.clicked;
    let at = layout.square_at((x, y));
    let (cx, cy) = layout.centre(at);
    let (dx, dy) = (x - cx, y - cy);
    if dx.abs().max(dy.abs()) < layout.tile / 4 {
        return MoveResult::UiUpdate;
    }
    let dir = match (dx.abs() < dy.abs(), dx < 0, dy < 0) {
        (true, _, true) => Dir::Up,
        (true, _, false) => Dir::Down,
        (false, true, _) => Dir::Left,
        (false, false, _) => Dir::Right,
    };
    change_link(state, at, dir, is_left)
}

/// Flips the line or the mark between a square and the next in a direction.
///
/// Nothing happens at the edge of the grid, or if the other of the two is there.
#[doc(alias = "mark_in_direction")]
fn change_link(state: &State, at: (i32, i32), dir: Dir, is_line: bool) -> MoveResult<Move> {
    let puzzle = &state.puzzle;
    let ends = puzzle.square_at(at).and_then(|square| {
        let next = puzzle.beside(square, dir)?;
        Some([(square, dir), (next, dir.opposite())])
    });
    let Some(ends) = ends else {
        return MoveResult::UiUpdate;
    };
    let (change, others) = if is_line {
        (Change::Flip, &state.marks)
    } else {
        (Change::Mark, &state.lines)
    };
    if ends
        .iter()
        .any(|&(square, dir)| others[square].contains(dir))
    {
        return MoveResult::UiUpdate;
    }
    let steps =
        ends.map(|(square, dir)| Step::Change(change, Dirs::of(dir), puzzle.position(square)));
    MoveResult::Move(Move(steps.to_vec()))
}

/// Reads the numbers of a change, and returns them with what comes after.
fn scan_change(text: &[u8]) -> Option<(Dirs, (i32, i32), &[u8])> {
    let (dirs, rest) = scan_int(text)?;
    let (x, rest) = scan_int(rest.strip_prefix(b",")?)?;
    let (y, rest) = scan_int(rest.strip_prefix(b",")?)?;
    Some((Dirs::from_number(dirs)?, (x, y), rest))
}

/// Draws the grid with characters: squares as `+`, `B` and `W` with lines and `x` marks in
/// between.
#[doc(alias = "game_text_format")]
fn format_grid(state: &State) -> String {
    let puzzle = &state.puzzle;
    // C also shows lines and marks that only the second of two squares has.
    let link = |sets: &[Dirs], square: usize, dir: Dir| {
        puzzle
            .beside(square, dir)
            .is_some_and(|next| sets[square].contains(dir) || sets[next].contains(dir.opposite()))
    };
    let mut out = String::new();
    for y in 0..puzzle.h {
        let row = y * puzzle.w..(y + 1) * puzzle.w;
        for square in row.clone() {
            out.push(match puzzle.clues[square] {
                None => '+',
                Some(Clue::Corner) => 'B',
                Some(Clue::Straight) => 'W',
            });
            if square + 1 < row.end {
                let line = if link(&state.lines, square, Dir::Right) {
                    '-'
                } else {
                    ' '
                };
                let has_mark = link(&state.marks, square, Dir::Right);
                out.extend([line, if has_mark { 'x' } else { line }, line]);
            }
        }
        out.push('\n');
        if y + 1 < puzzle.h {
            for square in row.clone() {
                out.push(if link(&state.marks, square, Dir::Down) {
                    'x'
                } else if link(&state.lines, square, Dir::Down) {
                    '|'
                } else {
                    ' '
                });
                if square + 1 < row.end {
                    out.push_str("   ");
                }
            }
            out.push('\n');
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Its only solution goes through all 42 squares.
    const PUZZLE: &str = "7x6dt:cWbBWfWBbWfWkBBbB";

    fn game(id: &str) -> (Params, State) {
        let (params, desc) = id.split_once(':').expect("a description");
        let mut p = Pearl::default_params();
        Pearl::decode_params(&mut p, params);
        Pearl::validate_params(&p, true).expect("valid parameters");
        Pearl::validate_desc(&p, desc).expect("a valid description");
        (p, Pearl::new_game(&mut GameCtx::new(), &p, desc))
    }

    fn play(state: &State, text: &str) -> State {
        let mv = Pearl::decode_move(state, text).expect("a valid move");
        Pearl::execute_move(&mut GameCtx::new(), state, &mv).expect("a legal move")
    }

    /// Drags from square to square with the left button. Returns the position after it.
    fn drag(p: &Params, state: &State, squares: &[(i32, i32)]) -> State {
        let mut ui = Pearl::new_ui(Some(state));
        let mut ds = Pearl::new_drawstate(state);
        Pearl::set_size(&mut ds, p, 31);
        let mut result = MoveResult::Unused;
        let actions = std::iter::once(MouseAction::Press)
            .chain(std::iter::repeat_n(MouseAction::Drag, squares.len() - 1))
            .chain([MouseAction::Release]);
        let last = squares[squares.len() - 1];
        for (action, &square) in actions.zip(squares.iter().chain([&last])) {
            let (x, y) = ds.layout(ui.style).centre(square);
            let button = Button::mouse(MouseButton::Left, action);
            result = Pearl::interpret_move(state, &mut ui, &ds, x, y, button);
        }
        match result {
            MoveResult::Move(mv) => {
                Pearl::execute_move(&mut GameCtx::new(), state, &mv).expect("a legal move")
            }
            _ => state.clone(),
        }
    }

    fn count(state: &State) -> u32 {
        state.lines.iter().map(|lines| lines.len()).sum::<u32>() / 2
    }

    #[test]
    fn a_drag_can_go_back() {
        let (p, state) = game("5x5de:y");
        assert_eq!(count(&drag(&p, &state, &[(0, 0), (3, 0), (1, 0)])), 1);
        // Back at the start it does nothing, not even as a click.
        assert_eq!(count(&drag(&p, &state, &[(0, 0), (1, 0), (0, 0)])), 0);
    }

    #[test]
    fn a_drag_can_close_a_loop() {
        let (p, state) = game("5x5de:y");
        let square = [(0, 0), (1, 0), (1, 1), (0, 1), (0, 0)];
        let state = drag(&p, &state, &square);
        assert_eq!(count(&state), 4);
        assert!(state.completed);
        // From a square with two lines, a second loop would give it four.
        let other = [(1, 1), (2, 1), (2, 2), (1, 2), (1, 1)];
        assert_eq!(count(&drag(&p, &state, &other)), 4);
    }

    #[test]
    fn a_drag_takes_lines_away_until_it_draws() {
        let (p, state) = game("5x5de:y");
        let state = drag(&p, &state, &[(0, 0), (2, 0)]);
        assert_eq!(count(&drag(&p, &state, &[(0, 0), (2, 0)])), 0);
        // The first line goes. The one after a new line stays.
        let state = drag(&p, &state, &[(3, 1), (3, 0)]);
        let after = drag(&p, &state, &[(1, 0), (2, 0), (3, 0), (3, 1)]);
        assert_eq!(count(&after), 3);
    }

    #[test]
    fn a_drag_stops_at_marks() {
        let (p, state) = game("5x5de:y");
        let state = play(&state, "M1,1,0;M4,2,0");
        assert_eq!(count(&drag(&p, &state, &[(0, 0), (4, 0)])), 1);
    }

    /// C has no room for this in a drag.
    #[test]
    fn a_drag_can_go_through_all_squares() {
        let (p, state) = game("5x6den:zd");
        let mut path = vec![(0, 0), (4, 0)];
        for y in [1, 3, 5] {
            path.extend([(4, y), (1, y)]);
            if y < 5 {
                path.extend([(1, y + 1), (4, y + 1)]);
            }
        }
        path.extend([(0, 5), (0, 0)]);
        let state = drag(&p, &state, &path);
        assert_eq!(count(&state), 30);
        assert!(state.completed);
    }

    #[test]
    fn the_shorter_loop_is_wrong() {
        let (p, state) = game("6x6de:zj");
        let state = drag(&p, &state, &[(0, 0), (1, 0), (1, 1), (0, 1), (0, 0)]);
        let state = drag(&p, &state, &[(3, 0), (5, 0), (5, 1), (3, 1), (3, 0)]);
        let wrong = state.wrong.iter().enumerate();
        let wrong = wrong.filter(|(_, wrong)| !wrong.lines.is_empty());
        let wrong: Vec<usize> = wrong.map(|(square, _)| square).collect();
        assert_eq!(wrong, [0, 1, 6, 7]);
    }

    #[test]
    fn solving_and_hints_finish_the_puzzle() {
        let (_, state) = game(PUZZLE);
        let (outcome, _) = solve(&state, Difficulty::Easy, &mut SolverLog::quiet());
        assert_eq!(outcome, Outcome::Ambiguous);
        let hint = play(&state, "M1,1,0;M4,2,0;H");
        assert!(hint.completed && !hint.used_solve);

        let marked = play(&state, "F1,4,4;F4,5,4;F1,0,3;F4,1,3");
        let mv = Pearl::solve(&state, &marked, None).expect("a solution");
        let mut text = String::new();
        Pearl::encode_move(&mv, &mut text);
        assert!(text.starts_with("S;R9,0,0;"), "{text}");
        let solved = play(&marked, &text);
        assert!(solved.completed && solved.used_solve);
        assert_eq!(count(&solved), 42);
    }

    #[test]
    fn impossible_puzzles_have_no_solution() {
        // White circles in a corner.
        let (_, state) = game("5x5de:Wx");
        assert!(Pearl::solve(&state, &state, None).is_err());
    }

    #[test]
    fn bad_moves_are_refused() {
        let (_, state) = game("5x5de:y");
        for text in [
            "F1,5,0", "F16,0,0", "F-1,0,0", "F1,0", "F1,0,0x", ";", "SH", "H;", "f1,0,0",
        ] {
            assert!(Pearl::decode_move(&state, text).is_err(), "{text}");
        }
        // Half a line, a line off the grid, and a line across a mark.
        for text in ["F1,0,0", "F8,0,4", "F1,4,0", "M1,0,0;F1,0,0;F4,1,0"] {
            let mv = Pearl::decode_move(&state, text).expect("a valid move");
            let after = Pearl::execute_move(&mut GameCtx::new(), &state, &mv);
            assert!(after.is_none(), "{text}");
        }
    }
}
