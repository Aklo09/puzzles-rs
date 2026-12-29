//! Port of third_party/puzzles-c/tracks.c (upstream 616da16).
//!
//! Tracks: lay a railway track from A at the left to B at the bottom. The numbers
//! are how many squares of each column and row it goes through. Parts of the track
//! are given; it never crosses itself. A click in the middle of a square marks it
//! as having a track, and one near an edge lays a track across that edge. The right
//! button marks squares and edges without a track. Dragging along a column or row
//! marks or clears its squares. The keyboard cursor moves between the middles of
//! the squares and their edges; Enter does what the left button does there, and
//! Space what the right one does.
//!
//! In C the solver writes its reasoning to standard output in the
//! `STANDALONE_SOLVER` build (`trackssolver -v`); here [`solve`] writes it to a
//! [`SolverLog`], which the game itself keeps quiet.
//!
//! Known C behaviour kept as is:
//! * there are no Tricky or Hard puzzles of 4x4, so those are Easy;
//! * a drag that changes no square makes an empty move, which Undo takes back;
//! * letting go of a button in the square of the last click counts as a click
//!   there, also when the button was pressed outside the grid;
//! * a number above 9 is a letter from `A` on in the text format;
//! * a solved game that is changed isn't solved any more.
//!
//! Different from C:
//! * the cursor is drawn above the track, and above 48 pixels a tile its outline
//!   is wider;
//! * crosses have colours of their own (see [`Col`]);
//! * Solve works on a board where a damaged save file has a track that leaves the
//!   grid. C's assertion fails;
//! * a typed-in puzzle can be solved by a track that doesn't begin at A. C never
//!   stops following it for the flash;
//! * numbers above 71 are `?` in the text format. C writes what isn't text.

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
    Game, GameCtx, GameError, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::env_bool;
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use board::{Board, Clues, Dirs};
pub use board::{Dir, Mark};
pub use drawing::DrawState;
pub use solver::Outcome;

const PREFERRED_TILE_SIZE: i32 = 33;
/// In seconds.
const FLASH_TIME: f32 = 0.5;

puzzles_core::palette! {
    /// Tracks' colours.
    pub enum Col {
        /// Squares without a track, and around the grid.
        Background => Role(Background),
        /// Squares with a track.
        TrackBackground => Specific("track_background"),
        /// The grid's lines.
        Grid => Role(Grid),
        /// The numbers, A and B.
        Clue => Role(Clue),
        /// The keyboard cursor.
        Cursor => Role(Cursor),
        /// The player's rails.
        Track => Specific("track"),
        /// The given rails.
        TrackClue => Specific("track_clue"),
        /// Between the rails.
        Sleeper => Specific("sleeper"),
        /// Squares that a drag marks as having a track.
        DragOn => Specific("drag_on"),
        /// Squares whose mark a drag clears.
        DragOff => Specific("drag_off"),
        /// Wrong rails and numbers.
        Error => Role(Error),
        /// Rails during the flash.
        Flash => Specific("flash"),
        /// Behind wrong numbers.
        ErrorBackground => Specific("error_background"),
        /// The crosses on squares and edges without a track. C draws them in
        /// `COL_TRACK`.
        Mark => Specific("mark"),
        /// The crosses that a drag makes. C draws them in `COL_DRAGON`.
        DragOnMark => Specific("drag_on_mark"),
        /// The crosses that a drag clears. C draws them in `COL_DRAGOFF`.
        DragOffMark => Specific("drag_off_mark"),
    }
}

/// How hard a puzzle is: the rules it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// The edges of one square, the numbers of one column or row at a time, and
    /// no loops.
    Easy,
    /// Also where the last square and the loose ends of a column or row can go.
    Tricky,
    /// Also what the last square without a track says about those next to it, and
    /// how often the track crosses the outline of an area.
    Hard,
}

