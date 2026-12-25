//! Port of third_party/puzzles-c/pegs.c (upstream 616da16).
//!
//! Peg solitaire: jump a peg over a neighbour into a hole to remove the
//! neighbour, until one peg is left. Drag a peg to where it should land, or
//! move the cursor to it, press Enter and then the arrow key of the jump.
//!
//! Where C stops with a failed assertion, the port carries on: a second
//! press during a drag starts a new drag, and choosing the dragged peg with
//! the keyboard still draws the hole it was lifted from.

use std::fmt::Write as _;

use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
use puzzles_core::config::ConfigItem;
use puzzles_core::drawing::{Blitter, Drawing};
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;
use puzzles_core::sorted_set::SortedSet;

const PREFERRED_TILE_SIZE: i32 = 33;
/// Seconds per frame of the flash after winning.
const FLASH_FRAME: f32 = 0.13;

puzzles_core::palette! {
    /// Pegs's colours: the board and its bevel, the pegs, the holes, and
    /// both with the cursor on them.
    pub enum Col {
        Background => Role(Background),
        /// The light side of the bevel, and the flash's first frame.
        Highlight => Role(Highlight),
        /// The dark side of the bevel, and the flash's second frame.
        Lowlight => Role(Lowlight),
        Peg => Specific("peg"),
        /// The peg under the cursor (C's `COL_CURSOR`). Only its rim, once
        /// it is chosen to jump.
        CursorPeg => Specific("cursor_peg"),
        /// An empty hole (C's `COL_LOWLIGHT`).
        Hole => Role(Lowlight),
        /// The hole under the cursor (C's `COL_HIGHLIGHT`).
        CursorHole => Specific("cursor_hole"),
    }
}

/// The shape of the board.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Board {
    /// The classic cross, with the hole in the middle.
    Cross,
    /// The European octagon, with the hole in one of the places that can be
    /// solved.
    Octagon,
    /// A random shape, made by playing backwards.
    Random,
}

impl Board {
    const ALL: [Self; 3] = [Self::Cross, Self::Octagon, Self::Random];
    /// The names in the Custom dialog, in the order of [`ALL`](Self::ALL).
    const TITLES: &[&str] = &["Cross", "Octagon", "Random"];

    /// The name in parameter strings.
    fn keyword(self) -> &'static str {
        match self {
            Self::Cross => "cross",
            Self::Octagon => "octagon",
            Self::Random => "random",
        }
    }
}

/// Pegs's parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// Width in squares.
    pub w: i32,
    /// Height in squares.
    pub h: i32,
    /// The shape of the board.
    pub board: Board,
}

/// What a square holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cell {
    Hole,
    Peg,
    /// Not part of the board.
    Obstacle,
}

/// A jump played backwards, as the generator does: the peg at `(x, y)` goes
/// two squares along `(dx, dy)` and leaves a second peg halfway.
///
/// The field order is the order of C's `movecmp`, which decides the jump a
/// random number picks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct ReverseJump {
    y: i32,
    x: i32,
    dy: i32,
    dx: i32,
}

/// A board being generated.
struct Generator {
    w: i32,
    h: i32,
    grid: Vec<Cell>,
    /// The jumps possible now, by how many squares each would add to the
    /// board.
    #[doc(alias = "movetrees")]
    jumps: [SortedSet<ReverseJump>; 3],
}

impl Generator {
    fn new(w: i32, h: i32) -> Self {
        Self {
            w,
            h,
            grid: vec![Cell::Obstacle; w as usize * h as usize],
            jumps: std::array::from_fn(|_| SortedSet::new()),
        }
    }

    /// The squares a jump goes through, in order, or `None` if it leaves
    /// the grid.
    fn squares(&self, jump: ReverseJump) -> Option<[usize; 3]> {
        let index = |i: i32| {
            let (x, y) = (jump.x + i * jump.dx, jump.y + i * jump.dy);
            ((0..self.w).contains(&x) && (0..self.h).contains(&y))
                .then(|| y as usize * self.w as usize + x as usize)
        };
        Some([index(0)?, index(1)?, index(2)?])
    }

    /// Brings `jumps` up to date with a change to the square `(x, y)`.
    #[doc(alias = "update_moves")]
    fn update_jumps(&mut self, x: i32, y: i32) {
        for (dx, dy) in [(-1, 0), (0, -1), (1, 0), (0, 1)] {
            for pos in 0..3 {
                let jump = ReverseJump {
                    y: y - pos * dy,
                    x: x - pos * dx,
                    dy,
                    dx,
                };
                let Some(squares) = self.squares(jump) else {
                    continue;
                };
                let [from, middle, to] = squares.map(|i| self.grid[i]);
                let possible = from == Cell::Peg && middle != Cell::Peg && to != Cell::Peg;
                let cost =
                    usize::from(middle == Cell::Obstacle) + usize::from(to == Cell::Obstacle);
                for (c, jumps) in self.jumps.iter_mut().enumerate() {
                    if possible && c == cost {
                        jumps.find_or_insert(jump);
                    } else {
                        jumps.remove_item(&jump);
                    }
                }
            }
        }
    }

