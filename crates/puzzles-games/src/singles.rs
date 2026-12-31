//! Port of third_party/puzzles-c/singles.c (upstream 616da16).
//!
//! Singles (Nikoli's Hitori): blacken squares so that no number is twice among the white
//! ones of a row or column. No two black squares touch, and the white ones stay
//! connected. A left click blackens a square, and a right click circles one that is
//! surely white. Either takes a mark away again. With the keyboard, Enter and Space do
//! the same at the cursor.
//!
//! A click outside the grid shows or hides the numbers on black squares, which is also a
//! preference.
//!
//! The solver can explain what it does (C's `singlessolver -v`) through a [`SolverLog`],
//! which the game itself keeps quiet.
//!
//! Known C behaviour kept as is:
//! * a solved game stays solved, also when marks change;
//! * of equal numbers in a line only circled ones turn red, as the others would tell
//!   which squares to blacken;
//! * a grid with less than four rows or columns is always easy, whatever its parameters
//!   say.
//!
//! Different from C:
//! * from 48 pixels a tile, circles and the cursor's corners get wider, and above that
//!   also the grid's lines;
//! * numbers, circles, and the cursor on black squares have colours of their own (see
//!   [`Col`]).

mod board;
mod drawing;
mod generator;
mod solver;

use std::fmt::Write as _;

use board::Board;
use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
use puzzles_core::config::{ConfigItem, ConfigValue};
use puzzles_core::drawing::Drawing;
use puzzles_core::game::{
    Game, GameCtx, GameError, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::latin::Digit;
use puzzles_core::misc::{env_bool, move_cursor};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

pub use board::Mark;
pub use drawing::DrawState;
pub use solver::Outcome;

const PREFERRED_TILE_SIZE: i32 = 32;
/// In seconds.
const FLASH_TIME: f32 = 0.7;
/// The longest side, as numbers are one digit or letter in descriptions.
const MAX_SIZE: i32 = 10 + 26 + 26;

puzzles_core::palette! {
    /// Singles' colours.
    pub enum Col {
        Background => Role(Background),
        /// White squares in some frames of the flash.
        Flash => Specific("flash"),
        /// Black squares.
        Black => Role(Filled),
        /// The numbers on white squares. C draws them in `COL_BLACK`.
        Number => Role(Clue),
        /// The circles. C draws them in `COL_BLACK`.
        Circle => Role(Ink),
        /// The numbers on black squares.
        BlackNumber => Specific("black_number"),
        /// The grid's lines.
        Grid => Role(Grid),
        Cursor => Role(Cursor),
        /// The cursor on a black square. C draws it in `COL_CURSOR`.
        CursorBlack => Specific("cursor_black"),
        /// Wrong numbers with their circles, and wrong black squares.
        Error => Role(Error),
    }
}

/// How hard a puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Difficulty {
    /// It takes looking at equal numbers near each other, and at what is next to black
    /// squares.
    Easy,
    /// It also takes pairs of equal numbers further apart, and which squares would cut
    /// the white ones apart.
    Tricky,
}

impl Difficulty {
    const ALL: [Self; 2] = [Self::Easy, Self::Tricky];
    #[doc(alias = "singles_diffnames")]
    const NAMES: &'static [&'static str] = &["Easy", "Tricky"];

    const fn name(self) -> &'static str {
        Self::NAMES[self as usize]
    }

    /// The letter in parameter strings.
    #[doc(alias = "singles_diffchars")]
    const fn letter(self) -> char {
        match self {
            Self::Easy => 'e',
            Self::Tricky => 'k',
        }
    }
}

/// The size of the grid, and how hard the puzzle is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Params {
    /// Columns, from 2 to 62.
    pub w: i32,
    /// Rows, from 2 to 62.
    pub h: i32,
    /// `None` for an unknown letter, which isn't valid.
    #[doc(alias = "diff")]
    pub difficulty: Option<Difficulty>,
}

