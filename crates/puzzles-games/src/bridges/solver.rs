//! Bridges' solver. It adds bridges, locks finished islands and rules bridges
//! out by three groups of rules until none applies, and never guesses.

use std::rc::Rc;

use puzzles_core::dsf::{DisjointSets, Dsf};

use super::board::{Board, Layout, Way};

/// The difficulty at which every rule is used.
pub(super) const HARDEST: i32 = 10;

/// Solves a puzzle from its clues, removing what is on the board. Returns
/// `true` if it is solved; if not, the board has what was found. Limits that an
/// earlier call found stay.
#[doc(alias = "solve_from_scratch")]
pub(super) fn solve(board: &mut Board, difficulty: i32) -> bool {
    board.clear();
    board.update_possible();
    solve_further(board, difficulty)
}

/// Goes on from what is on the board.
#[doc(alias("solve_for_hint", "solve_sub"))]
pub(super) fn solve_further(board: &mut Board, difficulty: i32) -> bool {
    let groups = board.groups();
    let mut solver = Solver {
        layout: Rc::clone(&board.layout),
        board,
        groups,
    };
    solver.run(difficulty) && board.check()
}

/// An island that has or gets more bridges than it can.
struct Contradiction;

struct Solver<'a> {
    layout: Rc<Layout>,
    board: &'a mut Board,
    /// The squares of islands that are connected.
    #[doc(alias = "dsf")]
    groups: Dsf,
}

