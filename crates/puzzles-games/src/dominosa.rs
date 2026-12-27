//! Port of third_party/puzzles-c/dominosa.c (upstream 616da16).
//!
//! Dominosa: a full set of dominoes was laid in a rectangle, and only the
//! numbers are left. Find where each domino was. A click between two numbers
//! lays a domino there or takes it away, and a right click draws a line to note
//! that there is none. A right click on a number, or a digit key, highlights
//! that number everywhere; two can be highlighted at a time. The keyboard cursor
//! moves in steps of half a square, so that it can be between two numbers: there
//! Enter lays a domino and Space draws a line.
//!
//! In C the solver writes its reasoning to standard output in the
//! `STANDALONE_SOLVER` build (`dominosasolver -v`); here [`solve`] writes it to
//! a [`SolverLog`], which the game itself keeps quiet.
//!
//! Known C behaviour kept as is:
//! * Hard and Extreme puzzles with numbers above 14 have too many squares with
//!   each number for the rules of Hard, and the generator searches forever for
//!   a Hard one;
//! * a move read from a file can lay a domino from the end of a row to the
//!   start of the next.
//!
//! Different from C:
//! * a typed-in puzzle can have no two adjacent squares with its highest number,
//!   so that this double fits nowhere. Solve then shows what it finds, where C
//!   can stop at an assertion;
//! * if a damaged save file has a solution that is too short, Solve uses what
//!   there is of it. C reads past its end.

mod drawing;
mod generator;
mod solver;

use std::cmp::Ordering;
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
pub use solver::Outcome;
use solver::{Places, Solver};

const PREFERRED_TILE_SIZE: i32 = 32;
/// In seconds.
const FLASH_TIME: f32 = 0.13;

puzzles_core::palette! {
    /// Dominosa's colours.
    pub enum Col {
        Background => Role(Background),
        /// Numbers without a domino.
        Text => Role(Ink),
        /// Dominoes, and their numbers during the flash.
        Domino => Specific("domino"),
        /// Dominoes that are there twice.
        #[doc(alias = "COL_DOMINOCLASH")]
        Clash => Specific("clash"),
        /// Numbers on dominoes, and dominoes during the flash.
        DominoText => Specific("domino_text"),
        /// Lines where no domino can be.
        #[doc(alias = "COL_EDGE")]
        Line => Derived(Background, Shade(2.0 / 3.0)),
        /// One of the highlighted numbers, without a domino.
        Highlight1 => Specific("highlight1"),
        /// The other highlighted number, without a domino.
        Highlight2 => Specific("highlight2"),
        /// The first highlighted number on dominoes.
        DominoHighlight1 => Specific("domino_highlight1"),
        /// The other highlighted number on dominoes.
        DominoHighlight2 => Specific("domino_highlight2"),
        /// The cursor on a square without a domino.
        Cursor => Specific("cursor"),
        /// The cursor on a domino.
        DominoCursor => Specific("domino_cursor"),
    }
}

/// How hard a puzzle is: the rules it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// Dominoes with one place left, and squares that one place covers.
    Trivial,
    /// Also what a place would do to the squares next to it, and areas with an
    /// odd number of squares.
    Basic,
    /// Also sets of squares with one number that use up a set of dominoes.
    Hard,
    /// Also such sets where two squares could share a double, and chains of
    /// places that force each other.
    Extreme,
    /// The puzzle may have several solutions.
    Ambiguous,
}

impl Difficulty {
    const ALL: [Self; 5] = [
        Self::Trivial,
        Self::Basic,
        Self::Hard,
        Self::Extreme,
        Self::Ambiguous,
    ];
    #[doc(alias = "dominosa_diffnames")]
    const NAMES: &'static [&'static str] = &["Trivial", "Basic", "Hard", "Extreme", "Ambiguous"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The letter in parameter strings.
    #[doc(alias = "dominosa_diffchars")]
    const fn letter(self) -> char {
        match self {
            Self::Trivial => 't',
            Self::Basic => 'b',
            Self::Hard => 'h',
            Self::Extreme => 'e',
            Self::Ambiguous => 'a',
        }
    }
}

