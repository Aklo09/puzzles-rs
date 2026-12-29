//! The grid, and which squares its lights reach.

/// A direction from a square to the next, in the order in which C looks at the
/// squares around one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Dir {
    Left,
    Right,
    Up,
    Down,
}

impl Dir {
    const ALL: [Self; 4] = [Self::Left, Self::Right, Self::Up, Self::Down];
}

/// What the player or the solver put on a white square.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mark {
    /// A light.
    Light,
    /// There can't be a light here.
    #[doc(alias = "F_IMPOSSIBLE")]
    NonLight,
}

/// What is in a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Square {
    /// A black square, with or without the number of lights beside it.
    Black(Option<u8>),
    /// A white square.
    White {
        /// What is on it.
        mark: Option<Mark>,
        /// How many lights reach it, counting its own.
        lights: u32,
    },
}

impl Square {
    /// A white square with nothing on it and no light.
    pub(super) const DARK: Self = Self::White {
        mark: None,
        lights: 0,
    };

    pub(super) const fn is_black(self) -> bool {
        matches!(self, Self::Black(_))
    }

    pub(super) const fn is_light(self) -> bool {
        matches!(
            self,
            Self::White {
                mark: Some(Mark::Light),
                ..
            }
        )
    }

    /// A white square that no light reaches, whatever is on it.
    pub(super) const fn is_dark(self) -> bool {
        matches!(self, Self::White { lights: 0, .. })
    }

    /// Whether a light can be here: the square is white and dark, and not ruled
    /// out.
    #[doc(alias = "could_place_light")]
    pub(super) const fn has_room(self) -> bool {
        matches!(
            self,
            Self::White {
                mark: None,
                lights: 0
            }
        )
    }

    pub(super) const fn clue(self) -> Option<u8> {
        match self {
            Self::Black(clue) => clue,
            Self::White { .. } => None,
        }
    }
}

/// The size of a grid. Squares are numbered row by row.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Size {
    pub w: usize,
    pub h: usize,
}

impl Size {
    pub(super) const fn area(self) -> usize {
        self.w * self.h
    }

    /// The column and row of a square.
    pub(super) const fn position(self, square: usize) -> (usize, usize) {
        (square % self.w, square / self.w)
    }

    /// The square at a column and row, if they are in the grid.
    pub(super) fn square(self, (x, y): (i32, i32)) -> Option<usize> {
        let x = usize::try_from(x).ok().filter(|&x| x < self.w)?;
        let y = usize::try_from(y).ok().filter(|&y| y < self.h)?;
        Some(y * self.w + x)
    }

    /// All squares, column by column: the order of most of C's loops.
    pub(super) fn by_column(self) -> impl Iterator<Item = usize> {
        (0..self.w).flat_map(move |x| (0..self.h).map(move |y| y * self.w + x))
    }

    /// The up to four squares that share an edge with a square.
    #[doc(alias = "get_surrounds")]
    pub(super) fn neighbours(self, square: usize) -> impl Iterator<Item = usize> {
        let (x, y) = self.position(square);
        Dir::ALL.into_iter().filter_map(move |dir| match dir {
            Dir::Left => (x > 0).then(|| square - 1),
            Dir::Right => (x + 1 < self.w).then(|| square + 1),
            Dir::Up => (y > 0).then(|| square - self.w),
            Dir::Down => (y + 1 < self.h).then(|| square + self.w),
        })
    }
}

/// The squares that a light would reach: those in its row and column up to the
/// next black square. They are also the ones from which a light would reach it.
#[doc(alias = "ll_data")]
#[derive(Clone, Copy, Debug)]
pub(super) struct Reach {
    size: Size,
    from: (usize, usize),
    /// The first and last column in its row.
    columns: (usize, usize),
    /// The first and last row in its column.
    rows: (usize, usize),
}

impl Reach {
    /// The squares other than the one in the middle: the row, then the column.
    pub(super) fn others(self) -> impl Iterator<Item = usize> {
        let (x, y) = self.from;
        self.row()
            .chain(self.column().filter(move |&s| s != y * self.size.w + x))
    }

