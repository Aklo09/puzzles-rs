//! Bridges' generator. It grows a network of islands and bridges at random, and
//! starts again until its clues make a puzzle of the right difficulty.

use std::rc::Rc;

use puzzles_core::random::RandomState;

use super::Params;
use super::board::{Axis, Board, Layout};
use super::solver;

/// How many attempts in a row may fail to add an island.
#[doc(alias = "MAX_NEWISLAND_TRIES")]
const MAX_TRIES: u32 = 50;

/// Puzzles have at least this many islands if they fit, and those with no more
/// may be easier than asked for.
#[doc(alias = "MIN_SENSIBLE_ISLANDS")]
const FEW_ISLANDS: usize = 3;

/// Generates a puzzle, solved as the solver leaves it.
#[doc(alias = "new_game_desc")]
pub(super) fn generate(params: &Params, rng: &mut RandomState) -> Board {
    loop {
        let layout = make_network(params, rng);
        if layout.islands.len() == 1 || !reaches_edges(&layout) {
            continue;
        }
        let is_large = layout.islands.len() > FEW_ISLANDS;
        let mut board = Board::new(Rc::new(layout), params.allow_loops, params.max_bridges);
        if params.difficulty > 0 && is_large && solver::solve(&mut board, params.difficulty - 1) {
            continue;
        }
        if solver::solve(&mut board, params.difficulty) {
            return board;
        }
    }
}

/// Whether there are islands at all four edges of the grid.
fn reaches_edges(layout: &Layout) -> bool {
    let (right, bottom) = (layout.w as i32 - 1, layout.h as i32 - 1);
    let any = |at_edge: &dyn Fn(i32, i32) -> bool| {
        let mut islands = layout.islands.iter();
        islands.any(|island| at_edge(island.x, island.y))
    };
    any(&|x, _| x == 0)
        && any(&|x, _| x == right)
        && any(&|_, y| y == 0)
        && any(&|_, y| y == bottom)
}

/// Where a new bridge from an island can go.
struct Reach {
    /// Two squares away.
    nearest: (i32, i32),
    /// As far as there is space for a new island. It can be nearer than
    /// `nearest`, or behind the island.
    farthest: (i32, i32),
    /// An island that is in the way.
    #[doc(alias("joinx", "joiny"))]
    island: Option<usize>,
}

/// Makes islands and joins them, and returns them with their clues.
fn make_network(params: &Params, rng: &mut RandomState) -> Layout {
    let (w, h) = (params.w as usize, params.h as usize);
    let wanted = (params.islands as usize * (w * h) / 100).max(FEW_ISLANDS);
    let mut layout = Layout::new(w, h);
    // The direction of the bridges on each square.
    let mut bridges: Vec<Option<Axis>> = vec![None; w * h];
    let add_island = |layout: &mut Layout, (x, y): (i32, i32)| {
        let square = y as usize * w + x as usize;
        layout.add(square, 0)
    };

    let x = rng.upto(params.w as u32) as i32;
    let y = rng.upto(params.h as u32) as i32;
    add_island(&mut layout, (x, y));

    let mut failed = 0;
    while layout.islands.len() < wanted {
        let from = rng.upto(layout.islands.len() as u32) as usize;
        let ways = &layout.islands[from].ways;
        let way = ways[rng.upto(ways.len() as u32) as usize];
        let to = extend(params, &layout, &bridges, (from, way.dx, way.dy), rng);
        let to = match to {
            Some(End::Island(to)) => to,
            Some(End::New(at)) => {
                failed = 0;
                add_island(&mut layout, at)
            }
            None => {
                failed += 1;
                if failed > MAX_TRIES {
                    break;
                }
                continue;
            }
        };
        let count = rng.upto(params.max_bridges as u32) as i32 + 1;
        for square in layout.between(from, to) {
            bridges[square] = Some(way.axis());
        }
        layout.islands[from].count += count;
        layout.islands[to].count += count;
    }
    layout.link();
    layout
}

/// The other end of a new bridge.
enum End {
    Island(usize),
    New((i32, i32)),
}

/// Picks where a bridge from an island in some direction ends, if it can go
/// anywhere.
fn extend(
    params: &Params,
    layout: &Layout,
    bridges: &[Option<Axis>],
    (from, dx, dy): (usize, i32, i32),
    rng: &mut RandomState,
) -> Option<End> {
    let Reach {
        nearest,
        farthest,
        island,
    } = reach(layout, bridges, (from, dx, dy))?;
    let expands = |rng: &mut RandomState| (rng.upto(100) as i32) < params.expansion;
    if params.allow_loops
        && let Some(island) = island
        && expands(rng)
    {
        return Some(End::Island(island));
    }
    let space = ((farthest.0 - nearest.0) * dx, (farthest.1 - nearest.1) * dy);
    if space.0 < 0 || space.1 < 0 {
        return None;
    }
    let (x, y) = if expands(rng) {
        farthest
    } else {
        let right = rng.upto(space.0 as u32 + 1) as i32;
        let down = rng.upto(space.1 as u32 + 1) as i32;
        (nearest.0 + right * dx, nearest.1 + down * dy)
    };
    // Islands must not touch.
    let beside = [(x + dy, y + dx), (x - dy, y - dx)];
    if beside
        .into_iter()
        .any(|(x, y)| layout.island(x, y).is_some())
    {
        return None;
    }
    Some(End::New((x, y)))
}

/// Looks for what is in the way of a new bridge. `None` if there is one on that
/// side already, or a bridge passes there.
fn reach(
    layout: &Layout,
    bridges: &[Option<Axis>],
    (from, dx, dy): (usize, i32, i32),
) -> Option<Reach> {
    let from = &layout.islands[from];
    let nearest = (from.x + 2 * dx, from.y + 2 * dy);
    let (mut x, mut y) = (from.x + dx, from.y + dy);
    if let Some(square) = layout.square(x, y)
        && bridges[square].is_some()
    {
        return None;
    }
    let (steps_back, island) = loop {
        let Some(square) = layout.square(x, y) else {
            break (1, None);
        };
        if let Some(island) = layout.island_at[square] {
            break (2, Some(island));
        }
        if bridges[square].is_some() {
            break (1, None);
        }
        x += dx;
        y += dy;
    };
    Some(Reach {
        nearest,
        farthest: (x - steps_back * dx, y - steps_back * dy),
        island,
    })
}
