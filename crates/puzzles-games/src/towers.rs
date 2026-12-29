//! Port of third_party/puzzles-c/towers.c (upstream 616da16).
//!
//! Towers: build a tower in every square of a grid, with heights from 1 up to the
//! size of the grid, so that no two in a row or column are the same. The numbers
//! around the grid say how many towers are seen from there: higher ones hide lower
//! ones behind them.
//!
//! Click a square and type a height; 0 and Backspace clear it. With a right click
//! the same keys make pencil marks, and M puts all of them in every empty square. A
//! click on a number around the grid marks it as done. With the keyboard, Enter
//! changes between heights and pencil marks, Space clears, and Shift or Ctrl with an
//! arrow key marks the number at that end of the row or column.
//!
//! The solver can explain what it does (C's `towerssolver -v`) through a
//! [`SolverLog`], which the game itself keeps quiet.
//!
//! Known C behaviour kept as is:
//! * a solved game stays solved, also when heights change;
//! * a pencil mark on a square with a tower stays hidden until that is cleared by
//!   an undo;
//! * numbers that face each other and can't both be right may be found only at the
//!   end;
//! * the variable `TOWERS_2D` works the other way round: `n` makes towers plain
//!   digits.
//!
//! Different from C:
//! * above 48 pixels a tile, lines are wider than one pixel;
//! * the sides of towers, and the numbers and given heights, have colours of their
//!   own (see [`Col`]).

mod drawing;
mod generator;
mod solver;

use std::fmt::Write as _;
use std::rc::Rc;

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

const PREFERRED_TILE_SIZE: i32 = 48;
/// In seconds.
const FLASH_TIME: f32 = 0.4;
const BACKSPACE: char = '\u{8}';

puzzles_core::palette! {
    /// Towers' colours.
    pub enum Col {
        Background => Role(Background),
        /// The lines of the grid and the edges of towers.
        Grid => Role(Grid),
        /// Heights that the player put in.
        User => Role(UserEntry),
        /// The selected square, and all in some frames of the flash.
        Highlight => Specific("highlight"),
        /// Heights that are there twice, and numbers that can't be right.
        Error => Role(Error),
        Pencil => Role(Pencil),
        /// Numbers marked as done.
        Done => Specific("done"),
        /// Numbers around the grid, and heights that are given. C draws them in
        /// `COL_GRID`.
        Clue => Role(Clue),
        /// The left sides of towers. C draws them in `COL_BACKGROUND`.
        LeftSide => Specific("left_side"),
        /// The front sides of towers. C draws them in `COL_BACKGROUND`.
        FrontSide => Specific("front_side"),
    }
}

/// How hard a puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// Simple rules for the numbers are enough.
    Easy,
    /// It takes all ways to fill a line, or sets of heights.
    Hard,
    /// It takes the hardest rules for Latin squares.
    Extreme,
    /// It takes trying.
    Unreasonable,
}

impl Difficulty {
    const ALL: [Self; 4] = [Self::Easy, Self::Hard, Self::Extreme, Self::Unreasonable];
    #[doc(alias = "towers_diffnames")]
    const NAMES: &'static [&'static str] = &["Easy", "Hard", "Extreme", "Unreasonable"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The letter in parameter strings.
    #[doc(alias = "towers_diffchars")]
    const fn letter(self) -> char {
        match self {
            Self::Easy => 'e',
            Self::Hard => 'h',
            Self::Extreme => 'x',
            Self::Unreasonable => 'u',
        }
    }
}

/// The size of the grid, and how hard the puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Rows, columns and heights, from 3 to 9.
    #[doc(alias = "w")]
    pub size: i32,
    /// `None` for an unknown letter, which isn't valid.
    #[doc(alias = "diff")]
    pub difficulty: Option<Difficulty>,
}

/// The side of the grid that a number is on.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Side {
    Top,
    Bottom,
    Left,
    Right,
}

impl Side {
    /// The side of the number with an index. They are in the order of the sides, and
    /// from left to right or from top to bottom.
    const fn of(size: usize, clue: usize) -> Self {
        match clue / size {
            0 => Self::Top,
            1 => Self::Bottom,
            2 => Self::Left,
            _ => Self::Right,
        }
    }
}

