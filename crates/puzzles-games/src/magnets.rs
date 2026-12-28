//! Port of third_party/puzzles-c/magnets.c (upstream 616da16).
//!
//! Magnets: fill each domino with a magnet, which has a + and a − end, or make it
//! neutral. The numbers above and to the left say how many + ends are in each
//! column and row, those below and to the right how many − ends, and no two equal
//! ends touch. A click on an empty domino puts a magnet on it with the + end
//! there, the next turns it round, and another takes it away. A right click makes
//! an empty domino neutral, then marks it with question marks as a magnet of
//! which the ends aren't known, and then empties it. With the keyboard, Enter and
//! Space do the same as the two buttons. A click on a number ticks it off.
//!
//! In C the solver writes its reasoning to standard output in the
//! `STANDALONE_SOLVER` build (`magnetssolver`); here [`solve`] writes it to a
//! [`SolverLog`], which the game itself keeps quiet.
//!
//! Known C behaviour kept as is:
//! * a square without a domino has the key label of a neutral one, though the keys
//!   do nothing there, and the cursor doesn't show on it;
//! * Solve keeps to the magnets on the board if they lead to a solution;
//! * a solved game stays solved, also when its magnets are taken away.
//!
//! Different from C:
//! * the crosses on neutral dominoes are as thick as the signs on magnets, where
//!   C's are one pixel wide;
//! * the symbols on dominoes and at the cursor have colours of their own (see
//!   [`Col`]);
//! * C can also draw marks for a square that can't have one of the poles, but no
//!   move sets them, so the port leaves them out.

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
use puzzles_core::misc::{border_position, env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

pub use board::Charge;
use board::{Clues, Half, Layout, Progress};
pub use drawing::DrawState;
pub use solver::Outcome;

const PREFERRED_TILE_SIZE: i32 = 32;
/// In seconds.
const FLASH_TIME: f32 = 0.7;

puzzles_core::palette! {
    /// Magnets' colours.
    pub enum Col {
        Background => Role(Background),
        /// A border around the dominoes during the flash.
        #[doc(alias = "COL_HIGHLIGHT")]
        Flash => Specific("flash"),
        /// Empty dominoes.
        #[doc(alias = "COL_LOWLIGHT")]
        Empty => Specific("empty"),
        /// The numbers, and the signs that say which numbers are for which pole.
        #[doc(alias = "COL_TEXT")]
        Clue => Role(Clue),
        /// The numbers of columns and rows with too many poles, or too few once
        /// they are full.
        #[doc(alias = "COL_ERROR")]
        ErrorClue => Role(Error),
        /// The domino half with the cursor, whatever is on it.
        Cursor => Specific("cursor"),
        /// The numbers that are ticked off.
        #[doc(alias = "COL_DONE")]
        DoneClue => Specific("done_clue"),
        Neutral => Specific("neutral"),
        Negative => Specific("negative"),
        Positive => Specific("positive"),
        /// The question marks on empty dominoes.
        #[doc(alias = "COL_NOT")]
        Mark => Specific("mark"),
        /// The signs on magnets and the crosses on neutral dominoes. C draws them
        /// in `COL_BACKGROUND`.
        Symbol => Specific("symbol"),
        /// The signs of equal poles that touch. C draws them in `COL_ERROR`.
        ErrorSymbol => Specific("error_symbol"),
        /// Signs and crosses at the cursor. C draws them in `COL_TEXT`.
        CursorSymbol => Specific("cursor_symbol"),
        /// The signs of equal poles that touch, at the cursor. C draws them in
        /// `COL_ERROR`.
        CursorErrorSymbol => Specific("cursor_error_symbol"),
        /// A question mark at the cursor. C draws it in `COL_NOT`.
        CursorMark => Specific("cursor_mark"),
    }
}

/// How hard a puzzle is: the rules it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// What touches a pole, and how many squares of a column or row are left for
    /// each kind.
    Easy,
    /// Also how many dominoes of a column or row are left for each kind.
    Tricky,
}

impl Difficulty {
    const ALL: [Self; 2] = [Self::Easy, Self::Tricky];
    #[doc(alias = "magnets_diffnames")]
    const NAMES: &'static [&'static str] = &["Easy", "Tricky"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The letter in parameter strings.
    #[doc(alias = "magnets_diffchars")]
    const fn letter(self) -> char {
        match self {
            Self::Easy => 'e',
            Self::Tricky => 't',
        }
    }
}