    /// The squares with the one in the middle, which comes in its column.
    #[doc(alias = "FOREACHLIT")]
    pub(super) fn all(self) -> impl Iterator<Item = usize> {
        self.row().chain(self.column())
    }

    fn row(self) -> impl Iterator<Item = usize> {
        let (x, y) = self.from;
        (self.columns.0..=self.columns.1)
            .filter(move |&column| column != x)
            .map(move |column| y * self.size.w + column)
    }

    fn column(self) -> impl Iterator<Item = usize> {
        let x = self.from.0;
        (self.rows.0..=self.rows.1).map(move |row| row * self.size.w + x)
    }
}

/// The squares, row by row.
#[derive(Clone, Debug)]
pub(super) struct Board {
    pub size: Size,
    pub squares: Vec<Square>,
}

impl Board {
    /// What a light on a square would reach.
    #[doc(alias = "list_lights")]
    pub(super) fn reach(&self, square: usize) -> Reach {
        let size = self.size;
        let (x, y) = size.position(square);
        // How far it is to the last square before a black one.
        let run = |squares: &mut dyn Iterator<Item = usize>| {
            squares.take_while(|&s| !self.squares[s].is_black()).count()
        };
        Reach {
            size,
            from: (x, y),
            columns: (
                x - run(&mut (0..x).rev().map(|x| y * size.w + x)),
                x + run(&mut (x + 1..size.w).map(|x| y * size.w + x)),
            ),
            rows: (
                y - run(&mut (0..y).rev().map(|y| y * size.w + x)),
                y + run(&mut (y + 1..size.h).map(|y| y * size.w + x)),
            ),
        }
    }

    /// Puts a light on a white square or takes it away, with what it reaches.
    /// A square without its light has nothing on it.
    pub(super) fn set_light(&mut self, square: usize, on: bool) {
        if self.squares[square].is_light() == on {
            return;
        }
        for s in self.reach(square).all() {
            if let Square::White { lights, .. } = &mut self.squares[s] {
                *lights = if on { *lights + 1 } else { *lights - 1 };
            }
        }
        self.set_mark(square, on.then_some(Mark::Light));
    }

    /// Changes what is on a white square, but not which squares are lit.
    pub(super) fn set_mark(&mut self, square: usize, new: Option<Mark>) {
        if let Square::White { mark, .. } = &mut self.squares[square] {
            *mark = new;
        }
    }

    /// Whether a light reaches another.
    #[doc(alias = "grid_overlap")]
    pub(super) fn has_overlap(&self) -> bool {
        (self.squares.iter()).any(|&square| match square {
            Square::White {
                mark: Some(Mark::Light),
                lights,
            } => lights > 1,
            _ => false,
        })
    }

    /// Whether every white square is lit, no light reaches another, and the
    /// numbers are right.
    #[doc(alias = "grid_correct")]
    pub(super) fn is_solved(&self) -> bool {
        !self.squares.iter().any(|square| square.is_dark())
            && !self.has_overlap()
            && (self.squares.iter().enumerate()).all(|(i, square)| {
                square
                    .clue()
                    .is_none_or(|clue| self.lights_beside(i) == usize::from(clue))
            })
    }

    /// How many lights are next to a square.
    pub(super) fn lights_beside(&self, square: usize) -> usize {
        self.size
            .neighbours(square)
            .filter(|&s| self.squares[s].is_light())
            .count()
    }

    /// Whether a number has too many lights beside it, or no room for enough.
    #[doc(alias = "number_wrong")]
    pub(super) fn is_wrong(&self, square: usize, clue: u8) -> bool {
        let lights = self.lights_beside(square);
        let around = self.size.neighbours(square);
        let room = around.filter(|&s| self.squares[s].has_room()).count();
        let clue = usize::from(clue);
        lights > clue || lights + room < clue
    }
}
