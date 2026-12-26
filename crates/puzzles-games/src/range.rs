//! Port of third_party/puzzles-c/range.c (upstream 616da16).
//!
//! Range (Nikoli's Kurodoko or Kuromasu): blacken squares so that from each
//! number, that many squares can be seen along its row and column, counting
//! its own, before a black square or the edge is in the way. No two black
//! squares touch, and the others stay connected. A click makes an empty
//! square black, then a dot (surely white), then empty again, and the other
//! mouse button goes the other way round. With the keyboard, a cursor does the
//! same with the select keys, and leaves dots on its way if Shift is held. `h`
//! plays a square that the solver can deduce.
//!
//! Known C behaviour kept as is:
//! * the solver finds no contradictions, so Solve never fails: on a puzzle
//!   with no solution or several it colours what it can;
//! * a move read from a file can colour a square with a number, which is then
//!   gone until the move is undone;
//! * sizes are C `signed char`s, so a larger number in a parameter string
//!   wraps round.

mod generator;
mod solver;

use std::fmt::Write as _;

use puzzles_core::button::{Button, ButtonKind, CursorKey, Modifiers, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::env_bool;
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

const PREFERRED_TILE_SIZE: i32 = 32;
/// Seconds the completion flash takes.
const FLASH_TIME: f32 = 0.7;

puzzles_core::palette! {
    /// Range's colours.
    pub enum Col {
        Background => Role(Background),
        /// The grid's lines.
        Grid => Role(Grid),
        /// The outline of a square that breaks a rule, and what is on it.
        Error => Role(Error),
        /// The background of the square under the cursor, unless it is black.
        Cursor => Specific("cursor"),
        /// A black square. C draws it in `COL_GRID` (its alias `COL_BLACK`).
        Black => Role(Filled),
        /// The numbers. C draws them in `COL_GRID` (its alias `COL_TEXT`).
        Ink => Role(Ink),
        /// The dot on a white square. C draws it in `COL_GRID` (its alias
        /// `COL_USER`).
        Dot => Role(Ink),
        /// The squares that aren't black in some frames of the flash. C draws
        /// them in `COL_LOWLIGHT`, like the cursor.
        Flash => Specific("flash"),
        /// A black square under the cursor. C draws it in `COL_GRID`, like any
        /// black square, so the cursor doesn't show there.
        CursorBlack => Specific("cursor_black"),
        /// A black square that breaks a rule, under the cursor. C draws it in
        /// `COL_ERROR`, like any other.
        CursorError => Specific("cursor_error"),
    }
}

/// The colour of a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Colour {
    /// Black, C's -2.
    Black,
    /// White, shown as a dot; C's -1.
    White,
}

/// What is in a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Square {
    /// A number, from 1 to 127. Such a square is white.
    Clue(u8),
    /// The player's colour, or `None` if the square is empty.
    Open(Option<Colour>),
}

const BLACK: Square = Square::Open(Some(Colour::Black));
const WHITE: Square = Square::Open(Some(Colour::White));
const EMPTY: Square = Square::Open(None);

/// A direction along a row or column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Direction {
    Down,
    Right,
    Up,
    Left,
}

impl Direction {
    /// In C's order, which the solver's results depend on.
    const ALL: [Self; 4] = [Self::Down, Self::Right, Self::Up, Self::Left];
}

/// The squares, row by row.
#[derive(Clone, Debug)]
struct Board {
    w: usize,
    h: usize,
    squares: Vec<Square>,
}

impl Board {
    const fn new(w: usize, h: usize, squares: Vec<Square>) -> Self {
        Self { w, h, squares }
    }

    const fn contains(&self, (x, y): (i32, i32)) -> bool {
        x >= 0 && y >= 0 && x < self.w as i32 && y < self.h as i32
    }

    const fn index(&self, (x, y): (i32, i32)) -> usize {
        y as usize * self.w + x as usize
    }

    /// The next square in a direction, or `None` at the edge.
    fn step(&self, square: usize, direction: Direction) -> Option<usize> {
        let x = square % self.w;
        match direction {
            Direction::Down => Some(square + self.w).filter(|&s| s < self.squares.len()),
            Direction::Right => (x + 1 < self.w).then_some(square + 1),
            Direction::Up => square.checked_sub(self.w),
            Direction::Left => (x > 0).then(|| square - 1),
        }
    }

