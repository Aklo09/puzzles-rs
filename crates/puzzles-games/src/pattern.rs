//! Port of third_party/puzzles-c/pattern.c (upstream 616da16).
//!
//! Pattern (nonograms, Paint by Numbers): colour each square black or white. The
//! numbers beside a column or row are the lengths of its runs of black squares,
//! in order, with at least one white square between them. The left button colours
//! squares black, the right one white, and the middle one clears them; dragging
//! does a whole line, or an area when clearing. With the keyboard, Enter and
//! Space change the square under the cursor, and an arrow key with Ctrl, Shift or
//! both leaves black, white or cleared squares on its way.
//!
//! In C the solver writes its reasoning to standard output in the
//! `STANDALONE_SOLVER` build (`patternsolver -v`); here [`solve`] writes it to a
//! [`SolverLog`], which the game itself keeps quiet.
//!
//! Known C behaviour kept as is:
//! * the solver doesn't use the white squares that a typed-in puzzle gives, so
//!   Solve can fail on a puzzle that needs them;
//! * Solve colours also the given squares, and Enter, Space and the arrow keys
//!   can make a move that changes nothing, on a given square;
//! * numbers are marked as wrong only by runs that are complete, with white
//!   squares or the edge on both sides: more would give too much away;
//! * a solved game stays solved.
//!
//! Different from C:
//! * above 48 pixels a tile, the grid's lines and the cursor's outline are wider;
//! * the cursor has a colour of its own on black and on white squares (see
//!   [`Col`]);
//! * if a damaged save file has an unusable solution, Solve uses the solver.
//!   C's assertion fails.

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

pub use drawing::DrawState;

const PREFERRED_TILE_SIZE: i32 = 24;
/// In seconds.
const FLASH_TIME: f32 = 0.13;

puzzles_core::palette! {
    /// Pattern's colours.
    pub enum Col {
        /// Behind the numbers.
        Background => Role(Background),
        /// White squares.
        Empty => Specific("empty"),
        /// Black squares.
        Full => Specific("full"),
        /// The numbers.
        Text => Role(Clue),
        /// Squares without a colour.
        Unknown => Specific("unknown"),
        /// The grid's lines.
        Grid => Specific("grid"),
        /// The cursor on a square without a colour.
        Cursor => Specific("cursor"),
        /// The numbers of a line whose runs don't match them.
        Error => Role(Error),
        /// The numbers of the cursor's column and row.
        CursorGuide => Specific("cursor_guide"),
        /// The cursor on a white square. C draws it in `COL_CURSOR`.
        EmptyCursor => Specific("empty_cursor"),
        /// The cursor on a black square. C draws it in `COL_CURSOR`.
        FullCursor => Specific("full_cursor"),
    }
}

/// The size of the grid. Together at least two squares.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Columns, at least 1.
    pub w: i32,
    /// Rows, at least 1.
    pub h: i32,
}

impl Params {
    /// The size of the grid, for valid parameters.
    const fn size(self) -> (usize, usize) {
        (self.w as usize, self.h as usize)
    }
}

/// The colour of a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Colour {
    /// Part of a run.
    #[doc(alias = "GRID_FULL")]
    Black,
    /// Not part of a run.
    #[doc(alias = "GRID_EMPTY")]
    White,
}

impl Colour {
    const fn opposite(self) -> Self {
        match self {
            Self::Black => Self::White,
            Self::White => Self::Black,
        }
    }
}

/// A move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// Colours every square (`S` and a 1 for each black one or a 0, row by row).
    Solve(Vec<Colour>),
    /// Colours an area black, white or not at all, such as `F0,1,2,1`, `E0,1,2,1`
    /// or `U0,1,2,1`. Given squares keep their colour.
    Fill {
        /// `None` clears the squares.
        colour: Option<Colour>,
        /// The first column.
        x: i32,
        /// The first row.
        y: i32,
        /// How many columns.
        w: i32,
        /// How many rows.
        h: i32,
    },
}

/// What a puzzle gives. Its lines are the columns from left to right, and then
/// the rows from top to bottom.
#[doc(alias = "game_state_common")]
#[derive(Clone, Debug)]
struct Clues {
    w: usize,
    h: usize,
    /// The lengths of the runs in each line.
    #[doc(alias = "rowdata")]
    lines: Vec<Vec<usize>>,
    /// The squares with a colour from the start, row by row.
    #[doc(alias = "immutable")]
    given: Vec<Option<Colour>>,
    /// Whether the numbers need a small font: if one above a column has two
    /// digits, or there are too many beside a row.
    #[doc(alias = "fontsize")]
    has_small_font: bool,
}

