//! Port of third_party/puzzles-c/samegame.c (upstream 616da16).
//!
//! Clear the grid by removing groups of touching squares of one colour.
//! Squares above a gap fall down, and columns close up to the left. Click a
//! square, or press Enter on the cursor, to select its group, and again to
//! remove it; the larger the group, the higher the score. The game ends when
//! the grid is empty, or stuck with no group left.

use std::fmt::Write as _;

use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
use puzzles_core::config::ConfigItem;
use puzzles_core::drawing::Drawing;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

const PREFERRED_TILE_SIZE: i32 = 32;
/// The most colours a puzzle can have: as many as the palette holds.
const MAX_COLOURS: usize = 9;
/// Width of the bevel around the grid, in pixels at every tile size.
const HIGHLIGHT_WIDTH: i32 = 2;
/// Seconds per frame of the flash when the game ends.
const FLASH_FRAME: f32 = 0.13;

puzzles_core::palette! {
    /// Same Game's colours: nine for the squares, the marks on them, and the
    /// cursor on each kind of square.
    ///
    /// The squares take the colours of the series nearest to C's, so that
    /// colour 1 is blue in every theme.
    pub enum Col {
        /// The empty squares and the gaps too.
        Background => Role(Background),
        Colour1 => Series(Pieces, 3),
        Colour2 => Series(Pieces, 2),
        Colour3 => Series(Pieces, 0),
        Colour4 => Series(Pieces, 1),
        Colour5 => Series(Pieces, 5),
        Colour6 => Series(Pieces, 7),
        Colour7 => Series(Pieces, 4),
        Colour8 => Series(Pieces, 8),
        Colour9 => Series(Pieces, 9),
        /// The middle of the squares left when no group is (C's
        /// `COL_IMPOSSIBLE`).
        Stuck => Specific("stuck"),
        /// The rim of the selected squares (C's `COL_SEL`).
        Selected => Specific("selected"),
        /// The light side of the bevel, and the flash's first frame.
        Highlight => Role(Highlight),
        /// The dark side of the bevel, and the flash's second frame.
        Lowlight => Role(Lowlight),
        /// The cursor on a square of any colour (C's `COL_HIGHLIGHT`).
        Cursor => Specific("cursor"),
        /// The cursor on an empty square (C's `COL_HIGHLIGHT`).
        CursorEmpty => Specific("cursor_empty"),
        /// The cursor on a selected square, over its rim (C's
        /// `COL_LOWLIGHT`).
        CursorSelected => Specific("cursor_selected"),
    }
}

/// The palette entries of the squares' colours, in order.
const SQUARE_COLOURS: [Col; MAX_COLOURS] = [
    Col::Colour1,
    Col::Colour2,
    Col::Colour3,
    Col::Colour4,
    Col::Colour5,
    Col::Colour6,
    Col::Colour7,
    Col::Colour8,
    Col::Colour9,
];

/// Same Game's parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// Width in squares.
    pub w: i32,
    /// Height in squares.
    pub h: i32,
    /// How many colours the squares have, up to 9: at least 3 if `soluble`,
    /// otherwise at least 2.
    pub colours: i32,
    /// What is taken off a group's size before squaring it for the score: 1
    /// or 2.
    #[doc(alias = "scoresub")]
    pub score_offset: i32,
    /// Generate only grids that can be cleared.
    pub soluble: bool,
}

/// An empty square.
const EMPTY: u8 = 0;

/// Where the generator can insert a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Place {
    x: usize,
    y: usize,
    /// Move the columns from `x` on to the right first.
    new_column: bool,
}

/// A colour per square from 1, or [`EMPTY`], row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Grid {
    w: usize,
    h: usize,
    squares: Vec<u8>,
}