impl Difficulty {
    const ALL: [Self; 3] = [Self::Easy, Self::Tricky, Self::Hard];
    #[doc(alias = "tracks_diffnames")]
    const NAMES: &'static [&'static str] = &["Easy", "Tricky", "Hard"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The letter in parameter strings.
    #[doc(alias = "tracks_diffchars")]
    const fn letter(self) -> char {
        match self {
            Self::Easy => 'e',
            Self::Tricky => 't',
            Self::Hard => 'h',
        }
    }
}

/// The size of the grid and how the puzzle is generated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Columns, at least 4.
    pub w: i32,
    /// Rows, at least 4.
    pub h: i32,
    /// The rules that the puzzle needs.
    #[doc(alias = "diff")]
    pub difficulty: Difficulty,
    /// Whether two numbers beside each other can't both be 1, nor the first or
    /// the last one.
    #[doc(alias = "single_ones")]
    pub avoid_ones: bool,
}

impl Params {
    /// The size of the grid, for valid parameters.
    const fn size(&self) -> (usize, usize) {
        (self.w as usize, self.h as usize)
    }
}

/// A move: steps to make in order. `;` separates them in its text.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move(pub Vec<Step>);

/// A part of a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The steps after it may change anything, as they are from Solve (`S`).
    Solve,
    /// Lets the solver go on from here (`H`). C keeps this for debugging.
    Hint,
    /// Marks or clears a square, or one of its edges: `T` for a track and `N` for
    /// none (small letters clear), then `S` for the square or the edge's letter,
    /// and the column and row, such as `TS2,3` or `nR2,3`.
    Mark {
        /// What it marks or clears.
        mark: Mark,
        /// `false` to clear.
        set: bool,
        /// `None` for the square itself.
        edge: Option<Dir>,
        /// Column and row.
        at: (i32, i32),
    },
}

/// What is known about the squares and edges.
#[derive(Clone, Debug)]
pub struct State {
    #[doc(alias = "numbers")]
    clues: Rc<Clues>,
    #[doc(alias = "sflags")]
    board: Board,
    /// For each number, whether the squares can't match it.
    #[doc(alias = "num_errors")]
    wrong_numbers: Vec<bool>,
    completed: bool,
    used_solve: bool,
}

/// A mouse button that is held down, and the keyboard cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "as in C, which keeps them after a drag"
)]
pub struct Ui {
    /// Whether the mouse has been dragged along a column or row.
    dragging: bool,
    /// Whether the drag clears marks, as its first square had one.
    clearing: bool,
    #[doc(alias = "notrack")]
    is_right: bool,
    /// The column and row where the button was pressed, or -1 for both outside.
    #[doc(alias("drag_sx", "drag_sy"))]
    drag_start: (i32, i32),
    #[doc(alias("drag_ex", "drag_ey"))]
    drag_end: (i32, i32),
    /// Where the button was last pressed in the grid, in pixels.
    #[doc(alias("clickx", "clicky"))]
    click: (i32, i32),
    /// In half squares: odd in the middle of a square, even on an edge.
    #[doc(alias("curx", "cury"))]
    cursor: (i32, i32),
    #[doc(alias = "cursor_active")]
    cursor_visible: bool,
}

/// The Tracks puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Tracks;

