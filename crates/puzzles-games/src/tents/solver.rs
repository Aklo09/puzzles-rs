//! Tents' solver. It ties tents to trees and rules squares out until nothing
//! more follows. It never guesses.

use puzzles_core::solver_log::SolverLog;

use super::Difficulty;
use super::board::{Dir, Size, Square};

/// How far the solver got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// There is no solution.
    Impossible,
    /// There is one solution.
    Solved,
    /// There may be several solutions, or it takes harder rules.
    Stuck,
}

/// The puzzle has no solution.
struct Contradiction;

/// Whether a rule found something.
type Progress = Result<bool, Contradiction>;

struct Solver<'a> {
    size: Size,
    numbers: &'a [i32],
    squares: Vec<Square>,
    /// For each tree and tent that has its partner, the direction to it.
    links: Vec<Option<Dir>>,
    log: &'a mut SolverLog,
}

/// Solves a puzzle with the rules of a difficulty, from the trees and any tents
/// and grass already there. Returns also what it found.
///
/// With `None` it only ties the tents that are there to their trees.
#[doc(alias = "tents_solve")]
pub(super) fn solve(
    size: Size,
    squares: &[Square],
    numbers: &[i32],
    rules: Option<Difficulty>,
    log: &mut SolverLog,
) -> (Outcome, Vec<Square>) {
    let mut solver = Solver {
        size,
        numbers,
        squares: squares.to_vec(),
        links: vec![None; squares.len()],
        log,
    };
    let outcome = match solver.run(rules) {
        Err(Contradiction) => Outcome::Impossible,
        Ok(()) if solver.is_done() => Outcome::Solved,
        Ok(()) => Outcome::Stuck,
    };
    (outcome, solver.squares)
}