    /// Plays random jumps backwards from one peg in the middle, those that
    /// add the fewest squares first, until the board is plausibly full.
    #[doc(alias = "pegs_genmoves")]
    fn fill(&mut self, rng: &mut RandomState) {
        self.grid.fill(Cell::Obstacle);
        for jumps in &mut self.jumps {
            jumps.clear();
        }
        let (x, y) = (self.w / 2, self.h / 2);
        self.grid[y as usize * self.w as usize + x as usize] = Cell::Peg;
        self.update_jumps(x, y);

        for played in 0.. {
            // Once half the board could be full, jumps that add two squares
            // are no longer worth it.
            let costs = if played < self.grid.len() / 2 { 3 } else { 2 };
            let Some(jumps) = self.jumps[..costs].iter().find(|jumps| !jumps.is_empty()) else {
                break;
            };
            let jump = jumps[rng.upto(jumps.len() as u32) as usize];
            let Some([from, middle, to]) = self.squares(jump) else {
                break;
            };
            self.grid[from] = Cell::Hole;
            self.grid[middle] = Cell::Peg;
            self.grid[to] = Cell::Peg;
            for i in 0..3 {
                self.update_jumps(jump.x + i * jump.dx, jump.y + i * jump.dy);
            }
        }
    }

    /// Whether the board reaches all four edges of the grid.
    fn touches_every_edge(&self) -> bool {
        let w = self.w as usize;
        let on_board = |&cell: &Cell| cell != Cell::Obstacle;
        let last_row = self.grid.len() - w;
        self.grid[..w].iter().any(on_board)
            && self.grid[last_row..].iter().any(on_board)
            && self.grid.iter().step_by(w).any(on_board)
            && self.grid.iter().skip(w - 1).step_by(w).any(on_board)
    }
}

/// A random board that can be solved.
#[doc(alias = "pegs_generate")]
fn random_board(w: i32, h: i32, rng: &mut RandomState) -> Vec<Cell> {
    let mut generator = Generator::new(w, h);
    loop {
        generator.fill(rng);
        if generator.touches_every_edge() {
            return generator.grid;
        }
    }
}

/// The board that has a peg in every square where `on_board`, given the
/// distances from the middle column and row, is true.
fn symmetric_board(w: i32, h: i32, on_board: impl Fn(i32, i32) -> bool) -> Vec<Cell> {
    (0..h)
        .flat_map(|y| (0..w).map(move |x| ((x - w / 2).abs(), (y - h / 2).abs())))
        .map(|(cx, cy)| {
            if on_board(cx, cy) {
                Cell::Peg
            } else {
                Cell::Obstacle
            }
        })
        .collect()
}

/// Where the octagon's hole goes, from the middle: a corner, or two squares
/// or one from the middle. C proves that no other place can be solved.
fn octagon_hole(rng: &mut RandomState) -> (i32, i32) {
    fn coin(rng: &mut RandomState) -> bool {
        rng.upto(2) == 1
    }
    fn sign(rng: &mut RandomState) -> i32 {
        if coin(rng) { 1 } else { -1 }
    }
    let distance = match rng.upto(3) {
        0 => {
            let (dx, dy) = (sign(rng), sign(rng));
            return if coin(rng) {
                (dx, 3 * dy)
            } else {
                (3 * dx, dy)
            };
        }
        1 => 2,
        _ => 1,
    };
    let d = distance * sign(rng);
    if coin(rng) { (d, 0) } else { (0, d) }
}

/// A position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    w: i32,
    h: i32,
    /// One peg was left at some point.
    completed: bool,
    grid: Vec<Cell>,
}

impl State {
    fn index(&self, (x, y): (i32, i32)) -> Option<usize> {
        ((0..self.w).contains(&x) && (0..self.h).contains(&y))
            .then(|| y as usize * self.w as usize + x as usize)
    }

    /// `None` outside the grid.
    fn at(&self, pos: (i32, i32)) -> Option<Cell> {
        self.index(pos).map(|i| self.grid[i])
    }

    /// The squares a move jumps from, over and to, if it is legal.
    fn jump(&self, mv: Move) -> Option<[usize; 3]> {
        let Move { from, to } = mv;
        let squares = [self.index(from)?, self.index(mv.over()?)?, self.index(to)?];
        (squares.map(|i| self.grid[i]) == [Cell::Peg, Cell::Peg, Cell::Hole]).then_some(squares)
    }
}

/// A move: a peg jumps over another into a hole. Written
/// `<x>,<y>-<x>,<y>`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Move {
    /// The jumping peg's square, as column and row.
    pub from: (i32, i32),
    /// The hole it lands in, two squares away in a row or column.
    pub to: (i32, i32),
}

