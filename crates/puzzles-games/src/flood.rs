//! Port of third_party/puzzles-c/flood.c (upstream 616da16).
//!
//! Make the grid a single colour within the move limit. Each move fills the
//! region that holds the top left square with another colour, joining it to
//! its neighbours of that colour. Click a square, or press Enter on the
//! cursor, to fill with that square's colour. Solve changes nothing on the
//! grid: it marks the squares the next move of a solution would reach, and
//! Space plays that move.
//!
//! Where C reads a buffer it never filled (Solve on a typed-in grid that is
//! a single colour from the start), Solve says that the puzzle is already
//! solved.

use std::cmp::Reverse;
use std::fmt::Write as _;
use std::rc::Rc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
use puzzles_core::config::ConfigItem;
use puzzles_core::drawing::Drawing;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

const PREFERRED_TILE_SIZE: i32 = 32;
/// The most colours a puzzle can have: as many as the palette holds.
const MAX_COLOURS: u8 = 10;
/// How many moves ahead the solver looks.
const RECURSION_DEPTH: usize = 3;
/// Seconds per frame of the flash after winning.
const VICTORY_FLASH_FRAME: f32 = 0.03;
/// Seconds per frame of the flash after running out of moves.
const DEFEAT_FLASH_FRAME: f32 = 0.10;

puzzles_core::palette! {
    /// Flood's colours: ten for the squares, the lines between regions, and
    /// the marks drawn on squares of any colour.
    ///
    /// C draws the marks in the lines' colour. They are not the `Cursor` and
    /// `Hint` roles, which a theme picks to stand out from its background,
    /// not from ten other colours.
    pub enum Col {
        Background => Role(Background),
        /// The lines between regions, the frame, and the squares while they
        /// flash after running out of moves.
        Separator => Role(Grid),
        Colour1 => Series(Pieces, 0),
        Colour2 => Series(Pieces, 1),
        Colour3 => Series(Pieces, 2),
        Colour4 => Series(Pieces, 3),
        Colour5 => Series(Pieces, 4),
        Colour6 => Series(Pieces, 5),
        Colour7 => Series(Pieces, 6),
        Colour8 => Series(Pieces, 7),
        Colour9 => Series(Pieces, 8),
        Colour10 => Series(Pieces, 9),
        Highlight => Role(Highlight),
        Lowlight => Role(Lowlight),
        /// The cursor's outline (C's `COL_SEPARATOR`).
        Cursor => Specific("cursor"),
        /// The dot on the squares the solution fills next (C's
        /// `COL_SEPARATOR`).
        NextMove => Specific("next_move"),
    }
}

/// The palette entries of the squares' colours, in order.
const SQUARE_COLOURS: [Col; MAX_COLOURS as usize] = [
    Col::Colour1,
    Col::Colour2,
    Col::Colour3,
    Col::Colour4,
    Col::Colour5,
    Col::Colour6,
    Col::Colour7,
    Col::Colour8,
    Col::Colour9,
    Col::Colour10,
];

/// Flood's parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// Width in squares.
    pub w: i32,
    /// Height in squares.
    pub h: i32,
    /// How many colours the squares have, 3 to 10.
    pub colours: i32,
    /// How many more moves the player gets than the solver needs.
    pub leniency: i32,
}

/// A colour per square, row by row. The square that moves fill from is the
/// first one.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Grid {
    w: usize,
    squares: Vec<u8>,
}

impl Grid {
    /// The colour of the region that moves fill.
    fn current(&self) -> u8 {
        self.squares[0]
    }

    fn at(&self, x: i32, y: i32) -> Option<u8> {
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        if x >= self.w {
            return None;
        }
        self.squares.get(y * self.w + x).copied()
    }

    /// The squares that share an edge with square `i`.
    fn neighbours(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        let x = i % self.w;
        [
            (x + 1 < self.w).then_some(i + 1),
            (i + self.w < self.squares.len()).then_some(i + self.w),
            (x > 0).then(|| i - 1),
            i.checked_sub(self.w),
        ]
        .into_iter()
        .flatten()
    }

    /// Fills the first square's region with another colour. `queue` is
    /// scratch space.
    fn fill(&mut self, colour: u8, queue: &mut Vec<usize>) {
        let old = self.current();
        if old == colour {
            return;
        }
        self.squares[0] = colour;
        queue.clear();
        queue.push(0);
        while let Some(i) = queue.pop() {
            for next in self.neighbours(i) {
                if self.squares[next] == old {
                    self.squares[next] = colour;
                    queue.push(next);
                }
            }
        }
    }