/// A position.
#[derive(Clone, Debug)]
pub struct State {
    board: Board,
    /// The squares to show as wrong. Always none before the first move.
    #[doc(alias = "F_ERROR")]
    errors: Vec<bool>,
    /// The puzzle was solved, now or before.
    completed: bool,
    /// The player used Solve.
    used_solve: bool,
}

/// Solves a puzzle with the rules of a difficulty, from the marks that are there.
///
/// Returns how that ended, and the position with what was found.
/// [`Outcome::Unfinished`] at [`Difficulty::Tricky`] means that the puzzle takes more than
/// this solver knows, not that it has no solution. The log gets the text of C's
/// `singlessolver -v`, without the grids and the result.
#[must_use]
pub fn solve(state: &State, difficulty: Difficulty, log: &mut SolverLog) -> (Outcome, State) {
    let mut solver = solver::Solver::new(state.board.clone(), log);
    let outcome = solver.solve(difficulty, false);
    let state = State {
        board: solver.board,
        ..state.clone()
    };
    (outcome, state)
}

/// The keyboard cursor and the preference.
#[derive(Clone, Copy, Debug)]
pub struct Ui {
    /// Column and row.
    #[doc(alias("cx", "cy"))]
    cursor: (i32, i32),
    #[doc(alias = "cshow")]
    is_cursor_visible: bool,
    #[doc(alias = "show_black_nums")]
    shows_black_numbers: bool,
}

/// What a move does to one square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Change {
    /// The square's new mark, or `None` to take it away.
    pub mark: Option<Mark>,
    /// The square's column and row.
    pub square: (i32, i32),
}

/// A move: squares to change, such as `B3,4` (black), `C3,4` (circle) or `E3,4` (empty),
/// column first, with `;` in between.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Move {
    /// Whether it is the solver's, which starts with `S`.
    pub is_solve: bool,
    /// The squares, in order.
    pub changes: Vec<Change>,
}

/// The character for a number in descriptions and text.
#[doc(alias = "n2c")]
fn encode_number(number: Digit) -> char {
    char::from(match number {
        0..10 => b'0' + number,
        10..36 => b'a' + (number - 10),
        _ => b'A' + (number - 36),
    })
}

/// Reads the numbers of a description.
#[doc(alias = "unpick_desc")]
fn parse_desc(params: &Params, desc: &str) -> Result<Vec<Digit>, GameError> {
    if desc.len() != params.w as usize * params.h as usize {
        return Err(GameError::new("Game description is wrong length"));
    }
    let largest = params.w.max(params.h);
    let number = |c: u8| {
        let number = match c {
            b'0'..=b'9' => c - b'0',
            b'a'..=b'z' => c - b'a' + 10,
            b'A'..=b'Z' => c - b'A' + 36,
            _ => return None,
        };
        (1..=largest).contains(&i32::from(number)).then_some(number)
    };
    let numbers: Option<Vec<_>> = desc.bytes().map(number).collect();
    numbers.ok_or(GameError::new(
        "Game description contains unexpected characters",
    ))
}

/// See the [module docs](self).
#[derive(Debug)]
pub struct Singles;

impl Game for Singles {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Singles";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const CAN_FORMAT_AS_TEXT_EVER: bool = true;

    fn default_params() -> Params {
        Params {
            w: 5,
            h: 5,
            difficulty: Some(Difficulty::Easy),
        }
    }

    #[doc(alias = "singles_presets")]
    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for size in [5, 6, 8, 10, 12] {
            for difficulty in Difficulty::ALL {
                menu.add_preset(
                    format!("{size}x{size} {}", difficulty.name()),
                    Params {
                        w: size,
                        h: size,
                        difficulty: Some(difficulty),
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
        if let Some(after) = rest.strip_prefix(b"x") {
            params.h = atoi(after);
            rest = skip_digits(after);
        }
        if let Some(after) = rest.strip_prefix(b"d") {
            let letter = after.first().map(|&c| char::from(c));
            let mut all = Difficulty::ALL.into_iter();
            params.difficulty = all.find(|d| Some(d.letter()) == letter);
        }
    }

    fn encode_params(params: &Params, full: bool) -> String {
        let mut s = format!("{}x{}", params.w, params.h);
        if full {
            s.push('d');
            s.extend(params.difficulty.map(Difficulty::letter));
        }
        s
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        let difficulty = params.difficulty.unwrap_or(Difficulty::Easy);
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::choices("Difficulty", Difficulty::NAMES, difficulty as usize),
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
                difficulty: Some(difficulty),
            })
        } else {
            Err(GameError::new("Unexpected configuration fields"))
        }
    }

