//! Port of third_party/puzzles-c/bridges.c (upstream 616da16).
//!
//! Bridges (Nikoli's Hashiwokakero): connect all the islands with bridges that
//! run straight between two of them and don't cross. A number says how many
//! bridges its island has. Dragging from an island adds a bridge on that side,
//! and after the most that are allowed takes all away; with the right button,
//! it rules bridges out there. A click locks an island and what is on its
//! sides. With the keyboard, an arrow key goes to another island, with Ctrl or
//! after Enter it adds a bridge and with Shift it rules them out, and Space
//! locks. A digit or a letter up to F goes to the nearest island with that
//! number. H does what the solver can work out from here, and G shows where
//! bridges can go.
//!
//! Known C behaviour kept as is:
//! * the difficulty in parameters can be any number. Above 2 nearly every
//!   puzzle is too easy, and the generator searches forever;
//! * it also does at medium difficulty with one bridge at most and loops
//!   allowed, as no such puzzle needs the medium rules;
//! * H counts as Solve, so that there is no flash at the end;
//! * once there is a loop that isn't allowed, squares stay marked as wrong
//!   until there is none left;
//! * a move read from a file can make bridges cross.
//!
//! Different from C:
//! * above 48 pixels a tile, crosses are wider than one pixel;
//! * crosses, and the numbers on each kind of island, have colours of their own
//!   (see [`Col`]);
//! * if fewer than 5% of the squares are islands, or the difficulty is above 2,
//!   the Custom dialog shows the nearest choice. C selects one that doesn't
//!   exist;
//! * Ctrl or Shift with an arrow key during a drag with the mouse forgets where
//!   that drag went. In C, at the edge of the grid, the release then makes a
//!   move between islands that aren't in line, and the game aborts.

mod board;
mod drawing;
mod generator;
mod solver;

use std::fmt::Write as _;
use std::rc::Rc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, Modifiers, MouseAction, MouseButton};
use puzzles_core::config::ConfigItem;
use puzzles_core::drawing::Drawing;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameFlags, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

use board::{Axis, Board, Layout, Way};
pub use drawing::DrawState;

const PREFERRED_TILE_SIZE: i32 = 24;
/// In seconds.
const FLASH_TIME: f32 = 0.5;

/// The most bridges between two islands that parameters can ask for.
const MAX_BRIDGES: i32 = 4;

puzzles_core::palette! {
    /// Bridges' colours.
    pub enum Col {
        Background => Role(Background),
        /// Bridges and the outlines of islands.
        Foreground => Role(Ink),
        /// Bridges, crosses, outlines and numbers during the flash at the end.
        #[doc(alias = "COL_HIGHLIGHT")]
        Flash => Specific("flash"),
        /// Only used for colours made from it.
        Lowlight => Role(Lowlight),
        /// The outlines of the islands that are being joined, and the bridges
        /// between them.
        Selected => Specific("selected"),
        /// The inside of locked islands, and the background of locked bridges.
        Mark => Specific("mark"),
        /// Where bridges can go.
        Hint => Specific("hint"),
        /// Never drawn.
        Grid => Role(Grid),
        /// Islands that can't get the right number of bridges, with their
        /// numbers, and loops and groups of islands that aren't allowed.
        #[doc(alias = "COL_WARNING")]
        Error => Role(Error),
        /// The inside of the island under the cursor.
        Cursor => Specific("cursor"),
        /// Crosses where bridges are ruled out. C uses its foreground for these
        /// and for the numbers.
        Cross => Specific("cross"),
        /// Numbers of islands that aren't locked.
        Number => Role(Ink),
        /// Numbers on `Mark`.
        LockedNumber => Specific("locked_number"),
        /// Numbers on `Cursor`.
        CursorNumber => Specific("cursor_number"),
    }
}

/// The size of the grid, and how puzzles are generated.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Width in squares.
    pub w: i32,
    /// Height in squares.
    pub h: i32,
    /// The most bridges between two islands, from 1 to 4.
    #[doc(alias = "maxb")]
    pub max_bridges: i32,
    /// How many squares are islands, in percent. The generator may make fewer.
    pub islands: i32,
    /// How often a new bridge goes as far as it can, in percent.
    pub expansion: i32,
    /// Whether bridges may form loops.
    #[doc(alias = "allowloops")]
    pub allow_loops: bool,
    /// From 0 to 2: easy, medium or hard. Other numbers can be typed in.
    pub difficulty: i32,
}