impl Grid {
    fn empty(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            squares: vec![EMPTY; w * h],
        }
    }

    fn index(&self, x: i32, y: i32) -> Option<usize> {
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        (x < self.w && y < self.h).then(|| y * self.w + x)
    }

    /// `None` outside the grid.
    fn at(&self, x: i32, y: i32) -> Option<u8> {
        self.index(x, y).map(|i| self.squares[i])
    }

    fn is_empty(&self) -> bool {
        self.squares.iter().all(|&c| c == EMPTY)
    }

    /// The squares that share an edge with square `i`.
    fn neighbours(&self, i: usize) -> impl Iterator<Item = usize> + use<> {
        let x = i % self.w;
        [
            (x > 0).then(|| i - 1),
            (x + 1 < self.w).then_some(i + 1),
            i.checked_sub(self.w),
            (i + self.w < self.squares.len()).then_some(i + self.w),
        ]
        .into_iter()
        .flatten()
    }

    /// Whether a neighbour of square `i` has its colour.
    fn is_in_group(&self, i: usize) -> bool {
        self.neighbours(i)
            .any(|n| self.squares[n] == self.squares[i])
    }

    /// The group of touching squares of one colour that holds square
    /// `start`, in order.
    #[doc(alias = "sel_expand")]
    fn group(&self, start: usize) -> Vec<usize> {
        let mut seen = vec![false; self.squares.len()];
        seen[start] = true;
        let mut group = vec![start];
        let mut done = 0;
        while let Some(&i) = group.get(done) {
            done += 1;
            for n in self.neighbours(i) {
                if !seen[n] && self.squares[n] == self.squares[start] {
                    seen[n] = true;
                    group.push(n);
                }
            }
        }
        group.sort_unstable();
        group
    }

    /// Lets the squares fall into the empty ones below them, then closes up
    /// the empty columns to the left.
    #[doc(alias = "sg_snuggle")]
    fn settle(&mut self) {
        let mut settled = Self::empty(self.w, self.h);
        let mut to = 0;
        for x in 0..self.w {
            let column = self.squares.iter().skip(x).step_by(self.w);
            let filled: Vec<u8> = column.copied().filter(|&c| c != EMPTY).collect();
            if filled.is_empty() {
                continue;
            }
            let top = self.h - filled.len();
            for (y, colour) in (top..).zip(filled) {
                settled.squares[y * self.w + to] = colour;
            }
            to += 1;
        }
        *self = settled;
    }

    /// Where a square can be inserted without pushing any out of the grid.
    /// The order decides which place a random number picks.
    fn places(&self) -> Vec<Place> {
        let (w, h) = (self.w, self.h);
        let bottom = &self.squares[(h - 1) * w..];
        // Columns fill up from the left.
        let columns = bottom.iter().take_while(|&&c| c != EMPTY).count();
        let mut places = Vec::new();
        if columns < w {
            places.extend((0..=columns).map(|x| Place {
                x,
                y: h - 1,
                new_column: true,
            }));
        }
        for x in 0..columns {
            if self.squares[x] != EMPTY {
                continue;
            }
            for y in (0..h).rev() {
                places.push(Place {
                    x,
                    y,
                    new_column: false,
                });
                if self.squares[y * w + x] == EMPTY {
                    break;
                }
            }
        }
        places
    }

    /// Inserts a square at `(x, y)`, which pushes those from there up by
    /// one.
    fn insert(&mut self, x: usize, y: usize, colour: u8) {
        for i in 0..y {
            self.squares[i * self.w + x] = self.squares[(i + 1) * self.w + x];
        }
        self.squares[y * self.w + x] = colour;
    }

    /// Whether dominoes can still fill the empty squares, as far as their
    /// number tells: full columns split them into areas, and each needs an
    /// even number. A new column makes up for one square too many if its
    /// height is odd.
    fn has_fillable_areas(&self) -> bool {
        let (mut spare_columns, mut odd_areas, mut area) = (0, 0, 0);
        for x in 0..self.w {
            let column = self.squares.iter().skip(x).step_by(self.w);
            let empty = column.take_while(|&&c| c == EMPTY).count();
            if empty == self.h {
                spare_columns += self.h % 2;
            } else if empty == 0 {
                odd_areas += area % 2;
                area = 0;
            } else {
                area += empty;
            }
        }
        odd_areas + area % 2 <= spare_columns
    }

    /// Inserts a domino with one half at `place`, of a colour that touches
    /// neither half, so that it is a group of its own and removing it gives
    /// this grid back. `None` if that didn't work out.
    fn with_domino(&self, place: Place, colours: u8, rng: &mut RandomState) -> Option<Self> {
        let Place { x, y, new_column } = place;
        let mut grid = self.clone();
        if new_column {
            for row in grid.squares.chunks_exact_mut(self.w) {
                row.copy_within(x..self.w - 1, x + 1);
                row[x] = EMPTY;
            }
        }
        // Any colour, until the neighbours are known.
        grid.insert(x, y, EMPTY);
        let at = y * self.w + x;
        let mut taken: Vec<u8> = grid
            .neighbours(at)
            .map(|n| grid.squares[n])
            .filter(|&c| c != EMPTY)
            .collect();
        taken.sort_unstable();
        taken.dedup();
        let free = usize::from(colours) - taken.len();
        if free == 0 {
            return None;
        }
        let mut colour = 1 + rng.upto(free as u32) as u8;
        for &c in &taken {
            if colour >= c {
                colour += 1;
            }
        }
        grid.squares[at] = colour;

        // The other half goes left, right or up.
        let (left, top) = (x as i32, y as i32);
        let is_colour = |dx, dy| grid.at(left + dx, top + dy) == Some(colour);
        let has_room = |dx| grid.at(left + dx, 0) == Some(EMPTY);
        let mut directions = Vec::with_capacity(4);
        for dx in [-1, 1] {
            if has_room(dx)
                && grid.at(left + dx, top + 1) != Some(EMPTY)
                && !is_colour(dx, 1)
                && !is_colour(2 * dx, 0)
            {
                directions.push(dx);
            }
        }
        if y > 0 && has_room(0) && !is_colour(-1, -1) && !is_colour(1, -1) {
            // Twice, to make upright dominoes about as likely as flat ones.
            directions.extend([0, 0]);
        }
        if directions.is_empty() {
            return None;
        }
        let dx = directions[rng.upto(directions.len() as u32) as usize];
        grid.insert(x.checked_add_signed(dx as isize)?, y, colour);
        grid.has_fillable_areas().then_some(grid)
    }

    /// Inserts a domino somewhere at random, or returns `None` if it fits
    /// nowhere.
    fn grown(&self, colours: u8, rng: &mut RandomState) -> Option<Self> {
        let mut places = self.places();
        while !places.is_empty() {
            let place = places.swap_remove(rng.upto(places.len() as u32) as usize);
            if let Some(grid) = self.with_domino(place, colours, rng) {
                return Some(grid);
            }
        }
        None
    }

    /// The grid that generation starts from: one group, of two squares, or
    /// of three if the grid has an odd number.
    fn seed(w: usize, h: usize, colours: u8, rng: &mut RandomState) -> Self {
        let mut grid = Self::empty(w, h);
        let size = 2 + w * h % 2;
        let colour = 1 + rng.upto(u32::from(colours)) as u8;
        let last_row = (h - 1) * w;
        if size <= w {
            grid.squares[last_row..][..size].fill(colour);
        } else {
            for y in h - size..h {
                grid.squares[y * w] = colour;
            }
        }
        grid
    }

    /// A random grid that can be cleared, made by playing backwards.
    #[doc(alias = "gen_grid")]
    fn soluble(w: usize, h: usize, colours: u8, rng: &mut RandomState) -> Self {
        loop {
            let mut grid = Self::seed(w, h, colours, rng);
            while let Some(grown) = grid.grown(colours, rng) {
                grid = grown;
            }
            if !grid.squares.contains(&EMPTY) {
                return grid;
            }
        }
    }

    /// A random grid with at least two squares of every colour, for which
    /// it needs the room.
    #[doc(alias = "gen_grid_random")]
    fn random(w: usize, h: usize, colours: u8, rng: &mut RandomState) -> Self {
        let mut grid = Self::empty(w, h);
        let area = grid.squares.len() as u32;
        for colour in (1..=colours).flat_map(|c| [c, c]) {
            let i = loop {
                let i = rng.upto(area) as usize;
                if grid.squares[i] == EMPTY {
                    break i;
                }
            };
            grid.squares[i] = colour;
        }
        for square in grid.squares.iter_mut().filter(|c| **c == EMPTY) {
            *square = rng.upto(u32::from(colours)) as u8 + 1;
        }
        grid
    }
}

