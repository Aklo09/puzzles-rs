//! Port of third_party/puzzles-c/filling.c (upstream 616da16).
//!
//! Filling (Nikoli's Fillomino): write a number in every empty square, so
//! that each region of connected squares with the same number has as many
//! squares as its number says. Clicking a square, or dragging over several,
//! selects them; a digit fills the selected squares, and 0 or Backspace
//! empties them. With the keyboard, a digit fills the square under the
//! cursor, Enter starts and stops selecting the squares it moves over, Space
//! selects or deselects one, and Escape deselects all.
//!
//! Known C behaviour kept as is:
//! * Solve never fails: if the solver is stuck it fills in what it found, and
//!   if the clues contradict each other its solution breaks the rules;
//! * in grids wider or higher than 9, a typed-in description can have clues
//!   above 9, as the characters after `9` (`:` is 10), though no key enters
//!   such a number;
//! * a move read from a file can change a clue, until the move is undone.
//!
//! Different from C:
//! * C can't read any puzzle at least 80 squares wide or high, not even its
//!   own: the largest clue it allows overflows a `char`;
//! * C reads numbers in moves as octal after a `0` and as hexadecimal after
//!   `0x`, and any character in a solution. It never writes any of these, and
//!   the port refuses them.

mod generator;
mod solver;

use std::fmt::Write as _;
use std::rc::Rc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
use puzzles_core::config::ConfigItem;
use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::game::{
    Game, GameCtx, GameError, GameFlags, GameStatus, KeyLabel, MoveParseError, MoveResult, NewDesc,
    Rect,
};
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

pub use solver::Solution;

const PREFERRED_TILE_SIZE: i32 = 32;
/// Seconds the completion flash takes.
const FLASH_TIME: f32 = 0.4;

/// The number of an empty square.
const EMPTY: u8 = 0;
/// The largest number whose character, counting on from `0`, is ASCII.
const LARGEST_CLUE: u8 = 0x7f - b'0';

const BACKSPACE: char = '\u{8}';
const ESCAPE: char = '\u{1b}';

puzzles_core::palette! {
    /// Filling's colours.
    pub enum Col {
        Background => Role(Background),
        /// The grid's lines.
        Grid => Role(Grid),
        /// The background of a selected square.
        Selected => Specific("selected"),
        /// The background of a region of the right size.
        Complete => Specific("complete"),
        /// The background of a region that is too large or can't grow.
        Wrong => Specific("wrong"),
        /// The numbers the player filled in.
        User => Role(UserEntry),
        /// The outline of the cursor.
        Cursor => Specific("cursor"),
        /// The clues. C draws them in `COL_GRID` (its alias `COL_CLUE`).
        Clue => Role(Clue),
        /// The frame and the borders between regions. C draws them in
        /// `COL_GRID`.
        Border => Role(Ink),
    }
}

/// The size of a grid whose squares are numbered row by row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Grid {
    w: usize,
    h: usize,
}

impl Grid {
    const fn squares(self) -> usize {
        self.w * self.h
    }

    /// The squares to the left, to the right, above and below, in C's order,
    /// which puzzles and solutions depend on.
    fn around(self, square: usize) -> [Option<usize>; 4] {
        let (x, y) = self.position(square);
        [
            (x > 0).then(|| square - 1),
            (x + 1 < self.w).then(|| square + 1),
            (y > 0).then(|| square - self.w),
            (y + 1 < self.h).then(|| square + self.w),
        ]
    }

    fn neighbours(self, square: usize) -> impl Iterator<Item = usize> {
        self.around(square).into_iter().flatten()
    }

    /// Every two squares next to each other, once.
    fn pairs(self) -> impl Iterator<Item = (usize, usize)> {
        (0..self.squares()).flat_map(move |square| {
            let [_, right, _, below] = self.around(square);
            [right, below]
                .into_iter()
                .flatten()
                .map(move |next| (square, next))
        })
    }

    /// The column and row of a square.
    const fn position(self, square: usize) -> (usize, usize) {
        (square % self.w, square / self.w)
    }

    /// The number of steps between two squares.
    const fn distance(self, a: usize, b: usize) -> usize {
        let ((ax, ay), (bx, by)) = (self.position(a), self.position(b));
        ax.abs_diff(bx) + ay.abs_diff(by)
    }