/// Column and row of an island.
pub type Position = (i32, i32);

/// A step of a move.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The steps after this come from the solver (`S`).
    Solve,
    /// Sets the number of bridges between two islands, such as `L0,0,3,0,2`.
    Bridges(Position, Position, i32),
    /// Rules out bridges between two islands, such as `N0,0,3,0`, or allows
    /// them again.
    RuleOut(Position, Position),
    /// Locks an island, such as `M0,0`, or unlocks it.
    Lock(Position),
}

/// A move: steps separated by semicolons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move(pub Vec<Step>);

/// The islands and bridges, and whether the puzzle was solved.
#[derive(Clone, Debug)]
pub struct State {
    board: Board,
    completed: bool,
    #[doc(alias = "solved")]
    used_solve: bool,
}

/// The drag, the keyboard cursor and the preference.
#[allow(clippy::struct_excessive_bools, reason = "independent, as C's flags")]
#[derive(Clone, Debug, PartialEq)]
pub struct Ui {
    /// The island a drag started from, with the mouse or the cursor.
    #[doc(alias("dragx_src", "dragy_src"))]
    drag_from: Option<Position>,
    /// The island it goes to, if a bridge can change there.
    #[doc(alias("dragx_dst", "dragy_dst"))]
    drag_to: Option<Position>,
    /// Whether the mouse left the first island, or Enter was pressed there.
    dragging: bool,
    /// Whether the drag rules bridges out.
    #[doc(alias = "drag_is_noline")]
    rules_out: bool,
    /// How many bridges there are after the drag.
    #[doc(alias = "nlines")]
    bridges: i32,
    /// Always on an island.
    cursor: Position,
    cursor_visible: bool,
    show_hints: bool,
}

impl Ui {
    #[doc(alias = "ui_cancel_drag")]
    fn cancel_drag(&mut self) -> MoveResult<Move> {
        self.drag_from = None;
        self.drag_to = None;
        self.dragging = false;
        MoveResult::UiUpdate
    }
}

/// The Bridges puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Bridges;

