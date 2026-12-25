//! Port of third_party/puzzles-c/inertia.c (upstream 616da16).
//!
//! Slide a ball around a grid to collect every gem without hitting a mine.
//! Once it moves, in any of eight directions, the ball goes on until a wall
//! or a stop square holds it. It moves with the arrow keys, with the numeric
//! keypad (which adds diagonals) or towards a click.
//!
//! Solving doesn't move the ball: it shows an arrow to follow, or to play
//! with Enter, and finds a new route when the player leaves it.
//!
//! C draws lines one pixel wide at every size. Here they get wider with the
//! grid, by the formula of C's Net; up to 48 pixels a square the drawing is
//! C's.

use std::f32::consts::{FRAC_PI_4, FRAC_PI_8};
use std::fmt::Write as _;
use std::rc::Rc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, Modifiers, MouseAction, MouseButton};
use puzzles_core::config::ConfigItem;
use puzzles_core::drawing::{Blitter, Drawing};
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

mod solver;

const PREFERRED_TILE_SIZE: i32 = 32;
/// Seconds a move of one square takes; longer ones take the square root of
/// their length times this.
const BASE_ANIM_LENGTH: f32 = 0.1;
/// Seconds the flash after dying or winning takes.
const FLASH_LENGTH: f32 = 0.3;

puzzles_core::palette! {
    /// Inertia's colours.
    pub enum Col {
        Background => Role(Background),
        /// The outlines of the ball, the gems and the arrow.
        Outline => Specific("outline"),
        /// The light side of walls (C's `COL_HIGHLIGHT`).
        WallLight => Specific("wall_light"),
        /// The dark side of walls (C's `COL_LOWLIGHT`).
        WallDark => Specific("wall_dark"),
        /// The ball.
        Player => Specific("player"),
        /// What is left of the ball on a mine.
        DeadPlayer => Specific("dead_player"),
        Mine => Specific("mine"),
        Gem => Specific("gem"),
        /// The face of walls.
        Wall => Specific("wall"),
        /// The arrow that shows the solution's next move.
        Hint => Specific("hint"),
        /// The lines between squares (C's `COL_LOWLIGHT`).
        Grid => Specific("grid"),
        /// The circles of stop squares (C's `COL_OUTLINE`).
        Stop => Role(Ink),
        /// The glint on mines (C's `COL_HIGHLIGHT`).
        Glint => Specific("glint"),
        /// The flash after winning (C's `COL_HIGHLIGHT`).
        WonFlash => Role(Flash),
        /// The flash after dying (C's `COL_DEAD_PLAYER`).
        DeadFlash => Specific("dead_flash"),
    }
}

/// Inertia's parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// Width in squares, at least 2.
    pub w: i32,
    /// Height in squares, at least 2.
    pub h: i32,
}

/// A square's column and row. May be outside the grid.
type Pos = (i32, i32);

/// A direction to move in, clockwise from the top.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dir {
    /// Up.
    N,
    /// Up and right.
    NE,
    /// Right.
    E,
    /// Down and right.
    SE,
    /// Down.
    S,
    /// Down and left.
    SW,
    /// Left.
    W,
    /// Up and left.
    NW,
}

impl Dir {
    /// Every direction, in the order of the digits 0 to 7 in move strings.
    const ALL: [Self; 8] = [
        Self::N,
        Self::NE,
        Self::E,
        Self::SE,
        Self::S,
        Self::SW,
        Self::W,
        Self::NW,
    ];

    /// How far a step goes right and down.
    #[doc(alias("DX", "DY"))]
    fn delta(self) -> (i32, i32) {
        match self {
            Self::N => (0, -1),
            Self::NE => (1, -1),
            Self::E => (1, 0),
            Self::SE => (1, 1),
            Self::S => (0, 1),
            Self::SW => (-1, 1),
            Self::W => (-1, 0),
            Self::NW => (-1, -1),
        }
    }

    /// The neighbour of `(x, y)` in this direction.
    fn step(self, (x, y): Pos) -> Pos {
        let (dx, dy) = self.delta();
        (x + dx, y + dy)
    }

    /// The direction of a move between two squares, or `None` if they are
    /// the same.
    fn between(from: Pos, to: Pos) -> Option<Self> {
        let delta = ((to.0 - from.0).signum(), (to.1 - from.1).signum());
        Self::ALL.into_iter().find(|dir| dir.delta() == delta)
    }

    fn from_digit(digit: u8) -> Option<Self> {
        Self::ALL
            .get(usize::from(digit.checked_sub(b'0')?))
            .copied()
    }

    fn digit(self) -> char {
        char::from(b'0' + self as u8)
    }
}

/// What a square holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Square {
    Blank,
    Gem,
    Mine,
    /// Holds the ball.
    Stop,
    Wall,
    /// Where the ball starts, in descriptions. A [`Stop`](Self::Stop) once
    /// the game begins.
    Start,
}

impl Square {
    fn from_letter(letter: u8) -> Option<Self> {
        Some(match letter {
            b'b' => Self::Blank,
            b'g' => Self::Gem,
            b'm' => Self::Mine,
            b's' => Self::Stop,
            b'w' => Self::Wall,
            b'S' => Self::Start,
            _ => return None,
        })
    }

    fn letter(self) -> char {
        match self {
            Self::Blank => 'b',
            Self::Gem => 'g',
            Self::Mine => 'm',
            Self::Stop => 's',
            Self::Wall => 'w',
            Self::Start => 'S',
        }
    }
}

/// The grid.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Board {
    w: i32,
    h: i32,
    /// Row by row.
    squares: Vec<Square>,
}

impl Board {
    /// `None` outside the grid.
    fn index(&self, (x, y): Pos) -> Option<usize> {
        ((0..self.w).contains(&x) && (0..self.h).contains(&y))
            .then(|| y as usize * self.w as usize + x as usize)
    }

