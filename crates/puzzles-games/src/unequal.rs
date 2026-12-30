//! Port of third_party/puzzles-c/unequal.c (upstream 616da16).
//!
//! Unequal: fill a grid with numbers from 1 up to its size, so that each is once in
//! every row and column. The signs between squares say which of two numbers is
//! greater. In Adjacent mode there are bars instead, wherever two numbers are one
//! apart, and nowhere else.
//!
//! Click a square and type a number; 0 and Backspace clear it. With a right click the
//! same keys make pencil marks. A click on a sign or bar marks it as done. M puts all
//! pencil marks in every square, and H fills in what is easy to find, with the pencil
//! marks that are left. With the keyboard, Enter changes between numbers and pencil
//! marks, and Shift or Ctrl with an arrow key marks the sign or bar on that side. From
//! size 10 the numbers are 0 to 9 and then letters.
//!
//! The solver can explain what it does (C's `unequalsolver`) through a [`SolverLog`],
//! which the game itself keeps quiet.
//!
//! Known C behaviour kept as is:
//! * any move takes back that the game was solved, unless it changes a number and the
//!   grid is still right;
//! * mistakes are only looked for when a number changes, so those in a typed-in
//!   puzzle don't show at first;
//! * a move that isn't made by a click or a key, as in a save file, can change given
//!   numbers;
//! * from size 10, letters are numbers first, so that H and M can type one;
//! * Solve takes the first solution if there are several;
//! * the generator looks at the wrong square to see how many numbers are possible,
//!   and the solver leaves out bars along the last row and column in its final check.
//!
//! Different from C:
//! * above 32 pixels a tile, lines and signs are wider;
//! * bars have a colour of their own (see [`Col`]).

mod drawing;
mod generator;
mod solver;

use std::fmt::Write as _;

use bitflags::bitflags;
use puzzles_core::button::{Button, ButtonKind, CursorKey, Modifiers, MouseAction, MouseButton};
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

const PREFERRED_TILE_SIZE: i32 = 32;
/// In seconds.
const FLASH_TIME: f32 = 0.4;
const BACKSPACE: char = '\u{8}';

puzzles_core::palette! {
    /// Unequal's colours.
    pub enum Col {
        Background => Role(Background),
        /// The outlines of squares.
        Grid => Role(Grid),
        /// Given numbers, and signs.
        #[doc(alias = "COL_TEXT")]
        Clue => Role(Clue),
        /// Numbers that the player put in.
        #[doc(alias = "COL_GUESS")]
        User => Role(UserEntry),
        /// Numbers that are there twice, and signs and bars that aren't right.
        Error => Role(Error),
        Pencil => Role(Pencil),
        /// The selected square, and all in some frames of the flash.
        Highlight => Specific("highlight"),
        /// Signs and bars marked as done.
        #[doc(alias("COL_SPENT", "COL_LOWLIGHT"))]
        Done => Specific("done"),
        /// Bars between numbers that are one apart. C draws them in `COL_GRID`.
        Bar => Specific("bar"),
    }
}

/// What the clues between squares mean.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mode {
    /// Signs say which number is greater.
    Unequal,
    /// Bars are between numbers that are one apart.
    Adjacent,
}

impl Mode {
    const ALL: [Self; 2] = [Self::Unequal, Self::Adjacent];
    const NAMES: &'static [&'static str] = &["Unequal", "Adjacent"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }
}

/// How hard a puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// The rules for rows and columns are enough.
    Trivial,
    /// It takes the signs or bars.
    Easy,
    /// It takes sets of numbers.
    Tricky,
    /// It takes the hardest rules for Latin squares.
    Extreme,
    /// It takes trying.
    Recursive,
}