    /// The squares from the next one in a direction to the edge.
    fn ray(&self, square: usize, direction: Direction) -> impl Iterator<Item = usize> + '_ {
        std::iter::successors(self.step(square, direction), move |&s| {
            self.step(s, direction)
        })
    }

    /// How many squares in all directions, and the square itself, come before
    /// the first for which `goes_on` is false.
    #[doc(alias = "runlength")]
    fn count_around(&self, square: usize, goes_on: impl Fn(Square) -> bool) -> usize {
        let runs = Direction::ALL.map(|direction| {
            self.ray(square, direction)
                .take_while(|&s| goes_on(self.squares[s]))
                .count()
        });
        1 + runs.into_iter().sum::<usize>()
    }

    /// How many squares can be seen from one, if no more turn black.
    fn visible(&self, square: usize) -> usize {
        self.count_around(square, |s| s != BLACK)
    }

    /// Whether a black square has a black neighbour.
    fn touches_black(&self, square: usize) -> bool {
        Direction::ALL
            .into_iter()
            .filter_map(|direction| self.step(square, direction))
            .any(|next| self.squares[next] == BLACK)
    }

    /// The squares that aren't black.
    fn light(&self) -> impl DoubleEndedIterator<Item = usize> + '_ {
        (0..self.squares.len()).filter(|&s| self.squares[s] != BLACK)
    }

    /// Which squares that aren't black are connected through others.
    fn regions(&self) -> Dsf {
        let mut regions = Dsf::new(self.squares.len());
        for square in self.light() {
            for direction in [Direction::Down, Direction::Right] {
                if let Some(next) = self.step(square, direction)
                    && self.squares[next] != BLACK
                {
                    regions.union(square, next);
                }
            }
        }
        regions
    }

    /// Whether the black squares solve the puzzle. The others needn't have
    /// dots.
    // C: range.c, find_errors() without a report
    fn is_solved(&self) -> bool {
        let fits = |(square, &content): (usize, &Square)| match content {
            Square::Clue(clue) => self.visible(square) == usize::from(clue),
            BLACK => !self.touches_black(square),
            Square::Open(_) => true,
        };
        if !self.squares.iter().enumerate().all(fits) {
            return false;
        }
        let mut regions = self.regions();
        let first = self.light().next();
        first.is_none_or(|first| self.light().all(|s| regions.same_set(first, s)))
    }

    /// Per square, whether it breaks a rule: black squares that touch, numbers
    /// that see too much or can't see enough any more, and what is cut off
    /// from the largest connected part.
    // C: range.c, find_errors() with a report
    fn errors(&self) -> Vec<bool> {
        let mut errors: Vec<_> = (0..self.squares.len())
            .map(|square| match self.squares[square] {
                Square::Clue(clue) => {
                    let clue = usize::from(clue);
                    self.visible(square) < clue
                        || self.count_around(square, |s| s != BLACK && s != EMPTY) > clue
                }
                BLACK => self.touches_black(square),
                Square::Open(_) => false,
            })
            .collect();

        let mut regions = self.regions();
        // The first of the largest parts, as the last of equals wins.
        let largest = self.light().rev().max_by_key(|&s| regions.set_size(s));
        if let Some(largest) = largest {
            for square in self.light() {
                errors[square] |= !regions.same_set(largest, square);
            }
        }
        errors
    }
}

/// Range's parameters. Both sizes are at least 1 and add up to at most 128.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// Width in squares.
    pub w: i8,
    /// Height in squares.
    pub h: i8,
}

impl Params {
    const fn squares(self) -> usize {
        self.w as usize * self.h as usize
    }
}

/// What a move does to one square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Paint {
    /// The square's new colour, or `None` to empty it.
    pub colour: Option<Colour>,
    /// The square's column and row.
    pub square: (i32, i32),
}

impl Paint {
    const fn white(square: (i32, i32)) -> Self {
        Self {
            colour: Some(Colour::White),
            square,
        }
    }
}

/// A move: squares to colour, such as `B,3,4` (black), `W,3,4` (white) or
/// `E,3,4` (empty), with the row before the column and nothing in between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    /// Whether it is the solver's: `S` before the squares.
    pub solve: bool,
    /// The squares, in order.
    pub paints: Vec<Paint>,
}

impl Move {
    const fn play(paints: Vec<Paint>) -> Self {
        Self {
            solve: false,
            paints,
        }
    }
}

/// A position.
#[derive(Clone, Debug)]
pub struct State {
    board: Board,
    /// The puzzle was solved, by now or before.
    completed: bool,
    /// Solve was used (no completion flash).
    used_solve: bool,
}

