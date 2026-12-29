//! The board: what is known about each square and each edge between squares.

use puzzles_core::dsf::{DisjointSets as _, Dsf};
use puzzles_core::findloop::LoopFinder;

/// A side of a square, in C's order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Dir {
    /// Towards the next column.
    Right,
    /// Towards the previous row.
    Up,
    /// Towards the previous column.
    Left,
    /// Towards the next row.
    Down,
}

impl Dir {
    /// Every side, in C's order.
    pub(super) const ALL: [Self; 4] = [Self::Right, Self::Up, Self::Left, Self::Down];

    /// The step to the next square on this side.
    #[doc(alias("DX", "DY"))]
    pub(super) const fn delta(self) -> (i32, i32) {
        match self {
            Self::Right => (1, 0),
            Self::Up => (0, -1),
            Self::Left => (-1, 0),
            Self::Down => (0, 1),
        }
    }

    pub(super) const fn opposite(self) -> Self {
        match self {
            Self::Right => Self::Left,
            Self::Up => Self::Down,
            Self::Left => Self::Right,
            Self::Down => Self::Up,
        }
    }

    /// The letter in moves and in the solver's text.
    #[doc(alias = "MOVECHAR")]
    pub(super) const fn letter(self) -> char {
        match self {
            Self::Right => 'R',
            Self::Up => 'U',
            Self::Left => 'L',
            Self::Down => 'D',
        }
    }

    pub(super) fn from_letter(letter: u8) -> Option<Self> {
        let mut all = Self::ALL.into_iter();
        all.find(|dir| dir.letter() == char::from(letter))
    }
}

/// A set of sides. As a number, right counts 1, up 2, left 4 and down 8, as in
/// descriptions.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub(super) struct Dirs(u8);

impl Dirs {
    pub(super) const HORIZONTAL: Self = Self(0b0101);
    pub(super) const VERTICAL: Self = Self(0b1010);

    /// The set with a number below 16.
    pub(super) const fn from_bits(bits: u8) -> Self {
        Self(bits & 15)
    }

    pub(super) const fn bits(self) -> u8 {
        self.0
    }

    pub(super) const fn is_empty(self) -> bool {
        self.0 == 0
    }

    #[doc(alias = "nbits")]
    pub(super) const fn len(self) -> u32 {
        self.0.count_ones()
    }

    pub(super) const fn contains(self, dir: Dir) -> bool {
        self.0 & (1 << dir as u8) != 0
    }

    pub(super) const fn meets(self, other: Self) -> bool {
        self.0 & other.0 != 0
    }

    pub(super) const fn insert(&mut self, dir: Dir) {
        self.0 |= 1 << dir as u8;
    }

    pub(super) const fn remove(&mut self, dir: Dir) {
        self.0 &= !(1 << dir as u8);
    }

    pub(super) fn iter(self) -> impl Iterator<Item = Dir> {
        Dir::ALL.into_iter().filter(move |&dir| self.contains(dir))
    }
}

/// What a square or an edge can be marked with.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    /// The track goes through it.
    #[doc(alias("S_TRACK", "E_TRACK"))]
    Track,
    /// It doesn't.
    #[doc(alias("S_NOTRACK", "E_NOTRACK"))]
    NoTrack,
}

impl Mark {
    pub(super) const fn opposite(self) -> Self {
        match self {
            Self::Track => Self::NoTrack,
            Self::NoTrack => Self::Track,
        }
    }
}

/// What is known about a square.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[expect(
    clippy::struct_excessive_bools,
    reason = "they are independent, as in C's flags"
)]
pub(super) struct Square {
    /// The edges with a track.
    pub(super) tracks: Dirs,
    /// The edges without one.
    pub(super) no_tracks: Dirs,
    /// Whether the square is marked as having a track. It can have some without.
    pub(super) is_track: bool,
    pub(super) is_no_track: bool,
    /// Whether its track is given.
    #[doc(alias = "S_CLUE")]
    pub(super) is_clue: bool,
    /// Whether its track can't be right.
    #[doc(alias = "S_ERROR")]
    pub(super) is_wrong: bool,
    /// How far along the finished track it is, from 0 to 255.
    #[doc(alias = "S_FLASH_SHIFT")]
    pub(super) progress: u8,
}

impl Square {
    pub(super) const fn has(self, mark: Mark) -> bool {
        match mark {
            Mark::Track => self.is_track,
            Mark::NoTrack => self.is_no_track,
        }
    }

    pub(super) const fn set(&mut self, mark: Mark, value: bool) {
        match mark {
            Mark::Track => self.is_track = value,
            Mark::NoTrack => self.is_no_track = value,
        }
    }

    #[doc(alias = "S_E_DIRS")]
    pub(super) const fn edges(self, mark: Mark) -> Dirs {
        match mark {
            Mark::Track => self.tracks,
            Mark::NoTrack => self.no_tracks,
        }
    }

