//! Port of `third_party/puzzles-c/hat.c` (upstream 616da16).
//!
//! The tiling with hats, by *combinatorial coordinates*. A hat consists of eight kites.
//! One to four hats form a metatile, which is a part of a larger metatile, and so on. The
//! list of these says where in the infinite tiling a kite is, and tables tell how the list
//! changes on the way to a neighbour. Simon Tatham describes the method at
//! <https://www.chiark.greenend.org.uk/~sgtatham/quasiblog/aperiodic-tilings/>.

mod tables;

use std::fmt::Write;

use super::Grid;
use super::aperiodic::choose;
use super::builder::{Builder, Place};
use crate::game::GameError;
use crate::random::RandomState;
use Metatile::{F, H, P, T};
use tables::{children, kite_map, metatile_map};

const TILE_SIZE: i32 = 32;

/// How much work one step may be.
///
/// No description is known that needs more than 100, but nothing proves that there is none,
/// and C would never return then.
const MAX_ATTEMPTS: u32 = 1 << 16;

/// A group of hats, or of smaller metatiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Metatile {
    H,
    T,
    P,
    F,
}

impl Metatile {
    const fn letter(self) -> char {
        match self {
            H => 'H',
            T => 'T',
            P => 'P',
            F => 'F',
        }
    }

    const fn hats(self) -> u8 {
        match self {
            H => 4,
            T => 1,
            P | F => 2,
        }
    }

    /// How common it is in the tiling.
    const fn weight(self) -> u32 {
        match self {
            H => 10_000_000,
            T => 1_458_980,
            P => 7_082_039,
            F => 11_458_980,
        }
    }

    /// The larger metatiles that this can be in, and at which place.
    ///
    /// Some have it at more places, which it shares with another metatile.
    #[doc(alias = "possible_parents")]
    const fn parents(self) -> &'static [(Self, u8)] {
        match self {
            H => &[
                (H, 0),
                (H, 1),
                (H, 2),
                (T, 0),
                (P, 0),
                (P, 1),
                (F, 0),
                (F, 1),
            ],
            T => &[(H, 3)],
            P => &[(H, 4), (H, 5), (H, 6), (P, 4), (F, 3)],
            F => &[
                (H, 8),
                (H, 9),
                (H, 12),
                (P, 5),
                (P, 10),
                (F, 6),
                (F, 8),
                (F, 10),
            ],
        }
    }
}

/// The metatiles that a hat can be in, and which of their hats it is.
const HATS: [(Metatile, u8); 9] = [
    (H, 0),
    (H, 1),
    (H, 2),
    (H, 3),
    (T, 0),
    (P, 0),
    (P, 1),
    (F, 0),
    (F, 1),
];

/// A step from a kite to one beside it, seen from the kite's sharp corner.
///
/// The first two go around that corner, and the others around the opposite one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    Left,
    Right,
    ForwardLeft,
    ForwardRight,
}

/// A point on the grid of kites: the first number to the right, and the second one 60°
/// to the left of that.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Point(i32, i32);

impl Point {
    /// The fourth corner of a parallelogram, opposite to `corner`.
    const fn opposite(self, other: Self, corner: Self) -> Self {
        Self(self.0 + other.0 - corner.0, self.1 + other.1 - corner.1)
    }
}

/// The corners of a kite in the plane.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Kite {
    /// The sharp corner, where six kites meet.
    centre: Point,
    left: Point,
    right: Point,
    /// The wide corner, where three kites meet.
    outer: Point,
}

impl Kite {
    #[doc(alias = "kite_step")]
    const fn step(self, step: Step) -> Self {
        let Self {
            centre,
            left,
            right,
            outer,
        } = self;
        match step {
            Step::Left => Self {
                centre,
                left: centre.opposite(left, right),
                right: left,
                outer: left.opposite(left, outer),
            },
            Step::Right => Self {
                centre,
                left: right,
                right: centre.opposite(right, left),
                outer: right.opposite(right, outer),
            },
            Step::ForwardLeft => Self {
                centre: left.opposite(left, centre),
                left: right.opposite(left, centre),
                right: left,
                outer,
            },
            Step::ForwardRight => Self {
                centre: right.opposite(right, centre),
                left: right,
                right: left.opposite(right, centre),
                outer,
            },
        }
    }