impl Difficulty {
    const ALL: [Self; 5] = [
        Self::Trivial,
        Self::Easy,
        Self::Tricky,
        Self::Extreme,
        Self::Recursive,
    ];
    #[doc(alias = "unequal_diffnames")]
    const NAMES: &'static [&'static str] = &["Trivial", "Easy", "Tricky", "Extreme", "Recursive"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The letter in parameter strings.
    #[doc(alias = "unequal_diffchars")]
    const fn letter(self) -> char {
        match self {
            Self::Trivial => 't',
            Self::Easy => 'e',
            Self::Tricky => 'k',
            Self::Extreme => 'x',
            Self::Recursive => 'r',
        }
    }

    /// The next easier one, if there is one.
    fn easier(self) -> Option<Self> {
        Self::ALL.into_iter().rfind(|&other| other < self)
    }
}

/// The size of the grid, what its clues mean, and how hard the puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Rows, columns and numbers, from 3 to 32.
    #[doc(alias = "order")]
    pub size: i32,
    /// What the clues between squares mean.
    pub mode: Mode,
    /// `None` for an unknown letter, which isn't valid.
    #[doc(alias = "diff")]
    pub difficulty: Option<Difficulty>,
}

/// A side of a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Up,
    Right,
    Down,
    Left,
}

bitflags! {
    /// Some sides of a square.
    #[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
    pub struct Sides: u8 {
        /// Towards the row above.
        const UP = 1;
        /// Towards the next column.
        const RIGHT = 2;
        /// Towards the row below.
        const DOWN = 4;
        /// Towards the column before.
        const LEFT = 8;
    }
}

impl Side {
    #[doc(alias = "adjthan")]
    const ALL: [Self; 4] = [Self::Up, Self::Right, Self::Down, Self::Left];

    const fn flag(self) -> Sides {
        match self {
            Self::Up => Sides::UP,
            Self::Right => Sides::RIGHT,
            Self::Down => Sides::DOWN,
            Self::Left => Sides::LEFT,
        }
    }

    const fn opposite(self) -> Self {
        match self {
            Self::Up => Self::Down,
            Self::Right => Self::Left,
            Self::Down => Self::Up,
            Self::Left => Self::Right,
        }
    }
}

impl Sides {
    const fn has(self, side: Side) -> bool {
        self.contains(side.flag())
    }
}

/// The square on a side of another, if that isn't outside the grid.
fn neighbour(size: usize, (x, y): (usize, usize), side: Side) -> Option<(usize, usize)> {
    let (x, y) = match side {
        Side::Up => (x, y.checked_sub(1)?),
        Side::Right => (x + 1, y),
        Side::Down => (x, y + 1),
        Side::Left => (x.checked_sub(1)?, y),
    };
    (x < size && y < size).then_some((x, y))
}

/// The character for a number, which is 0 to 9 and then letters from size 10.
#[doc(alias = "n2c")]
fn number_char(size: usize, digit: Digit) -> char {
    let digit = u32::from(digit);
    if digit == 0 {
        return ' ';
    }
    let value = if size < 10 { digit } else { digit - 1 };
    let c = char::from_digit(value, 36).unwrap_or('?');
    c.to_ascii_uppercase()
}

/// The number for a character, 0 to clear a square.
#[doc(alias = "c2n")]
fn char_number(size: usize, c: char) -> Option<i32> {
    if matches!(c, ' ' | BACKSPACE) {
        return Some(0);
    }
    if size < 10 {
        c.to_digit(10).map(|n| n as i32)
    } else {
        c.to_digit(36).map(|n| n as i32 + 1)
    }
}

/// A square of the grid.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Square {
    /// 0 for none.
    #[doc(alias = "nums")]
    digit: Digit,
    /// The pencil marks, as bits from 0 for a 1. They can also be on a square with a
    /// number, and don't show then.
    #[doc(alias = "hints")]
    pencils: u32,
    #[doc(alias = "F_IMMUTABLE")]
    is_given: bool,
    /// The signs that point away from the square, or the bars.
    #[doc(alias = "F_ADJ_UP")]
    clues: Sides,
    /// Those that the player marked as done.
    #[doc(alias = "F_SPENT_UP")]
    done: Sides,
    /// The number is twice in its row or column.
    #[doc(alias = "F_ERROR")]
    is_error: bool,
    /// Where the number doesn't go with a sign or bar, or needs a bar.
    #[doc(alias = "F_ERROR_UP")]
    wrong: Sides,
}

