//! The solver, which also decides which puzzles the generator makes.
//!
//! It has four kinds of deductions, from cheap to expensive, and goes back to the cheap ones
//! after each that finds something. Two of them use more than the lines themselves:
//!
//! * A *corner* is a pair of edges next to each other around a dot. The solver remembers
//!   for each if at least one, or at most one of the two is in the loop.
//! * Edges that must be the same, or opposite, are in one set of a [`FlipDsf`].

use puzzles_core::dsf::{DisjointSets, Dsf, FlipDsf};
use puzzles_core::grid::{Dot, DotId, EdgeId, Face, FaceId};

use super::Difficulty;
use super::board::{Line, Puzzle};

/// How solving a puzzle ended.
#[doc(alias = "solver_status")]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Outcome {
    /// There is exactly this solution.
    #[doc(alias = "SOLVER_SOLVED")]
    Solved,
    /// There is a solution, but maybe others too.
    #[doc(alias = "SOLVER_AMBIGUOUS")]
    Ambiguous,
    /// The solver doesn't know how to go on.
    #[doc(alias = "SOLVER_INCOMPLETE")]
    Incomplete,
    /// There is no solution, as a clue or a dot can't be right.
    #[doc(alias = "SOLVER_MISTAKE")]
    Impossible,
    /// There is no solution, as two edges would have to be both the same and opposite. C
    /// aborts then.
    Contradiction,
}

/// The easiest deductions that can go on from what was found, or `None` if nothing was.
#[derive(Clone, Copy, Debug, Default)]
struct Progress(Option<Difficulty>);

impl Progress {
    const EASY: Self = Self(Some(Difficulty::Easy));

    fn note(&mut self, for_whom: Difficulty) {
        self.0 = Some(self.0.map_or(for_whom, |old| old.min(for_whom)));
    }

    fn note_if(&mut self, is_new: bool, for_whom: Difficulty) {
        if is_new {
            self.note(for_whom);
        }
    }

    fn add(&mut self, other: Self) {
        if let Some(for_whom) = other.0 {
            self.note(for_whom);
        }
    }
}

/// How many edges around a face or a dot are decided.
///
/// In a puzzle without a solution, an edge can change its mind and count twice.
#[derive(Clone, Copy, Debug, Default)]
struct Decided {
    yes: i32,
    no: i32,
}

impl Decided {
    fn count(&mut self, line: Line) {
        if line == Line::Yes {
            self.yes += 1;
        } else {
            self.no += 1;
        }
    }
}

struct Solver<'a> {
    puzzle: &'a Puzzle,
    difficulty: Difficulty,
    lines: Vec<Line>,
    outcome: Outcome,
    #[doc(alias("face_yes_count", "face_no_count"))]
    faces: Vec<Decided>,
    #[doc(alias("dot_yes_count", "dot_no_count"))]
    dots: Vec<Decided>,
    #[doc(alias = "face_solved")]
    is_face_done: Vec<bool>,
    #[doc(alias = "dot_solved")]
    is_dot_done: Vec<bool>,
    /// Dots that lines connect.
    #[doc(alias = "dotdsf")]
    paths: Dsf,
    /// Two for each edge (see [`corner_at`](Self::corner_at)), from Normal on.
    #[doc(alias = "dlines")]
    at_least_one: Vec<bool>,
    at_most_one: Vec<bool>,
    /// Edges that are the same or opposite, for Hard.
    #[doc(alias = "linedsf")]
    same: FlipDsf,
}

/// The deductions, and from which difficulty on they are used.
type Deductions<'a> = (Difficulty, fn(&mut Solver<'a>) -> Progress);

/// Solves a puzzle with the deductions of a difficulty and the easier ones.
///
/// Returns the lines that were found. If there is a solution, all others are
/// [`Line::No`].
// C: loopy.c, solve_game_rec()
pub(super) fn solve(puzzle: &Puzzle, difficulty: Difficulty) -> (Outcome, Vec<Line>) {
    let deductions: [Deductions<'_>; 4] = [
        (Difficulty::Easy, Solver::count_lines),
        (Difficulty::Normal, Solver::use_corners),
        (Difficulty::Hard, Solver::use_same_edges),
        (Difficulty::Easy, Solver::avoid_loops),
    ];
    let mut solver = Solver::new(puzzle, difficulty);

    // Easier deductions that come before the last one that found something can't use it if
    // it only helps harder ones.
    let (mut helps, mut last) = (Difficulty::Easy, 0);
    let mut i = 0;
    while let Some(&(needs, deduce)) = deductions.get(i)
        && solver.outcome == Outcome::Incomplete
    {
        if needs <= difficulty
            && (needs >= helps || i >= last)
            && let Progress(Some(for_whom)) = deduce(&mut solver)
        {
            (helps, last) = (for_whom, i);
            i = 0;
        } else {
            i += 1;
        }
    }

    if matches!(solver.outcome, Outcome::Solved | Outcome::Ambiguous) {
        for line in &mut solver.lines {
            if *line == Line::Unknown {
                *line = Line::No;
            }
        }
    }
    (solver.outcome, solver.lines)
}