impl Game for Tracks {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Train Tracks";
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
            avoid_ones: true,
        }
    }

    fn presets() -> PresetMenu<Params> {
        use Difficulty::{Easy, Hard, Tricky};
        let mut menu = PresetMenu::new();
        for (w, h, difficulties) in [
            (8, 8, &[Easy, Tricky][..]),
            (10, 8, &[Easy, Tricky]),
            (10, 10, &[Easy, Tricky, Hard]),
            (15, 10, &[Easy, Tricky]),
            (15, 15, &[Easy, Tricky, Hard]),
        ] {
            for &difficulty in difficulties {
                let params = Params {
                    w,
                    h,
                    difficulty,
                    avoid_ones: true,
                };
                menu.add_preset(format!("{w}x{h} {}", difficulty.name()), params);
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
        if let Some(letter) = rest.strip_prefix(b"d") {
            let mut all = Difficulty::ALL.into_iter();
            params.difficulty = letter
                .first()
                .and_then(|&letter| all.find(|d| d.letter() == char::from(letter)))
                .unwrap_or(Difficulty::Tricky);
            rest = letter.get(1..).unwrap_or_default();
        }
        params.avoid_ones = rest.first() != Some(&b'o');
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = format!("{}x{}", params.w, params.h);
        if full {
            let _ = write!(s, "d{}", params.difficulty.letter());
            if !params.avoid_ones {
                s.push('o');
            }
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::choices("Difficulty", Difficulty::NAMES, params.difficulty as usize),
            ConfigItem::boolean("Disallow consecutive 1 clues", params.avoid_ones),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [w, h, difficulty, avoid_ones] = config
            && let (Some(w), Some(h)) = (w.as_str(), h.as_str())
            && let Some(&difficulty) = difficulty.selected().and_then(|i| Difficulty::ALL.get(i))
            && let Some(avoid_ones) = avoid_ones.as_bool()
        {
            Ok(Params {
                w: atoi(w.as_bytes()),
                h: atoi(h.as_bytes()),
                difficulty,
                avoid_ones,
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
        } else if params.w > i32::MAX / params.h {
            Err(GameError::new(
                "Width times height must not be unreasonably large",
            ))
        } else {
            Ok(())
        }
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let (clues, board) = generator::generate(params, rng);
        let mut desc = encode_squares(&board);
        for (line, number) in clues.numbers.iter().enumerate() {
            let is_end = line == clues.exit || line == board.w + clues.entrance;
            let _ = write!(desc, ",{}{number}", if is_end { "S" } else { "" });
        }
        NewDesc { desc, aux: None }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let (w, h) = params.size();
        let mut rest = desc.as_bytes();
        let mut square = 0;
        while square != w * h
            && let [c, after @ ..] = rest
        {
            square += match *c {
                b'a'..=b'z' => usize::from(c - b'a') + 1,
                c => match given_edges(c) {
                    None => {
                        return Err(GameError::new(
                            "Game description contained unexpected characters",
                        ));
                    }
                    Some(dirs) if !dirs.is_empty() && dirs.len() != 2 => {
                        return Err(GameError::new("Clue did not provide 2 direction flags"));
                    }
                    Some(_) => 1,
                },
            };
            rest = after;
        }

        let (mut exits, mut entrances) = (0, 0);
        for line in 0..w + h {
            rest = match rest {
                [] => {
                    return Err(GameError::new(
                        "Not enough numbers given after grid specification",
                    ));
                }
                [b',', number @ ..] => number,
                _ => return Err(GameError::new("Invalid character in number list")),
            };
            if let Some(number) = rest.strip_prefix(b"S") {
                *(if line < w { &mut exits } else { &mut entrances }) += 1;
                rest = number;
            }
            rest = skip_digits(rest);
        }
        if (entrances, exits) != (1, 1) {
            Err(GameError::new("Puzzle must have one entrance and one exit"))
        } else if !rest.is_empty() {
            Err(GameError::new(
                "Unexpected additional character at end of game description",
            ))
        } else {
            Ok(())
        }
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let (w, h) = params.size();
        // Descriptions have passed `validate_desc`.
        let mut parts = desc.split(',');
        let mut board = Board::new(w, h);
        let mut square = 0;
        for c in parts.next().unwrap_or_default().bytes() {
            if c.is_ascii_lowercase() {
                square += usize::from(c - b'a');
            } else if let Some(dirs) = given_edges(c).filter(|dirs| !dirs.is_empty())
                && square < w * h
            {
                board.squares[square].is_track = true;
                board.squares[square].is_clue = true;
                for dir in dirs.iter() {
                    board.set_edge(square, dir, Mark::Track);
                }
            }
            square += 1;
        }

        let mut clues = Clues {
            numbers: vec![0; w + h],
            entrance: 0,
            exit: 0,
        };
        for (line, text) in parts.enumerate().take(w + h) {
            let number = text.strip_prefix('S');
            if number.is_some() {
                if line < w {
                    clues.exit = line;
                } else {
                    clues.entrance = line - w;
                }
            }
            clues.numbers[line] = atoi(number.unwrap_or(text).as_bytes());
        }
        State {
            clues: Rc::new(clues),
            board,
            wrong_numbers: vec![false; w + h],
            completed: false,
            used_solve: false,
        }
    }

    fn solve(original: &State, current: &State, _aux: Option<&str>) -> Result<Move, GameError> {
        // First from what the player has, which can have mistakes.
        for state in [current, original] {
            let solution = solve(state, Difficulty::Hard, &mut SolverLog::quiet());
            if solution.outcome == Outcome::Solved {
                let mut steps = vec![Step::Solve];
                steps.extend(changes(&current.board, &solution.state.board));
                return Ok(Move(steps));
            }
        }
        Err(GameError::new("Unable to find solution"))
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
            dragging: false,
            clearing: false,
            is_right: false,
            drag_start: (-1, -1),
            drag_end: (-1, -1),
            // Outside the grid.
            click: (-1, -1),
            cursor: (1, 1),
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
        let Step::Mark { mark, set, .. } = flip_at_cursor(state, ui, key)? else {
            return None;
        };
        Some(match (set, mark) {
            (false, _) => "Clear",
            (true, Mark::Track) => "Track",
            (true, Mark::NoTrack) => "X",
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
        let at = ds.square_at((x, y));
        match button.kind {
            ButtonKind::Mouse(mouse, MouseAction::Press) => {
                ui.cursor_visible = false;
                ui.dragging = false;
                let Some(square) = state.board.square_at(at) else {
                    ui.drag_start = (-1, -1);
                    return MoveResult::Unused;
                };
                ui.is_right = mouse == MouseButton::Right;
                ui.clearing = state.board.squares[square].has(mark_of(ui.is_right));
                ui.click = (x, y);
                ui.drag_start = at;
                ui.drag_end = at;
                MoveResult::UiUpdate
            }
            ButtonKind::Mouse(_, MouseAction::Drag) => {
                ui.cursor_visible = false;
                drag_to(ui, at, &state.board);
                MoveResult::UiUpdate
            }
            ButtonKind::Mouse(mouse, MouseAction::Release) => {
                ui.cursor_visible = false;
                let was_dragging = std::mem::take(&mut ui.dragging);
                if was_dragging && ui.drag_start != ui.drag_end {
                    let steps = changes(&state.board, &drag_result(state, ui));
                    return MoveResult::Move(Move(steps));
                }
                // A click counts where the button was pressed.
                let Some(square) = state.board.square_at(at) else {
                    return MoveResult::UiUpdate;
                };
                if ds.square_at(ui.click) != at {
                    return MoveResult::UiUpdate;
                }
                let mark = mark_of(mouse == MouseButton::Right);
                to_move(flip(&state.board, square, ds.edge_at(ui.click), mark))
            }
            ButtonKind::Cursor(key) => {
                if !ui.cursor_visible {
                    ui.cursor_visible = true;
                    return MoveResult::UiUpdate;
                }
                let (dx, dy) = match key {
                    CursorKey::Left => (-1, 0),
                    CursorKey::Right => (1, 0),
                    CursorKey::Up => (0, -1),
                    CursorKey::Down => (0, 1),
                    CursorKey::Select | CursorKey::Select2 => {
                        return to_move(flip_at_cursor(state, ui, key));
                    }
                };
                let (mut x, mut y) = (ui.cursor.0 + dx, ui.cursor.1 + dy);
                // Never on a corner.
                if x % 2 == 0 && y % 2 == 0 {
                    x += dx;
                    y += dy;
                }
                let last = |len: usize| 2 * len as i32 - 1;
                ui.cursor = (
                    x.clamp(1, last(state.board.w)),
                    y.clamp(1, last(state.board.h)),
                );
                MoveResult::UiUpdate
            }
            _ => MoveResult::Unused,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        let board = &mut state.board;
        let mut is_solve = false;
        for &step in &mv.0 {
            match step {
                Step::Solve => {
                    is_solve = true;
                    state.used_solve = true;
                }
                Step::Hint => {
                    let log = &mut SolverLog::quiet();
                    solver::solve(board, &state.clues, Difficulty::Hard, log);
                }
                Step::Mark {
                    mark,
                    set,
                    edge,
                    at,
                } => {
                    let square = board.square_at(at)?;
                    let is_allowed = match edge {
                        None => board.can_flip_square(square, mark),
                        Some(dir) => board.can_flip_edge(square, dir, mark),
                    };
                    if !is_allowed && !is_solve {
                        return None;
                    }
                    match edge {
                        None => board.squares[square].set(mark, set),
                        Some(dir) if set => board.set_edge(square, dir, mark),
                        Some(dir) => board.clear_edge(square, dir, mark),
                    }
                }
            }
        }
        (state.wrong_numbers, state.completed) = board.check(&state.clues);
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        for (i, step) in mv.0.iter().enumerate() {
            if i > 0 {
                out.push(';');
            }
            match *step {
                Step::Solve => out.push('S'),
                Step::Hint => out.push('H'),
                Step::Mark {
                    mark,
                    set,
                    edge,
                    at: (x, y),
                } => {
                    let kind = match (mark, set) {
                        (Mark::Track, true) => 'T',
                        (Mark::Track, false) => 't',
                        (Mark::NoTrack, true) => 'N',
                        (Mark::NoTrack, false) => 'n',
                    };
                    let edge = edge.map_or('S', Dir::letter);
                    let _ = write!(out, "{kind}{edge}{x},{y}");
                }
            }
        }
    }

    fn decode_move(_state: &State, text: &str) -> Result<Move, MoveParseError> {
        let mut steps = Vec::new();
        let mut rest = text.as_bytes();
        while !rest.is_empty() {
            let (step, after) = decode_step(rest).ok_or(MoveParseError)?;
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

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        (
            drawing::pixels(params.w, tilesize),
            drawing::pixels(params.h, tilesize),
        )
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(&state.board)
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
            FLASH_TIME
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        let at = (ui.cursor.0 / 2, ui.cursor.1 / 2);
        ui.cursor_visible
            .then(|| ds.cursor_location(at, cursor_edge(ui)))
    }
}

/// What solving a puzzle gives.
#[derive(Clone, Debug)]
pub struct Solution {
    /// How far the solver got.
    pub outcome: Outcome,
    /// The hardest rules it used.
    pub difficulty: Difficulty,
    /// The puzzle with everything that it found.
    pub state: State,
}

/// Solves a puzzle with the rules up to a difficulty, from what is on the board.
///
/// The log gets the text of C's `trackssolver -v`, without the result.
#[doc(alias = "tracks_solve")]
#[must_use]
pub fn solve(state: &State, difficulty: Difficulty, log: &mut SolverLog) -> Solution {
    let mut state = state.clone();
    let (outcome, difficulty) = solver::solve(&mut state.board, &state.clues, difficulty, log);
    Solution {
        outcome,
        difficulty,
        state,
    }
}

const fn mark_of(is_right: bool) -> Mark {
    if is_right { Mark::NoTrack } else { Mark::Track }
}

/// The step that marks a square or one of its edges, or clears it if it has that
/// mark. `None` if the player may not.
#[doc(alias("edge_flip_str", "square_flip_str"))]
fn flip(board: &Board, square: usize, edge: Option<Dir>, mark: Mark) -> Option<Step> {
    let known = &board.squares[square];
    let (can_flip, is_set) = match edge {
        None => (board.can_flip_square(square, mark), known.has(mark)),
        Some(dir) => (
            board.can_flip_edge(square, dir, mark),
            known.edges(mark).contains(dir),
        ),
    };
    let (x, y) = board.position(square);
    can_flip.then_some(Step::Mark {
        mark,
        set: !is_set,
        edge,
        at: (x as i32, y as i32),
    })
}

/// The edge that the cursor is on, of the square to the right of it or below.
const fn cursor_edge(ui: &Ui) -> Option<Dir> {
    if ui.cursor.0 % 2 == 0 {
        Some(Dir::Left)
    } else if ui.cursor.1 % 2 == 0 {
        Some(Dir::Up)
    } else {
        None
    }
}

fn flip_at_cursor(state: &State, ui: &Ui, key: CursorKey) -> Option<Step> {
    let square = (state.board).square_at((ui.cursor.0 / 2, ui.cursor.1 / 2))?;
    let mark = mark_of(key == CursorKey::Select2);
    flip(&state.board, square, cursor_edge(ui), mark)
}

fn to_move(step: Option<Step>) -> MoveResult<Move> {
    step.map_or(MoveResult::UiUpdate, |step| {
        MoveResult::Move(Move(vec![step]))
    })
}

/// Drags on to a square, which has to be in the column or row where the drag
/// began.
#[doc(alias = "update_ui_drag")]
fn drag_to(ui: &mut Ui, (x, y): (i32, i32), board: &Board) {
    let start = ui.drag_start;
    let end = if y == start.1 {
        Some((x.clamp(0, board.w as i32 - 1), y))
    } else if x == start.0 {
        Some((x, y.clamp(0, board.h as i32 - 1)))
    } else {
        None
    };
    ui.dragging = end.is_some();
    ui.drag_end = end.unwrap_or(start);
}

/// The board after a drag that ends now.
#[doc(alias = "copy_and_apply_drag")]
fn drag_result(state: &State, ui: &Ui) -> Board {
    let mut board = state.board.clone();
    let (start, end) = (ui.drag_start, ui.drag_end);
    let mark = mark_of(ui.is_right);
    for x in start.0.min(end.0)..=start.0.max(end.0) {
        for y in start.1.min(end.1)..=start.1.max(end.1) {
            // A drag from outside has no squares.
            if let Some(square) = board.square_at((x, y))
                && board.squares[square].has(mark) == ui.clearing
                && state.board.can_flip_square(square, mark)
            {
                board.squares[square].set(mark, !ui.clearing);
            }
        }
    }
    board
}

/// The steps from one board to another. Edges are listed for both their squares.
#[doc(alias = "move_string_diff")]
fn changes(before: &Board, after: &Board) -> Vec<Step> {
    let mut steps = Vec::new();
    for (square, (old, new)) in before.squares.iter().zip(&after.squares).enumerate() {
        let (x, y) = before.position(square);
        let mut change = |mark, edge, old: bool, set: bool| {
            if old != set {
                steps.push(Step::Mark {
                    mark,
                    set,
                    edge,
                    at: (x as i32, y as i32),
                });
            }
        };
        for dir in Dir::ALL {
            for mark in [Mark::Track, Mark::NoTrack] {
                let has = |square: &board::Square| square.edges(mark).contains(dir);
                change(mark, Some(dir), has(old), has(new));
            }
        }
        for mark in [Mark::NoTrack, Mark::Track] {
            change(mark, None, old.has(mark), new.has(mark));
        }
    }
    steps
}

/// Reads one step, and returns it with what comes after.
fn decode_step(text: &[u8]) -> Option<(Step, &[u8])> {
    let (mark, set, rest) = match text {
        [b'S', rest @ ..] => return Some((Step::Solve, rest)),
        [b'H', rest @ ..] => return Some((Step::Hint, rest)),
        [b'T', rest @ ..] => (Mark::Track, true, rest),
        [b't', rest @ ..] => (Mark::Track, false, rest),
        [b'N', rest @ ..] => (Mark::NoTrack, true, rest),
        [b'n', rest @ ..] => (Mark::NoTrack, false, rest),
        _ => return None,
    };
    let (&edge, rest) = rest.split_first()?;
    let edge = match edge {
        b'S' => None,
        letter => Some(Dir::from_letter(letter)?),
    };
    let (x, rest) = scan_int(rest)?;
    let (y, rest) = scan_int(rest.strip_prefix(b",")?)?;
    let step = Step::Mark {
        mark,
        set,
        edge,
        at: (x, y),
    };
    Some((step, rest))
}

/// The given edges that a character of a description stands for: `0` for none, or
/// a hexadecimal digit. `None` if it is another character.
fn given_edges(c: u8) -> Option<Dirs> {
    let bits = match c {
        b'0'..=b'9' => c - b'0',
        b'A'..=b'F' => c - b'A' + 10,
        _ => return None,
    };
    Some(Dirs::from_bits(bits))
}

/// Writes the given squares as hexadecimal digits for their edges, and `a` to `z`
/// for 1 to 26 others.
fn encode_squares(board: &Board) -> String {
    let mut out = String::new();
    for run in board.squares.chunk_by(|a, b| !a.is_clue && !b.is_clue) {
        if run[0].is_clue {
            let _ = write!(out, "{:X}", run[0].tracks.bits());
        } else {
            let part = |part: &[board::Square]| char::from(b'a' - 1 + part.len() as u8);
            out.extend(run.chunks(26).map(part));
        }
    }
    out
}

/// Draws the board with characters, with a line for the edges between two rows.
#[doc(alias = "game_text_format")]
fn format_board(state: &State) -> String {
    let (clues, board) = (&*state.clues, &state.board);
    let (columns, rows) = clues.numbers.split_at(board.w);
    let number = |n: i32| match u8::try_from(n) {
        Ok(n @ 0..=9) => char::from(b'0' + n),
        Ok(n @ 10..=71) => char::from(b'A' + n - 10),
        _ => '?',
    };
    let mut out = String::from("  ");
    for &n in columns {
        out.push(number(n));
        out.push(' ');
    }
    let width = 2 * board.w - 1;
    let _ = writeln!(out, "\n +{}+", "-".repeat(width));

    for (y, (squares, &n)) in board.squares.chunks(board.w).zip(rows).enumerate() {
        out.push_str(if y == clues.entrance { "A-" } else { " |" });
        for (x, square) in squares.iter().enumerate() {
            let has = |dir| square.tracks.contains(dir);
            out.push(if square.is_clue {
                'C'
            } else if square.tracks == Dirs::VERTICAL {
                '|'
            } else if square.tracks == Dirs::HORIZONTAL {
                '-'
            } else if square.tracks.len() == 2 {
                if has(Dir::Left) == has(Dir::Up) {
                    '/'
                } else {
                    '\\'
                }
            } else if square.is_no_track {
                'x'
            } else {
                ' '
            });
            out.push(if x + 1 == board.w {
                '|'
            } else if has(Dir::Right) {
                '-'
            } else {
                ' '
            });
        }
        out.push(number(n));
        out.push('\n');
        if y + 1 < board.h {
            out.push_str(" |");
            for (x, square) in squares.iter().enumerate() {
                let is_down = square.tracks.contains(Dir::Down);
                out.push(if is_down { '|' } else { ' ' });
                out.push(if x + 1 == board.w { '|' } else { ' ' });
            }
            out.push('\n');
        }
    }

    let at_exit = |c: char, other: char| -> String {
        let line = (0..width).map(|x| if x == 2 * clues.exit { c } else { other });
        line.collect()
    };
    let _ = writeln!(out, " +{}+\n  {}", at_exit('|', '-'), at_exit('B', ' '));
    out
}
