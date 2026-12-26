//! Port of third_party/puzzles-c/slant.c (upstream 616da16).
//!
//! Draw a diagonal line in every square so that no lines form a loop and as
//! many meet at each point as its number says. A click goes from an empty
//! square to `\`, `/` and back to empty, and the other mouse button the other
//! way round. With the keyboard, a cursor does the same with the select keys,
//! and `\`, `/` and backspace fill or empty its square.
//!
//! In C, the solver's account of its reasoning exists only in the
//! `STANDALONE_SOLVER` build (`slantsolver -v`); here [`solve`] writes it to a
//! [`SolverLog`], which the game itself keeps quiet.

mod generator;
mod solver;

use std::fmt::{self, Write as _};
use std::rc::Rc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::findloop::LoopFinder;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

pub use solver::{Outcome, solve};

const PREFERRED_TILE_SIZE: i32 = 32;
/// Seconds the completion flash takes.
const FLASH_TIME: f32 = 0.30;

puzzles_core::palette! {
    /// Slant's colours.
    pub enum Col {
        Background => Role(Background),
        /// The grid's lines, and every square in some frames of the flash.
        Grid => Role(Grid),
        /// The numbers.
        Ink => Role(Ink),
        /// The lines that connect points of one colour of a chessboard, and
        /// the circles round the numbers on the others.
        Slant1 => Role(Ink),
        /// The lines between the other points. Lines of the two kinds never
        /// meet.
        Slant2 => Role(Ink),
        /// A line in a loop, and a number that can't be right any more.
        Error => Role(Error),
        /// The background of the square under the cursor.
        Cursor => Specific("cursor"),
        /// The background of a square with a line.
        FilledSquare => Role(Background),
        /// A line connected to the border, if the player wants those faded.
        /// C mixes in 0.2 of the ink, which on a dark background is darker
        /// than the grid. Classic keeps that.
        Grounded => Derived(Background, Mix(Ink, 0.3)),
    }
}

/// A diagonal line in a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Slash {
    /// `\`, C's -1.
    Back,
    /// `/`, C's +1.
    Forward,
}

impl Slash {
    const fn other(self) -> Self {
        match self {
            Self::Back => Self::Forward,
            Self::Forward => Self::Back,
        }
    }

    const fn letter(self) -> char {
        match self {
            Self::Back => '\\',
            Self::Forward => '/',
        }
    }

    /// The two points it connects in square (`x`, `y`) of a grid `w` squares
    /// wide.
    const fn ends(self, w: usize, x: usize, y: usize) -> (usize, usize) {
        let top_left = y * (w + 1) + x;
        let bottom_left = top_left + w + 1;
        match self {
            Self::Back => (top_left, bottom_left + 1),
            Self::Forward => (top_left + 1, bottom_left),
        }
    }
}

impl fmt::Display for Slash {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}", self.letter())
    }
}

/// The squares around point (`x`, `y`), in order, and the slash in each that
/// touches the point.
fn touching(w: usize, h: usize, x: usize, y: usize) -> impl Iterator<Item = (usize, Slash)> {
    [
        (x > 0 && y > 0).then(|| ((y - 1) * w + x - 1, Slash::Back)),
        (x > 0 && y < h).then(|| (y * w + x - 1, Slash::Forward)),
        (x < w && y < h).then(|| (y * w + x, Slash::Back)),
        (x < w && y > 0).then(|| ((y - 1) * w + x, Slash::Forward)),
    ]
    .into_iter()
    .flatten()
}

/// How hard a puzzle is: the solver techniques it needs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// Counting the lines around a number, and avoiding loops.
    Easy,
    /// Also finding squares that must have the same line, and avoiding parts
    /// cut off from the border, which need a loop around them.
    Hard,
}

impl Difficulty {
    const ALL: [Self; 2] = [Self::Easy, Self::Hard];
    const NAMES: &'static [&'static str] = &["Easy", "Hard"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The letter in parameter strings.
    const fn letter(self) -> char {
        match self {
            Self::Easy => 'e',
            Self::Hard => 'h',
        }
    }
}

/// Slant's parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// Width in squares, at least 2.
    pub w: i32,
    /// Height in squares, at least 2.
    pub h: i32,
    /// What it takes to solve the puzzle.
    pub difficulty: Difficulty,
}

