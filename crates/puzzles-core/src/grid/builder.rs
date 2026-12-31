//! Puts a grid together from the corners of its faces.

use std::collections::{BTreeMap, BTreeSet, HashMap};

use super::{Bounds, Dot, DotId, Edge, EdgeId, Face, FaceId, Grid};
use crate::dsf::{DisjointSets, Dsf};
use crate::game::GameError;

/// A place in the grid's units.
pub(super) type Place = (i32, i32);

/// The faces and dots of a grid that isn't finished.
#[derive(Default)]
pub(super) struct Builder {
    places: Vec<Place>,
    dots: HashMap<Place, DotId>,
    faces: Vec<Vec<DotId>>,
}

impl Builder {
    /// The dot at a place, which is new if there is none yet.
    ///
    /// Dots are numbered in the order in which they are first asked for.
    #[doc(alias = "grid_get_dot")]
    pub(super) fn dot(&mut self, place: Place) -> DotId {
        *self.dots.entry(place).or_insert_with(|| {
            self.places.push(place);
            DotId::new(self.places.len() - 1)
        })
    }

    /// Adds a face with these dots, clockwise.
    pub(super) fn add_face(&mut self, dots: Vec<DotId>) {
        self.faces.push(dots);
    }

    /// Adds a face with its corners at these places, clockwise from the origin.
    pub(super) fn face(&mut self, (left, top): Place, corners: &[Place]) {
        let dots = corners.iter().map(|&(x, y)| self.dot((left + x, top + y)));
        let dots = dots.collect();
        self.add_face(dots);
    }

    pub(super) const fn is_empty(&self) -> bool {
        self.faces.is_empty()
    }

    /// Drops faces at the edge of the grid that would be dull to play on.
    ///
    /// Only faces at an inner dot stay, one that has faces all around. If the inner dots
    /// aren't all connected by edges, only the largest group counts.
    #[doc(alias = "grid_trim_vigorously")]
    pub(super) fn trim(&mut self) {
        // Every edge, in the direction in which it goes around each face.
        let around = |face: &Vec<DotId>| {
            let next = face.iter().cycle().skip(1);
            let pairs = face.iter().zip(next);
            pairs
                .map(|(a, b)| (a.index(), b.index()))
                .collect::<Vec<_>>()
        };
        let steps: BTreeSet<_> = self.faces.iter().flat_map(around).collect();

        // An edge with only one direction has the outside on its other side.
        let mut is_inner = vec![true; self.places.len()];
        for &(a, b) in &steps {
            if !steps.contains(&(b, a)) {
                is_inner[a] = false;
                is_inner[b] = false;
            }
        }

        let mut groups = Dsf::new(self.places.len());
        for &(a, b) in steps.iter().filter(|&&(a, b)| b < a) {
            if is_inner[a] && is_inner[b] {
                groups.union(a, b);
            }
        }
        // The first of the largest groups.
        let mut largest = None;
        let mut most = 0;
        for dot in (0..self.places.len()).filter(|&dot| is_inner[dot]) {
            if groups.find(dot) == dot && groups.set_size(dot) > most {
                largest = Some(dot);
                most = groups.set_size(dot);
            }
        }

        let mut is_near = |dot: &DotId| Some(groups.find(dot.index())) == largest;
        self.faces.retain(|face| face.iter().any(&mut is_near));

        let mut is_used = vec![false; self.places.len()];
        for dot in self.faces.iter().flatten() {
            is_used[dot.index()] = true;
        }
        let mut places = Vec::new();
        let renumbered: Vec<_> = self
            .places
            .iter()
            .zip(is_used)
            .map(|(&place, is_used)| {
                let new = DotId::new(places.len());
                if is_used {
                    places.push(place);
                }
                new
            })
            .collect();
        for dot in self.faces.iter_mut().flatten() {
            *dot = renumbered[dot.index()];
        }
        self.places = places;
        self.dots.clear();
    }

