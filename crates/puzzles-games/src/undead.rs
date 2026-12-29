//! Port of third_party/puzzles-c/undead.c (upstream 616da16).
//!
//! Undead: put a ghost, a vampire or a zombie in each square of a maze that has no
//! mirror. The numbers around the maze say how many monsters are seen from there,
//! along a path that turns at mirrors: ghosts only show in a mirror, vampires only
//! if there is no mirror before them, and zombies always. How many there are of
//! each is above the maze.
//!
//! Click a square and type G, V or Z (or 1, 2 or 3), or click a monster above the
//! maze. E, 0 and Backspace clear it. With a right click the same keys make pencil
//! marks, and M puts all of them in every empty square. A click on a number around
//! the maze marks it as done. A shows letters instead of pictures, and C, or a
//! right click above the maze, changes what the numbers there count. With the
//! keyboard, Enter changes between monsters and pencil marks, and Space clears.
//!
//! Known C behaviour kept as is:
//! * a solved game stays solved, also when its monsters change. One filled in by
//!   Solve isn't solved, until a move after that leaves it right;
//! * a puzzle whose numbers are wrong only on paths without monsters is still
//!   solved by Solve, if no guesses are needed;
//! * Solve tries all monsters of a path, and at the end those of the whole maze,
//!   which can take for ever in a typed-in puzzle with few mirrors.
//!
//! Different from C:
//! * paths with as many monsters stay in order when they are sorted. C uses
//!   `qsort`, which orders them differently on each system, so there a seed gives
//!   different puzzles too. The port makes those of systems with glibc;
//! * above 64 pixels a tile, the grid's lines and the outlines of monsters are
//!   wider than one pixel;
//! * the outlines, eyes and hair of monsters have colours of their own (see
//!   [`Col`]).

mod drawing;
mod generator;
mod maze;
mod solver;

use std::fmt::Write as _;
use std::rc::Rc;

use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::Drawing;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, KeyLabel, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::{border_position, env_bool};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

pub use drawing::DrawState;
use maze::{Maze, Size, Square};
pub use maze::{Mirror, Monster, Monsters};

const PREFERRED_TILE_SIZE: i32 = 64;
/// In seconds.
const FLASH_TIME: f32 = 0.7;
const BACKSPACE: char = '\u{8}';

puzzles_core::palette! {
    /// Undead's colours.
    pub enum Col {
        Background => Role(Background),
        /// The grid's lines.
        Grid => Role(Grid),
        /// Mirrors, numbers and letters.
        Text => Role(Clue),
        /// Numbers that can't be right.
        Error => Role(Error),
        /// The selected square.
        Highlight => Specific("highlight"),
        /// Mirrors, numbers and the outlines of monsters in some frames of the
        /// flash.
        Flash => Role(Flash),
        Ghost => Specific("ghost"),
        Zombie => Specific("zombie"),
        Vampire => Specific("vampire"),
        /// Numbers marked as done, and those of monsters that are all there.
        Done => Specific("done"),
        /// The outlines of monsters. C draws them in `COL_TEXT`.
        Outline => Specific("outline"),
        /// The eyes and teeth of monsters. C draws them in `COL_BACKGROUND`.
        Eye => Specific("eye"),
        /// The hair of vampires. C draws it in `COL_TEXT`.
        Hair => Specific("hair"),
    }
}

/// How hard a puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Difficulty {
    /// Going through the paths three times is enough.
    Easy,
    /// It takes more, or leaves up to three squares to try.
    Normal,
    /// It leaves at least four squares to try.
    Tricky,
}

impl Difficulty {
    const ALL: [Self; 3] = [Self::Easy, Self::Normal, Self::Tricky];
    #[doc(alias = "undead_diffnames")]
    const NAMES: &'static [&'static str] = &["Easy", "Normal", "Tricky"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The letter in parameter strings.
    #[doc(alias = "undead_diffchars")]
    const fn letter(self) -> char {
        match self {
            Self::Easy => 'e',
            Self::Normal => 'n',
            Self::Tricky => 't',
        }
    }
}

