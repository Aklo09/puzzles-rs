//! Finds a route through every gem (C's `solve_game`).
//!
//! The best route is a travelling salesman problem, so this settles for one
//! that isn't too bad: it grows a tour one gem at a time, then cuts out the
//! detours that later ones made pointless.

use super::{Board, Dir, Pos, Square};

/// A place on the way: where the ball comes to rest, or a gem it passes in
/// one direction. A gem doesn't let the ball turn, so each direction is a
/// place of its own.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Node {
    pos: Pos,
    /// The direction the ball is still moving in, or `None` at rest.
    moving: Option<Dir>,
}

/// Every place the ball can get to from where it starts, which is node 0.
struct Graph {
    nodes: Vec<Node>,
    /// For each node, the nodes one step after it.
    next: Vec<Vec<usize>>,
    /// For each node, the nodes one step before it, in ascending order.
    prev: Vec<Vec<usize>>,
}

/// Steps from the nearest source to each node, or `None` out of reach.
type Distances = Vec<Option<usize>>;

impl Graph {
    fn new(board: &Board, start: Pos) -> Self {
        /// One node per direction, and one at rest.
        const KINDS: usize = Dir::ALL.len() + 1;
        let mut found: Vec<Option<usize>> = vec![None; board.squares.len() * KINDS];
        let mut nodes = vec![Node {
            pos: start,
            moving: None,
        }];
        if let Some(i) = board.index(start) {
            found[i * KINDS + KINDS - 1] = Some(0);
        }

        let mut next = Vec::new();
        while let Some(&node) = nodes.get(next.len()) {
            let mut steps = Vec::new();
            for dir in Dir::ALL {
                if node.moving.is_some_and(|moving| moving != dir) {
                    continue;
                }
                let Some(to) = slide(board, node.pos, dir).filter(|&to| to != node) else {
                    continue;
                };
                let Some(i) = board.index(to.pos) else {
                    continue;
                };
                let kind = to.moving.map_or(KINDS - 1, |dir| dir as usize);
                steps.push(*found[i * KINDS + kind].get_or_insert_with(|| {
                    nodes.push(to);
                    nodes.len() - 1
                }));
            }
            next.push(steps);
        }

        let mut prev = vec![Vec::new(); nodes.len()];
        for (from, steps) in next.iter().enumerate() {
            for &to in steps {
                prev[to].push(from);
            }
        }
        Self { nodes, next, prev }
    }

    /// The tour as moves: the direction to each place where the ball rests.
    fn moves(&self, tour: &[usize]) -> Vec<Dir> {
        let mut at = self.nodes[0].pos;
        let mut moves = Vec::new();
        for node in tour.iter().map(|&i| self.nodes[i]) {
            if node.moving.is_none() {
                moves.extend(Dir::between(at, node.pos));
                at = node.pos;
            }
        }
        moves
    }
}

/// Where a move takes the ball: to the first gem, or to where it stops.
/// `None` if it hits a mine.
#[doc(alias = "move_goes_to")]
fn slide(board: &Board, mut pos: Pos, dir: Dir) -> Option<Node> {
    loop {
        let ahead = dir.step(pos);
        let moving = match board.at(ahead) {
            Square::Wall => return Some(Node { pos, moving: None }),
            Square::Mine => return None,
            Square::Stop | Square::Start => None,
            Square::Gem => Some(dir),
            Square::Blank => {
                pos = ahead;
                continue;
            }
        };
        return Some(Node { pos: ahead, moving });
    }
}

/// Breadth-first search along `steps` from all `sources` at once. With
/// `until`, it may stop once that node's distance is known; the nodes nearer
/// than it have theirs by then.
fn distances(steps: &[Vec<usize>], sources: &[usize], until: Option<usize>) -> Distances {
    let mut dist = vec![None; steps.len()];
    let mut queue = Vec::with_capacity(steps.len());
    for &i in sources {
        if dist[i].is_none() {
            dist[i] = Some(0);
            queue.push(i);
        }
    }
    let mut head = 0;
    while let Some(&i) = queue.get(head) {
        if until.is_some_and(|i| dist[i].is_some()) {
            break;
        }
        head += 1;
        for &to in &steps[i] {
            if dist[to].is_none() {
                dist[to] = dist[i].map(|d| d + 1);
                queue.push(to);
            }
        }
    }
    dist
}

