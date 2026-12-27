//! The islands, the bridges between them, and the checks that both the game and
//! the solver make.

use std::rc::Rc;

use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::findloop::LoopFinder;

/// The directions a bridge can run in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Axis {
    Horizontal,
    Vertical,
}

impl Axis {
    pub(super) const BOTH: [Self; 2] = [Self::Horizontal, Self::Vertical];

    pub(super) const fn other(self) -> Self {
        match self {
            Self::Horizontal => Self::Vertical,
            Self::Vertical => Self::Horizontal,
        }
    }
}

/// A side of an island that isn't at the edge of the grid.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Way {
    pub dx: i32,
    pub dy: i32,
    /// The square next to the island.
    pub next: usize,
    /// The nearest island on that side.
    #[doc(alias = "off")]
    pub to: Option<usize>,
}

impl Way {
    pub(super) const fn axis(self) -> Axis {
        if self.dx == 0 {
            Axis::Vertical
        } else {
            Axis::Horizontal
        }
    }

    /// Whether it goes right or down. Each pair of islands has one such way.
    pub(super) const fn is_forward(self) -> bool {
        self.dx > 0 || self.dy > 0
    }
}

#[derive(Clone, Debug)]
pub(super) struct Island {
    pub x: i32,
    pub y: i32,
    /// Its square's number, row by row.
    pub square: usize,
    /// The clue.
    pub count: i32,
    /// Left, right, up and down, without those that leave the grid.
    #[doc(alias = "surrounds")]
    pub ways: Vec<Way>,
}

/// Where the islands are, which never changes during a game.
#[derive(Clone, Debug)]
pub(super) struct Layout {
    pub w: usize,
    pub h: usize,
    pub islands: Vec<Island>,
    /// The island on each square.
    #[doc(alias = "gridi")]
    pub island_at: Vec<Option<usize>>,
}

impl Layout {
    pub(super) fn new(w: usize, h: usize) -> Self {
        Self {
            w,
            h,
            islands: Vec::new(),
            island_at: vec![None; w * h],
        }
    }

    /// The number of a square, if it is in the grid.
    pub(super) fn square(&self, x: i32, y: i32) -> Option<usize> {
        let x = usize::try_from(x).ok().filter(|&x| x < self.w)?;
        let y = usize::try_from(y).ok().filter(|&y| y < self.h)?;
        Some(y * self.w + x)
    }

    /// The island on a square, or `None` also outside the grid.
    pub(super) fn island(&self, x: i32, y: i32) -> Option<usize> {
        self.island_at[self.square(x, y)?]
    }

    /// Adds an island. Its ways lead nowhere until [`link`](Self::link).
    #[doc(alias = "island_add")]
    pub(super) fn add(&mut self, square: usize, count: i32) -> usize {
        let (x, y) = ((square % self.w) as i32, (square / self.w) as i32);
        let ways = [(-1, 0), (1, 0), (0, -1), (0, 1)]
            .into_iter()
            .filter_map(|(dx, dy)| {
                Some(Way {
                    dx,
                    dy,
                    next: self.square(x + dx, y + dy)?,
                    to: None,
                })
            })
            .collect();
        let island = self.islands.len();
        self.island_at[square] = Some(island);
        self.islands.push(Island {
            x,
            y,
            square,
            count,
            ways,
        });
        island
    }

    /// Finds the nearest islands on every side of each, once all are there.
    #[doc(alias("island_find_orthogonal", "map_find_orthogonal"))]
    pub(super) fn link(&mut self) {
        for island in 0..self.islands.len() {
            let (x, y) = (self.islands[island].x, self.islands[island].y);
            for way in 0..self.islands[island].ways.len() {
                let Way { dx, dy, .. } = self.islands[island].ways[way];
                self.islands[island].ways[way].to = (1..)
                    .map_while(|i| self.square(x + i * dx, y + i * dy))
                    .find_map(|square| self.island_at[square]);
            }
        }
    }

    /// The squares between two islands in the same row or column, from the left
    /// or the top.
    pub(super) fn between(&self, a: usize, b: usize) -> impl Iterator<Item = usize> + use<> {
        let (a, b) = (self.islands[a].square, self.islands[b].square);
        let step = if a / self.w == b / self.w { 1 } else { self.w };
        (a.min(b) + step..a.max(b)).step_by(step)
    }

