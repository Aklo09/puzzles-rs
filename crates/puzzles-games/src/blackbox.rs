//! Port of third_party/puzzles-c/blackbox.c (upstream 616da16).
//!
//! Find the balls hidden in a box by firing lasers into it from the edge. A
//! ball absorbs a laser that hits it head on and turns one that would pass
//! beside it by a right angle. Click an edge square to fire, an inner square
//! to mark a ball, and the button in the corner to check the marks.
//!
//! Squares are counted as in C's moves: the arena, where the balls are, runs
//! from `(1, 1)` to `(w, h)`, and the lasers sit around it, in column 0 and
//! `w + 1` and row 0 and `h + 1`. Lasers are numbered from 0 at `(1, 0)`,
//! clockwise.

use std::fmt;
use std::fmt::Write as _;

use puzzles_core::button::{Button, ButtonKind, CursorKey, MouseAction, MouseButton};
use puzzles_core::config::ConfigItem;
use puzzles_core::drawing::{Align, Drawing, FontType};
use puzzles_core::game::{
    Game, GameCtx, GameError, GameFlags, GameStatus, MoveParseError, MoveResult, NewDesc, Rect,
};
use puzzles_core::misc::{
    bytes_to_hex, deobfuscate_bitmap, env_bool, hex_to_bytes, move_cursor, obfuscate_bitmap,
};
use puzzles_core::palette::PaletteEntry;
use puzzles_core::parse::{atoi, scan_int, skip_digits};
use puzzles_core::preset::PresetMenu;
use puzzles_core::random::RandomState;

const PREFERRED_TILE_SIZE: i32 = 32;
/// Seconds per frame of the flash when the balls are revealed.
const FLASH_FRAME: f32 = 0.2;
/// Seconds a laser fired from the keyboard is highlighted for.
#[doc(alias = "CUR_ANIM")]
const FIRE_TIME: f32 = 0.2;

/// The largest limit [`RandomState::upto`] takes; C asserts above it.
const MAX_RANDOM_LIMIT: u32 = (1 << 28) - 1;

puzzles_core::palette! {
    /// Black Box's colours.
    pub enum Col {
        /// The laser squares and the revealed arena too.
        Background => Role(Background),
        /// An arena square, until the balls are revealed.
        Cover => Derived(Background, Shade(0.5)),
        /// A locked arena square.
        Lock => Derived(Background, Shade(0.7)),
        /// The result of a laser.
        Text => Role(Ink),
        /// The result of the laser being fired (C's `COL_FLASHTEXT`).
        TextFired => Specific("text_fired"),
        /// The light side of the bevel around the box.
        Highlight => Role(Highlight),
        /// The dark side of the bevel around the box.
        Lowlight => Role(Lowlight),
        /// The lines around every square.
        Grid => Derived(Background, Shade(0.9)),
        /// A marked ball, and the ring around the button.
        Ball => Specific("ball"),
        /// What a check finds wrong, on the background: missed balls, the
        /// ring around a laser that contradicts the marks, and the result of
        /// one that wasn't fired.
        Wrong => Role(Error),
        /// The button that checks the marks.
        Button => Specific("button"),
        /// The cursor on the background: on a laser, around the button, and
        /// in the revealed arena.
        Cursor => Role(Cursor),
        /// The cursor on an arena square without a mark (C's `COL_CURSOR`).
        CursorSquare => Specific("cursor_square"),
        /// The cursor around a marked ball (C's `COL_CURSOR`).
        CursorBall => Specific("cursor_ball"),
        /// The cross over a ball marked in the wrong place (C's
        /// `COL_WRONG`).
        Cross => Specific("cross"),
    }
}

/// Black Box's parameters.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Params {
    /// Width of the arena in squares, 2 to 255.
    pub w: i32,
    /// Height of the arena in squares, 2 to 255.
    pub h: i32,
    /// The fewest balls there can be: at least 1, and fewer than the
    /// squares.
    pub min_balls: i32,
    /// The most balls there can be.
    pub max_balls: i32,
}

/// Where a laser stands and which way it fires.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Beam {
    x: i32,
    y: i32,
    dx: i32,
    dy: i32,
}

impl Beam {
    const fn new((x, y): (i32, i32), (dx, dy): (i32, i32)) -> Self {
        Self { x, y, dx, dy }
    }

    const fn clockwise(self) -> Self {
        Self::new((self.x, self.y), (-self.dy, self.dx))
    }

    const fn anticlockwise(self) -> Self {
        Self::new((self.x, self.y), (self.dy, -self.dx))
    }

    const fn advanced(self) -> Self {
        Self::new((self.x + self.dx, self.y + self.dy), (self.dx, self.dy))
    }

    const fn position(self) -> (i32, i32) {
        (self.x, self.y)
    }
}

impl Params {
    fn lasers(&self) -> usize {
        2 * (self.w + self.h) as usize
    }

    /// The index of an arena square, row by row, or `None` outside it.
    fn arena_index(&self, x: i32, y: i32) -> Option<usize> {
        let inside = (1..=self.w).contains(&x) && (1..=self.h).contains(&y);
        inside.then(|| ((y - 1) * self.w + x - 1) as usize)
    }

    /// Where laser `n` starts, or `None` if there is no such laser.
    #[doc(alias = "range2grid")]
    fn beam(&self, n: usize) -> Option<Beam> {
        let &Self { w, h, .. } = self;
        let mut n = i32::try_from(n).ok()?;
        if n < w {
            return Some(Beam::new((n + 1, 0), (0, 1)));
        }
        n -= w;
        if n < h {
            return Some(Beam::new((w + 1, n + 1), (-1, 0)));
        }
        n -= h;
        if n < w {
            return Some(Beam::new((w - n, h + 1), (0, -1)));
        }
        n -= w;
        (n < h).then(|| Beam::new((0, h - n), (1, 0)))
    }

    /// The laser at a square, or `None` in the arena, in the corners and
    /// outside the box.
    #[doc(alias = "grid2range")]
    fn laser_at(&self, x: i32, y: i32) -> Option<usize> {
        let &Self { w, h, .. } = self;
        let (in_columns, in_rows) = ((1..=w).contains(&x), (1..=h).contains(&y));
        let n = if in_columns && y == 0 {
            x - 1
        } else if in_rows && x == w + 1 {
            w + y - 1
        } else if in_columns && y == h + 1 {
            w + h + w - x
        } else if in_rows && x == 0 {
            w + h + w + h - y
        } else {
            return None;
        };
        usize::try_from(n).ok()
    }

    /// Where laser `from` ends in an arena with balls at the squares for
    /// which `is_ball` returns `true`.
    #[doc(alias("fire_laser_internal", "laser_exit"))]
    fn trace(&self, from: usize, is_ball: impl Fn(usize) -> bool) -> Outcome {
        let Some(mut beam) = self.beam(from) else {
            return Outcome::Reflected;
        };
        let ball_at = |beam: Beam| self.arena_index(beam.x, beam.y).is_some_and(&is_ball);
        let ball_left = |beam: Beam| ball_at(beam.advanced().anticlockwise().advanced());
        let ball_right = |beam: Beam| ball_at(beam.advanced().clockwise().advanced());

        // At the edge a laser can't turn along the box, so it comes back.
        if ball_at(beam.advanced()) {
            return Outcome::Hit;
        }
        if ball_left(beam) || ball_right(beam) {
            return Outcome::Reflected;
        }
        beam = beam.advanced();
        loop {
            if let Some(exit) = self.laser_at(beam.x, beam.y) {
                return if exit == from {
                    Outcome::Reflected
                } else {
                    Outcome::Exit(exit)
                };
            }
            if ball_at(beam.advanced()) {
                return Outcome::Hit;
            }
            beam = if ball_left(beam) {
                beam.clockwise()
            } else if ball_right(beam) {
                beam.anticlockwise()
            } else {
                beam.advanced()
            };
        }
    }
}

