//! Port of third_party/puzzles-c/solo.c (upstream 616da16).
//!
//! Solo, known as Sudoku: fill a grid with numbers so that every row, every column and
//! every block has each of them once. Blocks are rectangles, or have any shape in a
//! jigsaw. In an X puzzle both diagonals have every number too. A Killer puzzle has no
//! numbers at the start, but cages: the numbers in a cage are different, and have the sum
//! in its corner.
//!
//! Click a square and type a number, or a letter from 10; 0 and Backspace clear it. With a
//! right click the same keys make pencil marks, and M puts all of them in every empty
//! square, unless it stands for the number 22. With the keyboard, Enter changes between
//! numbers and pencil marks, and Space clears.
//!
//! The solver can explain what it does (C's `solosolver -v`) through a [`SolverLog`],
//! which the game itself keeps quiet.
//!
//! Known C behaviour kept as is:
//! * a solved game stays solved, also when numbers change;
//! * a given number that is there twice isn't marked, only the one that was put in;
//! * after Solve, old pencil marks show again in a square that is cleared by an undo;
//! * reading blocks, a `z` stands for 26 squares joined in a row, though writing it means
//!   25. Generated puzzles don't have so many;
//! * the generator means to join the cages of Killer puzzles, but never does, so most have
//!   two or three squares;
//! * guessing in a Killer puzzle, the solver may take a dead end for a solution. The
//!   generator does so too, for Unreasonable ones.
//!
//! Different from C:
//! * from 64 pixels a tile, the lines between squares and around cages are wider, and
//!   numbers, sums and pencil marks keep clear of each other and of the lines;
//! * the lines around blocks and the sums of cages have colours of their own (see [`Col`]);
//! * less than one row of blocks isn't valid;
//! * Killer puzzles always need all rules for cages. C makes easier ones if a preset without
//!   cages was chosen before, though parameters and seed are the same;
//! * C aborts on some small Killer puzzles, whose descriptions are too long for its buffer;
//! * descriptions with a cage that has no sum or several, on which C aborts, can be played.
//!   Without a sum there is no solution, and of several the last counts.

mod board;
mod drawing;
mod generator;
mod solver;
mod text;

use std::fmt::Write as _;
use std::rc::Rc;

use board::{Board, Cages, Description};
use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::Drawing;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, KeyLabel, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::latin::Digit;
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

pub use drawing::DrawState;
pub use solver::{CageRules, Levels, Outcome};

const PREFERRED_TILE_SIZE: i32 = 48;
/// In seconds.
const FLASH_TIME: f32 = 0.4;
const BACKSPACE: char = '\u{8}';

puzzles_core::palette! {
    /// Solo's colours.
    pub enum Col {
        Background => Role(Background),
        /// Squares on the diagonals of an X puzzle.
        #[doc(alias = "COL_XDIAGONALS")]
        Diagonals => Specific("diagonals"),
        /// The lines between squares of a block.
        Grid => Role(Grid),
        /// Numbers that were there from the start.
        Clue => Role(Clue),
        /// Numbers that the player put in.
        User => Role(UserEntry),
        /// The selected square, and all in some frames of the flash.
        Highlight => Specific("highlight"),
        /// Numbers that are there twice, and cages with a wrong sum.
        Error => Role(Error),
        Pencil => Role(Pencil),
        /// The outlines of cages.
        #[doc(alias = "COL_KILLER")]
        Cage => Specific("cage"),
        /// The lines around blocks. C draws them in `COL_GRID`.
        Border => Role(Ink),
        /// The sums of cages. C draws them in `COL_KILLER`.
        Sum => Specific("sum"),
    }
}

/// How hard a puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// It takes where numbers fit in a block.
    #[doc(alias = "DIFF_BLOCK")]
    Trivial,
    /// It takes where they fit in a row, a column or on a diagonal, or which number a
    /// square can have.
    #[doc(alias = "DIFF_SIMPLE")]
    Basic,
    /// It takes what a block means for the rest of a row or column.
    #[doc(alias = "DIFF_INTERSECT")]
    Intermediate,
    /// It takes sets of numbers.
    #[doc(alias = "DIFF_SET")]
    Advanced,
    /// It takes sets of rows and columns, or chains of squares.
    #[doc(alias = "DIFF_EXTREME")]
    Extreme,
    /// It takes trying.
    #[doc(alias = "DIFF_RECURSIVE")]
    Unreasonable,
}