/// The keyboard cursor and the preference.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ui {
    /// Column and row.
    cursor: (i32, i32),
    cursor_visible: bool,
    /// Whether the left button starts with a dot, and the right with black.
    swap_buttons: bool,
}

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Look {
    square: Square,
    error: bool,
    cursor: bool,
    flash: bool,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    /// Per square, or `None` if nothing was.
    looks: Vec<Option<Look>>,
}

impl DrawState {
    const fn border(&self) -> i32 {
        self.tilesize / 2
    }

    /// The left or top edge in pixels of a column or row.
    #[doc(alias = "COORD")]
    const fn coord(&self, x: i32) -> i32 {
        x * self.tilesize + self.border()
    }

    /// The column or row a pixel is in; negative or too large outside the
    /// grid.
    #[doc(alias = "FROMCOORD")]
    const fn square_at(&self, x: i32) -> i32 {
        (x + self.tilesize - self.border()) / self.tilesize - 1
    }

    /// The width of the grid's lines. Up to 48 pixels a tile it is C's, one
    /// pixel.
    const fn thin(&self) -> i32 {
        (self.tilesize + 47) / 48
    }
}

/// The Range puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Range;

impl Game for Range {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Range";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params { w: 9, h: 6 }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (w, h) in [(9, 6), (12, 8), (13, 9), (16, 11)] {
            menu.add_preset(format!("{w} x {h}"), Params { w, h });
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let s = s.as_bytes();
        params.w = atoi(s) as i8;
        params.h = params.w;
        if let Some(rest) = skip_digits(s).strip_prefix(b"x") {
            params.h = atoi(rest) as i8;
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
                w: atoi(w.as_bytes()) as i8,
                h: atoi(h.as_bytes()) as i8,
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, full: bool) -> Result<(), GameError> {
        let error = match (i32::from(params.w), i32::from(params.h)) {
            (..=0, _) => "Error: width is less than 1",
            (_, ..=0) => "Error: height is less than 1",
            // The largest clue must fit C's `signed char`.
            (w, h) if w + h - 1 > i32::from(i8::MAX) => "Error: w + h is too big",
            (2, 2) if full => "Error: can't create 2x2 puzzles",
            (1, 2) if full => "Error: can't create 1x2 puzzles",
            (2, 1) if full => "Error: can't create 2x1 puzzles",
            (1, 1) if full => "Error: can't create 1x1 puzzles",
            _ => return Ok(()),
        };
        Err(GameError::new(error))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let board = generator::generate(params.w as usize, params.h as usize, rng);
        NewDesc::new(encode_board(&board.squares))
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let mut squares = 0;
        let largest = i32::from(params.w) + i32::from(params.h) - 1;
        // As in C, anything may follow a comma.
        let mut rest = desc.as_bytes();
        while let [c, after @ ..] = rest
            && *c != b','
        {
            match c {
                b'a'..=b'z' => squares += usize::from(c - b'a') + 1,
                b'_' => {}
                b'1'..=b'9' => {
                    if !(1..=largest).contains(&atoi(rest)) {
                        return Err(GameError::new("Out-of-range number in game description"));
                    }
                    squares += 1;
                    rest = skip_digits(rest);
                    continue;
                }
                _ => return Err(GameError::new("Invalid character in game description")),
            }
            rest = after;
        }
        match squares.cmp(&params.squares()) {
            std::cmp::Ordering::Less => Err(GameError::new("Not enough data to fill grid")),
            std::cmp::Ordering::Equal => Ok(()),
            std::cmp::Ordering::Greater => Err(GameError::new("Too much data to fit in grid")),
        }
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let n = params.squares();
        let mut squares = Vec::with_capacity(n);
        let mut rest = desc.as_bytes();
        while let [c, after @ ..] = rest
            && *c != b','
        {
            match c {
                b'a'..=b'z' => squares.extend((b'a'..=*c).map(|_| EMPTY)),
                b'1'..=b'9' => {
                    squares.push(Square::Clue(atoi(rest) as u8));
                    rest = skip_digits(rest);
                    continue;
                }
                _ => {}
            }
            rest = after;
        }
        squares.resize(n, EMPTY);
        State {
            board: Board::new(params.w as usize, params.h as usize, squares),
            completed: false,
            used_solve: false,
        }
    }

    fn solve(original: &State, _current: &State, _aux: Option<&str>) -> Result<Move, GameError> {
        let board = &original.board;
        let paints = solver::solve(board)
            .into_iter()
            .map(|(square, colour)| paint(board, square, colour))
            .collect();
        Ok(Move {
            solve: true,
            paints,
        })
    }

