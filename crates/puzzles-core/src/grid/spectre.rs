//! Port of `third_party/puzzles-c/spectre.c` (upstream 616da16).
//!
//! The tiling with spectres, by *combinatorial coordinates*. One or two spectres form a
//! hexagon, which is a part of a larger hexagon, and so on. The list of these says where in
//! the infinite tiling a spectre is, and tables tell how the list changes on the way to a
//! neighbour. Simon Tatham describes the method at
//! <https://www.chiark.greenend.org.uk/~sgtatham/quasiblog/aperiodic-tilings/>.

mod tables;

use std::collections::{HashSet, VecDeque};
use std::ops::{Add, Mul, Sub};

use super::Grid;
use super::aperiodic::{Length, choose};
use super::builder::Builder;
use crate::game::GameError;
use crate::random::RandomState;
use tables::{SPECTRES, Tables, tables};

const TILE_SIZE: i32 = 32;
/// Side of a cell, in halves of a spectre's side.
const CELL: i32 = 7;
/// Pixels for half a spectre's side.
const UNIT: i32 = 8;

/// The nine types of hexagon.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hex {
    G,
    D,
    J,
    L,
    X,
    P,
    S,
    F,
    Y,
}

impl Hex {
    const ALL: [Self; 9] = [
        Self::G,
        Self::D,
        Self::J,
        Self::L,
        Self::X,
        Self::P,
        Self::S,
        Self::F,
        Self::Y,
    ];

    const fn letter(self) -> char {
        match self {
            Self::G => 'G',
            Self::D => 'D',
            Self::J => 'J',
            Self::L => 'L',
            Self::X => 'X',
            Self::P => 'P',
            Self::S => 'S',
            Self::F => 'F',
            Self::Y => 'Y',
        }
    }

    /// How common it is in the tiling.
    const fn weight(self) -> u32 {
        match self {
            Self::G | Self::D | Self::S => 10_000_000,
            Self::J | Self::L => 1_270_167,
            Self::X | Self::P => 7_459_667,
            Self::F => 17_459_667,
            Self::Y => 13_810_500,
        }
    }

    const fn tables(self) -> &'static Tables {
        tables(self)
    }

    /// The smaller hexagon at a place in this one.
    fn child(self, index: u8) -> Option<Self> {
        self.tables().children.get(usize::from(index)).copied()
    }
}

/// What is on the other side of an edge.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Step {
    /// Another part of the same hexagon, at one of its edges.
    Inside(u8, u8),
    /// The outside of the hexagon, beyond one of its edges. The second number counts the
    /// parts along that edge.
    Outside(u8, u8),
}

/// A point in the plane, as a complex number: the sum of these times 1, t, t² and t³,
/// where t is a twelfth of a turn. A spectre's side is 1.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Point([i32; 4]);

impl Point {
    /// The direction after a number of twelfths of a turn.
    #[doc(alias = "point_rot")]
    fn turn(twelfths: i32) -> Self {
        (0..twelfths.rem_euclid(12)).fold(Self([1, 0, 0, 0]), |p, _| p.turned())
    }

    /// Turns by a twelfth, where t⁴ = t² - 1.
    const fn turned(self) -> Self {
        let [a, b, c, d] = self.0;
        Self([-d, a, b + d, c])
    }

    /// How far to the right it is, in halves.
    const fn x(self) -> Length<3> {
        let [a, b, c, _] = self.0;
        Length(2 * a + c, b)
    }

    /// How far down it is, in halves.
    const fn y(self) -> Length<3> {
        let [_, b, c, d] = self.0;
        Length(-(2 * d + b), -c)
    }
}

impl Add for Point {
    type Output = Self;

    fn add(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] + other.0[i]))
    }
}

impl Sub for Point {
    type Output = Self;

    fn sub(self, other: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] - other.0[i]))
    }
}

impl Mul for Point {
    type Output = Self;

    fn mul(self, other: Self) -> Self {
        let scaled = |by: i32| Self(self.0.map(|n| n * by));
        let [a, b, c, d] = other.0.map(scaled);
        ((d.turned() + c).turned() + b).turned() + a
    }
}

/// A hexagon that a spectre is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Level {
    kind: Hex,
    /// Its place in the next larger hexagon. It has no meaning in the last level.
    index: u8,
}

