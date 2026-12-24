//! Port of third_party/puzzles-c/sixteen.c (upstream 616da16).
//!
//! The 16-puzzle: put numbered tiles into order by rotating whole rows and
//! columns, whose tiles leave at one end and come back at the other. The
//! arrows around the grid make the moves (the right button reverses them);
//! from the keyboard, a cursor walks over the grid and the arrows, and can
//! hold a tile, or a position, while the arrow keys slide the line under
//! it. Solve jumps to the solved position (as practice, not as a hint).
//!
//! C asserts when it animates a slide by more than one square, which only a
//! hand-edited save file can hold. The port draws those slides instead.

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
/// Seconds a slide takes.
const ANIM_TIME: f32 = 0.13;
/// Seconds per frame of the completion flash.
const FLASH_FRAME: f32 = 0.13;

puzzles_core::palette! {
    /// Sixteen's colours: bevelled tiles, the arrows around them and the
    /// keyboard cursor.
    ///
    /// C has only the first four. It draws the arrows and the cursor in the
    /// bevel's colours, where a theme with soft bevels loses the cursor.
    pub enum Col {
        Background => Role(Background),
        Text => Role(Ink),
        Highlight => Role(Highlight),
        Lowlight => Role(Lowlight),
        /// An arrow (C's `COL_LOWLIGHT`).
        Arrow => Role(Lowlight),
        /// The outline of every arrow (C's `COL_TEXT`).
        ArrowOutline => Role(Ink),
        /// The arrow under the cursor (C's `COL_HIGHLIGHT`).
        CursorArrow => Role(Cursor),
        /// The face of the tile under the cursor (C's `COL_LOWLIGHT`).
        CursorTile => Role(Cursor),
        /// The number on the tile under the cursor (C's `COL_TEXT`).
        TextOnCursor => Specific("text_on_cursor"),
    }
}

/// Sixteen's parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// Width in tiles.
    pub w: i32,
    /// Height in tiles.
    pub h: i32,
    /// How many random slides shuffle the grid, shown to the player as a
    /// target. 0 for a random arrangement and no target.
    pub movetarget: i32,
}

/// A position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    w: i32,
    h: i32,
    /// The tile in each square, from 1.
    tiles: Vec<i32>,
    /// The move count when the puzzle was completed; 0 until then.
    completed: i32,
    /// Solve was used (no completion flash).
    used_solve: bool,
    movecount: i32,
    movetarget: i32,
    /// The last slide's `by`: tells the animation which way tiles went when
    /// a line of two could have gone either way.
    last_movement_sense: i32,
}

impl State {
    fn n(&self) -> usize {
        self.tiles.len()
    }

    fn xy(&self, i: usize) -> (i32, i32) {
        let i = i as i32;
        (i % self.w, i / self.w)
    }

    fn index(&self, x: i32, y: i32) -> usize {
        (y * self.w + x) as usize
    }

    fn contains(&self, (x, y): (i32, i32)) -> bool {
        (0..self.w).contains(&x) && (0..self.h).contains(&y)
    }

    /// Whether a slide of `line` by `by` squares is one C accepts. Rows can
    /// go back by up to the *height*, as in C.
    fn allows(&self, line: Line, by: i32) -> bool {
        match line {
            Line::Row(y) => (0..self.h).contains(&y) && (-self.h..=self.w).contains(&by),
            Line::Column(x) => (0..self.w).contains(&x) && (-self.h..=self.h).contains(&by),
        }
    }
}

/// A row or column, by its index from the top or left.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Line {
    /// A row.
    Row(i32),
    /// A column.
    Column(i32),
}

/// A move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Slide a line round: `R<y>,<by>` or `C<x>,<by>`.
    Slide {
        /// The line.
        line: Line,
        /// How far, in squares: right or down if positive, left or up if
        /// negative.
        by: i32,
        /// `by` is written with a `+` (`R0,+1`), as C does when the keyboard
        /// slides a held tile over the edge. It means the same.
        plus: bool,
    },
    /// Jump to the solved position: `S`.
    Solve,
}

/// What the keyboard cursor holds while the arrow keys slide lines.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CursorMode {
    /// Nothing: the arrow keys move the cursor.
    #[default]
    Unlocked,
    /// The tile under it, which it follows.
    LockTile,
    /// Its position: lines slide under it.
    LockPosition,
}

/// The keyboard cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    /// Column: -1 and the width are the arrows at the sides.
    x: i32,
    /// Row: -1 and the height are the arrows above and below.
    y: i32,
    visible: bool,
    mode: CursorMode,
}