impl<'a> Solver<'a> {
    fn new(puzzle: &'a Puzzle, difficulty: Difficulty) -> Self {
        let grid = &puzzle.grid;
        let (faces, dots, edges) = (grid.faces().len(), grid.dots().len(), grid.edges().len());
        let from = |least, count| if difficulty >= least { count } else { 0 };
        Self {
            puzzle,
            difficulty,
            lines: vec![Line::Unknown; edges],
            outcome: Outcome::Incomplete,
            faces: vec![Decided::default(); faces],
            dots: vec![Decided::default(); dots],
            is_face_done: vec![false; faces],
            is_dot_done: vec![false; dots],
            paths: Dsf::new(dots),
            at_least_one: vec![false; from(Difficulty::Normal, 2 * edges)],
            at_most_one: vec![false; from(Difficulty::Normal, 2 * edges)],
            same: FlipDsf::new(from(Difficulty::Hard, edges)),
        }
    }

    fn line(&self, edge: EdgeId) -> Line {
        self.lines[edge.index()]
    }

    fn is_unknown(&self, edge: EdgeId) -> bool {
        self.line(edge) == Line::Unknown
    }

    /// Decides an edge. Returns `false` if it was that already.
    #[doc(alias = "solver_set_line")]
    fn set(&mut self, edge: EdgeId, line: Line) -> bool {
        if self.line(edge) == line {
            return false;
        }
        self.lines[edge.index()] = line;
        let edge = &self.puzzle.grid[edge];
        for dot in edge.dots {
            self.dots[dot.index()].count(line);
        }
        for face in edge.faces.into_iter().flatten() {
            self.faces[face.index()].count(line);
        }
        true
    }

    /// Decides all unknown edges of a list. Returns `true` if there were any.
    #[doc(alias("dot_setall", "face_setall"))]
    fn set_unknown(&mut self, edges: &[EdgeId], line: Line) -> bool {
        let mut has_set = false;
        for &edge in edges {
            if self.is_unknown(edge) {
                has_set |= self.set(edge, line);
            }
        }
        has_set
    }

    /// Notes that two edges are the same, or opposite. Returns `true` if that is new.
    #[doc(alias = "merge_lines")]
    fn relate(&mut self, a: EdgeId, b: EdgeId, is_opposite: bool) -> bool {
        let (a, flip_a) = self.same.find_with_flip(a.index());
        let (b, flip_b) = self.same.find_with_flip(b.index());
        let is_opposite = is_opposite ^ flip_a ^ flip_b;
        if a == b {
            if is_opposite {
                self.outcome = Outcome::Contradiction;
            }
            return false;
        }
        self.same.union(a, b, is_opposite);
        true
    }

    /// How an edge relates to another: `Some(true)` for opposite, `None` if not known.
    fn relation(&mut self, a: EdgeId, b: EdgeId) -> Option<bool> {
        let (a, flip_a) = self.same.find_with_flip(a.index());
        let (b, flip_b) = self.same.find_with_flip(b.index());
        (a == b).then_some(flip_a ^ flip_b)
    }

    /// The number of the corner of an edge and the next one clockwise around a dot. Around
    /// the face between them, that is the edge before.
    #[doc(alias("dline_index_from_dot", "dline_index_from_face"))]
    fn corner_at(&self, dot: DotId, edge: EdgeId) -> usize {
        2 * edge.index() + usize::from(self.puzzle.grid[edge].dots[0] == dot)
    }

