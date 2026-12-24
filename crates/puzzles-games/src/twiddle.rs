//! Port of third_party/puzzles-c/twiddle.c (upstream 616da16).
//!
//! Put numbered tiles into order by turning square blocks of them a quarter
//! turn at a time. In the orientable types the tiles must also end up the
//! right way up. Click the centre of a block to turn it anticlockwise, or
//! clockwise with the right button; from the keyboard, move the cursor over
//! the blocks, or turn those at the corners, edges and centre with `a` to
//! `d` and the keypad. Solve jumps to the solved position (as practice, not
//! as a hint).

use std::f32::consts::{FRAC_PI_2, PI};
use std::fmt::Write as _;

use puzzles_core::button::{Button, ButtonKind, CursorKey, Modifiers, MouseAction, MouseButton};
use puzzles_core::config::ConfigItem;
use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

const PREFERRED_TILE_SIZE: i32 = 48;
/// Seconds a turn takes, for each unit of the square root of the block size
/// less one.
const ANIM_PER_BLKSIZE_UNIT: f32 = 0.13;
/// Seconds per frame of the completion flash.
const FLASH_FRAME: f32 = 0.13;

puzzles_core::palette! {
    /// Twiddle's colours: bevelled tiles, their shades while turning, the
    /// orientation triangles and the keyboard cursor.
    ///
    /// C draws the triangles in one of the turning shades. Those shades are
    /// set by each theme: computed from the background, as in C, they would
    /// swap light and dark in a dark theme.
    pub enum Col {
        Background => Role(Background),
        Text => Role(Ink),
        Highlight => Role(Highlight),
        /// Between the face and the highlight, on the edges of a turning tile.
        HighlightGentle => Specific("highlight_gentle"),
        Lowlight => Role(Lowlight),
        /// Between the face and the lowlight, on the edges of a turning tile.
        LowlightGentle => Specific("lowlight_gentle"),
        /// The cursor's top and left edges.
        CursorHighlight => Role(Cursor),
        /// The cursor's bottom and right edges.
        CursorLowlight => Role(Cursor),
        /// The triangle that shows a tile's orientation (C's
        /// `COL_LOWLIGHT_GENTLE`).
        Orientation => Specific("orientation"),
    }
}

/// Twiddle's parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// Width in tiles.
    pub w: i32,
    /// Height in tiles.
    pub h: i32,
    /// Width and height of the blocks that turn, in tiles.
    pub n: i32,
    /// All tiles of a row have the same number.
    pub rowsonly: bool,
    /// The tiles must also end up the right way up.
    pub orientable: bool,
    /// How many random turns shuffle the grid, shown to the player as a
    /// target. 0 for a thorough shuffle and no target.
    pub movetarget: i32,
}

/// A tile: its number times four, plus how many quarter turns
/// anticlockwise it has made from upright.
///
/// Packed as in C, whose comparisons and overflow for numbers beyond
/// `i32::MAX / 4` (in a hand-written description) then come out the same.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct Tile(i32);

impl Tile {
    fn new(number: i32) -> Self {
        Self(number.wrapping_mul(4))
    }

    fn number(self) -> i32 {
        self.0 / 4
    }

    /// Quarter turns anticlockwise from upright, 0 to 3.
    fn orientation(self) -> usize {
        (self.0 & 3) as usize
    }

    fn turned(self, dir: i32) -> Self {
        Self((self.0 & !3) | (self.0.wrapping_add(dir) & 3))
    }

    fn upright(self) -> Self {
        Self(self.0 & !3)
    }
}

/// A turn of one block.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rotation {
    /// Column of the block's left tiles.
    pub x: i32,
    /// Row of the block's top tiles.
    pub y: i32,
    /// Quarter turns anticlockwise; clockwise if negative. The game makes 1
    /// and -1, but a save file can hold any number.
    pub dir: i32,
}

/// A position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    w: i32,
    h: i32,
    n: i32,
    orientable: bool,
    tiles: Vec<Tile>,
    /// The move count when the puzzle was completed; 0 until then.
    completed: i32,
    /// Solve was used (no completion flash).
    used_solve: bool,
    movecount: i32,
    movetarget: i32,
    /// The last turn, for the animation.
    last: Option<Rotation>,
}

impl State {
    fn xy(&self, i: usize) -> (i32, i32) {
        let i = i as i32;
        (i % self.w, i / self.w)
    }

    /// Whether a block's top left tile can be at `(x, y)`.
    fn has_block(&self, x: i32, y: i32) -> bool {
        (0..=self.w - self.n).contains(&x) && (0..=self.h - self.n).contains(&y)
    }

    /// Whether square `(x, y)` is in the block at `block`.
    fn in_block(&self, (x, y): (i32, i32), block: (i32, i32)) -> bool {
        (block.0..block.0 + self.n).contains(&x) && (block.1..block.1 + self.n).contains(&y)
    }
}

/// A move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Turn a block: `M<x>,<y>,<dir>`.
    Rotate(Rotation),
    /// Jump to the solved position: `S`.
    Solve,
}

