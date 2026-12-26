//! Net's generator: a network with one solution, and its shuffled tiles.

use puzzles_core::random::RandomState;

use super::solver::{Outcome, solve};
use super::{Tile, Turn, find_loops};
use crate::network::{Dir, Dirs, Edge, Size, Square, random_network};

/// Builds a network that connects every tile, without loops or tiles with
/// four wires. If `unique`, it is the only solution of its tiles.
// C: net.c, new_game_desc(), first part
pub fn solution(size: Size, wrapping: bool, unique: bool, rng: &mut RandomState) -> Vec<Dirs> {
    'network: loop {
        let network = random_network(size, wrapping, rng);
        if !unique {
            return network;
        }
        let mut tiles: Vec<_> = network.into_iter().map(Tile::unlocked).collect();
        let mut previous = None;
        while solve(size, wrapping, &mut tiles, None) != Outcome::Solved {
            // Most tiles are sure already. Change the small parts that
            // aren't, and start again when there are no fewer than before.
            let changed = perturb_all(size, wrapping, &mut tiles, rng);
            if previous.is_some_and(|previous| previous <= changed) {
                continue 'network;
            }
            previous = Some(changed);
        }
        return tiles.into_iter().map(|t| t.wires).collect();
    }
}

/// Changes every part of the network that the solver isn't sure of. Returns
/// how many places next to one it started from.
fn perturb_all(size: Size, wrapping: bool, tiles: &mut [Tile], rng: &mut RandomState) -> usize {
    let mut changed = 0;
    for (x, y) in size.rows() {
        for (dir, next) in [(Dir::Right, (x + 1, y)), (Dir::Down, (x, y + 1))] {
            if !size.contains(next) {
                continue;
            }
            let here_locked = tiles[size.index((x, y))].locked;
            if here_locked == tiles[size.index(next)].locked {
                continue;
            }
            changed += 1;
            let start = if here_locked {
                Edge::new(next, dir.opposite())
            } else {
                Edge::new((x, y), dir)
            };
            perturb(size, wrapping, tiles, start, rng);
        }
    }
    changed
}

/// Whether two squares only touch round the edge of the grid.
///
/// As in C, that isn't noticed in a grid two tiles wide or high.
const fn far_apart(a: Square, b: Square) -> bool {
    (a.0 - b.0).abs() > 1 || (a.1 - b.1).abs() > 1
}

/// Changes a part of the network that has more than one solution, and locks
/// its tiles.
///
/// `start` leads from an unlocked tile out of that part to a locked one. The
/// change is a new connection somewhere along its edge, and a random cut in
/// the loop that this makes.
fn perturb(size: Size, wrapping: bool, tiles: &mut [Tile], start: Edge, rng: &mut RandomState) {
    let mut perimeter = trace_perimeter(size, wrapping, tiles, start);

    let mut candidates = perimeter.clone();
    rng.shuffle(&mut candidates);
    let link = candidates.into_iter().find_map(|edge| {
        let from = (edge.x, edge.y);
        let to = size.neighbour(from, edge.dir);
        if !wrapping && far_apart(from, to) {
            return None;
        }
        // Not connected yet, and no tile gets a fourth wire.
        let (mut a, mut b) = (tiles[size.index(from)].wires, tiles[size.index(to)].wires);
        if a.has(edge.dir) {
            return None;
        }
        a.add(edge.dir);
        b.add(edge.dir.opposite());
        (a.len() < 4 && b.len() < 4).then_some((edge, to))
    });
    let Some((link, to)) = link else { return };
    tiles[size.index((link.x, link.y))].wires.add(link.dir);
    tiles[size.index(to)].wires.add(link.dir.opposite());

    cut_loop(size, tiles, link, rng);

    perimeter.sort_unstable();
    lock_inside(size, tiles, &perimeter);
}

/// The edges around a part of unlocked tiles, walked with a hand on the wall
/// from `start`, one of them. Each leads from a tile inside to one outside.
fn trace_perimeter(size: Size, wrapping: bool, tiles: &[Tile], start: Edge) -> Vec<Edge> {
    let is_outside = |from: Square, to: Square| {
        (!wrapping && far_apart(from, to)) || tiles[size.index(to)].locked
    };
    let mut perimeter = Vec::new();
    let mut at = start;
    loop {
        perimeter.push(at);
        let square = (at.x, at.y);
        let left = at.dir.anticlockwise();
        let aside = size.neighbour(square, left);
        at = if is_outside(square, aside) {
            Edge::new(square, left)
        } else {
            let ahead = size.neighbour(aside, at.dir);
            if is_outside(aside, ahead) {
                Edge::new(aside, at.dir)
            } else {
                // Round a corner of the wall.
                Edge::new(ahead, at.dir.clockwise())
            }
        };
        if at == start {
            return perimeter;
        }
    }
}

