//! Makes graphs that can be drawn without crossing lines.

use puzzles_core::random::RandomState;
use puzzles_core::sorted_set::SortedSet;

use super::geometry::{Point, circle, do_cross};
use super::{Edge, width};

/// The most lines of a point.
#[doc(alias = "MAXDEGREE")]
const MOST_EDGES: usize = 4;

/// A graph, with places for its points where no lines cross.
pub(super) struct Solved {
    /// In order.
    pub edges: Vec<Edge>,
    pub points: Vec<Point>,
}

/// Makes a graph whose lines cross when its points are in a circle.
#[doc(alias = "new_game_desc")]
pub(super) fn generate(n: usize, rng: &mut RandomState) -> Solved {
    let width = width(n as i32);
    let mut squares: Vec<i64> = (0..width * width).collect();
    rng.shuffle(&mut squares);
    let points: Vec<_> = squares[..n]
        .iter()
        .map(|square| Point {
            x: square % width,
            y: square / width,
            denominator: 1,
        })
        .collect();
    let edges = connect(&points);

    let circle = circle(n, width);
    let mut places: Vec<_> = (0..n).collect();
    loop {
        rng.shuffle(&mut places);
        let moved = |edge: Edge| (circle[places[edge.a]], circle[places[edge.b]]);
        let is_tangled = edges.iter().enumerate().any(|(i, &edge)| {
            let mut later = edges[i + 1..].iter();
            later.any(|&other| !edge.has_end_of(other) && do_cross(moved(other), moved(edge)))
        });
        if is_tangled {
            break;
        }
    }

    let mut shuffled = points.clone();
    for (point, &place) in points.into_iter().zip(&places) {
        // The middle of the square.
        shuffled[place] = Point {
            x: point.x * 2 + 1,
            y: point.y * 2 + 1,
            denominator: 2,
        };
    }
    let edges = edges.iter().map(|e| Edge::new(places[e.a], places[e.b]));
    let mut edges: Vec<_> = edges.collect();
    edges.sort_unstable();
    Solved {
        edges,
        points: shuffled,
    }
}

/// Adds lines from the points with the fewest to the nearest others, until no more
/// fit.
fn connect(points: &[Point]) -> SortedSet<Edge> {
    let mut edges = SortedSet::new();
    // By how many lines the points have.
    let mut vertices: SortedSet<(usize, usize)> = (0..points.len())
        .map(|point| (0, point))
        .collect::<Vec<_>>()
        .into();
    while let Some(ends) = find_edge(points, &edges, &vertices) {
        for vertex in ends {
            vertices.remove_item(&vertex);
            vertices.find_or_insert((vertex.0 + 1, vertex.1));
        }
        edges.find_or_insert(Edge::new(ends[0].1, ends[1].1));
    }
    edges
}

/// A line that can be added, as its two ends with their numbers of lines.
fn find_edge(
    points: &[Point],
    edges: &SortedSet<Edge>,
    vertices: &SortedSet<(usize, usize)>,
) -> Option<[(usize, usize); 2]> {
    let is_free = |vertex: &&(usize, usize)| vertex.0 < MOST_EDGES;
    for (i, &from) in vertices.iter().enumerate().take_while(|(_, v)| is_free(v)) {
        // Those before had their turn.
        let others = vertices[i + 1..].iter().take_while(is_free);
        let mut others: Vec<_> = others
            .filter(|to| edges.binary_search(&Edge::new(from.1, to.1)).is_err())
            .map(|&to| {
                let (a, b) = (points[from.1], points[to.1]);
                let (dx, dy) = (b.x - a.x, b.y - a.y);
                (dx * dx + dy * dy, to.1, to.0)
            })
            .collect();
        others.sort_unstable();
        let near = others.into_iter().find(|&(_, to, _)| {
            let new = Edge::new(from.1, to);
            let line = (points[to], points[from.1]);
            let is_clear = |(i, &p): (usize, &Point)| new.has_end(i) || !do_cross(line, (p, p));
            points.iter().enumerate().all(is_clear)
                && edges.iter().all(|&edge| {
                    edge.has_end_of(new) || !do_cross(line, (points[edge.a], points[edge.b]))
                })
        });
        if let Some((_, to, degree)) = near {
            return Some([from, (degree, to)]);
        }
    }
    None
}