    fn pos(&self, index: usize) -> Pos {
        let w = self.w as usize;
        ((index % w) as i32, (index / w) as i32)
    }

    /// The square at `pos`; there are walls all round the grid.
    #[doc(alias = "AT")]
    fn at(&self, pos: Pos) -> Square {
        self.index(pos).map_or(Square::Wall, |i| self.squares[i])
    }
}

// ---------------------------------------------------------------------
// Generation

/// The ball on a square, moving in a direction.
type Motion = (Pos, Dir);

/// Whether the ball can go straight from one motion to the other: a step
/// further, or turning where something holds it.
fn can_go(board: &Board, (from, dir): Motion, (to, new_dir): Motion) -> bool {
    let here = board.at(from);
    if matches!(here, Square::Wall | Square::Mine) {
        return false;
    }
    let ahead = dir.step(from);
    if to == from {
        matches!(here, Square::Stop | Square::Start) || board.at(ahead) == Square::Wall
    } else {
        to == ahead && new_dir == dir && !matches!(board.at(to), Square::Wall | Square::Mine)
    }
}

/// Every motion the ball can get to from `start` or, going `backwards`, can
/// get to `start` from. Indexed by square times 8 plus direction.
fn reachable(board: &Board, start: Pos, backwards: bool) -> Vec<bool> {
    let index = |(pos, dir): Motion| Some(board.index(pos)? * Dir::ALL.len() + dir as usize);
    let mut seen = vec![false; board.squares.len() * Dir::ALL.len()];
    let mut todo: Vec<Motion> = Dir::ALL.map(|dir| (start, dir)).to_vec();
    for i in todo.iter().filter_map(|&motion| index(motion)) {
        seen[i] = true;
    }
    while let Some(motion) = todo.pop() {
        let (pos, dir) = motion;
        let (dx, dy) = dir.delta();
        let moved = if backwards {
            (pos.0 - dx, pos.1 - dy)
        } else {
            dir.step(pos)
        };
        let turns = Dir::ALL.map(|dir| (pos, dir));
        for other in std::iter::once((moved, dir)).chain(turns) {
            let Some(i) = index(other).filter(|&i| !seen[i]) else {
                continue;
            };
            let possible = if backwards {
                can_go(board, other, motion)
            } else {
                can_go(board, motion, other)
            };
            if possible {
                seen[i] = true;
                todo.push(other);
            }
        }
    }
    seen
}

/// The blank squares the ball can cross on a way from the start and back to
/// it, in order. A gem on any of them can be collected.
#[doc(alias = "find_gem_candidates")]
fn gem_candidates(board: &Board) -> Vec<usize> {
    let Some(start) = board.squares.iter().position(|&s| s == Square::Start) else {
        return Vec::new();
    };
    let start = board.pos(start);
    let (from, to) = (
        reachable(board, start, false),
        reachable(board, start, true),
    );
    let both = |i: usize| {
        let motions = i * Dir::ALL.len()..(i + 1) * Dir::ALL.len();
        motions.into_iter().any(|m| from[m] && to[m])
    };
    (0..board.squares.len())
        .filter(|&i| board.squares[i] == Square::Blank && both(i))
        .collect()
}

/// The largest distance from any square to the nearest of `squares`, in
/// steps in any direction that ignore walls.
fn farthest(board: &Board, squares: &[usize]) -> usize {
    let mut dist = vec![None; board.squares.len()];
    let mut queue = squares.to_vec();
    for &i in squares {
        dist[i] = Some(0);
    }
    let (mut head, mut max) = (0, 0);
    while let Some(&i) = queue.get(head) {
        head += 1;
        let d = dist[i].unwrap_or(0);
        max = max.max(d);
        for dir in Dir::ALL {
            if let Some(next) = board.index(dir.step(board.pos(i)))
                && dist[next].is_none()
            {
                dist[next] = Some(d + 1);
                queue.push(next);
            }
        }
    }
    max
}

/// A random grid that can be solved.
#[doc(alias = "gengrid")]
fn generate(w: i32, h: i32, rng: &mut RandomState) -> Board {
    let area = w as usize * h as usize;
    // A fifth of each kind of square. The gems are blank for now.
    let fifth = area / 5;
    // How far from a square the nearest gem could be. Grows after every 50
    // grids that miss it.
    let mut max_distance = 2;
    let mut tries = 0;
    loop {
        let mut squares = vec![Square::Blank; area];
        squares[..fifth].fill(Square::Wall);
        squares[fifth..2 * fifth].fill(Square::Stop);
        squares[2 * fifth..3 * fifth].fill(Square::Mine);
        squares[3 * fifth] = Square::Start;
        rng.shuffle(&mut squares);
        let mut board = Board { w, h, squares };

        let mut candidates = gem_candidates(&board);
        if candidates.len() < fifth {
            continue;
        }
        // Don't leave a large part of the grid without a use.
        if farthest(&board, &candidates) > max_distance {
            tries += 1;
            if tries == 50 {
                max_distance += 1;
                tries = 0;
            }
            continue;
        }

        rng.shuffle(&mut candidates);
        for &i in &candidates[..fifth] {
            board.squares[i] = Square::Gem;
        }
        return board;
    }
}

// ---------------------------------------------------------------------
// Playing

/// The solution being shown.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Route {
    moves: Rc<[Dir]>,
    /// How many of the moves were played.
    played: usize,
}

impl Route {
    fn next(&self) -> Option<Dir> {
        self.moves.get(self.played).copied()
    }
}

/// A position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    board: Board,
    /// The ball's square.
    ball: Pos,
    /// How many gems are left.
    gems: usize,
    /// How many squares the last move went.
    distance: i32,
    /// The ball is on the mine it hit.
    dead: bool,
    /// The solver was used.
    cheated: bool,
    route: Option<Route>,
}

