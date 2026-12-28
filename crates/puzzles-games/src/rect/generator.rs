//! The generator. It fills a grid with rectangles at random, stretches it if
//! there is an expansion factor, and lets the solver find out where the numbers
//! can go.

use puzzles_core::random::RandomState;

use super::board::{Block, Edge, Edges, Size, all_edges};
use super::solver::{Number, solve};
use super::{Params, State};

/// A puzzle with its solution.
pub(super) struct Puzzle {
    /// Row by row, with 0 for a square without a number.
    pub numbers: Vec<i32>,
    pub solution: Edges<bool>,
}

/// A square while the grid is being filled.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Cover {
    /// No rectangle has it yet (C's -1).
    Free,
    /// No rectangle of two or more squares fits here (C's -2).
    Single,
    /// The number of the first square of its rectangle.
    Block(usize),
}

/// Generates a puzzle for valid parameters.
#[doc(alias = "new_game_desc")]
pub(super) fn generate(params: &Params, rng: &mut RandomState) -> Puzzle {
    let size = params.size();
    let base = Size {
        w: base_length(size.w, params.expansion),
        h: base_length(size.h, params.expansion),
    };
    loop {
        let mut cover = fill(base, rng);
        remove_singles(base, &mut cover, rng);
        // Every square is in a block now.
        let first: Vec<usize> = (cover.into_iter().enumerate())
            .map(|(square, cover)| match cover {
                Cover::Block(first) => first,
                Cover::Free | Cover::Single => square,
            })
            .collect();

        // Both times, the grid is stretched downwards and then transposed.
        let first = stretch(base, &first, size.h, rng);
        let wide = Size {
            w: size.h,
            h: base.w,
        };
        let first = stretch(wide, &first, size.w, rng);

        if let Some(numbers) = place_numbers(size, &first, params.is_unique, rng) {
            let mut solution = Edges::new(size, false);
            for edge in all_edges(size) {
                let (one, other) = match edge {
                    Edge::Above(x, y) => ((x, y), (x, y - 1)),
                    Edge::Before(x, y) => ((x, y), (x - 1, y)),
                };
                let of = |(x, y)| first[size.square(x, y)];
                solution[edge] = of(one) != of(other);
            }
            return Puzzle { numbers, solution };
        }
    }
}

/// The width or height of the grid before it is stretched.
///
/// C gets 0 for a grid one square wide or high with an expansion factor, and
/// then runs out of memory.
fn base_length(length: usize, expansion: f32) -> usize {
    let base = (length as f32 / (1.0 + expansion)) as usize;
    base.clamp(length.min(2), length)
}

/// Covers free squares, picked at random, with random rectangles until none is
/// left.
fn fill(size: Size, rng: &mut RandomState) -> Vec<Cover> {
    let mut cover = vec![Cover::Free; size.area()];
    let mut free = size.area();
    while free > 0 {
        let index = rng.upto(free as u32) as usize;
        let mut squares = (0..size.area()).filter(|&i| cover[i] == Cover::Free);
        let Some(square) = squares.nth(index) else {
            break;
        };
        let blocks = blocks_around(size, &cover, size.position(square));
        if blocks.is_empty() {
            cover[square] = Cover::Single;
            free -= 1;
        } else {
            let block = blocks[rng.upto(blocks.len() as u32) as usize];
            place(size, &mut cover, block);
            free -= block.w * block.h;
        }
    }
    cover
}

/// Every rectangle of free squares that has a free square and isn't too large
/// for the grid.
#[doc(alias = "enum_rects")]
fn blocks_around(size: Size, cover: &[Cover], (sx, sy): (usize, usize)) -> Vec<Block> {
    let reach = reach(size, cover, (sx, sy));

    // The largest rectangle that fits, so that the search can skip larger ones.
    let mut largest = 0;
    for x in 0..size.w {
        let Some((top, bottom)) = reach[x] else {
            continue;
        };
        let fits = |x: &usize| reach[*x].is_some_and(|(t, b)| t <= top && b >= bottom);
        let w = if x > sx {
            (0..=x).rev().take_while(fits).count()
        } else {
            (x..size.w).take_while(fits).count()
        };
        largest = largest.max(w * (bottom - top + 1));
    }
    let largest = largest.min((size.area() / 6).max(2));

    // Rectangles right across the grid are boring, but in a small grid there are
    // few others.
    let longest = |length: usize| if length <= 3 { length } else { length - 1 };
    let mut blocks = Vec::new();
    for w in 1..=longest(size.w) {
        for h in 1..=longest(size.h) {
            if w * h > largest || w * h == 1 {
                continue;
            }
            for x in (sx + 1).saturating_sub(w)..=sx.min(size.w - w) {
                for y in (sy + 1).saturating_sub(h)..=sy.min(size.h - h) {
                    // The columns between these reach at least as far.
                    let fits = |x: usize| reach[x].is_some_and(|(t, b)| t <= y && b >= y + h - 1);
                    if fits(x) && fits(x + w - 1) {
                        blocks.push(Block { x, y, w, h });
                    }
                }
            }
        }
    }
    blocks
}

