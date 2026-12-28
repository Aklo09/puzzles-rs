//! Port of third_party/puzzles-c/galaxies.c (upstream 616da16).
//!
//! Galaxies (Nikoli's Tentai Show): divide the grid into regions that look the
//! same upside down, each with one dot, which is in its middle. A click with the
//! left button on an edge draws a line or takes it away. Dragging with the right
//! button from a dot puts an arrow to it on a square and on the one opposite, as a
//! note that they belong to the dot. Dragging an arrow moves it, or takes it away
//! if it can't go there. With the keyboard, Enter or Space does the same at the
//! cursor, and H puts arrows on the squares next to dots. Finished regions are
//! filled with the colour of their dot.
//!
//! Known C behaviour kept as is:
//! * arrows don't count for finishing the puzzle, only lines do;
//! * H makes a move even if all its arrows are there already, which undo then
//!   takes back;
//! * lines can be drawn anywhere but through a dot, and Solve only draws lines and
//!   takes all arrows away;
//! * generating never ends for sizes without a puzzle of the wanted difficulty.
//!
//! Different from C:
//! * aux data that isn't a valid move, as in a damaged save file, makes Solve work
//!   without it. C reads through a null pointer;
//! * a save file can lock a dot's arrows, though no key does. H, or a new arrow to
//!   that dot, then does nothing. C makes a move that it rejects itself, and stops
//!   at an assertion.

mod board;
mod drawing;
mod generator;
mod solver;

use std::fmt::Write as _;
use std::rc::Rc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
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

pub use board::{Dot, Point};
use board::{Kind, Puzzle, Size, finished_regions, is_solved};
pub use drawing::DrawState;
pub use solver::Outcome;
use solver::Solver;

const PREFERRED_TILE_SIZE: i32 = 32;
/// In seconds. The completion flash is three times as long.
const FLASH_TIME: f32 = 0.15;

puzzles_core::palette! {
    /// Galaxies' colours.
    pub enum Col {
        /// Also the squares that aren't in a finished region.
        Background => Role(Background),
        /// Finished regions around white dots.
        #[doc(alias = "COL_WHITEBG")]
        WhiteRegion => Specific("white_region"),
        /// Finished regions around black dots.
        #[doc(alias = "COL_BLACKBG")]
        BlackRegion => Specific("black_region"),
        WhiteDot => Specific("white_dot"),
        BlackDot => Specific("black_dot"),
        /// The thin lines between squares, also in white regions.
        Grid => Specific("grid"),
        /// The player's lines, and the frame.
        #[doc(alias = "COL_EDGE")]
        Line => Role(Ink),
        Arrow => Specific("arrow"),
        /// The cursor, or the arrow on its square.
        Cursor => Role(Cursor),
        /// The outline of all dots. C draws it in `COL_BLACKDOT`.
        DotOutline => Specific("dot_outline"),
        /// The thin lines between squares in black regions. C draws them in
        /// `COL_BLACKDOT`.
        BlackRegionGrid => Specific("black_region_grid"),
        /// The cursor in or beside a black region. C draws it in `COL_CURSOR`.
        BlackRegionCursor => Specific("black_region_cursor"),
        /// A white dot under the cursor. C draws it in `COL_CURSOR`.
        WhiteDotCursor => Specific("white_dot_cursor"),
        /// A black dot under the cursor. C draws it in `COL_CURSOR`.
        BlackDotCursor => Specific("black_dot_cursor"),
    }
}

/// How hard a puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// It can be solved without guessing.
    Normal,
    /// It takes guesses.
    Unreasonable,
}

impl Difficulty {
    const ALL: [Self; 2] = [Self::Normal, Self::Unreasonable];
    #[doc(alias = "galaxies_diffnames")]
    const NAMES: &'static [&'static str] = &["Normal", "Unreasonable"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The letter in parameter strings.
    #[doc(alias = "galaxies_diffchars")]
    const fn letter(self) -> char {
        match self {
            Self::Normal => 'n',
            Self::Unreasonable => 'u',
        }
    }
}