/// Where in the infinite tiling a spectre is.
#[doc(alias = "SpectreCoords")]
#[derive(Clone, Debug, PartialEq, Eq)]
struct Spot {
    /// Which of the hexagon's spectres it is.
    index: u8,
    /// The hexagon, and the larger ones around it. There is always one.
    levels: Vec<Level>,
}

/// Where the first spectre is: what a grid description says.
#[doc(alias = "SpectrePatchParams")]
struct Start {
    /// The direction of the first spectre's first side, in twelfths of a turn.
    direction: u8,
    spot: Spot,
}

impl Start {
    #[doc(alias = "grid_desc_to_spectre_params")]
    #[doc(alias = "spectre_tiling_params_invalid")]
    fn parse(desc: &str) -> Result<Self, GameError> {
        let (&first, rest) = desc
            .as_bytes()
            .split_first()
            .ok_or(GameError::new("empty grid description"))?;
        let direction = match first {
            b'0'..=b'9' => first - b'0',
            b'A' | b'B' => first - b'A' + 10,
            _ => {
                let message = "expected digit or A,B at start of grid description";
                return Err(GameError::new(message));
            }
        };
        let (last, numbers) = rest.split_last().unzip();
        let numbers = numbers.unwrap_or_default().iter();
        let numbers = numbers.map(|b| b.is_ascii_digit().then(|| b - b'0'));
        let numbers = numbers.collect::<Option<Vec<_>>>();
        let numbers = numbers.ok_or(GameError::new("expected digit in grid description"))?;
        let Some((&index, places)) = numbers.split_first() else {
            let message = "expected at least one numeric coordinate";
            return Err(GameError::new(message));
        };
        let last = last.map(|&letter| char::from(letter));
        let last = Hex::ALL.into_iter().find(|hex| last == Some(hex.letter()));
        let mut kind = last.ok_or(GameError::new("invalid final hexagon type"))?;

        let out_of_range = GameError::new("coordinate out of range");
        let mut levels = vec![Level { kind, index: 0 }];
        for &index in places.iter().rev() {
            kind = kind.child(index).ok_or_else(|| out_of_range.clone())?;
            levels.push(Level { kind, index });
        }
        levels.reverse();
        if usize::from(index) >= kind.tables().spectre_steps.len() {
            return Err(out_of_range);
        }
        Ok(Self {
            direction,
            spot: Spot { index, levels },
        })
    }

    #[doc(alias = "spectrectx_init_random")]
    fn random(rng: &mut RandomState) -> Self {
        let chosen = choose(&SPECTRES, |(kind, _)| kind.weight(), rng);
        let (kind, index) = chosen.unwrap_or(SPECTRES[0]);
        // The second spectre of a hexagon, which is rare, lies between the directions of
        // all others. So most of them have one of six directions, with their heads up.
        let direction = rng.upto(6) as u8 * 2 + index;
        Self {
            direction,
            spot: Spot {
                index,
                levels: vec![Level { kind, index: 0 }],
            },
        }
    }
}

/// Finds the neighbours of spectres.
#[doc(alias = "SpectreContext")]
struct Walker<'a> {
    /// The levels of the first spectre. All others have the same ones further up, so that
    /// what was once chosen stays so.
    levels: Vec<Level>,
    /// Chooses levels that aren't known yet.
    rng: Option<&'a mut RandomState>,
    /// The same for descriptions with too few levels.
    spare: Option<RandomState>,
}