/// The square that is some squares away from a number, 0 for the one next to it.
#[doc(alias("STARTSTEP", "CSTARTSTEP"))]
const fn square_from(size: usize, clue: usize, away: usize) -> (usize, usize) {
    let line = clue % size;
    match Side::of(size, clue) {
        Side::Top => (line, away),
        Side::Bottom => (line, size - 1 - away),
        Side::Left => (away, line),
        Side::Right => (size - 1 - away, line),
    }
}

/// Where a number is, in squares from the top left one of the grid.
#[doc(alias = "CLUEPOS")]
const fn clue_place(size: usize, clue: usize) -> (i32, i32) {
    let line = (clue % size) as i32;
    match Side::of(size, clue) {
        Side::Top => (line, -1),
        Side::Bottom => (line, size as i32),
        Side::Left => (-1, line),
        Side::Right => (size as i32, line),
    }
}

/// The puzzle itself.
#[derive(Clone, Debug)]
struct Clues {
    size: usize,
    /// Around the grid (see [`square_from`]), 0 for none.
    #[doc(alias = "clues")]
    numbers: Vec<u8>,
    /// The heights that are given, 0 for none.
    #[doc(alias = "immutable")]
    given: Vec<Digit>,
}

/// Reads the puzzle from a description.
fn parse_desc(size: usize, desc: &str) -> Result<Clues, &'static str> {
    let mut rest = desc.as_bytes();
    let number = |rest: &[u8]| {
        let number = atoi(rest);
        usize::try_from(number)
            .ok()
            .filter(|number| (1..=size).contains(number))
            .map(|number| number as u8)
    };
    let mut numbers = Vec::new();
    for clue in 0..4 * size {
        if rest.is_empty() {
            return Err("Too few clues for grid size");
        }
        if clue > 0 {
            rest = rest
                .strip_prefix(b"/")
                .ok_or("Expected commas between clues")?;
        }
        if rest.first().is_some_and(u8::is_ascii_digit) {
            numbers.push(number(rest).ok_or("Clue number out of range")?);
            rest = skip_digits(rest);
        } else {
            numbers.push(0);
        }
    }
    if rest.starts_with(b"/") {
        return Err("Too many clues for grid size");
    }

    let area = size * size;
    let mut given = vec![0; area];
    if let Some(squares) = rest.strip_prefix(b",") {
        rest = squares;
        let mut square = 0_usize;
        while let Some((&c, after)) = rest.split_first() {
            match c {
                b'a'..=b'z' => square = square.saturating_add(usize::from(c - b'a') + 1),
                b'_' => {}
                b'1'..=b'9' => {
                    let height = number(rest).ok_or("Out-of-range number in grid description")?;
                    if let Some(given) = given.get_mut(square) {
                        *given = height;
                    }
                    square = square.saturating_add(1);
                    rest = skip_digits(rest);
                    continue;
                }
                _ => return Err("Invalid character in game description"),
            }
            rest = after;
        }
        if square < area {
            return Err("Not enough data to fill grid");
        }
        if square > area {
            return Err("Too much data to fit in grid");
        }
    }
    if !rest.is_empty() {
        return Err("Rubbish at end of game description");
    }
    Ok(Clues {
        size,
        numbers,
        given,
    })
}

fn encode_desc(numbers: &[u8], given: &[Digit]) -> String {
    let mut desc = String::new();
    for (clue, &number) in numbers.iter().enumerate() {
        if clue > 0 {
            desc.push('/');
        }
        if number > 0 {
            let _ = write!(desc, "{number}");
        }
    }
    if given.iter().any(|&height| height > 0) {
        desc.push(',');
        // Runs of squares without a height, as letters.
        let runs = given.chunk_by(|a, b| *a == 0 && *b == 0);
        let mut is_after_height = false;
        for run in runs {
            if run[0] > 0 {
                if is_after_height {
                    desc.push('_');
                }
                let _ = write!(desc, "{}", run[0]);
            } else {
                for part in run.chunks(26) {
                    desc.push(char::from(b'`' + part.len() as u8));
                }
            }
            is_after_height = run[0] > 0;
        }
    }
    desc
}