/// The size of the maze, and how hard the puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Columns, at least 3.
    pub w: i32,
    /// Rows, at least 3. There are at most 54 squares.
    pub h: i32,
    /// How much work the solver needs.
    #[doc(alias = "diff")]
    pub difficulty: Difficulty,
}

impl Params {
    /// The size of the maze, for valid parameters.
    const fn size(self) -> Size {
        Size {
            w: self.w as usize,
            h: self.h as usize,
        }
    }
}

/// A step of a move. Squares are given by their number among those without a
/// mirror, row by row from 0.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    /// The move is from the solver (`S`).
    Solve,
    /// Puts a monster in a square, such as `G5`, `V5` or `Z5`.
    Place(Monster, i32),
    /// Adds a pencil mark to a square or takes it away, such as `g5`, `v5` or
    /// `z5`.
    Pencil(Monster, i32),
    /// Clears a square and its pencil marks, such as `E5`.
    Clear(i32),
    /// Marks a number around the maze as done, or not, such as `D0,1`. Column and
    /// row count from 1 inside the maze.
    Done(i32, i32),
    /// Puts all pencil marks in every empty square (`M`).
    PencilAll,
}

/// A move: steps separated by semicolons.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move(pub Vec<Step>);

/// What the player can't change.
#[derive(Debug)]
struct Puzzle {
    maze: Maze,
    /// The rooms whose monster is part of the puzzle. Generated ones have none.
    fixed: Vec<bool>,
}

/// What can't be right.
#[derive(Clone, Debug)]
struct Errors {
    /// Per square of the maze: those on a wrong path, or with a monster there are
    /// too many of.
    #[doc(alias = "cell_errors")]
    squares: Vec<bool>,
    /// Per number around the maze.
    #[doc(alias = "hint_errors")]
    clues: Vec<bool>,
    #[doc(alias = "count_errors")]
    counts: [bool; 3],
}

/// The monsters and pencil marks.
#[derive(Clone, Debug)]
pub struct State {
    puzzle: Rc<Puzzle>,
    /// Per room.
    #[doc(alias = "guess")]
    monsters: Vec<Option<Monster>>,
    /// Per room.
    pencils: Vec<Monsters>,
    errors: Errors,
    /// The numbers around the maze that the player marked as done.
    #[doc(alias = "hints_done")]
    done: Vec<bool>,
    solved: bool,
    cheated: bool,
}

/// What the numbers above the maze count.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum CountStyle {
    /// How many monsters there are.
    #[default]
    Total,
    /// How many are missing.
    Remaining,
    /// How many are in the maze already, and how many there are.
    PlacedOfTotal,
}

impl CountStyle {
    const ALL: [Self; 3] = [Self::Total, Self::Remaining, Self::PlacedOfTotal];

    const fn next(self) -> Self {
        match self {
            Self::Total => Self::Remaining,
            Self::Remaining => Self::PlacedOfTotal,
            Self::PlacedOfTotal => Self::Total,
        }
    }
}

/// The selected square.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Highlight {
    /// Column and row. It stays when the highlight is hidden.
    #[doc(alias("hx", "hy"))]
    square: Option<(i32, i32)>,
    #[doc(alias = "hshow")]
    is_visible: bool,
    /// Whether keys make pencil marks.
    #[doc(alias = "hpencil")]
    is_pencil: bool,
}

/// The selected square, and the preferences.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    highlight: Highlight,
    /// Whether the keyboard moved the highlight, which then stays after a move.
    #[doc(alias = "hcursor")]
    is_cursor: bool,
    /// Whether monsters are letters instead of pictures.
    #[doc(alias = "ascii")]
    has_letters: bool,
    /// Whether a square selected with the mouse stays so after a pencil mark.
    #[doc(alias = "pencil_keep_highlight")]
    keeps_pencil_highlight: bool,
    count_style: CountStyle,
}

/// The Undead puzzle.
#[derive(Clone, Copy, Debug)]
pub struct Undead;

