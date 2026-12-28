//! Port of third_party/puzzles-c/rect.c (upstream 616da16).
//!
//! Rectangles: divide the grid into rectangles, each with just one number, which
//! is its area. Dragging from one corner or square to another draws the outline
//! of a rectangle and clears the lines inside it; with the right button, it only
//! clears the lines inside. A click on an edge adds or takes away one line. With
//! the keyboard, Enter starts and ends a rectangle and Space clears lines, each
//! from the square under the cursor to where the arrow keys take it; the other
//! of the two, Escape or Backspace cancels. Finished rectangles are shaded.
//!
//! Known C behaviour kept as is:
//! * Solve doesn't count as solving the game: it goes on, and is won by the next
//!   move that leaves the solution as it is;
//! * Solve draws what the solver found, also if it is stuck or the clues
//!   contradict each other;
//! * a click just outside the grid, but in the middle of where a square would be,
//!   counts as one on the square inside;
//! * the expansion factor of a parameter string can have an exponent, but then
//!   what follows it isn't read.
//!
//! Different from C:
//! * a grid one square wide or high can have an expansion factor, which then only
//!   counts for its length. C runs out of memory;
//! * letting go of a mouse button that was pressed outside the grid leaves a
//!   rectangle started with the keyboard alone. C's assertion fails;
//! * Solve works on a typed-in puzzle without numbers, and draws no lines. C reads
//!   through a null pointer;
//! * an unfinished square whose edges are all outlined for clearing is drawn, also
//!   if nothing was drawn before. C takes it for drawn, so it stays black after
//!   the window changes size.

mod board;
mod drawing;
mod generator;
mod solver;

use std::cmp::Ordering;
use std::fmt::Write as _;
use std::rc::Rc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::Drawing;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atof, atoi, format_g, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

pub use board::{Block, Edge, Edges};
use board::{Size, all_edges, find_correct};
pub use drawing::DrawState;

const PREFERRED_TILE_SIZE: i32 = 24;
/// In seconds.
const FLASH_TIME: f32 = 0.13;

puzzles_core::palette! {
    /// Rectangles' colours.
    pub enum Col {
        /// Also the squares that aren't in a finished rectangle.
        Background => Role(Background),
        /// The squares of finished rectangles.
        Correct => Specific("correct"),
        /// The player's lines, and the frame.
        Line => Role(Ink),
        /// The numbers.
        #[doc(alias = "COL_TEXT")]
        Clue => Role(Clue),
        /// The thin lines between squares.
        Grid => Specific("grid"),
        /// The outline of a rectangle being drawn.
        Drag => Specific("drag"),
        /// The outline of a rectangle being cleared.
        #[doc(alias = "COL_DRAGERASE")]
        Erase => Specific("erase"),
        /// The square under the cursor, if it isn't in a finished rectangle.
        Cursor => Specific("cursor"),
        /// The square under the cursor in a finished rectangle. C draws it in
        /// `COL_CURSOR`.
        CorrectCursor => Specific("correct_cursor"),
    }
}

/// The size of the grid, and how to generate it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Params {
    /// Columns.
    pub w: i32,
    /// Rows.
    pub h: i32,
    /// The generator starts with a grid smaller by a factor of one more than
    /// this, and stretches it, which gives larger rectangles. At least 0.
    #[doc(alias = "expandfactor")]
    pub expansion: f32,
    /// Whether puzzles must have one solution.
    #[doc(alias = "unique")]
    pub is_unique: bool,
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

/// A move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// Draws all the lines of a solution and no others: `S`, then `1` or `0`
    /// for each vertical edge row by row, and for each horizontal one.
    Solve(Edges<bool>),
    /// Draws the outline of a rectangle and clears the lines inside, such as
    /// `R0,1,3,2` for three columns and two rows from the first column and the
    /// second row.
    Outline(Block),
    /// Clears the lines inside a rectangle, such as `E0,1,3,2`.
    Clear(Block),
    /// Adds a line or takes it away, such as `H0,1` for a horizontal and
    /// `V1,0` for a vertical one.
    Toggle(Edge),
}

/// The numbers and the lines.
#[derive(Clone, Debug)]
pub struct State {
    /// Row by row, with 0 for a square without a number.
    #[doc(alias = "grid")]
    numbers: Rc<[i32]>,
    /// Whether there is a line.
    edges: Edges<bool>,
    /// Whether each square is in a finished rectangle.
    correct: Vec<bool>,
    completed: bool,
    used_solve: bool,
}