    fn text_format(state: &State) -> Option<String> {
        let board = &state.board;
        let widths = board.squares.iter().map(|&square| match square {
            Square::Clue(clue) => clue.to_string().len(),
            // A grid with nothing in it has columns of no width.
            EMPTY => 0,
            Square::Open(_) => 1,
        });
        let width = widths.max().unwrap_or(0);

        let line = format!("+{}\n", format!("{}+", "-".repeat(width)).repeat(board.w));
        let mut out = line.clone();
        for row in board.squares.chunks(board.w) {
            for &square in row {
                let fill = match square {
                    Square::Clue(clue) => {
                        let _ = write!(out, "|{clue:width$}");
                        continue;
                    }
                    BLACK => '#',
                    WHITE => '.',
                    Square::Open(_) => ' ',
                };
                out.push('|');
                out.extend(std::iter::repeat_n(fill, width));
            }
            out.push_str("|\n");
            out.push_str(&line);
        }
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
            cursor: (0, 0),
            cursor_visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
            swap_buttons: env_bool("RANGE_SWAP_BUTTONS").unwrap_or(false),
        }
    }

    fn prefs(ui: &Ui) -> Vec<ConfigItem> {
        vec![ConfigItem {
            name: "Mouse button order",
            keyword: Some("left-mouse-button"),
            value: ConfigValue::Choices {
                names: &["Left to fill, right to dot", "Left to dot, right to fill"],
                keywords: Some(&["fill", "dot"]),
                selected: usize::from(ui.swap_buttons),
            },
        }]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        if let Some(order) = config.first().and_then(ConfigItem::selected) {
            ui.swap_buttons = order != 0;
        }
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        if !ui.cursor_visible || !button.mods.is_empty() {
            return None;
        }
        let dot_first = match button.kind {
            ButtonKind::Cursor(CursorKey::Select) => false,
            ButtonKind::Cursor(CursorKey::Select2) => true,
            _ => return None,
        };
        match state.board.squares[state.board.index(ui.cursor)] {
            Square::Clue(_) => None,
            Square::Open(colour) => Some(match next(colour, dot_first) {
                Some(Colour::Black) => "Fill",
                Some(Colour::White) => "Dot",
                None => "Empty",
            }),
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
        // C ignores Shift, but for arrow keys.
        if !Modifiers::SHIFT.contains(button.mods) {
            return MoveResult::Unused;
        }
        let shift = !button.mods.is_empty();
        let board = &state.board;
        let dot_first = match button.kind {
            ButtonKind::Mouse(mouse, MouseAction::Press) => {
                let square = (ds.square_at(x), ds.square_at(y));
                if !board.contains(square) {
                    return MoveResult::Unused;
                }
                ui.cursor = square;
                ui.cursor_visible = false;
                match mouse {
                    MouseButton::Left => ui.swap_buttons,
                    MouseButton::Right => !ui.swap_buttons,
                    MouseButton::Middle => return MoveResult::Unused,
                }
            }
            ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) => {
                if !ui.cursor_visible {
                    return MoveResult::Unused;
                }
                key == CursorKey::Select2
            }
            ButtonKind::Cursor(key) => return move_cursor(board, ui, key, shift),
            ButtonKind::Key('h' | 'H') => {
                return match solver::solve(board).first() {
                    Some(&(square, colour)) => {
                        MoveResult::Move(Move::play(vec![paint(board, square, colour)]))
                    }
                    None => MoveResult::Unused,
                };
            }
            _ => return MoveResult::Unused,
        };
        match board.squares[board.index(ui.cursor)] {
            Square::Clue(_) => MoveResult::Unused,
            Square::Open(colour) => MoveResult::Move(Move::play(vec![Paint {
                colour: next(colour, dot_first),
                square: ui.cursor,
            }])),
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        if mv.solve {
            state.used_solve = true;
            state.completed = true;
        }
        for paint in &mv.paints {
            if !state.board.contains(paint.square) {
                return None;
            }
            let i = state.board.index(paint.square);
            state.board.squares[i] = Square::Open(paint.colour);
        }
        state.completed = state.completed || state.board.is_solved();
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        if mv.solve {
            out.push('S');
        }
        for paint in &mv.paints {
            let letter = match paint.colour {
                Some(Colour::Black) => 'B',
                Some(Colour::White) => 'W',
                None => 'E',
            };
            let (x, y) = paint.square;
            let _ = write!(out, "{letter},{y},{x}");
        }
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        let text = text.as_bytes();
        let (solve, mut rest) = match text.strip_prefix(b"S") {
            Some(rest) => (true, rest),
            None => (false, text),
        };
        let mut paints = Vec::new();
        while let Some((letter, after)) = rest.split_first() {
            let colour = match letter {
                b'B' => Some(Colour::Black),
                b'W' => Some(Colour::White),
                b'E' => None,
                _ => return Err(MoveParseError),
            };
            let after = after.strip_prefix(b",").ok_or(MoveParseError)?;
            let (y, after) = scan_int(after).ok_or(MoveParseError)?;
            let after = after.strip_prefix(b",").ok_or(MoveParseError)?;
            let (x, after) = scan_int(after).ok_or(MoveParseError)?;
            if !state.board.contains((x, y)) {
                return Err(MoveParseError);
            }
            paints.push(Paint {
                colour,
                square: (x, y),
            });
            rest = after;
        }
        Ok(Move { solve, paints })
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let pixels = |squares: i8| (1 + i32::from(squares)) * tilesize;
        (pixels(params.w), pixels(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState {
            tilesize: 0,
            looks: vec![None; state.board.squares.len()],
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
    }

    // C: range.c, game_redraw()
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
        let board = &state.board;
        let flash = (flash_time * 5.0 / FLASH_TIME) as i32 % 2 != 0;
        let cursor = ui.cursor_visible.then(|| board.index(ui.cursor));
        for (i, error) in board.errors().into_iter().enumerate() {
            let look = Look {
                square: board.squares[i],
                error,
                cursor: cursor == Some(i),
                flash,
            };
            if ds.looks[i] != Some(look) {
                draw_square(dr, ds, ((i % board.w) as i32, (i / board.w) as i32), look);
                ds.looks[i] = Some(look);
            }
        }
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if !old.completed && new.completed && !new.used_solve {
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

/// The step that colours a square, given by its index.
const fn paint(board: &Board, square: usize, colour: Colour) -> Paint {
    Paint {
        colour: Some(colour),
        square: ((square % board.w) as i32, (square / board.w) as i32),
    }
}

/// What a click makes of a square: from empty to a dot to black if
/// `dot_first`, or the other way round.
const fn next(colour: Option<Colour>, dot_first: bool) -> Option<Colour> {
    match (colour, dot_first) {
        (None, false) | (Some(Colour::White), true) => Some(Colour::Black),
        (None, true) | (Some(Colour::Black), false) => Some(Colour::White),
        (Some(Colour::White), false) | (Some(Colour::Black), true) => None,
    }
}

/// Moves the cursor for an arrow key, or shows it. With Shift, puts a dot on
/// the square it leaves and the one it comes to, if they are empty.
fn move_cursor(board: &Board, ui: &mut Ui, key: CursorKey, shift: bool) -> MoveResult<Move> {
    if !ui.cursor_visible {
        ui.cursor_visible = true;
        return MoveResult::UiUpdate;
    }
    let from = ui.cursor;
    let to = match key {
        CursorKey::Up => (from.0, from.1 - 1),
        CursorKey::Down => (from.0, from.1 + 1),
        CursorKey::Left => (from.0 - 1, from.1),
        CursorKey::Right => (from.0 + 1, from.1),
        CursorKey::Select | CursorKey::Select2 => return MoveResult::Unused,
    };
    let moves = board.contains(to);
    if moves {
        ui.cursor = to;
    }
    if !shift {
        return MoveResult::UiUpdate;
    }
    let dots: Vec<_> = [Some(from), moves.then_some(to)]
        .into_iter()
        .flatten()
        .filter(|&square| board.squares[board.index(square)] == EMPTY)
        .map(Paint::white)
        .collect();
    match (dots.is_empty(), moves) {
        (false, _) => MoveResult::Move(Move::play(dots)),
        (true, true) => MoveResult::UiUpdate,
        (true, false) => MoveResult::Unused,
    }
}

/// Writes the clues, with letters from `a` to `z` for up to 26 empty squares
/// and `_` between two clues with none in between.
#[doc(alias = "newdesc_encode_game_description")]
fn encode_board(squares: &[Square]) -> String {
    let mut out = String::new();
    let mut run = 0;
    for square in squares.iter().map(Some).chain([None]) {
        let clue = match square {
            Some(Square::Open(_)) => {
                run += 1;
                continue;
            }
            Some(Square::Clue(clue)) => Some(clue),
            None => None,
        };
        if run == 0 && clue.is_some() && !out.is_empty() {
            out.push('_');
        }
        while run > 0 {
            let letter = run.min(26);
            out.push(char::from(b'a' - 1 + letter as u8));
            run -= letter;
        }
        if let Some(clue) = clue {
            let _ = write!(out, "{clue}");
        }
    }
    out
}

fn draw_square(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32), look: Look) {
    let (ts, thin) = (ds.tilesize, ds.thin());
    // The lines around it, half of each in the squares next to it.
    let (left, top) = (ds.coord(x) - thin / 2, ds.coord(y) - thin / 2);
    let (cx, cy) = (ds.coord(x) + ts / 2, ds.coord(y) + ts / 2);

    let fill = match look {
        Look { square: BLACK, .. } => match (look.error, look.cursor) {
            (false, false) => Col::Black,
            (false, true) => Col::CursorBlack,
            (true, false) => Col::Error,
            (true, true) => Col::CursorError,
        },
        Look { cursor: true, .. } => Col::Cursor,
        Look { flash: true, .. } => Col::Flash,
        _ => Col::Background,
    };
    outline(dr, (left, top), ts + thin, thin, Col::Grid);
    dr.rect(left + thin, top + thin, ts - thin, ts - thin, fill);
    if look.error {
        outline(dr, (left + thin, top + thin), ts - thin, thin, Col::Error);
    }

    let colour = |normal| if look.error { Col::Error } else { normal };
    match look.square {
        WHITE => {
            let size = (ts + 9) / 10;
            let (x, y) = (cx - size / 2, cy - size / 2);
            dr.rect(x, y, size, size, colour(Col::Dot));
        }
        Square::Open(_) => {}
        Square::Clue(clue) => dr.text(
            cx,
            cy,
            FontType::Variable,
            ts * 3 / 5,
            Align::CENTRE,
            colour(Col::Ink),
            &clue.to_string(),
        ),
    }

    dr.update(left, top, ts + thin, ts + thin);
}

/// Draws the outline of a square of `size` pixels, `thin` pixels wide.
fn outline(dr: &mut Drawing<'_>, (x, y): (i32, i32), size: i32, thin: i32, colour: Col) {
    if thin == 1 {
        dr.rect_outline(x, y, size, size, colour);
        return;
    }
    let end = size - thin;
    dr.rect(x, y, size, thin, colour);
    dr.rect(x, y + end, size, thin, colour);
    dr.rect(x, y, thin, size, colour);
    dr.rect(x + end, y, thin, size, colour);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(params: &str, desc: &str) -> State {
        let mut p = Range::default_params();
        Range::decode_params(&mut p, params);
        Range::validate_params(&p, false).expect("valid parameters");
        Range::validate_desc(&p, desc).expect("a valid description");
        Range::new_game(&mut GameCtx::new(), &p, desc)
    }

    fn play(state: &State, text: &str) -> State {
        let mv = Range::decode_move(state, text).expect("a valid move");
        Range::execute_move(&mut GameCtx::new(), state, &mv).expect("a legal move")
    }

    /// C would try every way to fill the grid.
    #[test]
    fn solving_a_puzzle_without_clues_gives_up() {
        let state = game("64x64", &("z".repeat(157) + "n"));
        let mv = Range::solve(&state, &state, None).expect("never fails");
        assert_eq!(mv.paints, []);
    }

    /// C writes past the end of its arrays.
    #[test]
    fn a_grid_of_black_squares_has_no_hints() {
        let state = play(&game("2x2", "d"), "B,0,0B,0,1B,1,0B,1,1");
        assert_eq!(solver::solve(&state.board), []);
        assert_eq!(state.board.errors(), [true; 4]);
    }

    #[test]
    fn the_smaller_part_is_wrong() {
        // The first square is cut off by the second.
        let state = play(&game("4x1", "d"), "B,0,1");
        assert_eq!(state.board.errors(), [true, false, false, false]);
        assert!(!state.completed);
        // Parts of the same size: the first is right.
        let state = play(&game("3x1", "c"), "B,0,1");
        assert_eq!(state.board.errors(), [false, false, true]);
    }

    #[test]
    fn dots_are_not_needed_to_win() {
        let state = game("3x1", "a1a");
        let state = play(&state, "B,0,0");
        assert!(!state.completed);
        let state = play(&state, "B,0,2");
        assert!(state.completed);
        assert_eq!(state.board.squares[1], Square::Clue(1));
    }
}