    const fn edges_mut(&mut self, mark: Mark) -> &mut Dirs {
        match mark {
            Mark::Track => &mut self.tracks,
            Mark::NoTrack => &mut self.no_tracks,
        }
    }

    /// The edges of which nothing is known.
    pub(super) const fn open_edges(self) -> Dirs {
        Dirs(15 & !self.tracks.0 & !self.no_tracks.0)
    }

    pub(super) const fn shows_track(self) -> bool {
        self.is_track || !self.tracks.is_empty()
    }
}

/// The numbers around the grid, and where the track begins and ends.
#[doc(alias = "numbers")]
#[derive(Clone, Debug)]
pub(super) struct Clues {
    /// How many squares of each column, then of each row, have a track.
    pub(super) numbers: Vec<i32>,
    /// The row where the track comes in from the left.
    #[doc(alias = "row_s")]
    pub(super) entrance: usize,
    /// The column where it leaves at the bottom.
    #[doc(alias = "col_s")]
    pub(super) exit: usize,
}

/// The squares, row by row.
#[derive(Clone, Debug)]
pub(super) struct Board {
    pub(super) w: usize,
    pub(super) h: usize,
    pub(super) squares: Vec<Square>,
}

impl Board {
    pub(super) fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            squares: vec![Square::default(); w * h],
        }
    }

    pub(super) const fn position(&self, square: usize) -> (usize, usize) {
        (square % self.w, square / self.w)
    }

    /// The square at a column and row, if it is in the grid.
    #[doc(alias = "INGRID")]
    pub(super) fn square_at(&self, (x, y): (i32, i32)) -> Option<usize> {
        let x = usize::try_from(x).ok().filter(|&x| x < self.w)?;
        let y = usize::try_from(y).ok().filter(|&y| y < self.h)?;
        Some(y * self.w + x)
    }

    /// Every square, column by column.
    pub(super) fn by_column(&self) -> impl Iterator<Item = usize> + use<> {
        let (w, h) = (self.w, self.h);
        (0..w).flat_map(move |x| (0..h).map(move |y| y * w + x))
    }

    /// The squares of a column, or of a row for a `line` of `w` or more.
    pub(super) fn line(&self, line: usize) -> impl Iterator<Item = usize> + Clone + use<> {
        let (start, step, len) = if line < self.w {
            (line, self.w, self.h)
        } else {
            ((line - self.w) * self.w, 1, self.w)
        };
        (0..len).map(move |i| start + i * step)
    }

    /// The square on the other side of an edge, unless that is outside.
    #[doc(alias = "S_E_ADJ")]
    pub(super) const fn neighbour(&self, square: usize, dir: Dir) -> Option<usize> {
        let (x, y) = self.position(square);
        match dir {
            Dir::Left if x > 0 => Some(square - 1),
            Dir::Right if x + 1 < self.w => Some(square + 1),
            Dir::Up if y > 0 => Some(square - self.w),
            Dir::Down if y + 1 < self.h => Some(square + self.w),
            _ => None,
        }
    }

    /// Marks an edge, on both its sides.
    #[doc(alias = "S_E_SET")]
    pub(super) fn set_edge(&mut self, square: usize, dir: Dir, mark: Mark) {
        self.squares[square].edges_mut(mark).insert(dir);
        if let Some(other) = self.neighbour(square, dir) {
            self.squares[other].edges_mut(mark).insert(dir.opposite());
        }
    }

    #[doc(alias = "S_E_CLEAR")]
    pub(super) fn clear_edge(&mut self, square: usize, dir: Dir, mark: Mark) {
        self.squares[square].edges_mut(mark).remove(dir);
        if let Some(other) = self.neighbour(square, dir) {
            self.squares[other].edges_mut(mark).remove(dir.opposite());
        }
    }

    /// The squares that the track goes to from another.
    #[doc(alias = "tracks_neighbour")]
    fn linked(&self, square: usize) -> impl Iterator<Item = usize> {
        let dirs = self.squares[square].tracks.iter();
        dirs.filter_map(move |dir| self.neighbour(square, dir))
    }

    /// The parts of the track.
    pub(super) fn parts(&self) -> Dsf {
        let mut parts = Dsf::new(self.squares.len());
        for square in self.by_column() {
            for dir in [Dir::Right, Dir::Down] {
                if self.squares[square].tracks.contains(dir)
                    && let Some(other) = self.neighbour(square, dir)
                {
                    parts.union(square, other);
                }
            }
        }
        parts
    }

    fn count(&self, line: usize, is_counted: impl Fn(&Square) -> bool) -> i32 {
        let squares = self.line(line);
        squares.filter(|&s| is_counted(&self.squares[s])).count() as i32
    }

    /// Whether every column and row has its number of complete squares.
    fn has_all_numbers(&self, clues: &Clues) -> bool {
        (clues.numbers.iter().enumerate())
            .all(|(line, &number)| self.count(line, |s| s.tracks.len() == 2) == number)
    }

    /// Whether the solver has found the whole track. It never makes some of the
    /// mistakes that [`check`](Self::check) looks for.
    #[doc(alias = "check_completion")]
    pub(super) fn is_finished(&self, clues: &Clues) -> bool {
        self.has_all_numbers(clues)
            && !LoopFinder::new().run(self.squares.len(), |s| self.linked(s))
    }

    /// Marks the squares with a track that can't be right, and returns which
    /// numbers are wrong and whether the puzzle is solved.
    #[doc(alias = "check_completion")]
    pub(super) fn check(&mut self, clues: &Clues) -> (Vec<bool>, bool) {
        let mut wrong: Vec<bool> = (self.squares.iter())
            .map(|square| square.tracks.len() > 2)
            .collect();

        let mut loops = LoopFinder::new();
        if loops.run(self.squares.len(), |square| self.linked(square)) {
            for (square, wrong) in wrong.iter_mut().enumerate() {
                *wrong |= (self.linked(square)).any(|other| loops.is_loop_edge(square, other));
            }
        }

        // Once there is a track from the entrance to the exit, there may not be
        // any other.
        let mut parts = self.parts();
        let part = parts.find(clues.entrance * self.w);
        let is_connected = part == parts.find((self.h - 1) * self.w + clues.exit);
        if is_connected {
            for (square, wrong) in wrong.iter_mut().enumerate() {
                *wrong |= self.squares[square].shows_track() && parts.find(square) != part;
            }
        }
        let has_path = is_connected && !wrong.contains(&true);
        for (square, wrong) in self.squares.iter_mut().zip(wrong) {
            square.is_wrong = wrong;
        }

        // A square counts for the numbers as soon as there is any track, but only
        // with both its edges when there is a path.
        let wrong_numbers = clues.numbers.iter().enumerate().map(|(line, &number)| {
            let len = if line < self.w { self.h } else { self.w } as i32;
            self.count(line, |square| square.shows_track()) > number
                || self.count(line, |square| square.is_no_track) > len.saturating_sub(number)
                || has_path && self.count(line, |square| square.tracks.len() == 2) != number
        });
        let wrong_numbers: Vec<bool> = wrong_numbers.collect();
        let is_solved = has_path && !wrong_numbers.contains(&true) && self.has_all_numbers(clues);
        if is_solved {
            self.set_progress(clues);
        }
        (wrong_numbers, is_solved)
    }

    /// Follows a finished track and notes how far along each square is.
    #[doc(alias = "set_flash_data")]
    fn set_progress(&mut self, clues: &Clues) {
        let total: i64 = clues.numbers[..self.w].iter().map(|&n| i64::from(n)).sum();
        let step = 255_i64.checked_div(total - 1).unwrap_or(0);
        let mut square = clues.entrance * self.w;
        let mut from = Dir::Left;
        for i in 0..total {
            self.squares[square].progress = (i * step) as u8;
            let mut others = self.squares[square].tracks;
            others.remove(from);
            // A track that a player can lay has one other edge. With a typed-in
            // puzzle whose track starts elsewhere, C goes on forever.
            let mut others = others.iter();
            let (Some(dir), None) = (others.next(), others.next()) else {
                return;
            };
            let Some(next) = self.neighbour(square, dir) else {
                return;
            };
            square = next;
            from = dir.opposite();
        }
    }

    /// Whether a player may mark or clear a square.
    ///
    /// Squares with a given track stay as they are, and one can't be both with
    /// and without a track.
    #[doc(alias = "ui_can_flip_square")]
    pub(super) fn can_flip_square(&self, square: usize, mark: Mark) -> bool {
        let square = &self.squares[square];
        if square.is_clue {
            return false;
        }
        square.has(mark)
            || match mark {
                Mark::Track => !square.is_no_track,
                Mark::NoTrack => !square.shows_track(),
            }
    }

    /// Whether a player may mark or clear an edge. Those around the grid stay as
    /// they are, and the track can't fork.
    #[doc(alias = "ui_can_flip_edge")]
    pub(super) fn can_flip_edge(&self, square: usize, dir: Dir, mark: Mark) -> bool {
        let Some(other) = self.neighbour(square, dir) else {
            return false;
        };
        let ends = [&self.squares[square], &self.squares[other]];
        let is_set = ends[0].edges(mark).contains(dir);
        match mark {
            Mark::Track => {
                !ends.iter().any(|end| end.is_clue)
                    && (is_set
                        || !ends[0].no_tracks.contains(dir)
                            && (ends.iter()).all(|end| !end.is_no_track && end.tracks.len() < 2))
            }
            Mark::NoTrack => is_set || !ends[0].tracks.contains(dir),
        }
    }
}