/// By column, the first and the last row of the free squares that a rectangle
/// with a given square can have there. `None` if it can't have any.
fn reach(size: Size, cover: &[Cover], (sx, sy): (usize, usize)) -> Vec<Option<(usize, usize)>> {
    let mut reach: Vec<Option<(usize, usize)>> = vec![None; size.w];
    let is_free = |x: usize, y: usize| cover[size.square(x, y)] == Cover::Free;
    let left = (0..sx).rev().map(|x| (x, x + 1));
    let right = (sx + 1..size.w).map(|x| (x, x - 1));
    // No further than in the column before it, seen from the square.
    for (x, before) in std::iter::once((sx, sx)).chain(left).chain(right) {
        let (first, last) = if x == sx {
            (0, size.h - 1)
        } else if let Some(limits) = reach[before] {
            limits
        } else {
            continue;
        };
        let above = (first..=sy).rev().take_while(|&y| is_free(x, y)).count();
        let below = (sy..=last).take_while(|&y| is_free(x, y)).count();
        if above > 0 && below > 0 {
            reach[x] = Some((sy + 1 - above, sy + below - 1));
        }
    }
    reach
}

#[doc(alias = "place_rect")]
fn place(size: Size, cover: &mut [Cover], block: Block) {
    let first = size.square(block.x, block.y);
    for (x, y) in block.squares() {
        cover[size.square(x, y)] = Cover::Block(first);
    }
}

/// The block that a square is in; for one without a block, just the square.
#[doc(alias = "find_rect")]
fn find_block(size: Size, cover: &[Cover], (x, y): (usize, usize)) -> Block {
    let here = cover[size.square(x, y)];
    let Cover::Block(first) = here else {
        return Block { x, y, w: 1, h: 1 };
    };
    let (x, y) = size.position(first);
    let is_same = |x: usize, y: usize| cover[size.square(x, y)] == here;
    Block {
        x,
        y,
        w: (x..size.w).take_while(|&x| is_same(x, y)).count(),
        h: (y..size.h).take_while(|&y| is_same(x, y)).count(),
    }
}

/// Puts each square without a block in one.
///
/// It joins the row or column of a neighbour that ends beside it, if what is left
/// of the neighbour isn't a single square. If that is impossible in all
/// directions, there are four blocks of two squares around it, and all of them
/// become one.
fn remove_singles(size: Size, cover: &mut [Cover], rng: &mut RandomState) {
    for x in 0..size.w {
        for y in 0..size.h {
            if matches!(cover[size.square(x, y)], Cover::Block(_)) {
                continue;
            }
            // In C's order: right, up, left, down.
            let right = (x + 1 < size.w).then(|| (x + 1, y));
            let up = y.checked_sub(1).map(|y| (x, y));
            let left = x.checked_sub(1).map(|x| (x, y));
            let down = (y + 1 < size.h).then(|| (x, y + 1));
            let options: Vec<(Block, bool)> =
                [(right, true), (up, false), (left, true), (down, false)]
                    .into_iter()
                    .filter_map(|(next, is_row)| Some((find_block(size, cover, next?), is_row)))
                    .filter(|&(next, is_row)| {
                        let (start, across, at) = if is_row {
                            (next.y, next.h, y)
                        } else {
                            (next.x, next.w, x)
                        };
                        let is_at_end = start == at || start + across - 1 == at;
                        (next.w * next.h > 2 && is_at_end) || across == 1
                    })
                    .collect();
            if options.is_empty() {
                // Two of the four blocks lie along each axis, so the square isn't
                // at the border.
                let (x, y) = (x.saturating_sub(1), y.saturating_sub(1));
                place(size, cover, Block { x, y, w: 3, h: 3 });
                continue;
            }

            let (mut rest, is_row) = options[rng.upto(options.len() as u32) as usize];
            let joined = if is_row {
                Block {
                    x: rest.x.min(x),
                    y,
                    w: rest.w + 1,
                    h: 1,
                }
            } else {
                Block {
                    x,
                    y: rest.y.min(y),
                    w: 1,
                    h: rest.h + 1,
                }
            };
            if is_row {
                rest.y += usize::from(rest.y == y);
                rest.h -= 1;
            } else {
                rest.x += usize::from(rest.x == x);
                rest.w -= 1;
            }
            if rest.w > 0 && rest.h > 0 {
                place(size, cover, rest);
            }
            place(size, cover, joined);
        }
    }
}