/// What a key or a click on a monster above the maze does to the selected square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Choice {
    Monster(Monster),
    Clear,
}

impl Game for Undead {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Undead";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            w: 4,
            h: 4,
            difficulty: Difficulty::Normal,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (size, difficulties) in [
            (4, &Difficulty::ALL[..]),
            (5, &Difficulty::ALL),
            (7, &[Difficulty::Easy, Difficulty::Normal]),
        ] {
            for &difficulty in difficulties {
                menu.add_preset(
                    format!("{size}x{size} {}", difficulty.name()),
                    Params {
                        w: size,
                        h: size,
                        difficulty,
                    },
                );
            }
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        let s = s.as_bytes();
        params.w = atoi(s);
        params.h = params.w;
        let mut rest = skip_digits(s);
        if let Some(h) = rest.strip_prefix(b"x") {
            params.h = atoi(h);
            rest = skip_digits(h);
        }
        params.difficulty = Difficulty::Normal;
        if let [b'd', letter, ..] = *rest {
            let mut all = Difficulty::ALL.into_iter();
            if let Some(difficulty) = all.find(|d| d.letter() == char::from(letter)) {
                params.difficulty = difficulty;
            }
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = format!("{}x{}", params.w, params.h);
        if full {
            s.push('d');
            s.push(params.difficulty.letter());
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::choices("Difficulty", Difficulty::NAMES, params.difficulty as usize),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        if let [w, h, difficulty] = config
            && let (Some(w), Some(h)) = (w.as_str(), h.as_str())
            && let Some(&difficulty) = difficulty.selected().and_then(|i| Difficulty::ALL.get(i))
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
        let &Params { w, h, .. } = params;
        Err(GameError::new(if w < 3 {
            "Width must be at least 3"
        } else if h < 3 {
            "Height must be at least 3"
        } else if w > 54 / h {
            "Grid is too big"
        } else {
            return Ok(());
        }))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let maze = generator::generate(params.size(), params.difficulty, rng);
        NewDesc::new(encode_maze(&maze))
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        validate_desc(params.size(), desc.as_bytes()).map_err(GameError::new)
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let size = params.size();
        let (maze, monsters) = decode_maze(size, desc.as_bytes());
        State {
            errors: Errors {
                squares: vec![false; size.area()],
                clues: vec![false; size.clues()],
                counts: [false; 3],
            },
            done: vec![false; size.clues()],
            pencils: vec![Monsters::empty(); maze.rooms],
            puzzle: Rc::new(Puzzle {
                maze,
                fixed: monsters.iter().map(Option::is_some).collect(),
            }),
            monsters,
            solved: false,
            cheated: false,
        }
    }

    fn solve(original: &State, _current: &State, _aux: Option<&str>) -> Result<Move, GameError> {
        let maze = &original.puzzle.maze;
        let candidates = original.monsters.iter();
        let mut candidates = candidates
            .map(|monster| monster.map_or(Monsters::all(), Monsters::from))
            .collect();
        let deduced = solver::deduce(maze, &mut candidates);
        if deduced.is_impossible {
            return Err(GameError::new("Puzzle is inconsistent"));
        }
        let solution = if deduced.is_solved {
            candidates.iter().map(|set| set.only()).collect()
        } else {
            solver::try_all(maze, &candidates)
        };
        let Some(solution) = solution else {
            return Err(GameError::new("Puzzle is unsolvable"));
        };
        let places = solution.into_iter().zip(0..);
        let places = places.map(|(monster, room)| Step::Place(monster, room));
        Ok(Move([Step::Solve].into_iter().chain(places).collect()))
    }

    fn text_format(state: &State) -> Option<String> {
        Some(format_state(state))
    }

    fn status(state: &State) -> GameStatus {
        if state.solved {
            GameStatus::Won
        } else {
            GameStatus::Ongoing
        }
    }

    fn new_ui(_state: Option<&State>) -> Ui {
        let has_cursor = env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false);
        Ui {
            highlight: Highlight {
                square: has_cursor.then_some((0, 0)),
                is_visible: has_cursor,
                is_pencil: false,
            },
            is_cursor: has_cursor,
            has_letters: false,
            keeps_pencil_highlight: false,
            count_style: CountStyle::Total,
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
                name: "Monster representation",
                keyword: Some("monsters"),
                value: ConfigValue::Choices {
                    names: &["Pictures", "Letters"],
                    keywords: Some(&["pictures", "letters"]),
                    selected: usize::from(ui.has_letters),
                },
            },
            ConfigItem {
                name: "Monster count display",
                keyword: Some("count-style"),
                value: ConfigValue::Choices {
                    names: &["Total", "Remaining", "Placed/Total"],
                    keywords: Some(&["total", "remaining", "placed-total"]),
                    selected: ui.count_style as usize,
                },
            },
        ]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        if let [keep, monsters, style] = config {
            if let Some(keep) = keep.as_bool() {
                ui.keeps_pencil_highlight = keep;
            }
            if let Some(selected) = monsters.selected() {
                ui.has_letters = selected == 1;
            }
            if let Some(&style) = style.selected().and_then(|i| CountStyle::ALL.get(i)) {
                ui.count_style = style;
            }
        }
    }

