//! Port of third_party/puzzles-c/keen.c (upstream 616da16).
//!
//! Keen: fill a grid with numbers from 1 up to its size, so that no two in a row or
//! column are the same. The grid is divided into blocks. Each has a clue in its first
//! square: what its numbers give when they are added, multiplied, subtracted or
//! divided.
//!
//! Click a square and type a number; 0 and Backspace clear it. With a right click the
//! same keys make pencil marks, and M puts all of them in every empty square. With the
//! keyboard, Enter changes between numbers and pencil marks, and Space clears.
//!
//! The solver can explain what it does (C's `keensolver -v`) through a [`SolverLog`],
//! which the game itself keeps quiet.
//!
//! Known C behaviour kept as is:
//! * a solved game stays solved, also when numbers change;
//! * a division with a remainder counts as 0, so it is right for a clue of 0;
//! * reading a description, a `y` for 25 squares joined in a row leaves out the line
//!   after them, which the `z` was meant to do. Generated puzzles have neither.
//!
//! Different from C:
//! * from 64 pixels a tile, the lines between squares are wider, digits don't touch
//!   clues, and pencil marks don't reach into the lines around them;
//! * clues and the lines around blocks have colours of their own (see [`Col`]);
//! * clues of 2^29 and more work. In C they get mixed up with the kind of the clue.

mod blocks;
mod drawing;
mod generator;
mod solver;

use std::fmt::Write as _;
use std::rc::Rc;

use blocks::Blocks;
use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::Drawing;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, KeyLabel, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::latin::{Digit, Outcome};
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

pub use drawing::DrawState;

const PREFERRED_TILE_SIZE: i32 = 48;
/// In seconds.
const FLASH_TIME: f32 = 0.4;
const BACKSPACE: char = '\u{8}';

puzzles_core::palette! {
    /// Keen's colours.
    pub enum Col {
        Background => Role(Background),
        /// The lines between squares of a block.
        Grid => Role(Grid),
        /// Numbers that the player put in.
        User => Role(UserEntry),
        /// The selected square, and all in some frames of the flash.
        Highlight => Specific("highlight"),
        /// Numbers that are there twice, and clues that aren't right.
        Error => Role(Error),
        Pencil => Role(Pencil),
        /// The clues of blocks. C draws them in `COL_GRID`.
        Clue => Role(Clue),
        /// The lines around blocks. C draws them in `COL_GRID`.
        Border => Role(Ink),
    }
}

/// How hard a puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// It takes which numbers fit into a block, not where.
    Easy,
    /// It takes where in a block numbers fit.
    Normal,
    /// It takes what blocks mean for the rest of a row or column, or sets of numbers.
    Hard,
    /// It takes the hardest rules for Latin squares.
    Extreme,
    /// It takes trying.
    Unreasonable,
}

impl Difficulty {
    const ALL: [Self; 5] = [
        Self::Easy,
        Self::Normal,
        Self::Hard,
        Self::Extreme,
        Self::Unreasonable,
    ];
    #[doc(alias = "keen_diffnames")]
    const NAMES: &'static [&'static str] = &["Easy", "Normal", "Hard", "Extreme", "Unreasonable"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The letter in parameter strings.
    #[doc(alias = "keen_diffchars")]
    const fn letter(self) -> char {
        match self {
            Self::Easy => 'e',
            Self::Normal => 'n',
            Self::Hard => 'h',
            Self::Extreme => 'x',
            Self::Unreasonable => 'u',
        }
    }

    /// The next easier one, if there is one.
    fn easier(self) -> Option<Self> {
        Self::ALL.into_iter().rfind(|&other| other < self)
    }
}

/// The size of the grid, how hard the puzzle is, and which clues it has.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Rows, columns and numbers, from 3 to 9.
    #[doc(alias = "w")]
    pub size: i32,
    /// `None` for an unknown letter, which isn't valid.
    #[doc(alias = "diff")]
    pub difficulty: Option<Difficulty>,
    /// All clues are products, and shown without a sign.
    pub multiplication_only: bool,
}

/// What stays the same during a game.
#[derive(Clone, Debug)]
struct Puzzle {
    blocks: Blocks,
    multiplication_only: bool,
}

/// The numbers, and what the player noted.
#[derive(Clone, Debug)]
pub struct State {
    puzzle: Rc<Puzzle>,
    /// The numbers, row by row, 0 for none.
    grid: Vec<Digit>,
    /// The pencil marks, as bits from 1 for a 1.
    #[doc(alias = "pencil")]
    pencils: Vec<u16>,
    /// The game was won at some time, or Solve was used. This stays.
    completed: bool,
    /// The player used Solve. This stays too.
    cheated: bool,
}