    /// The pairs of islands that a bridge could join, with its axis.
    pub(super) fn pairs(&self) -> impl Iterator<Item = (usize, usize, Axis)> + '_ {
        self.islands.iter().enumerate().flat_map(|(island, from)| {
            let forward = from.ways.iter().filter(|way| way.is_forward());
            forward.filter_map(move |way| Some((island, way.to?, way.axis())))
        })
    }
}

/// What is on a square that isn't an island, in one direction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Lane {
    /// Whether there are bridges, [`Square::bridges`] of them.
    #[doc(alias("G_LINEV", "G_LINEH"))]
    pub has_bridge: bool,
    /// Whether an island at one of the ends is locked.
    #[doc(alias("G_MARKV", "G_MARKH"))]
    pub locked: bool,
    /// Whether the player or the solver ruled bridges out.
    #[doc(alias("G_NOLINEV", "G_NOLINEH"))]
    pub ruled_out: bool,
    /// How many bridges the solver allows at most.
    #[doc(alias("maxv", "maxh"))]
    pub max: i32,
    /// How many bridges can be here; 0 if another bridge crosses.
    #[doc(alias("possv", "possh"))]
    pub possible: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Square {
    lanes: [Lane; 2],
    /// The number of bridges, for the direction that has some. A move from a
    /// file can make bridges cross; both then have the number of the last.
    #[doc(alias = "lines")]
    pub bridges: i32,
    /// Whether the island on it, if there is one, is locked.
    #[doc(alias = "G_MARK")]
    pub locked: bool,
    /// Whether it is part of a loop that isn't allowed, or of a finished group
    /// of islands that isn't connected with the others.
    #[doc(alias = "G_WARN")]
    pub wrong: bool,
}

impl Square {
    pub(super) const fn lane(&self, axis: Axis) -> &Lane {
        &self.lanes[axis as usize]
    }

    const fn lane_mut(&mut self, axis: Axis) -> &mut Lane {
        &mut self.lanes[axis as usize]
    }

    /// The number of bridges in a direction.
    #[doc(alias = "GRIDCOUNT")]
    pub(super) const fn count(&self, axis: Axis) -> i32 {
        if self.lane(axis).has_bridge {
            self.bridges
        } else {
            0
        }
    }
}

/// The islands and the bridges between them.
#[derive(Clone, Debug)]
pub(super) struct Board {
    pub layout: Rc<Layout>,
    pub squares: Vec<Square>,
    pub allow_loops: bool,
    /// The most bridges between two islands.
    #[doc(alias = "maxb")]
    pub max_bridges: i32,
}

impl Board {
    /// A board without bridges.
    pub(super) fn new(layout: Rc<Layout>, allow_loops: bool, max_bridges: i32) -> Self {
        let lane = Lane {
            has_bridge: false,
            locked: false,
            ruled_out: false,
            max: max_bridges,
            possible: 0,
        };
        let square = Square {
            lanes: [lane; 2],
            bridges: 0,
            locked: false,
            wrong: false,
        };
        let mut board = Self {
            squares: vec![square; layout.island_at.len()],
            layout,
            allow_loops,
            max_bridges,
        };
        board.update_possible();
        board
    }

    /// Removes everything but the islands, and the limits the solver found.
    #[doc(alias = "map_clear")]
    pub(super) fn clear(&mut self) {
        for square in &mut self.squares {
            square.locked = false;
            square.wrong = false;
            for lane in &mut square.lanes {
                lane.has_bridge = false;
                lane.locked = false;
                lane.ruled_out = false;
            }
        }
    }

    /// Works out how many bridges can be between each pair of islands.
    #[doc(alias = "map_update_possibles")]
    pub(super) fn update_possible(&mut self) {
        let layout = Rc::clone(&self.layout);
        for (a, b, axis) in layout.pairs() {
            let clues = layout.islands[a].count.min(layout.islands[b].count);
            let mut possible = clues.min(self.max_bridges);
            for square in layout.between(a, b) {
                let square = &self.squares[square];
                let lane = square.lane(axis);
                if lane.ruled_out || square.lane(axis.other()).has_bridge {
                    possible = 0;
                }
                possible = possible.min(lane.max);
            }
            for square in layout.between(a, b) {
                self.squares[square].lane_mut(axis).possible = possible;
            }
        }
    }