impl Difficulty {
    const ALL: [Self; 6] = [
        Self::Trivial,
        Self::Basic,
        Self::Intermediate,
        Self::Advanced,
        Self::Extreme,
        Self::Unreasonable,
    ];
    const NAMES: &'static [&'static str] = &[
        "Trivial",
        "Basic",
        "Intermediate",
        "Advanced",
        "Extreme",
        "Unreasonable",
    ];

    /// The letter in parameter strings.
    const fn letter(self) -> char {
        match self {
            Self::Trivial => 't',
            Self::Basic => 'b',
            Self::Intermediate => 'i',
            Self::Advanced => 'a',
            Self::Extreme => 'e',
            Self::Unreasonable => 'u',
        }
    }
}

/// How the given numbers are arranged.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Symmetry {
    /// Anywhere.
    #[doc(alias = "SYMM_NONE")]
    None,
    /// The same after half a turn.
    #[doc(alias = "SYMM_ROT2")]
    Rotate2,
    /// The same after a quarter turn.
    #[doc(alias = "SYMM_ROT4")]
    Rotate4,
    /// The left mirrors the right.
    #[doc(alias = "SYMM_REF2")]
    Mirror2,
    /// Mirrored on a diagonal.
    #[doc(alias = "SYMM_REF2D")]
    Diagonal2,
    /// Mirrored from left to right and from top to bottom.
    #[doc(alias = "SYMM_REF4")]
    Mirror4,
    /// Mirrored on both diagonals.
    #[doc(alias = "SYMM_REF4D")]
    Diagonal4,
    /// Mirrored in all these ways.
    #[doc(alias = "SYMM_REF8")]
    Mirror8,
}

impl Symmetry {
    const ALL: [Self; 8] = [
        Self::None,
        Self::Rotate2,
        Self::Rotate4,
        Self::Mirror2,
        Self::Diagonal2,
        Self::Mirror4,
        Self::Diagonal4,
        Self::Mirror8,
    ];
    const NAMES: &'static [&'static str] = &[
        "None",
        "2-way rotation",
        "4-way rotation",
        "2-way mirror",
        "2-way diagonal mirror",
        "4-way mirror",
        "4-way diagonal mirror",
        "8-way mirror",
    ];

    /// How it is written in parameter strings.
    const fn code(self) -> &'static str {
        match self {
            Self::None => "a",
            Self::Rotate2 => "r2",
            Self::Rotate4 => "r4",
            Self::Mirror2 => "m2",
            Self::Diagonal2 => "md2",
            Self::Mirror4 => "m4",
            Self::Diagonal4 => "md4",
            Self::Mirror8 => "m8",
        }
    }
}

/// The shape of the grid, the kind of puzzle, and how hard it is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// How many blocks are side by side, from 2. In a jigsaw, how many numbers there are.
    #[doc(alias = "c")]
    pub columns: i32,
    /// How many blocks are above each other. 1 makes the puzzle a jigsaw.
    ///
    /// There are `columns * rows` numbers, 31 at most, and as many rows, columns and
    /// blocks.
    #[doc(alias = "r")]
    pub rows: i32,
    /// How the given numbers are arranged. Killer puzzles don't have any.
    #[doc(alias = "symm")]
    pub symmetry: Symmetry,
    /// How hard the puzzle is.
    #[doc(alias = "diff")]
    pub difficulty: Difficulty,
    /// Both diagonals have every number. For 4 numbers and more.
    #[doc(alias = "xtype")]
    pub is_x: bool,
    /// There are cages with sums instead of given numbers. For 9 numbers at most.
    #[doc(alias = "killer")]
    pub is_killer: bool,
}

impl Params {
    /// Rows, columns and numbers.
    const fn size(&self) -> i32 {
        self.columns.saturating_mul(self.rows)
    }
}

/// What stays the same during a game.
#[derive(Clone, Debug)]
struct Puzzle {
    board: Board,
    cages: Option<Cages>,
    /// The squares whose number was there from the start.
    #[doc(alias = "immutable")]
    givens: Vec<bool>,
}

/// The numbers, and what the player noted.
#[derive(Clone, Debug)]
pub struct State {
    puzzle: Rc<Puzzle>,
    /// The numbers, row by row, 0 for none.
    grid: Vec<Digit>,
    /// The pencil marks, as bits from 1 for a 1. Squares with a number may have some too,
    /// which don't show.
    #[doc(alias = "pencil")]
    pencils: Vec<u32>,
    /// The game was won at some time, or Solve was used. This stays.
    completed: bool,
    /// The player used Solve. This stays too.
    cheated: bool,
}