    #[doc(alias = "completed")]
    fn is_one_colour(&self) -> bool {
        self.squares.iter().all(|&c| c == self.current())
    }
}

/// How good a position is for the solver: the smaller, the better.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum Outlook {
    /// Won, after this many moves on top of the first.
    Won(usize),
    /// Not won yet.
    Open {
        /// Fills needed to reach the farthest square, plus one.
        distance: usize,
        /// Squares at that distance.
        farthest: usize,
        /// Squares in the region that moves fill.
        controlled: Reverse<usize>,
    },
}

/// The solver, with its scratch space.
#[doc(alias = "solver_scratch")]
struct Solver {
    colours: u8,
    seen: Vec<bool>,
    level: Vec<usize>,
    queue: Vec<usize>,
    /// The position tried at each depth of the recursion.
    tried: [Grid; RECURSION_DEPTH],
}

impl Solver {
    fn new(grid: &Grid, colours: u8) -> Self {
        Self {
            colours,
            seen: vec![false; grid.squares.len()],
            level: Vec::new(),
            queue: Vec::new(),
            tried: std::array::from_fn(|_| grid.clone()),
        }
    }

    /// Finds the squares farthest from the first one, counting how many
    /// times the colour changes on the way there.
    #[doc(alias = "search")]
    fn survey(&mut self, grid: &Grid) -> Outlook {
        self.seen.fill(false);
        self.seen[0] = true;
        self.level.clear();
        self.level.push(0);
        let mut remaining = grid.squares.len();
        let mut distance = 0;
        let mut controlled = 0;
        loop {
            // The squares at this distance, from those that border the last.
            let mut done = 0;
            while let Some(&i) = self.level.get(done) {
                done += 1;
                for next in grid.neighbours(i) {
                    if !self.seen[next] && grid.squares[next] == grid.squares[i] {
                        self.seen[next] = true;
                        self.level.push(next);
                    }
                }
            }
            distance += 1;
            if distance == 1 {
                controlled = done;
            }
            remaining -= done;
            if remaining == 0 {
                return Outlook::Open {
                    distance,
                    farthest: done,
                    controlled: Reverse(controlled),
                };
            }
            std::mem::swap(&mut self.level, &mut self.queue);
            self.level.clear();
            for &i in &self.queue {
                for next in grid.neighbours(i) {
                    if !self.seen[next] {
                        self.seen[next] = true;
                        self.level.push(next);
                    }
                }
            }
        }
    }

    /// Picks the move that leaves the best position [`RECURSION_DEPTH`]
    /// moves on, the first of several as good. `None` if the grid is one
    /// colour and there is no other.
    #[doc(alias("choosemove", "choosemove_recurse"))]
    fn best_move(&mut self, grid: &Grid, depth: usize) -> Option<(Outlook, u8)> {
        let mut best: Option<(Outlook, u8)> = None;
        for colour in (0..self.colours).filter(|&c| c != grid.current()) {
            let empty = Grid {
                w: grid.w,
                squares: Vec::new(),
            };
            let mut tried = std::mem::replace(&mut self.tried[depth], empty);
            tried.squares.copy_from_slice(&grid.squares);
            tried.fill(colour, &mut self.queue);
            let outlook = if tried.is_one_colour() {
                Some(Outlook::Won(depth))
            } else if depth + 1 < RECURSION_DEPTH {
                self.best_move(&tried, depth + 1).map(|(o, _)| o)
            } else {
                Some(self.survey(&tried))
            };
            self.tried[depth] = tried;
            let Some(outlook) = outlook else { continue };
            if outlook == Outlook::Won(depth) {
                // Nothing beats winning now.
                return Some((outlook, colour));
            }
            if best.is_none_or(|(b, _)| outlook < b) {
                best = Some((outlook, colour));
            }
        }
        best
    }
}

/// The solver's moves from a position to a grid of one colour, not always
/// the fewest possible. `colours` must be more than every colour in it.
fn solution(grid: &Grid, colours: u8) -> Vec<u8> {
    let mut grid = grid.clone();
    let mut solver = Solver::new(&grid, colours);
    let mut moves = Vec::new();
    while !grid.is_one_colour()
        && let Some((_, colour)) = solver.best_move(&grid, 0)
    {
        grid.fill(colour, &mut solver.queue);
        moves.push(colour);
    }
    moves
}

/// The rest of a solution being shown.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Solution {
    moves: Rc<[u8]>,
    /// The next move's place in `moves`; always inside it.
    pos: usize,
}

impl Solution {
    fn next(&self) -> u8 {
        self.moves[self.pos]
    }