/// Adds rows at random until the grid has a given height, and returns it
/// transposed.
///
/// New rows come between two old ones. Each horizontal line there moves to a
/// random height among them, together with the lines it runs into.
fn stretch(size: Size, first: &[usize], height: usize, rng: &mut RandomState) -> Vec<usize> {
    let Size { w, h } = size;
    let new_size = Size { w, h: height };
    let mut added = vec![0; h - 1];
    for _ in h..height {
        added[rng.upto((h - 1) as u32) as usize] += 1;
    }

    // As `first`, by the first square of each block in the new grid.
    let mut new: Vec<usize> = Vec::with_capacity(new_size.area());
    // The new row after the last old one.
    let mut first_added = 0;
    for y in 0..h {
        let new_y = new.len() / w;
        for x in 0..w {
            let block = first[size.square(x, y)];
            let above = new_y.checked_sub(1).map(|y| new[new_size.square(x, y)]);
            // Its first row, unless an added row has it.
            let starts = block / w == y && above.is_none_or(|above| above / w < first_added);
            new.push(match above {
                Some(above) if !starts => above,
                _ => new_size.square(block % w, new_y),
            });
        }
        if y + 1 == h {
            break;
        }
        first_added = new_y + 1;

        // The added row in which the block below starts, if there is a line; after
        // the last for the old row itself.
        let mut lines: Vec<Option<usize>> = Vec::with_capacity(w);
        let at = |x: usize, y: usize| first[size.square(x, y)];
        for x in 0..w {
            let is_line = at(x, y) != at(x, y + 1);
            let line = match lines.last() {
                _ if !is_line => None,
                // The line goes on, also where only one side has another block.
                Some(&line) if at(x - 1, y) == at(x, y) || at(x - 1, y + 1) == at(x, y + 1) => line,
                _ => Some(rng.upto(added[y] as u32 + 1) as usize),
            };
            lines.push(line);
        }
        for i in 0..added[y] {
            let new_y = new.len() / w;
            for (x, &line) in lines.iter().enumerate() {
                new.push(if line == Some(i) {
                    new_size.square(at(x, y + 1) % w, new_y)
                } else {
                    new[new_size.square(x, new_y - 1)]
                });
            }
        }
    }

    let transposed = Size { w: height, h: w };
    (0..transposed.area())
        .map(|square| {
            let (x, y) = transposed.position(square);
            let (column, row) = new_size.position(new[new_size.square(y, x)]);
            transposed.square(row, column)
        })
        .collect()
}

/// Puts a number in each block, or returns `None` if the solver finds no places
/// that give the puzzle one solution.
fn place_numbers(
    size: Size,
    first: &[usize],
    is_unique: bool,
    rng: &mut RandomState,
) -> Option<Vec<i32>> {
    let cover: Vec<Cover> = first.iter().map(|&first| Cover::Block(first)).collect();
    let mut numbers: Vec<Number> = (0..size.area())
        .filter(|&square| first[square] == square)
        .map(|square| {
            let block = find_block(size, &cover, size.position(square));
            Number {
                area: (block.w * block.h) as i32,
                places: block.squares().collect(),
            }
        })
        .collect();
    if is_unique {
        let blocks = solve(size, &mut numbers, Some(&mut *rng));
        if blocks.iter().any(|blocks| blocks.len() != 1) {
            return None;
        }
    }
    let mut grid = vec![0; size.area()];
    for number in &numbers {
        let (x, y) = number.places[rng.upto(number.places.len() as u32) as usize];
        grid[size.square(x, y)] = number.area;
    }
    Some(grid)
}

/// Finds the rectangles of the numbers that can have only one, and returns the
/// lines around them.
pub(super) fn solve_state(state: &State) -> Edges<bool> {
    let size = state.edges.size();
    let mut numbers: Vec<Number> = (state.numbers.iter().enumerate())
        .filter(|&(_, &area)| area != 0)
        .map(|(square, &area)| Number {
            area,
            places: vec![size.position(square)],
        })
        .collect();
    let mut edges = Edges::new(size, false);
    for blocks in solve(size, &mut numbers, None) {
        if let [block] = blocks[..] {
            for (edge, is_outline) in size.edges_of(block) {
                edges[edge] |= is_outline;
            }
        }
    }
    edges
}