/// What becomes of a laser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Outcome {
    /// A ball absorbs it.
    Hit,
    /// It comes back to where it was fired.
    Reflected,
    /// It leaves the box at another laser, by number. That one, when fired,
    /// comes out here.
    Exit(usize),
}

/// What is written on the square of a fired laser.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Reading {
    Hit,
    Reflected,
    /// Shared by the two ends of a laser's path.
    Number(u32),
}

impl Reading {
    /// The value C keeps in its grid.
    const fn to_c(self) -> u32 {
        match self {
            Self::Hit => 0x2000,
            Self::Reflected => 0x1000,
            Self::Number(n) => n,
        }
    }
}

impl fmt::Display for Reading {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Hit => f.write_str("H"),
            Self::Reflected => f.write_str("R"),
            Self::Number(n) => write!(f, "{n}"),
        }
    }
}

/// A laser that was fired, or that a check revealed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Laser {
    outcome: Outcome,
    reading: Reading,
    /// It contradicts the marked balls.
    #[doc(alias = "LASER_WRONG")]
    wrong: bool,
    /// A check fired it, to show that the marked balls are wrong.
    #[doc(alias = "LASER_OMITTED")]
    omitted: bool,
}

/// An arena square.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Square {
    #[doc(alias = "BALL_CORRECT")]
    ball: bool,
    #[doc(alias = "BALL_GUESS")]
    marked: bool,
    /// Its mark can't be changed.
    #[doc(alias = "BALL_LOCK")]
    locked: bool,
}

/// A position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct State {
    params: Params,
    /// The arena, row by row.
    squares: Vec<Square>,
    /// Per laser, `None` until it is fired.
    #[doc(alias = "exits")]
    lasers: Vec<Option<Laser>>,
    /// The number for the next laser that leaves the box elsewhere.
    #[doc(alias = "laserno")]
    next_number: u32,
    /// The balls are shown, and the game is over.
    #[doc(alias = "reveal")]
    revealed: bool,
    /// The last move was a check that found the marked balls wrong and
    /// showed one laser that tells.
    #[doc(alias = "justwrong")]
    just_wrong: bool,
}

impl State {
    fn count(&self, matches: impl Fn(&Square) -> bool) -> i32 {
        self.squares.iter().filter(|s| matches(s)).count() as i32
    }

    /// How many balls are marked.
    #[doc(alias = "nguesses")]
    fn marked(&self) -> i32 {
        self.count(|s| s.marked)
    }

    /// How many marks have no ball.
    #[doc(alias = "nwrong")]
    fn wrong(&self) -> i32 {
        self.count(|s| s.marked && !s.ball)
    }

    /// How many balls have no mark.
    #[doc(alias = "nmissed")]
    fn missed(&self) -> i32 {
        self.count(|s| s.ball && !s.marked)
    }

    fn has_valid_count(&self) -> bool {
        (self.params.min_balls..=self.params.max_balls).contains(&self.marked())
    }

    /// Whether the marked balls can be checked now.
    #[doc(alias = "CAN_REVEAL")]
    fn can_check(&self) -> bool {
        self.has_valid_count() && !self.revealed && !self.just_wrong
    }

    /// Whether the balls are shown and every one was marked.
    fn is_correct(&self) -> bool {
        self.revealed
            && self.wrong() == 0
            && self.missed() == 0
            && self.marked() >= self.params.min_balls
    }

    /// Where a laser ends, given the real balls.
    fn real_outcome(&self, laser: usize) -> Outcome {
        self.params.trace(laser, |i| self.squares[i].ball)
    }

    /// Where a laser would end if the marks were the balls.
    fn marked_outcome(&self, laser: usize) -> Outcome {
        self.params.trace(laser, |i| self.squares[i].marked)
    }

    /// Whether firing a laser would tell the marks from the balls.
    fn is_telling(&self, laser: usize) -> bool {
        self.real_outcome(laser) != self.marked_outcome(laser)
    }

    fn take_number(&mut self) -> u32 {
        let number = self.next_number;
        self.next_number += 1;
        number
    }

    /// Fires a laser that wasn't fired yet, from either end.
    #[doc(alias = "fire_laser")]
    fn fire(&mut self, n: usize) {
        let outcome = self.real_outcome(n);
        let laser = |outcome, reading| {
            Some(Laser {
                outcome,
                reading,
                wrong: false,
                omitted: false,
            })
        };
        self.lasers[n] = match outcome {
            Outcome::Hit => laser(outcome, Reading::Hit),
            Outcome::Reflected => laser(outcome, Reading::Reflected),
            Outcome::Exit(exit) => {
                let reading = Reading::Number(self.take_number());
                self.lasers[exit] = laser(Outcome::Exit(n), reading);
                laser(outcome, reading)
            }
        };
    }

    /// Changes a fired laser, and the one at the other end of its path.
    fn mark_laser(&mut self, n: usize, mark: impl Fn(&mut Laser)) {
        let other = match self.lasers[n].map(|l| l.outcome) {
            Some(Outcome::Exit(exit)) => Some(exit),
            _ => None,
        };
        for n in [Some(n), other].into_iter().flatten() {
            if let Some(laser) = &mut self.lasers[n] {
                mark(laser);
            }
        }
    }

    /// A random number below `n` that depends only on the lasers fired and
    /// the balls marked, so that repeating a check shows the same laser.
    fn repeatable_random(&self, n: usize) -> usize {
        let Params { w, h, .. } = self.params;
        // C hashes its grid of `unsigned int`s, with the marks as the balls.
        let mut bytes = Vec::with_capacity(4 * ((w + 2) * (h + 2)) as usize);
        for y in 0..h + 2 {
            for x in 0..w + 2 {
                let value = if let Some(i) = self.params.arena_index(x, y) {
                    let Square { marked, locked, .. } = self.squares[i];
                    3 * u32::from(marked) + 4 * u32::from(locked)
                } else {
                    let laser = self.params.laser_at(x, y);
                    laser
                        .and_then(|n| self.lasers[n])
                        .map_or(0, |l| l.reading.to_c())
                };
                bytes.extend(value.to_le_bytes());
            }
        }
        RandomState::new(&bytes).upto(n as u32) as usize
    }

    /// If the marked balls are wrong, shows one laser that tells and
    /// returns `true`: one already fired that contradicts them if there is
    /// any, otherwise a new one.
    fn show_mistake(&mut self) -> bool {
        // A laser fired before is telling if it contradicts the marks.
        let (fired, unfired): (Vec<_>, Vec<_>) = (0..self.lasers.len())
            .filter(|&n| self.is_telling(n))
            .partition(|&n| self.lasers[n].is_some());
        if !fired.is_empty() {
            let n = fired[self.repeatable_random(fired.len())];
            self.mark_laser(n, |laser| laser.wrong = true);
        } else if !unfired.is_empty() {
            let n = unfired[self.repeatable_random(unfired.len())];
            self.fire(n);
            self.mark_laser(n, |laser| laser.omitted = true);
        } else {
            return false;
        }
        self.just_wrong = true;
        true
    }