    /// The deductions of the rules themselves: the clue of each face, and two lines or none
    /// at each dot.
    #[doc(alias = "trivial_deductions")]
    fn count_lines(&mut self) -> Progress {
        let puzzle = self.puzzle;
        let mut progress = Progress::default();

        for (i, face) in puzzle.grid.faces().iter().enumerate() {
            if self.is_face_done[i] {
                continue;
            }
            let order = face.edges.len() as i32;
            let Decided { yes, no } = self.faces[i];
            if yes + no == order {
                self.is_face_done[i] = true;
                continue;
            }
            let Some(clue) = puzzle.clues[i].map(i32::from) else {
                continue;
            };

            let most_no = order - clue;
            if clue < yes || (clue != yes && most_no < no) {
                self.outcome = Outcome::Impossible;
                return Progress::EASY;
            }
            if clue == yes || most_no == no {
                let rest = if clue == yes { Line::No } else { Line::Yes };
                let is_new = self.set_unknown(&face.edges, rest);
                progress.note_if(is_new, Difficulty::Easy);
                self.is_face_done[i] = true;
            } else if most_no == no + 1
                && order - yes - no > 2
                && let Some(pair) = self.pair_with_line(face)
            {
                // Only one of these two can be in the loop, so the others all are.
                for &edge in &face.edges {
                    if self.is_unknown(edge) && !pair.contains(&edge) {
                        self.set(edge, Line::Yes);
                        progress.note(Difficulty::Easy);
                    }
                }
            }
        }

        for (i, dot) in puzzle.grid.dots().iter().enumerate() {
            if self.is_dot_done[i] {
                continue;
            }
            let Decided { yes, no } = self.dots[i];
            let unknown = dot.edges.len() as i32 - yes - no;
            match (yes, unknown) {
                (0, 0) => self.is_dot_done[i] = true,
                (0, 1) => {
                    self.set_unknown(&dot.edges, Line::No);
                    progress.note(Difficulty::Easy);
                    self.is_dot_done[i] = true;
                }
                (1, 1) => {
                    self.set_unknown(&dot.edges, Line::Yes);
                    progress.note(Difficulty::Easy);
                }
                (2, _) => {
                    if unknown > 0 {
                        self.set_unknown(&dot.edges, Line::No);
                        progress.note(Difficulty::Easy);
                    }
                    self.is_dot_done[i] = true;
                }
                (1, 0) | (3.., _) => {
                    self.outcome = Outcome::Impossible;
                    return Progress::EASY;
                }
                _ => {}
            }
        }
        progress
    }

    /// The first two unknown edges in a row around a face, whose dot in between has a line.
    fn pair_with_line(&self, face: &Face) -> Option<[EdgeId; 2]> {
        let grid = &self.puzzle.grid;
        let count = face.edges.len();
        (0..count).find_map(|i| {
            // Edge `i` ends where the next one starts.
            let next = (i + 1) % count;
            let pair = [face.edges[i], face.edges[next]];
            let dot = &grid[face.dots[next]];
            let has_line = pair.iter().all(|&edge| self.is_unknown(edge))
                && dot.edges.iter().any(|&edge| self.line(edge) == Line::Yes);
            has_line.then_some(pair)
        })
    }

    /// Deductions about corners.
    #[doc(alias = "dline_deductions")]
    fn use_corners(&mut self) -> Progress {
        let mut progress = Progress::default();
        for (i, face) in self.puzzle.grid.faces().iter().enumerate() {
            if self.is_face_done[i] {
                continue;
            }
            if let Some(clue) = self.puzzle.clues[i] {
                progress.add(self.use_corners_of_face(face, i32::from(clue)));
                if self.outcome != Outcome::Incomplete {
                    return Progress::EASY;
                }
            }
        }
        if progress.0 == Some(Difficulty::Easy) {
            return progress;
        }
        for (i, dot) in self.puzzle.grid.dots().iter().enumerate() {
            if !self.is_dot_done[i] {
                progress.add(self.use_corners_of_dot(DotId::new(i), dot));
            }
        }
        progress
    }