/// The size of the grid, and what the puzzle is like.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Columns, at least 2.
    pub w: i32,
    /// Rows, at least 2. The columns or the rows are at least 3, or 5 if the
    /// puzzle is Tricky.
    pub h: i32,
    /// The rules that the puzzle needs.
    pub difficulty: Difficulty,
    /// Whether numbers that the puzzle can do without are left out.
    #[doc(alias = "stripclues")]
    pub strip_clues: bool,
}

/// What the player put on a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Square {
    /// Nothing yet.
    Empty,
    /// A question mark: half of a magnet, but the player doesn't know which.
    #[doc(alias = "GS_NOTNEUTRAL")]
    Mark,
    /// Half of a magnet or of a neutral domino, or a square without a domino.
    #[doc(alias = "GS_SET")]
    Filled(Charge),
}

impl Square {
    const fn charge(self) -> Option<Charge> {
        match self {
            Self::Empty | Self::Mark => None,
            Self::Filled(charge) => Some(charge),
        }
    }
}

/// A step of a move. Squares are given by column and row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Says that the steps after this are a solution (`S`).
    Solve,
    /// Puts something on a square, and what goes with it on the other half of its
    /// domino: `+0,1`, `-0,1`, `.0,1` (neutral), `?0,1` or ` 0,1` (empty).
    Put(Square, i32, i32),
    /// Ticks a number off, or no longer, such as `D-1,0`. It is given by its place
    /// just outside the grid.
    Tick(i32, i32),
}

/// A move: steps separated by semicolons, with one more at the end of a solution.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move(pub Vec<Step>);

/// The grid, its numbers and what the player did.
#[derive(Clone, Debug)]
pub struct State {
    /// The dominoes and the numbers, which never change.
    #[doc(alias = "common")]
    puzzle: Rc<(Layout, Clues)>,
    /// Row by row.
    #[doc(alias("grid", "flags"))]
    squares: Vec<Square>,
    /// Whether each number is ticked off, clockwise from the first above the grid.
    #[doc(alias = "counts_done")]
    ticks: Vec<bool>,
    completed: bool,
    #[doc(alias = "solved")]
    used_solve: bool,
}

/// The keyboard cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    /// Column and row.
    #[doc(alias("cur_x", "cur_y"))]
    cursor: (i32, i32),
    #[doc(alias = "cur_visible")]
    cursor_visible: bool,
}

/// The Magnets puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Magnets;

