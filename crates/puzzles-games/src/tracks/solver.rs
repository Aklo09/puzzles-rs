//! Tracks' solver. It never guesses.

use puzzles_core::dsf::{DisjointSets as _, Dsf};
use puzzles_core::findloop::LoopFinder;
use puzzles_core::solver_log::SolverLog;

use super::Difficulty;
use super::board::{Board, Clues, Dir, Dirs, Mark};

/// How far the solver gets.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// It finds the whole track.
    Solved,
    /// Its rules leave something open.
    Unfinished,
    /// There is no solution.
    Impossible,
}

/// Solves a board as far as the rules of a difficulty go, and returns the hardest
/// that it needed.
#[doc(alias = "tracks_solve")]
pub(super) fn solve(
    board: &mut Board,
    clues: &Clues,
    difficulty: Difficulty,
    log: &mut SolverLog,
) -> (Outcome, Difficulty) {
    let mut solver = Solver {
        board,
        clues,
        log,
        impossible: false,
        did: false,
    };
    solver.close_border();

    // Always the first rule that finds anything, from the easiest on.
    let mut hardest = Difficulty::Easy;
    while !solver.impossible {
        let rules: [(Difficulty, fn(&mut _)); 8] = [
            (Difficulty::Easy, Solver::complete_squares),
            (Difficulty::Easy, Solver::count_numbers),
            (Difficulty::Easy, Solver::avoid_loops),
            (Difficulty::Tricky, Solver::place_last),
            (Difficulty::Tricky, Solver::join_loose_ends),
            (Difficulty::Tricky, |s: &mut Solver<'_>| {
                s.compare_neighbours(false);
            }),
            (Difficulty::Hard, |s: &mut Solver<'_>| {
                s.compare_neighbours(true);
            }),
            (Difficulty::Hard, Solver::count_crossings),
        ];
        solver.did = false;
        let mut rules = rules.into_iter().take_while(|rule| rule.0 <= difficulty);
        let Some((level, _)) = rules.find(|(_, rule)| {
            rule(&mut solver);
            solver.did
        }) else {
            break;
        };
        hardest = hardest.max(level);
    }
    let outcome = if solver.impossible {
        Outcome::Impossible
    } else if solver.board.is_finished(clues) {
        Outcome::Solved
    } else {
        Outcome::Unfinished
    };
    (outcome, hardest)
}

struct Solver<'a> {
    board: &'a mut Board,
    clues: &'a Clues,
    log: &'a mut SolverLog,
    impossible: bool,
    /// Whether the current rule found anything.
    did: bool,
}