impl Params {
    /// The number of points: one more than squares each way.
    fn points(&self) -> usize {
        (self.w as usize + 1) * (self.h as usize + 1)
    }
}

/// What a move does to one square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Op {
    /// The line it draws, or `None` to empty the square.
    pub slash: Option<Slash>,
    /// The square's column and row.
    pub square: (i32, i32),
}

/// A move: steps such as `/3,4`, `\3,4` or `C3,4` (empty the square),
/// separated by semicolons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    /// Whether it is the solver's: `S` before the steps.
    pub solve: bool,
    /// The steps, in order.
    pub ops: Vec<Op>,
}

/// A position.
#[derive(Clone, Debug)]
pub struct State {
    /// Width in squares.
    w: usize,
    /// Height in squares.
    h: usize,
    /// Per point.
    clues: Rc<[Option<u8>]>,
    /// Per square.
    grid: Vec<Option<Slash>>,
    /// What the lines are like, as of the last move.
    findings: Findings,
    completed: bool,
    /// Solve was used (no completion flash).
    used_solve: bool,
}

/// What [`State::check`] finds out about a position (C's `errors`).
#[derive(Clone, Debug)]
struct Findings {
    /// Per square, whether its line is part of a loop.
    in_loop: Vec<bool>,
    /// Per square, whether its line is connected to the border.
    grounded: Vec<bool>,
    /// Per point, whether its number can't be right any more.
    wrong_clue: Vec<bool>,
}

impl State {
    fn index(&self, (x, y): (i32, i32)) -> usize {
        y as usize * self.w + x as usize
    }

    /// Every square and its index, row by row.
    fn squares(&self) -> impl Iterator<Item = (usize, (usize, usize))> + use<> {
        let w = self.w;
        (0..self.grid.len()).map(move |i| (i, (i % w, i / w)))
    }

    /// Looks for loops, wrong clues and lines connected to the border.
    /// Returns whether the puzzle is solved.
    #[doc(alias = "check_completion")]
    fn check(&mut self) -> bool {
        let (w, h) = (self.w, self.h);
        let points = self.clues.len();
        let coords = |point: usize| (point % (w + 1), point / (w + 1));

        let mut connected = Dsf::new(points);
        for point in 0..points {
            let (x, y) = coords(point);
            if x == 0 || x == w || y == 0 || y == h {
                connected.union(point, 0);
            }
        }
        for (i, (x, y)) in self.squares() {
            if let Some(slash) = self.grid[i] {
                let (a, b) = slash.ends(w, x, y);
                connected.union(a, b);
            }
        }

        // Which edges are in loops doesn't depend on the order of a point's
        // neighbours.
        let mut finder = LoopFinder::new();
        let has_loop = finder.run(points, |point| {
            let (x, y) = coords(point);
            let grid = &self.grid;
            touching(w, h, x, y)
                .filter(move |&(square, slash)| grid[square] == Some(slash))
                .map(move |(square, slash)| {
                    let (a, b) = slash.ends(w, square % w, square / w);
                    if a == point { b } else { a }
                })
        });

        for (i, (x, y)) in self.squares() {
            let ends = self.grid[i].map(|slash| slash.ends(w, x, y));
            self.findings.grounded[i] = ends.is_some_and(|(a, _)| connected.same_set(a, 0));
            self.findings.in_loop[i] = ends.is_some_and(|(a, b)| finder.is_loop_edge(a, b));
        }

        for (point, clue) in self.clues.iter().enumerate() {
            let (x, y) = coords(point);
            self.findings.wrong_clue[point] = clue.is_some_and(|clue| {
                // The lines there are, and those there still can be.
                let (mut lines, mut most) = (0, 0);
                for (square, slash) in touching(w, h, x, y) {
                    lines += u8::from(self.grid[square] == Some(slash));
                    most += u8::from(self.grid[square] != Some(slash.other()));
                }
                lines > clue || most < clue
            });
        }

        !has_loop && !self.findings.wrong_clue.contains(&true) && !self.grid.contains(&None)
    }
}