impl Move {
    /// The square jumped over, or `None` if the move isn't two squares
    /// along a row or column.
    fn over(self) -> Option<(i32, i32)> {
        let ((fx, fy), (tx, ty)) = (self.from, self.to);
        match (tx.checked_sub(fx)?, ty.checked_sub(fy)?) {
            (dx @ (-2 | 2), 0) => Some((fx + dx / 2, fy)),
            (0, dy @ (-2 | 2)) => Some((fx, fy + dy / 2)),
            _ => None,
        }
    }
}

/// A peg being dragged with the mouse.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Drag {
    /// The square it came from.
    from: (i32, i32),
    /// Where the pointer is, in pixels.
    pointer: (i32, i32),
}

/// The drag and the keyboard cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    drag: Option<Drag>,
    /// The cursor's square, always on the board.
    cursor: (i32, i32),
    visible: bool,
    /// The peg under the cursor is chosen: the next arrow key makes it
    /// jump.
    jumping: bool,
}

/// How the cursor marks a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    None,
    Cursor,
    /// The peg is chosen to jump.
    Jumping,
}

/// What was last drawn.
#[derive(Debug)]
pub struct DrawState {
    started: bool,
    /// Per square, how it was last drawn, or `None` if it never was.
    squares: Vec<Option<(Cell, Mark)>>,
    /// The colour behind the pegs, which changes while flashing.
    background: Option<Col>,
    /// What the dragged peg covers.
    drag_background: Option<Blitter>,
    /// The top left corner of the dragged peg, if one is drawn.
    dragged: Option<(i32, i32)>,
    tilesize: i32,
}

impl DrawState {
    fn border(&self) -> i32 {
        self.tilesize / 2
    }

    fn highlight_width(&self) -> i32 {
        self.tilesize / 16
    }

    /// C's `COORD`.
    fn coord(&self, x: i32) -> i32 {
        self.border() + x * self.tilesize
    }

    /// C's `FROMCOORD`.
    fn tile_at(&self, x: i32) -> i32 {
        (x + self.tilesize - self.border()) / self.tilesize - 1
    }
}

/// The Pegs puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Pegs;