    /// The connected squares with the same number.
    #[doc(alias = "make_dsf")]
    fn regions(self, numbers: &[u8]) -> Dsf {
        let mut regions = Dsf::new(self.squares());
        for (a, b) in self.pairs() {
            if numbers[a] == numbers[b] {
                regions.union(a, b);
            }
        }
        regions
    }

    /// The numbers as text, with lines between the squares.
    #[doc(alias = "board_to_string")]
    fn text(self, numbers: &[u8]) -> String {
        let line = format!("{}+\n", "+---".repeat(self.w));
        let mut out = line.clone();
        for row in numbers.chunks(self.w) {
            for &number in row {
                let _ = write!(out, "| {} ", digit(number).unwrap_or(' '));
            }
            out.push_str("|\n");
            out.push_str(&line);
        }
        out
    }
}

/// Filling's parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// Width in squares, at least 1.
    pub w: i32,
    /// Height in squares, at least 1.
    pub h: i32,
}

impl Params {
    const fn grid(self) -> Grid {
        Grid {
            w: self.w as usize,
            h: self.h as usize,
        }
    }
}

/// A move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// Writes a number in squares, such as `3,4,7_2` for a 2.
    Fill {
        /// The squares, counting row by row from 0; at least one.
        squares: Vec<usize>,
        /// The number, up to 9, or 0 to empty the squares.
        number: u8,
    },
    /// The solution: `s` and a character per square, `0` plus its number.
    Solve(Vec<u8>),
}

/// A position.
#[derive(Clone, Debug)]
pub struct State {
    grid: Grid,
    /// The puzzle: a number per square, or [`EMPTY`].
    clues: Rc<[u8]>,
    numbers: Vec<u8>,
    /// The puzzle was solved, by now or before.
    completed: bool,
    /// Solve was used (no completion flash).
    cheated: bool,
}

impl State {
    fn is_solved(&self) -> bool {
        let mut regions = self.grid.regions(&self.numbers);
        self.numbers
            .iter()
            .enumerate()
            .all(|(square, &number)| regions.set_size(square) == usize::from(number))
    }
}

/// The selection and the keyboard cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    /// Per square, whether it is selected. `Some` without any selected square
    /// is not the same as `None`: a digit then does nothing, instead of
    /// filling the square under the cursor.
    selection: Option<Vec<bool>>,
    /// Column and row.
    cursor: (i32, i32),
    cursor_visible: bool,
    /// Whether the cursor selects the squares it moves over.
    dragging: bool,
}

impl Ui {
    /// Returns `true` if there is a selection, even without any square.
    #[must_use]
    pub const fn has_selection(&self) -> bool {
        self.selection.is_some()
    }

    /// Selects a square, unless it has a clue.
    fn select(&mut self, state: &State, square: usize) {
        let selection = self.selection_mut(state);
        if state.clues[square] == EMPTY {
            selection[square] = true;
        }
    }

    fn selection_mut(&mut self, state: &State) -> &mut Vec<bool> {
        self.selection
            .get_or_insert_with(|| vec![false; state.numbers.len()])
    }

    const fn cursor_square(&self, grid: Grid) -> usize {
        self.cursor.1 as usize * grid.w + self.cursor.0 as usize
    }
}

/// The background of a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fill {
    Plain,
    Selected,
    Complete,
    Wrong,
}

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    number: u8,
    is_clue: bool,
    fill: Fill,
    cursor: bool,
    /// Whether there is a border on the left, above, on the right and below.
    sides: [bool; 4],
    /// Whether a border touches the corner above on the left, above on the
    /// right, below on the left and below on the right.
    corners: [bool; 4],
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    started: bool,
    /// Per square, or `None` if nothing was.
    looks: Vec<Option<Look>>,
}

impl DrawState {
    #[doc(alias = "BORDER")]
    const fn margin(&self) -> i32 {
        self.tilesize / 2
    }

    /// The left or top edge in pixels of a column or row.
    const fn coord(&self, x: i32) -> i32 {
        x * self.tilesize + self.margin()
    }