/// The keyboard cursor and the preferences.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ui {
    cursor: (i32, i32),
    cursor_visible: bool,
    /// Whether the left button starts with `/`, and the right with `\`.
    swap_buttons: bool,
    /// Whether lines connected to the border are faded.
    fade_grounded: bool,
}

/// One pixel at the edge of a square, where the line of a neighbour ends.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Dot {
    /// A neighbour's line ends there.
    drawn: bool,
    /// A line in a loop ends there.
    error: bool,
    /// A faded line ends there.
    faded: bool,
}

impl Dot {
    /// Adds the end of a neighbour's line.
    fn add(&mut self, line: Line) {
        self.drawn = true;
        self.add_own(line);
    }

    /// Adds the end of the square's own line.
    fn add_own(&mut self, line: Line) {
        self.error |= line.in_loop;
        self.faded |= line.faded;
    }
}

/// The line in a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Line {
    slash: Slash,
    /// It is part of a loop.
    in_loop: bool,
    /// It is faded.
    faded: bool,
}

impl Line {
    /// Its colour, given that of ordinary lines there.
    const fn colour(self, normal: Col) -> Col {
        if self.in_loop {
            Col::Error
        } else if self.faded {
            Col::Grounded
        } else {
            normal
        }
    }
}

/// How a square looks. There is also one for each square around the grid,
/// which has parts of the clues on the border.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Look {
    line: Option<Line>,
    cursor: bool,
    flash: bool,
    /// The left edge's pixel below the top one.
    left_top: Dot,
    /// The left edge's bottom pixel.
    left_bottom: Dot,
    /// The top edge's pixel right of the first.
    top_left: Dot,
    /// The top edge's last pixel.
    top_right: Dot,
    /// The pixel in the top left corner.
    corner: Dot,
    /// Whether the clue at each corner is wrong: top left, top right, bottom
    /// left and bottom right.
    wrong_clues: [bool; 4],
    /// The lines in this square and the ones around it, whose ends reach into
    /// this one on large tiles. Always empty on small tiles.
    around: [[Option<Line>; 3]; 3],
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    tilesize: i32,
    /// Per square, including those around the grid, what was last drawn
    /// there, or `None` if nothing was.
    looks: Vec<Option<Look>>,
}

impl DrawState {
    /// The left or top edge in pixels of a column or row.
    #[doc(alias = "COORD")]
    const fn coord(&self, x: i32) -> i32 {
        x * self.tilesize + self.tilesize
    }

    /// The width of the grid's lines and the circles. Up to 48 pixels a tile
    /// it is C's, one pixel.
    const fn thin(&self) -> i32 {
        (self.tilesize + 47) / 48
    }

    /// The width of the lines in the squares on tiles larger than 48 pixels:
    /// as wide for the tile as C's are at 32. Smaller tiles have C's lines.
    fn thick(&self) -> Option<f32> {
        (self.thin() > 1).then_some(self.tilesize as f32 / 13.0)
    }

    /// The column or row a pixel is in; negative outside the grid.
    #[doc(alias = "FROMCOORD")]
    const fn square_at(&self, x: i32) -> i32 {
        x / self.tilesize - 1
    }
}

/// The Slant puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Slant;