    /// What is left after filling with `colour`: nothing if that strays
    /// from the solution or ends it.
    fn after(self, colour: u8) -> Option<Self> {
        let pos = self.pos + 1;
        (colour == self.next() && pos < self.moves.len()).then_some(Self { pos, ..self })
    }
}

/// A position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    w: i32,
    h: i32,
    /// One more than the highest colour in the description, which can be
    /// fewer than the parameters ask for.
    colours: u8,
    moves: i32,
    move_limit: i32,
    complete: bool,
    grid: Grid,
    /// Solve was used.
    cheated: bool,
    solution: Option<Solution>,
}

impl State {
    /// Whether `moves` can be shown as a solution: at least one move, each
    /// to a colour of the puzzle other than the one before.
    fn accepts_solution(&self, moves: &[u8]) -> bool {
        let mut last = self.grid.current();
        !moves.is_empty()
            && moves
                .iter()
                .all(|&c| c < self.colours && c != std::mem::replace(&mut last, c))
    }
}

/// A move.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// Fill the first square's region with this colour, counted from 0:
    /// `M<colour>`.
    Fill(u8),
    /// Show a solution, given as the colours to fill with:
    /// `S<colour>,<colour>,...`.
    Solve(Rc<[u8]>),
}

/// Which way the game that is flashing ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flash {
    Victory,
    Defeat,
}

/// The keyboard cursor and the kind of flash.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    x: i32,
    y: i32,
    visible: bool,
    flash: Flash,
}

/// The eight directions a square can border another region in, in the order
/// the lines are drawn: left, right, up, down, then the corners.
const BORDERS: [(i32, i32); 8] = [
    (-1, 0),
    (1, 0),
    (0, -1),
    (0, 1),
    (-1, -1),
    (1, -1),
    (-1, 1),
    (1, 1),
];

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Square {
    colour: u8,
    /// The solution's next move fills it.
    next: bool,
    /// Per direction of [`BORDERS`], whether another region or the edge of
    /// the grid is there.
    borders: [bool; 8],
    cursor: bool,
    /// Blacked out by the flash after running out of moves.
    blackout: bool,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    started: bool,
    /// Per square, how it was last drawn, or `None` if it never was.
    squares: Vec<Option<Square>>,
    tilesize: i32,
}

impl DrawState {
    fn border(&self) -> i32 {
        self.tilesize / 2
    }

    fn separator_width(&self) -> i32 {
        self.tilesize / 32
    }

    fn cursor_inset(&self) -> i32 {
        self.tilesize / 8
    }

    fn highlight_width(&self) -> i32 {
        self.tilesize / 10
    }

    /// C's `COORD`.
    fn coord(&self, x: i32) -> i32 {
        x * self.tilesize + self.border()
    }

    /// C's `FROMCOORD`.
    fn tile_at(&self, x: i32) -> i32 {
        (x - self.border() + self.tilesize) / self.tilesize - 1
    }
}

/// The Flood puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Flood;

impl Game for Flood {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Flood";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;
    const WANTS_STATUSBAR: bool = true;