    /// The column or row a pixel is in; negative or too large outside the
    /// grid.
    const fn square_at(&self, x: i32) -> i32 {
        (x + self.tilesize - self.margin()) / self.tilesize - 1
    }

    /// The width of a border, on each side of the grid's line.
    #[doc(alias = "BORDER_WIDTH")]
    fn border(&self) -> i32 {
        (self.tilesize / 32).max(1)
    }

    /// The width of the grid's lines and of the cursor's outline. Up to 48
    /// pixels a tile it is C's, one pixel.
    const fn thin(&self) -> i32 {
        (self.tilesize + 47) / 48
    }
}

/// The Filling puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Filling;

impl Game for Filling {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Filling";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::REQUIRE_NUMPAD;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params { w: 13, h: 9 }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (w, h) in [(9, 7), (13, 9), (17, 13)] {
            menu.add_preset(format!("{w}x{h}"), Params { w, h });
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let s = s.as_bytes();
        params.w = atoi(s);
        params.h = params.w;
        if let Some(rest) = skip_digits(s).strip_prefix(b"x") {
            params.h = atoi(rest);
        }
    }

    fn encode_params(params: &Params, _full: bool) -> String {
        format!("{}x{}", params.w, params.h)
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [w, h] = config
            && let (Some(w), Some(h)) = (w.as_str(), h.as_str())
        {
            Ok(Params {
                w: atoi(w.as_bytes()),
                h: atoi(h.as_bytes()),
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        let error = if params.w < 1 {
            "Width must be at least one"
        } else if params.h < 1 {
            "Height must be at least one"
        } else if params.w.checked_mul(params.h).is_none() {
            "Width times height must not be unreasonably large"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        NewDesc::new(encode_clues(&generator::generate(params.grid(), rng)))
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let largest = params.w.max(params.h).clamp(3, i32::from(LARGEST_CLUE)) as u8;
        let size = params.grid().squares();
        let mut squares = 0;
        for c in desc.chars() {
            squares += match u8::try_from(c) {
                Ok(c @ b'a'..=b'z') => usize::from(c - b'a') + 1,
                Ok(c) if (b'0'..=b'0' + largest).contains(&c) => 1,
                _ => {
                    return Err(GameError::from(format!(
                        "Invalid character '{c}' in game description"
                    )));
                }
            };
            if squares > size {
                return Err(GameError::new("Too much data to fit in grid"));
            }
        }
        if squares < size {
            return Err(GameError::new("Not enough data to fill grid"));
        }
        Ok(())
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let grid = params.grid();
        let mut clues = Vec::with_capacity(grid.squares());
        for c in desc.bytes() {
            match c {
                b'a'..=b'z' => clues.extend((b'a'..=c).map(|_| EMPTY)),
                _ => clues.push(c.saturating_sub(b'0')),
            }
        }
        clues.resize(grid.squares(), EMPTY);
        State {
            grid,
            numbers: clues.clone(),
            clues: clues.into(),
            completed: false,
            cheated: false,
        }
    }

    fn solve(original: &State, _current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        // The generator gives none, but a save file could have one.
        if let Some(mv) = aux.and_then(|aux| Self::decode_move(original, aux).ok()) {
            return Ok(mv);
        }
        // C says so when it is stuck, but gives its move too, and then the
        // mid-end only looks at the move.
        Ok(Move::Solve(
            solve(original, &mut SolverLog::quiet()).numbers,
        ))
    }

    fn text_format(state: &State) -> Option<String> {
        Some(state.grid.text(&state.numbers))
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
            selection: None,
            cursor: (0, 0),
            cursor_visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
            dragging: false,
        }
    }

    fn request_keys(_params: &Params) -> Vec<KeyLabel> {
        ('1'..='9')
            .chain([BACKSPACE])
            .map(|key| KeyLabel {
                label: None,
                button: Button::key(key),
            })
            .collect()
    }

    fn changed_state(ui: &mut Ui, _old: &State, _new: &State) {
        ui.selection = None;
        ui.dragging = false;
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        if !ui.cursor_visible || !button.mods.is_empty() {
            return None;
        }
        let square = ui.cursor_square(state.grid);
        match button.kind {
            ButtonKind::Cursor(CursorKey::Select) => {
                Some(if ui.dragging { "Stop" } else { "Multiselect" })
            }
            ButtonKind::Cursor(CursorKey::Select2) if state.clues[square] == EMPTY => {
                // C reads through a null pointer if there is no selection.
                let selected = ui.selection.as_ref().is_some_and(|s| s[square]);
                Some(if selected { "Deselect" } else { "Select" })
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
        let grid = state.grid;
        let (w, h) = (grid.w as i32, grid.h as i32);
        let digit = match button.kind {
            ButtonKind::Mouse(
                MouseButton::Left,
                action @ (MouseAction::Press | MouseAction::Drag),
            ) => {
                if action == MouseAction::Press {
                    ui.selection = None;
                }
                let (x, y) = (ds.square_at(x), ds.square_at(y));
                if (0..w).contains(&x) && (0..h).contains(&y) {
                    ui.select(state, y as usize * grid.w + x as usize);
                }
                ui.cursor_visible = false;
                return MoveResult::UiUpdate;
            }
            ButtonKind::Cursor(key) => {
                press_cursor_key(state, ui, key);
                return MoveResult::UiUpdate;
            }
            ButtonKind::Key(ESCAPE) => {
                ui.selection = None;
                ui.dragging = false;
                return MoveResult::UiUpdate;
            }
            ButtonKind::Key(BACKSPACE) => 0,
            ButtonKind::Key(c @ '0'..='9') => c as u8 - b'0',
            _ => return MoveResult::Unused,
        };
        let largest = if (w, h) == (2, 2) { 3 } else { w.max(h) };
        if i32::from(digit) > largest {
            return MoveResult::Unused;
        }

        ui.dragging = false;
        let selection = ui.selection.take();
        let changes = |square: &usize| {
            let chosen = match &selection {
                Some(selection) => selection[*square],
                None => ui.cursor_visible && ui.cursor_square(grid) == *square,
            };
            chosen && state.clues[*square] == EMPTY && state.numbers[*square] != digit
        };
        let squares: Vec<_> = (0..grid.squares()).filter(changes).collect();
        if !squares.is_empty() {
            MoveResult::Move(Move::Fill {
                squares,
                number: digit,
            })
        } else if selection.is_some() {
            MoveResult::UiUpdate
        } else {
            MoveResult::NoEffect
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        match mv {
            Move::Fill { squares, number } => {
                for &square in squares {
                    *state.numbers.get_mut(square)? = *number;
                }
            }
            Move::Solve(numbers) => {
                if numbers.len() != state.numbers.len() {
                    return None;
                }
                state.numbers.clone_from(numbers);
                state.cheated = true;
            }
        }
        state.completed = state.completed || state.is_solved();
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        match mv {
            Move::Fill { squares, number } => {
                for (i, square) in squares.iter().enumerate() {
                    let comma = if i > 0 { "," } else { "" };
                    let _ = write!(out, "{comma}{square}");
                }
                let _ = write!(out, "_{number}");
            }
            Move::Solve(numbers) => {
                out.push('s');
                out.extend(numbers.iter().map(|&number| char::from(b'0' + number)));
            }
        }
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        let n = state.numbers.len();
        if let Some(solution) = text.strip_prefix('s') {
            if solution.len() != n {
                return Err(MoveParseError);
            }
            let numbers: Option<_> = solution.bytes().map(number_of).collect();
            return numbers.map(Move::Solve).ok_or(MoveParseError);
        }
        let (squares, number) = text.split_once('_').ok_or(MoveParseError)?;
        let squares: Option<_> = squares
            .split(',')
            .map(|square| parse_number(square).filter(|&square| square < n))
            .collect();
        let number = parse_number(number).filter(|&number| number <= 9);
        match (squares, number) {
            (Some(squares), Some(number)) => Ok(Move::Fill {
                squares,
                number: number as u8,
            }),
            _ => Err(MoveParseError),
        }
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let pixels = |squares: i32| squares.saturating_add(1).saturating_mul(tilesize);
        (pixels(params.w), pixels(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState {
            tilesize: PREFERRED_TILE_SIZE,
            started: false,
            looks: vec![None; state.numbers.len()],
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
    }

    // C: filling.c, game_redraw() and draw_grid()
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
        let grid = state.grid;
        if !ds.started {
            // The frame, and the lines on the right and at the bottom.
            let (w, h) = (grid.w as i32 * ds.tilesize, grid.h as i32 * ds.tilesize);
            let (margin, border) = (ds.margin(), ds.border());
            dr.rect(
                margin - border,
                margin - border,
                w + 2 * border + 1,
                h + 2 * border + 1,
                Col::Border,
            );
            dr.update(0, 0, w + 2 * margin, h + 2 * margin);
            ds.started = true;
        }

        let flash = flash_time > 0.0
            && (flash_time <= FLASH_TIME / 3.0 || flash_time >= FLASH_TIME * 2.0 / 3.0);
        for (square, look) in looks(state, ui, flash).into_iter().enumerate() {
            if ds.looks[square] != Some(look) {
                let (x, y) = grid.position(square);
                draw_square(dr, ds, (x as i32, y as i32), look);
                ds.looks[square] = Some(look);
            }
        }
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if !old.completed && new.completed && !old.cheated && !new.cheated {
            FLASH_TIME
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

/// Solves a puzzle from its clues as far as it can without guessing, writing
/// its reasoning to `log`.
///
/// What was filled in so far doesn't matter.
#[doc(alias = "solver")]
#[must_use]
pub fn solve(state: &State, log: &mut SolverLog) -> Solution {
    solver::solve(state.grid, &state.clues, log)
}

/// Moves the cursor, or changes the selection under it. A select key only
/// shows a hidden cursor.
fn press_cursor_key(state: &State, ui: &mut Ui, key: CursorKey) {
    let grid = state.grid;
    match key {
        CursorKey::Up | CursorKey::Down | CursorKey::Left | CursorKey::Right => {
            ui.cursor_visible = true;
            let (x, y) = (&mut ui.cursor.0, &mut ui.cursor.1);
            let (w, h) = (grid.w as i32, grid.h as i32);
            let _: MoveResult<Move> = move_cursor(Button::cursor(key), x, y, w, h, false, None);
        }
        _ if !ui.cursor_visible => {
            ui.cursor_visible = true;
            return;
        }
        CursorKey::Select => ui.dragging = !ui.dragging,
        CursorKey::Select2 => {
            ui.dragging = false;
            let square = ui.cursor_square(grid);
            let selection = ui.selection_mut(state);
            if state.clues[square] == EMPTY {
                selection[square] = !selection[square];
            }
            if !selection.contains(&true) {
                ui.selection = None;
            }
        }
    }
    if ui.dragging {
        ui.select(state, ui.cursor_square(grid));
    }
}

/// The character for a number, or `None` for an empty square.
fn digit(number: u8) -> Option<char> {
    (number != EMPTY).then(|| char::from(b'0' + number))
}

/// The number a character stands for in a solution.
fn number_of(c: u8) -> Option<u8> {
    c.checked_sub(b'0').filter(|&number| number <= LARGEST_CLUE)
}

/// Reads a number in the only form C writes.
fn parse_number(text: &str) -> Option<usize> {
    let canonical = text == "0" || text.starts_with(|c: char| ('1'..='9').contains(&c));
    text.parse().ok().filter(|_| canonical)
}

/// Writes the clues, with letters from `a` to `z` for up to 26 empty squares.
#[doc(alias = "encode_run")]
fn encode_clues(clues: &[u8]) -> String {
    let mut out = String::new();
    for run in clues.chunk_by(|&a, &b| (a == EMPTY) == (b == EMPTY)) {
        if run.first() == Some(&EMPTY) {
            out.extend(
                run.chunks(26)
                    .map(|part| char::from(b'a' - 1 + part.len() as u8)),
            );
        } else {
            out.extend(run.iter().map(|&clue| char::from(b'0' + clue)));
        }
    }
    out
}

/// How every square looks, but for frames of the flash as if nothing were
/// selected, complete or wrong.
fn looks(state: &State, ui: &Ui, flash: bool) -> Vec<Look> {
    let State { grid, numbers, .. } = state;
    let mut regions = grid.regions(numbers);
    let sizes: Vec<_> = (0..numbers.len()).map(|s| regions.set_size(s)).collect();

    // Between squares with different numbers, unless one is empty and the
    // other's region is too small.
    let is_border = |a: usize, b: usize| {
        let full = |s: usize| numbers[s] != EMPTY && sizes[s] >= usize::from(numbers[s]);
        let both = numbers[a] != EMPTY && numbers[b] != EMPTY;
        numbers[a] != numbers[b] && (both || full(a) || full(b))
    };
    let borders: Vec<[bool; 2]> = (0..numbers.len())
        .map(|square| {
            let [_, right, _, below] = grid.around(square);
            [right, below].map(|next| next.is_some_and(|next| is_border(square, next)))
        })
        .collect();

    // By region, whether an empty square is next to it.
    let mut can_grow = vec![false; numbers.len()];
    for (a, b) in grid.pairs() {
        for (square, next) in [(a, b), (b, a)] {
            if numbers[next] == EMPTY {
                can_grow[regions.find(square)] = true;
            }
        }
    }

    let cursor = ui.cursor_visible.then(|| ui.cursor_square(*grid));
    (0..numbers.len())
        .map(|square| {
            let number = numbers[square];
            let size = usize::from(number);
            let selected = ui.selection.as_ref().is_some_and(|s| s[square]);
            let fill = if flash {
                Fill::Plain
            } else if selected {
                Fill::Selected
            } else if number == EMPTY {
                Fill::Plain
            } else if sizes[square] == size {
                Fill::Complete
            } else if sizes[square] > size || !can_grow[regions.find(square)] {
                Fill::Wrong
            } else {
                Fill::Plain
            };

            // The borders to the right of and below each square, `None`
            // outside the grid.
            let [left, right, up, down] = grid.around(square);
            let diagonal = |a: Option<usize>, b: Option<usize>| match (a, b) {
                (Some(a), Some(b)) => Some(a + b - square),
                _ => None,
            };
            let on_right = |s: Option<usize>| s.is_some_and(|s| borders[s][0]);
            let below = |s: Option<usize>| s.is_some_and(|s| borders[s][1]);
            let here = Some(square);
            Look {
                number,
                is_clue: state.clues[square] != EMPTY,
                fill,
                cursor: cursor == here,
                sides: [
                    left.is_none() || on_right(left),
                    up.is_none() || below(up),
                    right.is_none() || on_right(here),
                    down.is_none() || below(here),
                ],
                corners: {
                    let (ul, ur) = (diagonal(up, left), diagonal(up, right));
                    let dl = diagonal(down, left);
                    [
                        on_right(ul) || below(ul),
                        ur.is_some() && (on_right(up) || below(ur)),
                        dl.is_some() && (below(left) || on_right(dl)),
                        down.is_some() && right.is_some() && (below(right) || on_right(down)),
                    ]
                },
            }
        })
        .collect()
}

fn draw_square(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32), look: Look) {
    let (ts, border, thin) = (ds.tilesize, ds.border(), ds.thin());
    let (left, top) = (ds.coord(x), ds.coord(y));
    let (right, bottom) = (left + ts, top + ts);

    dr.clip(left, top, ts, ts);
    let fill = match look.fill {
        Fill::Plain => Col::Background,
        Fill::Selected => Col::Selected,
        Fill::Complete => Col::Complete,
        Fill::Wrong => Col::Wrong,
    };
    dr.rect(left, top, ts, ts, fill);
    if thin == 1 {
        dr.line(left, top, right, top, Col::Grid);
        dr.line(left, top, left, bottom, Col::Grid);
    } else {
        // Half of each line is in the square next to it.
        let after = thin / 2;
        let before = thin - after;
        dr.rect(left, top, ts, before, Col::Grid);
        dr.rect(left, top, before, ts, Col::Grid);
        dr.rect(left, bottom - after, ts, after, Col::Grid);
        dr.rect(right - after, top, after, ts, Col::Grid);
    }

    if let Some(digit) = digit(look.number) {
        dr.text(
            (x + 1) * ts,
            (y + 1) * ts,
            FontType::Variable,
            ts / 2,
            Align::CENTRE,
            if look.is_clue { Col::Clue } else { Col::User },
            digit.encode_utf8(&mut [0; 4]),
        );
    }

    // C's borders are beside the line on the left and at the top, which has
    // their colour there. Here they cover it.
    let (x, y) = (right - border, bottom - border);
    let wide = border + 1;
    let sides = [
        (left, top, wide, ts),
        (left, top, ts, wide),
        (x, top, border, ts),
        (left, y, ts, border),
    ];
    let corners = [
        (left, top, wide, wide),
        (x, top, border, wide),
        (left, y, wide, border),
        (x, y, border, border),
    ];
    let shown = look.sides.into_iter().chain(look.corners);
    for ((x, y, w, h), shown) in sides.into_iter().chain(corners).zip(shown) {
        if shown {
            dr.rect(x, y, w, h, Col::Border);
        }
    }

    if look.cursor {
        let inset = ts / 8;
        let size = ts - inset * 2;
        let (x, y) = (left + inset, top + inset);
        if thin == 1 {
            dr.rect_outline(x, y, size, size, Col::Cursor);
        } else {
            let end = size - thin;
            dr.rect(x, y, size, thin, Col::Cursor);
            dr.rect(x, y + end, size, thin, Col::Cursor);
            dr.rect(x, y, thin, size, Col::Cursor);
            dr.rect(x + end, y, thin, size, Col::Cursor);
        }
    }
    dr.unclip();
    dr.update(left, top, ts, ts);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(params: &str, desc: &str) -> State {
        let mut p = Filling::default_params();
        Filling::decode_params(&mut p, params);
        Filling::validate_params(&p, true).expect("valid parameters");
        Filling::validate_desc(&p, desc).expect("a valid description");
        Filling::new_game(&mut GameCtx::new(), &p, desc)
    }

    fn play(state: &State, text: &str) -> State {
        let mv = Filling::decode_move(state, text).expect("a valid move");
        Filling::execute_move(&mut GameCtx::new(), state, &mv).expect("a legal move")
    }

    /// C's solver fails an assertion if two ones touch.
    #[test]
    fn contradictory_clues_are_solved_as_far_as_possible() {
        for (params, desc, solution) in [
            ("4x1", "11b", "s1122"),
            ("2x2", "1a1a", "s1212"),
            ("2x1", "11", "s11"),
        ] {
            let state = game(params, desc);
            let mv = Filling::solve(&state, &state, None).expect("never fails");
            let mut text = String::new();
            Filling::encode_move(&mv, &mut text);
            assert_eq!(text, solution, "{params}:{desc}");
        }
    }

    #[test]
    fn only_numbers_as_c_writes_them_are_read() {
        let state = game("20x1", "t");
        for text in [
            "010_1",
            "0x3_1",
            " 3_1",
            "+3_1",
            "3_01",
            "3_+1",
            "4294967296_1",
        ] {
            assert_eq!(
                Filling::decode_move(&state, text),
                Err(MoveParseError),
                "{text}"
            );
        }
        for solution in ["s1234567890123456789/", "s1234567890123456789é"] {
            assert_eq!(Filling::decode_move(&state, solution), Err(MoveParseError));
        }
        assert_eq!(play(&state, "3,10_1").numbers[10], 1);
    }

    #[test]
    fn space_has_a_label_without_a_selection() {
        let state = game("3x1", "a2a");
        let mut ui = Filling::new_ui(None);
        let space = Button::cursor(CursorKey::Select2);
        press_cursor_key(&state, &mut ui, CursorKey::Select2);
        assert_eq!(
            Filling::current_key_label(&ui, &state, space),
            Some("Select")
        );
        press_cursor_key(&state, &mut ui, CursorKey::Select2);
        assert_eq!(
            Filling::current_key_label(&ui, &state, space),
            Some("Deselect")
        );
        press_cursor_key(&state, &mut ui, CursorKey::Right);
        assert_eq!(Filling::current_key_label(&ui, &state, space), None);
    }

    #[test]
    fn the_solution_does_not_flash() {
        let start = game("3x1", "2b");
        let won = play(&play(&start, "1_2"), "2_1");
        assert!(won.completed);
        assert!(Filling::flash_length(&start, &won, 1, &mut Filling::new_ui(None)) > 0.0);
        let solved = play(&start, "s221");
        assert!(solved.completed);
        assert!(Filling::flash_length(&start, &solved, 1, &mut Filling::new_ui(None)) <= 0.0);
    }
}