/// The towers, and what the player noted.
#[derive(Clone, Debug)]
pub struct State {
    clues: Rc<Clues>,
    /// The numbers that the player marked as done.
    #[doc(alias = "clues_done")]
    done: Vec<bool>,
    /// The heights, row by row, 0 for none.
    grid: Vec<Digit>,
    /// The pencil marks, as bits from 1 for a height of 1.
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
    /// The squares whose height is twice in a row or column.
    squares: Vec<bool>,
    /// The numbers that can't be right any more.
    numbers: Vec<bool>,
}

impl State {
    /// The index of a square, if it is in the grid.
    fn square(&self, (x, y): (i32, i32)) -> Option<usize> {
        let size = self.clues.size;
        let coord = |v: i32| usize::try_from(v).ok().filter(|&v| v < size);
        Some(coord(y)? * size + coord(x)?)
    }

    /// The index of the number at a place around the grid, if there is one.
    #[doc(alias("clue_index", "is_clue"))]
    fn number_at(&self, place: (i32, i32)) -> Option<usize> {
        let numbers = self.clues.numbers.iter().enumerate();
        numbers
            .filter(|&(_, &number)| number > 0)
            .map(|(clue, _)| clue)
            .find(|&clue| clue_place(self.clues.size, clue) == place)
    }

    #[doc(alias = "check_errors")]
    fn find_errors(&self) -> Errors {
        let size = self.clues.size;
        let mut errors = Errors {
            is_solved: true,
            squares: vec![false; size * size],
            numbers: vec![false; 4 * size],
        };
        // From the top and from the left, all lines.
        for line in (0..size).chain(2 * size..3 * size) {
            let squares = (0..size).map(|i| {
                let (x, y) = square_from(size, line, i);
                y * size + x
            });
            let count = |height| squares.clone().filter(|&s| self.grid[s] == height).count();
            for height in 1..=size as Digit {
                let count = count(height);
                errors.is_solved &= count == 1;
                if count > 1 {
                    for square in squares.clone().filter(|&s| self.grid[s] == height) {
                        errors.squares[square] = true;
                    }
                }
            }
        }
        for (clue, &number) in self.clues.numbers.iter().enumerate() {
            if number == 0 {
                continue;
            }
            // Up to the first empty square, as nothing is known after that.
            let heights = (0..size)
                .map(|i| {
                    let (x, y) = square_from(size, clue, i);
                    self.grid[y * size + x]
                })
                .take_while(|&height| height > 0);
            let highest = heights.clone().max().unwrap_or(0);
            let seen = solver::count_seen(heights);
            let number = usize::from(number);
            let is_highest = usize::from(highest) == size;
            // If the highest tower isn't there yet, one more will be seen.
            if seen > number || (is_highest && seen < number) || (!is_highest && seen == number) {
                errors.numbers[clue] = true;
                errors.is_solved = false;
            }
        }
        errors
    }
}

/// Solves a puzzle with the rules of a difficulty. Returns how that ended, and the
/// heights, row by row.
///
/// It doesn't look at what the player put in. The log gets the text of C's
/// `towerssolver -v`, without the result.
#[must_use]
pub fn solve(state: &State, difficulty: Difficulty, log: &mut SolverLog) -> (Outcome, Vec<Digit>) {
    let clues = &state.clues;
    solver::solve(&clues.numbers, clues.given.clone(), difficulty, log)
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
    /// It was moved with the keyboard. Then it stays after a key, and can be on given
    /// squares.
    #[doc(alias = "hcursor")]
    is_cursor: bool,
}

/// The selected square, and the preferences.
#[derive(Clone, Debug)]
pub struct Ui {
    highlight: Highlight,
    /// Towers stand up. Otherwise they are plain digits.
    #[doc(alias = "three_d")]
    is_3d: bool,
    /// A square selected by mouse stays so after a pencil mark.
    #[doc(alias = "pencil_keep_highlight")]
    keeps_pencil_highlight: bool,
}