    fn request_keys(_params: &Params) -> Vec<KeyLabel> {
        let label = |label: Option<&'static str>, key| KeyLabel {
            label: label.map(Into::into),
            button: Button::key(key),
        };
        vec![
            label(Some("Ghost"), 'G'),
            label(Some("Vampire"), 'V'),
            label(Some("Zombie"), 'Z'),
            label(None, BACKSPACE),
        ]
    }

    fn changed_state(ui: &mut Ui, _old: &State, new: &State) {
        // The selected square may just have got a monster, by an undo.
        if ui.highlight.is_visible
            && ui.highlight.is_pencil
            && !ui.is_cursor
            && ui
                .highlight
                .square
                .is_some_and(|at| new.monster_at(at).is_some())
        {
            ui.highlight.is_visible = false;
        }
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        if !button.mods.is_empty() {
            return None;
        }
        match button.kind {
            ButtonKind::Cursor(CursorKey::Select) if ui.highlight.is_visible => {
                Some(if ui.highlight.is_pencil {
                    "Ink"
                } else {
                    "Pencil"
                })
            }
            ButtonKind::Cursor(CursorKey::Select2) => {
                state.free_room(ui.highlight.square?).map(|_| "Clear")
            }
            _ => None,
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
        if !button.mods.is_empty() {
            return MoveResult::Unused;
        }
        let mouse = match button.kind {
            ButtonKind::Mouse(mouse, MouseAction::Press) => Some(mouse),
            _ => None,
        };
        let one = |step| MoveResult::Move(Move(vec![step]));
        match button.kind {
            ButtonKind::Key('a' | 'A') => {
                ui.has_letters = !ui.has_letters;
                return MoveResult::UiUpdate;
            }
            ButtonKind::Key('m' | 'M') => return one(Step::PencilAll),
            ButtonKind::Key('c' | 'C') => {
                ui.count_style = ui.count_style.next();
                return MoveResult::UiUpdate;
            }
            _ if mouse == Some(MouseButton::Right) && y < ds.counts_bottom() => {
                ui.count_style = ui.count_style.next();
                return MoveResult::UiUpdate;
            }
            _ => {}
        }

        let clicked = ds
            .count_at(x, y)
            .filter(|_| mouse == Some(MouseButton::Left));
        let choice = match button.kind {
            ButtonKind::Key('g' | 'G' | '1') => Some(Choice::Monster(Monster::Ghost)),
            ButtonKind::Key('v' | 'V' | '2') => Some(Choice::Monster(Monster::Vampire)),
            ButtonKind::Key('z' | 'Z' | '3') => Some(Choice::Monster(Monster::Zombie)),
            ButtonKind::Key('e' | 'E' | '0' | BACKSPACE)
            | ButtonKind::Cursor(CursorKey::Select2) => Some(Choice::Clear),
            _ => clicked.map(Choice::Monster),
        };
        if let Some(choice) = choice
            && ui.highlight.is_visible
            && let Some(room) = ui.highlight.square.and_then(|at| state.free_room(at))
        {
            return ui.choose(state, room, choice, clicked.is_some());
        }

        match button.kind {
            ButtonKind::Cursor(CursorKey::Select | CursorKey::Select2) => {
                if button.kind == ButtonKind::Cursor(CursorKey::Select) && ui.highlight.is_visible {
                    ui.highlight.is_pencil = !ui.highlight.is_pencil;
                    ui.is_cursor = true;
                    return MoveResult::UiUpdate;
                }
                MoveResult::Unused
            }
            ButtonKind::Cursor(key) => {
                ui.move_cursor(state.puzzle.maze.size, key);
                MoveResult::UiUpdate
            }
            ButtonKind::Mouse(MouseButton::Left, MouseAction::Press) => {
                let at = ds.square_at(x, y);
                if state.square_at(at).is_some() {
                    return ui.select(state, at, false);
                }
                let (x, y) = (at.0 + 1, at.1 + 1);
                if state.clue_at(x, y).is_some() {
                    return one(Step::Done(x, y));
                }
                ui.highlight.is_visible = false;
                MoveResult::UiUpdate
            }
            ButtonKind::Mouse(MouseButton::Right, MouseAction::Press) => {
                ui.select(state, ds.square_at(x, y), true)
            }
            _ => MoveResult::Unused,
        }
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        let room = |room: i32| {
            let room = usize::try_from(room).ok()?;
            (room < from.monsters.len()).then_some(room)
        };
        let mut is_from_solver = false;
        for step in &mv.0 {
            match *step {
                Step::Solve => is_from_solver = true,
                Step::Place(monster, at) => state.monsters[room(at)?] = Some(monster),
                Step::Pencil(monster, at) => state.pencils[room(at)?].toggle(monster.into()),
                Step::Clear(at) => {
                    let room = room(at)?;
                    state.monsters[room] = None;
                    state.pencils[room] = Monsters::empty();
                }
                Step::Done(x, y) => {
                    let clue = state.clue_at(x, y)?;
                    state.done[clue] = !state.done[clue];
                }
                Step::PencilAll => {
                    for (monster, pencils) in state.monsters.iter().zip(&mut state.pencils) {
                        if monster.is_none() {
                            *pencils = Monsters::all();
                        }
                    }
                }
            }
        }
        let is_right = state.find_errors() && state.monsters.iter().all(Option::is_some);
        state.solved |= is_right && !is_from_solver;
        state.cheated |= is_from_solver;
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        for (i, step) in mv.0.iter().enumerate() {
            if i > 0 {
                out.push(';');
            }
            let _ = match *step {
                Step::Solve => write!(out, "S"),
                Step::Place(monster, room) => write!(out, "{}{room}", monster.letter()),
                Step::Pencil(monster, room) => {
                    write!(out, "{}{room}", monster.letter().to_ascii_lowercase())
                }
                Step::Clear(room) => write!(out, "E{room}"),
                Step::Done(x, y) => write!(out, "D{x},{y}"),
                Step::PencilAll => write!(out, "M"),
            };
        }
    }

    fn decode_move(_state: &State, text: &str) -> Result<Move, MoveParseError> {
        let mut steps = Vec::new();
        let mut rest = text.as_bytes();
        while !rest.is_empty() {
            let step;
            (step, rest) = scan_step(rest).ok_or(MoveParseError)?;
            steps.push(step);
            rest = rest.strip_prefix(b";").unwrap_or(rest);
        }
        Ok(Move(steps))
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let pixels = |tiles: i32| {
            tiles
                .saturating_mul(tilesize)
                .saturating_add(drawing::margin(tilesize).saturating_mul(2))
        };
        (
            pixels(params.w.saturating_add(2)),
            pixels(params.h.saturating_add(3)),
        )
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(state.puzzle.maze.size)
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
        let is_flash = (flash_time * 5.0 / FLASH_TIME) as i32 % 2 != 0;
        drawing::redraw(dr, ds, state, ui, is_flash);
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if !old.solved && new.solved && !old.cheated && !new.cheated {
            FLASH_TIME
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        let square = ui.highlight.square.filter(|_| ui.highlight.is_visible);
        square.map(|at| ds.square_rect(at))
    }
}

impl Ui {
    /// What a choice does to the selected square, which isn't fixed. A click on
    /// the monster that is there clears it.
    fn choose(
        &mut self,
        state: &State,
        room: usize,
        choice: Choice,
        is_click: bool,
    ) -> MoveResult<Move> {
        let (monster, pencils) = (state.monsters[room], state.pencils[room]);
        let nothing = if self.is_cursor {
            MoveResult::Unused
        } else {
            MoveResult::UiUpdate
        };
        let number = room as i32;
        let step = if self.highlight.is_pencil {
            let step = match choice {
                Choice::Clear if pencils.is_empty() => return nothing,
                Choice::Clear => Step::Clear(number),
                Choice::Monster(monster) => Step::Pencil(monster, number),
            };
            if !self.is_cursor && !self.keeps_pencil_highlight {
                self.highlight.is_pencil = false;
                self.highlight.is_visible = false;
            }
            step
        } else {
            self.highlight.is_visible = self.is_cursor;
            match choice {
                Choice::Monster(new) if monster != Some(new) => Step::Place(new, number),
                Choice::Monster(_) if !is_click => return nothing,
                Choice::Clear if monster.is_none() && pencils.is_empty() => return nothing,
                _ => Step::Clear(number),
            }
        };
        MoveResult::Move(Move(vec![step]))
    }

    fn move_cursor(&mut self, size: Size, key: CursorKey) {
        let square = self.highlight.square.map_or((0, 0), |(x, y)| match key {
            CursorKey::Up => (x, (y - 1).max(0)),
            CursorKey::Down => (x, (y + 1).min(size.h as i32 - 1)),
            CursorKey::Left => ((x - 1).max(0), y),
            CursorKey::Right => ((x + 1).min(size.w as i32 - 1), y),
            CursorKey::Select | CursorKey::Select2 => (x, y),
        });
        self.highlight.square = Some(square);
        self.highlight.is_visible = true;
        self.is_cursor = true;
    }

    /// Selects a clicked square for a monster or for pencil marks, which go only
    /// in empty ones. Another click on it hides the highlight.
    fn select(&mut self, state: &State, at: (i32, i32), is_pencil: bool) -> MoveResult<Move> {
        let Some(room) = state.free_room(at) else {
            return MoveResult::Unused;
        };
        let old = self.highlight;
        let is_filled = state.monsters[room].is_some();
        // A right click on a filled square also hides an ordinary highlight.
        let is_same = old.is_visible
            && old.square == Some(at)
            && (old.is_pencil == is_pencil || is_pencil && is_filled);
        if is_same {
            self.highlight = Highlight::default();
        } else if is_pencil && is_filled {
            return MoveResult::Unused;
        } else {
            self.highlight = Highlight {
                square: Some(at),
                is_visible: true,
                is_pencil,
            };
        }
        self.is_cursor = false;
        MoveResult::UiUpdate
    }
}

impl State {
    fn square_at(&self, (x, y): (i32, i32)) -> Option<Square> {
        let maze = &self.puzzle.maze;
        let (x, y) = (usize::try_from(x).ok()?, usize::try_from(y).ok()?);
        (x < maze.size.w && y < maze.size.h).then(|| maze.squares[y * maze.size.w + x])
    }

    fn monster_at(&self, at: (i32, i32)) -> Option<Monster> {
        match self.square_at(at)? {
            Square::Room(room) => self.monsters[room],
            Square::Mirror(_) => None,
        }
    }

    /// The room on a square, if the player can change it.
    fn free_room(&self, at: (i32, i32)) -> Option<usize> {
        match self.square_at(at)? {
            Square::Room(room) if !self.puzzle.fixed[room] => Some(room),
            _ => None,
        }
    }

    /// The number around the maze at a column and row that count from 1 inside it.
    #[doc(alias("is_clue", "clue_index"))]
    fn clue_at(&self, x: i32, y: i32) -> Option<usize> {
        let Size { w, h } = self.puzzle.maze.size;
        let at = (x.checked_sub(1)?, y.checked_sub(1)?);
        border_position(w as i32, h as i32, at).map(|position| position as usize)
    }

    /// How many of each monster are in the maze.
    fn placed(&self) -> [i32; 3] {
        let mut placed = [0; 3];
        for &monster in self.monsters.iter().flatten() {
            placed[monster as usize] += 1;
        }
        placed
    }

    /// Finds what can't be right, whatever goes in the empty squares. Returns
    /// whether there is nothing.
    #[doc(alias("check_numbers_draw", "check_path_solution"))]
    fn find_errors(&mut self) -> bool {
        let maze = &self.puzzle.maze;
        let monsters = &self.monsters;
        let is_full = monsters.iter().all(Option::is_some);
        let placed = self.placed();
        let counts = Monster::ALL.map(|monster| {
            let (placed, total) = (placed[monster as usize], maze.counts[monster as usize]);
            placed > total || is_full && placed != total
        });
        let mut squares = vec![false; maze.squares.len()];
        for (room, square) in maze.room_squares() {
            squares[square] = monsters[room].is_some_and(|monster| counts[monster as usize]);
        }
        let mut clues = vec![false; maze.size.clues()];
        for path in &maze.paths {
            let open = path.count_rooms(|room| monsters[room].is_none());
            let seen = path.count(|room| monsters[room]);
            for ((end, sightings), seen) in path.ends.into_iter().zip(path.sightings).zip(seen) {
                if seen > sightings || seen + open < sightings {
                    clues[end] = true;
                    for &square in &path.squares {
                        squares[square] = true;
                    }
                }
            }
        }
        let is_right = !counts.contains(&true) && !clues.contains(&true);
        self.errors = Errors {
            squares,
            clues,
            counts,
        };
        is_right
    }
}

/// Writes the number of each monster, the squares (`L` and `R` for mirrors, `a` to
/// `z` for 1 to 26 rooms), and the numbers around the maze.
fn encode_maze(maze: &Maze) -> String {
    let mut out = String::new();
    for count in maze.counts {
        let _ = write!(out, "{count},");
    }
    let is_room = |square: &Square| matches!(square, Square::Room(_));
    for run in maze.squares.chunk_by(|a, b| is_room(a) && is_room(b)) {
        match run[0] {
            Square::Mirror(Mirror::Falling) => out.push('L'),
            Square::Mirror(Mirror::Rising) => out.push('R'),
            Square::Room(_) => {
                let letter = |part: &[Square]| char::from(b'a' - 1 + part.len() as u8);
                out.extend(run.chunks(26).map(letter));
            }
        }
    }
    for clue in maze.clues() {
        let _ = write!(out, ",{clue}");
    }
    out
}

fn validate_desc(size: Size, desc: &[u8]) -> Result<(), &'static str> {
    let mut rest = desc;
    let mut count = 0_i32;
    for _ in 0..3 {
        if rest.is_empty() {
            return Err("Faulty game description");
        }
        let number = atoi(rest);
        rest = skip_digits(rest)
            .strip_prefix(b",")
            .ok_or("Invalid character in number list")?;
        count = count.wrapping_add(number);
    }

    let (mut area, mut rooms) = (0, 0_usize);
    while let [c, after @ ..] = rest
        && *c != b','
    {
        let run = match c {
            b'a'..=b'z' => usize::from(c - b'a') + 1,
            b'G' | b'V' | b'Z' => 1,
            b'L' | b'R' => 0,
            _ => return Err("Invalid character in grid specification"),
        };
        rooms += run;
        area += run.max(1);
        rest = after;
    }
    if area < size.area() {
        return Err("Not enough data to fill grid");
    } else if area > size.area() {
        return Err("Too much data to fill grid");
    } else if i32::try_from(rooms) != Ok(count) {
        return Err("Monster numbers do not match grid spaces");
    }

    for _ in 0..size.clues() {
        if rest.is_empty() {
            return Err("Not enough numbers given after grid specification");
        }
        let number = rest.strip_prefix(b",");
        rest = skip_digits(number.ok_or("Invalid character in number list")?);
    }
    if rest.is_empty() {
        Ok(())
    } else {
        Err("Unexpected additional data at end of game description")
    }
}