/// The nodes from `from` to the nearest source of `dist`, both included.
/// `steps` leads the opposite way to the one `dist` was searched along.
fn walk(steps: &[Vec<usize>], dist: &Distances, from: usize) -> Option<Vec<usize>> {
    let mut path = vec![from];
    let mut at = from;
    let mut left = dist[from]?;
    while left > 0 {
        left -= 1;
        at = steps[at].iter().copied().find(|&i| dist[i] == Some(left))?;
        path.push(at);
    }
    Some(path)
}

/// Moves that collect every gem from `start` without hitting a mine, or
/// `None` if there are none that can also return to `start`.
#[doc(alias = "solve_game")]
pub(super) fn find_route(board: &Board, start: Pos) -> Option<Vec<Dir>> {
    let graph = Graph::new(board, start);
    let mut tour = collect_gems(board, &graph)?;
    loop {
        let length = tour.len();
        shorten(board, &graph, &mut tour, true)?;
        shorten(board, &graph, &mut tour, false)?;
        if tour.len() == length {
            return Some(graph.moves(&tour));
        }
    }
}

/// A closed tour from node 0 through every gem, or `None` if a gem is out
/// of reach.
fn collect_gems(board: &Board, graph: &Graph) -> Option<Vec<usize>> {
    let Graph { nodes, next, prev } = graph;
    let mut missing: Vec<bool> = board.squares.iter().map(|&s| s == Square::Gem).collect();
    let mut tour = vec![0];
    loop {
        // The gem nearest to the tour, there and back.
        let from_tour = distances(next, &tour, None);
        let to_tour = distances(prev, &tour, None);
        let nearest = (0..nodes.len())
            .filter(|&i| board.index(nodes[i].pos).is_some_and(|s| missing[s]))
            .filter_map(|i| Some((from_tour[i]? + to_tour[i]?, i)))
            .min();
        let Some((_, gem)) = nearest else {
            break;
        };

        // The cheapest place for the detour: from a node and back to it, or
        // between two that follow each other.
        let from_gem = distances(next, &[gem], None);
        let to_gem = distances(prev, &[gem], None);
        let (_, a, b) = (0..tour.len())
            .flat_map(|i| [(i, i), (i, i + 1)])
            .filter_map(|(a, b)| Some((to_gem[tour[a]]? + from_gem[*tour.get(b)?]?, a, b)))
            .min_by_key(|&(length, ..)| length)?;

        let mut detour = walk(next, &to_gem, tour[a])?;
        let back = walk(prev, &from_gem, tour[b])?;
        detour.extend(back.iter().rev().skip(1));
        for i in detour.iter().filter_map(|&i| board.index(nodes[i].pos)) {
            missing[i] = false;
        }
        tour.splice(a..=b, detour);
    }
    (!missing.contains(&true)).then_some(tour)
}

/// Replaces each part of the tour that collects no gem for the only time
/// with the shortest way between its ends, going through the tour forwards
/// or backwards. `None` never happens for a tour of this graph.
fn shorten(board: &Board, graph: &Graph, tour: &mut Vec<usize>, forwards: bool) -> Option<()> {
    let Graph { nodes, next, prev } = graph;
    let gem = |node: usize| {
        board
            .index(nodes[node].pos)
            .filter(|&i| board.squares[i] == Square::Gem)
    };
    // How often the tour collects each gem.
    let mut visits = vec![0_usize; board.squares.len()];
    for square in tour.iter().filter_map(|&node| gem(node)) {
        visits[square] += 1;
    }

    let mut i = if forwards { 0 } else { tour.len() - 1 };
    // The last node that has to stay.
    let mut kept = i;
    loop {
        let square = gem(tour[i]);
        if let Some(square) = square.filter(|&square| visits[square] > 1) {
            visits[square] -= 1;
        } else if square.is_some() || i == tour.len() - 1 {
            let (from, to) = (i.min(kept), i.max(kept));
            let dist = distances(next, &[tour[from]], Some(tour[to]));
            let mut path = walk(prev, &dist, tour[to])?;
            path.reverse();
            for square in path
                .iter()
                .skip(1)
                .take(path.len().saturating_sub(2))
                .filter_map(|&node| gem(node))
            {
                visits[square] += 1;
            }
            if forwards {
                i = from + path.len() - 1;
            }
            tour.splice(from..=to, path);
            kept = i;
        }
        if forwards {
            i += 1;
            if i >= tour.len() {
                return Some(());
            }
        } else {
            let Some(before) = i.checked_sub(1) else {
                return Some(());
            };
            i = before;
        }
    }
}