    /// Works out how many lines can be in each stretch of a face's edges, and compares that
    /// with the clue.
    fn use_corners_of_face(&mut self, face: &Face, clue: i32) -> Progress {
        /// No face has more edges, in any tiling.
        const MOST_EDGES: usize = 14;
        let mut progress = Progress::default();
        let count = face.edges.len();
        let after = |i: usize, steps: usize| (i + steps) % count;

        // The fewest and most lines from one dot to another, clockwise around the face.
        let mut fewest = [[0; MOST_EDGES]; MOST_EDGES];
        let mut most = [[0; MOST_EDGES]; MOST_EDGES];
        for start in 0..count {
            let (middle, end) = (after(start, 1), after(start, 2));
            let pair = [face.edges[start], face.edges[middle]].map(|edge| self.line(edge));
            fewest[start][middle] = i32::from(pair[0] == Line::Yes);
            most[start][middle] = i32::from(pair[0] != Line::No);

            let corner = self.corner_at(face.dots[middle], face.edges[middle]);
            let with = |line| pair.iter().filter(|&&other| other == line).count() as i32;
            fewest[start][end] = with(Line::Yes).max(i32::from(self.at_least_one[corner]));
            most[start][end] = (2 - with(Line::No)).min(2 - i32::from(self.at_most_one[corner]));
        }
        for length in 3..count {
            for start in 0..count {
                let end = after(start, length);
                let [one, two] = [1, 2].map(|steps| after(start, steps));
                fewest[start][end] = (fewest[start][one] + fewest[one][end])
                    .max(fewest[start][two] + fewest[two][end]);
                most[start][end] =
                    (most[start][one] + most[one][end]).min(most[start][two] + most[two][end]);
            }
        }

        for start in 0..count {
            let edge = face.edges[start];
            if !self.is_unknown(edge) {
                continue;
            }
            // What the other edges can add up to decides this one.
            let next = after(start, 1);
            let (few, many) = (fewest[next][start], most[next][start]);
            if few > clue {
                self.outcome = Outcome::Impossible;
                return Progress::EASY;
            }
            if few == clue {
                self.set(edge, Line::No);
                progress.note(Difficulty::Easy);
            }
            if many < clue - 1 {
                self.outcome = Outcome::Impossible;
                return Progress::EASY;
            }
            if many == clue - 1 {
                self.set(edge, Line::Yes);
                progress.note(Difficulty::Easy);
            }

            // The same for this edge and the next. This lets a deduction go through a
            // diagonal of faces, such as 3-2-2-3 in squares.
            if self.difficulty >= Difficulty::Tricky && self.is_unknown(face.edges[next]) {
                let corner = self.corner_at(face.dots[next], face.edges[next]);
                let end = after(start, 2);
                if fewest[end][start] > clue - 2 {
                    progress.note_if(set(&mut self.at_most_one, corner), Difficulty::Normal);
                }
                if most[end][start] < clue {
                    progress.note_if(set(&mut self.at_least_one, corner), Difficulty::Normal);
                }
            }
        }
        progress
    }

    fn use_corners_of_dot(&mut self, id: DotId, dot: &Dot) -> Progress {
        let mut progress = Progress::default();
        let count = dot.edges.len();
        let Decided { yes, no } = self.dots[id.index()];
        let unknown = count as i32 - yes - no;

        for (i, &edge) in dot.edges.iter().enumerate() {
            let next = dot.edges[(i + 1) % count];
            let pair = [(edge, next), (next, edge)];
            let corner = self.corner_at(id, edge);
            let lines = [edge, next].map(|edge| self.line(edge));

            if lines.contains(&Line::No) {
                progress.note_if(set(&mut self.at_most_one, corner), Difficulty::Normal);
            }
            if lines.contains(&Line::Yes) {
                progress.note_if(set(&mut self.at_least_one, corner), Difficulty::Normal);
            }
            for (is_known, one, other) in [
                (self.at_most_one[corner], Line::Yes, Line::No),
                (self.at_least_one[corner], Line::No, Line::Yes),
            ] {
                for (a, b) in pair {
                    if is_known && self.line(a) == one && self.is_unknown(b) {
                        self.set(b, other);
                        progress.note(Difficulty::Easy);
                    }
                }
            }
            if lines != [Line::Unknown; 2] {
                continue;
            }

            if yes == 0 && unknown == 2 {
                // Both or none are in the loop.
                for (is_known, line) in [
                    (self.at_most_one[corner], Line::No),
                    (self.at_least_one[corner], Line::Yes),
                ] {
                    if is_known {
                        self.set(edge, line);
                        self.set(next, line);
                        progress.note(Difficulty::Easy);
                    }
                }
            }
            if yes == 1 {
                progress.note_if(set(&mut self.at_most_one, corner), Difficulty::Normal);
                if unknown == 2 {
                    progress.note_if(set(&mut self.at_least_one, corner), Difficulty::Normal);
                }
            }

            if self.difficulty >= Difficulty::Tricky && self.at_least_one[corner] {
                // There is room for only one more line, so at most one in each corner that
                // has no edge of this one.
                for other in apart_from(i, count) {
                    let other = self.corner_at(id, dot.edges[other]);
                    progress.note_if(set(&mut self.at_most_one, other), Difficulty::Normal);
                }
                if yes == 0 && self.at_most_one[corner] {
                    // This corner has one line, so there must be one more.
                    if unknown == 3 {
                        for &other in &dot.edges {
                            if other != edge && other != next && self.is_unknown(other) {
                                self.set(other, Line::Yes);
                                progress.note(Difficulty::Easy);
                            }
                        }
                    } else if unknown == 4 {
                        let is_new = self.set_opposite_corner(id, dot, i);
                        progress.note_if(is_new, Difficulty::Normal);
                    }
                }
            }
        }
        progress
    }