/// What the player does at once.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// Puts in a whole solution, row by row.
    Solve(Vec<Digit>),
    /// Builds a tower, or clears a square with its pencil marks.
    Place {
        /// The column.
        x: i32,
        /// The row.
        y: i32,
        /// 0 to clear.
        height: i32,
    },
    /// Adds a pencil mark, or takes it away.
    Pencil {
        /// The column.
        x: i32,
        /// The row.
        y: i32,
        /// 0 clears the square, as in [`Place`](Self::Place).
        height: i32,
    },
    /// Puts all pencil marks in all empty squares.
    PencilAll,
    /// Marks a number around the grid as done, or takes that back.
    Done {
        /// The column, or -1 or the size for the sides.
        x: i32,
        /// The row, or -1 or the size for the top and the bottom.
        y: i32,
    },
}

/// Reads up to three numbers with commas between them.
fn scan_numbers<const N: usize>(text: &[u8]) -> Option<[i32; N]> {
    let mut numbers = [0; N];
    let mut rest = text;
    for (i, number) in numbers.iter_mut().enumerate() {
        if i > 0 {
            rest = rest.strip_prefix(b",")?;
        }
        (*number, rest) = scan_int(rest)?;
    }
    Some(numbers)
}

/// Reads the heights of a whole solution.
fn parse_solution(size: usize, digits: &[u8]) -> Option<Vec<Digit>> {
    let heights = digits.iter().map(|c| c.checked_sub(b'0'));
    let heights = heights.map(|height| height.filter(|h| (1..=size).contains(&usize::from(*h))));
    let heights: Vec<_> = heights.collect::<Option<_>>()?;
    (heights.len() == size * size).then_some(heights)
}

/// See the [module docs](self).
#[derive(Debug)]
pub struct Towers;