/// The numbers, and what the player noted.
#[derive(Clone, Debug)]
pub struct State {
    size: usize,
    mode: Mode,
    /// Row by row.
    squares: Vec<Square>,
    /// The last move solved the puzzle, also if it was Solve.
    completed: bool,
    /// The last move was Solve.
    cheated: bool,
}

/// Reads the puzzle from a description.
#[doc(alias = "load_game")]
fn parse_desc(size: usize, mode: Mode, desc: &str) -> Result<Vec<Square>, &'static str> {
    let area = size * size;
    let mut squares = vec![Square::default(); area];
    let mut rest = desc.as_bytes();
    let mut at = 0_usize;
    while !rest.is_empty() {
        while let [c @ b'a'..=b'z', after @ ..] = rest {
            at = at.saturating_add(usize::from(c - b'a') + 1);
            rest = after;
        }
        let square = squares.get_mut(at).ok_or("Too much data to fill grid")?;
        if !rest.first().is_some_and(u8::is_ascii_digit) {
            return Err("Expecting number in game description");
        }
        let digit = usize::try_from(atoi(rest)).ok().filter(|&n| n <= size);
        square.digit = digit.ok_or("Out-of-range number in game description")? as Digit;
        square.is_given = square.digit > 0;
        rest = skip_digits(rest);
        while let [c @ (b'U' | b'R' | b'D' | b'L'), after @ ..] = rest {
            square.clues |= match c {
                b'U' => Sides::UP,
                b'R' => Sides::RIGHT,
                b'D' => Sides::DOWN,
                _ => Sides::LEFT,
            };
            rest = after;
        }
        at += 1;
        match rest.strip_prefix(b",") {
            Some(after) => rest = after,
            None if at < area => return Err("Missing separator"),
            None => {}
        }
    }
    if at < area {
        return Err("Not enough data to fill grid");
    }

    for (at, square) in squares.iter().enumerate() {
        for side in Side::ALL.into_iter().filter(|&s| square.clues.has(s)) {
            let (x, y) =
                neighbour(size, (at % size, at / size), side).ok_or("Flags go off grid")?;
            let is_facing = squares[y * size + x].clues.has(side.opposite());
            // Bars are in both squares, signs only in the greater.
            if is_facing != (mode == Mode::Adjacent) {
                return Err("Flags contradicting each other");
            }
        }
    }
    Ok(squares)
}

impl State {
    /// The index of a square, if it is in the grid.
    fn square_index(&self, (x, y): (i32, i32)) -> Option<usize> {
        let coord = |v: i32| usize::try_from(v).ok().filter(|&v| v < self.size);
        Some(coord(y)? * self.size + coord(x)?)
    }

    /// The square with a sign or bar on a side of one: that itself, if both have it.
    fn clue_at(&self, at: (i32, i32), side: Side) -> Option<Move> {
        let index = self.square_index(at)?;
        if self.squares[index].clues.has(side) {
            return Some(Move::done(at, side));
        }
        let (x, y) = neighbour(self.size, (index % self.size, index / self.size), side)?;
        let facing = side.opposite();
        self.squares[y * self.size + x]
            .clues
            .has(facing)
            .then(|| Move::done((x as i32, y as i32), facing))
    }

    /// The sign or bar that an arrow key marks. A bar belongs to the square to its left
    /// or above.
    fn clue_from(&self, at: (i32, i32), side: Side) -> Option<Move> {
        let (dx, dy) = match side {
            Side::Up => (0, -1),
            Side::Left => (-1, 0),
            Side::Right | Side::Down => return self.clue_at(at, side),
        };
        match self.mode {
            Mode::Unequal => self.clue_at(at, side),
            Mode::Adjacent => self.clue_at((at.0 + dx, at.1 + dy), side.opposite()),
        }
    }