impl State {
    /// Returns `true` if the ball is alive and has no wall in the way.
    fn can_move(&self, dir: Dir) -> bool {
        !self.dead && self.board.at(dir.step(self.ball)) != Square::Wall
    }

    /// Slides the ball until something holds it, collecting gems.
    fn slide(&mut self, dir: Dir) {
        self.distance = 0;
        loop {
            self.ball = dir.step(self.ball);
            self.distance += 1;
            if let Some(i) = self.board.index(self.ball)
                && self.board.squares[i] == Square::Gem
            {
                self.board.squares[i] = Square::Blank;
                self.gems -= 1;
            }
            match self.board.at(self.ball) {
                Square::Mine => {
                    self.dead = true;
                    return;
                }
                Square::Stop | Square::Wall => return,
                _ if self.board.at(dir.step(self.ball)) == Square::Wall => return,
                _ => {}
            }
        }
    }

    /// Starts to show a solution.
    #[doc(alias = "install_new_solution")]
    fn show_route(&mut self, moves: Rc<[Dir]>) {
        self.cheated = true;
        self.route = Some(Route { moves, played: 0 });
    }
}

/// A move, or a solution to show.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Move {
    /// The ball slides. Written as the digit of the direction, from 0 for up
    /// clockwise to 7.
    Slide(Dir),
    /// Show these moves, one arrow at a time. Written `S` and a digit per
    /// move.
    Solve(Rc<[Dir]>),
}

/// The colour of a flash.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Flash {
    Dead,
    Won,
}

/// The death counter, and what is needed to keep it.
#[derive(Clone, Debug, PartialEq)]
pub struct Ui {
    /// Seconds the current animation takes.
    anim_length: f32,
    flash: Flash,
    /// How often the ball hit a mine. Undoing doesn't take it back.
    deaths: i32,
    /// The next change of state is a new move, not a redo.
    just_moved: bool,
    /// The last change of state counted a death.
    just_died: bool,
}

/// What was last drawn.
#[derive(Debug)]
pub struct DrawState {
    tilesize: i32,
    started: bool,
    /// Per square, how it was last drawn, or `None` if it never was.
    squares: Vec<Option<(Square, Option<Flash>)>>,
    /// What the ball covers.
    under_ball: Option<Blitter>,
    /// `under_ball` holds pixels: the ball is drawn.
    ball_drawn: bool,
    /// The top left corner of the ball's tile when it was last drawn.
    ball: (i32, i32),
}

impl DrawState {
    fn border(&self) -> i32 {
        self.tilesize
    }