impl Game for Pegs {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Pegs";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            w: 7,
            h: 7,
            board: Board::Cross,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (title, w, h, board) in [
            ("Cross 5x7", 5, 7, Board::Cross),
            ("Cross 7x7", 7, 7, Board::Cross),
            ("Cross 5x9", 5, 9, Board::Cross),
            ("Cross 7x9", 7, 9, Board::Cross),
            ("Cross 9x9", 9, 9, Board::Cross),
            ("Octagon", 7, 7, Board::Octagon),
            ("Random 5x5", 5, 5, Board::Random),
            ("Random 7x7", 7, 7, Board::Random),
            ("Random 9x9", 9, 9, Board::Random),
        ] {
            menu.add_preset(title, Params { w, h, board });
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
        if let Some(board) = Board::ALL.into_iter().find(|b| b.keyword().as_bytes() == s) {
            params.board = board;
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let board = if full { params.board.keyword() } else { "" };
        format!("{}x{}{board}", params.w, params.h)
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::choices("Board type", Board::TITLES, params.board as usize),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        let wrong = || GameError::new("Unexpected configuration fields");
        let [w, h, board] = config else {
            return Err(wrong());
        };
        let number = |item: &ConfigItem| {
            Ok::<_, GameError>(atoi(item.as_str().ok_or_else(wrong)?.as_bytes()))
        };
        Ok(Params {
            w: number(w)?,
            h: number(h)?,
            board: board
                .selected()
                .and_then(|i| Board::ALL.get(i).copied())
                .ok_or_else(wrong)?,
        })
    }

    fn validate_params(params: &Params, full: bool) -> Result<(), GameError> {
        let &Params { w, h, board } = params;
        let error = if full && (w <= 3 || h <= 3) {
            "Width and height must both be greater than three"
        } else if w < 1 || h < 1 {
            "Width and height must both be at least one"
        } else if w > i32::MAX / h {
            "Width times height must not be unreasonably large"
        } else if full
            && board == Board::Cross
            && !matches!((w, h), (5 | 7 | 9, 7 | 9) | (7 | 9, 5))
        {
            // The crosses known to be soluble from the middle hole:
            // http://www.gibell.net/pegsolitaire/GenCross/GenCrossBoards0.html
            "This board type is only supported at 5x7, 5x9, 7x7, 7x9, and 9x9"
        } else if full && board == Board::Octagon && (w, h) != (7, 7) {
            "This board type is only supported at 7x7"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    // C: pegs.c, new_game_desc()
    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let &Params { w, h, board } = params;
        let mut grid = match board {
            Board::Cross => symmetric_board(w, h, |cx, cy| cx <= 1 || cy <= 1),
            Board::Octagon => symmetric_board(w, h, |cx, cy| cx + cy <= 1 + w.max(h) / 2),
            Board::Random => random_board(w, h, rng),
        };
        let hole = match board {
            Board::Cross => Some((0, 0)),
            Board::Octagon => Some(octagon_hole(rng)),
            Board::Random => None,
        };
        if let Some((dx, dy)) = hole {
            grid[((h / 2 + dy) * w + w / 2 + dx) as usize] = Cell::Hole;
        }
        let letter = |&cell: &Cell| match cell {
            Cell::Peg => 'P',
            Cell::Hole => 'H',
            Cell::Obstacle => 'O',
        };
        NewDesc::new(grid.iter().map(letter).collect::<String>())
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let count = |letter: u8| desc.bytes().filter(|&c| c == letter).count();
        let error = if desc.len() != params.w as usize * params.h as usize {
            "Game description is wrong length"
        } else if !desc.bytes().all(|c| b"PHO".contains(&c)) {
            "Invalid character in game description"
        } else if count(b'P') < 2 {
            // The smallest game is "3x1:PPH".
            "Too few pegs in game description"
        } else if count(b'H') < 1 {
            "Too few holes in game description"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let cell = |letter| match letter {
            b'P' => Cell::Peg,
            b'H' => Cell::Hole,
            _ => Cell::Obstacle,
        };
        State {
            w: params.w,
            h: params.h,
            completed: false,
            grid: desc.bytes().map(cell).collect(),
        }
    }

    fn text_format(state: &State) -> Option<String> {
        let mut out = String::with_capacity(state.grid.len() + state.h as usize);
        for row in state.grid.chunks(state.w as usize) {
            out.extend(row.iter().map(|cell| match cell {
                Cell::Hole => '-',
                Cell::Peg => '*',
                Cell::Obstacle => ' ',
            }));
            out.push('\n');
        }
        Some(out)
    }

    /// Never [`Lost`](GameStatus::Lost): undo gets out of a dead end.
    fn status(state: &State) -> GameStatus {
        if state.completed {
            GameStatus::Won
        } else {
            GameStatus::Ongoing
        }
    }

    fn new_ui(state: Option<&State>) -> Ui {
        // The first square of the board, going down the columns.
        let cursor = state.and_then(|state| {
            (0..state.w)
                .flat_map(|x| (0..state.h).map(move |y| (x, y)))
                .find(|&pos| state.at(pos) != Some(Cell::Obstacle))
        });
        Ui {
            drag: None,
            cursor: cursor.unwrap_or((0, 0)),
            visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
            jumping: false,
        }
    }

    fn changed_state(ui: &mut Ui, _old: &State, _new: &State) {
        // The peg being moved may be gone.
        ui.drag = None;
        ui.jumping = false;
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        if !is_select(button) || !ui.visible {
            None
        } else if ui.jumping {
            Some("Cancel")
        } else if state.at(ui.cursor) == Some(Cell::Peg) {
            Some("Select")
        } else {
            None
        }
    }

    // C: pegs.c, interpret_move()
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
        match button.kind {
            ButtonKind::Mouse(MouseButton::Left, MouseAction::Press) => {
                let from = (ds.tile_at(x), ds.tile_at(y));
                match state.at(from) {
                    Some(Cell::Peg) => {
                        ui.drag = Some(Drag {
                            from,
                            pointer: (x, y),
                        });
                        ui.visible = false;
                        ui.jumping = false;
                        MoveResult::UiUpdate
                    }
                    Some(Cell::Hole) => MoveResult::NoEffect,
                    Some(Cell::Obstacle) | None => MoveResult::Unused,
                }
            }
            ButtonKind::Mouse(MouseButton::Left, MouseAction::Drag) => match &mut ui.drag {
                Some(drag) => {
                    drag.pointer = (x, y);
                    MoveResult::UiUpdate
                }
                None => MoveResult::Unused,
            },
            ButtonKind::Mouse(MouseButton::Left, MouseAction::Release) => match ui.drag.take() {
                Some(Drag { from, .. }) => {
                    let to = (ds.tile_at(x), ds.tile_at(y));
                    jump_or_update(state, Move { from, to })
                }
                None => MoveResult::Unused,
            },
            ButtonKind::Cursor(CursorKey::Select | CursorKey::Select2) => {
                if !ui.visible {
                    ui.visible = true;
                } else if ui.jumping {
                    ui.jumping = false;
                } else if state.at(ui.cursor) == Some(Cell::Peg) {
                    ui.jumping = true;
                } else {
                    return MoveResult::NoEffect;
                }
                MoveResult::UiUpdate
            }
            ButtonKind::Cursor(key) => arrow_key(state, ui, key),
            _ => MoveResult::Unused,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let [start, over, end] = from.jump(*mv)?;
        let mut state = from.clone();
        state.grid[start] = Cell::Hole;
        state.grid[over] = Cell::Hole;
        state.grid[end] = Cell::Peg;
        // The last peg may end anywhere, not only in the middle.
        let pegs = state.grid.iter().filter(|&&cell| cell == Cell::Peg);
        state.completed |= pegs.count() == 1;
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        let Move {
            from: (fx, fy),
            to: (tx, ty),
        } = mv;
        let _ = write!(out, "{fx},{fy}-{tx},{ty}");
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        // `sscanf("%d,%d-%d,%d")`: whatever follows is ignored.
        let mut rest = text.as_bytes();
        let mut number = |separator: &[u8]| {
            let (n, after) = rest.strip_prefix(separator).and_then(scan_int)?;
            rest = after;
            Some(n)
        };
        let mut numbers = || {
            let from = (number(b"")?, number(b",")?);
            let to = (number(b"-")?, number(b",")?);
            Some(Move { from, to })
        };
        numbers()
            .filter(|mv| state.at(mv.from).and(state.at(mv.to)).is_some() && mv.over().is_some())
            .ok_or(MoveParseError)
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let border = tilesize / 2;
        (
            tilesize * params.w + 2 * border,
            tilesize * params.h + 2 * border,
        )
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState {
            started: false,
            squares: vec![None; state.grid.len()],
            background: None,
            drag_background: None,
            dragged: None,
            tilesize: 0,
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
        ds.drag_background = Some(Blitter::new(tilesize, tilesize));
    }

    // C: pegs.c, game_redraw()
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
        let ts = ds.tilesize;
        let background = if flash_time > 0.0 {
            if (flash_time / FLASH_FRAME) as i32 % 2 == 0 {
                Col::Highlight
            } else {
                Col::Lowlight
            }
        } else {
            Col::Background
        };

        // Lift the dragged peg off first.
        if let Some((x, y)) = ds.dragged.take()
            && let Some(blitter) = &ds.drag_background
        {
            dr.blitter_load(blitter, x, y);
            dr.update(x, y, ts, ts);
        }

        if !ds.started {
            draw_board(dr, ds, state);
            ds.started = true;
        }

        for y in 0..state.h {
            for x in 0..state.w {
                let i = y as usize * state.w as usize + x as usize;
                let mut cell = state.grid[i];
                if cell == Cell::Obstacle {
                    continue;
                }
                if ui.drag.is_some_and(|drag| drag.from == (x, y)) {
                    // The peg was picked up.
                    cell = Cell::Hole;
                }
                let mark = if !ui.visible || ui.cursor != (x, y) {
                    Mark::None
                } else if ui.jumping {
                    Mark::Jumping
                } else {
                    Mark::Cursor
                };
                let look = Some((cell, mark));
                if ds.background != Some(background) || ds.squares[i] != look {
                    let (px, py) = (ds.coord(x), ds.coord(y));
                    dr.rect(px, py, ts, ts, background);
                    draw_cell(dr, ts, (px, py), cell, mark);
                    ds.squares[i] = look;
                }
            }
        }

        if let Some(Drag { pointer, .. }) = ui.drag
            && let Some(blitter) = &ds.drag_background
        {
            let (x, y) = (pointer.0 - ts / 2, pointer.1 - ts / 2);
            dr.blitter_save(blitter, x, y);
            draw_cell(dr, ts, (x, y), Cell::Peg, Mark::None);
            ds.dragged = Some((x, y));
        }

        ds.background = Some(background);
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if !old.completed && new.completed {
            2.0 * FLASH_FRAME
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        ui.visible.then(|| Rect {
            x: ds.coord(ui.cursor.0),
            y: ds.coord(ui.cursor.1),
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

/// The move if it is legal. If not, only a drag or a choice ended.
fn jump_or_update(state: &State, mv: Move) -> MoveResult<Move> {
    match state.jump(mv) {
        Some(_) => MoveResult::Move(mv),
        None => MoveResult::UiUpdate,
    }
}

/// Moves the cursor, or makes the chosen peg jump and the cursor with it.
fn arrow_key(state: &State, ui: &mut Ui, key: CursorKey) -> MoveResult<Move> {
    let from = ui.cursor;
    if std::mem::take(&mut ui.jumping) {
        let to = match key {
            CursorKey::Left => (from.0 - 2, from.1),
            CursorKey::Right => (from.0 + 2, from.1),
            CursorKey::Up => (from.0, from.1 - 2),
            _ => (from.0, from.1 + 2),
        };
        let result = jump_or_update(state, Move { from, to });
        if matches!(result, MoveResult::Move(_)) {
            ui.cursor = to;
        }
        return result;
    }
    let (mut x, mut y) = from;
    let _: MoveResult<Move> = move_cursor(
        Button::cursor(key),
        &mut x,
        &mut y,
        state.w,
        state.h,
        false,
        None,
    );
    ui.visible = true;
    // The cursor stays on the board, which can have any shape.
    if state.at((x, y)) != Some(Cell::Obstacle) {
        ui.cursor = (x, y);
    }
    MoveResult::UiUpdate
}

/// Draws the bevel around the board and the board itself, neither of which
/// ever changes.
fn draw_board(dr: &mut Drawing<'_>, ds: &DrawState, state: &State) {
    let ts = ds.tilesize;
    let hw = ds.highlight_width();
    // The top left corner of every square of the board.
    let squares: Vec<(i32, i32)> = (0..state.h)
        .flat_map(|y| (0..state.w).map(move |x| (x, y)))
        .filter(|&pos| state.at(pos) != Some(Cell::Obstacle))
        .map(|(x, y)| (ds.coord(x), ds.coord(y)))
        .collect();

    // Each square's whole bevel, as two triangles.
    for &(x, y) in &squares {
        let (left, top) = (x - hw, y - hw);
        let (right, bottom) = (x + ts + hw - 1, y + ts + hw - 1);
        let mut coords = [(right, top), (left, bottom), (left, top)];
        dr.polygon(&coords, Some(Col::Highlight), Col::Highlight);
        coords[2] = (right, bottom);
        dr.polygon(&coords, Some(Col::Lowlight), Col::Lowlight);
    }
    // All of it again but the two diagonal corners.
    for &(x, y) in &squares {
        dr.rect(x - hw, y - hw, ts + hw, ts + hw, Col::Highlight);
        dr.rect(x, y, ts + hw, ts + hw, Col::Lowlight);
    }
    // A trapezium inside each edge.
    for &(x, y) in &squares {
        for (dx, dy) in [(0, 1), (1, 0)] {
            for (s, sign, colour) in [(0, -1, Col::Highlight), (1, 1, Col::Lowlight)] {
                let start = (x + s * dx * (ts - 1), y + s * dy * (ts - 1));
                let end = (start.0 + dy * (ts - 1), start.1 + dx * (ts - 1));
                let coords = [
                    start,
                    end,
                    (end.0 - hw * (dy - sign * dx), end.1 - hw * (dx - sign * dy)),
                    (
                        start.0 + hw * (dy + sign * dx),
                        start.1 + hw * (dx + sign * dy),
                    ),
                ];
                dr.polygon(&coords, Some(colour), colour);
            }
        }
    }
    for &(x, y) in &squares {
        dr.rect(x, y, ts, ts, Col::Background);
    }

    dr.update(
        0,
        0,
        ts * state.w + 2 * ds.border(),
        ts * state.h + 2 * ds.border(),
    );
}

/// Draws a peg or a hole in the square whose top left corner is `(x, y)`,
/// over whatever is there.
#[doc(alias = "draw_tile")]
fn draw_cell(dr: &mut Drawing<'_>, ts: i32, (x, y): (i32, i32), cell: Cell, mark: Mark) {
    let mut disc = |radius: i32, colour: Col| {
        dr.circle(x + ts / 2, y + ts / 2, radius, Some(colour), colour);
    };
    match cell {
        Cell::Hole => {
            let marked = mark != Mark::None;
            disc(ts / 4, if marked { Col::CursorHole } else { Col::Hole });
        }
        Cell::Peg => {
            let (rim, middle) = match mark {
                Mark::None => (Col::Peg, Col::Peg),
                Mark::Cursor => (Col::CursorPeg, Col::CursorPeg),
                Mark::Jumping => (Col::CursorPeg, Col::Peg),
            };
            disc(ts / 3, rim);
            disc(ts / 4, middle);
        }
        Cell::Obstacle => {}
    }
    dr.update(x, y, ts, ts);
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn params(id: &str) -> Params {
        let mut p = Pegs::default_params();
        Pegs::decode_params(&mut p, id);
        p
    }

    fn game(id: &str, desc: &str) -> State {
        let p = params(id);
        assert_eq!(Pegs::validate_desc(&p, desc), Ok(()));
        Pegs::new_game(&mut GameCtx::new(), &p, desc)
    }

    fn encode(mv: &Move) -> String {
        let mut s = String::new();
        Pegs::encode_move(mv, &mut s);
        s
    }

    fn play(state: &State, text: &str) -> Option<State> {
        let mv = Pegs::decode_move(state, text).expect("a valid move");
        Pegs::execute_move(&mut GameCtx::new(), state, &mv)
    }

    fn text(state: &State) -> String {
        Pegs::text_format(state).expect("Pegs has a text format")
    }

    fn input(state: &State, ui: &mut Ui, (x, y): (i32, i32), button: Button) -> MoveResult<Move> {
        let mut ds = Pegs::new_drawstate(state);
        // Square (x, y) starts at (10 + 20x, 10 + 20y).
        ds.tilesize = 20;
        Pegs::interpret_move(state, ui, &ds, x, y, button)
    }

    fn key(state: &State, ui: &mut Ui, key: CursorKey) -> MoveResult<Move> {
        input(state, ui, (0, 0), Button::cursor(key))
    }

    fn mouse(state: &State, ui: &mut Ui, at: (i32, i32), action: MouseAction) -> MoveResult<Move> {
        input(state, ui, at, Button::mouse(MouseButton::Left, action))
    }

    #[test]
    fn params_parse_like_c() {
        for (s, canonical) in [
            ("5", "5x5cross"),
            ("5x7", "5x7cross"),
            ("7x7octagon", "7x7octagon"),
            ("6random", "6x6random"),
            // The board's name must match to the end.
            ("6x5randomly", "6x5cross"),
            ("6x5 random", "6x5cross"),
            ("", "0x0cross"),
        ] {
            assert_eq!(Pegs::encode_params(&params(s), true), canonical, "{s:?}");
        }
        assert_eq!(Pegs::encode_params(&params("6x5random"), false), "6x5");
    }

    #[test]
    fn descriptions_validate_like_c() {
        let p = params("4x1");
        for (desc, err) in [
            ("PPHO", None),
            ("PPH", Some("Game description is wrong length")),
            ("PPHOO", Some("Game description is wrong length")),
            ("PPHx", Some("Invalid character in game description")),
            ("PPé", Some("Invalid character in game description")),
            ("PHHO", Some("Too few pegs in game description")),
            ("PPPO", Some("Too few holes in game description")),
        ] {
            assert_eq!(
                Pegs::validate_desc(&p, desc).err().map(|e| e.0),
                err.map(Into::into),
                "{desc:?}"
            );
        }
    }

    #[test]
    fn a_jump_removes_the_peg_it_passes_over() {
        let state = game("4x1", "PPHP");
        let state = play(&state, "0,0-2,0").expect("legal");
        assert_eq!(text(&state), "--**\n");
        assert_eq!(Pegs::status(&state), GameStatus::Ongoing);
        let won = play(&state, "3,0-1,0").expect("legal");
        assert_eq!(text(&won), "-*--\n");
        assert_eq!(Pegs::status(&won), GameStatus::Won);
        let mut ui = Pegs::new_ui(Some(&state));
        assert!(Pegs::flash_length(&state, &won, 1, &mut ui) > 0.0);
    }

    #[test]
    fn only_a_peg_over_a_peg_into_a_hole_is_legal() {
        let state = game("5x1", "PHPPO");
        for text in ["0,0-2,0", "1,0-3,0", "2,0-4,0", "2,0-0,0"] {
            assert_eq!(play(&state, text), None, "{text}");
        }
    }

    #[test]
    fn moves_decode_like_c() {
        let state = game("3x3", "PPHPPHPPH");
        for (text, canonical) in [
            ("0,0-2,0", Some("0,0-2,0")),
            (" 0, +1- 2,1junk", Some("0,1-2,1")),
            ("0,0-1,0", None),
            ("0,0-2,2", None),
            ("0,0-0,0", None),
            ("1,0-3,0", None),
            ("-1,0-1,0", None),
            ("0,0--2,0", None),
            ("0 ,0-2,0", None),
            ("0,0-2,", None),
            ("", None),
        ] {
            let decoded = Pegs::decode_move(&state, text).ok();
            assert_eq!(
                decoded.as_ref().map(encode).as_deref(),
                canonical,
                "{text:?}"
            );
        }
    }

    #[test]
    fn dragging_a_peg_makes_the_jump_where_it_is_dropped() {
        let state = game("4x1", "PPHO");
        let mut ui = Pegs::new_ui(Some(&state));
        let (peg, hole, obstacle) = ((20, 20), (60, 20), (80, 20));
        assert_eq!(
            mouse(&state, &mut ui, hole, MouseAction::Press),
            MoveResult::NoEffect
        );
        assert_eq!(
            mouse(&state, &mut ui, obstacle, MouseAction::Press),
            MoveResult::Unused
        );
        for (drop, result) in [
            (obstacle, MoveResult::UiUpdate),
            ((-50, -50), MoveResult::UiUpdate),
            (
                hole,
                MoveResult::Move(Move {
                    from: (0, 0),
                    to: (2, 0),
                }),
            ),
        ] {
            assert_eq!(
                mouse(&state, &mut ui, peg, MouseAction::Press),
                MoveResult::UiUpdate
            );
            assert_eq!(
                mouse(&state, &mut ui, drop, MouseAction::Drag),
                MoveResult::UiUpdate
            );
            assert_eq!(mouse(&state, &mut ui, drop, MouseAction::Release), result);
            assert_eq!(ui.drag, None);
        }
    }

    #[test]
    fn the_keyboard_chooses_a_peg_then_a_direction() {
        let state = game("4x1", "OPPH");
        let mut ui = Pegs::new_ui(Some(&state));
        ui.visible = false;
        assert_eq!(ui.cursor, (1, 0));
        // The first press only shows the cursor.
        assert_eq!(
            key(&state, &mut ui, CursorKey::Select),
            MoveResult::UiUpdate
        );
        assert!(ui.visible && !ui.jumping);
        // It never leaves the board.
        key(&state, &mut ui, CursorKey::Left);
        assert_eq!(ui.cursor, (1, 0));

        key(&state, &mut ui, CursorKey::Select);
        assert!(ui.jumping);
        assert_eq!(key(&state, &mut ui, CursorKey::Up), MoveResult::UiUpdate);
        assert!(!ui.jumping);
        key(&state, &mut ui, CursorKey::Select);
        assert_eq!(
            key(&state, &mut ui, CursorKey::Right),
            MoveResult::Move(Move {
                from: (1, 0),
                to: (3, 0)
            })
        );
        // The cursor goes with the peg.
        assert_eq!(ui.cursor, (3, 0));
    }

    /// C asserts in both cases; its mid-end rules out the first.
    #[test]
    fn mixing_mouse_and_keyboard_never_panics() {
        let state = game("4x1", "PPHO");
        let mut ui = Pegs::new_ui(Some(&state));
        let mut ds = Pegs::new_drawstate(&state);
        Pegs::set_size(&mut ds, &params("4x1"), 20);
        mouse(&state, &mut ui, (20, 20), MouseAction::Press);
        mouse(&state, &mut ui, (40, 20), MouseAction::Press);
        assert_eq!(ui.drag.map(|drag| drag.from), Some((1, 0)));
        ui.cursor = (1, 0);
        key(&state, &mut ui, CursorKey::Select);
        key(&state, &mut ui, CursorKey::Select);
        assert!(ui.jumping);
        let mut api = puzzles_core::drawing::NullDrawing;
        let mut dr = Drawing::new(&mut api);
        Pegs::redraw(&mut dr, &mut ds, None, &state, 1, &ui, 0.0, 0.0);
        assert_eq!(ds.squares[1], Some((Cell::Hole, Mark::Jumping)));
    }

    #[test]
    fn octagons_start_with_one_of_the_twelve_soluble_holes() {
        let p = params("7x7octagon");
        let mut holes = std::collections::BTreeSet::new();
        for seed in 0..200 {
            let mut rng = RandomState::new(format!("{seed}").as_bytes());
            let desc = Pegs::new_desc(&p, &mut rng, false).desc;
            assert_eq!(desc.matches('H').count(), 1);
            assert_eq!(desc.matches('P').count(), 36);
            holes.extend(desc.find('H'));
        }
        // From C's diagram, `Y` where the hole can go.
        let diagram = "  Y.Y   ..Y.. Y..Y..Y.YY.YY.Y..Y..Y ..Y..   Y.Y  ";
        let soluble = diagram.match_indices('Y').map(|(i, _)| i);
        assert_eq!(holes, soluble.collect());
    }

    proptest! {
        #[test]
        fn random_boards_reach_every_edge(w in 4..12_i32, h in 4..12_i32, seed: u64) {
            let mut rng = RandomState::new(&seed.to_le_bytes());
            let p = Params { w, h, board: Board::Random };
            let desc = Pegs::new_desc(&p, &mut rng, false).desc;
            prop_assert_eq!(Pegs::validate_desc(&p, &desc), Ok(()));
            let rows: Vec<&str> = desc.as_bytes().chunks(w as usize)
                .map(|row| std::str::from_utf8(row).expect("ASCII")).collect();
            let used = |s: &str| s.contains(['P', 'H']);
            prop_assert!(used(rows[0]) && used(rows[rows.len() - 1]));
            prop_assert!(rows.iter().any(|r| used(&r[..1])));
            prop_assert!(rows.iter().any(|r| used(&r[r.len() - 1..])));
        }

        /// Untrusted text never panics, nor does drawing what it did.
        #[test]
        fn untrusted_text_never_panics(
            desc in "[PHO]{12}|\\PC{0,14}",
            moves in prop::collection::vec("[0-3],[0-2]-[0-3],[0-2]|[0-9,-]{0,24}|\\PC{0,8}", 0..20),
            flash in 0.0..1.0_f32,
        ) {
            let p = params("4x3");
            let valid = Pegs::validate_desc(&p, &desc).is_ok();
            let desc = if valid { desc.as_str() } else { "PPHOPPPHOHPP" };
            let mut state = Pegs::new_game(&mut GameCtx::new(), &p, desc);
            let ui = Pegs::new_ui(Some(&state));
            let mut ds = Pegs::new_drawstate(&state);
            Pegs::set_size(&mut ds, &p, 33);
            for text in moves {
                let Ok(mv) = Pegs::decode_move(&state, &text) else { continue };
                prop_assert_eq!(Pegs::decode_move(&state, &encode(&mv)), Ok(mv));
                let Some(next) = Pegs::execute_move(&mut GameCtx::new(), &state, &mv) else {
                    continue;
                };
                let mut api = puzzles_core::drawing::NullDrawing;
                let mut dr = Drawing::new(&mut api);
                Pegs::redraw(&mut dr, &mut ds, None, &next, 1, &ui, 0.0, flash);
                state = next;
            }
        }
    }
}