impl Ui {
    /// Whether the cursor is on an arrow rather than a tile.
    fn on_arrow(&self, state: &State) -> bool {
        !state.contains((self.x, self.y))
    }
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    started: bool,
    bgcolour: Col,
    /// Per square, the tile last drawn there, or `None` if it must be drawn
    /// again (never drawn, or mid-animation).
    tiles: Vec<Option<i32>>,
    tilesize: i32,
    /// Where the cursor was drawn.
    cursor: Option<(i32, i32)>,
}

impl DrawState {
    fn highlight_width(&self) -> i32 {
        self.tilesize / 20
    }

    /// C's `COORD`. The border is one tile wide.
    fn coord(&self, x: i32) -> i32 {
        x * self.tilesize + self.tilesize
    }

    /// C's `FROMCOORD`.
    fn tile_at(&self, x: i32) -> i32 {
        let ts = self.tilesize;
        (x - ts + 2 * ts) / ts - 2
    }
}

/// The Sixteen puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Sixteen;

/// C's `perm_parity`: whether the number of inversions is odd.
fn perm_parity(perm: &[i32]) -> bool {
    let inversions = |(i, a): (usize, &i32)| perm[i + 1..].iter().filter(|&b| a > b).count();
    perm.iter().enumerate().map(inversions).sum::<usize>() % 2 != 0
}

/// Shuffles a solved grid by `params.movetarget` slides of one square.
///
/// A slide that undoes the last ones in its line, or repeats them so often
/// that going the other way would be shorter, is drawn again. Slides across
/// the other axis clear that record.
// C: sixteen.c, new_game_desc(), the movetarget branch
fn shuffled_by_moves(params: &Params, rng: &mut RandomState) -> Vec<i32> {
    let (w, h) = (params.w, params.h);
    let mut tiles: Vec<i32> = (1..=w * h).collect();
    let mut last_was_row = None;
    // The net slides of each line since the axis last changed.
    let mut prev_moves = vec![0_i32; w.max(h) as usize];

    for _ in 0..params.movetarget {
        let (is_row, index, direction) = loop {
            let j = rng.upto((w + h) as u32) as i32;
            let (is_row, index, len) = if j < w {
                (false, j, h)
            } else {
                (true, j - w, w)
            };
            let direction = 2 * rng.upto(2) as i32 - 1;
            if last_was_row == Some(is_row) {
                let prev = prev_moves[index as usize];
                let next = prev + direction;
                if 2 * next.abs() > len || next.abs() < prev.abs() {
                    continue;
                }
            }
            break (is_row, index, direction);
        };
        if last_was_row != Some(is_row) {
            prev_moves.fill(0);
            last_was_row = Some(is_row);
        }
        prev_moves[index as usize] += direction;

        let (start, step, len) = if is_row {
            (index * w, 1, w)
        } else {
            (index, w, h)
        };
        // Swapping neighbours in turn carries one end tile to the other end.
        let swap = |j: i32| {
            let a = (start + j * step) as usize;
            tiles.swap(a, a + step as usize);
        };
        if direction > 0 {
            (0..len - 1).for_each(swap);
        } else {
            (0..len - 1).rev().for_each(swap);
        }
    }
    tiles
}

/// A random arrangement that slides can solve.
// C: sixteen.c, new_game_desc(), the other branch
fn random_arrangement(params: &Params, rng: &mut RandomState) -> Vec<i32> {
    let n = params.w * params.h;
    // Lines of odd length only make even permutations, so with both sizes
    // odd the last two tiles go in whichever order is even.
    let both_odd = params.w & params.h & 1 != 0;
    let stop = if both_odd { 2 } else { 0 };

    let mut unused: Vec<i32> = (1..=n).collect();
    let mut tiles = Vec::with_capacity(unused.len());
    for i in (stop + 1..=n).rev() {
        // As in C, the last tile takes no random number.
        let k = if i > 1 { rng.upto(i as u32) } else { 0 };
        tiles.push(unused.remove(k as usize));
    }
    tiles.append(&mut unused);
    if both_odd && perm_parity(&tiles) {
        let last = tiles.len() - 1;
        tiles.swap(last - 1, last);
    }
    tiles
}

impl Game for Sixteen {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Sixteen";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;
    const WANTS_STATUSBAR: bool = true;