/// The keyboard cursor, which covers a block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    /// Column of the block's left tiles.
    x: i32,
    /// Row of the block's top tiles.
    y: i32,
    visible: bool,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    started: bool,
    bgcolour: Col,
    /// Per square, the tile last drawn there, or `None` if it must be drawn
    /// again (never drawn, or mid-turn).
    tiles: Vec<Option<Tile>>,
    tilesize: i32,
    /// Where the cursor was drawn.
    cursor: Option<(i32, i32)>,
}

impl DrawState {
    fn border(&self) -> i32 {
        self.tilesize / 2
    }

    fn highlight_width(&self) -> i32 {
        self.tilesize / 20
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

/// The Twiddle puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Twiddle;

/// Turns the `n` × `n` block of `turn` in a grid `w` tiles wide. The block
/// must be inside the grid.
#[doc(alias = "do_rotate")]
fn rotate_block(tiles: &mut [Tile], w: i32, n: i32, orientable: bool, turn: Rotation) {
    let dir = turn.dir & 3;
    if dir == 0 {
        return;
    }
    let index = |(x, y): (i32, i32)| ((turn.y + y) * w + turn.x + x) as usize;
    let turned = |tile: Tile| if orientable { tile.turned(dir) } else { tile };

    // A quarter of the block (less the centre of an odd one), each square of
    // it with the three it takes turns with.
    for i in 0..(n + 1) / 2 {
        for j in 0..n / 2 {
            let squares = [
                (i, j),
                (n - j - 1, i),
                (n - i - 1, n - j - 1),
                (j, n - i - 1),
            ]
            .map(index);
            let before = squares.map(|s| tiles[s]);
            for (k, square) in squares.into_iter().enumerate() {
                tiles[square] = turned(before[(k + dir as usize) % 4]);
            }
        }
    }
    if n % 2 != 0 {
        let centre = index((n / 2, n / 2));
        tiles[centre] = turned(tiles[centre]);
    }
}

/// Whether the numbers never go down and every tile that can turn is
/// upright.
#[doc(alias = "grid_complete")]
fn is_complete(tiles: &[Tile], orientable: bool) -> bool {
    tiles.is_sorted() && (!orientable || tiles.iter().all(|t| t.orientation() == 0))
}

/// Shuffles a grid by `total_moves` random turns.
///
/// A turn that undoes the last ones of its block, or would be the third the
/// same way, is drawn again. Turning a block clears that record for the
/// blocks that overlap it.
// C: twiddle.c, new_game_desc(), the body of the outer loop
fn shuffle(tiles: &mut [Tile], params: &Params, total_moves: i64, rng: &mut RandomState) {
    let Params { w, h, n, .. } = *params;
    // The number of places for a block.
    let (rw, rh) = (w - n + 1, h - n + 1);
    // The net turns of each block since anything overlapping it turned.
    let mut prev_moves = vec![0_i32; rw as usize * rh as usize];

    for _ in 0..total_moves {
        let (x, y, dir) = loop {
            let x = rng.upto(rw as u32) as i32;
            let y = rng.upto(rh as u32) as i32;
            let dir = 2 * rng.upto(2) as i32 - 1;
            let prev = prev_moves[(y * rw + x) as usize];
            let next = prev + dir;
            // With a single block, every turn repeats or undoes the last.
            let single = w == n && h == n;
            if single || (next.abs() >= prev.abs() && next.abs() <= 2) {
                break (x, y, dir);
            }
        };
        rotate_block(tiles, w, n, params.orientable, Rotation { x, y, dir });

        let at = (y * rw + x) as usize;
        let own = prev_moves[at] + dir;
        for oy in (y - n + 1).max(0)..(y + n).min(rh) {
            for ox in (x - n + 1).max(0)..(x + n).min(rw) {
                prev_moves[(oy * rw + ox) as usize] = 0;
            }
        }
        prev_moves[at] = own;
    }
}

impl Game for Twiddle {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Twiddle";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;
    const WANTS_STATUSBAR: bool = true;

    fn default_params() -> Params {
        Params {
            w: 3,
            h: 3,
            n: 2,
            rowsonly: false,
            orientable: false,
            movetarget: 0,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (title, size, n, rowsonly, orientable) in [
            ("3x3 rows only", 3, 2, true, false),
            ("3x3 normal", 3, 2, false, false),
            ("3x3 orientable", 3, 2, false, true),
            ("4x4 normal", 4, 2, false, false),
            ("4x4 orientable", 4, 2, false, true),
            ("4x4, rotating 3x3 blocks", 4, 3, false, false),
            ("5x5, rotating 3x3 blocks", 5, 3, false, false),
            ("6x6, rotating 4x4 blocks", 6, 4, false, false),
        ] {
            menu.add_preset(
                title,
                Params {
                    w: size,
                    h: size,
                    n,
                    rowsonly,
                    orientable,
                    movetarget: 0,
                },
            );
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let mut s = s.as_bytes();
        let w = atoi(s);
        *params = Params {
            w,
            h: w,
            ..Self::default_params()
        };
        s = skip_digits(s);
        if let [b'x', rest @ ..] = s {
            params.h = atoi(rest);
            s = skip_digits(rest);
        }
        if let [b'n', rest @ ..] = s {
            params.n = atoi(rest);
            s = skip_digits(rest);
        }
        while let [letter, rest @ ..] = s {
            s = rest;
            match letter {
                b'r' => params.rowsonly = true,
                b'o' => params.orientable = true,
                b'm' => {
                    params.movetarget = atoi(s);
                    s = skip_digits(s);
                }
                _ => {}
            }
        }
    }

    fn encode_params(params: &Params, _full: bool) -> String {
        let mut out = format!("{}x{}n{}", params.w, params.h, params.n);
        if params.rowsonly {
            out.push('r');
        }
        if params.orientable {
            out.push('o');
        }
        // Always included: the target is shown to the player.
        if params.movetarget != 0 {
            let _ = write!(out, "m{}", params.movetarget);
        }
        out
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::string("Rotating block size", params.n.to_string()),
            ConfigItem::boolean("One number per row", params.rowsonly),
            ConfigItem::boolean("Orientation matters", params.orientable),
            ConfigItem::string("Number of shuffling moves", params.movetarget.to_string()),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        let wrong = || GameError::new("Unexpected configuration fields");
        let [w, h, n, rowsonly, orientable, movetarget] = config else {
            return Err(wrong());
        };
        let number = |item: &ConfigItem| {
            Ok::<_, GameError>(atoi(item.as_str().ok_or_else(wrong)?.as_bytes()))
        };
        Ok(Params {
            w: number(w)?,
            h: number(h)?,
            n: number(n)?,
            rowsonly: rowsonly.as_bool().ok_or_else(wrong)?,
            orientable: orientable.as_bool().ok_or_else(wrong)?,
            movetarget: number(movetarget)?,
        })
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        let error = if params.n < 2 {
            "Rotating block size must be at least two"
        } else if params.w < params.n {
            "Width must be at least the rotating block size"
        } else if params.h < params.n {
            "Height must be at least the rotating block size"
        } else if params.w > i32::MAX / params.h {
            "Width times height must not be unreasonably large"
        } else if params.movetarget < 0 {
            "Number of shuffling moves may not be negative"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let Params { w, h, n, .. } = *params;
        let mut tiles: Vec<Tile> = (0..w * h)
            .map(|i| if params.rowsonly { i / w } else { i })
            .map(|i| Tile::new(i + 1))
            .collect();

        let total_moves = if params.movetarget != 0 {
            i64::from(params.movetarget)
        } else {
            // One more at random, or some grids would only ever get
            // arrangements of one parity.
            [w, h, n, n, 2].map(i64::from).iter().product::<i64>() + i64::from(rng.upto(2))
        };
        loop {
            shuffle(&mut tiles, params, total_moves, rng);
            if !is_complete(&tiles, params.orientable) {
                break;
            }
        }

        let mut desc = String::new();
        for (i, tile) in tiles.iter().enumerate() {
            if !params.orientable && i > 0 {
                desc.push(',');
            }
            let _ = write!(desc, "{}", tile.number());
            if params.orientable {
                desc.push(['u', 'l', 'd', 'r'][tile.orientation()]);
            }
        }
        NewDesc::new(desc)
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let area = params.w * params.h;
        let mut rest = desc.as_bytes();
        for i in 0..area {
            if !rest.first().is_some_and(u8::is_ascii_digit) {
                return Err(GameError::new("Not enough numbers in string"));
            }
            rest = skip_digits(rest);
            if params.orientable {
                // As in C, anything may follow the last letter.
                let [b'l' | b'r' | b'u' | b'd', after @ ..] = rest else {
                    return Err(GameError::new("Expected orientation letter after number"));
                };
                rest = after;
            } else if i < area - 1 {
                rest = rest
                    .strip_prefix(b",")
                    .ok_or_else(|| GameError::new("Expected comma after number"))?;
            } else if !rest.is_empty() {
                return Err(GameError::new("Excess junk at end of string"));
            }
        }
        Ok(())
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let mut rest = desc.as_bytes();
        let tiles = (0..params.w * params.h)
            .map(|_| {
                let tile = Tile::new(atoi(rest));
                rest = skip_digits(rest);
                let Some((separator, after)) = rest.split_first() else {
                    return tile;
                };
                rest = after;
                match separator {
                    b'l' if params.orientable => tile.turned(1),
                    b'd' if params.orientable => tile.turned(2),
                    b'r' if params.orientable => tile.turned(3),
                    _ => tile,
                }
            })
            .collect();
        State {
            w: params.w,
            h: params.h,
            n: params.n,
            orientable: params.orientable,
            tiles,
            completed: 0,
            used_solve: false,
            movecount: 0,
            movetarget: params.movetarget,
            last: None,
        }
    }

    fn solve(_original: &State, _current: &State, _aux: Option<&str>) -> Result<Move, GameError> {
        Ok(Move::Solve)
    }

    fn text_format(state: &State) -> Option<String> {
        let numbers: Vec<String> = state.tiles.iter().map(|t| t.number().to_string()).collect();
        let col = numbers.iter().map(String::len).max().unwrap_or(0);
        let mut out = String::with_capacity(numbers.len() * (col + 2));
        for (i, (number, tile)) in numbers.iter().zip(&state.tiles).enumerate() {
            let _ = write!(out, "{number:>col$}");
            if state.orientable {
                out.push(['^', '<', 'v', '>'][tile.orientation()]);
            }
            out.push(if state.xy(i).0 + 1 == state.w {
                '\n'
            } else {
                ' '
            });
        }
        Some(out)
    }

    fn status(state: &State) -> GameStatus {
        if state.completed != 0 {
            GameStatus::Won
        } else {
            GameStatus::Ongoing
        }
    }

    fn new_ui(_state: Option<&State>) -> Ui {
        Ui {
            x: 0,
            y: 0,
            visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
        }
    }

    fn current_key_label(ui: &Ui, _state: &State, button: Button) -> Option<&'static str> {
        if !ui.visible || !button.mods.is_empty() {
            return None;
        }
        match button.kind {
            ButtonKind::Cursor(CursorKey::Select) => Some("Turn left"),
            ButtonKind::Cursor(CursorKey::Select2) => Some("Turn right"),
            _ => None,
        }
    }

    // C: twiddle.c, interpret_move()
    fn interpret_move(
        state: &State,
        ui: &mut Ui,
        ds: &DrawState,
        x: i32,
        y: i32,
        button: Button,
    ) -> MoveResult<Move> {
        // Where the last column and row of blocks start.
        let (right, bottom) = (state.w - state.n, state.h - state.n);
        let button = Button::new(button.kind).with(button.mods & Modifiers::NUM_KEYPAD);
        if button.is_cursor_move() {
            let (w, h) = (right + 1, bottom + 1);
            let visible = Some(&mut ui.visible);
            return move_cursor(button, &mut ui.x, &mut ui.y, w, h, false, visible);
        }

        let keypad = !button.mods.is_empty();
        let (x, y, dir) = match button.kind {
            ButtonKind::Mouse(b @ (MouseButton::Left | MouseButton::Right), MouseAction::Press)
                if !keypad =>
            {
                // A block is turned by its centre, not its corner.
                let offset = (state.n - 1) * ds.tilesize / 2;
                let (x, y) = (ds.tile_at(x - offset), ds.tile_at(y - offset));
                if !state.has_block(x, y) {
                    return MoveResult::Unused;
                }
                ui.visible = false;
                (x, y, if b == MouseButton::Left { 1 } else { -1 })
            }
            ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) if !keypad => {
                if !ui.visible {
                    ui.visible = true;
                    return MoveResult::UiUpdate;
                }
                let dir = if key == CursorKey::Select { 1 } else { -1 };
                (ui.x, ui.y, dir)
            }
            // The corners, in reading order.
            ButtonKind::Key(c @ ('a'..='d' | 'A'..='D')) if !keypad => {
                let x = if matches!(c, 'a' | 'A' | 'c' | 'C') {
                    0
                } else {
                    right
                };
                let y = if matches!(c, 'a' | 'A' | 'b' | 'B') {
                    0
                } else {
                    bottom
                };
                (x, y, if c.is_ascii_lowercase() { 1 } else { -1 })
            }
            // Corners, edges and centre, as the keypad is laid out.
            ButtonKind::Key(c @ '1'..='9') if keypad => {
                let digit = u32::from(c) - u32::from('1');
                let along = |third: u32, last: i32| match third {
                    0 => Some(0),
                    1 => (last % 2 == 0).then_some(last / 2),
                    _ => Some(last),
                };
                let (Some(x), Some(y)) = (along(digit % 3, right), along(2 - digit / 3, bottom))
                else {
                    return MoveResult::Unused; // no block is in the middle
                };
                (x, y, 1)
            }
            _ => return MoveResult::Unused,
        };
        MoveResult::Move(Move::Rotate(Rotation { x, y, dir }))
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        let Move::Rotate(turn) = *mv else {
            state.tiles.sort_unstable();
            for tile in &mut state.tiles {
                *tile = tile.upright();
            }
            state.used_solve = true;
            state.completed = 1;
            state.movecount = 1;
            return Some(state);
        };
        if !from.has_block(turn.x, turn.y) {
            return None;
        }
        state.movecount += 1;
        rotate_block(&mut state.tiles, from.w, from.n, from.orientable, turn);
        state.last = Some(turn);
        if state.completed == 0 && is_complete(&state.tiles, state.orientable) {
            state.completed = state.movecount;
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        match *mv {
            Move::Rotate(Rotation { x, y, dir }) => {
                let _ = write!(out, "M{x},{y},{dir}");
            }
            Move::Solve => out.push('S'),
        }
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        // As C's execute_move: exactly `S`, or `sscanf("%d,%d,%d")` after the
        // `M` (trailing text ignored), on a block inside the grid.
        if text == "S" {
            return Ok(Move::Solve);
        }
        let rest = text.as_bytes().strip_prefix(b"M").ok_or(MoveParseError)?;
        let (x, rest) = scan_int(rest).ok_or(MoveParseError)?;
        let rest = rest.strip_prefix(b",").ok_or(MoveParseError)?;
        let (y, rest) = scan_int(rest).ok_or(MoveParseError)?;
        let rest = rest.strip_prefix(b",").ok_or(MoveParseError)?;
        let (dir, _) = scan_int(rest).ok_or(MoveParseError)?;
        if !state.has_block(x, y) {
            return Err(MoveParseError);
        }
        Ok(Move::Rotate(Rotation { x, y, dir }))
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
            bgcolour: Col::Background,
            tiles: vec![None; state.tiles.len()],
            tilesize: 0,
            cursor: None,
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
    }

    // C: twiddle.c, game_redraw()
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
        let bgcolour = if flash_time > 0.0 {
            let frame = (flash_time / FLASH_FRAME) as i32;
            if frame % 2 != 0 {
                Col::Lowlight
            } else {
                Col::Highlight
            }
        } else {
            Col::Background
        };

        if !ds.started {
            draw_recess(dr, ds, state);
            ds.started = true;
        }

        // The turn being animated: the last one, or undoing it.
        let turn = old.and_then(|old| {
            if dir > 0 {
                state.last
            } else {
                old.last.map(|last| Rotation {
                    dir: last.dir.wrapping_neg(),
                    ..last
                })
            }
        });
        let turning =
            turn.map(|turn| Turning::new(ds, state.n, turn, anim_time / anim_length(state)));
        if let Some(t) = &turning {
            dr.rect(t.x, t.y, t.size, t.size, bgcolour);
        }

        let cursor = ui.visible.then_some((ui.x, ui.y));
        let cursor_moved = cursor != ds.cursor;
        // In line with one of the cursor's edges (C draws the whole rows and
        // columns again, not only the block).
        let last = state.n - 1;
        let in_line = |(x, y): (i32, i32), cursor: Option<(i32, i32)>| {
            cursor.is_some_and(|(cx, cy)| x == cx || x == cx + last || y == cy || y == cy + last)
        };

        for (i, &tile) in state.tiles.iter().enumerate() {
            let square = state.xy(i);
            let is_turning = turn.is_some_and(|t| state.in_block(square, (t.x, t.y)));
            let shown = (!is_turning).then_some(tile);
            if ds.bgcolour != bgcolour
                || shown.is_none()
                || ds.tiles[i] != shown
                || (cursor_moved && (in_line(square, cursor) || in_line(square, ds.cursor)))
            {
                let edges = Edges::new(square, cursor, state);
                draw_tile(
                    dr,
                    ds,
                    state,
                    square,
                    tile,
                    bgcolour,
                    turning.as_ref(),
                    edges,
                );
            }
            ds.tiles[i] = shown;
        }
        ds.bgcolour = bgcolour;
        ds.cursor = cursor;

        // The new status only once the animation shows the new state.
        dr.status_bar(&status_text(old.unwrap_or(state)));
    }

    fn anim_length(_old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        anim_length(new)
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if old.completed == 0 && new.completed != 0 && !old.used_solve && !new.used_solve {
            2.0 * FLASH_FRAME
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, state: &State, _params: &Params) -> Option<Rect> {
        ui.visible.then(|| Rect {
            x: ds.coord(ui.x),
            y: ds.coord(ui.y),
            w: state.n * ds.tilesize,
            h: state.n * ds.tilesize,
        })
    }
}

/// Seconds a turn takes: longer for bigger blocks.
#[doc(alias = "game_anim_length_real")]
fn anim_length(state: &State) -> f32 {
    (f64::from(ANIM_PER_BLKSIZE_UNIT) * f64::from(state.n - 1).sqrt()) as f32
}

/// The status bar's text for a position.
fn status_text(state: &State) -> String {
    if state.used_solve {
        return format!(
            "Moves since auto-solve: {}",
            state.movecount - state.completed
        );
    }
    let mut text = if state.completed != 0 {
        format!("COMPLETED! Moves: {}", state.completed)
    } else {
        format!("Moves: {}", state.movecount)
    };
    if state.movetarget != 0 {
        let _ = write!(text, " (target {})", state.movetarget);
    }
    text
}

/// The colours of a tile's four edges.
#[derive(Clone, Copy)]
struct Edges {
    left: Col,
    top: Col,
    right: Col,
    bottom: Col,
}

impl Edges {
    /// The outlines of a tile at rest: the bevel, or the cursor along the
    /// cursor's own edges.
    fn new((x, y): (i32, i32), cursor: Option<(i32, i32)>, state: &State) -> Self {
        let mut edges = Self {
            left: Col::Highlight,
            top: Col::Highlight,
            right: Col::Lowlight,
            bottom: Col::Lowlight,
        };
        if let Some((cx, cy)) = cursor
            && state.in_block((x, y), (cx, cy))
        {
            let last = state.n - 1;
            if x == cx {
                edges.left = Col::CursorHighlight;
            }
            if y == cy {
                edges.top = Col::CursorHighlight;
            }
            if x == cx + last {
                edges.right = Col::CursorLowlight;
            }
            if y == cy + last {
                edges.bottom = Col::CursorLowlight;
            }
        }
        edges
    }
}

/// A block partway through a turn.
#[doc(alias = "rotation")]
struct Turning {
    /// The block's left edge, in pixels.
    x: i32,
    /// The block's top edge, in pixels.
    y: i32,
    /// The block's width and height, in pixels.
    size: i32,
    cos: f32,
    sin: f32,
    /// The bevel, lit from the top left whichever way the tiles are turned.
    edges: Edges,
}

impl Turning {
    /// `turn` with `done` of it behind (0 to 1).
    fn new(ds: &DrawState, n: i32, turn: Rotation, done: f32) -> Self {
        // How far back from its final position the block still is.
        let angle = (-PI / 2.0 * turn.dir as f32) * (1.0 - done);
        Self {
            x: ds.coord(turn.x),
            y: ds.coord(turn.y),
            size: ds.tilesize * n,
            cos: angle.cos(),
            sin: angle.sin(),
            edges: Edges {
                left: edge_colour(PI + angle),
                top: edge_colour(FRAC_PI_2 + angle),
                right: edge_colour(angle),
                bottom: edge_colour(-FRAC_PI_2 + angle),
            },
        }
    }

    fn contains(&self, x: i32, y: i32) -> bool {
        (self.x..self.x + self.size).contains(&x) && (self.y..self.y + self.size).contains(&y)
    }

    /// Where a point of the block at rest is now.
    #[doc(alias = "rotate")]
    fn apply(&self, (x, y): (i32, i32)) -> (i32, i32) {
        let (ox, oy) = (self.x + self.size / 2, self.y + self.size / 2);
        let (xf, yf) = (x as f32 - ox as f32, y as f32 - oy as f32);
        let xf2 = self.cos * xf + self.sin * yf;
        let yf2 = -self.sin * xf + self.cos * yf;
        (
            (xf2 + ox as f32 + 0.5) as i32,
            (yf2 + oy as f32 + 0.5) as i32,
        )
    }
}

/// The colour of an edge that faces `angle`, anticlockwise from the right.
#[doc(alias = "highlight_colour")]
fn edge_colour(angle: f32) -> Col {
    match ((angle + 2.0 * PI) / (PI / 16.0)) as i32 & 31 {
        1..=3 | 20..=22 => Col::LowlightGentle,
        4..=6 | 17..=19 => Col::HighlightGentle,
        7..=16 => Col::Highlight,
        _ => Col::Lowlight,
    }
}

/// Draws the recess the tiles sit in, which never changes.
fn draw_recess(dr: &mut Drawing<'_>, ds: &DrawState, state: &State) {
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
}

/// Draws the tile of a square, turned if it is in the block that is turning.
#[expect(clippy::too_many_arguments, reason = "C's draw_tile")]
fn draw_tile(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    state: &State,
    square: (i32, i32),
    tile: Tile,
    face: Col,
    turning: Option<&Turning>,
    outlines: Edges,
) {
    let ts = ds.tilesize;
    let hw = ds.highlight_width();
    let (x, y) = (ds.coord(square.0), ds.coord(square.1));
    let turning = turning.filter(|t| t.contains(x, y));
    let place = |point: (i32, i32)| turning.map_or(point, |t| t.apply(point));

    if let Some(t) = turning {
        dr.clip(t.x, t.y, t.size, t.size);
    }

    // Each side on its own: while turning, all four can differ.
    let centre = place((x + ts / 2, y + ts / 2));
    let (left, top, right, bottom) = (x, y, x + ts - 1, y + ts - 1);
    let bottom_right = place((right, bottom));
    let top_right = place((right, top));
    let bottom_left = place((left, bottom));
    let top_left = place((left, top));
    let at_rest = Edges::new(square, None, state);
    let (fills, outlines) = turning.map_or((at_rest, outlines), |t| (t.edges, t.edges));
    for (a, b, fill, outline) in [
        (bottom_right, top_right, fills.right, outlines.right),
        (bottom_right, bottom_left, fills.bottom, outlines.bottom),
        (top_left, bottom_left, fills.left, outlines.left),
        (top_left, top_right, fills.top, outlines.top),
    ] {
        dr.polygon(&[a, b, centre], Some(fill), outline);
    }

    if turning.is_some() {
        let corners = [
            (left + hw, top + hw),
            (left + hw, bottom - hw),
            (right - hw, bottom - hw),
            (right - hw, top + hw),
        ]
        .map(place);
        dr.polygon(&corners, Some(face), face);
    } else {
        dr.rect(x + hw, y + hw, ts - 2 * hw, ts - 2 * hw, face);
    }

    if state.orientable {
        // The tile's own right and down.
        let ((xdx, xdy), (ydx, ydy)) = match tile.orientation() {
            0 => ((1, 0), (0, 1)),
            1 => ((0, -1), (1, 0)),
            2 => ((-1, 0), (0, -1)),
            _ => ((0, 1), (-1, 0)),
        };
        let (cx, cy) = (x + ts / 2, y + ts / 2);
        let long = ts / 2 - hw - 2;
        let short = ts / 3 - hw;
        let triangle = [
            (cx - long * xdx + short * ydx, cy - long * xdy + short * ydy),
            (cx + long * xdx + short * ydx, cy + long * xdy + short * ydy),
            (cx - long * ydx, cy - long * ydy),
        ]
        .map(place);
        dr.polygon(&triangle, Some(Col::Orientation), Col::Orientation);
    }

    dr.text(
        centre.0,
        centre.1,
        FontType::Variable,
        ts / 3,
        Align::CENTRE,
        Col::Text,
        &tile.number().to_string(),
    );
    if turning.is_some() {
        dr.unclip();
    }
    dr.update(x, y, ts, ts);
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn params(id: &str) -> Params {
        let mut p = Twiddle::default_params();
        Twiddle::decode_params(&mut p, id);
        p
    }

    fn game(id: &str, desc: &str) -> State {
        let p = params(id);
        assert_eq!(Twiddle::validate_desc(&p, desc), Ok(()));
        Twiddle::new_game(&mut GameCtx::new(), &p, desc)
    }

    fn play(state: &State, text: &str) -> State {
        let mv = Twiddle::decode_move(state, text).expect("a valid move");
        Twiddle::execute_move(&mut GameCtx::new(), state, &mv).expect("a legal move")
    }

    fn encode(mv: &Move) -> String {
        let mut s = String::new();
        Twiddle::encode_move(mv, &mut s);
        s
    }

    fn text(state: &State) -> String {
        Twiddle::text_format(state).expect("Twiddle has a text format")
    }

    /// Presses a key with nothing drawn yet, so only for the keyboard.
    fn key(state: &State, ui: &mut Ui, button: Button) -> Option<String> {
        let ds = Twiddle::new_drawstate(state);
        match Twiddle::interpret_move(state, ui, &ds, 0, 0, button) {
            MoveResult::Move(mv) => Some(encode(&mv)),
            _ => None,
        }
    }

    #[test]
    fn params_parse_like_c() {
        for (s, canonical) in [
            ("5", "5x5n2"),
            ("5x4", "5x4n2"),
            ("5n3", "5x5n3"),
            ("5x4n3rom12", "5x4n3rom12"),
            ("5x4or", "5x4n2ro"),
            ("5m3x4o", "5x5n2om3"),
            ("5x4m7n3", "5x4n2m7"),
            ("", "0x0n2"),
        ] {
            assert_eq!(
                Twiddle::encode_params(&params(s), false),
                canonical,
                "{s:?}"
            );
        }
    }

    #[test]
    fn turns_move_one_block() {
        let state = game("3x3n2", "1,2,3,4,5,6,7,8,9");
        assert_eq!(text(&play(&state, "M0,0,1")), "2 5 3\n1 4 6\n7 8 9\n");
        assert_eq!(text(&play(&state, "M1,1,-1")), "1 2 3\n4 8 5\n7 9 6\n");
        assert_eq!(
            text(&play(&play(&state, "M1,0,1"), "M1,0,-1")),
            text(&state)
        );
        assert_eq!(play(&state, "M0,0,3").tiles, play(&state, "M0,0,-1").tiles);
        assert_eq!(play(&state, "M0,0,-8").tiles, state.tiles);
    }

    /// The centre of an odd block stays put but turns on the spot.
    #[test]
    fn turns_reorient_the_tiles() {
        let state = game("3x3n3o", "1u2u3u4u5u6u7u8u9u");
        assert_eq!(
            text(&play(&state, "M0,0,1")),
            "3< 6< 9<\n2< 5< 8<\n1< 4< 7<\n"
        );
        assert_eq!(
            text(&play(&state, "M0,0,-1")),
            "7> 4> 1>\n8> 5> 2>\n9> 6> 3>\n"
        );
        assert_eq!(
            text(&play(&state, "M0,0,2")),
            "9v 8v 7v\n6v 5v 4v\n3v 2v 1v\n"
        );
    }

    #[test]
    fn completing_needs_every_tile_upright() {
        // One quarter turn from solved, and the same numbers on their side.
        let start = game("2x2n2om3", "3r1r4r2r");
        let won = play(&start, "M0,0,1");
        assert_eq!(text(&won), "1^ 2^\n3^ 4^\n");
        assert_eq!(Twiddle::status(&won), GameStatus::Won);
        assert_eq!(status_text(&won), "COMPLETED! Moves: 1 (target 3)");
        let mut ui = Twiddle::new_ui(None);
        assert!(Twiddle::flash_length(&start, &won, 1, &mut ui) > 0.0);

        let sideways = play(&game("2x2n2o", "3u1u4u2u"), "M0,0,1");
        assert_eq!(Twiddle::status(&sideways), GameStatus::Ongoing);
    }

    #[test]
    fn solve_sorts_and_does_not_flash() {
        let start = game("2x2n2o", "2l1d2u1r");
        let solved = play(&start, "S");
        assert_eq!(text(&solved), "1^ 1^\n2^ 2^\n");
        let mut ui = Twiddle::new_ui(None);
        assert!(Twiddle::flash_length(&start, &solved, 1, &mut ui).abs() < f32::EPSILON);
        let after = play(&solved, "M0,0,1");
        assert_eq!(status_text(&after), "Moves since auto-solve: 1");
    }

    #[test]
    fn descriptions_validate_like_c() {
        let (plain, orientable) = (params("2x2n2"), params("2x2n2o"));
        for (p, desc, err) in [
            (&plain, "1,2,3,4", None),
            (&plain, "7,7,0,7", None),
            (&plain, "1,2,3", Some("Expected comma after number")),
            (&plain, "1,2,3,", Some("Not enough numbers in string")),
            (&plain, "1,2,3,4,", Some("Excess junk at end of string")),
            (&orientable, "1u2l3d4r", None),
            (&orientable, "1u2l3d4rjunk", None),
            (
                &orientable,
                "1u2l3d4",
                Some("Expected orientation letter after number"),
            ),
            (&orientable, "", Some("Not enough numbers in string")),
        ] {
            assert_eq!(
                Twiddle::validate_desc(p, desc).err().map(|e| e.0),
                err.map(Into::into),
                "{desc:?}"
            );
        }
    }

    #[test]
    fn letters_and_the_keypad_pick_blocks() {
        let mut ui = Twiddle::new_ui(None);
        let keypad = |c| Button::key(c).with(Modifiers::NUM_KEYPAD);
        // Blocks start at columns 0 to 2 and rows 0 to 1, so there is a
        // middle column but no middle row.
        let state = game("4x3n2", "1,2,3,4,5,6,7,8,9,10,11,12");
        for (button, mv) in [
            (Button::key('a'), Some("M0,0,1")),
            (Button::key('B'), Some("M2,0,-1")),
            (Button::key('c'), Some("M0,1,1")),
            (Button::key('D'), Some("M2,1,-1")),
            (keypad('7'), Some("M0,0,1")),
            (keypad('8'), Some("M1,0,1")),
            (keypad('9'), Some("M2,0,1")),
            (keypad('1'), Some("M0,1,1")),
            (keypad('2'), Some("M1,1,1")),
            (keypad('3'), Some("M2,1,1")),
            (keypad('4'), None),
            (keypad('5'), None),
            (keypad('0'), None),
            (Button::key('7'), None),
            (keypad('a'), None),
        ] {
            assert_eq!(key(&state, &mut ui, button).as_deref(), mv, "{button:?}");
        }
    }

    #[test]
    fn the_cursor_turns_the_block_it_covers() {
        let state = game("3x3n2", "1,2,3,4,5,6,7,8,9");
        let mut ui = Twiddle::new_ui(None);
        ui.visible = false;
        let press = |ui: &mut Ui, k| key(&state, ui, Button::cursor(k));
        assert_eq!(press(&mut ui, CursorKey::Select), None);
        assert!(ui.visible);
        for k in [CursorKey::Right, CursorKey::Right, CursorKey::Down] {
            assert_eq!(press(&mut ui, k), None);
        }
        assert_eq!((ui.x, ui.y), (1, 1));
        assert_eq!(press(&mut ui, CursorKey::Select).as_deref(), Some("M1,1,1"));
        assert_eq!(
            press(&mut ui, CursorKey::Select2).as_deref(),
            Some("M1,1,-1")
        );
    }

    #[test]
    fn moves_decode_like_c() {
        let state = game("3x3n2", "1,2,3,4,5,6,7,8,9");
        for (text, canonical) in [
            ("M0,1,-1", Some("M0,1,-1")),
            ("M+1, 0, +1junk", Some("M1,0,1")),
            ("M0,0,12", Some("M0,0,12")),
            ("M2,0,1", None),
            ("M0,-1,1", None),
            ("M0,0", None),
            ("M0,0,", None),
            ("M0 ,0,1", None),
            ("R0,0,1", None),
            ("S1", None),
            ("", None),
        ] {
            let decoded = Twiddle::decode_move(&state, text).ok();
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
            desc in "([0-9]{1,12}[uldr,]){0,7}",
            moves in prop::collection::vec("M[0-2],[0-2],-?[0-9]{1,11}|S|\\PC{0,8}", 0..8),
            dir in prop::sample::select(vec![-1, 1]),
            orientable: bool,
        ) {
            let p = Params { orientable, h: 2, ..params("3n2") };
            let valid = Twiddle::validate_desc(&p, &desc).is_ok();
            let desc = if valid { desc.as_str() } else { "9999999999l1r2147483647r4d5u6u" };
            let mut state = Twiddle::new_game(&mut GameCtx::new(), &p, desc);
            let ui = Twiddle::new_ui(None);
            let mut ds = Twiddle::new_drawstate(&state);
            Twiddle::set_size(&mut ds, &p, 48);
            for text in moves {
                let Ok(mv) = Twiddle::decode_move(&state, &text) else { continue };
                prop_assert_eq!(Twiddle::decode_move(&state, &encode(&mv)), Ok(mv));
                let next = Twiddle::execute_move(&mut GameCtx::new(), &state, &mv)
                    .expect("decoded moves are legal");
                let mut api = puzzles_core::drawing::NullDrawing;
                let mut dr = Drawing::new(&mut api);
                Twiddle::redraw(&mut dr, &mut ds, Some(&state), &next, dir, &ui, 0.05, 0.0);
                state = next;
            }
        }
    }
}