impl Clues {
    fn new(w: usize, h: usize, lines: Vec<Vec<usize>>, given: Vec<Option<Colour>>) -> Self {
        let (columns, rows) = lines.split_at(w);
        let tiles = drawing::number_tiles(w as i32) as usize;
        let has_small_font = columns.iter().flatten().any(|&run| run >= 10)
            || rows.iter().any(|runs| runs.len() * 3 > tiles * 2 + 2);
        Self {
            w,
            h,
            lines,
            given,
            has_small_font,
        }
    }

    /// The numbers for a picture.
    fn of_picture(w: usize, h: usize, picture: &[Colour]) -> Self {
        let lines = (0..w + h).map(|line| {
            runs(Self::squares(w, h, line).map(|square| Some(picture[square]))).unwrap_or_default()
        });
        Self::new(w, h, lines.collect(), vec![None; w * h])
    }

    /// The squares of a line.
    fn squares(w: usize, h: usize, line: usize) -> impl DoubleEndedIterator<Item = usize> {
        let (start, step, len) = if line < w {
            (line, w, h)
        } else {
            ((line - w) * w, 1, w)
        };
        (0..len).map(move |i| start + i * step)
    }

    fn line(&self, line: usize) -> impl DoubleEndedIterator<Item = usize> + use<> {
        Self::squares(self.w, self.h, line)
    }

    const fn line_len(&self, line: usize) -> usize {
        if line < self.w { self.h } else { self.w }
    }
}

/// The colours of the squares.
#[derive(Clone, Debug)]
pub struct State {
    clues: Rc<Clues>,
    /// Row by row.
    #[doc(alias = "grid")]
    squares: Vec<Option<Colour>>,
    completed: bool,
    #[doc(alias = "cheated")]
    used_solve: bool,
}

/// A mouse button that is held down, and the squares that change when it is let
/// go.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drag {
    #[doc(alias("drag", "release"))]
    button: MouseButton,
    /// What the squares become.
    #[doc(alias = "state")]
    colour: Option<Colour>,
    /// Column and row.
    start: (i32, i32),
    end: (i32, i32),
}

impl Drag {
    /// The first and last column and row.
    fn area(&self) -> ((i32, i32), (i32, i32)) {
        let (start, end) = (self.start, self.end);
        (
            (start.0.min(end.0), start.1.min(end.1)),
            (start.0.max(end.0), start.1.max(end.1)),
        )
    }

    fn contains(&self, (x, y): (i32, i32)) -> bool {
        let (first, last) = self.area();
        (first.0..=last.0).contains(&x) && (first.1..=last.1).contains(&y)
    }
}

/// The mouse button that is held down, and the keyboard cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    drag: Option<Drag>,
    /// Column and row.
    #[doc(alias("cur_x", "cur_y"))]
    cursor: (i32, i32),
    #[doc(alias = "cur_visible")]
    cursor_visible: bool,
}

/// The Pattern puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Pattern;