impl Solver<'_> {
    /// Applies the first rule that finds something, until none does.
    fn run(&mut self, rules: Option<Difficulty>) -> Result<(), Contradiction> {
        loop {
            let progress = self.link_tents()?
                || match rules {
                    None => false,
                    Some(rules) => {
                        self.rule_out_without_tree()
                            || self.rule_out_beside_tents()
                            || self.link_trees(rules)?
                            || self.fill_lines(rules)?
                    }
                };
            if !progress {
                return Ok(());
            }
        }
    }

    /// Whether every square is known, and every tree and tent has its partner.
    fn is_done(&self) -> bool {
        (self.squares.iter().zip(&self.links)).all(|(square, link)| match square {
            Square::Blank => false,
            Square::NonTent => true,
            Square::Tree | Square::Tent => link.is_some(),
        })
    }

    fn is_free(&self, square: usize, kind: Square) -> bool {
        self.squares[square] == kind && self.links[square].is_none()
    }

    /// Ties a tree and a tent together.
    fn link(&mut self, square: usize, dir: Dir, other: usize) {
        self.links[square] = Some(dir);
        self.links[other] = Some(match dir {
            Dir::Up => Dir::Down,
            Dir::Left => Dir::Right,
            Dir::Right => Dir::Left,
            Dir::Down => Dir::Up,
        });
    }

    /// Ties each tent next to only one tree without a tent to that tree.
    fn link_tents(&mut self) -> Progress {
        let mut progress = false;
        for tent in 0..self.squares.len() {
            if !self.is_free(tent, Square::Tent) {
                continue;
            }
            let (x, y) = self.size.position(tent);
            let mut trees = self.size.neighbours(tent);
            let mut next = || trees.find(|&(_, tree)| self.is_free(tree, Square::Tree));
            match (next(), next()) {
                (None, _) => {
                    self.log
                        .line(format_args!("tent at {x},{y} cannot link to anything"));
                    return Err(Contradiction);
                }
                (Some((dir, tree)), None) => {
                    let (tree_x, tree_y) = self.size.position(tree);
                    self.log.line(format_args!(
                        "tent at {x},{y} can only link to tree at {tree_x},{tree_y}"
                    ));
                    self.link(tent, dir, tree);
                    progress = true;
                }
                (Some(_), Some(_)) => {}
            }
        }
        Ok(progress)
    }

    /// Rules out the blank squares that aren't next to a tree without a tent.
    fn rule_out_without_tree(&mut self) -> bool {
        self.rule_out("no adjacent unmatched tree", |solver, square| {
            let mut around = solver.size.neighbours(square);
            !around.any(|(_, i)| solver.is_free(i, Square::Tree))
        })
    }

    /// Rules out the blank squares that touch a tent, also at a corner.
    fn rule_out_beside_tents(&mut self) -> bool {
        self.rule_out("adjacent tent", |solver, square| {
            let mut around = solver.size.around(square);
            around.any(|i| solver.squares[i] == Square::Tent)
        })
    }

    fn rule_out(&mut self, why: &str, test: impl Fn(&Self, usize) -> bool) -> bool {
        let mut progress = false;
        for square in 0..self.squares.len() {
            if self.squares[square] == Square::Blank && test(self, square) {
                let (x, y) = self.size.position(square);
                self.log
                    .line(format_args!("{x},{y} cannot be a tent ({why})"));
                self.squares[square] = Square::NonTent;
                progress = true;
            }
        }
        progress
    }

    /// Puts a tent next to each tree with only one place for it. With two places
    /// around a corner, rules out the square that touches both, if the rules
    /// allow it.
    fn link_trees(&mut self, rules: Difficulty) -> Progress {
        let mut progress = false;
        for tree in 0..self.squares.len() {
            if !self.is_free(tree, Square::Tree) {
                continue;
            }
            let (x, y) = self.size.position(tree);
            let places: Vec<_> = self
                .size
                .neighbours(tree)
                .filter(|&(_, i)| self.squares[i] == Square::Blank || self.is_free(i, Square::Tent))
                .collect();
            match places[..] {
                [] => {
                    self.log
                        .line(format_args!("tree at {x},{y} cannot link to anything"));
                    return Err(Contradiction);
                }
                [(dir, tent)] => {
                    let (tent_x, tent_y) = self.size.position(tent);
                    self.log.line(format_args!(
                        "tree at {x},{y} can only link to tent at {tent_x},{tent_y}"
                    ));
                    self.squares[tent] = Square::Tent;
                    self.link(tree, dir, tent);
                    progress = true;
                }
                [(dir1, place), (dir2, _)]
                    if rules >= Difficulty::Tricky
                        && dir1.is_horizontal() != dir2.is_horizontal() =>
                {
                    let corner = self.size.step(place, dir2);
                    if let Some(corner) = corner.filter(|&i| self.squares[i] == Square::Blank) {
                        let (corner_x, corner_y) = self.size.position(corner);
                        self.log.line(format_args!(
                            "possible tent locations for tree at {x},{y} \
                             rule out tent at {corner_x},{corner_y}"
                        ));
                        self.squares[corner] = Square::NonTent;
                        progress = true;
                    }
                }
                _ => {}
            }
        }
        Ok(progress)
    }

    /// Tries every way to put the missing tents in each column and row, and
    /// keeps what they have in common. If the rules allow it, also in the
    /// columns or rows beside it.
    fn fill_lines(&mut self, rules: Difficulty) -> Progress {
        let Size { w, h } = self.size;
        let beside = rules >= Difficulty::Tricky;
        let mut progress = false;
        for (i, &number) in self.numbers.iter().enumerate() {
            let is_row = i >= w;
            // The numbers of the first square, the way to the next one and to the
            // line after.
            let (name, index, count, start, step, len, to_next) = if is_row {
                ("row", i - w, h, (i - w) * w, 1, w, w)
            } else {
                ("column", i, w, i, w, h, 1)
            };
            let starts = [
                Some(start),
                (beside && index > 0).then(|| start - to_next),
                (beside && index + 1 < count).then(|| start + to_next),
            ];

            let mut missing = i64::from(number);
            let mut blanks = Vec::new();
            for j in 0..len {
                match self.squares[start + j * step] {
                    Square::Tent => missing -= 1,
                    Square::Blank => blanks.push(j),
                    Square::Tree | Square::NonTent => {}
                }
            }
            if blanks.is_empty() {
                continue;
            }
            let missing = usize::try_from(missing).unwrap_or(0);
            let Some(common) = common_to_all(len, &blanks, missing) else {
                return Err(Contradiction);
            };

            for j in 0..len {
                for (start, common) in starts.iter().zip(&common) {
                    let Some(square) = start.map(|start| start + j * step) else {
                        continue;
                    };
                    let what = match common[j] {
                        Some(Square::Tent) => "tent",
                        Some(Square::NonTent) => "non-tent",
                        _ => continue,
                    };
                    if self.squares[square] == Square::Blank {
                        let (x, y) = self.size.position(square);
                        self.log
                            .line(format_args!("{name} {index} forces {what} at {x},{y}"));
                        self.squares[square] = common[j].unwrap_or(Square::Blank);
                        progress = true;
                    }
                }
            }
        }
        Ok(progress)
    }
}