    /// Shows the balls, and every laser that tells them from the marks. If
    /// none does and the number of marks is right, the marks become the
    /// balls: several layouts can answer every laser alike.
    // C: blackbox.c, check_guesses()
    fn reveal(&mut self) {
        let mut consistent = true;
        for n in 0..self.lasers.len() {
            if !self.is_telling(n) {
                continue;
            }
            consistent = false;
            if let Some(laser) = &mut self.lasers[n] {
                laser.wrong = true;
                continue;
            }
            let outcome = self.real_outcome(n);
            let reading = match outcome {
                Outcome::Hit => Reading::Hit,
                Outcome::Reflected => Reading::Reflected,
                Outcome::Exit(exit) => {
                    // C numbers the path again from its second end.
                    let reading = Reading::Number(self.take_number());
                    if let Some(other) = &mut self.lasers[exit] {
                        other.reading = reading;
                    }
                    reading
                }
            };
            self.lasers[n] = Some(Laser {
                outcome,
                reading,
                wrong: false,
                omitted: true,
            });
        }
        if consistent && self.has_valid_count() {
            for square in &mut self.squares {
                square.ball = square.marked;
            }
        }
        self.revealed = true;
    }

    /// Locks every square of a row or column, or unlocks them if more than
    /// half are locked.
    fn toggle_line_lock(&mut self, line: impl Iterator<Item = usize> + Clone) {
        let (locked, half) = (self.locked(line.clone()), line.clone().count() / 2);
        for i in line {
            self.squares[i].locked = locked <= half;
        }
    }

    fn locked(&self, line: impl Iterator<Item = usize>) -> usize {
        line.filter(|&i| self.squares[i].locked).count()
    }

    fn column(&self, x: i32) -> impl Iterator<Item = usize> + Clone + use<> {
        let params = self.params;
        (1..=params.h).filter_map(move |y| params.arena_index(x, y))
    }

    fn row(&self, y: i32) -> impl Iterator<Item = usize> + Clone + use<> {
        let params = self.params;
        (1..=params.w).filter_map(move |x| params.arena_index(x, y))
    }
}

/// A move. Squares are counted from 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    /// Marks a ball, or removes the mark (`T<x>,<y>`).
    ToggleBall {
        /// Column.
        x: i32,
        /// Row.
        y: i32,
    },
    /// Locks a square, or unlocks it (`LB<x>,<y>`).
    ToggleLock {
        /// Column.
        x: i32,
        /// Row.
        y: i32,
    },
    /// Locks the squares of a column, or unlocks them if more than half are
    /// locked (`LC<x>`).
    ToggleColumnLock(i32),
    /// Locks the squares of a row, or unlocks them if more than half are
    /// locked (`LR<y>`).
    ToggleRowLock(i32),
    /// Fires a laser, counted from 0 clockwise from the top left (`F<n>`).
    Fire(usize),
    /// Checks the marked balls (`R`).
    Check,
    /// Gives up and shows the balls (`S`).
    Solve,
}

/// Which laser's result is highlighted.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[doc(alias = "flash_laser")]
enum Highlighted {
    None,
    /// While the mouse button is held.
    Held(usize),
    /// For a moment after each move, until another key or a mouse button's
    /// release ends it.
    Briefly(usize),
}

/// The keyboard cursor, the highlighted laser and the count of failed
/// checks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ui {
    highlighted: Highlighted,
    /// How many checks found the marked balls wrong.
    errors: i32,
    /// The player just made a move, as opposed to redoing one.
    new_move: bool,
    x: i32,
    y: i32,
    visible: bool,
}

/// How an arena square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct SquareLook {
    square: Square,
    cursor: bool,
}

/// How a laser's square looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LaserLook {
    laser: Option<Laser>,
    highlighted: bool,
    cursor: bool,
}

/// What was last drawn.
#[derive(Clone, Debug)]
pub struct DrawState {
    started: bool,
    /// Per arena square, or `None` if it wasn't drawn yet.
    squares: Vec<Option<SquareLook>>,
    /// Per laser, or `None` if it wasn't drawn yet.
    lasers: Vec<Option<LaserLook>>,
    revealed: bool,
    /// The balls were hidden for a frame of the flash.
    hidden: bool,
    tilesize: i32,
}

impl DrawState {
    /// C's `TODRAW`.
    fn coord(&self, x: i32) -> i32 {
        self.tilesize * x + self.tilesize / 2
    }

    /// C's `FROMDRAW`.
    fn tile_at(&self, x: i32) -> i32 {
        (x + self.tilesize / 2) / self.tilesize - 1
    }

    /// Radius of a ball and of the button, before their ring (C's `crad`).
    fn ball_radius(&self) -> i32 {
        (self.tilesize - 1) / 2
    }

    /// Radius of the ring around a wrong laser (C's `rrad`).
    fn ring_radius(&self) -> i32 {
        3 * self.tilesize / 8
    }
}

/// The Black Box puzzle.
#[derive(Clone, Copy, Debug)]
pub struct BlackBox;

impl Game for BlackBox {
    type Params = Params;
    type State = State;
    type Ui = Ui;
    type DrawState = DrawState;
    type Move = Move;

    const NAME: &'static str = "Black Box";
    const PREFERRED_TILESIZE: i32 = PREFERRED_TILE_SIZE;
    const PALETTE: &'static [PaletteEntry] = Col::PALETTE;
    const FLAGS: GameFlags = GameFlags::REQUIRE_RBUTTON;
    const CAN_CONFIGURE: bool = true;
    const CAN_SOLVE: bool = true;
    const WANTS_STATUSBAR: bool = true;

    fn default_params() -> Params {
        Params {
            w: 8,
            h: 8,
            min_balls: 5,
            max_balls: 5,
        }
    }

    fn presets() -> PresetMenu<Params> {
        let mut menu = PresetMenu::new();
        for (size, min_balls, max_balls) in
            [(5, 3, 3), (8, 5, 5), (8, 3, 6), (10, 5, 5), (10, 4, 10)]
        {
            let params = Params {
                w: size,
                h: size,
                min_balls,
                max_balls,
            };
            menu.add_preset(
                format!("{size}x{size}, {} balls", ball_range(&params)),
                params,
            );
        }
        menu
    }

    fn decode_params(params: &mut Params, s: &str) {
        *params = Self::default_params();
        let mut s = s.as_bytes();
        while let [letter, rest @ ..] = s {
            s = rest;
            let field = match letter {
                b'w' => &mut params.w,
                b'h' => &mut params.h,
                b'm' => &mut params.min_balls,
                b'M' => &mut params.max_balls,
                _ => continue,
            };
            *field = atoi(rest);
            s = skip_digits(rest);
        }
    }

    fn encode_params(params: &Params, _full: bool) -> String {
        let &Params {
            w,
            h,
            min_balls,
            max_balls,
        } = params;
        format!("w{w}h{h}m{min_balls}M{max_balls}")
    }

    fn configure(params: &Params) -> Option<Vec<ConfigItem>> {
        Some(vec![
            ConfigItem::string("Width", params.w.to_string()),
            ConfigItem::string("Height", params.h.to_string()),
            ConfigItem::string("No. of balls", ball_range(params)),
        ])
    }

    fn custom_params(config: &[ConfigItem]) -> Result<Params, GameError> {
        let wrong = || GameError::new("Unexpected configuration fields");
        let [w, h, balls] = config else {
            return Err(wrong());
        };
        let text = |item: &ConfigItem| {
            let text = item.as_str().ok_or_else(wrong)?;
            Ok::<_, GameError>(text.as_bytes().to_vec())
        };
        let balls = text(balls)?;
        // A range such as "3-6", or one number.
        let range = scan_int(&balls).and_then(|(min, rest)| {
            let (max, _) = scan_int(rest.strip_prefix(b"-")?)?;
            Some((min, max))
        });
        let (min_balls, max_balls) = range.unwrap_or_else(|| (atoi(&balls), atoi(&balls)));
        Ok(Params {
            w: atoi(&text(w)?),
            h: atoi(&text(h)?),
            min_balls,
            max_balls,
        })
    }