/// Cuts the loop that the new connection `link` made at a random place other
/// than `link`.
fn cut_loop(size: Size, tiles: &mut [Tile], link: Edge, rng: &mut RandomState) {
    // Two walks along the wires, one with the left and one with the right
    // hand on the wall. The first to come back to its start has found the
    // loop: dead ends on the way cancel out.
    let mut walks = [(link, Vec::new()), (link, Vec::new())];
    loop {
        for (hand, (at, path)) in walks.iter_mut().enumerate() {
            let to = size.neighbour((at.x, at.y), at.dir);
            let back = Edge::new(to, at.dir.opposite());
            if path.last() == Some(&back) {
                path.pop();
            } else {
                path.push(*at);
            }

            let mut dir = back.dir;
            for _ in 0..4 {
                dir = if hand == 0 {
                    dir.anticlockwise()
                } else {
                    dir.clockwise()
                };
                if tiles[size.index(to)].wires.has(dir) {
                    *at = Edge::new(to, dir);
                    break;
                }
            }

            if path.first() == Some(at) {
                // The path starts with `link`. A path of nothing else would
                // take a grid one tile wide, which always has one solution.
                if path.len() > 1 {
                    let cut = path[rng.upto(path.len() as u32 - 1) as usize + 1];
                    let from = (cut.x, cut.y);
                    let to = size.neighbour(from, cut.dir);
                    tiles[size.index(from)].wires.remove(cut.dir);
                    tiles[size.index(to)].wires.remove(cut.dir.opposite());
                }
                return;
            }
        }
    }
}

/// Locks the tiles inside a perimeter, which is sorted: column by column,
/// the tiles from each edge at the top to the next one at the bottom.
fn lock_inside(size: Size, tiles: &mut [Tile], perimeter: &[Edge]) {
    let mut lock = |(x, top): Square, bottom: i32| {
        for y in top..=bottom {
            tiles[size.index((x, y))].locked = true;
        }
    };
    // Where the tiles to lock begin. A column can begin or end inside, if the
    // part goes on round the edge of the grid.
    let mut from: Option<Square> = None;
    for edge in perimeter {
        if from.is_none_or(|(x, _)| edge.x > x) {
            if let Some(from) = from {
                lock(from, size.h - 1);
            }
            from = Some((edge.x, 0));
        }
        match edge.dir {
            Dir::Up => from = Some((edge.x, edge.y)),
            Dir::Down => {
                if let Some(from) = from.take() {
                    lock(from, edge.y);
                }
            }
            Dir::Right | Dir::Left => {}
        }
    }
    if let Some(from) = from {
        lock(from, size.h - 1);
    }
}

/// Turns every tile at random, so that the puzzle isn't solved and has no
/// loops.
///
/// At least two neighbours don't match, so it is easy to see that it isn't
/// solved.
// C: net.c, new_game_desc(), second part
pub fn shuffle(size: Size, network: &[Dirs], rng: &mut RandomState) -> Vec<Dirs> {
    let mut tiles: Vec<_> = network.iter().copied().map(Tile::unlocked).collect();
    loop {
        for tile in &mut tiles {
            tile.wires = random_turn(tile.wires, rng);
        }
        if !remove_loops(size, &mut tiles, rng) {
            continue;
        }
        let wires = |square| tiles[size.index(square)].wires;
        // Connections round the edge don't count.
        let mismatch = size.rows().any(|(x, y)| {
            [(Dir::Right, (x + 1, y)), (Dir::Down, (x, y + 1))]
                .into_iter()
                .any(|(dir, next)| {
                    size.contains(next) && wires((x, y)).has(dir) != wires(next).has(dir.opposite())
                })
        });
        if mismatch {
            return tiles.into_iter().map(|t| t.wires).collect();
        }
    }
}

/// Turns the tiles in loops at random until there are no loops. Returns
/// `false` if it gave up because there were more and more of them.
fn remove_loops(size: Size, tiles: &mut [Tile], rng: &mut RandomState) -> bool {
    let mut previous = usize::MAX;
    loop {
        let mut in_loops = 0;
        let loops = find_loops(size, tiles, None, true);
        for (tile, loops) in tiles.iter_mut().zip(loops) {
            if loops != Dirs::default() {
                tile.wires = random_turn(tile.wires, rng);
                in_loops += 1;
            }
        }
        if in_loops > previous {
            return false;
        }
        if in_loops == 0 {
            return true;
        }
        previous = in_loops;
    }
}

/// The wires of a tile after no turn, or any other, at random.
fn random_turn(wires: Dirs, rng: &mut RandomState) -> Dirs {
    match rng.upto(4) {
        1 => wires.turned(Turn::Anticlockwise),
        2 => wires.turned(Turn::Half),
        3 => wires.turned(Turn::Clockwise),
        _ => wires,
    }
}
