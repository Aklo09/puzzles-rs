//! The grid, its dominoes and numbers, and what is wrong with the magnets on it.

/// What a square is once its domino is filled in.
#[doc(alias("GRID2CHAR", "CHAR2GRID"))]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Charge {
    /// Half of a domino that isn't a magnet, or a square without a domino.
    Neutral,
    /// The + end of a magnet.
    Positive,
    /// The − end of a magnet.
    Negative,
}

impl Charge {
    /// In the order in which C looks at them.
    pub(super) const ALL: [Self; 3] = [Self::Neutral, Self::Positive, Self::Negative];
    /// The two ends of a magnet, in the order in which C looks at them.
    pub(super) const POLES: [Self; 2] = [Self::Positive, Self::Negative];

    /// The other half of a domino.
    #[doc(alias = "OPPOSITE")]
    pub(super) const fn opposite(self) -> Self {
        match self {
            Self::Neutral => Self::Neutral,
            Self::Positive => Self::Negative,
            Self::Negative => Self::Positive,
        }
    }

    /// The word in the solver's log.
    #[doc(alias = "cellnames")]
    pub(super) const fn name(self) -> &'static str {
        match self {
            Self::Neutral => "neutral",
            Self::Positive => "positive",
            Self::Negative => "negative",
        }
    }
}

/// Which half of its domino a square is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Half {
    Left,
    Right,
    Top,
    Bottom,
}

/// The grid and where its dominoes lie. Squares are numbered row by row.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Layout {
    pub w: usize,
    pub h: usize,
    /// For each square, the other one of its domino, or itself if it has none.
    #[doc(alias = "dominoes")]
    pub partner: Vec<usize>,
}

impl Layout {
    pub(super) const fn area(&self) -> usize {
        self.partner.len()
    }

    /// The column and row of a square.
    pub(super) const fn position(&self, square: usize) -> (usize, usize) {
        (square % self.w, square / self.w)
    }

    /// The square at a column and row, if they are in the grid.
    #[doc(alias = "INGRID")]
    pub(super) fn square(&self, (x, y): (i32, i32)) -> Option<usize> {
        let x = usize::try_from(x).ok().filter(|&x| x < self.w)?;
        let y = usize::try_from(y).ok().filter(|&y| y < self.h)?;
        Some(y * self.w + x)
    }

    /// Whether no domino covers a square. It is neutral for good.
    pub(super) fn is_single(&self, square: usize) -> bool {
        self.partner[square] == square
    }

    /// Which half of its domino a square is, or `None` if it has none.
    pub(super) fn half(&self, square: usize) -> Option<Half> {
        let other = self.partner[square];
        if other == square {
            None
        } else if other == square + 1 {
            Some(Half::Left)
        } else if other + 1 == square {
            Some(Half::Right)
        } else if other > square {
            Some(Half::Top)
        } else {
            Some(Half::Bottom)
        }
    }

    /// The squares that share an edge with a square: to its left, to its right,
    /// above and below.
    #[doc(alias("dx", "dy"))]
    pub(super) fn neighbours(&self, square: usize) -> impl Iterator<Item = usize> + use<> {
        let (x, y) = self.position(square);
        [
            (x > 0).then(|| square - 1),
            (x + 1 < self.w).then_some(square + 1),
            (y > 0).then(|| square - self.w),
            (y + 1 < self.h).then_some(square + self.w),
        ]
        .into_iter()
        .flatten()
    }

    /// The columns, then the rows.
    pub(super) fn lines(&self) -> impl Iterator<Item = Line> + use<> {
        let (w, h) = (self.w, self.h);
        (0..w)
            .map(move |x| Line {
                index: x,
                name: "column",
                number: x,
                start: x,
                step: w,
                len: h,
            })
            .chain((0..h).map(move |y| Line {
                index: w + y,
                name: "row",
                number: y,
                start: y * w,
                step: 1,
                len: w,
            }))
    }
}

/// A column or a row.
#[doc(alias("rowcol", "mkrowcol"))]
#[derive(Clone, Copy, Debug)]
pub(super) struct Line {
    /// Its place among the columns and then the rows.
    pub index: usize,
    /// The word in the solver's log.
    pub name: &'static str,
    /// Its place among the columns, or among the rows.
    pub number: usize,
    start: usize,
    /// From one of its squares to the next.
    #[doc(alias = "di")]
    pub step: usize,
    len: usize,
}

impl Line {
    pub(super) fn squares(self) -> impl Iterator<Item = usize> + Clone {
        (0..self.len).map(move |i| self.start + i * self.step)
    }
}

/// How many squares of each charge a column or row has, by [`Charge`]. `None`
/// if the puzzle doesn't say.
pub(super) type Targets = [Option<i32>; 3];

/// The numbers of the columns, then of the rows.
#[doc(alias("colcount", "rowcount"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Clues(pub Vec<Targets>);

impl Clues {
    /// Counts a full grid.
    pub(super) fn count(layout: &Layout, charges: &[Charge]) -> Self {
        let lines = layout.lines().map(|line| {
            Charge::ALL.map(|charge| {
                let count = line.squares().filter(|&i| charges[i] == charge).count();
                Some(count as i32)
            })
        });
        Self(lines.collect())
    }
}

/// How far a grid is from a solution.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Progress {
    /// Two equal poles touch, or a column or row has too many of one.
    Wrong,
    /// Something is missing.
    Incomplete,
    /// It is a solution.
    Done,
}

/// Checks a grid, in which `None` is a square that isn't filled in.
#[doc(alias = "check_completion")]
pub(super) fn check(layout: &Layout, clues: &Clues, charges: &[Option<Charge>]) -> Progress {
    let mut is_incomplete = charges.iter().any(Option::is_none);
    for line in layout.lines() {
        for pole in Charge::POLES {
            let Some(target) = clues.0[line.index][pole as usize] else {
                continue;
            };
            let is_pole = |&i: &usize| charges[i] == Some(pole);
            let count = line.squares().filter(is_pole).count() as i32;
            if count > target {
                return Progress::Wrong;
            }
            is_incomplete |= count < target;
        }
    }
    if (0..layout.area()).any(|i| is_repelled(layout, charges, i)) {
        Progress::Wrong
    } else if is_incomplete {
        Progress::Incomplete
    } else {
        Progress::Done
    }
}

/// Whether a square has a pole that touches an equal one.
#[doc(alias = "GS_ERROR")]
pub(super) fn is_repelled(layout: &Layout, charges: &[Option<Charge>], square: usize) -> bool {
    matches!(charges[square], Some(Charge::Positive | Charge::Negative))
        && (layout.neighbours(square)).any(|i| charges[i] == charges[square])
}