impl Game for Bridges {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Bridges";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::REQUIRE_RBUTTON;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            w: 7,
            h: 7,
            max_bridges: 2,
            islands: 30,
            expansion: 10,
            allow_loops: true,
            difficulty: 0,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for size in [7, 10, 15] {
            for (difficulty, name) in (0..).zip(["easy", "medium", "hard"]) {
                menu.add_preset(
                    format!("{size}x{size} {name}"),
                    Params {
                        w: size,
                        h: size,
                        difficulty,
                        ..Self::default_params()
                    },
                );
            }
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let number = |rest: &mut &[u8]| {
            let number = atoi(rest);
            *rest = skip_digits(rest);
            number
        };
        let mut rest = s.as_bytes();
        params.w = number(&mut rest);
        params.h = params.w;
        for (letter, value) in [
            (b'x', &mut params.h),
            (b'i', &mut params.islands),
            (b'e', &mut params.expansion),
            (b'm', &mut params.max_bridges),
        ] {
            if let Some(after) = rest.strip_prefix(&[letter]) {
                rest = after;
                *value = number(&mut rest);
            }
        }
        params.allow_loops = true;
        if let Some(after) = rest.strip_prefix(b"L") {
            rest = after;
            params.allow_loops = false;
        }
        if let Some(after) = rest.strip_prefix(b"d") {
            params.difficulty = atoi(after);
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = format!("{}x{}", params.w, params.h);
        if full {
            let _ = write!(s, "i{}e{}", params.islands, params.expansion);
        }
        let _ = write!(s, "m{}", params.max_bridges);
        if !params.allow_loops {
            s.push('L');
        }
        if full {
            let _ = write!(s, "d{}", params.difficulty);
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        let nearest = |choice: i32, choices: &[&str]| {
            choice.clamp(0, choices.len() as i32 - 1).unsigned_abs() as usize
        };
        let choices = |name, names: &'static [&'static str], choice| {
            ConfigItem::choices(name, names, nearest(choice, names))
        };
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            choices("Difficulty", &["Easy", "Medium", "Hard"], params.difficulty),
            ConfigItem::boolean("Allow loops", params.allow_loops),
            choices(
                "Max. bridges per direction",
                &["1", "2", "3", "4"],
                params.max_bridges - 1,
            ),
            choices(
                "%age of island squares",
                &["5%", "10%", "15%", "20%", "25%", "30%"],
                params.islands / 5 - 1,
            ),
            choices(
                "Expansion factor (%age)",
                &[
                    "0%", "10%", "20%", "30%", "40%", "50%", "60%", "70%", "80%", "90%", "100%",
                ],
                params.expansion / 10,
            ),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        let choice = |item: &ConfigItem| item.selected().and_then(|i| i32::try_from(i).ok());
        if let [
            w,
            h,
            difficulty,
            allow_loops,
            max_bridges,
            islands,
            expansion,
        ] = config
            && let (Some(w), Some(h)) = (w.as_str(), h.as_str())
            && let Some(allow_loops) = allow_loops.as_bool()
            && let (Some(difficulty), Some(max_bridges)) = (choice(difficulty), choice(max_bridges))
            && let (Some(islands), Some(expansion)) = (choice(islands), choice(expansion))
        {
            Ok(Params {
                w: atoi(w.as_bytes()),
                h: atoi(h.as_bytes()),
                max_bridges: max_bridges.saturating_add(1),
                islands: islands.saturating_add(1).saturating_mul(5),
                expansion: expansion.saturating_mul(10),
                allow_loops,
                difficulty,
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, full: bool) -> Result<(), GameError> {
        let error = if params.w < 3 || params.h < 3 {
            "Width and height must be at least 3"
        } else if params.w > i32::MAX / params.h {
            "Width times height must not be unreasonably large"
        } else if !(1..=MAX_BRIDGES).contains(&params.max_bridges) {
            "Too many bridges."
        } else if full && !(1..=30).contains(&params.islands) {
            "%age of island squares must be between 1% and 30%"
        } else if full && !(0..=100).contains(&params.expansion) {
            "Expansion factor must be between 0 and 100"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let solved = generator::generate(params, rng);
        let mut empty = solved.clone();
        empty.clear();
        let mut aux = String::new();
        Self::encode_move(&difference(&empty, &solved), &mut aux);
        NewDesc {
            desc: encode_islands(&solved.layout),
            aux: Some(aux),
        }
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let (w, squares) = (params.w as usize, params.w as usize * params.h as usize);
        // The squares of islands, in order. The grid itself can be huge.
        let mut islands: Vec<usize> = Vec::new();
        let mut square = 0;
        let mut rest = desc.bytes();
        while square < squares {
            let error = match rest.next() {
                Some(b'1'..=b'9' | b'A'..=b'G') => {
                    let on_left = square % w > 0 && islands.last() == Some(&(square - 1));
                    let above = square
                        .checked_sub(w)
                        .is_some_and(|above| islands.binary_search(&above).is_ok());
                    if !on_left && !above {
                        islands.push(square);
                        square += 1;
                        continue;
                    }
                    "Game description contains joined islands"
                }
                Some(c @ b'a'..=b'z') => {
                    square += usize::from(c - b'a') + 1;
                    continue;
                }
                None => "Game description shorter than expected",
                Some(_) => "Game description contains unexpected character",
            };
            return Err(GameError::new(error));
        }
        if rest.next().is_some() || square > squares {
            Err(GameError::new("Game description longer than expected"))
        } else if islands.len() < 2 {
            Err(GameError::new("Game description has too few islands"))
        } else {
            Ok(())
        }
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let mut layout = Layout::new(params.w as usize, params.h as usize);
        let mut square = 0;
        for c in desc.bytes() {
            let count = match c {
                b'1'..=b'9' => c - b'0',
                b'A'..=b'G' => c - b'A' + 10,
                _ => {
                    square += usize::from(c.saturating_sub(b'a')) + 1;
                    continue;
                }
            };
            // Descriptions have passed `validate_desc`.
            if square < layout.island_at.len() {
                layout.add(square, i32::from(count));
            }
            square += 1;
        }
        layout.link();
        State {
            board: Board::new(Rc::new(layout), params.allow_loops, params.max_bridges),
            completed: false,
            used_solve: false,
        }
    }

    fn solve(original: &State, current: &State, aux: Option<&str>) -> Result<Move, GameError> {
        let solved = if let Some(aux) = aux {
            let mv = Self::decode_move(original, aux).ok();
            mv.and_then(|mv| Self::execute_move(&mut GameCtx::new(), original, &mv))
                .ok_or(GameError::new(
                    "Generated aux string is not a valid move (!).",
                ))?
                .board
        } else {
            let mut board = original.board.clone();
            if !solver::solve(&mut board, solver::HARDEST) {
                return Err(GameError::new(
                    "Game does not have a (non-recursive) solution.",
                ));
            }
            board
        };
        Ok(difference(&current.board, &solved))
    }

    fn text_format(state: &State) -> Option<String> {
        let Board {
            layout, squares, ..
        } = &state.board;
        let mut text = String::with_capacity((layout.w + 1) * layout.h);
        for (i, square) in squares.iter().enumerate() {
            let vertical = square.lane(Axis::Vertical).has_bridge;
            let horizontal = square.lane(Axis::Horizontal).has_bridge;
            text.push(if let Some(island) = layout.island_at[i] {
                // As in C, `:` for 10 up to `@` for 16.
                char::from(b'0' + layout.islands[island].count as u8)
            } else if vertical {
                if square.bridges > 1 { '"' } else { '|' }
            } else if horizontal {
                if square.bridges > 1 { '=' } else { '-' }
            } else {
                '.'
            });
            if (i + 1) % layout.w == 0 {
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

    fn new_ui(state: Option<&State>) -> Ui {
        let first = state.and_then(|state| state.board.layout.islands.first());
        Ui {
            drag_from: None,
            drag_to: None,
            dragging: false,
            rules_out: false,
            bridges: 0,
            cursor: first.map_or((0, 0), |island| (island.x, island.y)),
            cursor_visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
            show_hints: false,
        }
    }

    fn prefs(ui: &Ui) -> Vec<ConfigItem> {
        vec![ConfigItem {
            keyword: Some("show-hints"),
            ..ConfigItem::boolean("Show possible bridge locations", ui.show_hints)
        }]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        if let [show_hints] = config
            && let Some(show_hints) = show_hints.as_bool()
        {
            ui.show_hints = show_hints;
        }
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        let ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) = button.kind else {
            return None;
        };
        if !button.mods.is_empty() || !ui.cursor_visible {
            None
        } else if ui.dragging || key == CursorKey::Select2 {
            Some("Finished")
        } else {
            let (x, y) = ui.cursor;
            state.board.layout.island(x, y).map(|_| "Select")
        }
    }

    fn interpret_move(
        state: &State,
        ui: &mut Ui,
        ds: &DrawState,
        x: i32,
        y: i32,
        button: Button,
    ) -> MoveResult<Move> {
        let layout = &state.board.layout;
        match button.kind {
            ButtonKind::Mouse(button @ (MouseButton::Left | MouseButton::Right), action) => {
                let at = (ds.square_at(x), ds.square_at(y));
                match action {
                    MouseAction::Press if layout.square(at.0, at.1).is_none() => MoveResult::Unused,
                    MouseAction::Press => {
                        ui.cursor_visible = false;
                        if layout.island(at.0, at.1).is_none() {
                            return ui.cancel_drag();
                        }
                        ui.drag_from = Some(at);
                        ui.drag_to = None;
                        MoveResult::UiUpdate
                    }
                    MouseAction::Drag => {
                        if let Some(from) = ui.drag_from
                            && at != from
                            && let Some(island) = layout.island(from.0, from.1)
                            && !state.board.is_locked(island)
                        {
                            ui.dragging = true;
                            ui.rules_out = button == MouseButton::Right;
                            let (from_x, from_y) = ds.middle(from);
                            update_drag(state, ui, island, (x - from_x, y - from_y));
                        } else {
                            // Back where it started.
                            ui.drag_to = None;
                        }
                        MoveResult::UiUpdate
                    }
                    MouseAction::Release if ui.dragging => finish_drag(ui),
                    MouseAction::Release => {
                        let from = ui.drag_from;
                        ui.cancel_drag();
                        if from == Some(at) {
                            MoveResult::Move(Move(vec![Step::Lock(at)]))
                        } else {
                            MoveResult::UiUpdate
                        }
                    }
                }
            }
            ButtonKind::Key('h' | 'H') => {
                let mut solved = state.board.clone();
                solver::solve_further(&mut solved, solver::HARDEST);
                MoveResult::Move(difference(&state.board, &solved))
            }
            ButtonKind::Key('g' | 'G') => {
                ui.show_hints = !ui.show_hints;
                MoveResult::UiUpdate
            }
            ButtonKind::Key(c) => match c.to_digit(16) {
                Some(digit) => {
                    if !ui.cursor_visible {
                        ui.cursor_visible = true;
                        return MoveResult::UiUpdate;
                    }
                    let count = if digit == 0 { 16 } else { digit as i32 };
                    let Some(at) = nearest_island(layout, ui.cursor, count) else {
                        return MoveResult::NoEffect;
                    };
                    ui.cursor = at;
                    MoveResult::UiUpdate
                }
                None => MoveResult::Unused,
            },
            ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) => {
                if !ui.cursor_visible {
                    ui.cursor_visible = true;
                    MoveResult::UiUpdate
                } else if ui.dragging || key == CursorKey::Select2 {
                    ui.cancel_drag();
                    MoveResult::Move(Move(vec![Step::Lock(ui.cursor)]))
                } else {
                    ui.dragging = true;
                    ui.drag_from = Some(ui.cursor);
                    ui.drag_to = None;
                    ui.rules_out = false;
                    MoveResult::UiUpdate
                }
            }
            ButtonKind::Cursor(key) => {
                ui.cursor_visible = true;
                let adds = button.mods.contains(Modifiers::CTRL);
                if adds || button.mods.contains(Modifiers::SHIFT) {
                    ui.drag_from = Some(ui.cursor);
                    ui.drag_to = None;
                    ui.dragging = true;
                    ui.rules_out = !adds;
                }
                if ui.dragging {
                    drag_with_key(state, ui, ds, key)
                } else {
                    let (dx, dy) = direction(key);
                    if let Some(at) = island_towards(layout, ui.cursor, (dx, dy)) {
                        ui.cursor = at;
                    }
                    MoveResult::UiUpdate
                }
            }
            _ => MoveResult::Unused,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        let layout = &from.board.layout;
        let island = |(x, y): Position| layout.island(x, y);
        let pair = |a: Position, b: Position| {
            let in_line = (a.0 == b.0) != (a.1 == b.1);
            in_line.then_some((island(a)?, island(b)?))
        };
        for step in &mv.0 {
            match *step {
                Step::Solve => state.used_solve = true,
                Step::Bridges(a, b, count) => {
                    let (a, b) = pair(a, b)?;
                    if !(0..=state.board.max_bridges).contains(&count) {
                        return None;
                    }
                    state.board.set_bridges(a, b, count);
                }
                Step::RuleOut(a, b) => {
                    let (a, b) = pair(a, b)?;
                    state.board.toggle_ruled_out(a, b);
                }
                Step::Lock(at) => state.board.toggle_lock(island(at)?),
            }
        }
        state.board.update_possible();
        if state.board.check() {
            state.completed = true;
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        let mut separator = "";
        for step in &mv.0 {
            out.push_str(separator);
            separator = ";";
            let _ = match *step {
                Step::Solve => write!(out, "S"),
                Step::Bridges((x1, y1), (x2, y2), count) => {
                    write!(out, "L{x1},{y1},{x2},{y2},{count}")
                }
                Step::RuleOut((x1, y1), (x2, y2)) => write!(out, "N{x1},{y1},{x2},{y2}"),
                Step::Lock((x, y)) => write!(out, "M{x},{y}"),
            };
        }
    }

    fn decode_move(_state: &State, text: &str) -> Result<Move, MoveParseError> {
        if text.is_empty() {
            return Err(MoveParseError);
        }
        let mut steps = Vec::new();
        let mut rest = text.as_bytes();
        while !rest.is_empty() {
            let step;
            (step, rest) = scan_step(rest).ok_or(MoveParseError)?;
            steps.push(step);
            if !rest.is_empty() {
                rest = rest.strip_prefix(b";").ok_or(MoveParseError)?;
            }
        }
        Ok(Move(steps))
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let pixels = |squares: i32| {
            squares
                .saturating_mul(tilesize)
                .saturating_add(tilesize / 2 * 2)
        };
        (pixels(params.w), pixels(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(&state.board.layout)
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.set_tilesize(tilesize);
    }

    // C: bridges.c, game_redraw()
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
        let frame = (flash_time * 5.0 / FLASH_TIME) as i32;
        let is_lit = frame == 1 || frame == 3;
        drawing::redraw(dr, ds, &state.board, ui, is_lit);
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if !old.completed && new.completed && !old.used_solve && !new.used_solve {
            FLASH_TIME
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        ui.cursor_visible.then(|| ds.square_rect(ui.cursor))
    }
}

/// The steps that lead from one board to another with the same islands.
#[doc(alias = "game_state_diff")]
fn difference(from: &Board, to: &Board) -> Move {
    let layout = &from.layout;
    let mut steps = vec![Step::Solve];
    for (i, island) in layout.islands.iter().enumerate() {
        let here = (island.x, island.y);
        for &way in island.ways.iter().filter(|way| way.is_forward()) {
            let Some(end) = way.to.map(|end| &layout.islands[end]) else {
                continue;
            };
            let end = (end.x, end.y);
            let count = to.count_on(way);
            if from.count_on(way) != count {
                steps.push(Step::Bridges(here, end, count));
            }
            if from.lane(way).ruled_out != to.lane(way).ruled_out {
                steps.push(Step::RuleOut(here, end));
            }
        }
        if from.is_locked(i) != to.is_locked(i) {
            steps.push(Step::Lock(here));
        }
    }
    Move(steps)
}

/// Writes the clues, with letters from `a` to `z` for up to 26 squares without
/// an island.
#[doc(alias = "encode_game")]
fn encode_islands(layout: &Layout) -> String {
    let mut out = String::new();
    let mut run = 0;
    let end_run = |run: &mut u8, out: &mut String| {
        if *run > 0 {
            out.push(char::from(b'a' - 1 + *run));
            *run = 0;
        }
    };
    for island in &layout.island_at {
        if let Some(island) = island {
            end_run(&mut run, &mut out);
            let count = layout.islands[*island].count as u8;
            let first = if count < 10 { b'0' } else { b'A' - 10 };
            out.push(char::from(first + count));
        } else {
            if run == 26 {
                end_run(&mut run, &mut out);
            }
            run += 1;
        }
    }
    end_run(&mut run, &mut out);
    out
}

/// Reads one step of a move and returns what follows.
fn scan_step(text: &[u8]) -> Option<(Step, &[u8])> {
    let (&kind, mut rest) = text.split_first()?;
    let mut numbers = |count: usize| {
        let mut numbers = [0; 5];
        for (i, number) in numbers[..count].iter_mut().enumerate() {
            if i > 0 {
                rest = rest.strip_prefix(b",")?;
            }
            (*number, rest) = scan_int(rest)?;
        }
        Some(numbers)
    };
    let step = match kind {
        b'S' => Step::Solve,
        b'L' => {
            let [x1, y1, x2, y2, count] = numbers(5)?;
            Step::Bridges((x1, y1), (x2, y2), count)
        }
        b'N' => {
            let [x1, y1, x2, y2, _] = numbers(4)?;
            Step::RuleOut((x1, y1), (x2, y2))
        }
        b'M' => {
            let [x, y, ..] = numbers(2)?;
            Step::Lock((x, y))
        }
        _ => return None,
    };
    Some((step, rest))
}

/// Works out what a drag from an island does. It goes the way that is closest,
/// given the pointer's distance from the island's middle.
#[doc(alias = "update_drag_dst")]
fn update_drag(state: &State, ui: &mut Ui, island: usize, (dx, dy): (i32, i32)) {
    let sign = |d: i32| if d < 0 { -1 } else { 1 };
    let (dx, dy) = if dx.abs() < dy.abs() {
        (0, sign(dy))
    } else {
        (sign(dx), 0)
    };
    ui.drag_to = None;
    let board = &state.board;
    let layout = &board.layout;
    let ways = &layout.islands[island].ways;
    let Some(&way) = ways.iter().find(|way| (way.dx, way.dy) == (dx, dy)) else {
        return;
    };
    if !ui.rules_out {
        let count = board.count_on(way);
        // After the most there can be, none.
        ui.bridges = if count == board.max_bridges {
            0
        } else {
            count + 1
        };
    }
    if can_change(board, way, ui.rules_out) {
        ui.drag_to = way
            .to
            .map(|to| (layout.islands[to].x, layout.islands[to].y));
    }
}

/// Whether bridges on one side of an island can be ruled out or allowed again,
/// or their number changed.
fn can_change(board: &Board, way: Way, rules_out: bool) -> bool {
    let lane = board.lane(way);
    !lane.locked
        && if rules_out {
            !lane.has_bridge
        } else {
            lane.possible != 0 && !lane.ruled_out
        }
}

/// The move that a drag makes when it ends, if any.
fn finish_drag(ui: &mut Ui) -> MoveResult<Move> {
    let ends = ui.drag_from.zip(ui.drag_to);
    ui.cancel_drag();
    let Some((from, to)) = ends else {
        return MoveResult::UiUpdate;
    };
    let step = if ui.rules_out {
        Step::RuleOut(from, to)
    } else {
        Step::Bridges(from, to, ui.bridges)
    };
    MoveResult::Move(Move(vec![step]))
}

/// Drags from an island towards the square that an arrow key goes to, and ends
/// the drag there.
fn drag_with_key(state: &State, ui: &mut Ui, ds: &DrawState, key: CursorKey) -> MoveResult<Move> {
    let layout = &state.board.layout;
    let (mut x, mut y) = ui.cursor;
    let (w, h) = (layout.w as i32, layout.h as i32);
    let _: MoveResult<Move> = move_cursor(Button::cursor(key), &mut x, &mut y, w, h, false, None);
    if (x, y) == ui.cursor {
        return MoveResult::NoEffect;
    }
    // The mouse can have started the drag, from another island.
    if let Some(from) = ui.drag_from
        && let Some(island) = layout.island(from.0, from.1)
    {
        let ((to_x, to_y), (from_x, from_y)) = (ds.middle((x, y)), ds.middle(from));
        update_drag(state, ui, island, (to_x - from_x, to_y - from_y));
    }
    finish_drag(ui)
}

const fn direction(key: CursorKey) -> (i32, i32) {
    match key {
        CursorKey::Up => (0, -1),
        CursorKey::Down => (0, 1),
        CursorKey::Left => (-1, 0),
        CursorKey::Right => (1, 0),
        CursorKey::Select | CursorKey::Select2 => (0, 0),
    }
}

/// The island an arrow key goes to: the nearest straight ahead, or else the
/// nearest one step to the side, and so on, as long as it is more ahead than to
/// the side.
fn island_towards(layout: &Layout, (x, y): Position, (dx, dy): (i32, i32)) -> Option<Position> {
    // Left and up look on the other side first, so that going back tends to
    // undo a step.
    let first = if dx + dy < 0 { 1 } else { -1 };
    // At most as far to the side as ahead.
    let size = layout.w.max(layout.h) as i32;
    for aside in 0..size {
        let mut in_grid = false;
        for ahead in aside.max(1)..=size {
            let sides = [first, -first].map(|side| {
                let aside = aside * side;
                (
                    x + ahead * dx + aside * (1 - dx.abs()),
                    y + ahead * dy + aside * (1 - dy.abs()),
                )
            });
            let mut ahead_in_grid = false;
            for (x, y) in sides {
                ahead_in_grid |= layout.square(x, y).is_some();
                if layout.island(x, y).is_some() {
                    return Some((x, y));
                }
            }
            if !ahead_in_grid {
                break;
            }
            in_grid = true;
        }
        if !in_grid {
            break;
        }
    }
    None
}

/// The nearest other island with some number of bridges; the first in reading
/// order if there are several.
fn nearest_island(layout: &Layout, from: Position, count: i32) -> Option<Position> {
    layout
        .islands
        .iter()
        .filter(|island| island.count == count)
        .map(|island| (island.x, island.y))
        .filter(|&at| at != from)
        .min_by_key(|(x, y)| {
            let (dx, dy) = (i64::from(x - from.0), i64::from(y - from.1));
            dx * dx + dy * dy
        })
}