    fn default_params() -> Params {
        Params {
            w: 12,
            h: 12,
            colours: 6,
            leniency: 5,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (title, size, colours, leniency) in [
            ("12x12 Easy", 12, 6, 5),
            ("12x12 Medium", 12, 6, 2),
            ("12x12 Hard", 12, 6, 0),
            ("16x16 Medium", 16, 6, 2),
            ("16x16 Hard", 16, 6, 0),
            ("12x12, 3 colours", 12, 3, 0),
            ("12x12, 4 colours", 12, 4, 0),
        ] {
            menu.add_preset(
                title,
                Params {
                    w: size,
                    h: size,
                    colours,
                    leniency,
                },
            );
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let mut s = s.as_bytes();
        params.w = atoi(s);
        params.h = params.w;
        s = skip_digits(s);
        if let [b'x', rest @ ..] = s {
            params.h = atoi(rest);
            s = skip_digits(rest);
        }
        while let [letter, rest @ ..] = s {
            s = rest;
            let field = match letter {
                b'c' => &mut params.colours,
                b'm' => &mut params.leniency,
                _ => continue,
            };
            *field = atoi(s);
            s = skip_digits(s);
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut out = format!("{}x{}", params.w, params.h);
        if full {
            let _ = write!(out, "c{}m{}", params.colours, params.leniency);
        }
        out
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::string("Colours", params.colours.to_string()),
            ConfigItem::string("Extra moves permitted", params.leniency.to_string()),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        let wrong = || GameError::new("Unexpected configuration fields");
        let [w, h, colours, leniency] = config else {
            return Err(wrong());
        };
        let number = |item: &ConfigItem| {
            Ok::<_, GameError>(atoi(item.as_str().ok_or_else(wrong)?.as_bytes()))
        };
        Ok(Params {
            w: number(w)?,
            h: number(h)?,
            colours: number(colours)?,
            leniency: number(leniency)?,
        })
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        // C multiplies before it checks for overflow, so the order matters.
        let error = if params.w.wrapping_mul(params.h) < 2 {
            "Grid must contain at least two squares"
        } else if params.w < 1 || params.h < 1 {
            "Width and height must be at least one"
        } else if params.w > i32::MAX / params.h {
            "Width times height must not be unreasonably large"
        } else if !(3..=i32::from(MAX_COLOURS)).contains(&params.colours) {
            "Must have between 3 and 10 colours"
        } else if params.leniency < 0 {
            "Leniency must be non-negative"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let mut grid = Grid {
            w: params.w as usize,
            squares: vec![0; params.w as usize * params.h as usize],
        };
        while grid.is_one_colour() {
            for square in &mut grid.squares {
                *square = rng.upto(params.colours as u32) as u8;
            }
        }
        let needed = solution(&grid, params.colours as u8).len() as i32;
        // Where C overflows, the largest limit a description can hold.
        let limit = needed.saturating_add(params.leniency);

        let mut desc: String = grid.squares.iter().map(|&c| digit(c)).collect();
        let _ = write!(desc, ",{limit}");
        NewDesc::new(desc)
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let mut rest = desc.as_bytes();
        for _ in 0..params.w * params.h {
            let error = match rest {
                [b'0'..=b'9', after @ ..] => {
                    rest = after;
                    continue;
                }
                [] => "Not enough data in grid description",
                [b'A'..=b'Z', ..] => "Colour out of range in grid description",
                _ => "Bad character in grid description",
            };
            return Err(GameError::new(error));
        }
        let limit = rest
            .strip_prefix(b",")
            .ok_or_else(|| GameError::new("Expected ',' after grid description"))?;
        if !skip_digits(limit).is_empty() {
            return Err(GameError::new(
                "Badly formatted move limit after grid description",
            ));
        }
        Ok(())
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let (squares, limit) = desc.split_once(',').unwrap_or((desc, ""));
        let squares: Vec<u8> = squares.bytes().map(|c| c.wrapping_sub(b'0')).collect();
        State {
            w: params.w,
            h: params.h,
            colours: squares.iter().max().map_or(0, |&c| c + 1),
            moves: 0,
            move_limit: atoi(limit.as_bytes()),
            complete: false,
            grid: Grid {
                w: params.w as usize,
                squares,
            },
            cheated: false,
            solution: None,
        }
    }

    fn solve(_original: &State, current: &State, _aux: Option<&str>) -> Result<Move, GameError> {
        if current.complete || current.grid.is_one_colour() {
            return Err(GameError::new("Puzzle is already solved"));
        }
        Ok(Move::Solve(solution(&current.grid, current.colours).into()))
    }

    fn text_format(state: &State) -> Option<String> {
        let mut out = String::with_capacity(state.grid.squares.len() + state.h as usize);
        for row in state.grid.squares.chunks(state.grid.w) {
            out.extend(row.iter().map(|&c| digit(c)));
            out.push('\n');
        }
        Some(out)
    }

    fn status(state: &State) -> GameStatus {
        if state.complete && state.moves <= state.move_limit {
            GameStatus::Won
        } else if state.moves >= state.move_limit {
            GameStatus::Lost
        } else {
            GameStatus::Ongoing
        }
    }

    fn new_ui(_state: Option<&State>) -> Ui {
        Ui {
            x: 0,
            y: 0,
            visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
            flash: Flash::Victory,
        }
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        if !button.mods.is_empty() {
            return None;
        }
        match button.kind {
            ButtonKind::Cursor(CursorKey::Select)
                if state.grid.at(ui.x, ui.y) != Some(state.grid.current()) =>
            {
                Some("Fill")
            }
            ButtonKind::Cursor(CursorKey::Select2) if state.solution.is_some() => Some("Advance"),
            _ => None,
        }
    }

    // C: flood.c, interpret_move()
    fn interpret_move(
        state: &State,
        ui: &mut Ui,
        ds: &DrawState,
        x: i32,
        y: i32,
        button: Button,
    ) -> MoveResult<Move> {
        if button.is_cursor_move() {
            let visible = Some(&mut ui.visible);
            return move_cursor(
                button, &mut ui.x, &mut ui.y, state.w, state.h, false, visible,
            );
        }
        if !button.mods.is_empty() {
            return MoveResult::Unused;
        }

        let mut otherwise = MoveResult::NoEffect;
        let colour = match button.kind {
            ButtonKind::Mouse(MouseButton::Left, MouseAction::Press) => {
                if std::mem::take(&mut ui.visible) {
                    otherwise = MoveResult::UiUpdate;
                }
                state.grid.at(ds.tile_at(x), ds.tile_at(y))
            }
            // Even while the cursor is hidden.
            ButtonKind::Cursor(CursorKey::Select) => state.grid.at(ui.x, ui.y),
            ButtonKind::Cursor(CursorKey::Select2) => state.solution.as_ref().map(Solution::next),
            _ => return MoveResult::Unused,
        };
        match colour {
            Some(colour) if colour != state.grid.current() && !state.complete => {
                MoveResult::Move(Move::Fill(colour))
            }
            _ => otherwise,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        match mv {
            &Move::Fill(colour) => {
                if colour >= from.colours || colour == from.grid.current() || from.complete {
                    return None;
                }
                state.grid.fill(colour, &mut Vec::new());
                state.moves += 1;
                state.complete = state.grid.is_one_colour();
                state.solution = state.solution.and_then(|s| s.after(colour));
            }
            Move::Solve(moves) => {
                if !from.accepts_solution(moves) {
                    return None;
                }
                state.cheated = true;
                state.solution = Some(Solution {
                    moves: Rc::clone(moves),
                    pos: 0,
                });
            }
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        match mv {
            Move::Fill(colour) => {
                let _ = write!(out, "M{colour}");
            }
            Move::Solve(moves) => {
                for (i, colour) in moves.iter().enumerate() {
                    let _ = write!(out, "{}{colour}", if i == 0 { 'S' } else { ',' });
                }
            }
        }
    }

    // C: flood.c, execute_move()
    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        if let Some(rest) = text.strip_prefix('M') {
            // `sscanf("%d")`: whatever follows the number is ignored.
            let (colour, _) = scan_int(rest.as_bytes()).ok_or(MoveParseError)?;
            return match u8::try_from(colour) {
                Ok(colour) if colour < state.colours => Ok(Move::Fill(colour)),
                _ => Err(MoveParseError),
            };
        }

        let list = text.strip_prefix('S').ok_or(MoveParseError)?;
        // C reads a missing number as 0, except at the end.
        if list.is_empty() || list.ends_with(',') {
            return Err(MoveParseError);
        }
        let moves = list
            .split(',')
            .map(|number| {
                if !skip_digits(number.as_bytes()).is_empty() {
                    return Err(MoveParseError);
                }
                // C keeps each number in a `char`, so 256 is colour 0.
                u8::try_from(atoi(number.as_bytes()) as i8).map_err(|_| MoveParseError)
            })
            .collect::<Result<Rc<[u8]>, _>>()?;
        if !state.accepts_solution(&moves) {
            return Err(MoveParseError);
        }
        Ok(Move::Solve(moves))
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let border = tilesize / 2;
        (
            border * 2 + tilesize * params.w,
            border * 2 + tilesize * params.h,
        )
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState {
            started: false,
            squares: vec![None; state.grid.squares.len()],
            tilesize: 0,
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
    }

    // C: flood.c, game_redraw()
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
        if !ds.started {
            draw_frame(dr, ds, state);
            ds.started = true;
        }

        let flash = (flash_time > 0.0).then(|| {
            let frame = match ui.flash {
                Flash::Victory => VICTORY_FLASH_FRAME,
                Flash::Defeat => DEFEAT_FLASH_FRAME,
            };
            (ui.flash, (flash_time / frame) as i32)
        });

        // Squares to mark get a colour of their own, so that lines are drawn
        // around them.
        let marked = state.colours;
        let mut grid = state.grid.clone();
        let mut next_colour = 0;
        if let Some(solution) = &state.solution {
            next_colour = solution.next();
            mark_next_move(&mut grid, next_colour, marked);
        }
        if let Some((Flash::Victory, frame)) = flash {
            // The colours spread from the first square, one after another.
            for (i, square) in grid.squares.iter_mut().enumerate() {
                let from_corner = (i % grid.w + i / grid.w) as i32;
                if let Ok(colour) = u8::try_from(frame - from_corner)
                    && colour < state.colours
                {
                    *square = colour;
                }
            }
        }
        let blackout = matches!(flash, Some((Flash::Defeat, frame)) if frame != 1);

        for x in 0..state.w {
            for y in 0..state.h {
                let i = y as usize * grid.w + x as usize;
                let colour = grid.squares[i];
                let next = colour == marked;
                let square = Square {
                    colour: if next { next_colour } else { colour },
                    next,
                    borders: BORDERS.map(|(dx, dy)| grid.at(x + dx, y + dy) != Some(colour)),
                    cursor: ui.visible && (ui.x, ui.y) == (x, y),
                    blackout,
                };
                if ds.squares[i] != Some(square) {
                    draw_square(dr, ds, (x, y), square);
                    ds.squares[i] = Some(square);
                }
            }
        }

        dr.status_bar(&status_text(state));
    }

    fn flash_length(old: &State, new: &State, dir: i32, ui: &mut Ui) -> f32 {
        let status = Self::status(new);
        if dir != 1 || status == Self::status(old) {
            return 0.0;
        }
        match status {
            GameStatus::Won => {
                ui.flash = Flash::Victory;
                VICTORY_FLASH_FRAME * (new.w + new.h + i32::from(new.colours) - 2) as f32
            }
            GameStatus::Lost => {
                ui.flash = Flash::Defeat;
                DEFEAT_FLASH_FRAME * 3.0
            }
            GameStatus::Ongoing => 0.0,
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        ui.visible.then(|| Rect {
            x: ds.coord(ui.x),
            y: ds.coord(ui.y),
            w: ds.tilesize,
            h: ds.tilesize,
        })
    }
}

/// A colour as descriptions and the text format write it.
fn digit(colour: u8) -> char {
    char::from(b'0' + colour)
}

/// The status bar's text for a position.
fn status_text(state: &State) -> String {
    let prefix = if state.complete && state.moves <= state.move_limit {
        if state.cheated {
            "Auto-solved. "
        } else {
            "COMPLETED! "
        }
    } else if state.moves >= state.move_limit {
        "FAILED! "
    } else if state.cheated {
        "Auto-solver used. "
    } else {
        ""
    };
    format!("{prefix}{} / {} moves", state.moves, state.move_limit)
}

/// Gives the squares that filling with `colour` would join to the first
/// one's region the colour `marked`, which must not be in the grid.
fn mark_next_move(grid: &mut Grid, colour: u8, marked: u8) {
    let before = grid.squares.clone();
    let mut queue = Vec::new();
    grid.fill(colour, &mut queue);
    grid.fill(marked, &mut queue);
    for (square, &old) in grid.squares.iter_mut().zip(&before) {
        if *square == marked && old != colour {
            *square = old;
        }
    }
}

/// Draws the recess around the grid, which never changes.
fn draw_frame(dr: &mut Drawing<'_>, ds: &DrawState, state: &State) {
    let ts = ds.tilesize;
    let hw = ds.highlight_width();
    let right = ds.coord(state.w) + hw - 1;
    let bottom = ds.coord(state.h) + hw - 1;
    let (left, top) = (ds.coord(0) - hw, ds.coord(0) - hw);
    let mut coords = [
        (right, bottom),
        (right, top),
        (right - ts, top + ts),
        (left + ts, bottom - ts),
        (left, bottom),
    ];
    dr.polygon(&coords, Some(Col::Highlight), Col::Highlight);
    coords[0] = (left, top);
    dr.polygon(&coords, Some(Col::Lowlight), Col::Lowlight);

    let sep = ds.separator_width();
    dr.rect(
        ds.coord(0) - sep,
        ds.coord(0) - sep,
        ts * state.w + 2 * sep,
        ts * state.h + 2 * sep,
        Col::Separator,
    );
}

#[doc(alias = "draw_tile")]
fn draw_square(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32), square: Square) {
    let ts = ds.tilesize;
    let (left, top) = (ds.coord(x), ds.coord(y));
    let fill = if square.blackout {
        Col::Separator
    } else {
        SQUARE_COLOURS[usize::from(square.colour)]
    };
    dr.rect(left, top, ts, ts, fill);

    let sep = ds.separator_width();
    if sep > 0 {
        // Where a line starts and how long it is, along one axis.
        let along = |start: i32, d: i32| match d {
            0 => (start, ts),
            1 => (start + ts - sep, sep),
            _ => (start, sep),
        };
        for ((dx, dy), border) in BORDERS.into_iter().zip(square.borders) {
            if border {
                let ((lx, lw), (ly, lh)) = (along(left, dx), along(top, dy));
                dr.rect(lx, ly, lw, lh, Col::Separator);
            }
        }
    }

    if square.cursor {
        let inset = ds.cursor_inset();
        let size = ts - 1 - inset * 2;
        dr.rect_outline(left + inset, top + inset, size, size, Col::Cursor);
    }
    if square.next {
        let (cx, cy) = (left + ts / 2, top + ts / 2);
        dr.circle(cx, cy, ts / 6, Some(Col::NextMove), Col::NextMove);
    }
    dr.update(left, top, ts, ts);
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn params(id: &str) -> Params {
        let mut p = Flood::default_params();
        Flood::decode_params(&mut p, id);
        p
    }

    fn game(id: &str, desc: &str) -> State {
        let p = params(id);
        assert_eq!(Flood::validate_desc(&p, desc), Ok(()));
        Flood::new_game(&mut GameCtx::new(), &p, desc)
    }

    fn play(state: &State, text: &str) -> State {
        let mv = Flood::decode_move(state, text).expect("a valid move");
        Flood::execute_move(&mut GameCtx::new(), state, &mv).expect("a legal move")
    }

    fn encode(mv: &Move) -> String {
        let mut s = String::new();
        Flood::encode_move(mv, &mut s);
        s
    }

    fn text(state: &State) -> String {
        Flood::text_format(state).expect("Flood has a text format")
    }

    /// Presses a key with nothing drawn yet, so only for the keyboard.
    fn key(state: &State, ui: &mut Ui, key: CursorKey) -> Option<String> {
        let ds = Flood::new_drawstate(state);
        match Flood::interpret_move(state, ui, &ds, 0, 0, Button::cursor(key)) {
            MoveResult::Move(mv) => Some(encode(&mv)),
            _ => None,
        }
    }

    #[test]
    fn params_parse_like_c() {
        for (s, canonical) in [
            ("5", "5x5c6m5"),
            ("5x4", "5x4c6m5"),
            ("5x4c3m0", "5x4c3m0"),
            ("5m2c4", "5x5c4m2"),
            ("5x4zc7", "5x4c7m5"),
            ("5c", "5x5c0m5"),
            ("", "0x0c6m5"),
        ] {
            assert_eq!(Flood::encode_params(&params(s), true), canonical, "{s:?}");
        }
        assert_eq!(Flood::encode_params(&params("5x4c3m0"), false), "5x4");
    }

    #[test]
    fn descriptions_validate_like_c() {
        let p = params("2x2");
        for (desc, err) in [
            ("0190,4", None),
            ("0190,", None),
            ("019", Some("Not enough data in grid description")),
            ("01a0,4", Some("Bad character in grid description")),
            ("01A0,4", Some("Colour out of range in grid description")),
            ("0190", Some("Expected ',' after grid description")),
            ("01901,4", Some("Expected ',' after grid description")),
            (
                "0190,-4",
                Some("Badly formatted move limit after grid description"),
            ),
        ] {
            assert_eq!(
                Flood::validate_desc(&p, desc).err().map(|e| e.0),
                err.map(Into::into),
                "{desc:?}"
            );
        }
    }

    #[test]
    fn filling_spreads_through_shared_edges_only() {
        let state = game("3x3", "011120102,9");
        let state = play(&state, "M1");
        assert_eq!(text(&state), "111\n120\n102\n");
        // The 2 in the corner touches the region only diagonally.
        let state = play(&state, "M2");
        assert_eq!(text(&state), "222\n220\n202\n");
        assert_eq!(status_text(&state), "2 / 9 moves");
    }

    #[test]
    fn winning_needs_the_last_move_within_the_limit() {
        let mut ui = Flood::new_ui(None);
        let start = game("3x1", "012,2");
        let halfway = play(&start, "M1");
        assert_eq!(Flood::status(&halfway), GameStatus::Ongoing);
        let won = play(&halfway, "M2");
        assert_eq!(Flood::status(&won), GameStatus::Won);
        assert_eq!(status_text(&won), "COMPLETED! 2 / 2 moves");
        assert!(Flood::flash_length(&halfway, &won, 1, &mut ui) > 0.0);
        assert_eq!(ui.flash, Flash::Victory);
        assert!(Flood::decode_move(&won, "M0").is_ok());
        assert_eq!(
            Flood::execute_move(&mut GameCtx::new(), &won, &Move::Fill(0)),
            None
        );

        let lost = play(&play(&start, "M2"), "M1");
        assert_eq!(Flood::status(&lost), GameStatus::Lost);
        assert_eq!(status_text(&lost), "FAILED! 2 / 2 moves");
        assert!(Flood::flash_length(&halfway, &lost, 1, &mut ui) > 0.0);
        assert_eq!(ui.flash, Flash::Defeat);
        // The grid can still be finished, but it stays lost.
        let late = play(&lost, "M2");
        assert!(late.complete);
        assert_eq!(Flood::status(&late), GameStatus::Lost);
    }

    #[test]
    fn solve_shows_a_path_that_space_follows() {
        let mut state = game("4x4", "0123123023013012,9");
        let mv = Flood::solve(&state, &state, None).expect("a solution");
        state = Flood::execute_move(&mut GameCtx::new(), &state, &mv).expect("legal");
        assert_eq!(text(&state), "0123\n1230\n2301\n3012\n");
        assert_eq!(status_text(&state), "Auto-solver used. 0 / 9 moves");
        let mut ui = Flood::new_ui(None);
        while !state.complete {
            let mv = key(&state, &mut ui, CursorKey::Select2).expect("a next move");
            state = play(&state, &mv);
        }
        assert_eq!(state.solution, None);
        assert!(status_text(&state).starts_with("Auto-solved. "));
    }

    #[test]
    fn straying_from_the_solution_forgets_it() {
        let state = play(&game("4x1", "0123,9"), "S1,2,3");
        let on_path = play(&state, "M1");
        assert_eq!(on_path.solution.as_ref().map(Solution::next), Some(2));
        assert_eq!(play(&state, "M2").solution, None);
        let mut ui = Flood::new_ui(None);
        assert_eq!(key(&play(&state, "M2"), &mut ui, CursorKey::Select2), None);
    }

    /// C's Solve reads uninitialised memory here.
    #[test]
    fn a_grid_of_one_colour_needs_no_solution() {
        let state = game("2x2", "3333,5");
        assert_eq!(
            Flood::solve(&state, &state, None),
            Err(GameError::new("Puzzle is already solved"))
        );
        assert_eq!(Flood::status(&state), GameStatus::Ongoing);
    }

    #[test]
    fn a_huge_leniency_still_gives_a_valid_description() {
        let p = params(&format!("2x2c3m{}", i32::MAX));
        let new = Flood::new_desc(&p, &mut RandomState::new(b"huge"), true);
        assert_eq!(Flood::validate_desc(&p, &new.desc), Ok(()));
    }

    #[test]
    fn the_cursor_fills_even_while_hidden() {
        let state = game("2x2", "0110,5");
        let mut ui = Flood::new_ui(None);
        ui.visible = false;
        ui.x = 1;
        assert_eq!(
            key(&state, &mut ui, CursorKey::Select).as_deref(),
            Some("M1")
        );
        assert!(!ui.visible);
        ui.y = 1;
        assert_eq!(key(&state, &mut ui, CursorKey::Select), None);
    }

    #[test]
    fn moves_decode_like_c() {
        let state = game("2x2", "0123,5");
        for (text, canonical) in [
            ("M1", Some("M1")),
            ("M +2junk", Some("M2")),
            ("M4", None),
            ("M-1", None),
            ("M", None),
            ("S1,2,3", Some("S1,2,3")),
            ("S1,,2", Some("S1,0,2")),
            ("S257", Some("S1")),
            ("S", None),
            ("S1,", None),
            ("S0", None),
            ("S1,1", None),
            ("S4", None),
            ("S255", None),
            ("S1 ,2", None),
            ("", None),
            ("x", None),
        ] {
            let decoded = Flood::decode_move(&state, text).ok();
            assert_eq!(
                decoded.as_ref().map(encode).as_deref(),
                canonical,
                "{text:?}"
            );
        }
    }

    proptest! {
        /// Untrusted text never panics, nor does drawing what it did.
        #[test]
        fn untrusted_text_never_panics(
            desc in "[0-9]{6},[0-9]{0,12}|\\PC{0,9}",
            moves in prop::collection::vec("M[0-9]{1,11}|S[0-9,]{0,9}|\\PC{0,8}", 0..8),
            flash in 0.0..1.0_f32,
        ) {
            let p = params("3x2");
            let valid = Flood::validate_desc(&p, &desc).is_ok();
            let desc = if valid { desc.as_str() } else { "012345,3" };
            let mut state = Flood::new_game(&mut GameCtx::new(), &p, desc);
            let mut ui = Flood::new_ui(None);
            let mut ds = Flood::new_drawstate(&state);
            Flood::set_size(&mut ds, &p, 32);
            for text in moves {
                let Ok(mv) = Flood::decode_move(&state, &text) else { continue };
                prop_assert_eq!(Flood::decode_move(&state, &encode(&mv)), Ok(mv.clone()));
                let Some(next) = Flood::execute_move(&mut GameCtx::new(), &state, &mv) else {
                    continue;
                };
                Flood::flash_length(&state, &next, 1, &mut ui);
                let mut api = puzzles_core::drawing::NullDrawing;
                let mut dr = Drawing::new(&mut api);
                Flood::redraw(&mut dr, &mut ds, None, &next, 1, &ui, 0.0, flash);
                state = next;
            }
            let _ = Flood::solve(&state, &state, None);
        }
    }
}