/// A rectangle that is being drawn or cleared. Points are in halves of a square:
/// an odd column is in the middle of a square, an even one on an edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drag {
    start: (i32, i32),
    end: (i32, i32),
    /// The squares that it touches, or `None` if it ends outside the grid.
    #[doc(alias("x1", "y1", "x2", "y2"))]
    block: Option<Block>,
    /// Whether it ever left its start. If not, it is a click.
    #[doc(alias = "dragged")]
    has_moved: bool,
    #[doc(alias = "erasing")]
    is_clearing: bool,
    #[doc(alias = "cur_dragging")]
    is_keyboard: bool,
}

/// The rectangle that is being drawn, and the keyboard cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    drag: Option<Drag>,
    /// Column and row.
    #[doc(alias("cur_x", "cur_y"))]
    cursor: (i32, i32),
    #[doc(alias = "cur_visible")]
    cursor_visible: bool,
}

/// What an input does to the rectangle that is being drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Phase {
    Start,
    Continue,
    End,
}

/// The Rectangles puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Rectangles;

impl Game for Rectangles {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Rectangles";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;
    const WANTS_STATUSBAR: bool = true;

    fn default_params() -> Params {
        Params {
            w: 7,
            h: 7,
            expansion: 0.0,
            is_unique: true,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for size in [7, 9, 11, 13, 15, 17, 19] {
            let params = Params {
                w: size,
                h: size,
                ..Self::default_params()
            };
            menu.add_preset(format!("{size}x{size}"), params);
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
        if let Some(expansion) = rest.strip_prefix(b"e") {
            params.expansion = atof(expansion) as f32;
            let is_number = |c: &u8| c.is_ascii_digit() || *c == b'.';
            let len = expansion.iter().take_while(|c| is_number(c)).count();
            rest = &expansion[len..];
        }
        if rest.starts_with(b"a") {
            params.is_unique = false;
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = format!("{}x{}", params.w, params.h);
        if full && params.expansion != 0.0 {
            s.push('e');
            s += &format_g(params.expansion.into());
        }
        if full && !params.is_unique {
            s.push('a');
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::string("Expansion factor", format_g(params.expansion.into())),
            ConfigItem::boolean("Ensure unique solution", params.is_unique),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [w, h, expansion, unique] = config
            && let (Some(w), Some(h)) = (w.as_str(), h.as_str())
            && let Some(expansion) = expansion.as_str()
            && let ConfigValue::Bool(is_unique) = unique.value
        {
            Ok(Params {
                w: atoi(w.as_bytes()),
                h: atoi(h.as_bytes()),
                expansion: atof(expansion.as_bytes()) as f32,
                is_unique,
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        if params.w <= 0 || params.h <= 0 {
            Err(GameError::new(
                "Width and height must both be greater than zero",
            ))
        } else if params.w > i32::MAX / params.h {
            Err(GameError::new(
                "Width times height must not be unreasonably large",
            ))
        } else if params.w * params.h < 2 {
            Err(GameError::new("Grid area must be greater than one"))
        } else if params.expansion < 0.0 {
            Err(GameError::new("Expansion factor may not be negative"))
        } else {
            Ok(())
        }
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let puzzle = generator::generate(params, rng);
        let mut aux = String::new();
        Self::encode_move(&Move::Solve(puzzle.solution), &mut aux);
        NewDesc {
            desc: encode_numbers(&puzzle.numbers),
            aux: Some(aux),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let mut squares = 0_usize;
        let mut rest = desc.as_bytes();
        while let [c, after @ ..] = rest {
            rest = after;
            match c {
                b'a'..=b'z' => squares += usize::from(c - b'a') + 1,
                b'_' => {}
                b'1'..=b'9' => {
                    squares += 1;
                    rest = skip_digits(after);
                }
                _ => {
                    return Err(GameError::new("Invalid character in game description"));
                }
            }
        }
        let area = params.size().area();
        match squares.cmp(&area) {
            Ordering::Less => Err(GameError::new("Not enough data to fill grid")),
            Ordering::Greater => Err(GameError::new("Too much data to fit in grid")),
            Ordering::Equal => Ok(()),
        }
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let size = params.size();
        let mut numbers = Vec::with_capacity(size.area());
        let mut rest = desc.as_bytes();
        while let [c, after @ ..] = rest {
            match c {
                b'a'..=b'z' => {
                    numbers.resize(numbers.len() + usize::from(c - b'a') + 1, 0);
                    rest = after;
                }
                b'0'..=b'9' => {
                    numbers.push(atoi(rest));
                    rest = skip_digits(rest);
                }
                _ => rest = after,
            }
        }
        // Does nothing if the description passed `validate_desc`.
        numbers.resize(size.area(), 0);
        let edges = Edges::new(size, false);
        State {
            correct: find_correct(&numbers, &edges),
            numbers: numbers.into(),
            edges,
            completed: false,
            used_solve: false,
        }
    }

    fn solve(original: &State, _current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        if let Some(mv) = aux.and_then(|aux| Self::decode_move(original, aux).ok()) {
            return Ok(mv);
        }
        Ok(Move::Solve(generator::solve_state(original)))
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

    fn current_key_label(ui: &Ui, _state: &State, button: Button) -> Option<&'static str> {
        let ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) = button.kind else {
            return None;
        };
        if !button.mods.is_empty() || !ui.cursor_visible {
            return None;
        }
        let is_clearing = key == CursorKey::Select2;
        match ui.drag {
            None => Some(if is_clearing { "Erase" } else { "Mark" }),
            Some(drag) if !drag.is_keyboard => None,
            Some(drag) if drag.has_moved && drag.is_clearing == is_clearing => Some("Done"),
            Some(_) => Some("Cancel"),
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
        let size = state.edges.size();
        let is_keyboard_drag = ui.drag.is_some_and(|drag| drag.is_keyboard);
        let mut point = ds.point_at(x, y);
        let mut is_clearing = false;
        let mut has_changed = true;
        let phase;
        match button.kind {
            ButtonKind::Mouse(mouse @ (MouseButton::Left | MouseButton::Right), action) => {
                is_clearing = mouse == MouseButton::Right;
                match action {
                    MouseAction::Press => {
                        if is_keyboard_drag {
                            ui.drag = None;
                        }
                        ui.cursor_visible = false;
                        phase = Phase::Start;
                    }
                    MouseAction::Drag => {
                        has_changed = false;
                        phase = Phase::Continue;
                    }
                    MouseAction::Release if is_keyboard_drag => return MoveResult::Unused,
                    MouseAction::Release => {
                        has_changed = std::mem::take(&mut ui.cursor_visible);
                        phase = Phase::End;
                    }
                }
            }
            ButtonKind::Cursor(
                key @ (CursorKey::Up | CursorKey::Down | CursorKey::Left | CursorKey::Right),
            ) => {
                let ((x, y), visible) = (&mut ui.cursor, &mut ui.cursor_visible);
                let (w, h) = (size.w as i32, size.h as i32);
                // C ignores modifiers here.
                let result = move_cursor(Button::cursor(key), x, y, w, h, false, Some(visible));
                if !is_keyboard_drag || result != MoveResult::UiUpdate {
                    return result;
                }
                point = middle(ui.cursor);
                phase = Phase::Continue;
            }
            ButtonKind::Cursor(key) => {
                if ui.drag.is_some() && !is_keyboard_drag {
                    return MoveResult::Unused;
                }
                if !ui.cursor_visible {
                    ui.cursor_visible = true;
                    return MoveResult::UiUpdate;
                }
                point = middle(ui.cursor);
                is_clearing = key == CursorKey::Select2;
                phase = if is_keyboard_drag {
                    Phase::End
                } else {
                    Phase::Start
                };
            }
            // Backspace and Escape.
            ButtonKind::Key('\u{8}' | '\u{1b}') => {
                if is_keyboard_drag {
                    ui.drag = None;
                } else {
                    ui.cursor_visible = false;
                }
                return MoveResult::UiUpdate;
            }
            _ => return MoveResult::Unused,
        }

        let is_inside = is_on_grid(size, point);
        if phase == Phase::Start && is_inside {
            ui.drag = Some(Drag {
                start: point,
                end: point,
                block: Some(block_between(point, point)),
                has_moved: false,
                is_clearing,
                is_keyboard: matches!(button.kind, ButtonKind::Cursor(_)),
            });
        } else if let Some(drag) = &mut ui.drag
            && drag.end != point
        {
            // Also if another button is pressed outside the grid.
            drag.has_moved = true;
            drag.end = point;
            drag.block = is_inside.then(|| block_between(drag.start, point));
            has_changed = true;
        }
        if phase == Phase::End
            && let Some(drag) = ui.drag.take()
        {
            has_changed = true;
            // Letting go of another button cancels.
            if drag.is_clearing == is_clearing
                && let Some(mv) = drag_move(state, &drag)
            {
                return MoveResult::Move(mv);
            }
        }
        if has_changed {
            MoveResult::UiUpdate
        } else {
            MoveResult::Unused
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let size = from.edges.size();
        let is_inside = |block: &Block| {
            (block.x.checked_add(block.w)).is_some_and(|x| x <= size.w)
                && (block.y.checked_add(block.h)).is_some_and(|y| y <= size.h)
        };
        let mut state = from.clone();
        match mv {
            Move::Solve(edges) => {
                if edges.size() != size {
                    return None;
                }
                state.edges.clone_from(edges);
                state.used_solve = true;
            }
            Move::Outline(block) => {
                if !is_inside(block) {
                    return None;
                }
                for (edge, is_outline) in size.edges_of(*block) {
                    state.edges[edge] = is_outline;
                }
            }
            Move::Clear(block) => {
                if !is_inside(block) {
                    return None;
                }
                for (edge, is_outline) in size.edges_of(*block) {
                    state.edges[edge] &= is_outline;
                }
            }
            Move::Toggle(edge) => {
                let line = state.edges.get(*edge)?;
                state.edges[*edge] = !line;
            }
        }
        state.correct = find_correct(&state.numbers, &state.edges);
        // Solve leaves the game open, as in C.
        if !matches!(mv, Move::Solve(_)) {
            state.completed |= state.correct.iter().all(|&correct| correct);
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        // Writing to a string can't fail.
        let _ = match mv {
            Move::Solve(edges) => {
                out.push('S');
                out.extend(all_edges(edges.size()).map(|edge| if edges[edge] { '1' } else { '0' }));
                Ok(())
            }
            Move::Outline(Block { x, y, w, h }) => write!(out, "R{x},{y},{w},{h}"),
            Move::Clear(Block { x, y, w, h }) => write!(out, "E{x},{y},{w},{h}"),
            Move::Toggle(Edge::Above(x, y)) => write!(out, "H{x},{y}"),
            Move::Toggle(Edge::Before(x, y)) => write!(out, "V{x},{y}"),
        };
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        // As C: text after a move is ignored, and lines missing from a solution
        // aren't there.
        let (&kind, rest) = text.as_bytes().split_first().ok_or(MoveParseError)?;
        if kind == b'S' {
            let size = state.edges.size();
            let mut edges = Edges::new(size, false);
            for (edge, &c) in all_edges(size).zip(rest) {
                edges[edge] = c == b'1';
            }
            return Ok(Move::Solve(edges));
        }
        match kind {
            b'R' | b'E' => {
                let [x, y, w, h] = scan_numbers(rest)?;
                let block = Block { x, y, w, h };
                Ok(if kind == b'R' {
                    Move::Outline(block)
                } else {
                    Move::Clear(block)
                })
            }
            b'H' => scan_numbers(rest).map(|[x, y]| Move::Toggle(Edge::Above(x, y))),
            b'V' => scan_numbers(rest).map(|[x, y]| Move::Toggle(Edge::Before(x, y))),
            _ => Err(MoveParseError),
        }
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let pixels = |squares: i32| {
            squares
                .saturating_mul(tilesize)
                .saturating_add(drawing::margin(tilesize).saturating_mul(2))
                .saturating_add(1)
        };
        (pixels(params.w), pixels(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(state.edges.size())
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
        drawing::redraw(dr, ds, state, ui, flash_time != 0.0);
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

/// The middle of a square, in halves of a square.
const fn middle((x, y): (i32, i32)) -> (i32, i32) {
    (2 * x + 1, 2 * y + 1)
}

/// Whether a point, in halves of a square, is on the grid or its border.
fn is_on_grid(size: Size, (x, y): (i32, i32)) -> bool {
    let is_within =
        |x: i32, squares: usize| usize::try_from(x).is_ok_and(|x| x.div_ceil(2) <= squares);
    is_within(x, size.w) && is_within(y, size.h)
}

/// The squares touched by a rectangle between two points on the grid, in halves
/// of a square.
fn block_between(one: (i32, i32), other: (i32, i32)) -> Block {
    let range = |one: i32, other: i32| {
        let first = one.min(other).max(0) as usize / 2;
        let end = (one.max(other).max(0) as usize).div_ceil(2);
        (first, end - first)
    };
    let (x, w) = range(one.0, other.0);
    let (y, h) = range(one.1, other.1);
    Block { x, y, w, h }
}

/// The move that ends a drag, or `None` if it would change nothing or ends
/// outside the grid.
#[doc(alias = "ui_draw_rect")]
fn drag_move(state: &State, drag: &Drag) -> Option<Move> {
    let block = drag.block?;
    if !drag.has_moved {
        let (x, y) = drag.end;
        let (column, row) = (block.x, block.y);
        let edge = match (x % 2 != 0, y % 2 != 0) {
            (true, false) => Edge::Above(column, row),
            (false, true) => Edge::Before(column, row),
            _ => return None,
        };
        return state.edges.get(edge).map(|_| Move::Toggle(edge));
    }
    let mut edges = state.edges.size().edges_of(block);
    if drag.is_clearing {
        edges
            .any(|(edge, is_outline)| !is_outline && state.edges[edge])
            .then_some(Move::Clear(block))
    } else {
        edges
            .any(|(edge, is_outline)| state.edges[edge] != is_outline)
            .then_some(Move::Outline(block))
    }
}

/// Writes the numbers: `a` to `z` for 1 to 26 squares without one, and `_`
/// between numbers with none in between.
fn encode_numbers(numbers: &[i32]) -> String {
    let mut out = String::new();
    let mut run = 0_usize;
    let flush = |out: &mut String, run: &mut usize| {
        while *run > 0 {
            let part = (*run).min(26);
            out.push(char::from(b'a' - 1 + part as u8));
            *run -= part;
        }
    };
    for &number in numbers {
        if number == 0 {
            run += 1;
            continue;
        }
        if run == 0 && !out.is_empty() {
            out.push('_');
        }
        flush(&mut out, &mut run);
        let _ = write!(out, "{number}");
    }
    flush(&mut out, &mut run);
    out
}

/// Reads numbers with commas between them. None can be negative.
fn scan_numbers<const N: usize>(text: &[u8]) -> Result<[usize; N], MoveParseError> {
    let mut numbers = [0; N];
    let mut rest = text;
    for (i, number) in numbers.iter_mut().enumerate() {
        if i > 0 {
            rest = rest.strip_prefix(b",").ok_or(MoveParseError)?;
        }
        let value;
        (value, rest) = scan_int(rest).ok_or(MoveParseError)?;
        *number = usize::try_from(value).map_err(|_| MoveParseError)?;
    }
    Ok(numbers)
}

/// Draws the board with characters.
#[doc(alias = "game_text_format")]
fn format_board(state: &State) -> String {
    let Size { w, h } = state.edges.size();
    // One character would look silly.
    let widths = state.numbers.iter().map(|number| number.to_string().len());
    let width = widths.max().unwrap_or(0).max(2);
    // The border of the grid counts as lines. C looks for a line beside the last
    // column or below the last row too, where there is none.
    let is_across =
        |x: usize, y: usize| y == 0 || y == h || state.edges.get(Edge::Above(x, y)) == Some(true);
    let is_down =
        |x: usize, y: usize| x == 0 || x == w || state.edges.get(Edge::Before(x, y)) == Some(true);
    let mut out = String::with_capacity((2 * h + 1) * (w * (width + 1) + 2));
    for y in 0..=h {
        for x in 0..=w {
            // At the left and the top edge, both sides are the first line.
            let left = is_across(x.saturating_sub(1), y);
            let right = is_across(x, y);
            let up = is_down(x, y.saturating_sub(1));
            let down = is_down(x, y);
            out.push(match (left, right, up, down) {
                (false, false, false, false) => ' ',
                (true, true, false, false) => '-',
                (false, false, true, true) => '|',
                _ => '+',
            });
            if x < w {
                let line = if right { "-" } else { " " };
                out += &line.repeat(width);
            }
        }
        out.push('\n');
        if y == h {
            break;
        }
        for x in 0..=w {
            out.push(if is_down(x, y) { '|' } else { ' ' });
            if x < w {
                let _ = match state.numbers[y * w + x] {
                    0 => write!(out, "{:width$}", ""),
                    number => write!(out, "{number:width$}"),
                };
            }
        }
        out.push('\n');
    }
    out
}