    fn validate_params(params: &Params, full: bool) -> Result<(), GameError> {
        Err(GameError::new(if params.w < 2 || params.h < 2 {
            "Width and height must be at least two"
        } else if params.w > MAX_SIZE || params.h > MAX_SIZE {
            "Puzzle is too large"
        } else if full && params.difficulty.is_none() {
            "Unknown difficulty rating"
        } else {
            return Ok(());
        }))
    }

    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let difficulty = params.difficulty.unwrap_or(Difficulty::Easy);
        let numbers = generator::generate(params.w as usize, params.h as usize, difficulty, rng);
        NewDesc::new(numbers.into_iter().map(encode_number).collect::<String>())
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        parse_desc(params, desc).map(drop)
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let (w, h) = (params.w as usize, params.h as usize);
        let numbers = parse_desc(params, desc).unwrap_or_else(|_| vec![1; w * h]);
        State {
            board: Board::new(w, h, numbers),
            errors: vec![false; w * h],
            completed: false,
            used_solve: false,
        }
    }

    // C: singles.c, solve_game() and game_state_diff()
    fn solve(original: &State, current: &State, _aux: Option<&str>) -> Result<Move, GameError> {
        // Wrong marks can be in the way, so the second try is without any.
        let solved = [current, original].into_iter().find_map(|state| {
            let solved = solve(state, Difficulty::Tricky, &mut SolverLog::quiet());
            (solved.0 == Outcome::Solved).then_some(solved.1.board)
        });
        let solved = solved.ok_or(GameError::new("Unable to solve puzzle."))?;
        let columns = (0..solved.w).flat_map(|x| (0..solved.h).map(move |y| (x, y)));
        let changes = columns
            .map(|(x, y)| y * solved.w + x)
            .filter(|&square| solved.marks[square] != current.board.marks[square])
            .map(|square| Change {
                mark: solved.marks[square],
                square: solved.position(square),
            });
        Ok(Move {
            is_solve: true,
            changes: changes.collect(),
        })
    }

    fn text_format(state: &State) -> Option<String> {
        let board = &state.board;
        let mut out = String::new();
        let mut line = |chars: &mut dyn Iterator<Item = char>| {
            for (x, c) in chars.enumerate() {
                if x > 0 {
                    out.push(' ');
                }
                out.push(c);
            }
            out.push('\n');
        };
        for (numbers, marks) in board
            .numbers
            .chunks(board.w)
            .zip(board.marks.chunks(board.w))
        {
            line(
                &mut numbers
                    .iter()
                    .zip(marks)
                    .map(|(&number, &mark)| match mark {
                        Some(Mark::Black) => '*',
                        _ => encode_number(number),
                    }),
            );
            line(&mut marks.iter().map(|&mark| match mark {
                Some(Mark::Circle) => '~',
                _ => ' ',
            }));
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
            is_cursor_visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
            shows_black_numbers: false,
        }
    }

    fn prefs(ui: &Ui) -> Vec<ConfigItem> {
        vec![ConfigItem {
            name: "Show numbers on black squares",
            keyword: Some("show-black-nums"),
            value: ConfigValue::Bool(ui.shows_black_numbers),
        }]
    }

    fn set_prefs(ui: &mut Ui, config: &[ConfigItem]) {
        if let [shows] = config
            && let Some(shows) = shows.as_bool()
        {
            ui.shows_black_numbers = shows;
        }
    }

    fn changed_state(ui: &mut Ui, old: &State, new: &State) {
        if !old.completed && new.completed {
            ui.is_cursor_visible = false;
        }
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        if !ui.is_cursor_visible || !button.mods.is_empty() {
            return None;
        }
        let ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) = button.kind else {
            return None;
        };
        Some(match state.board.marks[state.board.index(ui.cursor)] {
            Some(Mark::Black) => "Restore",
            Some(Mark::Circle) => "Remove",
            None if key == CursorKey::Select => "Black",
            None => "Circle",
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
        if !button.mods.is_empty() {
            return MoveResult::Unused;
        }
        let board = &state.board;
        let (square, mark) = match button.kind {
            ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) => {
                // This works, and shows the cursor, also when it was hidden.
                ui.is_cursor_visible = true;
                let mark = if key == CursorKey::Select {
                    Mark::Black
                } else {
                    Mark::Circle
                };
                (ui.cursor, mark)
            }
            ButtonKind::Cursor(_) => {
                let (w, h) = (board.w as i32, board.h as i32);
                let (x, y) = &mut ui.cursor;
                let visible = Some(&mut ui.is_cursor_visible);
                return move_cursor(button, x, y, w, h, true, visible);
            }
            ButtonKind::Mouse(mouse, MouseAction::Press) => {
                let was_visible = std::mem::replace(&mut ui.is_cursor_visible, false);
                let square = (ds.square_at(x), ds.square_at(y));
                if !board.contains(square) {
                    ui.shows_black_numbers = !ui.shows_black_numbers;
                    return MoveResult::UiUpdate;
                }
                let mark = match mouse {
                    MouseButton::Left => Mark::Black,
                    MouseButton::Right => Mark::Circle,
                    MouseButton::Middle if was_visible => return MoveResult::UiUpdate,
                    MouseButton::Middle => return MoveResult::Unused,
                };
                (square, mark)
            }
            _ => return MoveResult::Unused,
        };
        // Any button takes any mark away.
        let is_empty = board.marks[board.index(square)].is_none();
        MoveResult::Move(Move {
            is_solve: false,
            changes: vec![Change {
                mark: is_empty.then_some(mark),
                square,
            }],
        })
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        state.used_solve |= mv.is_solve;
        for &Change { mark, square } in &mv.changes {
            if !state.board.contains(square) {
                return None;
            }
            let square = state.board.index(square);
            state.board.marks[square] = mark;
        }
        let check = state.board.check();
        state.errors = check.errors;
        state.completed |= check.is_solved;
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        // As C writes them: a solution has a `;` after each part, other moves in between.
        if mv.is_solve {
            out.push_str("S;");
        }
        for (i, change) in mv.changes.iter().enumerate() {
            if i > 0 && !mv.is_solve {
                out.push(';');
            }
            let letter = match change.mark {
                Some(Mark::Black) => 'B',
                Some(Mark::Circle) => 'C',
                None => 'E',
            };
            let (x, y) = change.square;
            let _ = write!(out, "{letter}{x},{y}");
            if mv.is_solve {
                out.push(';');
            }
        }
    }

    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        let mut mv = Move {
            is_solve: false,
            changes: Vec::new(),
        };
        let mut rest = text.as_bytes();
        while let Some((letter, after)) = rest.split_first() {
            let mark = match letter {
                b'S' => {
                    mv.is_solve = true;
                    rest = end_part(after)?;
                    continue;
                }
                b'B' => Some(Mark::Black),
                b'C' => Some(Mark::Circle),
                b'E' => None,
                _ => return Err(MoveParseError),
            };
            let (x, after) = scan_int(after).ok_or(MoveParseError)?;
            let after = after.strip_prefix(b",").ok_or(MoveParseError)?;
            let (y, after) = scan_int(after).ok_or(MoveParseError)?;
            if !state.board.contains((x, y)) {
                return Err(MoveParseError);
            }
            mv.changes.push(Change {
                mark,
                square: (x, y),
            });
            rest = end_part(after)?;
        }
        Ok(mv)
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        let border = drawing::border(tilesize).saturating_mul(2);
        let pixels = |squares: i32| squares.saturating_mul(tilesize).saturating_add(border);
        (pixels(params.w), pixels(params.h))
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState::new(state.board.marks.len())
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
        if !old.completed && new.completed && !new.used_solve {
            FLASH_TIME
        } else {
            0.0
        }
    }

    fn cursor_location(ui: &Ui, ds: &DrawState, _state: &State, _params: &Params) -> Option<Rect> {
        ui.is_cursor_visible.then(|| ds.square_rect(ui.cursor))
    }
}