/// A position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    params: Params,
    grid: Grid,
    score: i32,
    /// The grid is empty. Like `stuck`, only known once a move is made.
    complete: bool,
    /// No group is left, which is also true of an empty grid.
    #[doc(alias = "impossible")]
    stuck: bool,
}

/// A move: removes squares and scores them as one group. Written
/// `M<square>,<square>,...`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    /// The squares, counted from 0 row by row. A move from a save file can
    /// name any squares, in any order and more than once; each mention
    /// counts for the score.
    pub squares: Vec<usize>,
}

/// The selected group and the keyboard cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    /// The selected squares, in order: none, or a whole group.
    selected: Vec<usize>,
    x: i32,
    y: i32,
    visible: bool,
}

impl Ui {
    fn is_selected(&self, i: usize) -> bool {
        self.selected.binary_search(&i).is_ok()
    }
}

/// How a square is marked.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Mark {
    None,
    Selected,
    /// No group is left, so none can be selected either.
    Stuck,
}

/// Which neighbours have a square's colour, so that the gap to them is
/// filled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Joins {
    right: bool,
    down: bool,
    /// Both, and the one diagonally between them.
    corner: bool,
}

/// How a square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Square {
    colour: u8,
    mark: Mark,
    joins: Joins,
    cursor: bool,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    started: bool,
    /// Per square, how it was last drawn, or `None` if it never was.
    squares: Vec<Option<Square>>,
    /// The colour between the squares, which changes while flashing.
    background: Option<Col>,
    tilesize: i32,
}

impl DrawState {
    fn border(&self) -> i32 {
        self.tilesize / 2
    }