impl Game for Magnets {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Magnets";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::REQUIRE_RBUTTON;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            w: 6,
            h: 5,
            difficulty: Difficulty::Tricky,
            strip_clues: true,
        }
    }

    fn presets() -> PresetMenu<Params> {
        use Difficulty::{Easy, Tricky};
        let mut menu = PresetMenu::new();
        for (w, h, difficulty, strip_clues) in [
            (6, 5, Easy, false),
            (6, 5, Tricky, false),
            (6, 5, Tricky, true),
            (8, 7, Easy, false),
            (8, 7, Tricky, false),
            (8, 7, Tricky, true),
            (10, 9, Tricky, false),
            (10, 9, Tricky, true),
        ] {
            let stripped = if strip_clues { ", strip clues" } else { "" };
            menu.add_preset(
                format!("{w}x{h} {}{stripped}", difficulty.name()),
                Params {
                    w,
                    h,
                    difficulty,
                    strip_clues,
                },
            );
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
        params.difficulty = Difficulty::Easy;
        if let Some(letters) = rest.strip_prefix(b"d") {
            rest = letters;
            if let Some((&letter, after)) = letters.split_first() {
                let mut all = Difficulty::ALL.into_iter();
                if let Some(difficulty) = all.find(|d| d.letter() == char::from(letter)) {
                    params.difficulty = difficulty;
                }
                rest = after;
            }
        }
        params.strip_clues = rest.starts_with(b"S");
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = format!("{}x{}", params.w, params.h);
        if full {
            let stripped = if params.strip_clues { "S" } else { "" };
            let _ = write!(s, "d{}{stripped}", params.difficulty.letter());
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::choices("Difficulty", Difficulty::NAMES, params.difficulty as usize),
            ConfigItem::boolean("Strip clues", params.strip_clues),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [w, h, difficulty, strip_clues] = config
            && let (Some(w), Some(h)) = (w.as_str(), h.as_str())
            && let Some(&difficulty) = difficulty.selected().and_then(|i| Difficulty::ALL.get(i))
            && let Some(strip_clues) = strip_clues.as_bool()
        {
            Ok(Params {
                w: atoi(w.as_bytes()),
                h: atoi(h.as_bytes()),
                difficulty,
                strip_clues,
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        let is_small = |least: i32| params.w < least && params.h < least;
        Err(GameError::new(if params.w < 2 {
            "Width must be at least two"
        } else if params.h < 2 {
            "Height must be at least two"
        } else if params.w > i32::MAX / params.h {
            "Width times height must not be unreasonably large"
        } else if params.difficulty == Difficulty::Tricky && is_small(5) {
            "Either width or height must be at least five for Tricky"
        } else if is_small(3) {
            "Either width or height must be at least three"
        } else {
            return Ok(());
        }))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let puzzle = generator::generate(params, rng);
        let signs = puzzle.solution.iter().map(|charge| match charge {
            Charge::Neutral => '.',
            Charge::Positive => '+',
            Charge::Negative => '-',
        });
        NewDesc {
            desc: encode_puzzle(&puzzle.layout, &puzzle.clues),
            aux: Some(signs.collect()),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        parse_puzzle(params, desc).map(|_| ())
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        // Descriptions have passed `validate_desc`.
        let (layout, clues) = parse_puzzle(params, desc).unwrap_or_else(|_| {
            let (w, h) = (params.w as usize, params.h as usize);
            let partner = (0..w * h).collect();
            (Layout { w, h, partner }, Clues(vec![[None; 3]; w + h]))
        });
        let squares = (0..layout.area()).map(|i| {
            if layout.is_single(i) {
                Square::Filled(Charge::Neutral)
            } else {
                Square::Empty
            }
        });
        State {
            squares: squares.collect(),
            ticks: vec![false; 2 * (layout.w + layout.h)],
            puzzle: Rc::new((layout, clues)),
            completed: false,
            used_solve: false,
        }
    }

    fn solve(original: &State, current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        if let Some(aux) = aux.filter(|aux| aux.len() == original.squares.len()) {
            let charges = aux.bytes().map(|c| match c {
                b'+' => Some(Charge::Positive),
                b'-' => Some(Charge::Negative),
                _ => Some(Charge::Neutral),
            });
            return Ok(solution(current, &charges.collect::<Vec<_>>()));
        }
        // From the magnets that are there, and if that fails, from none.
        let log = &mut SolverLog::quiet();
        let from_here = solve(current, Difficulty::Tricky, log);
        if from_here.outcome == Outcome::Solved {
            return Ok(solution(current, &from_here.squares));
        }
        let from_start = solve(original, Difficulty::Tricky, log);
        match from_start.outcome {
            Outcome::Solved => Ok(solution(current, &from_start.squares)),
            Outcome::Impossible => Err(GameError::new("Puzzle is impossible.")),
            Outcome::Stuck => Err(GameError::new("Unable to solve puzzle.")),
        }
    }

    fn can_format_as_text_now(_params: &Params) -> bool {
        true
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
            cursor: (0, 0),
            cursor_visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
        }
    }

    fn changed_state(ui: &mut Ui, old: &State, new: &State) {
        if !old.completed && new.completed {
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
        let square = state.squares[state.layout().square(ui.cursor)?];
        Some(match next_square(square, key == CursorKey::Select)? {
            Square::Filled(Charge::Positive) => "+",
            Square::Filled(Charge::Negative) => "-",
            Square::Filled(Charge::Neutral) => "X",
            Square::Mark => "?",
            Square::Empty => "Clear",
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
        let layout = state.layout();
        let mut otherwise = MoveResult::Unused;
        let (at, is_magnet) = match button.kind {
            ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) => {
                if !ui.cursor_visible {
                    ui.cursor_visible = true;
                    return MoveResult::UiUpdate;
                }
                (ui.cursor, key == CursorKey::Select)
            }
            ButtonKind::Cursor(_) => {
                let ((x, y), visible) = (&mut ui.cursor, &mut ui.cursor_visible);
                let (w, h) = (layout.w as i32, layout.h as i32);
                return move_cursor(button, x, y, w, h, false, Some(visible));
            }
            ButtonKind::Mouse(
                mouse @ (MouseButton::Left | MouseButton::Right),
                MouseAction::Press,
            ) => {
                let at = ds.square_at(x, y);
                if layout.square(at).is_none() {
                    return if mouse == MouseButton::Left && state.number(at).is_some() {
                        MoveResult::Move(Move(vec![Step::Tick(at.0, at.1)]))
                    } else {
                        MoveResult::Unused
                    };
                }
                if ui.cursor_visible {
                    ui.cursor_visible = false;
                    otherwise = MoveResult::UiUpdate;
                }
                (at, mouse == MouseButton::Left)
            }
            _ => return MoveResult::Unused,
        };
        let next = (layout.square(at))
            .filter(|&i| !layout.is_single(i))
            .and_then(|i| next_square(state.squares[i], is_magnet));
        next.map_or(otherwise, |next| {
            MoveResult::Move(Move(vec![Step::Put(next, at.0, at.1)]))
        })
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        if mv.0.is_empty() {
            return None;
        }
        let mut state = from.clone();
        for step in &mv.0 {
            match *step {
                Step::Solve => state.used_solve = true,
                Step::Put(square, x, y) => {
                    let layout = from.layout();
                    let i = layout.square((x, y)).filter(|&i| !layout.is_single(i))?;
                    state.squares[i] = square;
                    state.squares[layout.partner[i]] = match square {
                        Square::Filled(charge) => Square::Filled(charge.opposite()),
                        _ => square,
                    };
                }
                Step::Tick(x, y) => {
                    let i = from.number((x, y))?;
                    state.ticks[i] = !state.ticks[i];
                }
            }
        }
        let (layout, clues) = &*state.puzzle;
        state.completed |= board::check(layout, clues, &state.charges()) == Progress::Done;
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        for (i, step) in mv.0.iter().enumerate() {
            if i > 0 {
                out.push(';');
            }
            let _ = match *step {
                Step::Solve => write!(out, "S"),
                Step::Tick(x, y) => write!(out, "D{x},{y}"),
                Step::Put(square, x, y) => {
                    let sign = match square {
                        Square::Empty => ' ',
                        Square::Mark => '?',
                        Square::Filled(Charge::Neutral) => '.',
                        Square::Filled(Charge::Positive) => '+',
                        Square::Filled(Charge::Negative) => '-',
                    };
                    write!(out, "{sign}{x},{y}")
                }
            };
        }
        if mv.0.first() == Some(&Step::Solve) {
            out.push(';');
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
            Err(MoveParseError)
        } else {
            Ok(Move(steps))
        }
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let pixels = |squares: i32| {
            (squares.saturating_add(2))
                .saturating_mul(tilesize)
                .saturating_add(2 * drawing::border(tilesize))
        };
        (pixels(params.w), pixels(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(state.layout())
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
        let is_flash = (flash_time * 5.0 / FLASH_TIME) as i32 % 2 != 0;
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
    fn layout(&self) -> &Layout {
        &self.puzzle.0
    }

    /// The squares that are filled in.
    fn charges(&self) -> Vec<Option<Charge>> {
        self.squares.iter().map(|square| square.charge()).collect()
    }

    /// The place in `ticks` of the number at a column and row just outside the
    /// grid.
    #[doc(alias("is_clue", "clue_index"))]
    fn number(&self, at: (i32, i32)) -> Option<usize> {
        let Layout { w, h, .. } = *self.layout();
        let position = border_position(w as i32, h as i32, at)?;
        usize::try_from(position).ok()
    }
}

/// What a click or key makes of a square: with `is_magnet` it goes through the
/// magnets, and otherwise through neutral and the question mark. `None` if there
/// is something of the other kind.
const fn next_square(square: Square, is_magnet: bool) -> Option<Square> {
    use Charge::{Negative, Neutral, Positive};
    match (square, is_magnet) {
        (Square::Empty | Square::Mark, true) => Some(Square::Filled(Positive)),
        (Square::Filled(Positive), true) => Some(Square::Filled(Negative)),
        (Square::Filled(Negative), true) | (Square::Mark, false) => Some(Square::Empty),
        (Square::Empty, false) => Some(Square::Filled(Neutral)),
        (Square::Filled(Neutral), false) => Some(Square::Mark),
        (Square::Filled(Neutral), true) | (Square::Filled(Positive | Negative), false) => None,
    }
}

/// What [`solve`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Solution {
    /// Whether there is one solution.
    pub outcome: Outcome,
    /// The squares that the solver filled in, row by row.
    pub squares: Vec<Option<Charge>>,
}

/// Solves a puzzle with the rules of a difficulty.
///
/// It starts from the magnets of `state`, but not from its neutral dominoes: give
/// it the start of a game, or it takes the player's magnets as given. The log gets
/// the reasoning that C's `magnetssolver` prints.
#[must_use]
pub fn solve(state: &State, difficulty: Difficulty, log: &mut SolverLog) -> Solution {
    let (layout, clues) = &*state.puzzle;
    let (outcome, squares) = solver::solve(layout, clues, &state.charges(), difficulty, log);
    Solution { outcome, squares }
}

/// The move from a state to a solution, column by column.
#[doc(alias = "game_state_diff")]
fn solution(from: &State, charges: &[Option<Charge>]) -> Move {
    let layout = from.layout();
    let mut steps = vec![Step::Solve];
    for x in 0..layout.w {
        for y in 0..layout.h {
            let i = y * layout.w + x;
            if let Some(charge) = charges[i]
                && !layout.is_single(i)
                && from.squares[i] != Square::Filled(charge)
            {
                steps.push(Step::Put(Square::Filled(charge), x as i32, y as i32));
            }
        }
    }
    Move(steps)
}

/// A number as one character: a digit, a letter from 10, or a dot if it is left
/// out.
#[doc(alias = "n2c")]
fn encode_number(number: Option<i32>) -> char {
    let Some(number) = number else {
        return '.';
    };
    char::from(match number as u8 {
        digit @ 0..10 => b'0' + digit,
        small @ 10..36 => b'a' + (small - 10),
        // Larger ones than 61 are no letters, in C neither, and no puzzle can be
        // generated that has them.
        capital => b'A'.wrapping_add(capital - 36),
    })
}

/// Reads as many numbers as there are targets, and the comma after them, and
/// returns what follows.
#[doc(alias("readrow", "c2n"))]
fn read_numbers<'a>(
    desc: &'a [u8],
    targets: &mut Vec<Option<i32>>,
    count: usize,
) -> Result<&'a [u8], GameError> {
    let mut rest = desc;
    for _ in 0..count {
        let (&c, after) = rest.split_first().ok_or(TOO_SHORT)?;
        rest = after;
        targets.push(match c {
            b'.' => None,
            b'0'..=b'9' => Some(i32::from(c - b'0')),
            b'a'..=b'z' => Some(i32::from(c - b'a') + 10),
            b'A'..=b'Z' => Some(i32::from(c - b'A') + 36),
            _ => return Err(UNEXPECTED),
        });
    }
    match rest.split_first() {
        Some((b',', rest)) => Ok(rest),
        Some(_) => Err(UNEXPECTED),
        None => Err(TOO_SHORT),
    }
}

const TOO_SHORT: GameError = GameError::new("Game description too short");
const UNEXPECTED: GameError = GameError::new("Game description contained unexpected characters");

/// Reads a description: the numbers of + in the columns and in the rows, those of
/// −, and then for each square which half of a domino it is. Anything after that
/// is ignored.
#[doc(alias = "new_game_int")]
fn parse_puzzle(params: &Params, desc: &str) -> Result<(Layout, Clues), GameError> {
    let (w, h) = (params.w as usize, params.h as usize);
    let mut rest = desc.as_bytes();
    // For each pole the columns, then the rows.
    let mut numbers = [Vec::new(), Vec::new()];
    for numbers in &mut numbers {
        for count in [w, h] {
            rest = read_numbers(rest, numbers, count)?;
        }
    }

    let [positive, negative] = numbers;
    let mut clues = Vec::with_capacity(w + h);
    for (i, (positive, negative)) in positive.into_iter().zip(negative).enumerate() {
        let (length, error) = if i < w {
            (params.h, "Column counts inconsistent")
        } else {
            (params.w, "Row counts inconsistent")
        };
        // Squares without a domino count as neutral.
        let neutral = match (positive, negative) {
            (Some(positive), Some(negative)) => Some(length - positive - negative),
            _ => None,
        };
        if neutral.is_some_and(|neutral| neutral < 0) {
            return Err(GameError::new(error));
        }
        clues.push([neutral, positive, negative]);
    }

    let area = w * h;
    let mut partner = Vec::new();
    let mut letters = rest.iter().filter(|&&c| c != b',');
    for square in 0..area {
        // Off the grid if it is too large.
        partner.push(match letters.next().ok_or(TOO_SHORT)? {
            b'L' => square + 1,
            b'R' => square.wrapping_sub(1),
            b'T' => square + w,
            b'B' => square.wrapping_sub(w),
            b'*' => square,
            _ => return Err(UNEXPECTED),
        });
    }
    let is_pair = |(square, &other): (usize, &usize)| {
        let is_in_line = other % w == square % w || other / w == square / w;
        partner.get(other) == Some(&square) && is_in_line
    };
    if !partner.iter().enumerate().all(is_pair) {
        return Err(GameError::new("Domino descriptions inconsistent"));
    }
    Ok((Layout { w, h, partner }, Clues(clues)))
}

/// Writes a description.
#[doc(alias = "generate_desc")]
fn encode_puzzle(layout: &Layout, clues: &Clues) -> String {
    let mut desc = String::new();
    for pole in Charge::POLES {
        let (columns, rows) = clues.0.split_at(layout.w);
        for lines in [columns, rows] {
            desc.extend(
                lines
                    .iter()
                    .map(|targets| encode_number(targets[pole as usize])),
            );
            desc.push(',');
        }
    }
    desc.extend((0..layout.area()).map(|square| match layout.half(square) {
        Some(Half::Left) => 'L',
        Some(Half::Right) => 'R',
        Some(Half::Top) => 'T',
        Some(Half::Bottom) => 'B',
        None => '*',
    }));
    desc
}

/// Reads one step of a move and returns what follows.
fn scan_step(text: &[u8]) -> Option<(Step, &[u8])> {
    let (&kind, rest) = text.split_first()?;
    if kind == b'S' {
        return Some((Step::Solve, rest));
    }
    let (x, rest) = scan_int(rest)?;
    let (y, rest) = scan_int(rest.strip_prefix(b",")?)?;
    let square = match kind {
        b'D' => return Some((Step::Tick(x, y), rest)),
        b' ' => Square::Empty,
        b'?' => Square::Mark,
        b'.' => Square::Filled(Charge::Neutral),
        b'+' => Square::Filled(Charge::Positive),
        b'-' => Square::Filled(Charge::Negative),
        _ => return None,
    };
    Some((Step::Put(square, x, y), rest))
}

/// Draws the board with characters, and the numbers around it.
#[doc(alias = "game_text_format")]
fn format_board(state: &State) -> String {
    let (layout, clues) = &*state.puzzle;
    let (w, h) = (layout.w, layout.h);
    let number = |line: usize, pole: Charge| encode_number(clues.0[line][pole as usize]);
    let numbers = |pole| (0..w).flat_map(move |x| [' ', number(x, pole)]);
    let border = format!(" +{}+\n", "-".repeat(2 * w - 1));

    let mut out = String::from("+");
    out.extend(numbers(Charge::Positive));
    out.push('\n');
    out.push_str(&border);
    for y in 0..h {
        out.push(number(w + y, Charge::Positive));
        out.push('|');
        for (x, square) in state.squares[y * w..(y + 1) * w].iter().enumerate() {
            let half = layout.half(y * w + x);
            out.push(match square {
                _ if half.is_none() => '#',
                Square::Empty | Square::Mark => ' ',
                Square::Filled(Charge::Neutral) => '*',
                Square::Filled(Charge::Positive) => '+',
                Square::Filled(Charge::Negative) => '-',
            });
            if x + 1 < w {
                out.push(if half == Some(Half::Left) { ' ' } else { '|' });
            }
        }
        out.push('|');
        out.push(number(w + y, Charge::Negative));
        out.push('\n');
        if y + 1 < h {
            out.push_str(" |");
            for x in 0..w {
                let is_top = layout.half(y * w + x) == Some(Half::Top);
                out.push(if is_top { ' ' } else { '-' });
                if x + 1 < w {
                    out.push('+');
                }
            }
            out.push_str("|\n");
        }
    }
    out.push_str(&border);
    out.push(' ');
    out.extend(numbers(Charge::Negative));
    out.push_str(" -\n");
    out
}