    /// Finds the edges, and what is around each dot.
    ///
    /// Fails if faces overlap, or if parts of the grid only touch at a dot.
    #[doc(alias = "grid_make_consistent")]
    pub(super) fn finish(self, tile_size: i32) -> Result<Grid, GameError> {
        // Edges with only one face so far, by their dots.
        let mut open: BTreeMap<[DotId; 2], EdgeId> = BTreeMap::new();
        let mut edges: Vec<Edge> = Vec::new();
        let mut faces = Vec::with_capacity(self.faces.len());
        for (index, dots) in self.faces.into_iter().enumerate() {
            let face = Some(FaceId::new(index));
            let next = dots.iter().cycle().skip(1);
            let sides = dots.iter().zip(next).map(|(&a, &b)| {
                let key = [a.min(b), a.max(b)];
                if let Some(edge) = open.remove(&key) {
                    edges[edge.index()].faces[1] = face;
                    return edge;
                }
                let edge = EdgeId::new(edges.len());
                edges.push(Edge {
                    dots: [a, b],
                    faces: [face, None],
                });
                open.insert(key, edge);
                edge
            });
            let sides = sides.collect();
            faces.push(Face { dots, edges: sides });
        }

        let mut orders = vec![0; self.places.len()];
        for dot in edges.iter().flat_map(|edge| edge.dots) {
            orders[dot.index()] += 1;
        }
        // The last face at each dot is the first in its list.
        let mut firsts = vec![None; self.places.len()];
        for (index, face) in faces.iter().enumerate() {
            for dot in &face.dots {
                firsts[dot.index()] = Some(FaceId::new(index));
            }
        }

        let places = self.places.iter().enumerate();
        let dots = places.map(|(index, &(x, y))| {
            let around = firsts[index].and_then(|first| {
                go_around(&faces, &edges, DotId::new(index), first, orders[index])
            });
            let (edges, faces) =
                around.ok_or(GameError::new("The grid's faces don't fit together"))?;
            Ok(Dot { x, y, edges, faces })
        });
        let dots = dots.collect::<Result<_, GameError>>()?;

        let mut bounds = Bounds::default();
        if let Some(&(x, y)) = self.places.first() {
            bounds = Bounds {
                left: x,
                top: y,
                right: x,
                bottom: y,
            };
        }
        for &(x, y) in &self.places {
            bounds.left = bounds.left.min(x);
            bounds.top = bounds.top.min(y);
            bounds.right = bounds.right.max(x);
            bounds.bottom = bounds.bottom.max(y);
        }
        Ok(Grid {
            faces,
            edges,
            dots,
            bounds,
            tile_size,
        })
    }
}

/// The edges and faces around a dot, clockwise from a face.
///
/// `None` if there is the outside in more than one place.
fn go_around(
    faces: &[Face],
    edges: &[Edge],
    dot: DotId,
    first: FaceId,
    order: usize,
) -> Option<(Vec<EdgeId>, Vec<Option<FaceId>>)> {
    // Around a face, the edge that leads to a dot is the next one clockwise around the
    // dot, and the edge from the dot the one before.
    let side = |face: FaceId, is_next: bool| {
        let face = &faces[face.index()];
        let at = face.dots.iter().position(|&d| d == dot)?;
        let count = face.edges.len();
        Some(
            face.edges[if is_next {
                (at + count - 1) % count
            } else {
                at
            }],
        )
    };

    let mut sides = Vec::with_capacity(order);
    let mut around = Vec::with_capacity(order);
    let mut face = Some(first);
    while let Some(current) = face.filter(|_| sides.len() < order) {
        let edge = side(current, true)?;
        around.push(face);
        sides.push(edge);
        face = edges[edge.index()].across(current);
    }
    if sides.len() == order {
        return Some((sides, around));
    }

    // Go the other way, for the faces beyond the outside.
    let mut rest = Vec::new();
    let mut face = first;
    loop {
        let edge = side(face, false)?;
        rest.push(edge);
        if sides.len() + rest.len() == order {
            break;
        }
        face = edges[edge.index()].across(face)?;
        around.push(Some(face));
    }
    // What came after the outside is there backwards.
    let after = sides.len();
    around[after..].reverse();
    around.insert(after, None);
    sides.extend(rest.into_iter().rev());
    Some((sides, around))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SQUARE: [Place; 4] = [(0, 0), (1, 0), (1, 1), (0, 1)];

    fn squares(places: &[Place]) -> Builder {
        let mut builder = Builder::default();
        for &place in places {
            builder.face(place, &SQUARE);
        }
        builder
    }

    #[test]
    fn faces_that_only_touch_at_a_dot_are_an_error() {
        assert!(squares(&[(0, 0), (1, 1)]).finish(1).is_err());
        assert!(squares(&[(0, 0), (1, 1), (1, 0)]).finish(1).is_ok());
    }

    #[test]
    fn overlapping_faces_are_an_error() {
        assert!(squares(&[(0, 0), (0, 0), (0, 0)]).finish(1).is_err());
    }

    #[test]
    fn trimming_keeps_the_faces_at_the_largest_group_of_inner_dots() {
        // Three rows of three, a square that sticks out, and two rows of two elsewhere.
        let mut places: Vec<_> = (0..9).map(|i| (i % 3, i / 3)).collect();
        places.push((3, 1));
        places.extend((0..4).map(|i| (10 + i % 2, i / 2)));
        let mut builder = squares(&places);
        builder.trim();
        let grid = builder.finish(1).unwrap();
        assert_eq!(grid.faces().len(), 9);
        assert_eq!(grid.dots().len(), 16);

        let mut builder = squares(&places[..6]);
        builder.trim();
        assert_eq!(builder.faces.len(), 6);

        // A single row has no inner dot.
        let mut builder = squares(&places[..3]);
        builder.trim();
        assert!(builder.is_empty() && builder.places.is_empty());
    }
}