    /// The width of a square without the gap to the next.
    fn inner(&self) -> i32 {
        self.tilesize - tile_gap(self.tilesize)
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

/// The Same Game puzzle.
#[derive(Clone, Copy, Debug)]
pub struct SameGame;

impl Game for SameGame {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Same Game";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;
    const WANTS_STATUSBAR: bool = true;

    fn default_params() -> Params {
        Params {
            w: 5,
            h: 5,
            colours: 3,
            score_offset: 2,
            soluble: true,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (w, h, colours) in [(5, 5, 3), (10, 5, 3), (15, 10, 3), (15, 10, 4), (20, 15, 4)] {
            menu.add_preset(
                format!("{w}x{h}, {colours} colours"),
                Params {
                    w,
                    h,
                    colours,
                    ..Self::default_params()
                },
            );
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        // Reads the number after `letter`, if that comes next.
        fn field(s: &mut &[u8], letter: u8) -> Option<i32> {
            let rest = s.strip_prefix(&[letter])?;
            *s = skip_digits(rest);
            Some(atoi(rest))
        }
        let mut s = s.as_bytes();
        params.w = atoi(s);
        s = skip_digits(s);
        params.h = field(&mut s, b'x').unwrap_or(params.w);
        params.colours = field(&mut s, b'c').unwrap_or(3);
        params.score_offset = field(&mut s, b's').unwrap_or(2);
        if s.starts_with(b"r") {
            params.soluble = false;
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let &Params {
            w,
            h,
            colours,
            score_offset,
            soluble,
        } = params;
        let random = if full && !soluble { "r" } else { "" };
        format!("{w}x{h}c{colours}s{score_offset}{random}")
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::string("No. of colours", params.colours.to_string()),
            ConfigItem::choices(
                "Scoring system",
                &["(n-1)^2", "(n-2)^2"],
                usize::from(params.score_offset != 1),
            ),
            ConfigItem::boolean("Ensure solubility", params.soluble),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        let wrong = || GameError::new("Unexpected configuration fields");
        let [w, h, colours, scoring, soluble] = config else {
            return Err(wrong());
        };
        let number = |item: &ConfigItem| {
            Ok::<_, GameError>(atoi(item.as_str().ok_or_else(wrong)?.as_bytes()))
        };
        Ok(Params {
            w: number(w)?,
            h: number(h)?,
            colours: number(colours)?,
            score_offset: match scoring.selected() {
                Some(0) => 1,
                Some(1) => 2,
                _ => return Err(wrong()),
            },
            soluble: soluble.as_bool().ok_or_else(wrong)?,
        })
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        let &Params {
            w,
            h,
            colours,
            score_offset,
            soluble,
        } = params;
        let error = if w < 1 || h < 1 {
            "Width and height must both be positive"
        } else if w > i32::MAX / h {
            "Width times height must not be unreasonably large"
        } else if colours > MAX_COLOURS as i32 {
            "Maximum of 9 colours"
        } else if colours < if soluble { 3 } else { 2 } {
            // Said of two as well, as in C.
            "Number of colours must be at least three"
        } else if soluble && w * h <= 1 {
            "Grid area must be greater than 1"
        } else if !soluble && w * h < colours * 2 {
            // Two squares of each colour, so that it might be soluble.
            "Too many colours makes given grid size impossible"
        } else if !(1..=2).contains(&score_offset) {
            "Scoring system not recognised"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let (w, h) = (params.w as usize, params.h as usize);
        let generate = if params.soluble {
            Grid::soluble
        } else {
            Grid::random
        };
        let grid = generate(w, h, params.colours as u8, rng);
        NewDesc::new(joined(&grid.squares))
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let mut rest = desc.as_bytes();
        for left in (0..params.w * params.h).rev() {
            let number = rest;
            rest = skip_digits(rest);
            let error = if rest.len() == number.len() {
                "Not enough numbers in string"
            } else if left > 0 && !rest.starts_with(b",") {
                "Expected comma after number"
            } else if left == 0 && !rest.is_empty() {
                "Excess junk at end of string"
            } else if !(0..=params.colours).contains(&atoi(number)) {
                "Colour out of range"
            } else {
                rest = rest.strip_prefix(b",").unwrap_or(rest);
                continue;
            };
            return Err(GameError::new(error));
        }
        Ok(())
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let mut grid = Grid::empty(params.w as usize, params.h as usize);
        for (square, number) in grid.squares.iter_mut().zip(desc.split(',')) {
            *square = atoi(number.as_bytes()) as u8;
        }
        State {
            params: *params,
            grid,
            score: 0,
            complete: false,
            stuck: false,
        }
    }

    fn text_format(state: &State) -> Option<String> {
        let mut out = String::with_capacity(state.grid.squares.len() + state.grid.h);
        for row in state.grid.squares.chunks(state.grid.w) {
            out.extend(row.iter().map(|&c| match c {
                EMPTY => ' ',
                c => char::from(b'0' + c),
            }));
            out.push('\n');
        }
        Some(out)
    }

    /// Never [`Lost`](GameStatus::Lost): undo gets out of a dead end.
    fn status(state: &State) -> GameStatus {
        if state.complete {
            GameStatus::Won
        } else {
            GameStatus::Ongoing
        }
    }

    fn new_ui(_state: Option<&State>) -> Ui {
        Ui {
            selected: Vec::new(),
            x: 0,
            y: 0,
            visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
        }
    }

    fn changed_state(ui: &mut Ui, _old: &State, _new: &State) {
        ui.selected.clear();
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        let unselects = match button.kind {
            ButtonKind::Cursor(CursorKey::Select) => false,
            ButtonKind::Cursor(CursorKey::Select2) => true,
            _ => return None,
        };
        if !button.mods.is_empty() {
            return None;
        }
        let i = state.grid.index(ui.x, ui.y)?;
        if state.grid.squares[i] == EMPTY {
            None
        } else if ui.is_selected(i) {
            Some(if unselects { "Unselect" } else { "Remove" })
        } else if state.grid.is_in_group(i) {
            Some("Select")
        } else {
            // A lone square can't be selected, only the others unselected.
            (!ui.selected.is_empty()).then_some("Unselect")
        }
    }

    // C: samegame.c, interpret_move()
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
            let (w, h) = (state.params.w, state.params.h);
            return move_cursor(button, &mut ui.x, &mut ui.y, w, h, true, visible);
        }
        if !button.mods.is_empty() {
            return MoveResult::Unused;
        }
        let (x, y, unselect) = match button.kind {
            ButtonKind::Mouse(
                button @ (MouseButton::Left | MouseButton::Right),
                MouseAction::Press,
            ) => {
                ui.visible = false;
                let (x, y) = (ds.tile_at(x), ds.tile_at(y));
                (x, y, button == MouseButton::Right)
            }
            ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) => {
                ui.visible = true;
                (ui.x, ui.y, key == CursorKey::Select2)
            }
            _ => return MoveResult::Unused,
        };
        let Some(i) = state.grid.index(x, y) else {
            return MoveResult::Unused;
        };
        if state.grid.squares[i] == EMPTY {
            return MoveResult::NoEffect;
        }
        if ui.is_selected(i) {
            let squares = std::mem::take(&mut ui.selected);
            if !unselect {
                return MoveResult::Move(Move { squares });
            }
        } else {
            ui.selected = state.grid.group(i);
            if ui.selected.len() < 2 {
                ui.selected.clear();
            }
        }
        MoveResult::UiUpdate
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        for &i in &mv.squares {
            *state.grid.squares.get_mut(i)? = EMPTY;
        }
        let points = points(&state.params, mv.squares.len());
        state.score = state.score.wrapping_add(points);
        state.grid.settle();
        state.complete = state.grid.is_empty();
        let mut squares = 0..state.grid.squares.len();
        state.stuck = !squares.any(|i| state.grid.squares[i] != EMPTY && state.grid.is_in_group(i));
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        out.push('M');
        out.push_str(&joined(&mv.squares));
    }

    // C: samegame.c, execute_move()
    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        let mut rest = text.as_bytes().strip_prefix(b"M").ok_or(MoveParseError)?;
        let mut squares = Vec::new();
        while let [first, ..] = rest {
            if !first.is_ascii_digit() {
                return Err(MoveParseError);
            }
            let i = usize::try_from(atoi(rest)).map_err(|_| MoveParseError)?;
            if i >= state.grid.squares.len() {
                return Err(MoveParseError);
            }
            squares.push(i);
            rest = skip_digits(rest);
            // A comma may also end the list.
            rest = rest.strip_prefix(b",").unwrap_or(rest);
        }
        Ok(Move { squares })
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let around = 2 * (tilesize / 2) - tile_gap(tilesize);
        (tilesize * params.w + around, tilesize * params.h + around)
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState {
            started: false,
            squares: vec![None; state.grid.squares.len()],
            background: None,
            tilesize: 0,
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
    }

    // C: samegame.c, game_redraw()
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
        let &Params { w, h, .. } = &state.params;
        if !ds.started {
            draw_frame(dr, ds, w, h);
            ds.started = true;
        }

        let background = if flash_time <= 0.0 {
            Col::Background
        } else if (flash_time / FLASH_FRAME) as i32 % 2 == 0 {
            Col::Highlight
        } else {
            Col::Lowlight
        };
        let all = ds.background != Some(background);
        ds.background = Some(background);

        let grid = &state.grid;
        // The cursor hides once the game is over.
        let cursor = (ui.visible && !state.complete && !state.stuck).then_some((ui.x, ui.y));
        for x in 0..w {
            for y in 0..h {
                let i = y as usize * grid.w + x as usize;
                let colour = grid.squares[i];
                let same = |dx, dy| grid.at(x + dx, y + dy) == Some(colour);
                let (right, down) = (same(1, 0), same(0, 1));
                let square = Square {
                    colour,
                    mark: if state.stuck {
                        Mark::Stuck
                    } else if ui.is_selected(i) {
                        Mark::Selected
                    } else {
                        Mark::None
                    },
                    joins: Joins {
                        right,
                        down,
                        corner: right && down && same(1, 1),
                    },
                    cursor: cursor == Some((x, y)),
                };
                if all || ds.squares[i] != Some(square) {
                    let last = (x + 1 == w, y + 1 == h);
                    draw_square(dr, ds, (x, y), last, square, background);
                    ds.squares[i] = Some(square);
                }
            }
        }

        dr.status_bar(&status_text(state, ui));
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if (!old.complete && new.complete) || (!old.stuck && new.stuck) {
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

/// The gap between squares at a tile size.
fn tile_gap(tilesize: i32) -> i32 {
    (tilesize + 8) / 16
}

/// Numbers as descriptions and moves list them.
fn joined(numbers: &[impl std::fmt::Display]) -> String {
    let mut out = String::new();
    for (i, n) in numbers.iter().enumerate() {
        let _ = write!(out, "{}{n}", if i == 0 { "" } else { "," });
    }
    out
}

/// The score for removing a group of `size` squares.
#[doc(alias = "npoints")]
fn points(params: &Params, size: usize) -> i32 {
    let counted = (size as i32).wrapping_sub(params.score_offset).max(0);
    // Wraps, as C does in practice, only for groups of over 46,000 squares.
    counted.wrapping_mul(counted)
}

/// The status bar's text for a position and a selection.
fn status_text(state: &State, ui: &Ui) -> String {
    let score = state.score;
    if state.complete {
        format!("COMPLETE! Score: {score}")
    } else if state.stuck {
        format!("Cannot move! Score: {score}")
    } else if ui.selected.is_empty() {
        format!("Score: {score}")
    } else {
        let size = ui.selected.len();
        let points = points(&state.params, size);
        format!("Score: {score}  Selected: {size} ({points})")
    }
}

/// Draws the recess around the grid, which never changes.
fn draw_frame(dr: &mut Drawing<'_>, ds: &DrawState, w: i32, h: i32) {
    let ts = ds.tilesize;
    let after = HIGHLIGHT_WIDTH - 1 - tile_gap(ts);
    let (right, bottom) = (ds.coord(w) + after, ds.coord(h) + after);
    let left = ds.coord(0) - HIGHLIGHT_WIDTH;
    let top = left;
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

/// Draws the square at `(x, y)` and the gaps to its right and below, unless
/// it is the `last` of its row or column.
#[doc(alias = "tile_redraw")]
fn draw_square(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    last: (bool, bool),
    square: Square,
    background: Col,
) {
    let (ts, inner) = (ds.tilesize, ds.inner());
    let (left, top) = (ds.coord(x), ds.coord(y));
    // The square's own colour, the colour of its rim and, if it is another,
    // the colour of its middle.
    let colours = usize::from(square.colour)
        .checked_sub(1)
        .map(|i| SQUARE_COLOURS[i])
        .map(|own| match square.mark {
            Mark::None => (own, None),
            Mark::Selected => (Col::Selected, Some(own)),
            Mark::Stuck => (own, Some(Col::Stuck)),
        });

    // The whole area, and the part of it that the square fills.
    let length = |filled: bool| if filled { ts } else { inner };
    let (all_w, all_h) = (length(!last.0), length(!last.1));
    let Joins {
        right,
        down,
        corner,
    } = square.joins;
    let (w, h) = (length(right), length(down));
    if colours.is_none() || (w, h) != (all_w, all_h) {
        dr.rect(left, top, all_w, all_h, background);
    }
    if let Some((rim, middle)) = colours {
        dr.rect(left, top, w, h, rim);
        if let Some(middle) = middle {
            let (inset, size) = (inner / 4, inner / 2);
            dr.rect(left + inset, top + inset, size, size, middle);
        }
        let gap = tile_gap(ts);
        if right && down && !corner && gap != 0 {
            dr.rect(left + inner, top + inner, gap, gap, background);
        }
    }

    if square.cursor {
        let colour = match colours {
            None => Col::CursorEmpty,
            Some((Col::Selected, _)) => Col::CursorSelected,
            Some(_) => Col::Cursor,
        };
        let (l, t) = (left + 2, top + 2);
        let (r, b) = (l + inner - 5, t + inner - 5);
        dr.line(l, t, r, t, colour);
        dr.line(r, t, r, b, colour);
        dr.line(r, b, l, b, colour);
        dr.line(l, b, l, t, colour);
    }
    dr.update(left, top, ts, ts);
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn params(id: &str) -> Params {
        let mut p = SameGame::default_params();
        SameGame::decode_params(&mut p, id);
        p
    }

    fn game(id: &str, desc: &str) -> State {
        let p = params(id);
        assert_eq!(SameGame::validate_desc(&p, desc), Ok(()));
        SameGame::new_game(&mut GameCtx::new(), &p, desc)
    }

    fn play(state: &State, text: &str) -> State {
        let mv = SameGame::decode_move(state, text).expect("a valid move");
        SameGame::execute_move(&mut GameCtx::new(), state, &mv).expect("a legal move")
    }

    fn encode(mv: &Move) -> String {
        let mut s = String::new();
        SameGame::encode_move(mv, &mut s);
        s
    }

    fn text(state: &State) -> String {
        SameGame::text_format(state).expect("Same Game has a text format")
    }

    /// Presses a key with nothing drawn yet, so only for the keyboard.
    fn key(state: &State, ui: &mut Ui, key: CursorKey) -> MoveResult<Move> {
        let ds = SameGame::new_drawstate(state);
        SameGame::interpret_move(state, ui, &ds, 0, 0, Button::cursor(key))
    }

    #[test]
    fn params_parse_like_c() {
        for (s, canonical) in [
            ("7", "7x7c3s2"),
            ("7x4", "7x4c3s2"),
            ("7x4c5s1r", "7x4c5s1r"),
            ("7c5", "7x7c5s2"),
            ("7s1", "7x7c3s1"),
            // Fields out of order are ignored.
            ("7s1c5", "7x7c3s1"),
            ("7x4r", "7x4c3s2r"),
            ("7x4c", "7x4c0s2"),
            ("", "0x0c3s2"),
        ] {
            assert_eq!(
                SameGame::encode_params(&params(s), true),
                canonical,
                "{s:?}"
            );
        }
        assert_eq!(
            SameGame::encode_params(&params("7x4c5s1r"), false),
            "7x4c5s1"
        );
    }

    #[test]
    fn descriptions_validate_like_c() {
        let p = params("2x2");
        for (desc, err) in [
            ("1,2,3,0", None),
            ("1,2,3", Some("Expected comma after number")),
            ("1,2,3,", Some("Not enough numbers in string")),
            ("1,2 ,3,1", Some("Expected comma after number")),
            ("1,-2,3,1", Some("Not enough numbers in string")),
            ("1,2,3,1,", Some("Excess junk at end of string")),
            ("1,2,4,1", Some("Colour out of range")),
        ] {
            assert_eq!(
                SameGame::validate_desc(&p, desc).err().map(|e| e.0),
                err.map(Into::into),
                "{desc:?}"
            );
        }
    }

    #[test]
    fn squares_fall_and_columns_close_up() {
        let state = game("4x3", "1,2,3,1,2,2,3,1,1,2,3,2");
        // The second column goes, and part of the first.
        let state = play(&state, "M1,4,5,9");
        assert_eq!(text(&state), " 31 \n131 \n132 \n");
        assert_eq!(state.score, 4);
    }

    #[test]
    fn clearing_the_grid_wins() {
        let start = game("3x1", "1,1,2");
        let mut ui = SameGame::new_ui(None);
        let stuck = play(&start, "M0,1");
        assert_eq!(SameGame::status(&stuck), GameStatus::Ongoing);
        assert_eq!(status_text(&stuck, &ui), "Cannot move! Score: 0");
        assert!(SameGame::flash_length(&start, &stuck, 1, &mut ui) > 0.0);

        let start = game("3x1s1", "1,1,1");
        let won = play(&start, "M0,1,2");
        assert_eq!(SameGame::status(&won), GameStatus::Won);
        assert_eq!(status_text(&won, &ui), "COMPLETE! Score: 4");
        assert!(SameGame::flash_length(&start, &won, 1, &mut ui) > 0.0);
        assert!(SameGame::flash_length(&won, &start, -1, &mut ui) <= 0.0);
    }

    #[test]
    fn selecting_twice_removes_a_group() {
        let state = game("3x2", "1,1,2,3,1,2");
        let mut ui = SameGame::new_ui(None);
        assert_eq!(
            key(&state, &mut ui, CursorKey::Select),
            MoveResult::UiUpdate
        );
        assert_eq!(ui.selected, [0, 1, 4]);
        assert_eq!(status_text(&state, &ui), "Score: 0  Selected: 3 (1)");
        // Space unselects.
        assert_eq!(
            key(&state, &mut ui, CursorKey::Select2),
            MoveResult::UiUpdate
        );
        assert_eq!(ui.selected, []);
        key(&state, &mut ui, CursorKey::Select);
        let MoveResult::Move(mv) = key(&state, &mut ui, CursorKey::Select) else {
            panic!("a move");
        };
        assert_eq!(encode(&mv), "M0,1,4");
        assert_eq!(ui.selected, []);
    }

    #[test]
    fn a_lone_square_only_unselects() {
        let state = game("3x1", "1,1,2");
        let mut ui = SameGame::new_ui(None);
        let select = Button::cursor(CursorKey::Select);
        key(&state, &mut ui, CursorKey::Select);
        key(&state, &mut ui, CursorKey::Left);
        assert_eq!((ui.x, ui.y), (2, 0), "the cursor wraps around");
        assert_eq!(
            SameGame::current_key_label(&ui, &state, select),
            Some("Unselect")
        );
        assert_eq!(
            key(&state, &mut ui, CursorKey::Select),
            MoveResult::UiUpdate
        );
        assert_eq!(ui.selected, []);
        assert_eq!(SameGame::current_key_label(&ui, &state, select), None);
    }

    #[test]
    fn moves_decode_like_c() {
        let state = game("2x2", "1,1,2,2");
        for (text, canonical) in [
            ("M0,1", Some("M0,1")),
            ("M1,0,1,", Some("M1,0,1")),
            ("M", Some("M")),
            ("M007", None),
            ("M03", Some("M3")),
            ("M4", None),
            ("M-1", None),
            ("M0,,1", None),
            ("M0 ,1", None),
            ("M,", None),
            ("", None),
            ("x", None),
        ] {
            let decoded = SameGame::decode_move(&state, text).ok();
            assert_eq!(
                decoded.as_ref().map(encode).as_deref(),
                canonical,
                "{text:?}"
            );
        }
    }

    /// Every domino the generator inserts is a group of its own, and
    /// removing it gives the grid before back. C asserts the same.
    #[test]
    fn inserted_dominoes_can_be_removed() {
        for (w, h, colours) in [(5, 5, 3), (7, 4, 3), (1, 9, 4), (8, 1, 3), (6, 6, 9)] {
            for seed in 0..20 {
                let rng = &mut RandomState::new(format!("{w}x{h} {seed}").as_bytes());
                let mut grid = Grid::seed(w, h, colours, rng);
                while let Some(grown) = grid.grown(colours, rng) {
                    let undone = (0..w * h).any(|i| {
                        let group = grown.group(i);
                        let mut before = grown.clone();
                        for &i in &group {
                            before.squares[i] = EMPTY;
                        }
                        before.settle();
                        grown.squares[i] != EMPTY && group.len() == 2 && before == grid
                    });
                    assert!(undone, "{grid:?} -> {grown:?}");
                    grid = grown;
                }
            }
        }
    }

    proptest! {
        /// Untrusted text never panics, nor does drawing what it did.
        #[test]
        fn untrusted_text_never_panics(
            desc in "[0-3](,[0-3]){5}|[0-9,]{0,14}|\\PC{0,9}",
            moves in prop::collection::vec("M([0-6],){0,6}|M[0-9,]{0,14}|\\PC{0,8}", 0..8),
            flash in 0.0..1.0_f32,
        ) {
            let p = params("3x2");
            let valid = SameGame::validate_desc(&p, &desc).is_ok();
            let desc = if valid { desc.as_str() } else { "1,1,2,2,3,3" };
            let mut state = SameGame::new_game(&mut GameCtx::new(), &p, desc);
            let mut ui = SameGame::new_ui(None);
            let mut ds = SameGame::new_drawstate(&state);
            SameGame::set_size(&mut ds, &p, 32);
            for text in moves {
                key(&state, &mut ui, CursorKey::Select);
                let Ok(mv) = SameGame::decode_move(&state, &text) else { continue };
                prop_assert_eq!(SameGame::decode_move(&state, &encode(&mv)), Ok(mv.clone()));
                let next = SameGame::execute_move(&mut GameCtx::new(), &state, &mv);
                let next = next.expect("decoded moves are legal");
                SameGame::changed_state(&mut ui, &state, &next);
                let mut api = puzzles_core::drawing::NullDrawing;
                let mut dr = Drawing::new(&mut api);
                SameGame::redraw(&mut dr, &mut ds, None, &next, 1, &ui, 0.0, flash);
                state = next;
            }
        }
    }
}