impl Game for Towers {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Towers";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            size: 5,
            difficulty: Some(Difficulty::Easy),
        }
    }

    fn presets() -> PresetMenu<Params> {
        use Difficulty::{Easy, Extreme, Hard, Unreasonable};
        let mut menu = PresetMenu::new();
        for (size, difficulty) in [
            (4, Easy),
            (5, Easy),
            (5, Hard),
            (6, Easy),
            (6, Hard),
            (6, Extreme),
            (6, Unreasonable),
        ] {
            menu.add_preset(
                format!("{size}x{size} {}", difficulty.name()),
                Params {
                    size,
                    difficulty: Some(difficulty),
                },
            );
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let s = s.as_bytes();
        params.size = atoi(s);
        if let [b'd', rest @ ..] = skip_digits(s) {
            let letter = rest.first().map(|&c| char::from(c));
            let mut all = Difficulty::ALL.into_iter();
            params.difficulty = all.find(|d| Some(d.letter()) == letter);
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = params.size.to_string();
        if full && let Some(difficulty) = params.difficulty {
            let _ = write!(s, "d{}", difficulty.letter());
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        let difficulty = params.difficulty.unwrap_or(Difficulty::Easy);
        Some(vec![
            ConfigItem::string("Grid size", params.size.to_string()),
            ConfigItem::choices("Difficulty", Difficulty::NAMES, difficulty as usize),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [size, difficulty] = config
            && let Some(size) = size.as_str()
            && let Some(&difficulty) = difficulty.selected().and_then(|i| Difficulty::ALL.get(i))
        {
            Ok(Params {
                size: atoi(size.as_bytes()),
                difficulty: Some(difficulty),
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
        let puzzle = generator::generate(params.size as usize, difficulty, rng);
        let mut aux = String::new();
        Self::encode_move(&Move::Solve(puzzle.solution), &mut aux);
        NewDesc {
            desc: encode_desc(&puzzle.numbers, &puzzle.given),
            aux: Some(aux),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let clues = parse_desc(params.size as usize, desc);
        clues.map(drop).map_err(GameError::new)
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let size = params.size as usize;
        let clues = parse_desc(size, desc).unwrap_or_else(|_| Clues {
            size,
            numbers: vec![0; 4 * size],
            given: vec![0; size * size],
        });
        State {
            done: vec![false; 4 * size],
            grid: clues.given.clone(),
            pencils: vec![0; size * size],
            completed: false,
            cheated: false,
            clues: Rc::new(clues),
        }
    }

    fn solve(original: &State, _current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        if let Some(aux) = aux {
            let digits = aux.as_bytes().strip_prefix(b"S");
            let solution = digits.and_then(|digits| parse_solution(original.clues.size, digits));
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

    fn text_format(state: &State) -> Option<String> {
        let size = state.clues.size;
        let digit = |digit: u8| {
            if digit == 0 {
                ' '
            } else {
                char::from(b'0' + digit)
            }
        };
        let spaced = |digits: &[u8]| -> String {
            let digits = digits.iter().map(|&d| digit(d));
            digits.flat_map(|d| [' ', d]).collect()
        };
        let sides: Vec<_> = state.clues.numbers.chunks(size).collect();
        let &[top, bottom, left, right] = sides.as_slice() else {
            return None;
        };
        let mut text = format!("  {}\n\n", spaced(top));
        for ((row, &left), &right) in state.grid.chunks(size).zip(left).zip(right) {
            let _ = writeln!(text, "{} {}  {}", digit(left), spaced(row), digit(right));
        }
        let _ = writeln!(text, "\n  {}", spaced(bottom));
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
                at: (0, 0),
                is_visible: has_cursor,
                is_pencil: false,
                is_cursor: has_cursor,
            },
            is_3d: env_bool("TOWERS_2D").unwrap_or(true),
            keeps_pencil_highlight: false,
        }
    }

    fn prefs(ui: &Ui) -> Vec<ConfigItem> {
        vec![
            ConfigItem {
                name: "Keep mouse highlight after changing a pencil mark",
                keyword: Some("pencil-keep-highlight"),
                value: ConfigValue::Bool(ui.keeps_pencil_highlight),
            },
            ConfigItem {
                name: "Puzzle appearance",
                keyword: Some("appearance"),
                value: ConfigValue::Choices {
                    names: &["2D", "3D"],
                    keywords: Some(&["2d", "3d"]),
                    selected: usize::from(ui.is_3d),
                },
            },
        ]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        if let [keeps, appearance] = config {
            if let Some(keeps) = keeps.as_bool() {
                ui.keeps_pencil_highlight = keeps;
            }
            if let Some(selected) = appearance.selected() {
                ui.is_3d = selected == 1;
            }
        }
    }

    fn request_keys(params: &Params) -> Vec<KeyLabel> {
        let heights = (1..=params.size.clamp(0, 9)).filter_map(|n| char::from_digit(n as u32, 10));
        heights
            .chain([BACKSPACE])
            .map(|key| KeyLabel {
                label: None,
                button: Button::key(key),
            })
            .collect()
    }

    fn changed_state(ui: &mut Ui, _old: &State, new: &State) {
        // The selected square may just have got a tower, by an undo.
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
        let size = state.clues.size as i32;
        match button.kind {
            ButtonKind::Mouse(
                button @ (MouseButton::Left | MouseButton::Right),
                MouseAction::Press,
            ) => {
                let at = ds.square_at(state, ui.is_3d, x, y);
                let is_pencil = button == MouseButton::Right;
                let Some(square) = state.square(at) else {
                    if is_pencil {
                        return MoveResult::Unused;
                    }
                    if state.number_at(at).is_some() {
                        return MoveResult::Move(Move::Done { x: at.0, y: at.1 });
                    }
                    highlight.is_visible = false;
                    return MoveResult::UiUpdate;
                };
                highlight.is_cursor = false;
                let is_selected = highlight.is_visible && highlight.at == at;
                if is_pencil && state.grid[square] > 0 {
                    // No pencil marks where a tower is.
                    highlight.is_visible = false;
                } else if is_selected && highlight.is_pencil == is_pencil {
                    highlight.is_visible = false;
                } else {
                    highlight.at = at;
                    highlight.is_pencil = is_pencil;
                    highlight.is_visible = is_pencil || state.clues.given[square] == 0;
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
                if button.mods.intersects(Modifiers::SHIFT | Modifiers::CTRL) {
                    let (x, y) = highlight.at;
                    let (x, y) = match key {
                        CursorKey::Left => (-1, y),
                        CursorKey::Right => (size, y),
                        CursorKey::Up => (x, -1),
                        _ => (x, size),
                    };
                    return if state.number_at((x, y)).is_some() {
                        MoveResult::Move(Move::Done { x, y })
                    } else {
                        MoveResult::Unused
                    };
                }
                highlight.is_cursor = true;
                let (x, y) = &mut highlight.at;
                let visible = Some(&mut highlight.is_visible);
                move_cursor(Button::cursor(key), x, y, size, size, false, visible)
            }
            ButtonKind::Key('m' | 'M') => MoveResult::Move(Move::PencilAll),
            kind if highlight.is_visible => {
                let height = match kind {
                    ButtonKind::Cursor(CursorKey::Select2) | ButtonKind::Key(BACKSPACE) => Some(0),
                    ButtonKind::Key(c) => c.to_digit(10).map(|n| n as i32),
                    _ => None,
                };
                match height.filter(|&height| height <= size) {
                    Some(height) => ui.enter(state, height),
                    None => MoveResult::Unused,
                }
            }
            _ => MoveResult::Unused,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        let size = from.clues.size;
        let square = |x, y, height: i32| {
            let square = from.square((x, y))?;
            let height = Digit::try_from(height).ok()?;
            let is_free = from.clues.given[square] == 0 && usize::from(height) <= size;
            is_free.then_some((square, height))
        };
        match *mv {
            Move::Solve(ref heights) => {
                let is_height = |&height: &Digit| (1..=size).contains(&usize::from(height));
                if heights.len() != size * size || !heights.iter().all(is_height) {
                    return None;
                }
                state.grid.clone_from(heights);
                state.pencils.fill(0);
                state.completed = true;
                state.cheated = true;
            }
            Move::Pencil { x, y, height } if height != 0 => {
                let (square, height) = square(x, y, height)?;
                state.pencils[square] ^= 1 << height;
            }
            Move::Place { x, y, height } | Move::Pencil { x, y, height } => {
                let (square, height) = square(x, y, height)?;
                state.grid[square] = height;
                state.pencils[square] = 0;
                state.completed = state.completed || state.find_errors().is_solved;
            }
            Move::PencilAll => {
                for (pencils, &height) in state.pencils.iter_mut().zip(&state.grid) {
                    if height == 0 {
                        *pencils = (1 << (size + 1)) - 2;
                    }
                }
            }
            Move::Done { x, y } => {
                let clue = state.number_at((x, y))?;
                state.done[clue] = !state.done[clue];
            }
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        let _ = match mv {
            Move::Solve(heights) => {
                out.push('S');
                out.extend(heights.iter().map(|&height| char::from(b'0' + height)));
                Ok(())
            }
            Move::Place { x, y, height } => write!(out, "R{x},{y},{height}"),
            Move::Pencil { x, y, height } => write!(out, "P{x},{y},{height}"),
            Move::PencilAll => write!(out, "M"),
            Move::Done { x, y } => write!(out, "D{x},{y}"),
        };
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        let (&kind, rest) = text.as_bytes().split_first().ok_or(MoveParseError)?;
        // More after a move is ignored, but not after a solution.
        let mv = match kind {
            b'S' => parse_solution(state.clues.size, rest).map(Move::Solve),
            b'R' => scan_numbers(rest).map(|[x, y, height]| Move::Place { x, y, height }),
            b'P' => scan_numbers(rest).map(|[x, y, height]| Move::Pencil { x, y, height }),
            b'M' => Some(Move::PencilAll),
            b'D' => scan_numbers(rest).map(|[x, y]| Move::Done { x, y }),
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
        DrawState::new(state.clues.size)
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
        drawing::redraw(dr, ds, state, ui, is_flash);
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
    /// Types a height, or 0 to clear, into the selected square.
    fn enter(&mut self, state: &State, height: i32) -> MoveResult<Move> {
        let highlight = &mut self.highlight;
        let (x, y) = highlight.at;
        let Some(square) = state.square((x, y)) else {
            return MoveResult::Unused;
        };
        let current = i32::from(state.grid[square]);
        if (highlight.is_pencil && current > 0) || state.clues.given[square] > 0 {
            return MoveResult::Unused;
        }
        let is_pencil = highlight.is_pencil && height > 0;
        if !is_pencil && current == height && state.pencils[square] == 0 {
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
            Move::Pencil { x, y, height }
        } else {
            Move::Place { x, y, height }
        })
    }
}