/// Skips the `;` after a part of a move, which only the last one can do without.
fn end_part(rest: &[u8]) -> Result<&[u8], MoveParseError> {
    match rest {
        [] => Ok(rest),
        [b';', rest @ ..] => Ok(rest),
        _ => Err(MoveParseError),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn game(params: &str, desc: &str) -> State {
        let mut p = Singles::default_params();
        Singles::decode_params(&mut p, params);
        Singles::validate_params(&p, true).expect("valid parameters");
        Singles::validate_desc(&p, desc).expect("a valid description");
        Singles::new_game(&mut GameCtx::new(), &p, desc)
    }

    fn play(state: &State, text: &str) -> State {
        let mv = Singles::decode_move(state, text).expect("a valid move");
        Singles::execute_move(&mut GameCtx::new(), state, &mv).expect("a legal move")
    }

    fn wrong(state: &State) -> Vec<usize> {
        let squares = 0..state.errors.len();
        squares.filter(|&square| state.errors[square]).collect()
    }

    #[test]
    fn circles_are_not_needed_to_win() {
        // 1 1 3
        // 2 3 1
        let state = game("3x2", "113231");
        assert!(!play(&state, "C0,0").completed);
        let state = play(&state, "B0,0");
        assert!(state.completed);
        // It stays won.
        assert!(play(&state, "E0,0").completed);
    }

    #[test]
    fn equal_numbers_are_wrong_once_both_are_circled() {
        let state = play(&game("3x2", "113231"), "C0,0");
        assert_eq!(wrong(&state), []);
        assert_eq!(wrong(&play(&state, "C1,0")), [0, 1]);
    }

    #[test]
    fn the_smaller_part_is_wrong() {
        let state = game("3x3", "123231312");
        // The first corner is cut off.
        assert_eq!(wrong(&play(&state, "B1,0;B0,1")), [0]);
        // Black squares that touch cut off a column.
        assert_eq!(wrong(&play(&state, "B1,0;B1,1;B1,2")), [1, 2, 4, 5, 7, 8]);
    }

    #[test]
    fn a_black_grid_is_wrong_and_impossible() {
        let state = play(&game("2x2", "1221"), "B0,0;B1,0;B0,1;B1,1");
        assert_eq!(wrong(&state), [0, 1, 2, 3]);
        assert!(!state.completed);
        let (outcome, _) = solve(&state, Difficulty::Tricky, &mut SolverLog::quiet());
        assert_eq!(outcome, Outcome::Impossible);
    }

    #[test]
    fn solving_ignores_wrong_marks() {
        // The solution has other black squares.
        let state = game("6x6dk", "361566412253452144234115163346553461");
        let marked = play(&state, "B0,0;C1,0");
        let mv = Singles::solve(&state, &marked, None).expect("a solution");
        let mut text = String::new();
        Singles::encode_move(&mv, &mut text);
        assert!(text.starts_with("S;C0,0;"), "{text}");
        let solved = play(&marked, &text);
        assert!(solved.completed && solved.used_solve);
        assert!(!solved.errors.contains(&true));
    }

    #[test]
    fn bad_moves_are_refused() {
        let state = game("3x2", "113231");
        for text in ["B3,0", "B0,2", "B-1,0", "B0", "B0,0x", ";", "SB0,0", "D0,0"] {
            assert!(Singles::decode_move(&state, text).is_err(), "{text}");
        }
    }
}