    /// Marks what is wrong. Returns whether nothing is, and every square is filled.
    #[doc(alias("check_complete", "check_num_error", "check_num_adj"))]
    fn check(&mut self) -> bool {
        let size = self.size;
        let digits: Vec<_> = self.squares.iter().map(|square| square.digit).collect();
        let mut is_solved = true;
        for (at, square) in self.squares.iter_mut().enumerate() {
            let digit = square.digit;
            square.is_error = false;
            square.wrong = Sides::empty();
            if digit == 0 {
                is_solved = false;
                continue;
            }
            let (x, y) = (at % size, at / size);
            let row = (0..size).map(|x| y * size + x);
            let mut others = row.chain((0..size).map(|y| y * size + x));
            square.is_error = others.any(|other| other != at && digits[other] == digit);
            for side in Side::ALL {
                let next = neighbour(size, (x, y), side).map(|(x, y)| digits[y * size + x]);
                let Some(next) = next.filter(|&next| next > 0) else {
                    continue;
                };
                let has_clue = square.clues.has(side);
                let is_right = match self.mode {
                    Mode::Unequal => !has_clue || digit > next,
                    Mode::Adjacent => has_clue == (digit.abs_diff(next) == 1),
                };
                if !is_right {
                    square.wrong |= side.flag();
                }
            }
            is_solved &= !square.is_error && square.wrong.is_empty();
        }
        is_solved
    }

    /// Solves with some of the numbers.
    fn solve_from(
        &self,
        has_digit: impl Fn(&Square) -> bool,
        difficulty: Difficulty,
        log: &mut SolverLog,
    ) -> solver::Solution {
        let clues: Vec<_> = self.squares.iter().map(|square| square.clues).collect();
        let digits = self.squares.iter();
        let digits = digits.map(|s| if has_digit(s) { s.digit } else { 0 });
        solver::solve(self.mode, &clues, digits.collect(), difficulty, log)
    }
}

/// Solves a puzzle with the rules of a difficulty. Returns how that ended, and the
/// numbers, row by row.
///
/// It doesn't look at what the player put in. The log gets the text of C's
/// `unequalsolver`, without the grids and the result.
#[must_use]
pub fn solve(state: &State, difficulty: Difficulty, log: &mut SolverLog) -> (Outcome, Vec<Digit>) {
    let solution = state.solve_from(|square| square.is_given, difficulty, log);
    (solution.outcome, solution.digits)
}

/// The selected square, and the preference.
#[derive(Clone, Debug)]
pub struct Ui {
    highlight: Highlight,
    /// The selected square was moved with the keyboard. Then it stays after a key.
    #[doc(alias = "hcursor")]
    is_cursor: bool,
    /// A square selected by mouse stays so after a pencil mark.
    #[doc(alias = "pencil_keep_highlight")]
    keeps_pencil_highlight: bool,
}

/// The selected square.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Highlight {
    /// Column and row.
    #[doc(alias("hx", "hy"))]
    at: (i32, i32),
    #[doc(alias = "hshow")]
    is_visible: bool,
    /// Keys make pencil marks.
    #[doc(alias = "hpencil")]
    is_pencil: bool,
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
    /// Puts all pencil marks in all squares.
    PencilAll,
    /// Fills in what is easy to find, and the pencil marks that are left.
    Hint,
    /// Marks signs or bars as done, or takes that back.
    Done {
        /// The column.
        x: i32,
        /// The row.
        y: i32,
        /// The sides of the square.
        sides: Sides,
    },
}

/// How far the bits of [`Sides`] are shifted in a move for a sign or bar.
#[doc(alias("F_SPENT_UP", "ADJ_TO_SPENT"))]
const DONE_SHIFT: u32 = 10;

impl Move {
    const fn done((x, y): (i32, i32), side: Side) -> Self {
        let sides = side.flag();
        Self::Done { x, y, sides }
    }
}

/// Reads three numbers with commas between them.
fn scan_numbers(text: &[u8]) -> Option<(i32, i32, i32)> {
    let (x, rest) = scan_int(text)?;
    let (y, rest) = scan_int(rest.strip_prefix(b",")?)?;
    let (n, _) = scan_int(rest.strip_prefix(b",")?)?;
    Some((x, y, n))
}