    /// Notes that one of the two other unknown edges around a dot is in the loop, if they
    /// are next to each other. Returns `true` if that is new.
    #[doc(alias = "dline_set_opp_atleastone")]
    fn set_opposite_corner(&mut self, id: DotId, dot: &Dot, corner: usize) -> bool {
        let count = dot.edges.len();
        let is_unknown = |i: usize| self.is_unknown(dot.edges[i % count]);
        let opposite = apart_from(corner, count).find(|&i| is_unknown(i) && is_unknown(i + 1));
        opposite.is_some_and(|i| {
            let corner = self.corner_at(id, dot.edges[i]);
            set(&mut self.at_least_one, corner)
        })
    }

    /// Deductions about edges that are the same or opposite.
    #[doc(alias = "linedsf_deductions")]
    fn use_same_edges(&mut self) -> Progress {
        let puzzle = self.puzzle;
        let mut progress = Progress::default();

        for (i, face) in puzzle.grid.faces().iter().enumerate() {
            if self.is_face_done[i] {
                continue;
            }
            let Some(clue) = puzzle.clues[i].map(i32::from) else {
                continue;
            };
            let order = face.edges.len() as i32;
            // C doesn't count these two as progress, so another deduction has to find
            // something before the lines are of use.
            if self.faces[i].yes + 1 == clue {
                self.set_same_pairs(face, Line::No);
            }
            if self.faces[i].no + 1 == order - clue {
                self.set_same_pairs(face, Line::Yes);
            }
            let Decided { yes, no } = self.faces[i];
            progress.add(self.use_parity(&face.edges, (clue - yes) % 2, order - no - yes));
        }

        for (i, dot) in puzzle.grid.dots().iter().enumerate() {
            let count = dot.edges.len();
            for (j, &edge) in dot.edges.iter().enumerate() {
                let next = dot.edges[(j + 1) % count];
                if !self.is_unknown(edge) || !self.is_unknown(next) {
                    continue;
                }
                let corner = self.corner_at(DotId::new(i), edge);
                if self.relation(edge, next) == Some(true) {
                    progress.note_if(set(&mut self.at_most_one, corner), Difficulty::Normal);
                    progress.note_if(set(&mut self.at_least_one, corner), Difficulty::Normal);
                } else if self.at_most_one[corner] && self.at_least_one[corner] {
                    let is_new = self.relate(edge, next, true);
                    progress.note_if(is_new, Difficulty::Hard);
                }
            }
            let Decided { yes, no } = self.dots[i];
            progress.add(self.use_parity(&dot.edges, yes % 2, count as i32 - yes - no));
        }

        // An edge and the one that stands for its set decide each other.
        for edge in (0..self.lines.len()).map(EdgeId::new) {
            let (root, is_opposite) = self.same.find_with_flip(edge.index());
            let root = EdgeId::new(root);
            if root == edge {
                continue;
            }
            let (from, to) = if self.is_unknown(root) {
                (edge, root)
            } else {
                (root, edge)
            };
            let line = match (self.line(from), is_opposite) {
                (Line::Unknown, _) => continue,
                (Line::Yes, false) | (Line::No, true) => Line::Yes,
                (Line::No, false) | (Line::Yes, true) => Line::No,
            };
            progress.note_if(self.set(to, line), Difficulty::Easy);
        }
        progress
    }

    /// Decides pairs of unknown edges around a face that are the same.
    #[doc(alias = "face_setall_identical")]
    fn set_same_pairs(&mut self, face: &Face, line: Line) {
        for (i, &a) in face.edges.iter().enumerate() {
            if !self.is_unknown(a) {
                continue;
            }
            for &b in &face.edges[i + 1..] {
                if self.is_unknown(b) && self.relation(a, b) == Some(false) {
                    self.set(a, line);
                    self.set(b, line);
                }
            }
        }
    }