impl Game for Pattern {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Pattern";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::REQUIRE_RBUTTON.union(GameFlags::STYLUS_SUPPORT);
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params { w: 15, h: 15 }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for size in [10, 15, 20, 25, 30] {
            menu.add_preset(format!("{size}x{size}"), Params { w: size, h: size });
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        params.w = atoi(s.as_bytes());
        params.h = match skip_digits(s.as_bytes()).strip_prefix(b"x") {
            Some(h) => atoi(h),
            None => params.w,
        };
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
        let &Params { w, h } = params;
        if w <= 0 || h <= 0 {
            Err(GameError::new(
                "Width and height must both be greater than zero",
            ))
        } else if w == i32::MAX || h == i32::MAX || w > i32::MAX / h {
            Err(GameError::new("Puzzle must not be unreasonably large"))
        } else if w * h < 2 {
            Err(GameError::new("Grid must contain at least two squares"))
        } else {
            Ok(())
        }
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let (w, h) = params.size();
        let picture = generator::generate(w, h, rng);
        let clues = Clues::of_picture(w, h, &picture);
        let lines = clues.lines.iter().map(|runs| {
            let runs: Vec<String> = runs.iter().map(ToString::to_string).collect();
            runs.join(".")
        });
        let lines: Vec<String> = lines.collect();
        let mut aux = String::new();
        Self::encode_move(&Move::Solve(picture), &mut aux);
        NewDesc {
            desc: lines.join("/"),
            aux: Some(aux),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let (w, h) = params.size();
        let mut rest = desc.as_bytes();
        let mut end = None;
        for line in 0..w + h {
            let is_column = line < w;
            let mut room = if is_column { h } else { w } + 1;
            let has_numbers = rest.first().is_some_and(u8::is_ascii_digit);
            loop {
                if has_numbers {
                    let number = atoi(rest);
                    rest = skip_digits(rest);
                    let Some(number) = usize::try_from(number).ok().filter(|&n| n > 0) else {
                        return Err(GameError::new("all clues must be positive"));
                    };
                    if number >= i32::MAX as usize {
                        return Err(GameError::new("at least one clue is grossly excessive"));
                    }
                    let Some(left) = room.checked_sub(number + 1) else {
                        return Err(GameError::new(if is_column {
                            "at least one column contains more numbers than will fit"
                        } else {
                            "at least one row contains more numbers than will fit"
                        }));
                    };
                    room = left;
                }
                (end, rest) = match rest {
                    [] => (None, rest),
                    [c, after @ ..] => (Some(*c), after),
                };
                if !has_numbers || end != Some(b'.') {
                    break;
                }
            }
            let is_last = line + 1 == w + h;
            let message = match end {
                Some(b'/') if is_last => "too many row/column specifications",
                None | Some(b',') if !is_last => "too few row/column specifications",
                None | Some(b'/' | b',') => continue,
                Some(_) => "unrecognised character in game specification",
            };
            return Err(GameError::new(message));
        }
        if end == Some(b',') {
            validate_given(rest, w * h)?;
        }
        Ok(())
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let (w, h) = params.size();
        // Descriptions have passed `validate_desc`.
        let (numbers, letters) = desc.split_once(',').unwrap_or((desc, ""));
        let mut lines: Vec<Vec<usize>> = numbers
            .split('/')
            .map(|runs| {
                let runs = runs.split('.').map(|run| atoi(run.as_bytes()));
                runs.filter_map(|run| usize::try_from(run).ok().filter(|&run| run > 0))
                    .collect()
            })
            .collect();
        lines.resize(w + h, Vec::new());

        let mut given = vec![None; w * h];
        let mut next = 0;
        for c in letters.bytes() {
            let skip = usize::from(c.to_ascii_lowercase().saturating_sub(b'a'));
            next += skip;
            if skip < 25 {
                if let Some(given) = given.get_mut(next) {
                    *given = Some(if c.is_ascii_uppercase() {
                        Colour::Black
                    } else {
                        Colour::White
                    });
                }
                next += 1;
            }
        }
        State {
            squares: given.clone(),
            clues: Rc::new(Clues::new(w, h, lines, given)),
            completed: false,
            used_solve: false,
        }
    }

    fn solve(original: &State, _current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        if let Some(mv) = aux.and_then(|aux| Self::decode_move(original, aux).ok()) {
            return Ok(mv);
        }
        let squares = solver::solve(&original.clues, &mut SolverLog::quiet());
        let solution: Option<Vec<Colour>> = squares.into_iter().collect();
        solution
            .map(Move::Solve)
            .ok_or_else(|| GameError::new("Solving algorithm cannot complete this puzzle"))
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
        Some(match next_colour(state.at(ui.cursor)?, key) {
            Some(Colour::Black) => "Black",
            Some(Colour::White) => "White",
            None => "Grey",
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
        let (w, h) = (state.clues.w as i32, state.clues.h as i32);
        match button.kind {
            ButtonKind::Mouse(mouse, MouseAction::Press) => {
                let square = ds.square_at(x, y);
                let Some(colour) = state.at(square) else {
                    return MoveResult::Unused;
                };
                let is_stylus = button.mods.contains(Modifiers::STYLUS);
                ui.drag = Some(Drag {
                    button: mouse,
                    colour: match mouse {
                        MouseButton::Left if is_stylus => next_colour(colour, CursorKey::Select),
                        MouseButton::Right if is_stylus => next_colour(colour, CursorKey::Select2),
                        MouseButton::Left => Some(Colour::Black),
                        MouseButton::Right => Some(Colour::White),
                        MouseButton::Middle => None,
                    },
                    start: square,
                    end: square,
                });
                ui.cursor_visible = false;
                MoveResult::UiUpdate
            }
            ButtonKind::Mouse(mouse, action) => {
                let Some(drag) = ui.drag.as_mut().filter(|drag| drag.button == mouse) else {
                    return MoveResult::Unused;
                };
                if action == MouseAction::Release {
                    let drag = *drag;
                    ui.drag = None;
                    return finish_drag(state, &drag);
                }
                let (mut x, mut y) = ds.square_at(x, y);
                // Only an area to clear may be more than a line.
                if drag.colour.is_some() {
                    if x.abs_diff(drag.start.0) > y.abs_diff(drag.start.1) {
                        y = drag.start.1;
                    } else {
                        x = drag.start.0;
                    }
                }
                drag.end = (x.clamp(0, w - 1), y.clamp(0, h - 1));
                MoveResult::UiUpdate
            }
            ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) => {
                if !ui.cursor_visible {
                    ui.cursor_visible = true;
                    return MoveResult::UiUpdate;
                }
                let Some(colour) = state.at(ui.cursor) else {
                    return MoveResult::Unused;
                };
                MoveResult::Move(Move::Fill {
                    colour: next_colour(colour, key),
                    x: ui.cursor.0,
                    y: ui.cursor.1,
                    w: 1,
                    h: 1,
                })
            }
            ButtonKind::Cursor(key) => {
                let from = ui.cursor;
                let ((x, y), visible) = (&mut ui.cursor, &mut ui.cursor_visible);
                let result = move_cursor(Button::cursor(key), x, y, w, h, false, Some(visible));
                let to = ui.cursor;
                let colour = match (
                    button.mods.contains(Modifiers::CTRL),
                    button.mods.contains(Modifiers::SHIFT),
                ) {
                    (false, false) => return result,
                    (true, false) => Some(Colour::Black),
                    (false, true) => Some(Colour::White),
                    (true, true) => None,
                };
                if state.at(from) == Some(colour) && state.at(to) == Some(colour) {
                    return result;
                }
                MoveResult::Move(Move::Fill {
                    colour,
                    x: from.0.min(to.0),
                    y: from.1.min(to.1),
                    w: (from.0 - to.0).abs() + 1,
                    h: (from.1 - to.1).abs() + 1,
                })
            }
            _ => MoveResult::Unused,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        match mv {
            Move::Solve(colours) => {
                if colours.len() != state.squares.len() {
                    return None;
                }
                state.squares = colours.iter().copied().map(Some).collect();
                state.completed = true;
                state.used_solve = true;
            }
            &Move::Fill { colour, x, y, w, h } => {
                let range = |start: i32, count: i32, len: usize| {
                    let start = usize::try_from(start).ok()?;
                    let end = start.checked_add(usize::try_from(count).ok()?)?;
                    (end <= len).then_some(start..end)
                };
                let columns = range(x, w, from.clues.w)?;
                for y in range(y, h, from.clues.h)? {
                    for square in columns.clone().map(|x| y * from.clues.w + x) {
                        if from.clues.given[square].is_none() {
                            state.squares[square] = colour;
                        }
                    }
                }
                state.completed = state.completed || state.is_solved();
            }
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        match mv {
            Move::Solve(colours) => {
                out.push('S');
                out.extend(colours.iter().map(|&colour| match colour {
                    Colour::Black => '1',
                    Colour::White => '0',
                }));
            }
            Move::Fill { colour, x, y, w, h } => {
                let kind = match colour {
                    Some(Colour::Black) => 'F',
                    Some(Colour::White) => 'E',
                    None => 'U',
                };
                let _ = write!(out, "{kind}{x},{y},{w},{h}");
            }
        }
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        let (&kind, rest) = text.as_bytes().split_first().ok_or(MoveParseError)?;
        let colour = match kind {
            b'S' if rest.len() == state.squares.len() => {
                let colours = rest.iter().map(|&c| match c {
                    b'1' => Colour::Black,
                    _ => Colour::White,
                });
                return Ok(Move::Solve(colours.collect()));
            }
            b'F' => Some(Colour::Black),
            b'E' => Some(Colour::White),
            b'U' => None,
            _ => return Err(MoveParseError),
        };
        // As in C, anything may follow.
        let numbers = || {
            let (x, rest) = scan_int(rest)?;
            let (y, rest) = scan_int(rest.strip_prefix(b",")?)?;
            let (w, rest) = scan_int(rest.strip_prefix(b",")?)?;
            let (h, _) = scan_int(rest.strip_prefix(b",")?)?;
            Some(Move::Fill { colour, x, y, w, h })
        };
        numbers().ok_or(MoveParseError)
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        (
            drawing::pixels(params.w, tilesize),
            drawing::pixels(params.h, tilesize),
        )
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(&state.clues)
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
        drawing::redraw(dr, ds, state, ui, flash_time);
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
    /// What is in a square, or `None` outside the grid.
    #[expect(clippy::option_option, reason = "the inner one is the square's")]
    fn at(&self, (x, y): (i32, i32)) -> Option<Option<Colour>> {
        let x = usize::try_from(x).ok().filter(|&x| x < self.clues.w)?;
        let y = usize::try_from(y).ok().filter(|&y| y < self.clues.h)?;
        Some(self.squares[y * self.clues.w + x])
    }

    /// Whether every square has a colour and every line the right runs.
    fn is_solved(&self) -> bool {
        self.clues.lines.iter().enumerate().all(|(line, clue)| {
            runs(self.clues.line(line).map(|square| self.squares[square])).as_ref() == Some(clue)
        })
    }

    /// Whether the complete runs in a line can't be right. A run is complete
    /// between white squares or edges.
    ///
    /// Runs with only white squares between them have to be neighbours in the
    /// numbers too, others only in the same order.
    #[doc(alias = "check_errors")]
    fn is_wrong(&self, line: usize) -> bool {
        let mut matcher = RunMatcher {
            clue: &self.clues.lines[line],
            next: 0,
            // The edge counts as a run of no squares.
            linked: 1,
        };
        // The length so far of a run that began at a white square or the edge.
        let mut run = Some(0);
        let squares = self.clues.line(line).map(|square| self.squares[square]);
        for square in squares.chain([Some(Colour::White)]) {
            match square {
                None => {
                    run = None;
                    matcher.linked = 0;
                }
                Some(Colour::Black) => run = run.map(|run| run + 1),
                Some(Colour::White) => {
                    if run.is_some_and(|run| run > 0 && !matcher.find(run)) {
                        return true;
                    }
                    run = Some(0);
                }
            }
        }
        !matcher.find(0)
    }
}

/// Finds complete runs in the numbers of a line, from left to right. The numbers
/// have a 0 before and after them, for the edges.
#[doc(alias = "errcheck_state")]
#[derive(Debug)]
struct RunMatcher<'a> {
    clue: &'a [usize],
    /// The first place where the next run can be.
    #[doc(alias = "rowpos")]
    next: usize,
    /// How many runs there were since the last square without a colour. They have
    /// to match along with the next one.
    #[doc(alias = "ncontig")]
    linked: usize,
}

impl RunMatcher<'_> {
    #[doc(alias = "errcheck_found_run")]
    fn find(&mut self, run: usize) -> bool {
        // The number `back` places before `place`, or 0 before the first.
        let number = |place: usize, back: usize| {
            let at = place.checked_sub(back);
            at.and_then(|at| self.clue.get(at)).copied().unwrap_or(0)
        };
        let found = (self.next..=self.clue.len()).find(|&place| {
            number(place, 0) == run
                && (1..=self.linked).all(|back| number(place, back) == number(self.next, back))
        });
        if let Some(place) = found {
            self.next = place + 1;
            self.linked += 1;
        }
        found.is_some()
    }
}

/// The colour after another when a key or a stylus changes a square: black after
/// none and then white with the first key, and the other way round with the
/// second.
const fn next_colour(colour: Option<Colour>, key: CursorKey) -> Option<Colour> {
    let (first, second) = match key {
        CursorKey::Select2 => (Colour::White, Colour::Black),
        _ => (Colour::Black, Colour::White),
    };
    match colour {
        None => Some(first),
        Some(colour) if colour as u8 == first as u8 => Some(second),
        Some(_) => None,
    }
}

/// The move that letting go of a button makes, if it changes anything.
fn finish_drag(state: &State, drag: &Drag) -> MoveResult<Move> {
    let ((x, y), last) = drag.area();
    let w = state.clues.w;
    let is_change = state.squares.iter().enumerate().any(|(square, &old)| {
        drag.contains(((square % w) as i32, (square / w) as i32))
            && state.clues.given[square].is_none()
            && old != drag.colour
    });
    if is_change {
        MoveResult::Move(Move::Fill {
            colour: drag.colour,
            x,
            y,
            w: last.0 - x + 1,
            h: last.1 - y + 1,
        })
    } else {
        MoveResult::UiUpdate
    }
}

/// Solves a puzzle as far as looking at one column or row at a time goes. Squares
/// that this leaves open are `None`.
///
/// It doesn't look at what the player coloured. The log gets the text of C's
/// `patternsolver -v`, without the result.
#[must_use]
pub fn solve(state: &State, log: &mut SolverLog) -> Vec<Option<Colour>> {
    solver::solve(&state.clues, log)
}

/// The lengths of the runs of black squares, or `None` if a square has no colour.
#[doc(alias = "compute_rowdata")]
fn runs(squares: impl Iterator<Item = Option<Colour>>) -> Option<Vec<usize>> {
    let mut runs = Vec::new();
    let mut run = 0;
    for square in squares.chain([Some(Colour::White)]) {
        if square? == Colour::Black {
            run += 1;
        } else if run > 0 {
            runs.push(run);
            run = 0;
        }
    }
    Some(runs)
}

/// Checks the squares that a description gives: `a` to `y` for a white one after
/// 0 to 24 others, `A` to `Y` for a black one, and `z` or `Z` for 25 others.
fn validate_given(letters: &[u8], area: usize) -> Result<(), GameError> {
    let mut letters = letters.iter();
    let mut next = 0;
    while next < area {
        next += match letters.next() {
            Some(c) if c.is_ascii_alphabetic() => {
                let skip = usize::from(c.to_ascii_lowercase() - b'a');
                // The last letter can leave out its square.
                if skip < 25 && next + skip < area {
                    skip + 1
                } else {
                    skip
                }
            }
            Some(_) => {
                return Err(GameError::new(
                    "unrecognised character in clue-squares section",
                ));
            }
            None => return Err(GameError::new("too little data in clue-squares section")),
        };
        if next > area {
            return Err(GameError::new("too much data in clue-squares section"));
        }
    }
    if letters.next().is_some() {
        return Err(GameError::new("too much data in clue-squares section"));
    }
    Ok(())
}

/// Draws the board with characters, and the numbers above and to its left.
#[doc(alias = "game_text_format")]
fn format_board(state: &State) -> String {
    let clues = &*state.clues;
    let (columns, rows) = clues.lines.split_at(clues.w);
    let digits = |run: &usize| run.to_string().len();
    // The characters from one column to the next.
    let cell = columns.iter().flatten().map(digits).max().unwrap_or(0);
    let cell = (cell + 1).max(3);
    let rows: Vec<String> = rows
        .iter()
        .map(|runs| {
            let runs: Vec<String> = runs.iter().map(ToString::to_string).collect();
            runs.join(" ")
        })
        .collect();
    let left = rows.iter().map(String::len).max().unwrap_or(0);
    let above = columns.iter().map(Vec::len).max().unwrap_or(0);

    let mut out = String::new();
    for i in 0..above {
        let _ = write!(out, "{:left$}", "");
        for runs in columns {
            // The numbers end right above the grid.
            let run = (i + runs.len()).checked_sub(above).map(|i| runs[i]);
            let run = run.map_or_default(|run| run.to_string());
            let _ = write!(out, " {run:>width$}", width = cell - 1);
        }
        out.push_str(" \n");
    }
    let edge = format!("+{}", "-".repeat(cell - 1)).repeat(clues.w);
    let edge = format!("{:left$}{edge}+\n", "");
    out.push_str(&edge);
    for (squares, runs) in state.squares.chunks(clues.w).zip(&rows) {
        let _ = write!(out, "{runs:>left$}");
        for square in squares {
            out.push('|');
            let c = match square {
                None => " ",
                Some(Colour::Black) => "#",
                Some(Colour::White) => ".",
            };
            out.push_str(&c.repeat(cell - 1));
        }
        out.push_str("|\n");
        out.push_str(&edge);
    }
    out
}