/// The size of the grid, and how hard the puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Columns, at least 3.
    pub w: i32,
    /// Rows, at least 3.
    pub h: i32,
    /// How hard the puzzle is.
    #[doc(alias = "diff")]
    pub difficulty: Difficulty,
}

impl Params {
    const fn size(self) -> Size {
        Size {
            w: self.w,
            h: self.h,
        }
    }
}

/// A step of a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Says that the steps after this are a solution (`S`): arrows are then put and
    /// taken away one by one, without the opposite ones.
    Solve,
    /// Draws a line or takes it away, such as `E2,1`.
    #[doc(alias = "F_EDGE_SET")]
    ToggleLine(Point),
    /// Takes an arrow and the opposite one away, such as `U3,1`.
    RemoveArrow(Point),
    /// Puts arrows to a dot on the squares that a point touches and on the opposite
    /// ones, such as `A3,1,4,1`.
    PutArrow {
        /// The point, usually the middle of a square.
        at: Point,
        /// Where the dot is.
        dot: Point,
        /// Whether this is written with `a`, as in solutions. It makes no
        /// difference.
        is_lowercase: bool,
    },
    /// Locks the arrows of a dot, or unlocks them, such as `M4,1`. No key does this.
    #[doc(alias = "F_DOT_HOLD")]
    ToggleLock(Point),
}

/// A move: steps separated by semicolons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move(pub Vec<Step>);

/// The dots, the lines and the arrows.
#[derive(Clone, Debug)]
pub struct State {
    puzzle: Rc<Puzzle>,
    /// Whether there is a line, by point.
    #[doc(alias = "F_EDGE_SET")]
    lines: Vec<bool>,
    /// The dot that the arrow on each square points to, by point.
    #[doc(alias("F_TILE_ASSOC", "dotx", "doty"))]
    homes: Vec<Option<Point>>,
    /// The dots whose arrows are locked.
    #[doc(alias = "F_DOT_HOLD")]
    locked: Vec<Point>,
    completed: bool,
    used_solve: bool,
}

impl State {
    fn has_line(&self, edge: Point) -> bool {
        self.lines[self.puzzle.size.index(edge)]
    }

    fn home(&self, square: Point) -> Option<Point> {
        self.homes[self.puzzle.size.index(square)]
    }

    /// Takes an arrow away, and what is on the opposite square.
    #[doc(alias = "remove_assoc_with_opposite")]
    fn remove_arrow(&mut self, square: Point) {
        let size = self.puzzle.size;
        if let Some(home) = self.homes[size.index(square)].take()
            && let Some(opposite) = size.opposite(square, home)
        {
            self.homes[size.index(opposite)] = None;
        }
    }

    /// Puts arrows to a dot on a square and the opposite one, unless one of them
    /// is in a finished region or has a dot in the middle.
    #[doc(alias = "add_assoc_with_opposite")]
    fn put_arrow(&mut self, regions: &[Option<Dot>], square: Point, dot: Point) {
        let size = self.puzzle.size;
        if let Some(opposite) = arrow_opposite(&self.puzzle, regions, square, dot) {
            self.remove_arrow(square);
            self.homes[size.index(square)] = Some(dot);
            self.remove_arrow(opposite);
            self.homes[size.index(opposite)] = Some(dot);
        }
    }

    /// Whether an edge isn't covered by a dot.
    #[doc(alias = "edge_placement_legal")]
    fn can_have_line(&self, edge: Point) -> bool {
        let ends = match edge.kind() {
            Kind::VerticalEdge => [edge.plus(0, -1), edge.plus(0, 1)],
            Kind::HorizontalEdge => [edge.plus(-1, 0), edge.plus(1, 0)],
            Kind::Square | Kind::Corner => return false,
        };
        self.puzzle.dot(edge).is_none() && ends.iter().all(|&end| self.puzzle.dot(end).is_none())
    }
}