    /// Relates the unknown edges of a face or a dot, if there are at most four, by whether
    /// the number of lines among them is even or odd.
    ///
    /// The parity can be -1 if a puzzle has no solution. C combines it with the flips bit
    /// by bit, and then it is never even.
    #[doc(alias = "parity_deductions")]
    fn use_parity(&mut self, edges: &[EdgeId], parity: i32, unknown: i32) -> Progress {
        let mut progress = Progress::default();
        let mut all = edges.iter().copied().filter(|&edge| self.is_unknown(edge));
        let [a, b, c, d] = [all.next(), all.next(), all.next(), all.next()];
        let is_odd = |flip: bool| parity ^ i32::from(flip) != 0;
        match (unknown, a, b, c, d) {
            (2, Some(a), Some(b), ..) => {
                progress.note_if(self.relate(a, b, parity != 0), Difficulty::Hard);
            }
            (3, Some(a), Some(b), Some(c), _) => {
                // Setting an edge doesn't change how they relate.
                for (one, other, rest) in [(a, b, c), (a, c, b), (b, c, a)] {
                    if let Some(flip) = self.relation(one, other) {
                        let line = if is_odd(flip) { Line::Yes } else { Line::No };
                        progress.note_if(self.set(rest, line), Difficulty::Easy);
                    }
                }
            }
            (4, Some(a), Some(b), Some(c), Some(d)) => {
                let splits = [
                    ((a, b), (c, d)),
                    ((a, c), (b, d)),
                    ((a, d), (b, c)),
                    ((b, c), (a, d)),
                    ((b, d), (a, c)),
                    ((c, d), (a, b)),
                ];
                for ((one, other), rest) in splits {
                    if let Some(flip) = self.relation(one, other) {
                        let is_new = self.relate(rest.0, rest.1, is_odd(flip));
                        progress.note_if(is_new, Difficulty::Hard);
                        break;
                    }
                }
            }
            _ => {}
        }
        progress
    }

    /// Finds edges that would close a loop, which is only right if that solves the puzzle.
    #[doc(alias = "loop_deductions")]
    fn avoid_loops(&mut self) -> Progress {
        let puzzle = self.puzzle;
        let grid = &puzzle.grid;
        let mut length = 0;
        for (edge, line) in grid.edges().iter().zip(&self.lines) {
            if *line == Line::Yes {
                let [a, b] = edge.dots;
                self.paths.union(a.index(), b.index());
                length += 1;
            }
        }

        let missing = |face: usize, yes: i32| puzzle.clues[face].map(|clue| i32::from(clue) - yes);
        let all = (0..self.faces.len()).filter_map(|face| missing(face, self.faces[face].yes));
        let (mut clues, mut right, mut one_less) = (0, 0, 0);
        for missing in all {
            clues += 1;
            right += i32::from(missing == 0);
            one_less += i32::from(missing == 1);
        }

        let paths = &mut self.paths;
        let sizes = (0..grid.dots().len()).map(|dot| paths.set_size(dot));
        let shortest = sizes.filter(|&size| size > 1).min();
        if right == clues && shortest.unwrap_or(grid.dots().len()) == length {
            self.outcome = Outcome::Solved;
            return Progress::EASY;
        }

        let mut progress = Progress::default();
        for (i, edge) in grid.edges().iter().enumerate() {
            let id = EdgeId::new(i);
            let [a, b] = edge.dots.map(DotId::index);
            if !self.is_unknown(id) || !self.paths.same_set(a, b) {
                continue;
            }
            // The loop is right if it has all lines, and only the clues beside this edge
            // miss one.
            let is_solution =
                self.paths.set_size(a) == length + 1 && right + one_less == clues && {
                    let faces = edge.faces.into_iter().flatten().map(FaceId::index);
                    let near = faces.filter(|&face| missing(face, self.faces[face].yes) == Some(1));
                    near.count() as i32 == one_less
                };
            self.set(id, if is_solution { Line::Yes } else { Line::No });
            progress = Progress::EASY;
            if is_solution {
                // If it was the only solution, the edge would have been found otherwise.
                self.outcome = Outcome::Ambiguous;
                break;
            }
        }
        progress
    }
}

/// Sets a flag, and returns `true` if it wasn't set.
fn set(flags: &mut [bool], i: usize) -> bool {
    !std::mem::replace(&mut flags[i], true)
}

/// The corners around a dot with `count` edges that share no edge with a corner.
fn apart_from(corner: usize, count: usize) -> impl Iterator<Item = usize> {
    (0..count).filter(move |&other| {
        let steps = (other + count - corner) % count;
        steps != 0 && steps != 1 && steps != count - 1
    })
}