    /// The corners of the hat whose first kite this is, clockwise.
    fn hat(mut self, is_reflected: bool) -> [Point; 14] {
        if is_reflected {
            // The steps go the other way then.
            (self.left, self.right) = (self.right, self.left);
        }
        let second = self.step(Step::Left).step(Step::ForwardRight);
        let third = second.step(Step::Right);
        let fourth = third.step(Step::ForwardLeft);
        let sixth = fourth.step(Step::Right).step(Step::Right);
        let last = sixth.step(Step::Right);
        let mut corners = [
            self.centre,
            self.right,
            self.outer,
            self.left,
            second.centre,
            third.right,
            third.outer,
            fourth.left,
            fourth.centre,
            last.right,
            last.outer,
            last.left,
            sixth.outer,
            sixth.left,
        ];
        if is_reflected {
            corners.reverse();
        }
        corners
    }
}

/// A metatile that a kite is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Level {
    kind: Metatile,
    /// Its place in the next larger metatile. It has no meaning in the last level.
    index: u8,
}

/// Where in the infinite tiling a kite is.
#[doc(alias = "HatCoords")]
#[derive(Clone, Debug, PartialEq, Eq)]
struct Spot {
    /// Which of the hat's kites it is.
    kite: u8,
    /// Which of the metatile's hats it is in.
    hat: u8,
    /// The metatile, and the larger ones around it. There is always one.
    levels: Vec<Level>,
}

impl Spot {
    #[doc(alias = "grid_desc_to_hat_params")]
    #[doc(alias = "hat_tiling_params_invalid")]
    fn parse(desc: &str) -> Result<Self, GameError> {
        let mut rest = desc.as_bytes();
        let mut numbers = Vec::new();
        while rest.first().is_some_and(u8::is_ascii_digit) {
            let count = rest.iter().take_while(|b| b.is_ascii_digit()).count();
            let (digits, after) = rest.split_at(count);
            rest = after
                .strip_prefix(b",")
                .ok_or(GameError::new("expected ',' in grid description"))?;
            if count > 2 {
                return Err(GameError::new("too-large coordinate in grid description"));
            }
            numbers.push(digits.iter().fold(0, |n, digit| 10 * n + (digit - b'0')));
        }
        // As in C, anything may follow the letter.
        let letter = rest.first().copied();
        let last = [H, T, P, F]
            .into_iter()
            .find(|kind| letter == Some(kind.letter() as u8))
            .ok_or(GameError::new("invalid character in grid description"))?;

        let [kite, hat, places @ ..] = numbers.as_slice() else {
            return Err(TOO_SHORT);
        };
        if places.is_empty() {
            return Err(TOO_SHORT);
        }
        if *kite >= 8 {
            let message = "Grid parameters contain an invalid kite index";
            return Err(GameError::new(message));
        }
        let mut levels = vec![Level {
            kind: last,
            index: 0,
        }];
        let mut kind = last;
        for &index in places.iter().rev() {
            let child = children(kind).get(usize::from(index));
            kind = *child.ok_or(GameError::new(
                "Grid parameters contain an invalid metatile index",
            ))?;
            levels.push(Level { kind, index });
        }
        levels.reverse();
        if *hat >= kind.hats() {
            let message = "Grid parameters contain an invalid hat index";
            return Err(GameError::new(message));
        }
        Ok(Self {
            kite: *kite,
            hat: *hat,
            levels,
        })
    }