/// Reads the numbers of a whole solution.
fn parse_solution(size: usize, text: &[u8]) -> Option<Vec<Digit>> {
    let digits = text.iter().map(|&c| {
        let number = char_number(size, char::from(c))?;
        let number = Digit::try_from(number).ok()?;
        (1..=size).contains(&usize::from(number)).then_some(number)
    });
    let digits: Vec<_> = digits.collect::<Option<_>>()?;
    (digits.len() == size * size).then_some(digits)
}

/// See the [module docs](self).
#[derive(Debug)]
pub struct Unequal;

impl Game for Unequal {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Unequal";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            size: 4,
            mode: Mode::Unequal,
            difficulty: Some(Difficulty::Easy),
        }
    }

    #[doc(alias = "unequal_presets")]
    fn presets() -> PresetMenu<Params> {
        use Difficulty::{Easy, Extreme, Tricky};
        use Mode::{Adjacent, Unequal};
        let mut menu = PresetMenu::new();
        for (size, difficulty, mode) in [
            (4, Easy, Unequal),
            (5, Easy, Unequal),
            (5, Tricky, Unequal),
            (5, Tricky, Adjacent),
            (5, Extreme, Unequal),
            (6, Easy, Unequal),
            (6, Tricky, Unequal),
            (6, Tricky, Adjacent),
            (6, Extreme, Unequal),
            (7, Tricky, Unequal),
            (7, Tricky, Adjacent),
            (7, Extreme, Unequal),
        ] {
            menu.add_preset(
                format!("{}: {size}x{size} {}", mode.name(), difficulty.name()),
                Params {
                    size,
                    mode,
                    difficulty: Some(difficulty),
                },
            );
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let s = s.as_bytes();
        params.size = atoi(s);
        let mut rest = skip_digits(s);
        params.mode = Mode::Unequal;
        if let Some(after) = rest.strip_prefix(b"a") {
            params.mode = Mode::Adjacent;
            rest = after;
        }
        if let Some(rest) = rest.strip_prefix(b"d") {
            let letter = rest.first().map(|&c| char::from(c));
            let mut all = Difficulty::ALL.into_iter();
            params.difficulty = all.find(|d| Some(d.letter()) == letter);
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = params.size.to_string();
        if params.mode == Mode::Adjacent {
            s.push('a');
        }
        if full && let Some(difficulty) = params.difficulty {
            let _ = write!(s, "d{}", difficulty.letter());
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        let difficulty = params.difficulty.unwrap_or(Difficulty::Trivial);
        Some(vec![
            ConfigItem::choices("Mode", Mode::NAMES, params.mode as usize),
            ConfigItem::string("Size (s*s)", params.size.to_string()),
            ConfigItem::choices("Difficulty", Difficulty::NAMES, difficulty as usize),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [mode, size, difficulty] = config
            && let Some(&mode) = mode.selected().and_then(|i| Mode::ALL.get(i))
            && let Some(size) = size.as_str()
            && let Some(&difficulty) = difficulty.selected().and_then(|i| Difficulty::ALL.get(i))
        {
            Ok(Params {
                size: atoi(size.as_bytes()),
                mode,
                difficulty: Some(difficulty),
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        let is_small = params.size < 5 && params.mode == Mode::Adjacent;
        Err(GameError::new(if !(3..=32).contains(&params.size) {
            "Order must be between 3 and 32"
        } else if params.difficulty.is_none() {
            "Unknown difficulty rating"
        } else if is_small && params.difficulty >= Some(Difficulty::Tricky) {
            "Order must be at least 5 for Adjacent puzzles of this difficulty."
        } else {
            return Ok(());
        }))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let difficulty = params.difficulty.unwrap_or(Difficulty::Easy);
        let puzzle = generator::generate(params.size as usize, params.mode, difficulty, rng);
        let mut desc = String::new();
        for (digit, clues) in puzzle.given.iter().zip(&puzzle.clues) {
            let _ = write!(desc, "{digit}");
            let letters = Side::ALL.into_iter().zip(['U', 'R', 'D', 'L']);
            desc.extend(letters.filter(|&(side, _)| clues.has(side)).map(|(_, c)| c));
            desc.push(',');
        }
        let mut aux = String::new();
        Self::encode_move(&Move::Solve(puzzle.solution), &mut aux);
        NewDesc {
            desc,
            aux: Some(aux),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let squares = parse_desc(params.size as usize, params.mode, desc);
        squares.map(drop).map_err(GameError::new)
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let size = params.size as usize;
        State {
            size,
            mode: params.mode,
            squares: parse_desc(size, params.mode, desc)
                .unwrap_or_else(|_| vec![Square::default(); size * size]),
            completed: false,
            cheated: false,
        }
    }

    fn solve(original: &State, _current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        if let Some(aux) = aux {
            let digits = aux.as_bytes().strip_prefix(b"S");
            let solution = digits.and_then(|digits| parse_solution(original.size, digits));
            // Only a changed save file has another.
            return solution
                .map(Move::Solve)
                .ok_or(GameError::new("Invalid solution in the saved game"));
        }
        let (outcome, digits) = solve(original, Difficulty::Recursive, &mut SolverLog::quiet());
        match outcome {
            Outcome::Solved { .. } | Outcome::Ambiguous => Ok(Move::Solve(digits)),
            Outcome::Impossible | Outcome::Unfinished => {
                Err(GameError::new("Solve operation failed"))
            }
        }
    }

    fn text_format(state: &State) -> Option<String> {
        let size = state.size;
        // What is between a square and the next, to the right or below.
        let between = |at: usize, side: Side, [bar, greater, lesser]: [char; 3]| {
            let next = neighbour(size, (at % size, at / size), side);
            let next = next.map(|(x, y)| state.squares[y * size + x].clues);
            let has_clue = state.squares[at].clues.has(side);
            match state.mode {
                Mode::Adjacent if has_clue => bar,
                Mode::Unequal if has_clue => greater,
                Mode::Unequal if next.is_some_and(|next| next.has(side.opposite())) => lesser,
                _ => ' ',
            }
        };
        let mut text = String::new();
        for y in 0..size {
            let row = y * size..(y + 1) * size;
            for at in row.clone() {
                let digit = state.squares[at].digit;
                text.push(if digit == 0 {
                    '.'
                } else {
                    number_char(size, digit)
                });
                if at + 1 < row.end {
                    text.push(between(at, Side::Right, ['|', '>', '<']));
                }
            }
            text.push('\n');
            if y + 1 < size {
                for at in row.clone() {
                    text.push(between(at, Side::Down, ['-', 'v', '^']));
                    if at + 1 < row.end {
                        text.push(' ');
                    }
                }
                text.push('\n');
            }
        }
        Some(text)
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
                is_visible: has_cursor,
                ..Highlight::default()
            },
            is_cursor: has_cursor,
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
        let first = u32::from(params.size <= 9);
        let numbers = (0..params.size.clamp(0, 32) as u32).filter_map(|n| {
            // Small letters, unlike in the grid.
            char::from_digit(n + first, 36)
        });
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
        let at = new.square_index(ui.highlight.at);
        let is_filled = at.is_some_and(|at| new.squares[at].digit > 0);
        if ui.highlight.is_pencil && !ui.is_cursor && is_filled {
            ui.highlight.is_visible = false;
        }
    }

    fn current_key_label(ui: &Ui, _state: &State, button: Button) -> Option<&'static str> {
        let is_select = [CursorKey::Select, CursorKey::Select2].map(Button::cursor);
        (ui.highlight.is_visible && is_select.contains(&button)).then_some(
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
        match button.kind {
            ButtonKind::Mouse(button, MouseAction::Press) => ui.click(state, ds, (x, y), button),
            ButtonKind::Cursor(
                key @ (CursorKey::Up | CursorKey::Down | CursorKey::Left | CursorKey::Right),
            ) => {
                ui.is_cursor = true;
                if button.mods.intersects(Modifiers::SHIFT | Modifiers::CTRL) {
                    ui.highlight.is_visible = true;
                    let side = match key {
                        CursorKey::Up => Side::Up,
                        CursorKey::Right => Side::Right,
                        CursorKey::Down => Side::Down,
                        _ => Side::Left,
                    };
                    return match state.clue_from(ui.highlight.at, side) {
                        Some(mv) => MoveResult::Move(mv),
                        None => MoveResult::UiUpdate,
                    };
                }
                let size = state.size as i32;
                let (x, y) = &mut ui.highlight.at;
                let visible = Some(&mut ui.highlight.is_visible);
                move_cursor(Button::cursor(key), x, y, size, size, false, visible)
            }
            ButtonKind::Cursor(CursorKey::Select | CursorKey::Select2)
                if ui.highlight.is_visible =>
            {
                ui.highlight.is_pencil = !ui.highlight.is_pencil;
                ui.is_cursor = true;
                MoveResult::UiUpdate
            }
            ButtonKind::Key(c) => {
                let number = char_number(state.size, c).filter(|&n| n as usize <= state.size);
                match (number, c) {
                    (Some(number), _) if ui.highlight.is_visible => ui.enter(state, number),
                    (_, 'h' | 'H') => MoveResult::Move(Move::Hint),
                    (_, 'm' | 'M') => MoveResult::Move(Move::PencilAll),
                    _ => MoveResult::Unused,
                }
            }
            _ => MoveResult::Unused,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = State {
            completed: false,
            cheated: false,
            ..from.clone()
        };
        let size = from.size;
        let square = |x, y, number: i32| {
            let number = Digit::try_from(number).ok()?;
            let is_number = usize::from(number) <= size;
            is_number.then_some((from.square_index((x, y))?, number))
        };
        match *mv {
            Move::Solve(ref digits) => {
                let is_number = |&digit: &Digit| (1..=size).contains(&usize::from(digit));
                if digits.len() != size * size || !digits.iter().all(is_number) {
                    return None;
                }
                for (square, &digit) in state.squares.iter_mut().zip(digits) {
                    square.digit = digit;
                }
                state.cheated = true;
                state.completed = state.check();
            }
            Move::Pencil { x, y, number } if number != 0 => {
                let (at, number) = square(x, y, number)?;
                state.squares[at].pencils ^= 1 << (number - 1);
            }
            Move::Place { x, y, number } | Move::Pencil { x, y, number } => {
                let (at, number) = square(x, y, number)?;
                state.squares[at].digit = number;
                state.squares[at].pencils = 0;
                state.completed = state.check();
            }
            Move::PencilAll => {
                for square in &mut state.squares {
                    square.pencils = u32::MAX >> (u32::BITS as usize - size);
                }
            }
            Move::Hint => {
                let log = &mut SolverLog::quiet();
                let found = from.solve_from(|_| true, Difficulty::Easy, log);
                let found = found.digits.into_iter().zip(found.possible);
                for (square, (digit, possible)) in state.squares.iter_mut().zip(found) {
                    square.digit = digit;
                    square.pencils = possible;
                }
                // A grid that this fills doesn't count as solved.
                state.check();
            }
            Move::Done { x, y, sides } => {
                let at = from.square_index((x, y))?;
                state.squares[at].done ^= sides;
            }
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        let _ = match mv {
            Move::Solve(digits) => {
                let size = digits.len().isqrt();
                out.push('S');
                out.extend(digits.iter().map(|&digit| number_char(size, digit)));
                Ok(())
            }
            Move::Place { x, y, number } => write!(out, "R{x},{y},{number}"),
            Move::Pencil { x, y, number } => write!(out, "P{x},{y},{number}"),
            Move::PencilAll => write!(out, "M"),
            Move::Hint => write!(out, "H"),
            Move::Done { x, y, sides } => {
                write!(out, "F{x},{y},{}", u32::from(sides.bits()) << DONE_SHIFT)
            }
        };
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        let (&kind, rest) = text.as_bytes().split_first().ok_or(MoveParseError)?;
        // More after a move is ignored, but not after a solution.
        let mv = match kind {
            b'S' => parse_solution(state.size, rest).map(Move::Solve),
            b'R' => scan_numbers(rest).map(|(x, y, number)| Move::Place { x, y, number }),
            b'P' => scan_numbers(rest).map(|(x, y, number)| Move::Pencil { x, y, number }),
            b'M' => Some(Move::PencilAll),
            b'H' => Some(Move::Hint),
            b'F' => scan_numbers(rest).and_then(|(x, y, flags)| {
                let flags = u32::try_from(flags).ok()?;
                let sides = Sides::from_bits(u8::try_from(flags >> DONE_SHIFT).ok()?)?;
                let is_plain = u32::from(sides.bits()) << DONE_SHIFT == flags;
                is_plain.then_some(Move::Done { x, y, sides })
            }),
            _ => None,
        };
        mv.ok_or(MoveParseError)
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        // Between the borders there is a gap after each square but the last.
        let size = params.size.saturating_mul(drawing::step(tilesize));
        let size = size.saturating_add(drawing::gap(tilesize));
        (size, size)
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(state.size)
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
            x: ds.coord(x),
            y: ds.coord(y),
            w: ds.tilesize(),
            h: ds.tilesize(),
        })
    }
}

impl Ui {
    /// A click on a square, or on a sign or bar in the gaps to its right or below.
    fn click(
        &mut self,
        state: &State,
        ds: &DrawState,
        (x, y): (i32, i32),
        button: MouseButton,
    ) -> MoveResult<Move> {
        let highlight = &mut self.highlight;
        let at = (ds.square(x), ds.square(y));
        let Some(index) = state.square_index(at) else {
            if button != MouseButton::Left {
                return MoveResult::Unused;
            }
            highlight.is_visible = false;
            return MoveResult::UiUpdate;
        };
        let is_in_gap = |pixel, square| pixel - ds.coord(square) > ds.tilesize();
        let side = match (is_in_gap(x, at.0), is_in_gap(y, at.1)) {
            (true, true) => return MoveResult::Unused,
            (true, false) => Some(Side::Right),
            (false, true) => Some(Side::Down),
            (false, false) => None,
        };
        if let Some(side) = side {
            if let Some(mv) = state.clue_at(at, side) {
                return MoveResult::Move(mv);
            }
            highlight.is_visible = false;
            return MoveResult::UiUpdate;
        }

        let square = state.squares[index];
        let (is_pencil, is_fixed) = match button {
            MouseButton::Left => (false, square.is_given),
            // No pencil marks where a number is.
            MouseButton::Right => (true, square.digit > 0),
            MouseButton::Middle => return MoveResult::Unused,
        };
        let selected = Highlight {
            at,
            is_visible: true,
            is_pencil,
        };
        if is_fixed || *highlight == selected {
            highlight.is_visible = false;
        } else {
            *highlight = selected;
        }
        self.is_cursor = false;
        MoveResult::UiUpdate
    }

    /// Types a number, or 0 to clear, into the selected square.
    fn enter(&mut self, state: &State, number: i32) -> MoveResult<Move> {
        let highlight = &mut self.highlight;
        let (x, y) = highlight.at;
        let Some(index) = state.square_index((x, y)) else {
            return MoveResult::Unused;
        };
        let square = state.squares[index];
        if square.is_given || (highlight.is_pencil && square.digit > 0) {
            return MoveResult::Unused;
        }
        let is_pencil = highlight.is_pencil && number > 0;
        if !is_pencil && i32::from(square.digit) == number && square.pencils == 0 {
            // Nothing changes, but a mouse click is over.
            if self.is_cursor {
                return MoveResult::Unused;
            }
            highlight.is_visible = false;
            return MoveResult::UiUpdate;
        }
        let stays = highlight.is_pencil && self.keeps_pencil_highlight;
        if !self.is_cursor && !stays {
            highlight.is_visible = false;
        }
        MoveResult::Move(if is_pencil {
            Move::Pencil { x, y, number }
        } else {
            Move::Place { x, y, number }
        })
    }
}