/// The size of the set of dominoes, and how hard the puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// The highest number. The grid is two squares wider than that, and one
    /// higher.
    pub n: i32,
    /// `None` if a parameter string had an unknown letter, which isn't valid.
    pub difficulty: Option<Difficulty>,
}

impl Params {
    /// The width and height of the grid, for valid parameters.
    const fn size(self) -> (usize, usize) {
        (self.n as usize + 2, self.n as usize + 1)
    }
}

/// The numbers on each domino, the lower one first. The order is that of
/// [`domino_index`].
fn dominoes(n: usize) -> Vec<(usize, usize)> {
    (0..=n)
        .flat_map(|hi| (0..=hi).map(move |lo| (lo, hi)))
        .collect()
}

/// The position of the domino with two numbers among all.
#[doc(alias("DINDEX", "TRI"))]
fn domino_index(a: usize, b: usize) -> usize {
    let (lo, hi) = (a.min(b), a.max(b));
    hi * (hi + 1) / 2 + lo
}

/// A step of a move. Squares are numbered row by row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// Removes everything; the steps after this are a solution (`S`).
    Solve,
    /// Lays a domino on two squares, such as `D0,1`, or takes it away. The
    /// second square is right of the first or below it.
    Domino(usize, usize),
    /// Draws a line between two squares, such as `E0,1`, or removes it.
    Line(usize, usize),
}

/// A move: steps separated by semicolons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move(pub Vec<Step>);

/// The numbers, the dominoes and the lines.
#[derive(Clone, Debug)]
pub struct State {
    w: usize,
    h: usize,
    /// The number in each square, row by row.
    numbers: Rc<[usize]>,
    /// For each square, the other one of the domino on it.
    #[doc(alias = "grid")]
    partner: Vec<Option<usize>>,
    /// Whether there is a line between each square and the next.
    #[doc(alias("edges", "EDGE_R", "EDGE_L"))]
    line_after: Vec<bool>,
    /// Whether there is a line between each square and the one below.
    #[doc(alias("edges", "EDGE_B", "EDGE_T"))]
    line_below: Vec<bool>,
    completed: bool,
    #[doc(alias = "cheated")]
    used_solve: bool,
}

impl State {
    /// How often each domino is there.
    fn count_dominoes(&self) -> Vec<usize> {
        let mut counts = vec![0; self.w * self.h / 2];
        for (square, &partner) in self.partner.iter().enumerate() {
            if let Some(other) = partner
                && other > square
            {
                counts[domino_index(self.numbers[square], self.numbers[other])] += 1;
            }
        }
        counts
    }

    fn remove_domino(&mut self, square: usize) {
        if let Some(other) = self.partner[square].take() {
            self.partner[other] = None;
        }
    }

    /// Whether there are lines to the left, right, above and below a square.
    ///
    /// As in C, the square left of a row's first is the end of the row above.
    fn lines_around(&self, square: usize) -> [bool; 4] {
        let before = |lines: &[bool], step| square.checked_sub(step).is_some_and(|s| lines[s]);
        [
            before(&self.line_after, 1),
            self.line_after[square],
            before(&self.line_below, self.w),
            self.line_below[square],
        ]
    }

    fn remove_lines_around(&mut self, square: usize) {
        self.line_after[square] = false;
        self.line_below[square] = false;
        if let Some(before) = square.checked_sub(1) {
            self.line_after[before] = false;
        }
        if let Some(above) = square.checked_sub(self.w) {
            self.line_below[above] = false;
        }
    }

    /// The squares on both sides of the cursor, if it is between two.
    fn at_cursor(&self, (x, y): (i32, i32)) -> Option<(usize, usize)> {
        let square = |x: i32, y: i32| y as usize / 2 * self.w + x as usize / 2;
        ((x ^ y) & 1 == 1).then(|| (square(x, y), square(x + 1, y + 1)))
    }