/// What is wrong in a grid.
#[derive(Clone, Debug)]
struct Errors {
    /// The squares whose number is twice in a region or cage.
    numbers: Vec<bool>,
    /// The squares of cages that are filled, but don't have their sum.
    sums: Vec<bool>,
}

impl State {
    /// The index of a square, if it is in the grid.
    fn square(&self, (x, y): (i32, i32)) -> Option<usize> {
        let size = self.puzzle.board.size;
        let coord = |v: i32| usize::try_from(v).ok().filter(|&v| v < size);
        Some(coord(y)? * size + coord(x)?)
    }

    fn find_errors(&self) -> Errors {
        let board = &self.puzzle.board;
        let mut errors = Errors {
            numbers: vec![false; board.area()],
            sums: vec![false; board.area()],
        };
        let mut check = |squares: &[usize]| {
            let mut counts = [0_u16; 1 << Digit::BITS];
            for &square in squares {
                counts[usize::from(self.grid[square])] += 1;
            }
            for &square in squares {
                let number = self.grid[square];
                errors.numbers[square] |= number != 0 && counts[usize::from(number)] > 1;
            }
        };
        for region in board.regions() {
            check(&board.squares(region));
        }
        if let Some(cages) = &self.puzzle.cages {
            cages.blocks.iter().for_each(&mut check);
            for (cage, squares) in cages.blocks.iter().enumerate() {
                let is_wrong = self.check_sum(cages, cage) == Some(false);
                for &square in squares {
                    errors.sums[square] = is_wrong;
                }
            }
        }
        errors
    }

    /// Whether the numbers in a cage have its sum. `None` if it has empty squares.
    #[doc(alias = "check_killer_cage_sum")]
    fn check_sum(&self, cages: &Cages, cage: usize) -> Option<bool> {
        let squares = cages.blocks.squares(cage);
        let sum = squares.iter().try_fold(0, |sum: usize, &square| {
            let number = usize::from(self.grid[square]);
            (number != 0).then_some(sum + number)
        });
        Some(sum? == usize::from(cages.sum(cage)))
    }

    /// Whether the grid is filled without a mistake.
    #[doc(alias = "check_valid")]
    fn is_solved(&self) -> bool {
        let errors = self.find_errors();
        !self.grid.contains(&0) && !errors.numbers.contains(&true) && !errors.sums.contains(&true)
    }
}