    fn validate_params(params: &Params, _full: bool) -> Result<(), GameError> {
        let &Params {
            w,
            h,
            min_balls,
            max_balls,
        } = params;
        let error = if w < 2 || h < 2 {
            "Width and height must both be at least two"
        } else if w > 255 || h > 255 {
            // Descriptions store them in a byte each.
            "Widths and heights greater than 255 are not supported"
        } else if min_balls < 0 {
            "Negative number of balls"
        } else if min_balls < 1 {
            "Number of balls must be at least one"
        } else if min_balls > max_balls {
            "Minimum number of balls may not be greater than maximum"
        } else if min_balls >= w * h {
            "Too many balls to fit in grid"
        } else {
            return Ok(());
        };
        Err(GameError::new(error))
    }

    /// The description is a masked list of bytes in hex: the width and the
    /// height, then the column and the row of each ball, counted from 0.
    fn new_desc(params: &Params, rng: &mut RandomState, _interactive: bool) -> NewDesc {
        let &Params {
            w,
            h,
            min_balls,
            max_balls,
        } = params;
        let mut balls = min_balls;
        if max_balls > min_balls {
            let counts = (max_balls - min_balls + 1) as u32;
            balls += rng.upto(counts.min(MAX_RANDOM_LIMIT)) as i32;
        }
        // The maximum may be larger than the arena, where C would look for
        // free squares forever.
        let balls = balls.min(w * h);

        let mut taken = vec![false; (w * h) as usize];
        let mut bytes = vec![w as u8, h as u8];
        for _ in 0..balls {
            loop {
                let (x, y) = (rng.upto(w as u32), rng.upto(h as u32));
                let square = &mut taken[(y * w as u32 + x) as usize];
                if !std::mem::replace(square, true) {
                    bytes.extend([x as u8, y as u8]);
                    break;
                }
            }
        }
        let bits = 8 * bytes.len();
        obfuscate_bitmap(&mut bytes, bits);
        NewDesc::new(bytes_to_hex(&bytes))
    }

    fn validate_desc(params: &Params, desc: &str) -> Result<(), GameError> {
        let len = desc.len();
        let balls = (len / 4).checked_sub(1).and_then(|n| i32::try_from(n).ok());
        let in_range = |n| (params.min_balls..=params.max_balls).contains(&n);
        if !len.is_multiple_of(4) || !balls.is_some_and(in_range) {
            return Err(GameError::new("Game description is wrong length"));
        }
        let fits = |&[x, y]: &[u8; 2]| i32::from(x) < params.w && i32::from(y) < params.h;
        match decode_desc(desc) {
            Some(([w, h], balls))
                if (i32::from(w), i32::from(h)) == (params.w, params.h)
                    && balls.iter().all(fits) =>
            {
                Ok(())
            }
            _ => Err(GameError::new("Game description is corrupted")),
        }
    }

    fn new_game(_ctx: &mut GameCtx, params: &Params, desc: &str) -> State {
        let mut squares = vec![Square::default(); (params.w * params.h) as usize];
        let (_, balls) = decode_desc(desc).unwrap_or_default();
        for [x, y] in balls {
            if let Some(i) = params.arena_index(i32::from(x) + 1, i32::from(y) + 1) {
                squares[i].ball = true;
            }
        }
        State {
            params: *params,
            squares,
            lasers: vec![None; params.lasers()],
            next_number: 1,
            revealed: false,
            just_wrong: false,
        }
    }

    fn solve(_original: &State, _current: &State, _aux: Option<&str>) -> Result<Move, GameError> {
        Ok(Move::Solve)
    }

    /// [`Lost`](GameStatus::Lost) once the balls are shown, unless the
    /// player had marked them all.
    fn status(state: &State) -> GameStatus {
        if state.is_correct() {
            GameStatus::Won
        } else if state.revealed {
            GameStatus::Lost
        } else {
            GameStatus::Ongoing
        }
    }

    fn new_ui(_state: Option<&State>) -> Ui {
        Ui {
            highlighted: Highlighted::None,
            errors: 0,
            new_move: false,
            x: 1,
            y: 1,
            visible: env_bool("PUZZLES_SHOW_CURSOR").unwrap_or(false),
        }
    }

    fn encode_ui(ui: &Ui) -> Option<String> {
        Some(format!("E{}", ui.errors))
    }

    fn decode_ui(ui: &mut Ui, encoding: &str, _state: &State) {
        if let Some((errors, _)) = encoding.as_bytes().strip_prefix(b"E").and_then(scan_int) {
            ui.errors = errors;
        }
    }

    fn changed_state(ui: &mut Ui, _old: &State, new: &State) {
        if new.just_wrong && ui.new_move {
            ui.errors = ui.errors.wrapping_add(1);
        }
        ui.new_move = false;
    }