    /// Whether neither of two squares has a domino, so that there can be a line
    /// between them.
    fn is_free(&self, (a, b): (usize, usize)) -> bool {
        self.partner[a].is_none() && self.partner[b].is_none()
    }

    fn has_line(&self, (a, b): (usize, usize)) -> bool {
        if b == a + 1 {
            self.line_after[a]
        } else {
            self.line_below[a]
        }
    }
}

/// The highlighted numbers and the keyboard cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    #[doc(alias("highlight_1", "highlight_2"))]
    highlights: [Option<usize>; 2],
    /// Column and row in steps of half a square.
    cursor: (i32, i32),
    cursor_visible: bool,
}

impl Ui {
    /// Highlights a number, or stops. Returns `false` if two others are
    /// highlighted.
    fn toggle_highlight(&mut self, number: usize) -> bool {
        let find = |wanted| self.highlights.iter().position(|&h| h == wanted);
        if let Some(i) = find(Some(number)) {
            self.highlights[i] = None;
        } else if let Some(i) = find(None) {
            self.highlights[i] = Some(number);
        } else {
            return false;
        }
        true
    }
}

/// The Dominosa puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Dominosa;

impl Game for Dominosa {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Dominosa";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::REQUIRE_RBUTTON;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            n: 6,
            difficulty: Some(Difficulty::Basic),
        }
    }

    fn presets() -> PresetMenu<Params> {
        use Difficulty::{Basic, Extreme, Hard, Trivial};
        let trivial = (3..=6).map(|n| (n, Trivial));
        let basic = (4..=9).map(|n| (n, Basic));
        let mut menu = PresetMenu::new();
        for (n, difficulty) in trivial.chain(basic).chain([(6, Hard), (6, Extreme)]) {
            menu.add_preset(
                format!("Order {n}, {}", difficulty.name()),
                Params {
                    n,
                    difficulty: Some(difficulty),
                },
            );
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        params.n = atoi(s.as_bytes());
        let mut rest = skip_digits(s.as_bytes()).iter();
        while let Some(letter) = rest.next() {
            match letter {
                // From before there were difficulties.
                b'a' => params.difficulty = Some(Difficulty::Ambiguous),
                b'd' => {
                    let mut all = Difficulty::ALL.into_iter();
                    params.difficulty = rest
                        .next()
                        .and_then(|&letter| all.find(|d| d.letter() == char::from(letter)));
                }
                _ => {}
            }
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = params.n.to_string();
        if full && let Some(difficulty) = params.difficulty {
            let _ = write!(s, "d{}", difficulty.letter());
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        let difficulty = params.difficulty.unwrap_or(Difficulty::Basic);
        Some(vec![
            ConfigItem::string("Maximum number on dominoes", params.n.to_string()),
            ConfigItem::choices("Difficulty", Difficulty::NAMES, difficulty as usize),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [n, difficulty] = config
            && let Some(n) = n.as_str()
            && let Some(&difficulty) = difficulty.selected().and_then(|i| Difficulty::ALL.get(i))
        {
            Ok(Params {
                n: atoi(n.as_bytes()),
                difficulty: Some(difficulty),
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        let n = params.n;
        let error = if n < 1 {
            "Maximum face number must be at least one"
        } else if n > i32::MAX - 2 || n + 2 > i32::MAX / (n + 1) {
            "Maximum face number must not be unreasonably large"
        } else if params.difficulty.is_none() {
            "Unknown difficulty rating"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let difficulty = params.difficulty.unwrap_or(Difficulty::Basic);
        let (w, _) = params.size();
        let puzzle = generator::generate(params.n as usize, difficulty, rng);
        let mut desc = String::new();
        for number in puzzle.numbers {
            let _ = if number < 10 {
                write!(desc, "{number}")
            } else {
                write!(desc, "[{number}]")
            };
        }
        let aux = puzzle.layout.iter().enumerate().map(|(square, &other)| {
            if other == square + 1 {
                'L'
            } else if other + 1 == square {
                'R'
            } else if other == square + w {
                'T'
            } else {
                'B'
            }
        });
        NewDesc {
            desc,
            aux: Some(aux.collect()),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let (w, h) = params.size();
        let mut occurrences = vec![0; h];
        let mut rest = desc.as_bytes();
        for _ in 0..w * h {
            let number;
            (number, rest) = scan_number(rest).map_err(GameError::new)?;
            let count = usize::try_from(number)
                .ok()
                .and_then(|number| occurrences.get_mut(number));
            *count.ok_or(GameError::new("Number out of range in game description"))? += 1;
        }
        if !rest.is_empty() {
            Err(GameError::new("Game description is too long"))
        } else if occurrences.iter().any(|&count| count != w) {
            Err(GameError::new(
                "Incorrect number balance in game description",
            ))
        } else {
            Ok(())
        }
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let (w, h) = params.size();
        let mut rest = desc.as_bytes();
        // Descriptions have passed `validate_desc`.
        let numbers = (0..w * h).map(|_| {
            let (number, after) = scan_number(rest).unwrap_or_default();
            rest = after;
            number.clamp(0, params.n) as usize
        });
        State {
            w,
            h,
            numbers: numbers.collect(),
            partner: vec![None; w * h],
            line_after: vec![false; w * h],
            line_below: vec![false; w * h],
            completed: false,
            used_solve: false,
        }
    }

    fn solve(original: &State, _current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        let Some(aux) = aux else {
            return Ok(solve(original, Difficulty::Extreme, &mut SolverLog::quiet()).solution);
        };
        let squares = original.w * original.h;
        let dominoes = aux
            .bytes()
            .enumerate()
            .filter_map(|(square, end)| match end {
                b'L' => Some(Step::Domino(square, square + 1)),
                b'T' => Some(Step::Domino(square, square + original.w)),
                _ => None,
            });
        let dominoes = dominoes.take_while(|step| match step {
            Step::Domino(_, other) => *other < squares,
            _ => true,
        });
        Ok(Move([Step::Solve].into_iter().chain(dominoes).collect()))
    }

    fn can_format_as_text_now(params: &Params) -> bool {
        params.n < 1000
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
            highlights: [None; 2],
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
        if !button.mods.is_empty() {
            return None;
        }
        let squares = state.at_cursor(ui.cursor)?;
        if key == CursorKey::Select {
            let is_there = state.partner[squares.0] == Some(squares.1);
            Some(if is_there { "Remove" } else { "Place" })
        } else if state.is_free(squares) {
            let is_there = state.has_line(squares);
            Some(if is_there { "Remove" } else { "Line" })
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
        let is_plain = button.mods.is_empty();
        let (squares, is_line) = match button.kind {
            ButtonKind::Mouse(
                button @ (MouseButton::Left | MouseButton::Right),
                MouseAction::Press,
            ) if is_plain => {
                let Some((square, side)) = ds.locate(state, x, y) else {
                    return MoveResult::Unused;
                };
                let is_right = button == MouseButton::Right;
                if is_right && ds.is_on_number(side) {
                    ui.toggle_highlight(state.numbers[square]);
                    return MoveResult::UiUpdate;
                }
                // Exactly on a diagonal, or at the edge of the grid.
                let Some(squares) = squares_at_side(state, square, side) else {
                    return MoveResult::NoEffect;
                };
                (squares, is_right)
            }
            ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) if is_plain => {
                let Some(squares) = state.at_cursor(ui.cursor) else {
                    return MoveResult::NoEffect;
                };
                (squares, key == CursorKey::Select2)
            }
            ButtonKind::Cursor(_) => {
                let (w, h) = (2 * state.w as i32 - 1, 2 * state.h as i32 - 1);
                let ((x, y), visible) = (&mut ui.cursor, &mut ui.cursor_visible);
                return move_cursor(button, x, y, w, h, false, Some(visible));
            }
            ButtonKind::Key(c) if (button.mods - Modifiers::NUM_KEYPAD).is_empty() => {
                return match c.to_digit(10) {
                    // The numbers go up to one less than the height.
                    Some(number) if (number as usize) < state.h => {
                        if ui.toggle_highlight(number as usize) {
                            MoveResult::UiUpdate
                        } else {
                            MoveResult::NoEffect
                        }
                    }
                    _ => MoveResult::Unused,
                };
            }
            _ => return MoveResult::Unused,
        };
        if is_line && !state.is_free(squares) {
            return MoveResult::NoEffect;
        }
        if matches!(button.kind, ButtonKind::Mouse(..)) {
            ui.cursor_visible = false;
        }
        let (a, b) = squares;
        MoveResult::Move(Move(vec![if is_line {
            Step::Line(a, b)
        } else {
            Step::Domino(a, b)
        }]))
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        let is_pair = |a: usize, b: usize| {
            b < state.numbers.len() && (b == a.wrapping_add(1) || b == a.wrapping_add(from.w))
        };
        if !mv.0.iter().all(|step| match *step {
            Step::Solve => true,
            Step::Domino(a, b) | Step::Line(a, b) => is_pair(a, b),
        }) {
            return None;
        }
        for step in &mv.0 {
            match *step {
                Step::Solve => {
                    state.used_solve = true;
                    state.partner.fill(None);
                    state.line_after.fill(false);
                    state.line_below.fill(false);
                }
                Step::Domino(a, b) => {
                    let is_there = state.partner[a] == Some(b);
                    state.remove_domino(a);
                    state.remove_domino(b);
                    if !is_there {
                        state.partner[a] = Some(b);
                        state.partner[b] = Some(a);
                        state.remove_lines_around(a);
                        state.remove_lines_around(b);
                    }
                }
                Step::Line(a, b) if state.is_free((a, b)) => {
                    if b == a + 1 {
                        state.line_after[a] ^= true;
                    } else {
                        state.line_below[a] ^= true;
                    }
                }
                Step::Line(..) => return None,
            }
        }
        if !state.completed {
            state.completed = state.count_dominoes().iter().all(|&count| count > 0);
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        for (i, step) in mv.0.iter().enumerate() {
            if i > 0 {
                out.push(';');
            }
            let _ = match *step {
                Step::Solve => write!(out, "S"),
                Step::Domino(a, b) => write!(out, "D{a},{b}"),
                Step::Line(a, b) => write!(out, "E{a},{b}"),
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
            let border = drawing::border(tilesize);
            squares
                .saturating_mul(tilesize)
                .saturating_add(border.saturating_mul(2))
        };
        (
            pixels(params.n.saturating_add(2)),
            pixels(params.n.saturating_add(1)),
        )
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(state.numbers.len())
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

    fn flash_length(old: &State, new: &State, _dir: i32, ui: &mut Ui) -> f32 {
        if !old.completed && new.completed && !old.used_solve && !new.used_solve {
            ui.highlights = [None; 2];
            FLASH_TIME
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        ui.cursor_visible.then(|| ds.cursor_rect(ui.cursor))
    }
}

/// What [`solve`] found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Solution {
    /// Whether there is one solution.
    pub outcome: Outcome,
    /// The hardest rules it needed.
    #[doc(alias = "max_diff_used")]
    pub difficulty: Difficulty,
    /// The dominoes that were found, and lines where none can be.
    pub solution: Move,
}

/// Solves a puzzle from its numbers, with the rules of a difficulty.
///
/// The log gets the text of C's `dominosasolver -v`.
#[must_use]
pub fn solve(state: &State, difficulty: Difficulty, log: &mut SolverLog) -> Solution {
    let places = Places::new(state.w, state.h);
    let mut solver = Solver::new(&places, &state.numbers, log);
    let (outcome, difficulty) = solver.run(difficulty);
    Solution {
        outcome,
        difficulty,
        solution: Move(solver.steps()),
    }
}

/// Reads one number of a description, a digit or more in brackets, and returns
/// what follows.
fn scan_number(desc: &[u8]) -> Result<(i32, &[u8]), &'static str> {
    match desc {
        [] => Err("Game description is too short"),
        [digit @ b'0'..=b'9', rest @ ..] => Ok((i32::from(digit - b'0'), rest)),
        [b'[', number @ ..] => skip_digits(number)
            .strip_prefix(b"]")
            .map(|rest| (atoi(number), rest))
            .ok_or("Missing ']' in game description"),
        _ => Err("Invalid syntax in game description"),
    }
}

/// Reads one step of a move and returns what follows.
fn scan_step(text: &[u8]) -> Option<(Step, &[u8])> {
    let (&kind, rest) = text.split_first()?;
    if kind == b'S' {
        return Some((Step::Solve, rest));
    }
    let (a, rest) = scan_int(rest)?;
    let (b, rest) = scan_int(rest.strip_prefix(b",")?)?;
    let (a, b) = (usize::try_from(a).ok()?, usize::try_from(b).ok()?);
    match kind {
        b'D' => Some((Step::Domino(a, b), rest)),
        b'E' => Some((Step::Line(a, b), rest)),
        _ => None,
    }
}

/// The two squares on both sides of the edge of a square that is nearest to a
/// point, given twice the point's distance from the middle.
fn squares_at_side(state: &State, square: usize, (dx, dy): (i32, i32)) -> Option<(usize, usize)> {
    let (x, y) = (square % state.w, square / state.w);
    match dx.abs().cmp(&dy.abs()) {
        Ordering::Equal => None,
        Ordering::Greater if dx < 0 => (x > 0).then(|| (square - 1, square)),
        Ordering::Greater => (x + 1 < state.w).then_some((square, square + 1)),
        Ordering::Less if dy < 0 => (y > 0).then(|| (square - state.w, square)),
        Ordering::Less => (y + 1 < state.h).then_some((square, square + state.w)),
    }
}

/// The width and height of a square as text.
const TEXT_SQUARE: (usize, usize) = (4, 2);

/// Draws the board with characters.
#[doc(alias("game_text_format", "draw_domino"))]
fn format_board(state: &State) -> String {
    let (cell_w, cell_h) = TEXT_SQUARE;
    let line = cell_w * state.w + 2;
    let mut board = vec![b' '; line * (cell_h * state.h + 1)];
    for (square, &number) in state.numbers.iter().enumerate() {
        let (x, y) = (square % state.w, square / state.w);
        let corner = y * cell_h * line + x * cell_w;
        let middle = corner + line + cell_w / 2;
        let digit = |number: usize| b'0' + (number % 10) as u8;
        if number < 100 {
            board[middle] = digit(number);
            if number >= 10 {
                board[middle - 1] = digit(number / 10);
            }
        } else {
            board[middle + 1] = digit(number);
            board[middle] = digit(number / 10);
            board[middle - 1] = digit(number / 100);
        }

        let sides = [
            (middle - cell_w / 2, b'|'),
            (middle + cell_w / 2, b'|'),
            (middle - line, b'-'),
            (middle + line, b'-'),
        ];
        for ((at, c), has_line) in sides.into_iter().zip(state.lines_around(square)) {
            if has_line {
                board[at] = c;
            }
        }

        if let Some(other) = state.partner[square].filter(|&other| other > square) {
            let (w, h) = if other == square + 1 {
                (2 * cell_w, cell_h)
            } else {
                (cell_w, 2 * cell_h)
            };
            let mut draw = |at: usize, c: u8| {
                if board[at] != b'+' {
                    board[at] = c;
                }
            };
            for at in [0, w, h * line, h * line + w] {
                draw(corner + at, b'+');
            }
            for x in 1..w {
                draw(corner + x, b'-');
                draw(corner + x + h * line, b'-');
            }
            for y in 1..h {
                draw(corner + y * line, b'|');
                draw(corner + y * line + w, b'|');
            }
        }
        if x + 1 == state.w {
            board[corner + line - x * cell_w - 1] = b'\n';
            board[corner + 2 * line - x * cell_w - 1] = b'\n';
        }
    }
    if let Some(last) = board.last_mut() {
        *last = b'\n';
    }
    board.into_iter().map(char::from).collect()
}