/// Reads a description that has passed [`validate_desc`]: the maze, and per room
/// the monster that is part of the puzzle, if any.
fn decode_maze(size: Size, desc: &[u8]) -> (Maze, Vec<Option<Monster>>) {
    let mut fields = desc.split(|&c| c == b',');
    let mut counts = [0; 3];
    for (count, field) in counts.iter_mut().zip(&mut fields) {
        *count = atoi(field);
    }
    let mut mirrors = Vec::with_capacity(size.area());
    let mut monsters = Vec::new();
    for &c in fields.next().unwrap_or_default() {
        let (mirror, monster, run) = match c {
            b'L' => (Some(Mirror::Falling), None, 1),
            b'R' => (Some(Mirror::Rising), None, 1),
            b'G' => (None, Some(Monster::Ghost), 1),
            b'V' => (None, Some(Monster::Vampire), 1),
            b'Z' => (None, Some(Monster::Zombie), 1),
            _ => (None, None, usize::from(c.saturating_sub(b'a')) + 1),
        };
        mirrors.resize(mirrors.len() + run, mirror);
        if mirror.is_none() {
            monsters.resize(monsters.len() + run, monster);
        }
    }
    let mut maze = Maze::new(size, &mirrors);
    maze.counts = counts;
    let clues: Vec<i32> = fields.map(atoi).collect();
    for path in &mut maze.paths {
        path.sightings = path.ends.map(|end| clues.get(end).copied().unwrap_or(0));
    }
    (maze, monsters)
}