    fn lanes_between(&mut self, a: usize, b: usize, mut change: impl FnMut(&mut Square, Axis)) {
        let islands = &self.layout.islands;
        let axis = if islands[a].y == islands[b].y {
            Axis::Horizontal
        } else {
            Axis::Vertical
        };
        for square in self.layout.between(a, b) {
            change(&mut self.squares[square], axis);
        }
    }

    /// Sets the number of bridges between two islands in a row or column.
    #[doc(alias = "island_join")]
    pub(super) fn set_bridges(&mut self, a: usize, b: usize, count: i32) {
        self.lanes_between(a, b, |square, axis| {
            square.lane_mut(axis).has_bridge = count > 0;
            if count > 0 {
                square.bridges = count;
            }
        });
    }

    /// Rules out bridges between two islands, or allows them again.
    #[doc(alias = "island_join")]
    pub(super) fn toggle_ruled_out(&mut self, a: usize, b: usize) {
        self.lanes_between(a, b, |square, axis| {
            square.lane_mut(axis).ruled_out ^= true;
        });
    }

    /// Limits the number of bridges between two islands.
    #[doc(alias = "island_join")]
    pub(super) fn set_max(&mut self, a: usize, b: usize, max: i32) {
        self.lanes_between(a, b, |square, axis| square.lane_mut(axis).max = max);
    }

    /// Locks an island and the squares between it and those around it, or
    /// unlocks them.
    #[doc(alias = "island_togglemark")]
    pub(super) fn toggle_lock(&mut self, island: usize) {
        let layout = Rc::clone(&self.layout);
        self.squares[layout.islands[island].square].locked ^= true;
        for square in &mut self.squares {
            for lane in &mut square.lanes {
                lane.locked = false;
            }
        }
        for (a, b, axis) in layout.pairs() {
            if self.is_locked(a) || self.is_locked(b) {
                for square in layout.between(a, b) {
                    self.squares[square].lane_mut(axis).locked = true;
                }
            }
        }
    }

    pub(super) fn is_locked(&self, island: usize) -> bool {
        self.squares[self.layout.islands[island].square].locked
    }

    /// What is next to an island on one side.
    pub(super) fn lane(&self, way: Way) -> &Lane {
        self.squares[way.next].lane(way.axis())
    }

    /// The number of bridges from an island to one side.
    pub(super) fn count_on(&self, way: Way) -> i32 {
        self.squares[way.next].count(way.axis())
    }

    /// The number of bridges from an island.
    #[doc(alias = "island_countbridges")]
    pub(super) fn count_at(&self, island: usize) -> i32 {
        let ways = &self.layout.islands[island].ways;
        ways.iter().map(|&way| self.count_on(way)).sum()
    }

    /// How many bridges an island that needs `missing` more could get on one
    /// side.
    #[doc(alias = "island_adjspace")]
    pub(super) fn space_on(&self, way: Way, missing: i32) -> i32 {
        let lane = self.lane(way);
        let left = lane.max - self.count_on(way);
        lane.possible.min(missing).min(left)
    }

    /// Whether an island can't get as many bridges as its clue says. A locked
    /// one must have them already.
    #[doc(alias = "island_impossible")]
    pub(super) fn is_impossible(&self, island: usize, is_locked: bool) -> bool {
        let layout = &self.layout;
        let Island { count, ways, .. } = &layout.islands[island];
        let missing = count - self.count_at(island);
        if missing < 0 || (is_locked && missing > 0) {
            return true;
        }
        let space: i32 = ways.iter().map(|&way| self.space_on(way, missing)).sum();
        if space < missing {
            return true;
        }

        // What the islands around it can take.
        let around: i32 = ways
            .iter()
            .filter(|&&way| self.lane(way).possible != 0)
            .filter_map(|&way| {
                let to = way.to?;
                let free = layout.islands[to].count - self.count_at(to);
                (free > 0).then(|| free.min(self.lane(way).max - self.count_on(way)))
            })
            .sum();
        around < missing
    }