    #[doc(alias = "hatctx_init_random")]
    fn random(rng: &mut RandomState) -> Self {
        // C has the weight of a P for the hat in a T.
        let weight = |(kind, _): (Metatile, u8)| if kind == T { P } else { kind }.weight();
        let (kind, hat) = choose(&HATS, weight, rng).unwrap_or(HATS[0]);
        Self {
            kite: rng.upto(8) as u8,
            hat,
            levels: vec![Level { kind, index: 0 }],
        }
    }

    /// Whether this is in a hat that is turned over.
    fn is_reflected(&self) -> bool {
        self.levels[0].kind == H && self.hat == 3
    }
}

const TOO_SHORT: GameError = GameError::new("Grid parameters require at least three coordinates");

/// Finds the neighbours of kites.
#[doc(alias = "HatContext")]
struct Walker<'a> {
    /// The levels of the first kite. All others have the same ones further up, so that
    /// what was once chosen stays so.
    levels: Vec<Level>,
    /// Chooses levels that aren't known yet. Without it, the first possible one is taken.
    rng: Option<&'a mut RandomState>,
    /// How much work the current step was.
    attempts: u32,
}

impl Walker<'_> {
    const fn new(levels: Vec<Level>, rng: Option<&mut RandomState>) -> Walker<'_> {
        Walker {
            levels,
            rng,
            attempts: 0,
        }
    }

    /// Gives a kite at least `count` levels.
    #[doc(alias = "hatctx_extend_coords")]
    fn extend(&mut self, levels: &mut Vec<Level>, count: usize) {
        while self.levels.len() < count
            && let Some(last) = self.levels.last_mut()
        {
            let parents = last.kind.parents();
            let chosen = self
                .rng
                .as_mut()
                .and_then(|rng| choose(parents, |(kind, _)| kind.weight(), rng));
            let (kind, index) = chosen.unwrap_or(parents[0]);
            last.index = index;
            self.levels.push(Level { kind, index: 0 });
        }
        let known = levels.len();
        if known < count {
            levels[known - 1].index = self.levels[known - 1].index;
            levels.extend_from_slice(&self.levels[known..count]);
        }
    }

    /// Goes to the kite beside a kite.
    ///
    /// `None` if that is too much work.
    #[doc(alias = "hatctx_step")]
    fn step(&mut self, spot: &mut Spot, step: Step) -> Option<()> {
        self.attempts = 0;
        // Say in other ways where the kite is, up to a higher and higher level, until it
        // is in the same metatile as its neighbour.
        let mut height = 0;
        while !self.try_step(spot, step, height)? {
            height += 1;
        }
        Some(())
    }

    /// Tries a step, with other ways to say where the lowest `height` levels are.
    ///
    /// The spot doesn't change if there is no such step. `None` if it is too much work.
    #[doc(alias = "try_step_coords_metamap")]
    #[doc(alias = "try_step_coords_kitemap")]
    fn try_step(&mut self, spot: &mut Spot, step: Step, height: usize) -> Option<bool> {
        self.attempts += 1;
        if self.attempts > MAX_ATTEMPTS {
            return None;
        }
        self.extend(&mut spot.levels, height + 2);
        if height == 0 {
            let parent = spot.levels[1].kind;
            let hat = 4 * usize::from(spot.levels[0].index) + usize::from(spot.hat);
            let kite = 4 * usize::from(spot.kite) + step as usize;
            let new = *kite_map(parent).get(hat)?.get(kite)?;
            if new == 0xFFF {
                return Some(false);
            }
            let index = (new & 0xF) as u8;
            spot.kite = (new >> 8) as u8;
            spot.hat = (new >> 4 & 0xF) as u8;
            spot.levels[0] = Level {
                kind: *children(parent).get(usize::from(index))?,
                index,
            };
            return Some(true);
        }

        let low = height - 1;
        let original = [spot.levels[low], spot.levels[height]];
        let parent = spot.levels[height + 1].kind;
        let [mut place, mut parent_place] = original.map(|level| level.index);
        loop {
            if self.try_step(spot, step, low)? {
                return Some(true);
            }
            let map = metatile_map(parent).get(usize::from(parent_place))?;
            let new = *map.get(usize::from(place))?;
            (place, parent_place) = (new >> 4, new & 0xF);
            if [place, parent_place] == original.map(|level| level.index) {
                // These were all ways.
                [spot.levels[low], spot.levels[height]] = original;
                return Some(false);
            }
            let kind = *children(parent).get(usize::from(parent_place))?;
            spot.levels[height] = Level {
                kind,
                index: parent_place,
            };
            spot.levels[low] = Level {
                kind: *children(kind).get(usize::from(place))?,
                index: place,
            };
        }
    }

    /// Goes to all kites of the grid, starting in the top left corner.
    ///
    /// `None` if a step is too much work.
    #[doc(alias = "hat_kiteenum_next")]
    fn visit(
        &mut self,
        spot: Spot,
        w: i32,
        h: i32,
        mut report: impl FnMut(Kite, &Spot),
    ) -> Option<()> {
        use Step::{ForwardRight, Left, Right};
        let first = Kite {
            centre: Point(0, 0),
            left: Point(0, 3),
            right: Point(3, 0),
            outer: Point(2, 2),
        };
        report(first, &spot);
        let mut last = (first, spot);
        let mut one_before = last.clone();
        let mut go = |step, is_from_last: bool| {
            let (kite, mut spot) = if is_from_last { &last } else { &one_before }.clone();
            self.step(&mut spot, step)?;
            let kite = kite.step(step);
            report(kite, &spot);
            one_before = std::mem::replace(&mut last, (kite, spot));
            Some(())
        };
        // Each row has two lines of kites. The first one goes to the right, and the second
        // one back to the left.
        for y in 0..h {
            if y % 2 == 0 {
                if y > 0 {
                    go(Left, true)?;
                }
                go(ForwardRight, true)?;
                for _ in 1..w {
                    go(Right, true)?;
                    go(Right, true)?;
                    go(ForwardRight, true)?;
                }
                // The last kite of the next line isn't beside this one, so it is second.
                go(ForwardRight, true)?;
                go(Left, true)?;
                go(Right, false)?;
                for _ in 1..w {
                    go(ForwardRight, true)?;
                    go(Right, true)?;
                    go(Right, true)?;
                }
            } else {
                go(Right, true)?;
                go(Right, true)?;
                go(Right, true)?;
                for _ in 1..w {
                    go(ForwardRight, true)?;
                    go(Right, true)?;
                    go(Right, true)?;
                }
                go(ForwardRight, false)?;
                go(ForwardRight, true)?;
                for _ in 1..w {
                    go(Right, true)?;
                    go(Right, true)?;
                    go(ForwardRight, true)?;
                }
            }
        }
        Some(())
    }
}