impl Solver<'_> {
    /// Applies the rules until none does. Returns `false` if there is no
    /// solution.
    fn run(&mut self, difficulty: i32) -> bool {
        let islands = 0..self.layout.islands.len();
        loop {
            let mut changed = false;
            for island in islands.clone() {
                match self.fill_island(island) {
                    Ok(island_changed) => changed |= island_changed,
                    Err(Contradiction) => return false,
                }
            }
            if changed {
                continue;
            }
            if difficulty < 1 {
                return true;
            }

            for island in islands.clone() {
                if !self.board.is_locked(island) {
                    changed |= self.check_ways(island);
                }
            }
            if changed {
                continue;
            }
            if difficulty < 2 {
                return true;
            }

            for island in islands.clone() {
                changed |= self.avoid_finished_groups(island);
            }
            if !changed {
                return true;
            }
        }
    }

    fn ways(&self, island: usize) -> Vec<Way> {
        self.layout.islands[island].ways.clone()
    }

    fn missing(&self, island: usize) -> i32 {
        self.layout.islands[island].count - self.board.count_at(island)
    }

    /// Sets the number of bridges on one side of an island.
    #[doc(alias = "solve_join")]
    fn set_bridges(&mut self, island: usize, way: Way, count: i32) {
        let Some(to) = way.to else { return };
        self.board.set_bridges(island, to, count);
        if count > 0 {
            let islands = &self.layout.islands;
            self.groups
                .union(islands[island].square, islands[to].square);
        }
    }

    /// Rules out bridges on one side of an island.
    fn rule_out(&mut self, island: usize, way: Way) {
        if let Some(to) = way.to {
            self.board.toggle_ruled_out(island, to);
        }
    }

    /// The most bridges on one side of an island: those there are if it leads
    /// to a locked island, and otherwise as many as are possible.
    #[doc(alias = "island_isadj")]
    fn most_on(&self, way: Way) -> i32 {
        let lane = self.board.lane(way);
        if lane.locked {
            self.board.count_on(way)
        } else {
            lane.possible
        }
    }

    /// How many bridges can be added on one side.
    #[doc(alias = "island_adjspace")]
    fn space_on(&self, way: Way, missing: i32) -> i32 {
        if self.board.lane(way).locked {
            0
        } else {
            self.board.space_on(way, missing)
        }
    }

    /// Looks at an island as a whole: locks it if it has all its bridges, adds
    /// all that there is space for if it needs them, and one on each side if it
    /// can't do without a side.
    #[doc(alias("solve_island_stage1", "solve_fill", "solve_fillone"))]
    fn fill_island(&mut self, island: usize) -> Result<bool, Contradiction> {
        let ways = self.ways(island);
        let count = self.layout.islands[island].count;
        let missing = self.missing(island);
        let is_locked = self.board.is_locked(island);
        let mut changed = false;
        if missing < 0 || (missing > 0 && is_locked) {
            return Err(Contradiction);
        } else if missing == 0 {
            if !is_locked {
                self.board.toggle_lock(island);
                changed = true;
            }
        } else {
            let space: i32 = ways.iter().map(|&way| self.space_on(way, missing)).sum();
            let sides = ways.iter().filter(|&&way| self.most_on(way) != 0).count() as i32;
            if missing == space {
                for way in ways {
                    let added = self.space_on(way, missing);
                    if added != 0 {
                        self.set_bridges(island, way, added + self.board.count_on(way));
                        changed = true;
                    }
                }
            } else if count > (sides - 1) * self.board.max_bridges {
                for way in ways {
                    if self.most_on(way) != 0 && !self.board.lane(way).has_bridge {
                        self.set_bridges(island, way, 1);
                        changed = true;
                    }
                }
            }
        }
        if changed {
            self.board.update_possible();
        }
        Ok(changed)
    }

    /// Whether the first bridge on one side would close a loop that isn't
    /// allowed.
    #[doc(alias = "solve_island_checkloop")]
    fn closes_loop(&mut self, island: usize, way: Way) -> bool {
        if self.board.allow_loops || self.board.lane(way).has_bridge || self.most_on(way) == 0 {
            return false;
        }
        let islands = &self.layout.islands;
        way.to.is_some_and(|to| {
            self.groups
                .same_set(islands[island].square, islands[to].square)
        })
    }

    /// Looks at each side of an island: rules out bridges that would close a
    /// loop, and adds one where the other sides can't take them all.
    #[doc(alias = "solve_island_stage2")]
    fn check_ways(&mut self, island: usize) -> bool {
        let ways = self.ways(island);
        let count = self.layout.islands[island].count;
        let mut changed = false;
        let mut most = 0;
        for &way in &ways {
            if self.closes_loop(island, way) {
                self.rule_out(island, way);
                self.board.update_possible();
                changed = true;
            } else {
                most += self.most_on(way);
            }
        }

        let mut added = false;
        for way in ways {
            if !self.board.lane(way).has_bridge {
                let here = self.most_on(way);
                if here > 0 && most - here < count {
                    self.set_bridges(island, way, 1);
                    added = true;
                }
            }
        }
        if added {
            self.board.update_possible();
        }
        changed || added
    }

    /// Whether an island, and the one it was joined to if there is one, are now
    /// in a finished group that isn't the whole puzzle.
    #[doc(alias = "solve_island_subgroup")]
    fn finishes_group(&mut self, island: usize, joined: Option<usize>) -> bool {
        if self.missing(island) > 0 || joined.is_some_and(|joined| self.missing(joined) > 0) {
            return false;
        }
        let group = self.groups.find(self.layout.islands[island].square);
        let (is_full, islands) = self.board.check_group(&mut self.groups, group);
        is_full && islands < self.layout.islands.len()
    }

    #[doc(alias = "solve_island_impossible")]
    fn is_impossible(&self) -> bool {
        (0..self.layout.islands.len()).any(|island| self.board.is_impossible(island, false))
    }

    /// Tries bridges from an island, to find those that would finish a group of
    /// islands without connecting it to the others.
    #[doc(alias = "solve_island_stage3")]
    fn avoid_finished_groups(&mut self, island: usize) -> bool {
        let missing = self.missing(island);
        if missing <= 0 {
            return false;
        }
        let ways = self.ways(island);
        let mut changed = false;

        // How many bridges there can be on each side.
        for &way in &ways {
            let space = self.space_on(way, missing);
            if space == 0 {
                continue;
            }
            let current = self.board.count_on(way);
            let groups = self.groups.clone();
            let mut most = None;
            for count in current + 1..=current + space {
                self.set_bridges(island, way, count);
                self.board.update_possible();
                if self.finishes_group(island, way.to) || self.is_impossible() {
                    most = Some(count - 1);
                    break;
                }
            }
            self.set_bridges(island, way, current);
            self.groups = groups;
            if let Some(most) = most {
                if most == 0 {
                    self.rule_out(island, way);
                } else if let Some(to) = way.to {
                    self.board.set_max(island, to, most);
                }
                changed = true;
            }
            self.board.update_possible();
        }

        // Whether all sides but one together would finish a group. Then there
        // is a bridge on that side.
        for (i, &way) in ways.iter().enumerate() {
            if self.space_on(way, missing) == 0 || self.board.count_on(way) != 0 {
                continue;
            }
            let before: Vec<_> = ways.iter().map(|&way| self.board.count_on(way)).collect();
            let groups = self.groups.clone();
            for (j, &other) in ways.iter().enumerate() {
                let space = self.space_on(other, missing);
                if j != i && space != 0 {
                    self.set_bridges(island, other, before[j] + space);
                }
            }
            self.board.update_possible();
            let is_needed = self.finishes_group(island, None);
            for (&other, &count) in ways.iter().zip(&before) {
                self.set_bridges(island, other, count);
            }
            self.groups = groups;
            if is_needed {
                self.set_bridges(island, way, 1);
                changed = true;
            }
            self.board.update_possible();
        }
        changed
    }
}