    fn default_params() -> Params {
        Params {
            w: 4,
            h: 4,
            movetarget: 0,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (w, h) in [(3, 3), (4, 3), (4, 4), (5, 4), (5, 5)] {
            menu.add_preset(
                format!("{w}x{h}"),
                Params {
                    w,
                    h,
                    movetarget: 0,
                },
            );
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let mut s = s.as_bytes();
        params.w = atoi(s);
        params.h = params.w;
        params.movetarget = 0;
        s = skip_digits(s);
        if let [b'x', rest @ ..] = s {
            params.h = atoi(rest);
            s = skip_digits(rest);
        }
        if let [b'm', rest @ ..] = s {
            params.movetarget = atoi(rest);
        }
    }

    fn encode_params(params: &Params, _full: bool) -> String {
        let mut out = format!("{}x{}", params.w, params.h);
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
            ConfigItem::string("Number of shuffling moves", params.movetarget.to_string()),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        let wrong = || GameError::new("Unexpected configuration fields");
        let [w, h, movetarget] = config else {
            return Err(wrong());
        };
        let number = |item: &ConfigItem| {
            Ok::<_, GameError>(atoi(item.as_str().ok_or_else(wrong)?.as_bytes()))
        };
        Ok(Params {
            w: number(w)?,
            h: number(h)?,
            movetarget: number(movetarget)?,
        })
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
        if params.movetarget < 0 {
            return Err(GameError::new(
                "Number of shuffling moves may not be negative",
            ));
        }
        Ok(())
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let tiles = if params.movetarget != 0 {
            shuffled_by_moves(params, rng)
        } else {
            random_arrangement(params, rng)
        };
        let numbers: Vec<String> = tiles.iter().map(i32::to_string).collect();
        NewDesc::new(numbers.join(","))
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let area = (params.w * params.h) as usize;
        let mut rest = desc.as_bytes();
        let mut used = vec![false; area];
        for i in 0..area {
            if !rest.first().is_some_and(u8::is_ascii_digit) {
                return Err(GameError::new("Not enough numbers in string"));
            }
            let n = atoi(rest);
            rest = skip_digits(rest);
            if i < area - 1 {
                rest = rest
                    .strip_prefix(b",")
                    .ok_or_else(|| GameError::new("Expected comma after number"))?;
            } else if !rest.is_empty() {
                return Err(GameError::new("Excess junk at end of string"));
            }
            // Tiles count from 1, so 0 wraps out of range.
            let slot = usize::try_from(n)
                .ok()
                .and_then(|n| used.get_mut(n.wrapping_sub(1)))
                .ok_or_else(|| GameError::new("Number out of range"))?;
            if std::mem::replace(slot, true) {
                return Err(GameError::new("Number used twice"));
            }
        }
        Ok(())
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        State {
            w: params.w,
            h: params.h,
            tiles: desc.split(',').map(|t| atoi(t.as_bytes())).collect(),
            completed: 0,
            used_solve: false,
            movecount: 0,
            movetarget: params.movetarget,
            last_movement_sense: 0,
        }
    }

    fn solve(_original: &State, _current: &State, _aux: Option<&str>) -> Result<Move, GameError> {
        Ok(Move::Solve)
    }

    fn text_format(state: &State) -> Option<String> {
        let col = state.n().to_string().len();
        let mut out = String::with_capacity(state.n() * (col + 1));
        for (i, v) in state.tiles.iter().enumerate() {
            let end = if (i as i32 + 1) % state.w == 0 {
                '\n'
            } else {
                ' '
            };
            let _ = write!(out, "{v:>col$}{end}");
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
            mode: CursorMode::Unlocked,
        }
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        if !ui.visible || !button.mods.is_empty() {
            return None;
        }
        let ButtonKind::Cursor(key) = button.kind else {
            return None;
        };
        match (key, ui.on_arrow(state)) {
            (CursorKey::Select, true) => Some("Slide"),
            (CursorKey::Select2, true) => Some("Back"),
            (CursorKey::Select, false) if ui.mode == CursorMode::LockTile => Some("Unlock"),
            (CursorKey::Select, false) => Some("Lock tile"),
            (CursorKey::Select2, false) if ui.mode == CursorMode::LockPosition => Some("Unlock"),
            (CursorKey::Select2, false) => Some("Lock pos"),
            _ => None,
        }
    }

    // C: sixteen.c, interpret_move()
    fn interpret_move(
        state: &State,
        ui: &mut Ui,
        ds: &DrawState,
        x: i32,
        y: i32,
        button: Button,
    ) -> MoveResult<Move> {
        let bare = Button::new(button.kind);
        // C treats keypad digits as arrow keys, so they show the cursor;
        // but move_cursor knows none of them, so they don't move it.
        if bare.is_cursor_move() || button.mods.contains(Modifiers::NUM_KEYPAD) {
            if !ui.visible {
                ui.visible = true;
                return MoveResult::UiUpdate;
            }
            let key = bare.with(button.mods & Modifiers::NUM_KEYPAD);
            let control = button.mods.contains(Modifiers::CTRL);
            let shift = button.mods.contains(Modifiers::SHIFT);
            if control || shift || ui.mode != CursorMode::Unlocked {
                let follow = control || (!shift && ui.mode == CursorMode::LockTile);
                return slide_under_cursor(state, ui, key, follow);
            }
            walk_cursor(state, ui, key);
            return MoveResult::UiUpdate;
        }

        let ((cx, cy), reverse) = match button.kind {
            ButtonKind::Mouse(b @ (MouseButton::Left | MouseButton::Right), MouseAction::Press) => {
                ui.visible = false;
                ((ds.tile_at(x), ds.tile_at(y)), b == MouseButton::Right)
            }
            ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) => {
                if !ui.visible {
                    ui.visible = true;
                    return MoveResult::UiUpdate;
                }
                let second = key == CursorKey::Select2;
                if !ui.on_arrow(state) {
                    let mode = if second {
                        CursorMode::LockPosition
                    } else {
                        CursorMode::LockTile
                    };
                    ui.mode = if ui.mode == mode {
                        CursorMode::Unlocked
                    } else {
                        mode
                    };
                    return MoveResult::UiUpdate;
                }
                ((ui.x, ui.y), second)
            }
            _ => return MoveResult::Unused,
        };

        // An arrow slides its line towards itself.
        let (in_row, in_column) = ((0..state.h).contains(&cy), (0..state.w).contains(&cx));
        let (line, by) = if cx == -1 && in_row {
            (Line::Row(cy), -1)
        } else if cx == state.w && in_row {
            (Line::Row(cy), 1)
        } else if cy == -1 && in_column {
            (Line::Column(cx), -1)
        } else if cy == state.h && in_column {
            (Line::Column(cx), 1)
        } else {
            return MoveResult::UiUpdate; // not on an arrow
        };
        MoveResult::Move(Move::Slide {
            line,
            by: if reverse { -by } else { by },
            plus: false,
        })
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        let Move::Slide { line, by, .. } = *mv else {
            for (tile, i) in state.tiles.iter_mut().zip(1..) {
                *tile = i;
            }
            state.used_solve = true;
            state.completed = 1;
            state.movecount = 1;
            return Some(state);
        };
        if !from.allows(line, by) {
            return None;
        }

        let len = match line {
            Line::Row(_) => from.w,
            Line::Column(_) => from.h,
        };
        let square = |i: i32| match line {
            Line::Row(y) => from.index(i, y),
            Line::Column(x) => from.index(x, i),
        };
        // C follows the slide from square 0, so one by a divisor of the
        // length (from a hand-edited file) moves only some of the tiles.
        let mut to = 0;
        for _ in 0..len {
            let source = (to - by).rem_euclid(len);
            state.tiles[square(to)] = from.tiles[square(source)];
            to = source;
        }
        state.movecount += 1;
        state.last_movement_sense = by;
        if state.completed == 0 && state.tiles.iter().zip(1..).all(|(&t, i)| t == i) {
            state.completed = state.movecount;
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        match *mv {
            Move::Slide { line, by, plus } => {
                let (letter, index) = match line {
                    Line::Row(y) => ('R', y),
                    Line::Column(x) => ('C', x),
                };
                let sign = if plus { "+" } else { "" };
                let _ = write!(out, "{letter}{index},{sign}{by}");
            }
            Move::Solve => out.push('S'),
        }
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        // As C's execute_move: exactly `S`, or `sscanf("%d,%d")` after the
        // letter (trailing text ignored), within its ranges.
        if text == "S" {
            return Ok(Move::Solve);
        }
        let (letter, rest) = text.as_bytes().split_first().ok_or(MoveParseError)?;
        let (index, rest) = scan_int(rest).ok_or(MoveParseError)?;
        let rest = rest.strip_prefix(b",").ok_or(MoveParseError)?;
        let (by, _) = scan_int(rest).ok_or(MoveParseError)?;
        let line = match letter {
            b'R' => Line::Row(index),
            b'C' => Line::Column(index),
            _ => return Err(MoveParseError),
        };
        if !state.allows(line, by) {
            return Err(MoveParseError);
        }
        // A `+` that isn't part of a number has failed to scan above. One
        // before a number that wrapped negative is dropped.
        let digits = rest.iter().position(u8::is_ascii_digit).unwrap_or(0);
        let plus = by >= 0 && rest[..digits].contains(&b'+');
        Ok(Move::Slide { line, by, plus })
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        (tilesize * (params.w + 2), tilesize * (params.h + 2))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState {
            started: false,
            bgcolour: Col::Background,
            tiles: vec![None; state.n()],
            tilesize: 0,
            cursor: None,
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
    }

    // C: sixteen.c, game_redraw()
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
            draw_surround(dr, ds, state);
            ds.started = true;
        }

        let cursor = ui.visible.then_some((ui.x, ui.y));
        let cursor_moved = cursor != ds.cursor;
        if cursor_moved {
            draw_arrow_at(dr, ds, state, cursor, Col::CursorArrow);
            draw_arrow_at(dr, ds, state, ds.cursor, Col::Arrow);
        }

        dr.clip(ds.coord(0), ds.coord(0), ts * state.w, ts * state.h);
        for (i, &tile) in state.tiles.iter().enumerate() {
            let square = state.xy(i);
            // A square whose tile is on the move, always drawn.
            let moving = old.filter(|old| old.tiles[i] != tile);
            let shown = if moving.is_some() { None } else { Some(tile) };
            let under_cursor = cursor == Some(square);
            let cursor_changed_here = cursor_moved && (under_cursor || ds.cursor == Some(square));

            if ds.bgcolour != bgcolour
                || shown.is_none()
                || ds.tiles[i] != shown
                || cursor_changed_here
            {
                let (x1, y1) = (ds.coord(square.0), ds.coord(square.1));
                if let Some(old) = moving {
                    let sense = if dir < 0 {
                        -old.last_movement_sense
                    } else {
                        state.last_movement_sense
                    };
                    let from = old.tiles.iter().position(|&t| t == tile).unwrap_or(i);
                    let from = state.xy(from);
                    let dx = slide_distance(from.0, square.0, state.w, sense) * ts;
                    let dy = slide_distance(from.1, square.1, state.h, sense) * ts;
                    let c = (anim_time / ANIM_TIME).clamp(0.0, 1.0);
                    let (cx, cy) = ((c * dx as f32) as i32, (c * dy as f32) as i32);
                    // Twice, for a tile that goes round: once leaving its
                    // old square and once arriving at the new one. The
                    // clip hides the one outside.
                    let (x0, y0) = (ds.coord(from.0), ds.coord(from.1));
                    draw_tile(dr, ts, (x0 + cx, y0 + cy), tile, bgcolour, Col::Text);
                    let arriving = (x1 - dx + cx, y1 - dy + cy);
                    draw_tile(dr, ts, arriving, tile, bgcolour, Col::Text);
                } else if under_cursor {
                    draw_tile(dr, ts, (x1, y1), tile, Col::CursorTile, Col::TextOnCursor);
                } else {
                    draw_tile(dr, ts, (x1, y1), tile, bgcolour, Col::Text);
                }
            }
            ds.tiles[i] = shown;
        }
        dr.unclip();
        ds.cursor = cursor;
        ds.bgcolour = bgcolour;

        // The new status only once the animation shows the new state.
        dr.status_bar(&status_text(old.unwrap_or(state)));
    }

    fn anim_length(_old: &State, _new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        ANIM_TIME
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if old.completed == 0 && new.completed != 0 && !old.used_solve && !new.used_solve {
            2.0 * FLASH_FRAME
        } else {
            0.0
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

/// Slides the line under the cursor one square in the direction of `key`;
/// the cursor goes along if `follow`.
fn slide_under_cursor(state: &State, ui: &mut Ui, key: Button, follow: bool) -> MoveResult<Move> {
    if ui.on_arrow(state) {
        return MoveResult::Unused;
    }
    let (x, y) = (ui.x, ui.y);
    let (mut to_x, mut to_y) = (x, y);
    let _: MoveResult<()> = move_cursor(key, &mut to_x, &mut to_y, state.w, state.h, false, None);
    let (mut wrap_x, mut wrap_y) = (x, y);
    let _: MoveResult<()> =
        move_cursor(key, &mut wrap_x, &mut wrap_y, state.w, state.h, true, None);

    // Over the edge, C writes the distance's sign even if it is a plus.
    let over_edge = |at: i32| if at != 0 { 1 } else { -1 };
    let (line, by, plus) = if to_x != wrap_x {
        (Line::Row(y), over_edge(to_x), to_x != 0)
    } else if to_y != wrap_y {
        (Line::Column(x), over_edge(to_y), to_y != 0)
    } else if to_x == x {
        // Also a keypad digit, which moves nothing: a slide by 0.
        (Line::Column(x), to_y - y, false)
    } else {
        (Line::Row(y), to_x - x, false)
    };
    if follow {
        (ui.x, ui.y) = (wrap_x, wrap_y);
    }
    MoveResult::Move(Move::Slide { line, by, plus })
}

/// Moves the cursor over the grid and the arrows around it, turning the
/// corners between two sides.
fn walk_cursor(state: &State, ui: &mut Ui, key: Button) {
    let (w, h) = (state.w, state.h);
    let (cx, cy) = (ui.x, ui.y);
    let (mut x, mut y) = (cx + 1, cy + 1);
    let _: MoveResult<()> = move_cursor(key, &mut x, &mut y, w + 2, h + 2, false, None);
    let (left, right) = (x == 0, x == w + 1);
    let (top, bottom) = (y == 0, y == h + 1);
    (ui.x, ui.y) = if left && top {
        (cy, cx)
    } else if left && bottom {
        (h - 1 - cy, h - 1 - cx)
    } else if right && top {
        (w - 1 - cy, w - 1 - cx)
    } else if right && bottom {
        (w - h + cy, h - w + cx)
    } else {
        (x - 1, y - 1)
    };
}

/// How far a tile went from `from` to `to` in a line of `len` squares, when
/// the line slid by `sense`: the short way, or round the edge.
fn slide_distance(from: i32, to: i32, len: i32, sense: i32) -> i32 {
    let d = to - from;
    if d == 0 || d == sense {
        d
    } else if d < 0 {
        d + len
    } else {
        d - len
    }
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

/// Draws what never changes: the recess the tiles sit in and the arrows.
fn draw_surround(dr: &mut Drawing<'_>, ds: &DrawState, state: &State) {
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

    for x in 0..state.w {
        draw_arrow(dr, ds, state, (x, -1), Col::Arrow);
        draw_arrow(dr, ds, state, (x, state.h), Col::Arrow);
    }
    for y in 0..state.h {
        draw_arrow(dr, ds, state, (state.w, y), Col::Arrow);
        draw_arrow(dr, ds, state, (-1, y), Col::Arrow);
    }
}

/// Draws the arrow the cursor is, or was, on, if it is on one.
#[doc(alias = "draw_arrow_for_cursor")]
fn draw_arrow_at(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    state: &State,
    cursor: Option<(i32, i32)>,
    fill: Col,
) {
    if let Some(at) = cursor
        && !state.contains(at)
    {
        draw_arrow(dr, ds, state, at, fill);
        dr.update(ds.coord(at.0), ds.coord(at.1), ds.tilesize, ds.tilesize);
    }
}

/// Draws the arrow in the border square `(x, y)`, pointing away from the
/// grid.
fn draw_arrow(dr: &mut Drawing<'_>, ds: &DrawState, state: &State, (x, y): (i32, i32), fill: Col) {
    let ts = ds.tilesize;
    // The corner the arrow is measured from, and the direction of its base.
    let ((ox, oy), (xdx, xdy)) = if x == -1 {
        ((0, y + 1), (0, -1))
    } else if x == state.w {
        ((x, y), (0, 1))
    } else if y == -1 {
        ((x, 0), (1, 0))
    } else {
        ((x + 1, y), (-1, 0))
    };
    let (ox, oy) = (ds.coord(ox), ds.coord(oy));
    let (ydx, ydy) = (xdy, -xdx);
    let points = [
        (ts / 2, 3 * ts / 4), // the tip
        (3 * ts / 4, ts / 2), // right corner
        (5 * ts / 8, ts / 2), // right concave
        (5 * ts / 8, ts / 4), // bottom right
        (3 * ts / 8, ts / 4), // bottom left
        (3 * ts / 8, ts / 2), // left concave
        (ts / 4, ts / 2),     // left corner
    ]
    .map(|(along, up)| (ox + along * xdx + up * ydx, oy + along * xdy + up * ydy));
    dr.polygon(&points, Some(fill), Col::ArrowOutline);
}

/// Draws a bevelled tile with its number.
fn draw_tile(dr: &mut Drawing<'_>, ts: i32, (x, y): (i32, i32), tile: i32, face: Col, text: Col) {
    let mut coords = [(x + ts - 1, y + ts - 1), (x + ts - 1, y), (x, y + ts - 1)];
    dr.polygon(&coords, Some(Col::Lowlight), Col::Lowlight);
    coords[0] = (x, y);
    dr.polygon(&coords, Some(Col::Highlight), Col::Highlight);
    let hw = ts / 20;
    dr.rect(x + hw, y + hw, ts - 2 * hw, ts - 2 * hw, face);
    dr.text(
        x + ts / 2,
        y + ts / 2,
        FontType::Variable,
        ts / 3,
        Align::CENTRE,
        text,
        &tile.to_string(),
    );
    dr.update(x, y, ts, ts);
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn params(id: &str) -> Params {
        let mut p = Sixteen::default_params();
        Sixteen::decode_params(&mut p, id);
        p
    }

    fn game(id: &str, desc: &str) -> State {
        Sixteen::new_game(&mut GameCtx::new(), &params(id), desc)
    }

    fn play(state: &State, text: &str) -> State {
        let mv = Sixteen::decode_move(state, text).expect("a valid move");
        Sixteen::execute_move(&mut GameCtx::new(), state, &mv).expect("a legal move")
    }

    fn encode(mv: &Move) -> String {
        let mut s = String::new();
        Sixteen::encode_move(mv, &mut s);
        s
    }

    /// Presses a key with nothing drawn yet, so only for the keyboard.
    fn key(state: &State, ui: &mut Ui, button: Button) -> MoveResult<Move> {
        Sixteen::interpret_move(state, ui, &Sixteen::new_drawstate(state), 0, 0, button)
    }

    #[test]
    fn params_parse_like_c() {
        for (s, w, h, movetarget) in [
            ("5", 5, 5, 0),
            ("5x4", 5, 4, 0),
            ("5x4m12", 5, 4, 12),
            ("5m12", 5, 5, 12),
            ("5x4m", 5, 4, 0),
            ("5m3x4", 5, 5, 3),
            ("", 0, 0, 0),
        ] {
            assert_eq!(params(s), Params { w, h, movetarget }, "{s:?}");
        }
        assert_eq!(Sixteen::encode_params(&params("5x4m12"), false), "5x4m12");
        assert_eq!(Sixteen::encode_params(&params("5"), true), "5x5");
    }

    #[test]
    fn odd_grids_are_solvable() {
        for id in ["3x3", "5x3", "5x5"] {
            for seed in 0..20 {
                let seed = format!("{seed}");
                let rng = &mut RandomState::new(seed.as_bytes());
                let tiles = random_arrangement(&params(id), rng);
                assert!(!perm_parity(&tiles), "{id}#{seed}: {tiles:?}");
            }
        }
    }

    #[test]
    fn slides_rotate_one_line() {
        let state = game("3x2", "1,2,3,4,5,6");
        assert_eq!(play(&state, "R0,1").tiles, [3, 1, 2, 4, 5, 6]);
        assert_eq!(play(&state, "R1,-1").tiles, [1, 2, 3, 5, 6, 4]);
        assert_eq!(play(&state, "C2,1").tiles, [1, 2, 6, 4, 5, 3]);
        let back = play(&play(&state, "R0,1"), "R0,-1");
        assert_eq!(back.tiles, state.tiles);
        assert_eq!(back.movecount, 2);
    }

    #[test]
    fn completing_counts_the_moves_and_flashes() {
        let start = game("2x2m3", "2,1,3,4");
        let won = play(&start, "R0,1");
        assert_eq!(Sixteen::status(&won), GameStatus::Won);
        assert_eq!(status_text(&won), "COMPLETED! Moves: 1 (target 3)");
        let mut ui = Sixteen::new_ui(None);
        assert!(Sixteen::flash_length(&start, &won, 1, &mut ui) > 0.0);

        let solved = play(&start, "S");
        assert_eq!(solved.tiles, [1, 2, 3, 4]);
        assert!(Sixteen::flash_length(&start, &solved, 1, &mut ui).abs() < f32::EPSILON);
        let after = play(&solved, "R0,1");
        assert_eq!(status_text(&after), "Moves since auto-solve: 1");
    }

    #[test]
    fn text_format_pads_numbers() {
        let state = game("5x2", "10,1,2,3,4,5,6,7,8,9");
        assert_eq!(
            Sixteen::text_format(&state).as_deref(),
            Some("10  1  2  3  4\n 5  6  7  8  9\n")
        );
    }

    #[test]
    fn descriptions_validate_like_c() {
        let p = params("2x2");
        for (desc, err) in [
            ("1,2,3,4", None),
            ("1,2,3", Some("Expected comma after number")),
            ("1,2,3,", Some("Not enough numbers in string")),
            ("1,2,3,4,", Some("Excess junk at end of string")),
            ("0,2,3,4", Some("Number out of range")),
            ("1,2,3,5", Some("Number out of range")),
            ("1,1,3,4", Some("Number used twice")),
            ("", Some("Not enough numbers in string")),
        ] {
            assert_eq!(
                Sixteen::validate_desc(&p, desc).err().map(|e| e.0),
                err.map(Into::into),
                "{desc:?}"
            );
        }
    }

    /// Round the outside of the grid and back, on all four corners.
    #[test]
    fn the_cursor_turns_corners() {
        use CursorKey::{Down, Left, Right, Up};
        let state = game("3x2", "1,2,3,4,5,6");
        let mut ui = Sixteen::new_ui(None);
        ui.visible = true;
        (ui.x, ui.y) = (0, -1);
        let circuit = [
            (Right, (1, -1)),
            (Right, (2, -1)),
            (Right, (3, 0)),
            (Down, (3, 1)),
            (Down, (2, 2)),
            (Left, (1, 2)),
            (Left, (0, 2)),
            (Left, (-1, 1)),
            (Up, (-1, 0)),
            (Up, (0, -1)),
        ];
        for (k, at) in circuit {
            assert_eq!(
                key(&state, &mut ui, Button::cursor(k)),
                MoveResult::UiUpdate
            );
            assert_eq!((ui.x, ui.y), at, "{k:?}");
        }
    }

    /// A held tile takes the cursor along, over the edge too, where C
    /// writes the sign.
    #[test]
    fn a_held_tile_slides_with_the_cursor() {
        let state = game("3x2", "1,2,3,4,5,6");
        let mut ui = Sixteen::new_ui(None);
        ui.visible = true;
        key(&state, &mut ui, Button::cursor(CursorKey::Select));
        assert_eq!(ui.mode, CursorMode::LockTile);
        for (k, text, at) in [
            (CursorKey::Right, "R0,1", (1, 0)),
            (CursorKey::Right, "R0,1", (2, 0)),
            (CursorKey::Right, "R0,+1", (0, 0)),
            (CursorKey::Left, "R0,-1", (2, 0)),
            (CursorKey::Up, "C2,-1", (2, 1)),
            (CursorKey::Down, "C2,+1", (2, 0)),
        ] {
            let MoveResult::Move(mv) = key(&state, &mut ui, Button::cursor(k)) else {
                panic!("{k:?} is a move");
            };
            assert_eq!(encode(&mv), text);
            assert_eq!((ui.x, ui.y), at, "{text}");
        }
        // Holding the position instead leaves the cursor where it is.
        key(&state, &mut ui, Button::cursor(CursorKey::Select2));
        assert_eq!(ui.mode, CursorMode::LockPosition);
        key(&state, &mut ui, Button::cursor(CursorKey::Left));
        assert_eq!((ui.x, ui.y), (2, 0));
    }

    #[test]
    fn moves_decode_like_c() {
        let state = game("3x2", "1,2,3,4,5,6");
        for (text, canonical) in [
            ("R0,1", Some("R0,1")),
            ("R0,+1", Some("R0,+1")),
            ("R0, +1junk", Some("R0,+1")),
            ("C+2,-2", Some("C2,-2")),
            ("R1,3", Some("R1,3")),
            ("R1,-2", Some("R1,-2")),
            ("R1,-3", None), // back by the height at most
            ("C0,3", None),
            ("R2,1", None),
            ("C3,1", None),
            ("R0 ,1", None),
            ("R0,", None),
            ("X0,1", None),
            ("S1", None),
            ("", None),
        ] {
            let decoded = Sixteen::decode_move(&state, text).ok();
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
            desc in "[0-9,]{0,20}",
            moves in prop::collection::vec("[RCS][0-3],[+-]?[0-4]|\\PC{0,8}", 0..8),
            dir in prop::sample::select(vec![-1, 1]),
        ) {
            let p = params("3x4");
            let _ = Sixteen::validate_desc(&p, &desc);
            let mut state = game("3x4", "1,2,3,4,5,6,7,8,9,10,11,12");
            let ui = Sixteen::new_ui(None);
            let mut ds = Sixteen::new_drawstate(&state);
            Sixteen::set_size(&mut ds, &p, 48);
            for text in moves {
                let Ok(mv) = Sixteen::decode_move(&state, &text) else { continue };
                prop_assert_eq!(Sixteen::decode_move(&state, &encode(&mv)), Ok(mv));
                let next = Sixteen::execute_move(&mut GameCtx::new(), &state, &mv)
                    .expect("decoded moves are legal");
                let mut api = puzzles_core::drawing::NullDrawing;
                let mut dr = Drawing::new(&mut api);
                Sixteen::redraw(&mut dr, &mut ds, Some(&state), &next, dir, &ui, 0.05, 0.0);
                state = next;
            }
        }
    }
}