impl Game for Slant {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Slant";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            w: 8,
            h: 8,
            difficulty: Difficulty::Easy,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (w, h) in [(5, 5), (8, 8), (12, 10)] {
            for difficulty in Difficulty::ALL {
                menu.add_preset(
                    format!("{w}x{h} {}", difficulty.name()),
                    Params { w, h, difficulty },
                );
            }
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let mut s = s.as_bytes();
        params.w = atoi(s);
        params.h = params.w;
        s = skip_digits(s);
        if let Some(rest) = s.strip_prefix(b"x") {
            params.h = atoi(rest);
            s = skip_digits(rest);
        }
        if let [b'd', letter, ..] = s
            && let Some(difficulty) = Difficulty::ALL
                .into_iter()
                .find(|d| d.letter() == char::from(*letter))
        {
            params.difficulty = difficulty;
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut out = format!("{}x{}", params.w, params.h);
        if full {
            out.push('d');
            out.push(params.difficulty.letter());
        }
        out
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::choices("Difficulty", Difficulty::NAMES, params.difficulty as usize),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        let values: Vec<_> = config.iter().map(|item| &item.value).collect();
        if let [
            ConfigValue::String(w),
            ConfigValue::String(h),
            ConfigValue::Choices { selected, .. },
        ] = values[..]
            && let Some(&difficulty) = Difficulty::ALL.get(*selected)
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
        if params.w < 2 || params.h < 2 {
            return Err(GameError::new("Width and height must both be at least two"));
        }
        if params.w > i32::MAX / params.h {
            return Err(GameError::new(
                "Width times height must not be unreasonably large",
            ));
        }
        Ok(())
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let (w, h) = (params.w as usize, params.h as usize);
        let (clues, solution) = generator::generate(w, h, params.difficulty, rng);
        NewDesc {
            aux: Some(solution.into_iter().map(Slash::letter).collect()),
            ..NewDesc::new(encode_clues(&clues))
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let mut points = 0;
        for c in desc.bytes() {
            points += match c {
                b'a'..=b'z' => usize::from(c - b'a') + 1,
                b'0'..=b'4' => 1,
                _ => return Err(GameError::new("Invalid character in game description")),
            };
        }
        match points.cmp(&params.points()) {
            std::cmp::Ordering::Less => Err(GameError::new("Not enough data to fill grid")),
            std::cmp::Ordering::Equal => Ok(()),
            std::cmp::Ordering::Greater => Err(GameError::new("Too much data to fit in grid")),
        }
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let (w, h) = (params.w as usize, params.h as usize);
        let mut clues = Vec::with_capacity(params.points());
        for c in desc.bytes() {
            match c {
                b'a'..=b'z' => clues.extend((b'a'..=c).map(|_| None)),
                _ => clues.push(c.checked_sub(b'0')),
            }
        }
        clues.resize(params.points(), None);
        State {
            w,
            h,
            grid: vec![None; w * h],
            findings: Findings {
                in_loop: vec![false; w * h],
                grounded: vec![false; w * h],
                wrong_clue: vec![false; clues.len()],
            },
            clues: clues.into(),
            completed: false,
            used_solve: false,
        }
    }

    // C: slant.c, solve_game()
    fn solve(original: &State, _current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        let squares = original.grid.len();
        // As in C, anything but a backslash is a forward slash. Only a
        // damaged save file has less than a line per square.
        let known = aux.and_then(|aux| aux.as_bytes().get(..squares));
        let solution: Vec<_> = if let Some(aux) = known {
            aux.iter()
                .map(|&c| {
                    Some(if c == b'\\' {
                        Slash::Back
                    } else {
                        Slash::Forward
                    })
                })
                .collect()
        } else {
            let (outcome, grid) = solve(
                original.w,
                original.h,
                &original.clues,
                Difficulty::Hard,
                &mut SolverLog::quiet(),
            );
            match outcome {
                Outcome::Solved => grid,
                Outcome::Impossible => {
                    return Err(GameError::new("This puzzle is not self-consistent"));
                }
                Outcome::Unsure => {
                    return Err(GameError::new(
                        "Unable to find a unique solution for this puzzle",
                    ));
                }
            }
        };
        let ops = original
            .squares()
            .zip(solution)
            .map(|((_, (x, y)), slash)| Op {
                slash,
                square: (x as i32, y as i32),
            })
            .collect();
        Ok(Move { solve: true, ops })
    }

    fn text_format(state: &State) -> Option<String> {
        let (w, h) = (state.w, state.h);
        let mut out = String::with_capacity((2 * h + 1) * (2 * w + 2));
        for (y, clues) in state.clues.chunks(w + 1).enumerate() {
            for (x, clue) in clues.iter().enumerate() {
                if x > 0 {
                    out.push('-');
                }
                out.push(clue.map_or('+', digit));
            }
            out.push('\n');
            if y < h {
                for slash in &state.grid[y * w..(y + 1) * w] {
                    out.push('|');
                    out.push(slash.map_or(' ', Slash::letter));
                }
                out.push_str("|\n");
            }
        }
        Some(out)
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
            swap_buttons: env_bool("SLANT_SWAP_BUTTONS").unwrap_or(false),
            fade_grounded: false,
        }
    }

    fn prefs(ui: &Ui) -> Vec<ConfigItem> {
        vec![
            ConfigItem {
                name: "Mouse button order",
                keyword: Some("left-button"),
                value: ConfigValue::Choices {
                    names: &["Left \\, right /", "Left /, right \\"],
                    keywords: Some(&["\\", "/"]),
                    selected: usize::from(ui.swap_buttons),
                },
            },
            ConfigItem {
                name: "Fade grounded components",
                keyword: Some("fade-grounded"),
                value: ConfigValue::Bool(ui.fade_grounded),
            },
        ]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        if let Some(order) = config.first().and_then(ConfigItem::selected) {
            ui.swap_buttons = order != 0;
        }
        if let Some(fade) = config.get(1).and_then(ConfigItem::as_bool) {
            ui.fade_grounded = fade;
        }
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        if !ui.cursor_visible || !button.mods.is_empty() {
            return None;
        }
        let forwards = match button.kind {
            ButtonKind::Cursor(CursorKey::Select) => true,
            ButtonKind::Cursor(CursorKey::Select2) => false,
            _ => return None,
        };
        Some(match next(state.grid[state.index(ui.cursor)], forwards) {
            None => "Blank",
            Some(Slash::Back) => "\\",
            Some(Slash::Forward) => "/",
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
        // C compares the whole code, so a button with a modifier is unused.
        if !button.mods.is_empty() {
            return MoveResult::Unused;
        }
        let (w, h) = (state.w as i32, state.h as i32);
        let (square, slash) = match button.kind {
            ButtonKind::Mouse(
                mouse @ (MouseButton::Left | MouseButton::Right),
                MouseAction::Press,
            ) => {
                let square = (ds.square_at(x), ds.square_at(y));
                if !(0..w).contains(&square.0) || !(0..h).contains(&square.1) {
                    return MoveResult::Unused;
                }
                ui.cursor_visible = false;
                let forwards = (mouse == MouseButton::Left) != ui.swap_buttons;
                (square, next(state.grid[state.index(square)], forwards))
            }
            ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) => {
                if !ui.cursor_visible {
                    ui.cursor_visible = true;
                    return MoveResult::UiUpdate;
                }
                let there = state.grid[state.index(ui.cursor)];
                (ui.cursor, next(there, key == CursorKey::Select))
            }
            ButtonKind::Cursor(_) => {
                let (x, y) = (&mut ui.cursor.0, &mut ui.cursor.1);
                return move_cursor(button, x, y, w, h, false, Some(&mut ui.cursor_visible));
            }
            ButtonKind::Key(key @ ('\\' | '/' | '\u{8}')) => {
                let slash = match key {
                    '\\' => Some(Slash::Back),
                    '/' => Some(Slash::Forward),
                    _ => None,
                };
                if slash == state.grid[state.index(ui.cursor)] {
                    return MoveResult::NoEffect;
                }
                (ui.cursor, slash)
            }
            _ => return MoveResult::Unused,
        };
        MoveResult::Move(Move {
            solve: false,
            ops: vec![Op { slash, square }],
        })
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        state.used_solve |= mv.solve;
        for op in &mv.ops {
            if !contains(&state, op.square) {
                return None;
            }
            let i = state.index(op.square);
            state.grid[i] = op.slash;
        }
        state.completed |= state.check();
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        if mv.solve {
            out.push('S');
        }
        for (i, op) in mv.ops.iter().enumerate() {
            if i > 0 || mv.solve {
                out.push(';');
            }
            let letter = op.slash.map_or('C', Slash::letter);
            let _ = write!(out, "{letter}{},{}", op.square.0, op.square.1);
        }
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        let mut mv = Move {
            solve: false,
            ops: Vec::new(),
        };
        // As in C, there can be no steps at all, an `S` can come anywhere, and
        // a semicolon at the end.
        let mut rest = text.as_bytes();
        while let Some((letter, after)) = rest.split_first() {
            let slash = match letter {
                b'S' => {
                    mv.solve = true;
                    rest = next_step(after)?;
                    continue;
                }
                b'\\' => Some(Slash::Back),
                b'/' => Some(Slash::Forward),
                b'C' => None,
                _ => return Err(MoveParseError),
            };
            let (x, after) = scan_int(after).ok_or(MoveParseError)?;
            let after = after.strip_prefix(b",").ok_or(MoveParseError)?;
            let (y, after) = scan_int(after).ok_or(MoveParseError)?;
            if !contains(state, (x, y)) {
                return Err(MoveParseError);
            }
            mv.ops.push(Op {
                slash,
                square: (x, y),
            });
            rest = next_step(after)?;
        }
        Ok(mv)
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let pixels = |squares: i32| 2 * tilesize + squares * tilesize + 1;
        (pixels(params.w), pixels(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState {
            tilesize: 0,
            looks: vec![None; (state.w + 2) * (state.h + 2)],
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
    }

    // C: slant.c, game_redraw()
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
        let flashing = flash_time > 0.0 && (flash_time * 3.0 / FLASH_TIME) as i32 != 1;
        let looks = looks(state, ui, flashing, ds.thick().is_some());
        for (i, look) in looks.into_iter().enumerate() {
            if ds.looks[i] != Some(look) {
                let (x, y) = (i % (state.w + 2), i / (state.w + 2));
                draw_square(dr, ds, state, (x as i32 - 1, y as i32 - 1), &look);
                ds.looks[i] = Some(look);
            }
        }
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if !old.completed && new.completed && !old.used_solve && !new.used_solve {
            FLASH_TIME
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        ui.cursor_visible.then(|| Rect {
            x: ds.coord(ui.cursor.0),
            y: ds.coord(ui.cursor.1),
            w: ds.tilesize,
            h: ds.tilesize,
        })
    }
}

fn contains(state: &State, (x, y): (i32, i32)) -> bool {
    (0..state.w as i32).contains(&x) && (0..state.h as i32).contains(&y)
}

/// The digit of a clue, which is at most 4.
fn digit(clue: u8) -> char {
    char::from(b'0' + clue)
}

/// The rest of a move after a step, which a semicolon ends unless it is the
/// last.
fn next_step(s: &[u8]) -> Result<&[u8], MoveParseError> {
    match s {
        [] => Ok(s),
        [b';', rest @ ..] => Ok(rest),
        _ => Err(MoveParseError),
    }
}

/// What a click makes of a square: from empty to `\` to `/` if `forwards`, or
/// the other way round.
const fn next(there: Option<Slash>, forwards: bool) -> Option<Slash> {
    match (there, forwards) {
        (None, true) | (Some(Slash::Forward), false) => Some(Slash::Back),
        (None, false) | (Some(Slash::Back), true) => Some(Slash::Forward),
        (Some(Slash::Forward), true) | (Some(Slash::Back), false) => None,
    }
}

/// Writes the clues as digits, with letters from `a` to `z` for up to 26
/// points without one.
fn encode_clues(clues: &[Option<u8>]) -> String {
    let mut out = String::new();
    let mut run = 0;
    for clue in clues.iter().map(Some).chain([None]) {
        if let Some(None) = clue {
            run += 1;
            continue;
        }
        while run > 0 {
            let letter = run.min(26);
            out.push(char::from(b'a' - 1 + letter as u8));
            run -= letter;
        }
        if let Some(&Some(clue)) = clue {
            out.push(digit(clue));
        }
    }
    out
}

/// How every square of the grid and around it looks, row by row.
fn looks(state: &State, ui: &Ui, flashing: bool, large: bool) -> Vec<Look> {
    let columns = state.w + 2;
    let mut looks = vec![Look::default(); columns * (state.h + 2)];
    for (i, (x, y)) in state.squares() {
        // This square, and those to the right, below and both.
        let here = (y + 1) * columns + x + 1;
        let (right, below) = (here + 1, here + columns);

        let look = &mut looks[here];
        look.cursor = ui.cursor_visible && ui.cursor == (x as i32, y as i32);
        look.flash = flashing;
        let Some(slash) = state.grid[i] else { continue };
        let line = Line {
            slash,
            in_loop: state.findings.in_loop[i],
            faded: ui.fade_grounded && state.findings.grounded[i],
        };
        look.line = Some(line);
        match slash {
            Slash::Back => {
                for dot in [&mut look.left_top, &mut look.top_left, &mut look.corner] {
                    dot.add_own(line);
                }
                looks[below].top_right.add(line);
                looks[right].left_bottom.add(line);
                looks[below + 1].corner.add(line);
            }
            Slash::Forward => {
                look.left_bottom.add_own(line);
                look.top_right.add_own(line);
                looks[right].left_top.add(line);
                looks[right].corner.add(line);
                looks[below].top_left.add(line);
                looks[below].corner.add(line);
            }
        }
    }
    for (point, _) in state
        .findings
        .wrong_clue
        .iter()
        .enumerate()
        .filter(|w| *w.1)
    {
        let (x, y) = (point % (state.w + 1), point / (state.w + 1));
        let above_left = y * columns + x;
        let (above, left) = (above_left + 1, above_left + columns);
        for (corner, square) in [left + 1, left, above, above_left].into_iter().enumerate() {
            looks[square].wrong_clues[corner] = true;
        }
    }
    if large {
        let lines: Vec<_> = looks.iter().map(|look| look.line).collect();
        for (i, look) in looks.iter_mut().enumerate() {
            // The outermost squares are empty, so it doesn't matter that some
            // of these wrap round to another row.
            for (row, start) in look.around.iter_mut().zip([0, columns, 2 * columns]) {
                for (there, x) in row.iter_mut().zip(start..) {
                    *there = (i + x)
                        .checked_sub(columns + 1)
                        .and_then(|i| *lines.get(i)?);
                }
            }
        }
    }
    looks
}

/// Draws a square of the grid or around it, with its share of the clues at its
/// corners.
#[doc(alias = "draw_tile")]
fn draw_square(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    state: &State,
    (x, y): (i32, i32),
    look: &Look,
) {
    let ts = ds.tilesize;
    let (w, h) = (state.w as i32, state.h as i32);
    let (left, top) = (ds.coord(x), ds.coord(y));

    dr.clip(left, top, ts, ts);
    let background = if look.flash {
        Col::Grid
    } else if look.cursor {
        Col::Cursor
    } else if look.line.is_some() {
        Col::FilledSquare
    } else {
        Col::Background
    };
    dr.rect(left, top, ts, ts, background);

    if let Some(thick) = ds.thick() {
        draw_large_lines(dr, ds, (w, h), (x, y), look, thick);
    } else {
        draw_small_lines(dr, ds, (w, h), (x, y), look);
    }

    for (corner, (px, py)) in [(x, y), (x + 1, y), (x, y + 1), (x + 1, y + 1)]
        .into_iter()
        .enumerate()
    {
        if (0..=w).contains(&px) && (0..=h).contains(&py) {
            let clue = state.clues[py as usize * (state.w + 1) + px as usize];
            draw_clue(dr, ds, (px, py), clue, look.wrong_clues[corner]);
        }
    }

    dr.unclip();
    dr.update(left, top, ts, ts);
}

/// The colour of the ordinary lines that meet at a point, and of the circle
/// round its number.
const fn slant_colour(x: i32, y: i32) -> Col {
    if (x ^ y) & 1 == 1 {
        Col::Slant1
    } else {
        Col::Slant2
    }
}

/// Draws the grid's lines and those in the squares as C does: one pixel wide,
/// and three lines of one pixel each.
fn draw_small_lines(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (w, h): (i32, i32),
    (x, y): (i32, i32),
    look: &Look,
) {
    let ts = ds.tilesize;
    let (left, top, right, bottom) = (ds.coord(x), ds.coord(y), ds.coord(x + 1), ds.coord(y + 1));
    let (back, forward) = (slant_colour(x, y), slant_colour(x + 1, y));

    // The lines around it. Squares around the grid have only those of the
    // squares next to them.
    let (in_columns, in_rows) = ((0..w).contains(&x), (0..h).contains(&y));
    if in_columns && y >= 0 {
        dr.rect(left, top, ts + 1, 1, Col::Grid);
    }
    if in_columns && y < h {
        dr.rect(left, bottom, ts + 1, 1, Col::Grid);
    }
    if in_rows && x >= 0 {
        dr.rect(left, top, 1, ts + 1, Col::Grid);
    }
    if in_rows && x < w {
        dr.rect(right, top, 1, ts + 1, Col::Grid);
    }
    if !in_columns && !in_rows {
        let corner_x = if x < 0 { right } else { left };
        let corner_y = if y < 0 { bottom } else { top };
        dr.rect(corner_x, corner_y, 1, 1, Col::Grid);
    }

    let slash = look.line.map(|line| line.slash);
    let colour = |normal| look.line.map_or(normal, |line| line.colour(normal));
    match slash {
        Some(Slash::Back) => {
            let colour = colour(back);
            dr.line(left, top, right, bottom, colour);
            dr.line(left + 1, top, right, bottom - 1, colour);
            dr.line(left, top + 1, right - 1, bottom, colour);
        }
        Some(Slash::Forward) => {
            let colour = colour(forward);
            dr.line(right, top, left, bottom, colour);
            dr.line(right - 1, top, left, bottom - 1, colour);
            dr.line(right, top + 1, left + 1, bottom, colour);
        }
        None => {}
    }

    // The ends of the neighbours' lines, which the grid's lines cover.
    let is = |own| slash == Some(own);
    for (dot, own, x, y, colour) in [
        (look.left_top, is(Slash::Back), left, top + 1, back),
        (
            look.left_bottom,
            is(Slash::Forward),
            left,
            bottom - 1,
            forward,
        ),
        (look.top_left, is(Slash::Back), left + 1, top, back),
        (look.top_right, is(Slash::Forward), right - 1, top, forward),
        (look.corner, is(Slash::Back), left, top, back),
    ] {
        if dot.drawn || own {
            // C doesn't fade these.
            let colour = if dot.error {
                Col::Error
            } else if dot.faded {
                Col::Grounded
            } else {
                colour
            };
            dr.rect(x, y, 1, 1, colour);
        }
    }
}

/// Draws the grid's lines and those in the squares wide enough for large
/// tiles. The latter have round ends.
fn draw_large_lines(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (w, h): (i32, i32),
    (x, y): (i32, i32),
    look: &Look,
    thick: f32,
) {
    // Whole lines, of which only the part in the square gets drawn.
    let thin = ds.thin();
    let start = |point: i32| ds.coord(point) - thin / 2;
    for column in [x, x + 1] {
        if (0..=w).contains(&column) {
            let length = h * ds.tilesize + thin;
            dr.rect(start(column), start(0), thin, length, Col::Grid);
        }
    }
    for row in [y, y + 1] {
        if (0..=h).contains(&row) {
            let length = w * ds.tilesize + thin;
            dr.rect(start(0), start(row), length, thin, Col::Grid);
        }
    }

    let middle = |point: i32| start(point) as f32 + thin as f32 / 2.0;
    // Loops on top, where they meet other lines.
    for in_loop in [false, true] {
        for (y, row) in (y - 1..).zip(&look.around) {
            for (x, line) in (x - 1..).zip(row) {
                let Some(line) = line.filter(|line| line.in_loop == in_loop) else {
                    continue;
                };
                // Its columns at the top and at the bottom.
                let (x1, x2) = match line.slash {
                    Slash::Back => (x, x + 1),
                    Slash::Forward => (x + 1, x),
                };
                let colour = line.colour(slant_colour(x1, y));
                let (y1, y2) = (middle(y), middle(y + 1));
                dr.thick_line(thick, middle(x1), y1, middle(x2), y2, colour);
            }
        }
    }
}

/// Draws the number at a point, if it has one.
fn draw_clue(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    clue: Option<u8>,
    wrong: bool,
) {
    let Some(clue) = clue else { return };
    let outline = slant_colour(x, y);
    let (cx, cy) = (ds.coord(x), ds.coord(y));
    let (radius, thin) = (ds.tilesize / 3, ds.thin());
    if thin > 1 {
        dr.circle(cx, cy, radius, Some(outline), outline);
        dr.circle(
            cx,
            cy,
            radius - thin,
            Some(Col::Background),
            Col::Background,
        );
    } else {
        dr.circle(cx, cy, radius, Some(Col::Background), outline);
    }
    dr.text(
        cx,
        cy,
        FontType::Variable,
        ds.tilesize / 2,
        Align::CENTRE,
        if wrong { Col::Error } else { Col::Ink },
        digit(clue).encode_utf8(&mut [0; 4]),
    );
}
