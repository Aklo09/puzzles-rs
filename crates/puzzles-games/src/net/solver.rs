//! Net's solver (C: net.c, `net_solver()`), which the generator uses to
//! make sure that a puzzle has one solution.

use puzzles_core::dsf::{DisjointSets, Dsf};
use puzzles_core::todo_queue::TodoQueue;

use super::{Tile, Turn};
use crate::network::{Dir, Dirs, Size};

/// What the solver found out.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// There is no solution.
    Impossible,
    /// Some tiles can still go more than one way, as far as it can tell.
    Unsure,
    /// There is one solution.
    Solved,
}

/// What is known about the edge between two tiles.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum EdgeState {
    Unknown,
    /// A wire crosses it.
    Open,
    /// No wire crosses it.
    Closed,
}

/// The ways a tile may still go.
#[derive(Clone, Copy, Debug)]
struct Orientations {
    list: [Dirs; 4],
    len: usize,
}

impl Orientations {
    /// Every different way to turn a tile, anticlockwise from `wires`.
    fn all(wires: Dirs) -> Self {
        let mut all = Self {
            list: [wires; 4],
            len: 1,
        };
        while all.len < 4 {
            let next = all.list[all.len - 1].turned(Turn::Anticlockwise);
            if next == wires {
                break;
            }
            all.list[all.len] = next;
            all.len += 1;
        }
        all
    }

    fn as_slice(&self) -> &[Dirs] {
        &self.list[..self.len]
    }
}

/// Solves a puzzle as far as it can.
///
/// Turns the tiles that can only go one way to it and locks them. The others
/// keep their orientation and are unlocked. If there is no solution, `tiles`
/// doesn't change.
#[doc(alias = "net_solver")]
pub fn solve(size: Size, wrapping: bool, tiles: &mut [Tile], barriers: Option<&[Dirs]>) -> Outcome {
    let area = tiles.iter().filter(|t| t.wires != Dirs::default()).count();
    let unlimited = area + 1;
    let squares: Vec<_> = size.rows().collect();
    let neighbour = |i: usize, dir: Dir| size.index(size.neighbour(squares[i], dir));

    let mut orientations: Vec<_> = tiles.iter().map(|t| Orientations::all(t.wires)).collect();
    // Per tile and direction. Each edge is there twice, once from each side.
    let mut edges = vec![[EdgeState::Unknown; 4]; tiles.len()];
    // Per tile and direction, how many tiles can be reached at most by
    // leaving it that way; `unlimited` if not known.
    let mut dead_ends = vec![[unlimited; 4]; tiles.len()];
    // Tiles known to be connected, to avoid loops.
    let mut connected = Dsf::new(tiles.len());

    for (i, &(x, y)) in squares.iter().enumerate() {
        for dir in Dir::ALL {
            let (dx, dy) = dir.delta();
            if !wrapping && !size.contains((x + dx, y + dy)) {
                edges[i][dir as usize] = EdgeState::Closed;
            }
            if barriers.is_some_and(|b| b[i].has(dir)) {
                edges[i][dir as usize] = EdgeState::Closed;
                edges[neighbour(i, dir)][dir.opposite() as usize] = EdgeState::Closed;
            }
        }
    }

    // Most deductions are local, so a queue holds the tiles to look at again.
    // When it runs out, everything is looked at once more, for the effects of
    // distant changes, until that finds nothing new.
    let mut todo = TodoQueue::new(tiles.len());
    let mut progress = true;
    loop {
        if todo.is_empty() {
            if !progress {
                break;
            }
            todo.fill();
            progress = false;
        }
        let Some(i) = todo.pop() else { break };

        // Per direction, how many tiles a neighbour can reach through this
        // one; 0 if no orientation says anything about it.
        let mut limits = [0; 4];
        let class = connected.find(i);
        let before = orientations[i].len;
        let mut kept = 0;
        for k in 0..before {
            let wires = orientations[i].list[k];
            let mut valid = true;
            // The dead ends this orientation joins, and its other wires.
            let mut dead_end_total = 0;
            let mut others = [Dir::Right; 4];
            let mut n_others = 0;
            // The networks it joins.
            let mut classes = [class; 5];
            let mut n_classes = 1;
            for dir in Dir::ALL {
                let edge = edges[i][dir as usize];
                if !wires.has(dir) {
                    valid &= edge != EdgeState::Open;
                    continue;
                }
                valid &= edge != EdgeState::Closed;
                if dead_ends[i][dir as usize] < unlimited {
                    dead_end_total += dead_ends[i][dir as usize];
                } else {
                    others[n_others] = dir;
                    n_others += 1;
                }
                if edge == EdgeState::Unknown {
                    let joined = connected.find(neighbour(i, dir));
                    if classes[..n_classes].contains(&joined) {
                        valid = false; // a loop
                    } else {
                        classes[n_classes] = joined;
                        n_classes += 1;
                    }
                }
            }

            match others[..n_others] {
                // It would cut off a part of the grid.
                [] if dead_end_total > 0 && dead_end_total + 1 < area => valid = false,
                [] => {}
                // The one wire that isn't a dead end leads to one, seen from
                // the other side, if every orientation says so.
                [dir] => {
                    let limit = &mut limits[dir as usize];
                    *limit = (*limit).max(dead_end_total + 1);
                }
                ref dirs => {
                    for &dir in dirs {
                        limits[dir as usize] = unlimited;
                    }
                }
            }
            if valid {
                orientations[i].list[kept] = wires;
                kept += 1;
            }
        }
        if kept == 0 {
            return Outcome::Impossible;
        }
        if kept < before {
            progress = true;
            orientations[i].len = kept;
        }

        // Edges that are the same in every orientation left.
        let (in_all, in_any) = orientations[i]
            .as_slice()
            .iter()
            .fold((0xF, 0), |(all, any), t| (all & t.0, any | t.0));
        for dir in Dir::ALL {
            if edges[i][dir as usize] != EdgeState::Unknown {
                continue;
            }
            let next = neighbour(i, dir);
            let known = if Dirs(in_all).has(dir) {
                connected.union(i, next);
                EdgeState::Open
            } else if !Dirs(in_any).has(dir) {
                EdgeState::Closed
            } else {
                continue;
            };
            edges[i][dir as usize] = known;
            edges[next][dir.opposite() as usize] = known;
            progress = true;
            todo.push(next);
        }

        for dir in Dir::ALL {
            let limit = limits[dir as usize];
            let next = neighbour(i, dir);
            let dead_end = &mut dead_ends[next][dir.opposite() as usize];
            if limit > 0 && *dead_end > limit {
                *dead_end = limit;
                progress = true;
                todo.push(next);
            }
        }
    }

    let mut outcome = Outcome::Solved;
    for (tile, orientations) in tiles.iter_mut().zip(&orientations) {
        if let &[wires] = orientations.as_slice() {
            tile.wires = wires;
            tile.locked = true;
        } else {
            tile.locked = false;
            outcome = Outcome::Unsure;
        }
    }
    outcome
}