/// Solves a puzzle. Returns how hard that was, and the numbers, row by row.
///
/// It doesn't look at what the player put in, if `state` is the start of a game. The log
/// gets the text of C's `solosolver -v`, without the grid.
#[must_use]
pub fn solve(state: &State, log: &mut SolverLog) -> (Levels, Vec<Digit>) {
    let Puzzle { board, cages, .. } = &*state.puzzle;
    let mut grid = state.grid.clone();
    let hardest = Difficulty::Unreasonable;
    let levels = solver::solve(board, cages.as_ref(), &mut grid, hardest, log);
    (levels, grid)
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

/// Reads the numbers of a whole solution, as far as they are needed. Commas may be missing.
fn parse_solution(area: usize, max: usize, text: &[u8]) -> Option<Vec<Digit>> {
    let mut rest = text;
    let numbers = (0..area).map(|_| {
        // As in C, only the low eight bits count.
        let number = (!rest.is_empty()).then(|| atoi(rest) as Digit)?;
        rest = skip_digits(rest);
        rest = rest.strip_prefix(b",").unwrap_or(rest);
        (1..=max).contains(&usize::from(number)).then_some(number)
    });
    numbers.collect()
}

/// See the [module docs](self).
#[derive(Debug)]
pub struct Solo;

impl Game for Solo {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Solo";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            columns: 3,
            rows: 3,
            symmetry: Symmetry::Rotate2,
            difficulty: Difficulty::Trivial,
            is_x: false,
            is_killer: false,
        }
    }

    fn presets() -> PresetMenu<Params> {
        use Difficulty::{Advanced, Basic, Extreme, Intermediate, Trivial, Unreasonable};
        let mut menu = PresetMenu::new();
        for (name, columns, rows, difficulty) in [
            ("2x2 Trivial", 2, 2, Trivial),
            ("2x3 Basic", 2, 3, Basic),
            ("3x3 Trivial", 3, 3, Trivial),
            ("3x3 Basic", 3, 3, Basic),
            ("3x3 Basic X", 3, 3, Basic),
            ("3x3 Intermediate", 3, 3, Intermediate),
            ("3x3 Advanced", 3, 3, Advanced),
            ("3x3 Advanced X", 3, 3, Advanced),
            ("3x3 Extreme", 3, 3, Extreme),
            ("3x3 Unreasonable", 3, 3, Unreasonable),
            ("3x3 Killer", 3, 3, Trivial),
            ("9 Jigsaw Basic", 9, 1, Basic),
            ("9 Jigsaw Basic X", 9, 1, Basic),
            ("9 Jigsaw Advanced", 9, 1, Advanced),
            ("3x4 Basic", 3, 4, Basic),
            ("4x4 Basic", 4, 4, Basic),
        ] {
            let is_killer = name.ends_with("Killer");
            menu.add_preset(
                name,
                Params {
                    columns,
                    rows,
                    symmetry: if is_killer {
                        Symmetry::None
                    } else {
                        Symmetry::Rotate2
                    },
                    difficulty,
                    is_x: name.ends_with('X'),
                    is_killer,
                },
            );
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let number = |s| (atoi(s), skip_digits(s));
        let (columns, mut rest) = number(s.as_bytes());
        params.columns = columns;
        params.rows = columns;
        params.is_x = false;
        params.is_killer = false;
        let mut has_rows = false;
        if let Some(after) = rest.strip_prefix(b"x") {
            (params.rows, rest) = number(after);
            has_rows = true;
        }
        while let Some((&c, after)) = rest.split_first() {
            rest = after;
            match c {
                b'j' => {
                    if has_rows {
                        params.columns = params.columns.wrapping_mul(params.rows);
                    }
                    params.rows = 1;
                }
                b'x' => params.is_x = true,
                b'k' => params.is_killer = true,
                b'r' | b'm' | b'a' => {
                    let diagonal = rest.strip_prefix(b"d").filter(|_| c == b'm');
                    let (count, after) = number(diagonal.unwrap_or(rest));
                    rest = after;
                    params.symmetry = match (c, count, diagonal.is_some()) {
                        (b'a', _, _) => Symmetry::None,
                        (b'r', 2, _) => Symmetry::Rotate2,
                        (b'r', 4, _) => Symmetry::Rotate4,
                        (b'm', 2, false) => Symmetry::Mirror2,
                        (b'm', 2, true) => Symmetry::Diagonal2,
                        (b'm', 4, false) => Symmetry::Mirror4,
                        (b'm', 4, true) => Symmetry::Diagonal4,
                        (b'm', 8, _) => Symmetry::Mirror8,
                        _ => params.symmetry,
                    };
                }
                b'd' => {
                    // An unknown letter is read again, as if it had no `d`.
                    let letter = rest.first().map(|&letter| char::from(letter));
                    let mut all = Difficulty::ALL.into_iter();
                    if let Some(difficulty) = all.find(|d| Some(d.letter()) == letter) {
                        params.difficulty = difficulty;
                        rest = &rest[1..];
                    }
                }
                _ => {}
            }
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = params.columns.to_string();
        let _ = match params.rows {
            ..=1 => write!(s, "j"),
            rows => write!(s, "x{rows}"),
        };
        if params.is_x {
            s.push('x');
        }
        if params.is_killer {
            s.push('k');
        }
        if full {
            if params.symmetry != Symmetry::Rotate2 {
                s.push_str(params.symmetry.code());
            }
            if params.difficulty != Difficulty::Trivial {
                let _ = write!(s, "d{}", params.difficulty.letter());
            }
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Columns of sub-blocks", params.columns.to_string()),
            ConfigItem::string("Rows of sub-blocks", params.rows.to_string()),
            ConfigItem::boolean(
                "\"X\" (require every number in each main diagonal)",
                params.is_x,
            ),
            ConfigItem::boolean("Jigsaw (irregularly shaped sub-blocks)", params.rows == 1),
            ConfigItem::boolean("Killer (digit sums)", params.is_killer),
            ConfigItem::choices("Symmetry", Symmetry::NAMES, params.symmetry as usize),
            ConfigItem::choices("Difficulty", Difficulty::NAMES, params.difficulty as usize),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [
            columns,
            rows,
            is_x,
            is_jigsaw,
            is_killer,
            symmetry,
            difficulty,
        ] = config
            && let Some(columns) = columns.as_str()
            && let Some(rows) = rows.as_str()
            && let Some(is_x) = is_x.as_bool()
            && let Some(is_jigsaw) = is_jigsaw.as_bool()
            && let Some(is_killer) = is_killer.as_bool()
            && let Some(&symmetry) = symmetry.selected().and_then(|i| Symmetry::ALL.get(i))
            && let Some(&difficulty) = difficulty.selected().and_then(|i| Difficulty::ALL.get(i))
        {
            let (columns, rows) = (atoi(columns.as_bytes()), atoi(rows.as_bytes()));
            let (columns, rows) = if is_jigsaw {
                (columns.wrapping_mul(rows), 1)
            } else {
                (columns, rows)
            };
            Ok(Params {
                columns,
                rows,
                symmetry,
                difficulty,
                is_x,
                is_killer,
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        const MAX: i32 = 255;
        let size = params.size();
        Err(GameError::new(if params.columns < 2 || params.rows < 1 {
            "Both dimensions must be at least 2"
        } else if params.columns > MAX || params.rows > MAX {
            "Dimensions greater than 255 are not supported"
        } else if size > 31 {
            "Unable to support more than 31 distinct symbols in a puzzle"
        } else if params.is_killer && size > 9 {
            "Killer puzzle dimensions must be smaller than 10"
        } else if params.is_x && size < 4 {
            "X-type puzzle dimensions must be larger than 3"
        } else {
            return Ok(());
        }))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let (puzzle, solution) = generator::generate(params, rng);
        let mut aux = String::new();
        Self::encode_move(&Move::Solve(solution), &mut aux);
        NewDesc {
            desc: puzzle.encode(),
            aux: Some(aux),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        Description::parse(params, desc)
            .map(drop)
            .map_err(GameError::new)
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let Description { board, cages, grid } =
            Description::parse(params, desc).unwrap_or_else(|_| Description::empty(params));
        State {
            pencils: vec![0; board.area()],
            puzzle: Rc::new(Puzzle {
                board,
                cages,
                givens: grid.iter().map(|&number| number != 0).collect(),
            }),
            grid,
            completed: false,
            cheated: false,
        }
    }

    fn solve(original: &State, _current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        let board = &original.puzzle.board;
        if let Some(aux) = aux {
            let numbers = aux.as_bytes().strip_prefix(b"S");
            let solution = numbers.and_then(|text| parse_solution(board.area(), board.size, text));
            // Only a changed save file has another.
            return solution
                .map(Move::Solve)
                .ok_or(GameError::new("Invalid solution in the saved game"));
        }
        let (levels, solution) = solve(original, &mut SolverLog::quiet());
        match levels.outcome {
            Outcome::Ambiguous => Err(GameError::new("Multiple solutions exist for this puzzle")),
            Outcome::Impossible => Err(GameError::new("No solution exists for this puzzle")),
            // The solver took a dead end for a solution. C aborts then.
            Outcome::Solved(_) if solution.contains(&0) => {
                Err(GameError::new("Unable to find the solution of this puzzle"))
            }
            Outcome::Solved(_) => Ok(Move::Solve(solution)),
        }
    }

    fn can_format_as_text_now(params: &Params) -> bool {
        // There is no room for sums.
        !params.is_killer
    }

    fn text_format(state: &State) -> Option<String> {
        let Puzzle { board, cages, .. } = &*state.puzzle;
        cages.is_none().then(|| text::format(board, &state.grid))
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
        (1..=params.size().clamp(0, 31) as Digit)
            .map(text::sign)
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
        let size = state.puzzle.board.size as i32;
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
                let is_fixed = if is_pencil {
                    state.grid[square] > 0
                } else {
                    state.puzzle.givens[square]
                };
                if is_fixed || (is_selected && highlight.is_pencil == is_pencil) {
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
            kind => {
                let number = match kind {
                    ButtonKind::Cursor(CursorKey::Select2) | ButtonKind::Key(BACKSPACE) => Some(0),
                    // Letters follow the digits.
                    ButtonKind::Key(c) => c.to_digit(36).map(|n| n as i32),
                    _ => None,
                };
                match number.filter(|&number| highlight.is_visible && number <= size) {
                    Some(number) => ui.enter(state, number),
                    None if matches!(kind, ButtonKind::Key('m' | 'M')) => {
                        MoveResult::Move(Move::PencilAll)
                    }
                    None => MoveResult::Unused,
                }
            }
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        let size = from.puzzle.board.size;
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
                state.completed = state.completed || state.is_solved();
            }
            Move::PencilAll => {
                for (pencils, &number) in state.pencils.iter_mut().zip(&state.grid) {
                    if number == 0 {
                        *pencils = (1..=size).fold(0, |marks, n| marks | 1 << n);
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
                numbers.iter().enumerate().try_for_each(|(i, number)| {
                    let comma = if i > 0 { "," } else { "" };
                    write!(out, "{comma}{number}")
                })
            }
            Move::Place { x, y, number } => write!(out, "R{x},{y},{number}"),
            Move::Pencil { x, y, number } => write!(out, "P{x},{y},{number}"),
            Move::PencilAll => write!(out, "M"),
        };
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        let (&kind, rest) = text.as_bytes().split_first().ok_or(MoveParseError)?;
        let board = &state.puzzle.board;
        // More after a move is ignored.
        let mv = match kind {
            b'S' => parse_solution(board.area(), board.size, rest).map(Move::Solve),
            b'R' => scan_numbers(rest).map(|(x, y, number)| Move::Place { x, y, number }),
            b'P' => scan_numbers(rest).map(|(x, y, number)| Move::Pencil { x, y, number }),
            b'M' => Some(Move::PencilAll),
            _ => None,
        };
        mv.ok_or(MoveParseError)
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let border = drawing::border(tilesize)
            .saturating_mul(2)
            .saturating_add(1);
        let size = params.size().saturating_mul(tilesize);
        let size = size.saturating_add(border);
        (size, size)
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(state.puzzle.board.area())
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
            w: ds.tilesize(),
            h: ds.tilesize(),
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
        let is_given = state.puzzle.givens[square];
        if is_given || (highlight.is_pencil && current > 0) {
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

#[cfg(test)]
mod tests {
    use super::*;

    fn start(id: &str) -> State {
        let (params, desc) = id.split_once(':').expect("an ID");
        let mut p = Solo::default_params();
        Solo::decode_params(&mut p, params);
        Solo::validate_params(&p, true).expect("valid parameters");
        Solo::validate_desc(&p, desc).expect("a valid description");
        Solo::new_game(&mut GameCtx::new(), &p, desc)
    }

    fn play(state: &State, moves: &[&str]) -> State {
        moves.iter().fold(state.clone(), |state, text| {
            let mv = Solo::decode_move(&state, text).expect("a move");
            Solo::execute_move(&mut GameCtx::new(), &state, &mv).expect("it fits")
        })
    }

    fn solve(state: &State) -> Result<String, String> {
        let mv = Solo::solve(state, state, None).map_err(|e| e.message().to_owned())?;
        let mut text = String::new();
        Solo::encode_move(&mv, &mut text);
        Ok(text)
    }

    /// Four cages of two squares side by side each, in rows of 1 2 3 4, 3 4 1 2, 2 1 4 3
    /// and 4 3 2 1.
    const CAGES: &str = "abbba____________";

    /// C aborts on these.
    #[test]
    fn cages_can_have_no_sum_or_several() {
        let whole = start(&format!("2x2k:p,{CAGES},3a7a7a3a3a7a7a3a"));
        let solution = "S1,2,3,4,3,4,1,2,2,1,4,3,4,3,2,1";
        assert!(play(&whole, &[solution]).is_solved());

        // The first cage has none.
        let missing = start(&format!("2x2k:p,{CAGES},b7a7a3a3a7a7a3a"));
        let message = "No solution exists for this puzzle";
        assert_eq!(solve(&missing), Err(message.to_owned()));
        let filled = play(&missing, &["R0,0,1", "R1,0,2"]);
        assert!(filled.find_errors().sums[0]);

        // The first cage has two.
        let several = start(&format!("2x2k:p,{CAGES},9_3_7a7a3a3a7a7a3a"));
        let filled = play(&several, &["R0,0,1", "R1,0,2"]);
        assert!(!filled.find_errors().sums[0]);
    }

    /// The solver counts a dead end as a solution. C aborts when it is asked for a move.
    #[test]
    fn dead_ends_are_no_solution() {
        let state = start("2x2k:p,______aacb_a_a__,3_8_1_7d9a5b6b");
        let (levels, grid) = super::solve(&state, &mut SolverLog::quiet());
        assert!(matches!(levels.outcome, Outcome::Solved(_)));
        assert!(grid.contains(&0));
        let message = "Unable to find the solution of this puzzle";
        assert_eq!(solve(&state), Err(message.to_owned()));
    }

    #[test]
    fn no_rows_of_blocks_are_invalid() {
        for id in ["2x0", "2x-1", "0", "1x5"] {
            let mut p = Solo::default_params();
            Solo::decode_params(&mut p, id);
            assert!(Solo::validate_params(&p, true).is_err(), "{id}");
        }
    }
}