/// What all ways to put `tents` tents on the `blanks` of a line of `len`
/// squares have in common, in this line and in the two beside it.
///
/// A square that differs is `Blank`, and one that isn't in `blanks` is `None`.
/// Returns `None` if there is no way without two tents next to each other.
#[doc(alias("mrows", "trows"))]
fn common_to_all(len: usize, blanks: &[usize], tents: usize) -> Option<[Vec<Option<Square>>; 3]> {
    let mut has_tent: Vec<bool> = (0..blanks.len()).map(|j| j < tents).collect();
    let mut common: Option<(Vec<Option<Square>>, Vec<Square>)> = None;
    let mut line = vec![None; len];
    let mut beside = vec![Square::Blank; len];
    loop {
        let touch = |j: usize| has_tent[j] && has_tent[j + 1] && blanks[j + 1] == blanks[j] + 1;
        if !(0..blanks.len() - 1).any(touch) {
            beside.fill(Square::Blank);
            for (&at, &has_tent) in blanks.iter().zip(&has_tent) {
                line[at] = Some(if has_tent {
                    beside[at.saturating_sub(1)..(at + 2).min(len)].fill(Square::NonTent);
                    Square::Tent
                } else {
                    Square::NonTent
                });
            }
            if let Some((common_line, common_beside)) = &mut common {
                for (common, &new) in common_line.iter_mut().zip(&line) {
                    if *common != new {
                        *common = Some(Square::Blank);
                    }
                }
                for (common, &new) in common_beside.iter_mut().zip(&beside) {
                    if *common != new {
                        *common = Square::Blank;
                    }
                }
            } else {
                common = Some((line.clone(), beside.clone()));
            }
        }
        if !next_placement(&mut has_tent) {
            break;
        }
    }
    let (line, beside) = common?;
    let beside: Vec<_> = beside.into_iter().map(Some).collect();
    Some([line, beside.clone(), beside])
}

/// Moves on to the next way to choose as many places: the last tent that can
/// moves one place to the right, and those after it as far left as they can.
/// Returns `false` after the last one.
fn next_placement(has_tent: &mut [bool]) -> bool {
    let movable = |&j: &usize| !has_tent[j] && has_tent[j - 1];
    let Some(j) = (1..has_tent.len()).rev().find(movable) else {
        return false;
    };
    let after = has_tent[j..].iter().filter(|&&tent| tent).count();
    has_tent[j - 1] = false;
    has_tent[j..].fill(false);
    has_tent[j..=j + after].fill(true);
    true
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn placements_are_all_combinations_once() {
        let mut places = [true, true, false, false];
        let mut seen = vec![places];
        while next_placement(&mut places) {
            seen.push(places);
        }
        let expected = ["1100", "1010", "1001", "0110", "0101", "0011"];
        let expected = expected.map(|s| {
            <[u8; 4]>::try_from(s.as_bytes())
                .unwrap()
                .map(|b| b == b'1')
        });
        assert_eq!(seen, expected);
        assert!(!next_placement(&mut [true]));
        assert!(!next_placement(&mut [true, true]));
        assert!(!next_placement(&mut [false, false]));
    }

    #[test]
    fn three_adjacent_squares_for_two_tents_leave_one_way() {
        use Square::{NonTent, Tent};
        let [line, beside, _] = common_to_all(4, &[0, 1, 2], 2).expect("one way");
        assert_eq!(line, [Some(Tent), Some(NonTent), Some(Tent), None]);
        assert_eq!(beside, [Some(NonTent); 4]);
        assert!(common_to_all(4, &[1, 2], 2).is_none());
    }
}