/// What is wrong in a grid.
#[derive(Clone, Debug)]
struct Errors {
    /// Whether nothing is, and every square is filled.
    is_solved: bool,
    /// The squares whose number is twice in a row or column.
    squares: Vec<bool>,
    /// The blocks that are filled, but don't fit their clue.
    blocks: Vec<bool>,
}

impl State {
    /// The index of a square, if it is in the grid.
    fn square(&self, (x, y): (i32, i32)) -> Option<usize> {
        let size = self.puzzle.blocks.size;
        let coord = |v: i32| usize::try_from(v).ok().filter(|&v| v < size);
        Some(coord(y)? * size + coord(x)?)
    }

    #[doc(alias = "check_errors")]
    fn find_errors(&self) -> Errors {
        let blocks = &self.puzzle.blocks;
        let size = blocks.size;
        let mut is_solved = true;
        let mut wrong = vec![false; size * size];
        for line in 0..size {
            for (first, step) in [(line * size, 1), (line, size)] {
                let squares = (0..size).map(|i| first + i * step);
                for digit in 1..=size as Digit {
                    let same = squares.clone().filter(|&s| self.grid[s] == digit);
                    let count = same.clone().count();
                    is_solved &= count == 1;
                    if count > 1 {
                        same.for_each(|square| wrong[square] = true);
                    }
                }
            }
        }
        let wrong_blocks = blocks.list.iter().map(|block| {
            let numbers: Vec<_> = block.squares.iter().map(|&s| self.grid[s]).collect();
            !numbers.contains(&0)
                && block
                    .clue
                    .is_some_and(|clue| clue.op.result(&numbers) != Some(clue.value))
        });
        let wrong_blocks: Vec<_> = wrong_blocks.collect();
        Errors {
            is_solved: is_solved && !wrong_blocks.contains(&true),
            squares: wrong,
            blocks: wrong_blocks,
        }
    }
}

/// Solves a puzzle with the rules of a difficulty. Returns how that ended, and the
/// numbers, row by row.
///
/// It doesn't look at what the player put in. A puzzle that can be solved with less
/// than `difficulty` may still count as needing it: to find how hard it is, try each
/// difficulty from the easiest. The log gets the text of C's `keensolver -v`, without
/// the result.
#[must_use]
pub fn solve(state: &State, difficulty: Difficulty, log: &mut SolverLog) -> (Outcome, Vec<Digit>) {
    solver::solve(&state.puzzle.blocks, difficulty, log)
}

/// The selected square.
#[derive(Clone, Copy, Debug)]
struct Highlight {
    /// Column and row.
    #[doc(alias("hx", "hy"))]
    at: (i32, i32),
    #[doc(alias = "hshow")]
    is_visible: bool,
    /// Keys make pencil marks.
    #[doc(alias = "hpencil")]
    is_pencil: bool,
    /// It was moved with the keyboard. Then it stays after a key.
    #[doc(alias = "hcursor")]
    is_cursor: bool,
}

/// The selected square, and the preference.
#[derive(Clone, Debug)]
pub struct Ui {
    highlight: Highlight,
    /// A square selected by mouse stays so after a pencil mark.
    #[doc(alias = "pencil_keep_highlight")]
    keeps_pencil_highlight: bool,
}

/// What the player does at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// Puts in a whole solution, row by row.
    Solve(Vec<Digit>),
    /// Puts in a number, or clears a square with its pencil marks.
    Place {
        /// The column.
        x: i32,
        /// The row.
        y: i32,
        /// 0 to clear.
        number: i32,
    },
    /// Adds a pencil mark, or takes it away.
    Pencil {
        /// The column.
        x: i32,
        /// The row.
        y: i32,
        /// 0 clears the square, as in [`Place`](Self::Place).
        number: i32,
    },
    /// Puts all pencil marks in all empty squares.
    PencilAll,
}

/// Reads three numbers with commas between them.
fn scan_numbers(text: &[u8]) -> Option<(i32, i32, i32)> {
    let (x, rest) = scan_int(text)?;
    let (y, rest) = scan_int(rest.strip_prefix(b",")?)?;
    let (number, _) = scan_int(rest.strip_prefix(b",")?)?;
    Some((x, y, number))
}

