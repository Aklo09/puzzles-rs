//! Which regions of a map touch each other.

/// For every region, those it shares a border with.
///
/// Every pair is in it twice, once for each region. An edge's index is its
/// place in the list of all pairs in ascending order, which is C's `graph`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Graph {
    /// Where the edges of each region start in `neighbours`, and the end.
    starts: Vec<usize>,
    /// In ascending order for each region.
    neighbours: Vec<usize>,
}

impl Graph {
    /// The graph of a map: the region of each square, row by row.
    #[doc(alias = "gengraph")]
    pub(super) fn new(w: usize, regions: usize, map: &[usize]) -> Self {
        let mut edges = Vec::new();
        for (square, &region) in map.iter().enumerate() {
            let right = (square % w + 1 < w).then_some(square + 1);
            let below = Some(square + w);
            for next in [right, below].into_iter().flatten() {
                if let Some(&other) = map.get(next)
                    && other != region
                {
                    edges.push((region, other));
                    edges.push((other, region));
                }
            }
        }
        edges.sort_unstable();
        edges.dedup();
        Self {
            starts: (0..=regions)
                .map(|region| edges.partition_point(|&(from, _)| from < region))
                .collect(),
            neighbours: edges.into_iter().map(|(_, to)| to).collect(),
        }
    }

    /// The number of regions.
    pub(super) const fn regions(&self) -> usize {
        self.starts.len() - 1
    }

    /// The number of edges, two for each pair of regions that touch.
    pub(super) const fn edges(&self) -> usize {
        self.neighbours.len()
    }

    /// The regions that touch one, in ascending order.
    pub(super) fn neighbours(&self, region: usize) -> &[usize] {
        &self.neighbours[self.starts[region]..self.starts[region + 1]]
    }

    /// Every pair of regions that touch, both ways, by index.
    pub(super) fn pairs(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        (0..self.regions()).flat_map(|from| self.neighbours(from).iter().map(move |&to| (from, to)))
    }

    /// The index of the edge from a region to another, or `None` if they don't
    /// touch.
    #[doc(alias = "graph_edge_index")]
    pub(super) fn edge(&self, from: usize, to: usize) -> Option<usize> {
        let found = self.neighbours(from).binary_search(&to).ok()?;
        Some(self.starts[from] + found)
    }

    /// Whether two regions touch.
    #[doc(alias = "graph_adjacent")]
    pub(super) fn touches(&self, a: usize, b: usize) -> bool {
        self.edge(a, b).is_some()
    }
}