impl Solver<'_> {
    #[doc(alias = "solve_set_sflag")]
    fn set_square(&mut self, square: usize, mark: Mark, why: &str) {
        if self.board.squares[square].has(mark) {
            return;
        }
        let (x, y) = self.board.position(square);
        let name = name(mark);
        self.log
            .line(format_args!("square ({x},{y}) -> {name}: {why}"));
        self.did = true;
        if self.board.squares[square].has(mark.opposite()) {
            self.contradict();
        } else {
            self.board.squares[square].set(mark, true);
        }
    }

    #[doc(alias = "solve_set_eflag")]
    fn set_edge(&mut self, square: usize, dir: Dir, mark: Mark, why: &str) {
        let known = self.board.squares[square];
        if known.edges(mark).contains(dir) {
            return;
        }
        let (x, y) = self.board.position(square);
        self.log.line(format_args!(
            "edge ({x},{y})/{} -> {}: {why}",
            dir.letter(),
            name(mark)
        ));
        self.did = true;
        if known.edges(mark.opposite()).contains(dir) {
            self.contradict();
        } else {
            self.board.set_edge(square, dir, mark);
        }
    }

    fn contradict(&mut self) {
        self.log.line(format_args!(
            "opposite flag already set there, marking IMPOSSIBLE"
        ));
        self.impossible = true;
    }

    fn number(&self, line: usize) -> i32 {
        self.clues.numbers[line]
    }

    /// The track leaves the grid only where that is given.
    #[doc(alias = "solve_discount_edge")]
    fn close_border(&mut self) {
        let (w, h) = (self.board.w, self.board.h);
        let columns = (0..w).flat_map(|x| [(x, Dir::Up), ((h - 1) * w + x, Dir::Down)]);
        let rows = (0..h).flat_map(|y| [(y * w, Dir::Left), (y * w + w - 1, Dir::Right)]);
        for (square, dir) in columns.chain(rows) {
            if !self.board.squares[square].tracks.contains(dir) {
                self.set_edge(square, dir, Mark::NoTrack, "outer edge");
            }
        }
    }

    /// The track goes through two edges of a square or through none.
    #[doc(alias = "solve_update_flags")]
    fn complete_squares(&mut self) {
        for square in self.board.by_column() {
            if self.board.squares[square].is_no_track {
                for dir in Dir::ALL {
                    self.set_edge(square, dir, Mark::NoTrack, "edges around NOTRACK");
                }
            }
            if self.board.squares[square].no_tracks.len() >= 3 {
                self.set_square(square, Mark::NoTrack, "square has >2 NOTRACK edges");
            }
            if !self.board.squares[square].tracks.is_empty() {
                self.set_square(square, Mark::Track, "square has TRACK edge");
            }
            for (known, mark, why) in [
                (Mark::NoTrack, Mark::Track, "TRACK square/2 NOTRACK edges"),
                (Mark::Track, Mark::NoTrack, "TRACK square/2 TRACK edges"),
            ] {
                let now = self.board.squares[square];
                if now.is_track && now.edges(known).len() == 2 && now.edges(mark).len() < 2 {
                    for dir in now.open_edges().iter() {
                        self.set_edge(square, dir, mark, why);
                    }
                }
            }
        }
    }

    /// Fills a column or row that has all its squares with a track, or all those
    /// without.
    #[doc(alias = "solve_count_clues")]
    fn count_numbers(&mut self) {
        for line in 0..self.clues.numbers.len() {
            let why = self.line_name(line, "col count", "row count");
            let squares = self.board.line(line);
            let len = squares.clone().count() as i32;
            let count = |mark| {
                let marked = squares.clone().filter(|&s| self.board.squares[s].has(mark));
                marked.count() as i32
            };
            let number = self.number(line);
            let has_tracks = count(Mark::Track) == number;
            let has_no_tracks = count(Mark::NoTrack) == len.saturating_sub(number);
            for (is_full, full, rest) in [
                (has_tracks, Mark::Track, Mark::NoTrack),
                (has_no_tracks, Mark::NoTrack, Mark::Track),
            ] {
                for square in squares.clone().filter(|_| is_full) {
                    if !self.board.squares[square].has(full) {
                        self.set_square(square, rest, why);
                    }
                }
            }
        }
    }

    fn line_name(&self, line: usize, column: &'static str, row: &'static str) -> &'static str {
        if line < self.board.w { column } else { row }
    }

    /// The edges that go along a column or row.
    fn along(&self, line: usize) -> Dirs {
        if line < self.board.w {
            Dirs::VERTICAL
        } else {
            Dirs::HORIZONTAL
        }
    }

    fn across(&self, line: usize) -> Dirs {
        if line < self.board.w {
            Dirs::HORIZONTAL
        } else {
            Dirs::VERTICAL
        }
    }

    /// Two squares with a track aren't joined if that makes a loop, or if it
    /// makes a path from the entrance to the exit that leaves something out.
    #[doc(alias = "solve_check_loop")]
    fn avoid_loops(&mut self) {
        let mut parts = self.board.parts();
        let start = parts.find(self.clues.entrance * self.board.w);
        let end = parts.find((self.board.h - 1) * self.board.w + self.clues.exit);
        for square in self.board.by_column() {
            for dir in [Dir::Right, Dir::Down] {
                self.avoid_loop(square, dir, &mut parts, (start, end));
            }
        }
    }

    #[doc(alias = "solve_check_loop_sub")]
    fn avoid_loop(&mut self, square: usize, dir: Dir, parts: &mut Dsf, ends: (usize, usize)) {
        let Some(other) = self.board.neighbour(square, dir) else {
            return;
        };
        let squares = &self.board.squares;
        if !squares[square].is_track
            || !squares[other].is_track
            || !squares[square].open_edges().contains(dir)
        {
            return;
        }
        let joined = (parts.find(square), parts.find(other));
        if joined.0 == joined.1 {
            self.set_edge(square, dir, Mark::NoTrack, "would close loop");
        } else if joined == ends || joined == (ends.1, ends.0) {
            let (x, y) = self.board.position(square);
            self.log.line(format_args!(
                "Adding link at ({x},{y}) would join start to end"
            ));
            let is_elsewhere = |square: usize| {
                let part = parts.find(square);
                part != ends.0 && part != ends.1
            };
            let mut tracks = (0..squares.len()).filter(|&square| squares[square].is_track);
            let is_short = |(line, &number): (usize, &i32)| {
                let squares = self.board.line(line);
                let tracks = squares.filter(|&square| self.board.squares[square].is_track);
                (tracks.count() as i32) < number
            };
            if tracks.any(is_elsewhere) {
                let why = "joins start to end but misses tracks";
                self.set_edge(square, dir, Mark::NoTrack, why);
            } else if self.clues.numbers.iter().enumerate().any(is_short) {
                let why = "joins start to end with incomplete clues";
                self.set_edge(square, dir, Mark::NoTrack, why);
            }
        }
    }

    /// The last square of a column or row is next to the only one there that has
    /// an open end, if the track can't cross the line in one square.
    #[doc(alias = "solve_check_single")]
    fn place_last(&mut self) {
        for line in 0..self.clues.numbers.len() {
            let why = self.line_name(line, "single on col", "single on row");
            let across = self.across(line);
            let squares = self.board.line(line);
            let all = &self.board.squares;
            let tracks = squares.clone().filter(|&s| all[s].is_track).count() as i32;
            let can_cross = squares.clone().any(|s| !all[s].no_tracks.meets(across));
            let mut open = squares.clone().enumerate();
            let mut open = open.by_ref().filter(|&(_, s)| all[s].tracks.len() <= 1);
            let (Some((place, square)), None) = (open.next(), open.next()) else {
                continue;
            };
            if tracks != self.number(line).saturating_sub(1) || can_cross {
                continue;
            }
            let (x, y) = self.board.position(square);
            let (start_x, start_y) = self.line_start(line);
            self.log.line(format_args!(
                "check_single from ({start_x},{start_y}): 1 match from ({x},{y})"
            ));
            for (i, square) in squares.enumerate() {
                if i.abs_diff(place) > 1 && !self.board.squares[square].is_track {
                    self.set_square(square, Mark::NoTrack, why);
                }
            }
        }
    }

    const fn line_start(&self, line: usize) -> (usize, usize) {
        if line < self.board.w {
            (line, 0)
        } else {
            (0, line - self.board.w)
        }
    }

    /// A loose end is a square whose only known edge goes along the line. Each
    /// needs another square of that line, or an edge out of it.
    #[doc(alias = "solve_check_loose_ends")]
    fn join_loose_ends(&mut self) {
        for line in 0..self.clues.numbers.len() {
            let why = self.line_name(line, "loose on col", "loose on row");
            let (along, across) = (self.along(line), self.across(line));
            let (x, y) = self.line_start(line);
            let squares: Vec<usize> = self.board.line(line).collect();
            let mut loose = vec![false; squares.len()];
            let mut complete = 0;
            let mut can_cross = false;
            for (&square, loose) in squares.iter().zip(&mut loose) {
                let square = &self.board.squares[square];
                if square.tracks.len() == 2 {
                    complete += 1;
                } else {
                    can_cross |= !square.no_tracks.meets(across);
                }
                *loose = square.tracks.len() == 1 && square.tracks.meets(along);
            }
            let count = loose.iter().filter(|&&loose| loose).count() as i32;
            let empty = self.number(line).saturating_sub(complete);

            if count > empty {
                self.log.line(format_args!(
                    "check {why} from ({x},{y}): more loose ({count}) than empty ({empty}), \
                     IMPOSSIBLE"
                ));
                self.impossible = true;
            }
            if count > 0 && count == empty {
                self.log.line(format_args!(
                    "check {why} from ({x},{y}): nloose = empty ({count}), forcing loners out."
                ));
                for (i, &square) in squares.iter().enumerate() {
                    // Two next to each other may be joined.
                    let is_loose = |i: Option<usize>| i.and_then(|i| loose.get(i)) == Some(&true);
                    if is_loose(Some(i)) && !is_loose(i.checked_sub(1)) && !is_loose(Some(i + 1)) {
                        for dir in along.iter() {
                            if !self.board.squares[square].tracks.contains(dir) {
                                self.set_edge(square, dir, Mark::NoTrack, why);
                            }
                        }
                    }
                }
            }
            if count == 1 && empty == 2 && !can_cross {
                self.log.line(format_args!(
                    "check {why} from ({x},{y}): 1 loose end, 2 empty squares, forcing parallel"
                ));
                for (&square, _) in squares.iter().zip(&loose).filter(|&(_, &loose)| loose) {
                    for dir in along.iter() {
                        self.set_edge(square, dir, Mark::Track, why);
                    }
                }
            }
        }
    }

    /// If a track in one square needs one in the next, and the line has room for
    /// just one more, then the first has none. If `is_hard`, also: if the line has
    /// just one more without, then the second has one.
    #[doc(alias = "solve_check_neighbours")]
    fn compare_neighbours(&mut self, is_hard: bool) {
        for line in 0..self.clues.numbers.len() {
            let squares: Vec<usize> = self.board.line(line).collect();
            let count = |mark| {
                let marked = squares.iter().filter(|&&s| self.board.squares[s].has(mark));
                marked.count() as i32
            };
            let number = self.number(line);
            let empty = (squares.len() as i32).saturating_sub(number);
            let is_last_track = number.saturating_sub(count(Mark::Track)) == 1;
            let is_last_empty = is_hard && empty.saturating_sub(count(Mark::NoTrack)) == 1;
            if !is_last_track && !is_last_empty {
                continue;
            }
            let (forth, back) = if line < self.board.w {
                (Dir::Down, Dir::Up)
            } else {
                (Dir::Right, Dir::Left)
            };
            for pair in squares.windows(2) {
                for (square, other, dir) in [(pair[0], pair[1], forth), (pair[1], pair[0], back)] {
                    if self.needs_neighbour(square, other, dir) {
                        self.compare_pair(line, square, other, (is_last_track, is_last_empty));
                    }
                }
            }
        }
    }

    /// Whether a track in a square has to go on to the next one. Only if neither
    /// has a mark.
    fn needs_neighbour(&self, square: usize, other: usize, dir: Dir) -> bool {
        let squares = &self.board.squares;
        let is_open = |s: usize| !squares[s].is_track && !squares[s].is_no_track;
        let mut closed = squares[square].no_tracks;
        closed.insert(dir);
        is_open(square) && is_open(other) && closed.len() > 2
    }

    #[doc(alias = "solve_check_neighbours_try")]
    fn compare_pair(
        &mut self,
        line: usize,
        square: usize,
        other: usize,
        (is_last_track, is_last_empty): (bool, bool),
    ) {
        let what = self.line_name(line, "column", "row");
        let ((x, y), (to_x, to_y)) = (self.board.position(square), self.board.position(other));
        if is_last_track {
            self.board.squares[square].is_no_track = true;
            self.log.line(format_args!(
                "square ({x},{y}) -> NOTRACK: otherwise, that and ({to_x},{to_y}) would make \
                 too many TRACK in {what}"
            ));
            self.did = true;
        }
        if is_last_empty {
            self.board.squares[other].is_track = true;
            self.log.line(format_args!(
                "square ({to_x},{to_y}) -> TRACK: otherwise, that and ({x},{y}) would make too \
                 many NOTRACK in {what}"
            ));
            self.did = true;
        }
    }

    /// The track crosses the outline of any area an even number of times. This
    /// tells an edge if all others around an area are known.
    #[doc(alias = "solve_check_bridge_parity")]
    fn count_crossings(&mut self) {
        // Squares are linked by the edges of which nothing is known. One that
        // isn't part of a loop is the only link between two areas.
        let mut loops = LoopFinder::new();
        loops.run(self.board.squares.len(), |square| {
            let open = self.board.squares[square].open_edges().iter();
            open.filter_map(|dir| self.board.neighbour(square, dir))
                .collect::<Vec<_>>()
        });
        for square in self.board.by_column() {
            for dir in [Dir::Down, Dir::Right] {
                if let Some(other) = self.board.neighbour(square, dir)
                    && !loops.is_loop_edge(square, other)
                {
                    self.count_crossings_beside(square, dir);
                }
            }
        }
    }

    /// Tells the only open edge between the area of a square and the rest.
    #[doc(alias = "solve_bridge_sub")]
    fn count_crossings_beside(&mut self, square: usize, dir: Dir) {
        let mut areas = Dsf::new(self.board.squares.len());
        for from in self.board.by_column() {
            let open = self.board.squares[from].open_edges();
            for to in [Dir::Down, Dir::Right] {
                if open.contains(to)
                    && (from, to) != (square, dir)
                    && let Some(next) = self.board.neighbour(from, to)
                {
                    areas.union(from, next);
                }
            }
        }
        let area = areas.find(square);
        let mut crossings = 0;
        for from in 0..self.board.squares.len() {
            if areas.find(from) == area {
                for to in self.board.squares[from].tracks.iter() {
                    let next = self.board.neighbour(from, to);
                    crossings += u32::from(next.is_none_or(|next| areas.find(next) != area));
                }
            }
        }
        let mark = if crossings % 2 == 1 {
            Mark::Track
        } else {
            Mark::NoTrack
        };
        self.set_edge(square, dir, mark, "parity");
    }
}

const fn name(mark: Mark) -> &'static str {
    match mark {
        Mark::Track => "TRACK",
        Mark::NoTrack => "NOTRACK",
    }
}