/// Reads one step of a move and returns what follows.
fn scan_step(text: &[u8]) -> Option<(Step, &[u8])> {
    let (&kind, rest) = text.split_first()?;
    match kind {
        b'S' => return Some((Step::Solve, rest)),
        b'M' => return Some((Step::PencilAll, rest)),
        _ => {}
    }
    let (number, rest) = scan_int(rest)?;
    let step = match kind {
        b'G' => Step::Place(Monster::Ghost, number),
        b'V' => Step::Place(Monster::Vampire, number),
        b'Z' => Step::Place(Monster::Zombie, number),
        b'g' => Step::Pencil(Monster::Ghost, number),
        b'v' => Step::Pencil(Monster::Vampire, number),
        b'z' => Step::Pencil(Monster::Zombie, number),
        b'E' => Step::Clear(number),
        b'D' => {
            let (y, rest) = scan_int(rest.strip_prefix(b",")?)?;
            return Some((Step::Done(number, y), rest));
        }
        _ => return None,
    };
    Some((step, rest))
}

/// Draws the maze and the numbers with characters.
#[doc(alias = "game_text_format")]
fn format_state(state: &State) -> String {
    let maze = &state.puzzle.maze;
    let [ghosts, vampires, zombies] = maze.counts;
    let mut out = format!("G: {ghosts} V: {vampires} Z: {zombies}\n\n");
    let (w, h) = (maze.size.w as i32, maze.size.h as i32);
    let clues = maze.clues();
    for y in -1..=h {
        for x in -1..=w {
            if let Some(clue) = border_position(w, h, (x, y)) {
                let _ = write!(out, "{:2}", clues[clue as usize]);
                continue;
            }
            out.push(' ');
            out.push(match state.square_at((x, y)) {
                None => ' ',
                Some(Square::Mirror(Mirror::Falling)) => '\\',
                Some(Square::Mirror(Mirror::Rising)) => '/',
                Some(Square::Room(room)) => state.monsters[room].map_or('.', Monster::letter),
            });
        }
        out.push('\n');
    }
    out
}