/// Reads the numbers of a whole solution.
fn parse_solution(size: usize, digits: &[u8]) -> Option<Vec<Digit>> {
    let numbers = digits.iter().map(|c| c.checked_sub(b'0'));
    let numbers = numbers.map(|number| number.filter(|h| (1..=size).contains(&usize::from(*h))));
    let numbers: Vec<_> = numbers.collect::<Option<_>>()?;
    (numbers.len() == size * size).then_some(numbers)
}

/// See the [module docs](self).
#[derive(Debug)]
pub struct Keen;

impl Game for Keen {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Keen";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;

    fn default_params() -> Params {
        Params {
            size: 6,
            difficulty: Some(Difficulty::Normal),
            multiplication_only: false,
        }
    }

    #[doc(alias = "keen_presets")]
    fn presets() -> PresetMenu<Params> {
        use Difficulty::{Easy, Extreme, Hard, Normal, Unreasonable};
        let mut menu = PresetMenu::new();
        for (size, difficulty, multiplication_only) in [
            (4, Easy, false),
            (5, Easy, false),
            (5, Easy, true),
            (6, Easy, false),
            (6, Normal, false),
            (6, Normal, true),
            (6, Hard, false),
            (6, Extreme, false),
            (6, Unreasonable, false),
            (9, Normal, false),
        ] {
            let suffix = if multiplication_only {
                ", multiplication only"
            } else {
                ""
            };
            menu.add_preset(
                format!("{size}x{size} {}{suffix}", difficulty.name()),
                Params {
                    size,
                    difficulty: Some(difficulty),
                    multiplication_only,
                },
            );
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let s = s.as_bytes();
        params.size = atoi(s);
        let mut rest = skip_digits(s);
        if let Some(after) = rest.strip_prefix(b"d") {
            let letter = after.first().map(|&c| char::from(c));
            let mut all = Difficulty::ALL.into_iter();
            params.difficulty = all.find(|d| Some(d.letter()) == letter);
            rest = after.get(1..).unwrap_or_default();
        }
        // Without an `m` it stays as it was.
        if rest.starts_with(b"m") {
            params.multiplication_only = true;
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = params.size.to_string();
        if full {
            if let Some(difficulty) = params.difficulty {
                let _ = write!(s, "d{}", difficulty.letter());
            }
            if params.multiplication_only {
                s.push('m');
            }
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        let difficulty = params.difficulty.unwrap_or(Difficulty::Easy);
        Some(vec![
            ConfigItem::string("Grid size", params.size.to_string()),
            ConfigItem::choices("Difficulty", Difficulty::NAMES, difficulty as usize),
            ConfigItem::boolean("Multiplication only", params.multiplication_only),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [size, difficulty, multiplication_only] = config
            && let Some(size) = size.as_str()
            && let Some(&difficulty) = difficulty.selected().and_then(|i| Difficulty::ALL.get(i))
            && let Some(multiplication_only) = multiplication_only.as_bool()
        {
            Ok(Params {
                size: atoi(size.as_bytes()),
                difficulty: Some(difficulty),
                multiplication_only,
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        Err(GameError::new(if !(3..=9).contains(&params.size) {
            "Grid size must be between 3 and 9"
        } else if params.difficulty.is_none() {
            "Unknown difficulty rating"
        } else {
            return Ok(());
        }))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let difficulty = params.difficulty.unwrap_or(Difficulty::Easy);
        let (blocks, solution) = generator::generate(
            params.size as usize,
            difficulty,
            params.multiplication_only,
            rng,
        );
        let mut aux = String::new();
        Self::encode_move(&Move::Solve(solution), &mut aux);
        NewDesc {
            desc: blocks.encode(),
            aux: Some(aux),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let blocks = Blocks::parse(params.size as usize, desc);
        blocks.map(drop).map_err(GameError::new)
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let size = params.size as usize;
        let blocks = Blocks::parse(size, desc).unwrap_or_else(|_| Blocks::single(size));
        State {
            puzzle: Rc::new(Puzzle {
                blocks,
                multiplication_only: params.multiplication_only,
            }),
            grid: vec![0; size * size],
            pencils: vec![0; size * size],
            completed: false,
            cheated: false,
        }
    }

    fn solve(original: &State, _current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        if let Some(aux) = aux {
            let digits = aux.as_bytes().strip_prefix(b"S");
            let solution =
                digits.and_then(|digits| parse_solution(original.puzzle.blocks.size, digits));
            // Only a changed save file has another.
            return solution
                .map(Move::Solve)
                .ok_or(GameError::new("Invalid solution in the saved game"));
        }
        let (outcome, solution) =
            solve(original, Difficulty::Unreasonable, &mut SolverLog::quiet());
        match outcome {
            Outcome::Impossible | Outcome::Unfinished => {
                Err(GameError::new("No solution exists for this puzzle"))
            }
            Outcome::Ambiguous => Err(GameError::new("Multiple solutions exist for this puzzle")),
            Outcome::Solved { .. } => Ok(Move::Solve(solution)),
        }
    }

    fn status(state: &State) -> GameStatus {
        if state.completed {
            GameStatus::Won
        } else {
            GameStatus::Ongoing
        }
    }

    fn new_ui(_state: Option<&State>) -> Ui {
        let has_cursor = env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false);
        Ui {
            highlight: Highlight {
                at: (0, 0),
                is_visible: has_cursor,
                is_pencil: false,
                is_cursor: has_cursor,
            },
            keeps_pencil_highlight: false,
        }
    }

    fn prefs(ui: &Ui) -> Vec<ConfigItem> {
        vec![ConfigItem {
            name: "Keep mouse highlight after changing a pencil mark",
            keyword: Some("pencil-keep-highlight"),
            value: ConfigValue::Bool(ui.keeps_pencil_highlight),
        }]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        if let [keeps] = config
            && let Some(keeps) = keeps.as_bool()
        {
            ui.keeps_pencil_highlight = keeps;
        }
    }

    fn request_keys(params: &Params) -> Vec<KeyLabel> {
        let numbers = (1..=params.size.clamp(0, 9)).filter_map(|n| char::from_digit(n as u32, 10));
        numbers
            .chain([BACKSPACE])
            .map(|key| KeyLabel {
                label: None,
                button: Button::key(key),
            })
            .collect()
    }

    fn changed_state(ui: &mut Ui, _old: &State, new: &State) {
        // The selected square may just have got a number, by an undo.
        let highlight = &mut ui.highlight;
        let is_filled = new.square(highlight.at).is_some_and(|at| new.grid[at] > 0);
        if highlight.is_pencil && !highlight.is_cursor && is_filled {
            highlight.is_visible = false;
        }
    }

    fn current_key_label(ui: &Ui, _state: &State, button: Button) -> Option<&'static str> {
        (ui.highlight.is_visible && button == Button::cursor(CursorKey::Select)).then_some(
            if ui.highlight.is_pencil {
                "Ink"
            } else {
                "Pencil"
            },
        )
    }

    fn interpret_move(
        state: &State,
        ui: &mut Ui,
        ds: &DrawState,
        x: i32,
        y: i32,
        button: Button,
    ) -> MoveResult<Move> {
        let highlight = &mut ui.highlight;
        let size = state.puzzle.blocks.size as i32;
        match button.kind {
            ButtonKind::Mouse(
                button @ (MouseButton::Left | MouseButton::Right),
                MouseAction::Press,
            ) => {
                let at = (ds.square(x), ds.square(y));
                let is_pencil = button == MouseButton::Right;
                let Some(square) = state.square(at) else {
                    if is_pencil {
                        return MoveResult::Unused;
                    }
                    highlight.is_visible = false;
                    return MoveResult::UiUpdate;
                };
                highlight.is_cursor = false;
                let is_selected = highlight.is_visible && highlight.at == at;
                // No pencil marks where a number is.
                let is_filled = is_pencil && state.grid[square] > 0;
                if is_filled || (is_selected && highlight.is_pencil == is_pencil) {
                    highlight.is_visible = false;
                } else {
                    highlight.at = at;
                    highlight.is_pencil = is_pencil;
                    highlight.is_visible = true;
                }
                MoveResult::UiUpdate
            }
            ButtonKind::Cursor(CursorKey::Select) if highlight.is_visible => {
                highlight.is_pencil = !highlight.is_pencil;
                highlight.is_cursor = true;
                MoveResult::UiUpdate
            }
            ButtonKind::Cursor(
                key @ (CursorKey::Up | CursorKey::Down | CursorKey::Left | CursorKey::Right),
            ) => {
                highlight.is_cursor = true;
                let (x, y) = &mut highlight.at;
                let visible = Some(&mut highlight.is_visible);
                move_cursor(Button::cursor(key), x, y, size, size, false, visible)
            }
            ButtonKind::Key('m' | 'M') => MoveResult::Move(Move::PencilAll),
            kind if highlight.is_visible => {
                let number = match kind {
                    ButtonKind::Cursor(CursorKey::Select2) | ButtonKind::Key(BACKSPACE) => Some(0),
                    ButtonKind::Key(c) => c.to_digit(10).map(|n| n as i32),
                    _ => None,
                };
                match number.filter(|&number| number <= size) {
                    Some(number) => ui.enter(state, number),
                    None => MoveResult::Unused,
                }
            }
            _ => MoveResult::Unused,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        let size = from.puzzle.blocks.size;
        let square = |x, y, number: i32| {
            let square = from.square((x, y))?;
            let number = Digit::try_from(number).ok()?;
            (usize::from(number) <= size).then_some((square, number))
        };
        match *mv {
            Move::Solve(ref numbers) => {
                let is_number = |&number: &Digit| (1..=size).contains(&usize::from(number));
                if numbers.len() != size * size || !numbers.iter().all(is_number) {
                    return None;
                }
                state.grid.clone_from(numbers);
                state.pencils.fill(0);
                state.completed = true;
                state.cheated = true;
            }
            Move::Pencil { x, y, number } if number != 0 => {
                let (square, number) = square(x, y, number)?;
                state.pencils[square] ^= 1 << number;
            }
            Move::Place { x, y, number } | Move::Pencil { x, y, number } => {
                let (square, number) = square(x, y, number)?;
                state.grid[square] = number;
                state.pencils[square] = 0;
                state.completed = state.completed || state.find_errors().is_solved;
            }
            Move::PencilAll => {
                for (pencils, &number) in state.pencils.iter_mut().zip(&state.grid) {
                    if number == 0 {
                        *pencils = (1 << (size + 1)) - 2;
                    }
                }
            }
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        let _ = match mv {
            Move::Solve(numbers) => {
                out.push('S');
                out.extend(numbers.iter().map(|&number| char::from(b'0' + number)));
                Ok(())
            }
            Move::Place { x, y, number } => write!(out, "R{x},{y},{number}"),
            Move::Pencil { x, y, number } => write!(out, "P{x},{y},{number}"),
            Move::PencilAll => write!(out, "M"),
        };
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        let (&kind, rest) = text.as_bytes().split_first().ok_or(MoveParseError)?;
        // More after a move is ignored, but not after a solution.
        let mv = match kind {
            b'S' => parse_solution(state.puzzle.blocks.size, rest).map(Move::Solve),
            b'R' => scan_numbers(rest).map(|(x, y, number)| Move::Place { x, y, number }),
            b'P' => scan_numbers(rest).map(|(x, y, number)| Move::Pencil { x, y, number }),
            b'M' => Some(Move::PencilAll),
            _ => None,
        };
        mv.ok_or(MoveParseError)
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let border = drawing::border(tilesize).saturating_mul(2);
        let size = params.size.saturating_mul(tilesize).saturating_add(border);
        (size, size)
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(state.puzzle.blocks.size)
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
        // In the first and the last third.
        let is_flash = flash_time > 0.0
            && (flash_time <= FLASH_TIME / 3.0 || flash_time >= FLASH_TIME * 2.0 / 3.0);
        drawing::redraw(dr, ds, state, ui.highlight, is_flash);
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if !old.completed && new.completed && !old.cheated && !new.cheated {
            FLASH_TIME
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        let (x, y) = ui.highlight.at;
        ui.highlight.is_visible.then(|| Rect {
            x: ds.inner(x),
            y: ds.inner(y),
            w: ds.inner_size(),
            h: ds.inner_size(),
        })
    }
}

impl Ui {
    /// Types a number, or 0 to clear, into the selected square.
    fn enter(&mut self, state: &State, number: i32) -> MoveResult<Move> {
        let highlight = &mut self.highlight;
        let (x, y) = highlight.at;
        let Some(square) = state.square((x, y)) else {
            return MoveResult::Unused;
        };
        let current = i32::from(state.grid[square]);
        if highlight.is_pencil && current > 0 {
            return MoveResult::Unused;
        }
        let is_pencil = highlight.is_pencil && number > 0;
        if !is_pencil && current == number && state.pencils[square] == 0 {
            // Nothing changes, but a mouse click is over.
            if highlight.is_cursor {
                return MoveResult::Unused;
            }
            highlight.is_visible = false;
            return MoveResult::UiUpdate;
        }
        let stays = highlight.is_pencil && self.keeps_pencil_highlight;
        if !highlight.is_cursor && !stays {
            highlight.is_visible = false;
        }
        MoveResult::Move(if is_pencil {
            Move::Pencil { x, y, number }
        } else {
            Move::Place { x, y, number }
        })
    }
}