/// Makes a random description of a grid.
#[doc(alias = "hat_tiling_randomise")]
pub(super) fn new_desc(w: i32, h: i32, rng: &mut RandomState) -> String {
    let spot = Spot::random(rng);
    let mut desc = format!("{},{},", spot.kite, spot.hat);
    // Going over the whole grid finds out how many levels it needs.
    let mut walker = Walker::new(spot.levels.clone(), Some(rng));
    // Random levels lead everywhere, so that this doesn't fail.
    let _ = walker.visit(spot, w, h, |_, _| ());
    if let Some((last, levels)) = walker.levels.split_last() {
        for level in levels {
            // Writing to a string can't fail.
            let _ = write!(desc, "{},", level.index);
        }
        desc.push(last.kind.letter());
    }
    desc
}

/// Checks a description without making its grid.
#[doc(alias = "grid_validate_desc_hats")]
pub(super) fn validate_desc(desc: &str) -> Result<(), GameError> {
    Spot::parse(desc).map(drop)
}

/// Makes the grid of a description.
#[doc(alias = "hat_tiling_generate")]
#[doc(alias = "grid_new_hats")]
pub(super) fn build(w: i32, h: i32, desc: &str) -> Result<Grid, GameError> {
    let spot = Spot::parse(desc)?;
    let mut builder = Builder::default();
    let mut walker = Walker::new(spot.levels.clone(), None);
    let is_done = walker.visit(spot, w, h, |kite, spot| {
        if spot.kite != 0 {
            return;
        }
        let corners = kite.hat(spot.is_reflected());
        // In units of half a kite's long side, and half its short side.
        let corners = corners.map(|Point(x, y)| ((x * 2 + y) / 3, y));
        let is_inside = |&(x, y): &Place| (0..=4 * w).contains(&x) && (0..=6 * h).contains(&y);
        if corners.iter().all(is_inside) {
            builder.face((0, 0), &corners.map(|(x, y)| (14 * x, 8 * y)));
        }
    });
    is_done.ok_or(GameError::new(
        "Grid parameters contain too many coordinates",
    ))?;
    builder.trim();
    builder.finish(TILE_SIZE)
}