    /// The width of every line in pixels: 1 up to 48 pixels a square, as in C
    /// at every size, and one more for every 48 pixels after that.
    fn line(&self) -> i32 {
        ((self.tilesize + 47) / 48).max(1)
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

/// The Inertia puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Inertia;

impl Game for Inertia {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Inertia";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;
    const WANTS_STATUSBAR: bool = true;

    fn default_params() -> Params {
        Params { w: 10, h: 8 }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (w, h) in [(10, 8), (15, 12), (20, 16)] {
            menu.add_preset(format!("{w}x{h}"), Params { w, h });
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let s = s.as_bytes();
        params.w = atoi(s);
        params.h = match skip_digits(s) {
            [b'x', rest @ ..] => atoi(rest),
            _ => params.w,
        };
    }

    fn encode_params(params: &Params, _full: bool) -> String {
        format!("{}x{}", params.w, params.h)
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        let wrong = || GameError::new("Unexpected configuration fields");
        let [w, h] = config else {
            return Err(wrong());
        };
        let number = |item: &ConfigItem| {
            Ok::<_, GameError>(atoi(item.as_str().ok_or_else(wrong)?.as_bytes()))
        };
        Ok(Params {
            w: number(w)?,
            h: number(h)?,
        })
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        let &Params { w, h } = params;
        let error = if w < 2 || h < 2 {
            "Width and height must both be at least two"
        } else if w > i32::MAX / h {
            "Width times height must not be unreasonably large"
        } else if w * h < 6 {
            // A fifth of the squares are gems, and there has to be one.
            "Grid area must be at least six squares"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let board = generate(params.w, params.h, rng);
        NewDesc::new(board.squares.iter().map(|s| s.letter()).collect::<String>())
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let area = params.w as usize * params.h as usize;
        let (mut starts, mut gems) = (0, 0);
        let mut error = None;
        for letter in desc.bytes().take(area) {
            match Square::from_letter(letter) {
                Some(Square::Start) => starts += 1,
                Some(Square::Gem) => gems += 1,
                Some(_) => {}
                None => {
                    error = Some("Unrecognised character in game description");
                    break;
                }
            }
        }
        let error = if let Some(error) = error {
            error
        } else if desc.len() < area {
            "Not enough data to fill grid"
        } else if desc.len() > area {
            "Too much data to fill grid"
        } else if starts < 1 {
            "No starting square specified"
        } else if starts > 1 {
            "More than one starting square specified"
        } else if gems < 1 {
            "No gems specified"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let mut board = Board {
            w: params.w,
            h: params.h,
            squares: desc.bytes().filter_map(Square::from_letter).collect(),
        };
        let start = board.squares.iter().position(|&s| s == Square::Start);
        let start = start.unwrap_or(0);
        board.squares[start] = Square::Stop;
        State {
            ball: board.pos(start),
            gems: board.squares.iter().filter(|&&s| s == Square::Gem).count(),
            board,
            distance: 0,
            dead: false,
            cheated: false,
            route: None,
        }
    }

    fn solve(_original: &State, current: &State, _aux: Option<&str>) -> Result<Move, GameError> {
        if current.gems == 0 {
            return Err(GameError::new("Game is already solved"));
        }
        solver::find_route(&current.board, current.ball)
            .map(|moves| Move::Solve(moves.into()))
            .ok_or(GameError::new(
                "Unable to find a solution from this starting point",
            ))
    }

    fn text_format(state: &State) -> Option<String> {
        let Board { w, h, .. } = state.board;
        let line = "+---".repeat(w as usize) + "+\n";
        let mut out = String::with_capacity(line.len() * (2 * h as usize + 1));
        for y in 0..h {
            out += &line;
            for x in 0..w {
                let ball = (x, y) == state.ball;
                out.push('|');
                out += match state.board.at((x, y)) {
                    _ if ball && state.dead => ":-(",
                    Square::Stop if ball => "(@)",
                    _ if ball => " @ ",
                    Square::Blank | Square::Start => "   ",
                    Square::Gem => " o ",
                    Square::Mine => " M ",
                    Square::Stop => "( )",
                    Square::Wall => "XXX",
                };
            }
            out += "|\n";
        }
        out += &line;
        Some(out)
    }

    /// Never [`Lost`](GameStatus::Lost): undo brings the ball back.
    fn status(state: &State) -> GameStatus {
        if state.gems == 0 {
            GameStatus::Won
        } else {
            GameStatus::Ongoing
        }
    }

    fn new_ui(_state: Option<&State>) -> Ui {
        Ui {
            anim_length: 0.0,
            flash: Flash::Won,
            deaths: 0,
            just_moved: false,
            just_died: false,
        }
    }

    fn encode_ui(ui: &Ui) -> Option<String> {
        Some(format!("D{}", ui.deaths))
    }

    fn decode_ui(ui: &mut Ui, encoding: &str, _state: &State) {
        if let Some((deaths, _)) = encoding.as_bytes().strip_prefix(b"D").and_then(scan_int) {
            ui.deaths = deaths;
        }
    }

    fn changed_state(ui: &mut Ui, old: &State, new: &State) {
        // Redoing a move onto a mine doesn't count again, nor does playing on
        // after winning.
        ui.just_died = !old.dead && new.dead && ui.just_moved && old.gems > 0;
        if ui.just_died {
            ui.deaths = ui.deaths.wrapping_add(1);
        }
        ui.just_moved = false;
    }

    fn current_key_label(_ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        (is_select(button) && state.route.as_ref()?.next().is_some()).then_some("Advance")
    }

    // C: inertia.c, interpret_move()
    fn interpret_move(
        state: &State,
        ui: &mut Ui,
        ds: &DrawState,
        x: i32,
        y: i32,
        button: Button,
    ) -> MoveResult<Move> {
        let dir = match button.kind {
            ButtonKind::Key(digit) if button.mods == Modifiers::NUM_KEYPAD => match digit {
                '8' => Some(Dir::N),
                '9' => Some(Dir::NE),
                '6' => Some(Dir::E),
                '3' => Some(Dir::SE),
                '2' => Some(Dir::S),
                '1' => Some(Dir::SW),
                '4' => Some(Dir::W),
                '7' => Some(Dir::NW),
                _ => None,
            },
            _ if !button.mods.is_empty() => None,
            ButtonKind::Mouse(MouseButton::Left, MouseAction::Press) => {
                let to = (ds.tile_at(x), ds.tile_at(y));
                (to != state.ball).then(|| towards(state.ball, to))
            }
            ButtonKind::Cursor(CursorKey::Up) => Some(Dir::N),
            ButtonKind::Cursor(CursorKey::Right) => Some(Dir::E),
            ButtonKind::Cursor(CursorKey::Down) => Some(Dir::S),
            ButtonKind::Cursor(CursorKey::Left) => Some(Dir::W),
            ButtonKind::Cursor(CursorKey::Select | CursorKey::Select2) => {
                state.route.as_ref().and_then(Route::next)
            }
            _ => None,
        };
        match dir {
            None => MoveResult::Unused,
            Some(dir) if !state.can_move(dir) => MoveResult::NoEffect,
            Some(dir) => {
                ui.just_moved = true;
                MoveResult::Move(Move::Slide(dir))
            }
        }
    }

    // C: inertia.c, execute_move()
    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        let dir = match mv {
            Move::Solve(moves) => {
                if moves.is_empty() {
                    return None;
                }
                // The solution starts from the mine if the ball is dead.
                state.dead = false;
                state.show_route(Rc::clone(moves));
                return Some(state);
            }
            &Move::Slide(dir) => dir,
        };
        if !from.can_move(dir) {
            return None;
        }
        state.slide(dir);

        if let Some(mut route) = state.route.take()
            && !state.dead
            && state.gems > 0
        {
            if route.next() == Some(dir) && route.played + 1 < route.moves.len() {
                route.played += 1;
                state.route = Some(route);
            } else if let Some(moves) = solver::find_route(&state.board, state.ball) {
                state.show_route(moves.into());
            }
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        match mv {
            Move::Slide(dir) => out.push(dir.digit()),
            Move::Solve(moves) => {
                out.push('S');
                out.extend(moves.iter().map(|dir| dir.digit()));
            }
        }
    }

    fn decode_move(_state: &State, text: &str) -> Result<Move, MoveParseError> {
        if let Some(digits) = text.strip_prefix('S') {
            let moves: Option<Rc<[Dir]>> = digits.bytes().map(Dir::from_digit).collect();
            return moves
                .filter(|moves| !moves.is_empty())
                .map(Move::Solve)
                .ok_or(MoveParseError);
        }
        usize::try_from(atoi(text.as_bytes()))
            .ok()
            .and_then(|i| Dir::ALL.get(i).copied())
            .map(Move::Slide)
            .ok_or(MoveParseError)
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let border = tilesize;
        (
            2 * border + 1 + params.w * tilesize,
            2 * border + 1 + params.h * tilesize,
        )
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState {
            tilesize: 0,
            started: false,
            squares: vec![None; state.board.squares.len()],
            under_ball: None,
            ball_drawn: false,
            ball: (-1, -1),
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
        ds.under_ball = Some(Blitter::new(tilesize, tilesize));
    }

    // C: inertia.c, game_redraw()
    fn redraw(
        dr: &mut Drawing<'_>,
        ds: &mut DrawState,
        old: Option<&State>,
        state: &State,
        dir: i32,
        ui: &Ui,
        anim_time: f32,
        flash_time: f32,
    ) {
        let ts = ds.tilesize;
        let Board { w, h, .. } = state.board;
        let lit = flash_time != 0.0 && (flash_time * 3.0 / FLASH_LENGTH) as i32 % 2 == 0;
        let flash = lit.then_some(ui.flash);

        // Lift the ball off first.
        if std::mem::take(&mut ds.ball_drawn)
            && let Some(blitter) = &ds.under_ball
        {
            dr.blitter_load(blitter, ds.ball.0, ds.ball.1);
            dr.update(ds.ball.0, ds.ball.1, ts, ts);
        }

        if !ds.started {
            draw_grid(dr, ds, w, h);
            ds.started = true;
        }

        // How much of the move is done, and how many squares that is from
        // where the ball was in `old`.
        let progress = old.map_or(0.0, |_| anim_time / ui.anim_length);
        let travelled = old.map_or(0, |old| {
            let moved = if dir > 0 { state } else { old };
            (progress * moved.distance as f32) as i32
        });

        // The gems on show, which go one by one while the ball moves.
        let mut gems = 0;
        for i in 0..state.board.squares.len() {
            let (x, y) = state.board.pos(i);
            let mut square = state.board.squares[i];
            if let Some(old) = old
                && old.board.squares[i] != square
                && travelled < (x - old.ball.0).abs().max((y - old.ball.1).abs())
            {
                // The ball isn't there yet.
                square = old.board.squares[i];
            }
            if square == Square::Mine && old.is_none() && state.dead && (x, y) == state.ball {
                // It went off.
                square = Square::Blank;
            }
            gems += usize::from(square == Square::Gem);

            let look = Some((square, flash));
            if ds.squares[i] != look {
                draw_square(dr, ds, (x, y), square, flash);
                ds.squares[i] = look;
            }
        }

        // The death of the move being animated comes at its end.
        let deaths = if old.is_some() && ui.just_died {
            ui.deaths.wrapping_sub(1)
        } else {
            ui.deaths
        };
        dr.status_bar(&status_text(old, state, gems, deaths));

        let (to_x, to_y) = (ds.coord(state.ball.0), ds.coord(state.ball.1));
        let (from_x, from_y) = old.map_or((to_x, to_y), |old| {
            (ds.coord(old.ball.0), ds.coord(old.ball.1))
        });
        let at = |from: i32, to: i32| (from as f32 + progress * (to - from) as f32) as i32;
        ds.ball = (at(from_x, to_x), at(from_y, to_y));
        if let Some(blitter) = &ds.under_ball {
            dr.blitter_save(blitter, ds.ball.0, ds.ball.1);
            ds.ball_drawn = true;
        }
        if state.dead && old.is_none() {
            draw_dead_ball(dr, ds);
        } else {
            draw_ball(dr, ds);
            if old.is_none()
                && let Some(next) = state.route.as_ref().and_then(Route::next)
            {
                draw_arrow(dr, ds, next);
            }
        }
        dr.update(ds.ball.0, ds.ball.1, ts, ts);
    }

    fn anim_length(old: &State, new: &State, dir: i32, ui: &mut Ui) -> f32 {
        let moved = if dir > 0 { new } else { old };
        ui.anim_length = (f64::from(moved.distance).sqrt() * f64::from(BASE_ANIM_LENGTH)) as f32;
        ui.anim_length
    }

    fn flash_length(old: &State, new: &State, _dir: i32, ui: &mut Ui) -> f32 {
        ui.flash = if !old.dead && new.dead {
            Flash::Dead
        } else if old.gems > 0 && new.gems == 0 {
            Flash::Won
        } else {
            return 0.0;
        };
        FLASH_LENGTH
    }

    fn cursor_location(_ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        Some(Rect {
            x: ds.ball.0,
            y: ds.ball.1,
            w: ds.tilesize,
            h: ds.tilesize,
        })
    }
}

/// C's `IS_CURSOR_SELECT`.
fn is_select(button: Button) -> bool {
    button.mods.is_empty()
        && matches!(
            button.kind,
            ButtonKind::Cursor(CursorKey::Select | CursorKey::Select2)
        )
}

/// The direction nearest to the one from the ball to another square.
fn towards(ball: Pos, to: Pos) -> Dir {
    let (dx, dy) = (to.0 - ball.0, to.1 - ball.1);
    // The angle clockwise from the top.
    let angle = f64::from(dx).atan2(f64::from(-dy)) as f32;
    let octant = (angle + FRAC_PI_8) / FRAC_PI_4;
    Dir::ALL[((octant + 16.0) as usize) % Dir::ALL.len()]
}

/// The status bar, with the gems and deaths to show.
fn status_text(old: Option<&State>, state: &State, gems: usize, deaths: i32) -> String {
    let mut text = String::new();
    if state.dead && old.is_none_or(|old| old.dead) {
        text += "DEAD!";
    } else if state.gems > 0 || old.is_some_and(|old| old.gems > 0) {
        if state.cheated {
            text += "Auto-solver used. ";
        }
        let _ = write!(text, "Gems: {gems}");
    } else if state.cheated {
        text += "Auto-solved.";
    } else {
        text += "COMPLETED!";
    }
    if deaths != 0 {
        let _ = write!(text, "   Deaths: {deaths}");
    }
    text
}

// ---------------------------------------------------------------------
// Drawing

/// Draws the lines between the squares.
fn draw_grid(dr: &mut Drawing<'_>, ds: &DrawState, w: i32, h: i32) {
    let (left, right, bottom) = (ds.coord(0), ds.coord(w), ds.coord(h));
    // The border is as wide as it is high.
    let top = left;
    let line = ds.line();
    let before = line / 2;
    for y in (0..=h).map(|y| ds.coord(y)) {
        if line > 1 {
            let length = right - left + line;
            dr.rect(left - before, y - before, length, line, Col::Grid);
        } else {
            dr.line(left, y, right, y, Col::Grid);
        }
    }
    for x in (0..=w).map(|x| ds.coord(x)) {
        if line > 1 {
            let length = bottom - top + line;
            dr.rect(x - before, top - before, line, length, Col::Grid);
        } else {
            dr.line(x, top, x, bottom, Col::Grid);
        }
    }
}

/// Draws a square, without the lines of the grid.
#[doc(alias = "draw_tile")]
fn draw_square(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): Pos,
    square: Square,
    flash: Option<Flash>,
) {
    let ts = ds.tilesize;
    let line = ds.line();
    let (tx, ty) = (ds.coord(x), ds.coord(y));
    let (cx, cy) = (tx + ts / 2, ty + ts / 2);
    let background = match flash {
        Some(Flash::Dead) => Col::DeadFlash,
        Some(Flash::Won) => Col::WonFlash,
        None => Col::Background,
    };

    // Inside the lines, half of which lie in this square.
    let (left, top) = (tx + line - line / 2, ty + line - line / 2);
    let (right, bottom) = (tx + ts - line / 2, ty + ts - line / 2);
    let size = ts - line;
    dr.clip(left, top, size, size);
    dr.rect(left, top, size, size, background);
    match square {
        Square::Wall => {
            let bevel = ts / 10;
            let (top_right, bottom_left) = ((right, top), (left, bottom));
            let lower = [(right, bottom), top_right, bottom_left];
            dr.polygon(&lower, Some(Col::WallDark), Col::WallDark);
            let upper = [(left, top), top_right, bottom_left];
            dr.polygon(&upper, Some(Col::WallLight), Col::WallLight);
            let face = size + 1 - 2 * bevel;
            dr.rect(left + bevel, top + bevel, face, face, Col::Wall);
        }
        Square::Mine => {
            let r = ts / 2 - 3;
            dr.circle(cx, cy, 5 * r / 6, Some(Col::Mine), Col::Mine);
            let (long, wide) = (2 * r + 1, 2 * (r / 6) + 1);
            dr.rect(cx - r / 6, cy - r, wide, long, Col::Mine);
            dr.rect(cx - r, cy - r / 6, long, wide, Col::Mine);
            dr.rect(cx - r / 3, cy - r / 3, r / 3, r / 4, Col::Glint);
        }
        Square::Stop | Square::Start => {
            // A circle with a gap at the top, bottom and sides.
            let start = ts * 3 / 7;
            if line > 1 {
                dr.circle(cx, cy, start, Some(Col::Stop), Col::Stop);
                dr.circle(cx, cy, start - line, Some(background), background);
            } else {
                dr.circle(cx, cy, start, None::<Col>, Col::Stop);
            }
            let gap = ts - 2 * start + 1;
            dr.rect(tx + start, top, gap, size, background);
            dr.rect(left, ty + start, size, gap, background);
        }
        Square::Gem => {
            let r = ts * 5 / 14;
            let corners = [(cx, cy - r), (cx - r, cy), (cx, cy + r), (cx + r, cy)];
            draw_outlined(dr, line, &corners, Col::Gem);
        }
        Square::Blank => {}
    }
    dr.unclip();
    dr.update(tx, ty, ts, ts);
}

/// Draws a filled polygon with an outline `line` pixels wide.
fn draw_outlined(dr: &mut Drawing<'_>, line: i32, corners: &[(i32, i32)], fill: Col) {
    dr.polygon(corners, Some(fill), Col::Outline);
    if line > 1 {
        // Through the middle of the pixels the polygon's own outline takes.
        let middle = |(x, y): (i32, i32)| (x as f32 + 0.5, y as f32 + 0.5);
        for (i, &from) in corners.iter().enumerate() {
            let (x1, y1) = middle(from);
            let (x2, y2) = middle(corners[(i + 1) % corners.len()]);
            dr.thick_line(line as f32, x1, y1, x2, y2, Col::Outline);
        }
    }
}

/// Draws the ball.
fn draw_ball(dr: &mut Drawing<'_>, ds: &DrawState) {
    let ts = ds.tilesize;
    let line = ds.line();
    let (cx, cy) = (ds.ball.0 + ts / 2, ds.ball.1 + ts / 2);
    if line > 1 {
        dr.circle(cx, cy, ts / 3, Some(Col::Outline), Col::Outline);
        dr.circle(cx, cy, ts / 3 - line, Some(Col::Player), Col::Player);
    } else {
        dr.circle(cx, cy, ts / 3, Some(Col::Player), Col::Outline);
    }
}

/// Draws a star with a point in every direction.
fn draw_dead_ball(dr: &mut Drawing<'_>, ds: &DrawState) {
    let ts = ds.tilesize;
    let (x, y) = ds.ball;
    let unit = |dir: Dir| {
        let (dx, dy) = dir.delta();
        let (dx, dy) = (dx as f32, dy as f32);
        let length = (dx * dx + dy * dy).sqrt();
        (dx / length, dy / length)
    };
    let radius = (ts * 3 / 7) as f32;
    let point = |(px, py): (f32, f32)| {
        (
            x + ts / 2 + (radius * px) as i32,
            y + ts / 2 + (radius * py) as i32,
        )
    };
    let mut corners = Vec::with_capacity(2 * Dir::ALL.len());
    for (i, &dir) in Dir::ALL.iter().enumerate() {
        let (x1, y1) = unit(dir);
        let (x2, y2) = unit(Dir::ALL[(i + 1) % Dir::ALL.len()]);
        corners.push(point((x1, y1)));
        // Between the points.
        corners.push(point(((x1 + x2) / 4.0, (y1 + y2) / 4.0)));
    }
    draw_outlined(dr, ds.line(), &corners, Col::DeadPlayer);
}

/// Draws the arrow of the solution's next move over the ball.
fn draw_arrow(dr: &mut Drawing<'_>, ds: &DrawState, dir: Dir) {
    let ts = ds.tilesize;
    let (x, y) = ds.ball;
    let (dx, dy) = dir.delta();
    let scale = if dx != 0 && dy != 0 { 0.8_f32 } else { 1.0 };
    let length = (ts * 2 / 5) as f32 * scale;
    // Along the arrow, and across it.
    let (ax, ay) = ((length * dx as f32) as i32, (length * dy as f32) as i32);
    let (px, py) = (-ay, ax);
    let (ox, oy) = (x + ts / 2, y + ts / 2);
    let (neck_x, neck_y) = (ax * 2 / 3, ay * 2 / 3);
    let corners = [
        (ox + px / 9, oy + py / 9),
        (ox + px / 9 + neck_x, oy + py / 9 + neck_y),
        (ox + px / 3 + neck_x, oy + py / 3 + neck_y),
        (ox + ax, oy + ay),
        (ox - px / 3 + neck_x, oy - py / 3 + neck_y),
        (ox - px / 9 + neck_x, oy - py / 9 + neck_y),
        (ox - px / 9, oy - py / 9),
    ];
    draw_outlined(dr, ds.line(), &corners, Col::Hint);
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn params(id: &str) -> Params {
        let mut p = Inertia::default_params();
        Inertia::decode_params(&mut p, id);
        p
    }

    fn game(id: &str, desc: &str) -> State {
        let p = params(id);
        assert_eq!(Inertia::validate_desc(&p, desc), Ok(()));
        Inertia::new_game(&mut GameCtx::new(), &p, desc)
    }

    fn encode(mv: &Move) -> String {
        let mut s = String::new();
        Inertia::encode_move(mv, &mut s);
        s
    }

    fn play(state: &State, text: &str) -> Option<State> {
        let mv = Inertia::decode_move(state, text).expect("a valid move");
        Inertia::execute_move(&mut GameCtx::new(), state, &mv)
    }

    fn input(state: &State, (x, y): (i32, i32), button: Button) -> MoveResult<Move> {
        let mut ds = Inertia::new_drawstate(state);
        // Square (x, y) starts at (10 + 10x, 10 + 10y).
        ds.tilesize = 10;
        let mut ui = Inertia::new_ui(Some(state));
        Inertia::interpret_move(state, &mut ui, &ds, x, y, button)
    }

    #[test]
    fn params_parse_like_c() {
        for (s, canonical) in [
            ("5", "5x5"),
            ("5x7", "5x7"),
            ("12x3x4", "12x3"),
            ("6y5", "6x6"),
            ("7x", "7x0"),
            ("", "0x0"),
        ] {
            assert_eq!(Inertia::encode_params(&params(s), true), canonical, "{s:?}");
        }
    }

    #[test]
    fn descriptions_validate_like_c() {
        let p = params("3x2");
        for (desc, err) in [
            ("Sgbmsw", None),
            ("Sgbms", Some("Not enough data to fill grid")),
            ("Sgbmswb", Some("Too much data to fill grid")),
            ("Sgbmswé", Some("Too much data to fill grid")),
            ("SgG", Some("Unrecognised character in game description")),
            ("bgbmsw", Some("No starting square specified")),
            ("SgSmsw", Some("More than one starting square specified")),
            ("Sbbmsw", Some("No gems specified")),
        ] {
            assert_eq!(
                Inertia::validate_desc(&p, desc).err().map(|e| e.0),
                err.map(Into::into),
                "{desc:?}"
            );
        }
    }

    #[test]
    fn the_ball_slides_until_something_holds_it() {
        // Past gems to a stop square, then to the edge, and into a wall.
        let start = game("5x2", "Sggsbwbbbb");
        assert_eq!(start.gems, 2);
        let stopped = play(&start, "2").expect("legal");
        assert_eq!((stopped.ball, stopped.distance), ((3, 0), 3));
        assert_eq!(Inertia::status(&stopped), GameStatus::Won);
        let edge = play(&stopped, "2").expect("legal");
        assert_eq!((edge.ball, edge.distance), ((4, 0), 1));
        assert_eq!(play(&edge, "2"), None);
        assert_eq!(play(&start, "4"), None, "the wall below");
    }

    #[test]
    fn a_mine_ends_the_game_until_undo_and_counts_once() {
        let start = game("4x2", "Sbmbgbbb");
        let dead = play(&start, "2").expect("legal");
        assert!(dead.dead);
        assert_eq!(dead.ball, (2, 0));
        assert_eq!(play(&dead, "4"), None);
        assert_eq!(Inertia::status(&dead), GameStatus::Ongoing);

        let mut ui = Inertia::new_ui(Some(&start));
        ui.just_moved = true;
        for _ in 0..2 {
            // The second time is a redo.
            Inertia::changed_state(&mut ui, &start, &dead);
            assert_eq!(ui.deaths, 1);
            Inertia::changed_state(&mut ui, &dead, &start);
        }
        assert_eq!(Inertia::encode_ui(&ui).as_deref(), Some("D1"));
        // Solving brings the ball back to life, on the mine.
        assert!(!play(&dead, "S6").expect("legal").dead);
    }

    #[test]
    fn a_click_goes_towards_the_square_it_hits() {
        let state = game("5x5", "bbbbbbbbbbbbSbbbbbbbbbbbg");
        let click = Button::mouse(MouseButton::Left, MouseAction::Press);
        for (at, dir) in [
            ((35, 5), Dir::N),
            ((55, 15), Dir::NE),
            ((95, 35), Dir::E),
            // Two right and one down is nearer to down and right.
            ((55, 45), Dir::SE),
            ((35, 45), Dir::S),
            ((5, 65), Dir::SW),
            ((-95, 35), Dir::W),
            ((25, 25), Dir::NW),
        ] {
            assert_eq!(
                input(&state, at, click),
                MoveResult::Move(Move::Slide(dir)),
                "{at:?}"
            );
        }
        assert_eq!(input(&state, (35, 35), click), MoveResult::Unused);
    }

    #[test]
    fn the_route_follows_the_player() {
        let start = game("5x2", "Sggsbwbbbg");
        let solve = Inertia::solve(&start, &start, None).expect("solvable");
        let shown = Inertia::execute_move(&mut GameCtx::new(), &start, &solve).expect("legal");
        assert!(shown.cheated);
        let select = Button::cursor(CursorKey::Select);
        let ui = Inertia::new_ui(None);
        assert_eq!(Inertia::current_key_label(&ui, &start, select), None);
        assert_eq!(
            Inertia::current_key_label(&ui, &shown, select),
            Some("Advance")
        );

        let mut state = shown;
        while state.gems > 0 {
            let MoveResult::Move(mv) = input(&state, (0, 0), select) else {
                panic!("the route ended with {} gems left", state.gems);
            };
            state = Inertia::execute_move(&mut GameCtx::new(), &state, &mv).expect("legal");
        }
        assert_eq!(state.route, None);
        assert_eq!(status_text(None, &state, 0, 0), "Auto-solved.");
        assert_eq!(
            Inertia::solve(&start, &state, None),
            Err(GameError::new("Game is already solved"))
        );
    }

    #[test]
    fn moves_decode_like_c() {
        let state = game("3x2", "Sgbbbb");
        for (text, canonical) in [
            ("0", Some("0")),
            (" +7junk", Some("7")),
            // C reads what isn't a number as 0.
            ("", Some("0")),
            ("x", Some("0")),
            ("8", None),
            ("-1", None),
            ("S0123", Some("S0123")),
            ("S", None),
            ("S18", None),
        ] {
            let decoded = Inertia::decode_move(&state, text).ok();
            assert_eq!(
                decoded.as_ref().map(encode).as_deref(),
                canonical,
                "{text:?}"
            );
        }
    }

    #[test]
    fn unreachable_gems_have_no_solution() {
        for (id, desc) in [("3x2", "Smgmmb"), ("4x2", "Swgbwwbb")] {
            let state = game(id, desc);
            assert_eq!(
                Inertia::solve(&state, &state, None),
                Err(GameError::new(
                    "Unable to find a solution from this starting point"
                )),
                "{desc}"
            );
        }
    }

    proptest! {
        #[test]
        fn generated_grids_can_be_solved(w in 2..12_i32, h in 3..12_i32, seed: u64) {
            let p = Params { w, h };
            let mut rng = RandomState::new(&seed.to_le_bytes());
            let desc = Inertia::new_desc(&p, &mut rng, false).desc;
            prop_assert_eq!(Inertia::validate_desc(&p, &desc), Ok(()));
            let mut state = Inertia::new_game(&mut GameCtx::new(), &p, &desc);
            prop_assert_eq!(state.gems, (w * h / 5) as usize);
            let Ok(Move::Solve(moves)) = Inertia::solve(&state, &state, None) else {
                return Err(TestCaseError::fail("no solution"));
            };
            for &dir in &*moves {
                prop_assert!(state.can_move(dir));
                state.slide(dir);
            }
            prop_assert_eq!((state.gems, state.dead), (0, false));
        }

        /// Untrusted text never panics, nor does drawing what it did.
        #[test]
        fn untrusted_text_never_panics(
            desc in "[bgmswS]{12}|\\PC{0,14}",
            ui_text in "D-?[0-9]{0,11}|\\PC{0,8}",
            moves in prop::collection::vec("[0-7]|S[0-7]{0,5}|\\PC{0,8}", 0..20),
            time in 0.0..1.0_f32,
        ) {
            let p = params("4x3");
            let valid = Inertia::validate_desc(&p, &desc).is_ok();
            let desc = if valid { desc.as_str() } else { "Sbgbmbsbwbbg" };
            let mut state = Inertia::new_game(&mut GameCtx::new(), &p, desc);
            let mut ui = Inertia::new_ui(Some(&state));
            Inertia::decode_ui(&mut ui, &ui_text, &state);
            let mut ds = Inertia::new_drawstate(&state);
            Inertia::set_size(&mut ds, &p, 32);
            for text in moves {
                let Ok(mv) = Inertia::decode_move(&state, &text) else { continue };
                prop_assert_eq!(Inertia::decode_move(&state, &encode(&mv)), Ok(mv.clone()));
                let Some(next) = Inertia::execute_move(&mut GameCtx::new(), &state, &mv) else {
                    continue;
                };
                ui.just_moved = true;
                Inertia::changed_state(&mut ui, &state, &next);
                let anim = Inertia::anim_length(&state, &next, 1, &mut ui) * time;
                Inertia::flash_length(&state, &next, 1, &mut ui);
                let mut api = puzzles_core::drawing::NullDrawing;
                let mut dr = Drawing::new(&mut api);
                Inertia::redraw(&mut dr, &mut ds, Some(&state), &next, 1, &ui, anim, 0.0);
                Inertia::redraw(&mut dr, &mut ds, None, &next, 1, &ui, 0.0, time);
                state = next;
            }
        }
    }
}