    /// The squares next to this one that a bridge goes on to.
    #[doc(alias = "bridges_neighbour")]
    fn connected(&self, square: usize) -> impl Iterator<Item = usize> + use<> {
        let layout = &self.layout;
        let mut found = [None; 4];
        if let Some(island) = layout.island_at[square] {
            for (found, &way) in found.iter_mut().zip(&layout.islands[island].ways) {
                *found = self.lane(way).has_bridge.then_some(way.next);
            }
        } else {
            // Only the vertical ones where bridges cross, as in C.
            let [horizontal, vertical] =
                Axis::BOTH.map(|axis| self.squares[square].lane(axis).has_bridge);
            let step = if vertical { layout.w } else { 1 };
            if horizontal || vertical {
                for (found, next) in found.iter_mut().zip([square - step, square + step]) {
                    let lanes = &self.squares[next];
                    let goes_on = layout.island_at[next].is_some()
                        || (horizontal && lanes.lane(Axis::Horizontal).has_bridge)
                        || (vertical && lanes.lane(Axis::Vertical).has_bridge);
                    *found = goes_on.then_some(next);
                }
            }
        }
        found.into_iter().flatten()
    }

    /// Whether there is a loop. Marks its squares as wrong.
    #[doc(alias = "map_hasloops")]
    fn find_loops(&mut self) -> bool {
        let mut finder = LoopFinder::new();
        let has_loop = finder.run(self.squares.len(), |square| self.connected(square));
        if has_loop {
            for square in 0..self.squares.len() {
                if self
                    .connected(square)
                    .any(|next| finder.is_loop_edge(square, next))
                {
                    self.squares[square].wrong = true;
                }
            }
        }
        has_loop
    }

    /// The squares that are connected by bridges.
    #[doc(alias = "map_group")]
    pub(super) fn groups(&self) -> Dsf {
        let layout = &self.layout;
        let mut groups = Dsf::new(self.squares.len());
        for from in &layout.islands {
            for way in from.ways.iter().filter(|way| way.is_forward()) {
                if let Some(to) = way.to
                    && self.lane(*way).has_bridge
                {
                    let step = if way.dx == 0 { layout.w } else { 1 };
                    let to = layout.islands[to].square;
                    for square in (from.square..=to).step_by(step).skip(1) {
                        groups.union(from.square, square);
                    }
                }
            }
        }
        groups
    }

    /// Whether every island of a group, given by its canonical square, has all
    /// its bridges, and how many islands it has.
    #[doc(alias = "map_group_check")]
    pub(super) fn check_group(&self, groups: &mut Dsf, group: usize) -> (bool, usize) {
        let mut is_full = true;
        let mut islands = 0;
        for (island, at) in self.layout.islands.iter().enumerate() {
            if groups.find(at.square) == group {
                islands += 1;
                is_full = is_full && self.count_at(island) == at.count;
            }
        }
        (is_full, islands)
    }

    /// Whether the puzzle is solved. Marks loops that aren't allowed, or if
    /// there are none, finished groups that aren't connected with the others.
    #[doc(alias("map_check", "map_group_full"))]
    pub(super) fn check(&mut self) -> bool {
        // As in C, marks only go once there are no loops.
        if !self.allow_loops && self.find_loops() {
            return false;
        }
        for square in &mut self.squares {
            square.wrong = false;
        }

        let layout = Rc::clone(&self.layout);
        let mut groups = self.groups();
        let mut checked = vec![false; self.squares.len()];
        for island in &layout.islands {
            let group = groups.find(island.square);
            if std::mem::replace(&mut checked[group], true) {
                continue;
            }
            let (is_full, islands) = self.check_group(&mut groups, group);
            if !is_full {
                continue;
            }
            if islands == layout.islands.len() {
                return true;
            }
            for square in 0..self.squares.len() {
                if groups.find(square) == group {
                    self.squares[square].wrong = true;
                }
            }
        }
        false
    }
}