    fn current_key_label(ui: &Ui, state: &State, button: Button) -> Option<&'static str> {
        let locks = match button.kind {
            ButtonKind::Cursor(CursorKey::Select) => false,
            ButtonKind::Cursor(CursorKey::Select2) => true,
            _ => return None,
        };
        if !button.mods.is_empty() || !ui.visible || state.revealed {
            return None;
        }
        let lock = |unlocks| Some(if unlocks { "Unlock" } else { "Lock" });
        let line_lock = |line: &mut dyn Iterator<Item = usize>, length| {
            lock(state.locked(line) > length as usize / 2)
        };
        let Params { w, h, .. } = state.params;
        if (ui.x, ui.y) == (0, 0) {
            (!locks).then_some("Check")
        } else if let Some(i) = state.params.arena_index(ui.x, ui.y) {
            let square = state.squares[i];
            if locks {
                lock(square.locked)
            } else if square.locked {
                None
            } else {
                Some(if square.marked { "Clear" } else { "Ball" })
            }
        } else {
            let n = state.params.laser_at(ui.x, ui.y)?;
            if !locks {
                state.lasers[n].is_none().then_some("Fire")
            } else if ui.y == 0 || ui.y > h {
                line_lock(&mut state.column(ui.x), h)
            } else {
                line_lock(&mut state.row(ui.y), w)
            }
        }
    }

    // C: blackbox.c, interpret_move()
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
        let Params { w, h, .. } = state.params;
        if button.is_cursor_move() {
            let (mut x, mut y) = (ui.x, ui.y);
            let _ = move_cursor::<Move>(button, &mut x, &mut y, w + 2, h + 2, false, None);
            // Of the corners, only the one with the button can be reached,
            // while the button is there.
            let corner = [0, w + 1].contains(&x) && [0, h + 1].contains(&y);
            if corner && !((x, y) == (0, 0) && state.can_check()) {
                return MoveResult::Unused;
            }
            (ui.x, ui.y, ui.visible) = (x, y, true);
            return MoveResult::UiUpdate;
        }

        let (x, y, locks, by_mouse) = match button.kind {
            ButtonKind::Mouse(MouseButton::Left, MouseAction::Release) => {
                ui.highlighted = Highlighted::None;
                return MoveResult::UiUpdate;
            }
            ButtonKind::Mouse(
                button @ (MouseButton::Left | MouseButton::Right),
                MouseAction::Press,
            ) => {
                ui.visible = false;
                let (x, y) = (ds.tile_at(x), ds.tile_at(y));
                (x, y, button == MouseButton::Right, true)
            }
            ButtonKind::Cursor(key @ (CursorKey::Select | CursorKey::Select2)) => {
                if !ui.visible {
                    ui.visible = true;
                    return MoveResult::UiUpdate;
                }
                ui.highlighted = Highlighted::None;
                (ui.x, ui.y, key == CursorKey::Select2, false)
            }
            _ => return MoveResult::Unused,
        };

        let mv = if let Some(i) = state.params.arena_index(x, y) {
            if locks {
                Move::ToggleLock { x, y }
            } else if state.squares[i].locked {
                return MoveResult::Unused;
            } else {
                Move::ToggleBall { x, y }
            }
        } else if let Some(n) = state.params.laser_at(x, y) {
            if !locks {
                let fired = state.lasers[n].is_some();
                if state.revealed && !fired {
                    return MoveResult::Unused;
                }
                ui.highlighted = if by_mouse {
                    Highlighted::Held(n)
                } else {
                    Highlighted::Briefly(n)
                };
                if fired {
                    return MoveResult::UiUpdate;
                }
                Move::Fire(n)
            } else if y == 0 || y > h {
                Move::ToggleColumnLock(x)
            } else {
                Move::ToggleRowLock(y)
            }
        } else if (x, y) == (0, 0) && !locks && state.can_check() {
            if ui.visible {
                // Off the button, which goes away.
                (ui.x, ui.y) = (1, 1);
            }
            Move::Check
        } else {
            return MoveResult::Unused;
        };
        if state.revealed {
            return MoveResult::Unused;
        }
        ui.new_move = true;
        MoveResult::Move(mv)
    }

    fn execute_move(_ctx: &mut GameCtx, from: &State, mv: &Move) -> Option<State> {
        let mut state = from.clone();
        if state.just_wrong {
            state.just_wrong = false;
            for laser in state.lasers.iter_mut().flatten() {
                (laser.wrong, laser.omitted) = (false, false);
            }
        }
        if state.revealed && *mv != Move::Solve {
            return None;
        }
        match *mv {
            Move::ToggleBall { x, y } => {
                let square = &mut state.squares[from.params.arena_index(x, y)?];
                square.marked = !square.marked;
            }
            Move::ToggleLock { x, y } => {
                let square = &mut state.squares[from.params.arena_index(x, y)?];
                square.locked = !square.locked;
            }
            Move::ToggleColumnLock(x) => state.toggle_line_lock(from.column(x)),
            Move::ToggleRowLock(y) => state.toggle_line_lock(from.row(y)),
            Move::Fire(n) => {
                if state.lasers.get(n)?.is_some() {
                    return None;
                }
                state.fire(n);
            }
            Move::Check => {
                if !state.has_valid_count() {
                    return None;
                }
                if !state.show_mistake() {
                    state.reveal();
                }
            }
            Move::Solve => state.reveal(),
        }
        Some(state)
    }

    fn encode_move(mv: &Move, out: &mut String) {
        let _ = match mv {
            Move::ToggleBall { x, y } => write!(out, "T{x},{y}"),
            Move::ToggleLock { x, y } => write!(out, "LB{x},{y}"),
            Move::ToggleColumnLock(x) => write!(out, "LC{x}"),
            Move::ToggleRowLock(y) => write!(out, "LR{y}"),
            Move::Fire(n) => write!(out, "F{n}"),
            Move::Check => out.write_char('R'),
            Move::Solve => out.write_char('S'),
        };
    }

    // C: blackbox.c, execute_move()
    fn decode_move(state: &State, text: &str) -> Result<Move, MoveParseError> {
        // What follows a complete move is ignored, except after `S`.
        fn square(params: &Params, s: &[u8]) -> Option<(i32, i32)> {
            let (x, rest) = scan_int(s)?;
            let (y, _) = scan_int(rest.strip_prefix(b",")?)?;
            params.arena_index(x, y).map(|_| (x, y))
        }
        let number = |s| scan_int(s).map(|(n, _)| n);
        let params = &state.params;
        let mv = match text.as_bytes() {
            b"S" => Some(Move::Solve),
            [b'R', ..] => Some(Move::Check),
            [b'T', rest @ ..] => square(params, rest).map(|(x, y)| Move::ToggleBall { x, y }),
            [b'F', rest @ ..] => number(rest)
                .and_then(|n| usize::try_from(n).ok())
                .filter(|&n| n < params.lasers())
                .map(Move::Fire),
            [b'L', b'B', rest @ ..] => square(params, rest).map(|(x, y)| Move::ToggleLock { x, y }),
            [b'L', b'C', rest @ ..] => number(rest)
                .filter(|x| (1..=params.w).contains(x))
                .map(Move::ToggleColumnLock),
            [b'L', b'R', rest @ ..] => number(rest)
                .filter(|y| (1..=params.h).contains(y))
                .map(Move::ToggleRowLock),
            _ => None,
        };
        mv.ok_or(MoveParseError)
    }

    fn compute_size(params: &Params, tilesize: i32, _ui: &Ui) -> (i32, i32) {
        // The lasers on both sides, and half a tile around them.
        ((params.w + 3) * tilesize, (params.h + 3) * tilesize)
    }

    fn new_drawstate(state: &State) -> DrawState {
        DrawState {
            started: false,
            squares: vec![None; state.squares.len()],
            lasers: vec![None; state.lasers.len()],
            revealed: false,
            hidden: false,
            tilesize: 0,
        }
    }

    fn set_size(ds: &mut DrawState, _params: &Params, tilesize: i32) {
        ds.tilesize = tilesize;
    }

    // C: blackbox.c, game_redraw()
    fn redraw(
        dr: &mut Drawing<'_>,
        ds: &mut DrawState,
        _old: Option<&State>,
        state: &State,
        _dir: i32,
        ui: &Ui,
        anim_time: f32,
        flash_time: f32,
    ) {
        let params = &state.params;
        if !ds.started {
            draw_frame(dr, ds, params);
        }
        let hidden = flash_time > 0.0 && (flash_time / FLASH_FRAME) as i32 % 2 == 0;
        let all = !ds.started || hidden != ds.hidden;
        ds.started = true;

        let cursor = ui.visible.then_some((ui.x, ui.y));
        for x in 1..=params.w {
            for (y, i) in (1..).zip(state.column(x)) {
                let look = SquareLook {
                    square: state.squares[i],
                    cursor: cursor == Some((x, y)),
                };
                if all || ds.revealed != state.revealed || ds.squares[i] != Some(look) {
                    draw_square(dr, ds, (x, y), look, state.revealed, hidden);
                    ds.squares[i] = Some(look);
                }
            }
        }

        let highlighted = match ui.highlighted {
            Highlighted::Held(n) => Some(n),
            Highlighted::Briefly(n) if anim_time > 0.0 => Some(n),
            _ => None,
        };
        for (n, &laser) in state.lasers.iter().enumerate() {
            let Some(beam) = params.beam(n) else { continue };
            let other = match laser.map(|l| l.outcome) {
                Some(Outcome::Exit(exit)) => Some(exit),
                _ => None,
            };
            let look = LaserLook {
                laser,
                highlighted: highlighted.is_some_and(|h| h == n || other == Some(h)),
                cursor: cursor == Some(beam.position()),
            };
            if all || ds.lasers[n] != Some(look) {
                draw_laser(dr, ds, beam.position(), look);
                ds.lasers[n] = Some(look);
            }
        }

        draw_button(dr, ds, state.can_check(), cursor == Some((0, 0)));
        ds.revealed = state.revealed;
        ds.hidden = hidden;
        dr.status_bar(&status_text(state, ui));
    }

    fn anim_length(_old: &State, _new: &State, _dir: i32, ui: &mut Ui) -> f32 {
        if matches!(ui.highlighted, Highlighted::Briefly(_)) {
            FIRE_TIME
        } else {
            0.0
        }
    }

    fn flash_length(old: &State, new: &State, _dir: i32, _ui: &mut Ui) -> f32 {
        if !old.revealed && new.revealed {
            4.0 * FLASH_FRAME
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

/// The number of balls as the user reads and types it: `5` or `3-6`.
fn ball_range(params: &Params) -> String {
    let &Params {
        min_balls,
        max_balls,
        ..
    } = params;
    if min_balls == max_balls {
        min_balls.to_string()
    } else {
        format!("{min_balls}-{max_balls}")
    }
}

/// The size and the balls that a description of whole bytes lists, or `None`
/// if it is too short.
fn decode_desc(desc: &str) -> Option<([u8; 2], Vec<[u8; 2]>)> {
    let mut bytes = hex_to_bytes(desc, desc.len() / 2)?;
    let bits = 8 * bytes.len();
    deobfuscate_bitmap(&mut bytes, bits);
    let (pairs, _) = bytes.as_chunks::<2>();
    let (&size, balls) = pairs.split_first()?;
    Some((size, balls.to_vec()))
}

/// The status bar's text for a position.
fn status_text(state: &State, ui: &Ui) -> String {
    let marked = state.marked();
    let max_balls = state.params.max_balls;
    let mut text = if state.is_correct() {
        "CORRECT!".to_owned()
    } else if state.revealed {
        let (wrong, missed) = (state.wrong(), state.missed());
        format!("{wrong} wrong and {missed} missed balls.")
    } else if state.just_wrong {
        "Wrong! Guess again.".to_owned()
    } else if marked > max_balls {
        format!("{} too many balls marked.", marked - max_balls)
    } else if state.has_valid_count() {
        "Click button to verify guesses.".to_owned()
    } else {
        let dot = if state.params.min_balls == max_balls {
            ""
        } else {
            "."
        };
        format!(
            "Balls marked: {marked} / {}{dot}",
            ball_range(&state.params)
        )
    };
    if ui.errors != 0 {
        let s = if ui.errors > 1 { "s" } else { "" };
        let _ = write!(text, " ({} error{s})", ui.errors);
    }
    text
}

/// Draws the bevel around the arena and the lasers, which never changes.
fn draw_frame(dr: &mut Drawing<'_>, ds: &DrawState, params: &Params) {
    let ts = ds.tilesize;
    let (left, top) = (ds.coord(0) - 1, ds.coord(0) - 1);
    let (right, bottom) = (ds.coord(params.w + 2), ds.coord(params.h + 2));
    // Clockwise from the inner corner at the top left.
    let corners = [
        (left + ts, top + ts, Col::Highlight),
        (left + ts, top, Col::Highlight),
        (right - ts, top, Col::Lowlight),
        (right - ts, top + ts, Col::Highlight),
        (right, top + ts, Col::Lowlight),
        (right, bottom - ts, Col::Lowlight),
        (right - ts, bottom - ts, Col::Lowlight),
        (right - ts, bottom, Col::Lowlight),
        (left + ts, bottom, Col::Highlight),
        (left + ts, bottom - ts, Col::Lowlight),
        (left, bottom - ts, Col::Highlight),
        (left, top + ts, Col::Highlight),
    ];
    let ends = corners.iter().skip(1).chain(&corners);
    for (&(x1, y1, colour), &(x2, y2, _)) in corners.iter().zip(ends) {
        dr.line(x1, y1, x2, y2, colour);
    }
    dr.update(0, 0, ts * (params.w + 3), ts * (params.h + 3));
}

/// Draws an arena square, without its ball if `hidden`.
#[doc(alias = "draw_arena_tile")]
fn draw_square(
    dr: &mut Drawing<'_>,
    ds: &DrawState,
    (x, y): (i32, i32),
    look: SquareLook,
    revealed: bool,
    hidden: bool,
) {
    let SquareLook { square, cursor } = look;
    let ts = ds.tilesize;
    let (left, top) = (ds.coord(x), ds.coord(y));
    let background = if revealed {
        Col::Background
    } else if square.locked {
        Col::Lock
    } else {
        Col::Cover
    };
    dr.rect(left, top, ts, ts, background);
    dr.rect_outline(left, top, ts, ts, Col::Grid);

    let ball = if revealed && hidden {
        None
    } else if square.marked {
        Some(Col::Ball)
    } else {
        (revealed && square.ball).then_some(Col::Wrong)
    };
    let inside = ball.unwrap_or(background);
    let ring = match (cursor && ball.is_some(), revealed) {
        (false, _) => inside,
        (true, false) => Col::CursorBall,
        (true, true) => Col::Cursor,
    };
    let (cx, cy, radius) = (left + ts / 2, top + ts / 2, ds.ball_radius());
    dr.circle(cx, cy, radius - 1, Some(ring), ring);
    dr.circle(cx, cy, radius - 3, Some(inside), inside);
    if cursor && ball.is_none() {
        let colour = if revealed {
            Col::Cursor
        } else {
            Col::CursorSquare
        };
        draw_cursor(dr, ds, left, top, colour);
    }

    if revealed && square.marked && !square.ball {
        // A cross over the ball, from corner to corner.
        let (l, t) = (left + 3, top + 3);
        let (r, b) = (left + ts - 3, top + ts - 3);
        let down = [
            (l - 1, t + 1),
            (l + 1, t - 1),
            (r + 1, b - 1),
            (r - 1, b + 1),
        ];
        let up = [
            (r + 1, t + 1),
            (r - 1, t - 1),
            (l - 1, b - 1),
            (l + 1, b + 1),
        ];
        dr.polygon(&down, Some(Col::Cross), Col::Cross);
        dr.polygon(&up, Some(Col::Cross), Col::Cross);
    }
    dr.update(left, top, ts, ts);
}

/// Draws the square of a laser.
#[doc(alias = "draw_laser_tile")]
fn draw_laser(dr: &mut Drawing<'_>, ds: &DrawState, (x, y): (i32, i32), look: LaserLook) {
    let LaserLook {
        laser,
        highlighted,
        cursor,
    } = look;
    let ts = ds.tilesize;
    let (left, top) = (ds.coord(x), ds.coord(y));
    let (cx, cy) = (left + ts / 2, top + ts / 2);
    dr.rect(left, top, ts, ts, Col::Background);
    dr.rect_outline(left, top, ts, ts, Col::Grid);

    let result = match laser {
        Some(laser) => Some((laser.reading, laser.wrong, laser.omitted)),
        // C writes a ringed 0 when the highlighted laser's shot is undone.
        None => highlighted.then_some((Reading::Number(0), true, true)),
    };
    if let Some((reading, wrong, omitted)) = result {
        if wrong {
            let radius = ds.ring_radius();
            dr.circle(cx, cy, radius, Some(Col::Wrong), Col::Wrong);
            let inner = radius - ts / 16;
            dr.circle(cx, cy, inner, Some(Col::Background), Col::Wrong);
        }
        let colour = if highlighted {
            Col::TextFired
        } else if omitted {
            Col::Wrong
        } else {
            Col::Text
        };
        dr.text(
            cx,
            cy,
            FontType::Variable,
            ts / 2,
            Align::CENTRE,
            colour,
            &reading.to_string(),
        );
    }
    if cursor {
        draw_cursor(dr, ds, left, top, Col::Cursor);
    }
    dr.update(left, top, ts, ts);
}

/// Draws the button that checks the marks, or clears its corner.
fn draw_button(dr: &mut Drawing<'_>, ds: &DrawState, shown: bool, cursor: bool) {
    let ts = ds.tilesize;
    let corner = ds.coord(0);
    if shown {
        let ring = if cursor { Col::Cursor } else { Col::Ball };
        let radius = ds.ball_radius();
        let centre = corner + radius - 1;
        dr.clip(corner - 1, corner - 1, ts + 1, ts + 1);
        dr.circle(centre, centre, radius - 1, Some(ring), ring);
        dr.circle(centre, centre, radius - 3, Some(Col::Button), Col::Button);
        dr.unclip();
    } else {
        dr.rect(corner - 1, corner - 1, ts, ts, Col::Background);
    }
    dr.update(corner, corner, ts, ts);
}

/// Draws the cursor on a square without a ball.
#[doc(alias = "draw_square_cursor")]
fn draw_cursor(dr: &mut Drawing<'_>, ds: &DrawState, left: i32, top: i32, colour: Col) {
    let inset = ds.tilesize / 8;
    let size = ds.tilesize - 2 * inset;
    dr.rect_outline(left + inset, top + inset, size, size, colour);
}

#[cfg(test)]
mod tests {
    use proptest::prelude::*;

    use super::*;

    fn params(id: &str) -> Params {
        let mut p = BlackBox::default_params();
        BlackBox::decode_params(&mut p, id);
        p
    }

    /// A game with balls at these squares, counted from 1.
    fn game(id: &str, balls: &[(i32, i32)]) -> State {
        let p = params(id);
        let mut bytes = vec![p.w as u8, p.h as u8];
        bytes.extend(balls.iter().flat_map(|&(x, y)| [x as u8 - 1, y as u8 - 1]));
        let bits = 8 * bytes.len();
        obfuscate_bitmap(&mut bytes, bits);
        let desc = bytes_to_hex(&bytes);
        assert_eq!(BlackBox::validate_desc(&p, &desc), Ok(()));
        BlackBox::new_game(&mut GameCtx::new(), &p, &desc)
    }

    fn try_play(state: &State, text: &str) -> Option<State> {
        let mv = BlackBox::decode_move(state, text).ok()?;
        BlackBox::execute_move(&mut GameCtx::new(), state, &mv)
    }

    fn play(state: &State, moves: &str) -> State {
        moves.split(' ').fold(state.clone(), |state, text| {
            try_play(&state, text).unwrap_or_else(|| panic!("{text} is legal"))
        })
    }

    fn encode(mv: &Move) -> String {
        let mut s = String::new();
        BlackBox::encode_move(mv, &mut s);
        s
    }

    /// Presses a key with nothing drawn yet, so only for the keyboard.
    fn key(state: &State, ui: &mut Ui, key: CursorKey) -> MoveResult<Move> {
        let ds = BlackBox::new_drawstate(state);
        BlackBox::interpret_move(state, ui, &ds, 0, 0, Button::cursor(key))
    }

    fn readings(state: &State) -> String {
        let reading = |l: &Option<Laser>| l.map_or("-".to_owned(), |l| l.reading.to_string());
        let readings: Vec<_> = state.lasers.iter().map(reading).collect();
        readings.join(" ")
    }

    #[test]
    fn params_parse_like_c() {
        for (s, canonical) in [
            ("", "w8h8m5M5"),
            ("w10h6m4M7", "w10h6m4M7"),
            ("M7m4h6w10", "w10h6m4M7"),
            ("10x6", "w8h8m5M5"),
            ("w", "w0h8m5M5"),
            ("w-3h+4", "w-3h4m5M5"),
            ("xw3é", "w3h8m5M5"),
        ] {
            assert_eq!(BlackBox::encode_params(&params(s), true), canonical, "{s}");
        }
    }

    #[test]
    fn lasers_are_numbered_clockwise() {
        let p = params("w3h2");
        let at = |n| p.beam(n).map(Beam::position);
        assert_eq!(at(0), Some((1, 0)));
        assert_eq!(at(3), Some((4, 1)));
        assert_eq!(at(5), Some((3, 3)));
        assert_eq!(at(9), Some((0, 1)));
        assert_eq!(at(10), None);
        for n in 0..p.lasers() {
            let (x, y) = at(n).expect("a laser");
            assert_eq!(p.laser_at(x, y), Some(n));
        }
        for (x, y) in [(0, 0), (4, 0), (0, 3), (4, 3), (1, 1), (-1, 1), (1, 4)] {
            assert_eq!(p.laser_at(x, y), None, "({x}, {y})");
        }
    }

    /// Firing back from where a laser comes out gives the same path, in
    /// every layout of a small box. Showing the balls relies on it.
    #[test]
    fn lasers_are_reversible() {
        for (w, h) in [(2, 2), (3, 2), (3, 3), (4, 3)] {
            let p = params(&format!("w{w}h{h}"));
            for layout in 0..1_u32 << (w * h) {
                let trace = |n| p.trace(n, |i| layout >> i & 1 == 1);
                for n in 0..p.lasers() {
                    if let Outcome::Exit(exit) = trace(n) {
                        assert_eq!(trace(exit), Outcome::Exit(n), "{w}x{h} {layout:b}");
                    }
                }
            }
        }
    }

    #[test]
    fn lasers_hit_turn_and_come_back() {
        let state = game("w4h4m1M1", &[(2, 2)]);
        // Down column 1, turned away from the ball, and out on the left.
        let state = play(&state, "F0 F1 F3");
        assert_eq!(readings(&state), "1 H - 2 - - - - 2 - - - - - - 1");
        // Beside a ball on the edge, a laser can't enter at all.
        let state = play(&game("w4h4m1M1", &[(2, 1)]), "F0 F1 F2");
        assert_eq!(readings(&state), "R H R - - - - - - - - - - - - -");
        assert_eq!(try_play(&state, "F0"), None);
    }

    #[test]
    fn descriptions_validate_like_c() {
        let p = params("w4h4m1M2");
        let desc = |bytes: &[u8]| {
            let mut bytes = bytes.to_vec();
            let bits = 8 * bytes.len();
            obfuscate_bitmap(&mut bytes, bits);
            bytes_to_hex(&bytes)
        };
        let (length, corrupted) = (
            Err("Game description is wrong length"),
            Err("Game description is corrupted"),
        );
        for (desc, expected) in [
            (desc(&[4, 4, 0, 3]), Ok(())),
            // The same ball twice.
            (desc(&[4, 4, 1, 1, 1, 1]), Ok(())),
            (desc(&[4, 4]), length),
            (desc(&[4, 4, 0, 0, 1, 1, 2, 2]), length),
            (desc(&[4, 4, 0, 0, 1]), length),
            (String::new(), length),
            ("é".to_owned(), length),
            (desc(&[4, 5, 0, 0]), corrupted),
            (desc(&[4, 4, 4, 0]), corrupted),
            ("\0".repeat(8), corrupted),
        ] {
            let result = BlackBox::validate_desc(&p, &desc);
            let result = result.map_err(|e| e.message().to_owned());
            assert_eq!(result, expected.map_err(str::to_owned), "{desc:?}");
        }
    }

    /// C would look for a free square forever.
    #[test]
    fn a_maximum_above_the_arena_still_generates() {
        let p = params("w2h2m3M900000000");
        assert_eq!(BlackBox::validate_params(&p, true), Ok(()));
        let new = BlackBox::new_desc(&p, &mut RandomState::new(b"1"), false);
        assert_eq!(BlackBox::validate_desc(&p, &new.desc), Ok(()));
    }

    #[test]
    fn a_check_shows_one_laser_that_tells() {
        let start = game("w4h4m1M1", &[(2, 2)]);
        let mut ui = BlackBox::new_ui(None);
        // A laser already fired contradicts the mark.
        let state = play(&start, "F1 T4,4 R");
        assert!(state.just_wrong && !state.can_check());
        assert_eq!(state.lasers[1].map(|l| l.wrong), Some(true));
        assert_eq!(status_text(&state, &ui), "Wrong! Guess again.");
        // None does, so the check fires one, or both ends of its path.
        let state = play(&start, "T4,4 R");
        let shown = state.lasers.iter().flatten();
        assert!((1..=2).contains(&shown.clone().count()));
        assert!(shown.clone().all(|l| l.omitted && !l.wrong));
        // The next move takes the marks off the lasers, not the lasers.
        let next = play(&state, "LB1,1");
        assert!(next.lasers.iter().flatten().all(|l| !l.omitted));
        assert_eq!(readings(&next), readings(&state));

        // Only a move the player makes counts as an error, not a redo.
        ui.new_move = true;
        BlackBox::changed_state(&mut ui, &start, &state);
        BlackBox::changed_state(&mut ui, &start, &state);
        assert_eq!(BlackBox::encode_ui(&ui).as_deref(), Some("E1"));
        assert_eq!(status_text(&state, &ui), "Wrong! Guess again. (1 error)");
    }

    #[test]
    fn the_right_marks_win() {
        let start = game("w4h4m1M1", &[(2, 2)]);
        let mut ui = BlackBox::new_ui(None);
        assert_eq!(status_text(&start, &ui), "Balls marked: 0 / 1");
        assert_eq!(try_play(&start, "R"), None);
        let won = play(&start, "T2,2 R");
        assert_eq!(BlackBox::status(&won), GameStatus::Won);
        assert_eq!(status_text(&won, &ui), "CORRECT!");
        assert!(BlackBox::flash_length(&start, &won, 1, &mut ui) > 0.0);
        assert!(BlackBox::flash_length(&won, &start, -1, &mut ui) <= 0.0);
        assert_eq!(try_play(&won, "T1,1"), None);

        let lost = play(&start, "T1,1 S");
        assert_eq!(BlackBox::status(&lost), GameStatus::Lost);
        assert_eq!(status_text(&lost, &ui), "1 wrong and 1 missed balls.");
    }

    #[test]
    fn line_locks_go_by_the_majority() {
        let start = game("w3h3m1M1", &[(1, 1)]);
        let locked = |state: &State| {
            let locks = state.squares.iter().map(|s| u8::from(s.locked).to_string());
            locks.collect::<String>()
        };
        let state = play(&start, "LB2,1 LC2");
        assert_eq!(locked(&state), "010010010");
        assert_eq!(locked(&play(&state, "LC2")), "000000000");
        assert_eq!(locked(&play(&state, "LR3")), "010010111");
    }

    #[test]
    fn the_cursor_reaches_the_button_only_when_it_is_there() {
        let start = game("w2h2m1M1", &[(1, 1)]);
        let mut ui = BlackBox::new_ui(None);
        assert_eq!(key(&start, &mut ui, CursorKey::Up), MoveResult::UiUpdate);
        assert_eq!(key(&start, &mut ui, CursorKey::Left), MoveResult::Unused);
        assert_eq!((ui.x, ui.y), (1, 0));
        let select = Button::cursor(CursorKey::Select);
        let label = |ui: &Ui, state| BlackBox::current_key_label(ui, state, select);
        assert_eq!(label(&ui, &start), Some("Fire"));

        let marked = play(&start, "T1,1");
        assert_eq!(key(&marked, &mut ui, CursorKey::Left), MoveResult::UiUpdate);
        assert_eq!(label(&ui, &marked), Some("Check"));
        assert_eq!(
            key(&marked, &mut ui, CursorKey::Select),
            MoveResult::Move(Move::Check)
        );
        assert_eq!((ui.x, ui.y), (1, 1));
    }

    #[test]
    fn moves_decode_like_c() {
        let state = game("w3h2m1M1", &[(1, 1)]);
        for (text, canonical) in [
            ("T3,2", Some("T3,2")),
            ("T 1, +1x", Some("T1,1")),
            ("T4,1", None),
            ("T1", None),
            ("T1 ,1", None),
            ("LB1,2", Some("LB1,2")),
            ("LB0,1", None),
            ("LC3", Some("LC3")),
            ("LC4", None),
            ("LR2", Some("LR2")),
            ("LR3", None),
            ("L", None),
            ("LX1", None),
            ("F09", Some("F9")),
            ("F10", None),
            ("F-1", None),
            ("Rest", Some("R")),
            ("S", Some("S")),
            ("S ", None),
            ("", None),
        ] {
            let decoded = BlackBox::decode_move(&state, text).ok();
            assert_eq!(
                decoded.as_ref().map(encode).as_deref(),
                canonical,
                "{text:?}"
            );
        }
    }

    #[test]
    fn the_dialog_reads_one_number_or_a_range() {
        for (text, expected) in [
            ("5", (5, 5)),
            ("3-6", (3, 6)),
            ("3- 6", (3, 6)),
            ("3--6", (3, -6)),
            ("3 - 6", (3, 3)),
            ("3-", (3, 3)),
            ("x", (0, 0)),
        ] {
            let mut config = BlackBox::configure(&params("")).expect("a dialog");
            config[2] = ConfigItem::string("No. of balls", text.to_owned());
            let p = BlackBox::custom_params(&config).expect("text fields");
            assert_eq!((p.min_balls, p.max_balls), expected, "{text:?}");
        }
    }

    proptest! {
        /// Untrusted text never panics, nor does drawing what it did.
        #[test]
        fn untrusted_text_never_panics(
            desc in "[0-9a-f]{8}|[0-9a-f]{0,14}|\\PC{0,9}",
            balls in prop::collection::vec((1..=3_i32, 1..=2_i32), 1..=3),
            moves in prop::collection::vec("[TF][0-9],?[0-9]|L[BCR][0-4](,[0-3])?|[RS]|\\PC{0,8}", 0..12),
            ui_text in "E-?[0-9]{0,12}|\\PC{0,8}",
            flash in 0.0..1.0_f32,
        ) {
            let p = params("w3h2m1M3");
            let mut state = game("w3h2m1M3", &balls);
            if BlackBox::validate_desc(&p, &desc).is_ok() {
                state = BlackBox::new_game(&mut GameCtx::new(), &p, &desc);
            }
            let mut ui = BlackBox::new_ui(None);
            BlackBox::decode_ui(&mut ui, &ui_text, &state);
            let mut ds = BlackBox::new_drawstate(&state);
            BlackBox::set_size(&mut ds, &p, 32);
            for text in moves {
                key(&state, &mut ui, CursorKey::Select);
                let Ok(mv) = BlackBox::decode_move(&state, &text) else { continue };
                prop_assert_eq!(BlackBox::decode_move(&state, &encode(&mv)), Ok(mv));
                let next = BlackBox::execute_move(&mut GameCtx::new(), &state, &mv);
                let Some(next) = next else { continue };
                BlackBox::changed_state(&mut ui, &state, &next);
                let mut api = puzzles_core::drawing::NullDrawing;
                let mut dr = Drawing::new(&mut api);
                BlackBox::redraw(&mut dr, &mut ds, None, &next, 1, &ui, 0.1, flash);
                state = next;
            }
        }
    }
}