impl Walker<'_> {
    const fn new(levels: Vec<Level>, rng: Option<&mut RandomState>) -> Walker<'_> {
        Walker {
            levels,
            rng,
            spare: None,
        }
    }

    /// Gives a spectre at least `count` levels.
    #[doc(alias = "spectrectx_extend_coords")]
    fn extend(&mut self, levels: &mut Vec<Level>, count: usize) {
        while self.levels.len() < count
            && let Some(last) = self.levels.last_mut()
        {
            let rng = match &mut self.rng {
                Some(rng) => rng,
                None => self.spare.get_or_insert_with(|| RandomState::new(b"dummy")),
            };
            let parents = last.kind.tables().parents;
            let chosen = choose(parents, |(kind, _)| kind.weight(), rng);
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

    /// Goes to the hexagon at an edge of a spectre's hexagon. Returns which edge of the new
    /// hexagon that is.
    #[doc(alias = "spectrectx_step_hex")]
    fn step_hex(&mut self, levels: &mut Vec<Level>, mut edge: u8) -> Option<u8> {
        // Go up until both have the same larger hexagon.
        let mut parts = Vec::new();
        let mut index = loop {
            let height = parts.len();
            self.extend(levels, height + 2);
            let steps = levels[height + 1].kind.tables().hex_steps;
            let steps = steps.get(usize::from(levels[height].index))?;
            match *steps.get(usize::from(edge))? {
                Step::Inside(index, its_edge) => {
                    edge = its_edge;
                    break index;
                }
                Step::Outside(its_edge, part) => {
                    parts.push(part);
                    edge = its_edge;
                }
            }
        };
        loop {
            let height = parts.len();
            let parent = levels[height + 1].kind;
            levels[height] = Level {
                kind: parent.child(index)?,
                index,
            };
            let Some(part) = parts.pop() else {
                return Some(edge);
            };
            let hexes_at = &levels[height].kind.tables().hexes_at;
            (index, edge) = part_at(hexes_at, edge, part)?;
        }
    }

    /// Goes to the spectre at an edge of a spectre. Returns which edge of the new spectre
    /// that is.
    #[doc(alias = "spectrectx_step")]
    fn step(&mut self, spot: &mut Spot, edge: u8) -> Option<u8> {
        let steps = spot.levels[0].kind.tables().spectre_steps;
        let steps = steps.get(usize::from(spot.index))?;
        let mut step = *steps.get(usize::from(edge))?;
        loop {
            match step {
                Step::Inside(index, its_edge) => {
                    spot.index = index;
                    return Some(its_edge);
                }
                Step::Outside(its_edge, part) => {
                    let edge = self.step_hex(&mut spot.levels, its_edge)?;
                    let spectres_at = &spot.levels[0].kind.tables().spectres_at;
                    step = part_at(spectres_at, edge, part)?;
                }
            }
        }
    }

    /// Goes to all spectres in a rectangle around the middle, and reports each once.
    ///
    /// `None` if a spectre has no neighbour, which valid levels always have.
    #[doc(alias = "spectrectx_generate")]
    fn visit(
        &mut self,
        start: &Start,
        (w, h): (i32, i32),
        mut report: impl FnMut([Point; 14]),
    ) -> Option<()> {
        let (left, top) = (-i64::from(w / 2), -i64::from(h / 2));
        let is_inside = |corners: &[Point; 14]| {
            corners.iter().all(|corner| {
                corner.x().is_within(left, left + i64::from(w))
                    && corner.y().is_within(top, top + i64::from(h))
            })
        };

        // The middle is inside the first spectre.
        let side = (Point::turn(0) + Point::turn(-3)) * Point::turn(start.direction.into());
        let diagonal = side + side * Point::turn(-3);
        let corner = diagonal * (Point::turn(5) + Point::turn(-5));
        let first = place(corner, corner + side, 0);
        if !is_inside(&first) {
            return Some(());
        }
        report(first);

        // Two corners tell where a spectre is.
        let mut found = HashSet::from([[first[0], first[1]]]);
        let mut queue = VecDeque::from([(first, start.spot.clone())]);
        while let Some((corners, spot)) = queue.pop_front() {
            for edge in 0..14 {
                let mut next = spot.clone();
                let its_edge = self.step(&mut next, edge)?;
                let edge = usize::from(edge);
                let new = place(corners[(edge + 1) % 14], corners[edge], its_edge.into());
                if found.contains(&[new[0], new[1]]) || !is_inside(&new) {
                    continue;
                }
                report(new);
                found.insert([new[0], new[1]]);
                queue.push_back((new, next));
            }
        }
        Some(())
    }
}

/// Finds a part along an edge, which the hexagon on the other side counts backwards.
fn part_at<T: Copy>(parts: &[&[T]; 6], edge: u8, part: u8) -> Option<T> {
    let parts = parts.get(usize::from(edge))?;
    parts.iter().rev().nth(part.into()).copied()
}

/// The corners of a spectre with the start and end of one of its edges, clockwise.
#[doc(alias = "spectre_place")]
fn place(start: Point, end: Point, edge: usize) -> [Point; 14] {
    /// How far the spectre's outline turns at each corner, in twelfths.
    const TURNS: [i32; 14] = [-3, -2, 3, -2, -3, 2, -3, 2, -3, -2, 0, -2, 3, -2];
    let mut corners = [start; 14];
    let mut corner = start;
    let mut side = end - start;
    for i in edge..edge + 14 {
        corners[i % 14] = corner;
        corner = corner + side;
        side = side * Point::turn(TURNS[(i + 1) % 14]);
    }
    corners
}

/// Makes a random description of a grid.
#[doc(alias = "spectre_tiling_randomise")]
pub(super) fn new_desc(w: i32, h: i32, rng: &mut RandomState) -> String {
    let start = Start::random(rng);
    // Going over the whole grid finds out how many levels it needs.
    let mut walker = Walker::new(start.spot.levels.clone(), Some(rng));
    // Only wrong tables could make this fail.
    let _ = walker.visit(&start, (w * CELL, h * CELL), |_| ());

    let mut desc = format!("{:X}{}", start.direction, start.spot.index);
    if let Some((last, levels)) = walker.levels.split_last() {
        desc.extend(levels.iter().map(|level| char::from(b'0' + level.index)));
        desc.push(last.kind.letter());
    }
    desc
}

/// Checks a description without making its grid.
#[doc(alias = "grid_validate_desc_spectres")]
pub(super) fn validate_desc(desc: &str) -> Result<(), GameError> {
    Start::parse(desc).map(drop)
}

/// Makes the grid of a description.
#[doc(alias = "spectre_tiling_generate")]
#[doc(alias = "grid_new_spectres")]
pub(super) fn build(w: i32, h: i32, desc: &str) -> Result<Grid, GameError> {
    let start = Start::parse(desc)?;
    let (w, h) = (w * CELL, h * CELL);
    let mut builder = Builder::default();
    let mut walker = Walker::new(start.spot.levels.clone(), None);
    let is_done = walker.visit(&start, (w, h), |corners| {
        let corners = corners.map(|corner| (corner.x().pixels(UNIT), corner.y().pixels(UNIT)));
        // The top left corner of the rectangle is at 0.
        builder.face((w / 2 * UNIT, h / 2 * UNIT), &corners);
    });
    is_done.ok_or(GameError::new("coordinate out of range"))?;
    builder.trim();
    let mut grid = builder.finish(TILE_SIZE)?;
    grid.centre_in(w * UNIT, h * UNIT);
    Ok(grid)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Those of upstream's `spectre-test`.
    #[test]
    fn steps_match_upstream_tests() {
        let tests = [
            // Between the two spectres of a hexagon.
            ("00G", 12, 5, "01G"),
            // Through a narrow piece of a spectre into a third one.
            ("012F", 1, 6, "005F"),
            // Out by the same edge of the hexagon, but beside the narrow piece.
            ("012F", 13, 4, "003F"),
            // Far up.
            ("00374401G", 13, 12, "00115473G"),
            ("00764703F", 0, 1, "00107025F"),
        ];
        for (from, edge, to_edge, to) in tests {
            let mut spot = Start::parse(from).unwrap().spot;
            let mut walker = Walker::new(spot.levels.clone(), None);
            assert_eq!(walker.step(&mut spot, edge), Some(to_edge), "{from} {edge}");
            assert_eq!(spot, Start::parse(to).unwrap().spot, "{from} {edge}");
        }
    }

    #[test]
    fn steps_can_be_undone() {
        let mut rng = RandomState::new(b"steps");
        for _ in 0..50 {
            let mut spot = Start::random(&mut rng).spot;
            let mut choices = rng.clone();
            let mut walker = Walker::new(spot.levels.clone(), Some(&mut rng));
            for _ in 0..200 {
                let edge = choices.upto(14) as u8;
                let before = spot.clone();
                let its_edge = walker.step(&mut spot, edge).unwrap();
                let mut again = spot.clone();
                assert_eq!(walker.step(&mut again, its_edge), Some(edge), "{before:?}");
                // The first one may not have had all levels yet.
                let known = before.levels.len() - 1;
                assert_eq!(again.index, before.index);
                assert_eq!(again.levels[..known], before.levels[..known]);
                assert_eq!(again.levels[known].kind, before.levels[known].kind);
            }
        }
    }

    #[test]
    fn outlines_are_closed() {
        for direction in 0..12 {
            let start = Point::turn(3);
            let corners = place(start, start + Point::turn(direction), 0);
            // From any edge, it is the same spectre.
            for edge in 0..14 {
                assert_eq!(
                    place(corners[edge], corners[(edge + 1) % 14], edge),
                    corners
                );
            }
        }
    }
}