/// The opposite of a square, if an arrow to a dot can go on both.
#[doc(alias(
    "ok_to_add_assoc_with_opposite",
    "ok_to_add_assoc_with_opposite_internal"
))]
fn arrow_opposite(
    puzzle: &Puzzle,
    regions: &[Option<Dot>],
    square: Point,
    dot: Point,
) -> Option<Point> {
    let size = puzzle.size;
    let is_free = |square: Point| {
        puzzle.dot(square).is_none() && regions[size.square_index(square)].is_none()
    };
    size.opposite(square, dot)
        .filter(|&opposite| square.is_square() && is_free(square) && is_free(opposite))
}

/// An arrow that is being dragged.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drag {
    /// The pixel that it is at.
    #[doc(alias("dx", "dy"))]
    pointer: (i32, i32),
    /// The dot that it points to.
    #[doc(alias("dotx", "doty"))]
    dot: Point,
    /// Where it was picked up: a square with an arrow, or the dot.
    #[doc(alias("srcx", "srcy"))]
    from: Point,
}

/// The arrow that is being dragged, and the keyboard cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    #[doc(alias = "dragging")]
    drag: Option<Drag>,
    #[doc(alias("cur_x", "cur_y"))]
    cursor: Point,
    #[doc(alias = "cur_visible")]
    cursor_visible: bool,
}

/// The Galaxies puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Galaxies;