#[cfg(test)]
mod tests {
    use super::*;
    use Step::{ForwardLeft, ForwardRight, Left, Right};

    fn step(from: &str, step: Step) -> Spot {
        let mut spot = Spot::parse(from).unwrap();
        let mut walker = Walker::new(spot.levels.clone(), None);
        walker.step(&mut spot, step).unwrap();
        spot
    }

    /// Those of upstream's `hat-test --test`.
    #[test]
    fn steps_match_upstream_tests() {
        let tests = [
            // Within a hat.
            ("6,2,1,H", Left, "5,2,1,H"),
            ("6,2,1,H", Right, "7,2,1,H"),
            ("5,2,1,H", ForwardLeft, "2,2,1,H"),
            ("5,2,1,H", ForwardRight, "1,2,1,H"),
            // To another hat, which can be in another type of metatile.
            ("6,2,1,H", ForwardLeft, "3,0,0,H"),
            ("7,2,1,H", ForwardRight, "4,0,3,H"),
            // Out of the larger metatile.
            ("6,0,2,3,P", ForwardRight, "7,1,1,0,P"),
        ];
        for (from, direction, to) in tests {
            let expected = Spot::parse(to).unwrap();
            assert_eq!(step(from, direction), expected, "{from} {direction:?}");
        }
    }

    /// A step to a neighbour and back leads to the same kite, in the plane and in the
    /// tiling. There it can have another name, but the hat's shape says which it is.
    #[test]
    fn steps_can_be_undone() {
        let mut rng = RandomState::new(b"steps");
        for _ in 0..50 {
            let mut spot = Spot::random(&mut rng);
            let mut choices = rng.clone();
            let mut walker = Walker::new(spot.levels.clone(), Some(&mut rng));
            for _ in 0..200 {
                let steps = [
                    (Left, Right),
                    (Right, Left),
                    (ForwardLeft, ForwardRight),
                    (ForwardRight, ForwardLeft),
                ];
                let (there, back) = steps[choices.upto(4) as usize];
                let before = spot.clone();
                walker.step(&mut spot, there).unwrap();
                let mut again = spot.clone();
                walker.step(&mut again, back).unwrap();
                assert_eq!(again.kite, before.kite, "{before:?} {there:?}");
                assert_eq!(
                    again.is_reflected(),
                    before.is_reflected(),
                    "{before:?} {there:?}"
                );
            }
        }
    }

    #[test]
    fn six_steps_go_around_a_corner() {
        let first = Kite {
            centre: Point(0, 0),
            left: Point(0, 3),
            right: Point(3, 0),
            outer: Point(2, 2),
        };
        let around = |direction, count| (0..count).fold(first, |kite, _| kite.step(direction));
        assert_eq!(around(Left, 6), first);
        assert_eq!(around(Right, 6), first);
        assert_eq!(around(ForwardLeft, 3), first);
        assert_eq!(around(ForwardRight, 3), first);
    }
}