impl Game for Galaxies {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Galaxies";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::REQUIRE_RBUTTON;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            w: 7,
            h: 7,
            difficulty: Difficulty::Normal,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for size in [7, 10, 15] {
            for difficulty in Difficulty::ALL {
                let params = Params {
                    w: size,
                    h: size,
                    difficulty,
                };
                menu.add_preset(format!("{size}x{size} {}", difficulty.name()), params);
            }
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        params.w = atoi(s.as_bytes());
        params.h = params.w;
        params.difficulty = Difficulty::Normal;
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
        let &Params { w, h, .. } = params;
        if w < 3 || h < 3 {
            Err(GameError::new("Width and height must both be at least 3"))
        } else if w > i32::MAX / 2 || h > i32::MAX / 2 || w > (i32::MAX - w * 2 - h * 2 - 1) / 4 / h
        {
            Err(GameError::new(
                "Width times height must not be unreasonably large",
            ))
        } else {
            Ok(())
        }
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let generated = generator::generate(params, rng);
        let mut aux = String::new();
        let size = params.size();
        let blank = (&size.border_lines()[..], &vec![None; size.points()][..]);
        let solution = difference(size, blank, (&generated.lines, &generated.homes), true);
        Self::encode_move(&solution, &mut aux);
        NewDesc {
            desc: encode_dots(&generated.puzzle),
            aux: Some(aux),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let puzzle = decode_dots(params.size(), desc)?;
        let mut log = SolverLog::quiet();
        // Fails only if two dots touch the same square.
        let homes = vec![None; puzzle.size.points()];
        Solver::new(&puzzle, Vec::new(), homes, &mut log)
            .fill_around_dots()
            .map_err(|_| GameError::new("Dots too close together"))?;
        Ok(())
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let size = params.size();
        // Always there if the description passed `validate_desc`.
        let puzzle = decode_dots(size, desc).unwrap_or_else(|_| Puzzle::new(size, &[]));
        State {
            puzzle: Rc::new(puzzle),
            lines: size.border_lines(),
            homes: vec![None; size.points()],
            locked: Vec::new(),
            completed: false,
            used_solve: false,
        }
    }

    #[doc(alias = "solve_game")]
    fn solve(original: &State, current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        let from_aux = aux
            .and_then(|aux| Self::decode_move(original, aux).ok())
            .and_then(|mv| Self::execute_move(&mut GameCtx::new(), original, &mv))
            .map(|solved| solved.lines);
        let lines = from_aux
            .or_else(|| {
                // First with what the player did, then without.
                [current, original].into_iter().find_map(|state| {
                    let solution = solve(state, Difficulty::Unreasonable, &mut SolverLog::quiet());
                    matches!(solution.outcome, Outcome::Solved(_) | Outcome::Ambiguous)
                        .then_some(solution.lines)
                })
            })
            // C gives no reason, so its mid-end says this.
            .ok_or(GameError::new("Solve operation failed"))?;
        let homes = vec![None; current.homes.len()];
        let size = current.puzzle.size;
        let from = (&current.lines[..], &current.homes[..]);
        Ok(difference(size, from, (&lines, &homes), true))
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
            cursor: Point::new(1, 1),
            cursor_visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
        }
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        let ButtonKind::Cursor(CursorKey::Select | CursorKey::Select2) = button.kind else {
            return None;
        };
        if !button.mods.is_empty() || !ui.cursor_visible {
            return None;
        }
        let at = ui.cursor;
        if let Some(drag) = &ui.drag {
            let regions = finished_regions(&state.puzzle, &state.lines);
            return Some(if at == drag.from {
                "Cancel"
            } else if arrow_opposite(&state.puzzle, &regions, at, drag.dot).is_some() {
                "Place"
            } else if drag.from == drag.dot {
                "Cancel"
            } else {
                "Remove"
            });
        }
        if state.puzzle.dot(at).is_some() {
            Some("New arrow")
        } else if state.home(at).is_some() {
            Some("Move arrow")
        } else if state.can_have_line(at) {
            Some(if state.has_line(at) { "Clear" } else { "Edge" })
        } else {
            None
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
        if !button.mods.is_empty() {
            return MoveResult::Unused;
        }
        let size = state.puzzle.size;
        match button.kind {
            ButtonKind::Key('h' | 'H') => legal_move(state, fill_around_dots(state)),
            ButtonKind::Mouse(MouseButton::Left, MouseAction::Press) => {
                ui.cursor_visible = false;
                let edge = ds.edge_at(x, y);
                if !size.is_inside(edge) {
                    MoveResult::Unused
                } else if state.can_have_line(edge) {
                    MoveResult::Move(Move(vec![Step::ToggleLine(edge)]))
                } else {
                    MoveResult::NoEffect
                }
            }
            ButtonKind::Mouse(MouseButton::Right, MouseAction::Press) => {
                ui.cursor_visible = false;
                let Some((from, dot)) = arrow_at(state, ds, x, y) else {
                    return MoveResult::NoEffect;
                };
                let pointer = (x, y);
                ui.drag = Some(Drag { pointer, dot, from });
                MoveResult::UiUpdate
            }
            ButtonKind::Mouse(MouseButton::Right, action) => {
                let Some(drag) = &mut ui.drag else {
                    return MoveResult::Unused;
                };
                if action == MouseAction::Drag {
                    drag.pointer = (x, y);
                    MoveResult::UiUpdate
                } else {
                    let drag = *drag;
                    ui.drag = None;
                    drop_arrow(state, &drag, ds.square_at(x, y))
                }
            }
            ButtonKind::Cursor(CursorKey::Select | CursorKey::Select2) => {
                let at = ui.cursor;
                if !ui.cursor_visible {
                    ui.cursor_visible = true;
                    return MoveResult::UiUpdate;
                }
                if let Some(drag) = ui.drag.take() {
                    return drop_arrow(state, &drag, at);
                }
                let dot = state.puzzle.dot(at).map(|_| at);
                if let Some(dot) = dot.or_else(|| state.home(at)) {
                    ui.drag = Some(Drag {
                        pointer: ds.pixel(at),
                        dot,
                        from: at,
                    });
                    MoveResult::UiUpdate
                } else if state.can_have_line(at) {
                    MoveResult::Move(Move(vec![Step::ToggleLine(at)]))
                } else {
                    MoveResult::Unused
                }
            }
            ButtonKind::Cursor(_) => {
                // Without the border.
                let (mut x, mut y) = (ui.cursor.x - 1, ui.cursor.y - 1);
                let (w, h) = (size.columns() - 2, size.rows() - 2);
                let visible = Some(&mut ui.cursor_visible);
                let result = move_cursor(button, &mut x, &mut y, w, h, false, visible);
                ui.cursor = Point::new(x + 1, y + 1);
                if let Some(drag) = &mut ui.drag {
                    drag.pointer = ds.pixel(ui.cursor);
                }
                result
            }
            _ => MoveResult::Unused,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let size = from.puzzle.size;
        let mut state = from.clone();
        let mut is_solving = false;
        for &step in &mv.0 {
            match step {
                Step::Solve => {
                    state.used_solve = true;
                    is_solving = true;
                }
                Step::ToggleLine(at) => {
                    if !size.is_inside(at) || !at.is_edge() {
                        return None;
                    }
                    let line = &mut state.lines[size.index(at)];
                    *line = !*line;
                }
                Step::RemoveArrow(at) => {
                    // Only squares have arrows.
                    if !size.is_inside(at) || state.home(at).is_none() {
                        return None;
                    }
                    if is_solving {
                        state.homes[size.index(at)] = None;
                    } else {
                        state.remove_arrow(at);
                    }
                }
                Step::PutArrow { at, dot, .. } => {
                    if !size.is_inside(at)
                        || !size.is_inside(dot)
                        || state.puzzle.dot(dot).is_none()
                        || state.locked.contains(&dot)
                    {
                        return None;
                    }
                    let regions = finished_regions(&state.puzzle, &state.lines);
                    for square in at.around().filter(|at| at.is_square()) {
                        if (state.home(square)).is_some_and(|home| state.locked.contains(&home)) {
                            continue;
                        }
                        if is_solving {
                            state.homes[size.index(square)] = Some(dot);
                        } else {
                            state.put_arrow(&regions, square, dot);
                        }
                    }
                }
                Step::ToggleLock(at) => {
                    if !size.is_inside(at) || state.puzzle.dot(at).is_none() {
                        return None;
                    }
                    if let Some(i) = state.locked.iter().position(|&dot| dot == at) {
                        state.locked.swap_remove(i);
                    } else {
                        state.locked.push(at);
                    }
                }
            }
        }
        state.completed |= is_solved(&state.puzzle, &state.lines);
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        for (i, step) in mv.0.iter().enumerate() {
            if i > 0 {
                out.push(';');
            }
            // Writing to a string can't fail.
            let _ = match *step {
                Step::Solve => write!(out, "S"),
                Step::ToggleLine(Point { x, y }) => write!(out, "E{x},{y}"),
                Step::RemoveArrow(Point { x, y }) => write!(out, "U{x},{y}"),
                Step::ToggleLock(Point { x, y }) => write!(out, "M{x},{y}"),
                Step::PutArrow {
                    at,
                    dot,
                    is_lowercase,
                } => {
                    let letter = if is_lowercase { 'a' } else { 'A' };
                    write!(out, "{letter}{},{},{},{}", at.x, at.y, dot.x, dot.y)
                }
            };
        }
    }

    fn decode_move(_state: &State, text: &str) -> Result<Move, MoveParseError> {
        let mut steps = Vec::new();
        let mut rest = text.as_bytes();
        while let Some((&kind, after)) = rest.split_first() {
            let step;
            (step, rest) = match kind {
                b'S' => (Step::Solve, after),
                b'E' | b'U' | b'M' => {
                    let ([x, y], after) = scan_numbers(after)?;
                    let at = Point::new(x, y);
                    let step = match kind {
                        b'E' => Step::ToggleLine(at),
                        b'U' => Step::RemoveArrow(at),
                        _ => Step::ToggleLock(at),
                    };
                    (step, after)
                }
                b'A' | b'a' => {
                    let ([x, y, dot_x, dot_y], after) = scan_numbers(after)?;
                    let step = Step::PutArrow {
                        at: Point::new(x, y),
                        dot: Point::new(dot_x, dot_y),
                        is_lowercase: kind == b'a',
                    };
                    (step, after)
                }
                _ => return Err(MoveParseError),
            };
            steps.push(step);
            // As in C, there can be one at the end.
            if !rest.is_empty() {
                rest = rest.strip_prefix(b";").ok_or(MoveParseError)?;
            }
        }
        Ok(Move(steps))
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let pixels = |squares: i32| squares.saturating_add(2).saturating_mul(tilesize);
        (pixels(params.w), pixels(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(state.puzzle.size)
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
        if !old.completed && new.completed && !new.used_solve {
            3.0 * FLASH_TIME
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, state: &State, _params: &Params) -> Option<Rect> {
        ui.cursor_visible.then(|| ds.cursor_rect(state, ui.cursor))
    }
}

/// What [`solve`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Solution {
    /// Whether there is one solution, and how hard it is to find.
    pub outcome: Outcome,
    /// Whether there is a line, for each [`Point`] row by row. It has the first
    /// solution, or what the solver found on its way.
    pub lines: Vec<bool>,
}

/// Solves a puzzle with the rules of a difficulty.
///
/// It takes the lines and arrows of `state` as given, so give it the start of a
/// game to solve the puzzle itself. The log gets the reasoning that C's
/// `galaxiessolver` prints.
#[doc(alias = "solver_state")]
#[must_use]
pub fn solve(state: &State, difficulty: Difficulty, log: &mut SolverLog) -> Solution {
    let (lines, homes) = (state.lines.clone(), state.homes.clone());
    let mut solver = Solver::new(&state.puzzle, lines, homes, log);
    let outcome = solver.solve(difficulty);
    Solution {
        outcome,
        lines: solver.lines,
    }
}

/// The arrow to pick up at a pixel, as its place and its dot: a new one from a dot
/// nearby, or the one on the square there.
fn arrow_at(state: &State, ds: &DrawState, x: i32, y: i32) -> Option<(Point, Point)> {
    let size = state.puzzle.size;
    let near = ds.point_at(x, y);
    for dy in -1..=1 {
        for dx in -1..=1 {
            let at = near.plus(dx, dy);
            let is_near = |x: i32, at: i32| x >= ds.coord(at - 1) && x < ds.coord(at + 1);
            if size.contains(at)
                && is_near(x, at.x)
                && is_near(y, at.y)
                && state.puzzle.dot(at).is_some()
            {
                return Some((at, at));
            }
        }
    }
    let square = ds.square_at(x, y);
    if size.contains(square) {
        state.home(square).map(|dot| (square, dot))
    } else {
        None
    }
}

/// The move that ends a drag at a point, which can be outside the grid. Without
/// one, only the drag has ended.
fn drop_arrow(state: &State, drag: &Drag, at: Point) -> MoveResult<Move> {
    if at == drag.from {
        return MoveResult::UiUpdate;
    }
    let mut steps = Vec::new();
    if drag.from != drag.dot && state.home(drag.from).is_some() {
        steps.push(Step::RemoveArrow(drag.from));
    }
    if state.puzzle.size.is_inside(at) {
        let regions = finished_regions(&state.puzzle, &state.lines);
        if arrow_opposite(&state.puzzle, &regions, at, drag.dot).is_some() {
            steps.push(Step::PutArrow {
                at,
                dot: drag.dot,
                is_lowercase: false,
            });
        }
    }
    if steps.is_empty() {
        MoveResult::UiUpdate
    } else {
        legal_move(state, Move(steps))
    }
}

/// A move with arrows, unless it has one to a locked dot.
fn legal_move(state: &State, mv: Move) -> MoveResult<Move> {
    let is_locked = |step: &Step| match step {
        Step::PutArrow { dot, .. } => state.locked.contains(dot),
        _ => false,
    };
    if mv.0.iter().any(is_locked) {
        MoveResult::UiUpdate
    } else {
        MoveResult::Move(mv)
    }
}

/// The move of the H key: arrows on the squares that dots touch, as far as they fit
/// with those that are there.
fn fill_around_dots(state: &State) -> Move {
    let mut log = SolverLog::quiet();
    let (lines, homes) = (state.lines.clone(), state.homes.clone());
    let mut solver = Solver::new(&state.puzzle, lines, homes, &mut log);
    // C stops at the first arrow to another dot, and keeps what it has.
    let _ = solver.fill_around_dots();
    let from = (&state.lines[..], &state.homes[..]);
    difference(
        state.puzzle.size,
        from,
        (&solver.lines, &solver.homes),
        false,
    )
}

/// The move from some lines and arrows to others, column by column. Lines and
/// arrows are by point.
#[doc(alias = "diff_game")]
fn difference(
    size: Size,
    from: (&[bool], &[Option<Point>]),
    to: (&[bool], &[Option<Point>]),
    is_solution: bool,
) -> Move {
    let mut steps = Vec::new();
    if is_solution {
        steps.push(Step::Solve);
    }
    for x in 0..size.columns() {
        for y in 0..size.rows() {
            let at = Point::new(x, y);
            let i = size.index(at);
            if from.0[i] != to.0[i] {
                steps.push(Step::ToggleLine(at));
            }
            if from.1[i] != to.1[i] {
                steps.push(match to.1[i] {
                    Some(dot) => Step::PutArrow {
                        at,
                        dot,
                        is_lowercase: is_solution,
                    },
                    None => Step::RemoveArrow(at),
                });
            }
        }
    }
    Move(steps)
}

/// Writes a description: for each dot a letter, small for a white and capital for a
/// black one, for 0 to 24 points without a dot before it, and `z` for each 25 more.
/// The border of the grid is left out.
#[doc(alias = "encode_game")]
fn encode_dots(puzzle: &Puzzle) -> String {
    let columns = puzzle.size.columns() - 2;
    let mut out = String::new();
    let mut next = 0;
    for &at in puzzle.places() {
        let index = (at.y - 1) * columns + at.x - 1;
        let mut gap = index - next;
        while gap > 24 {
            out.push('z');
            gap -= 25;
        }
        let first = match puzzle.dot(at) {
            Some(Dot::Black) => b'A',
            _ => b'a',
        };
        out.push(char::from(first + gap as u8));
        next = index + 1;
    }
    out
}

/// Reads a description. The dots can be too close together.
#[doc(alias = "load_game")]
fn decode_dots(size: Size, desc: &str) -> Result<Puzzle, GameError> {
    let columns = i64::from(size.columns() - 2);
    let rows = i64::from(size.rows() - 2);
    let mut dots = Vec::new();
    let mut index = 0_i64;
    for c in desc.bytes() {
        let dot = match c {
            b'z' => {
                index += 25;
                continue;
            }
            b'a'..=b'y' => {
                index += i64::from(c - b'a');
                Dot::White
            }
            b'A'..=b'Y' => {
                index += i64::from(c - b'A');
                Dot::Black
            }
            _ => {
                return Err(GameError::new("Invalid characters in game description"));
            }
        };
        if index >= columns * rows {
            return Err(GameError::new("Too much data to fit in grid"));
        }
        let at = Point::new((index % columns) as i32 + 1, (index / columns) as i32 + 1);
        dots.push((at, dot));
        index += 1;
    }
    Ok(Puzzle::new(size, &dots))
}

/// Reads numbers with commas between them, and returns the text after them.
fn scan_numbers<const N: usize>(text: &[u8]) -> Result<([i32; N], &[u8]), MoveParseError> {
    let mut numbers = [0; N];
    let mut rest = text;
    for (i, number) in numbers.iter_mut().enumerate() {
        if i > 0 {
            rest = rest.strip_prefix(b",").ok_or(MoveParseError)?;
        }
        (*number, rest) = scan_int(rest).ok_or(MoveParseError)?;
    }
    Ok((numbers, rest))
}

/// Draws the board with characters: `o` for dots, and `W` or `B` for arrows to
/// white and black ones.
#[doc(alias = "game_text_format")]
fn format_board(state: &State) -> String {
    let puzzle = &*state.puzzle;
    let size = puzzle.size;
    let mut out = String::with_capacity(size.points() + size.rows() as usize);
    for y in 0..size.rows() {
        for x in 0..size.columns() {
            let at = Point::new(x, y);
            let line = |c| if state.has_line(at) { c } else { ' ' };
            out.push(match at.kind() {
                _ if puzzle.dot(at).is_some() => 'o',
                Kind::Square => match state.home(at).and_then(|home| puzzle.dot(home)) {
                    Some(Dot::White) => 'W',
                    Some(Dot::Black) => 'B',
                    None => ' ',
                },
                Kind::Corner => '+',
                Kind::VerticalEdge => line('|'),
                Kind::HorizontalEdge => line('-'),
            });
        }
        out.push('\n');
    }
    out
}
