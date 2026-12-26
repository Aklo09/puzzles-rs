//! Numbering the chains of linked squares (C: signpost.c,
//! `update_numbers()`).
//!
//! A chain with a given number, or joined to one, counts on from it. Any
//! other chain has a colour from 1, and its squares are numbered from the
//! colour times one more than the number of squares; `a`, `a+1`, `a+2` on
//! screen. A chain keeps its colour when it grows, two joined chains get the
//! larger one's, and when a chain is split the larger part keeps it.

use std::cmp::Reverse;

use puzzles_core::dsf::{DisjointSets, Dsf};

use super::{Regions, State};

/// The first square of a chain.
#[derive(Clone, Copy, Debug)]
#[doc(alias = "head_meta")]
struct Head {
    square: usize,
    /// The number of squares in the chain.
    size: usize,
    /// The number it should have.
    start: i64,
    /// Whether `start` matters, or the chain can have any free colour.
    preferred: bool,
}

impl State {
    /// The colour of a number: 0 for real ones.
    #[doc(alias = "COLOUR")]
    pub(super) const fn colour(&self, number: i64) -> i64 {
        number / self.colour_step()
    }

    /// The first number of a colour.
    #[doc(alias = "START")]
    const fn start(&self, colour: i64) -> i64 {
        colour * self.colour_step()
    }

    const fn colour_step(&self) -> i64 {
        self.grid.squares() as i64 + 1
    }

    /// Works out the number of every square from the links.
    ///
    /// Sets [`State::impossible`] if they form a loop or don't fit the given
    /// numbers.
    pub(super) fn update_numbers(&mut self) {
        // C forgets to clear the last number's square, which matters if that
        // number isn't given: see the module's list of C behaviour.
        let last = self.grid.squares();
        self.square_of[..last].fill(None);
        for square in 0..self.grid.squares() {
            if self.given[square] {
                self.square_of[self.numbers[square] as usize] = Some(square);
            } else if !self.links.is_linked(square) {
                self.numbers[square] = 0;
            }
        }
        self.connect();

        let mut heads = Vec::new();
        for square in 0..self.grid.squares() {
            if self.links.prev[square].is_none()
                && let Some(next) = self.links.next[square]
            {
                heads.push(self.head(square, next));
            }
        }
        // Chains with a preferred number come first, then low numbers, large
        // chains, and the last squares (C: compare_heads()).
        heads.sort_unstable_by_key(|head| {
            (
                !head.preferred,
                head.start,
                Reverse(head.size),
                Reverse(head.square),
            )
        });
        // Of chains with the same number, only the first keeps it. The order
        // decides which colours the others get.
        for i in (0..heads.len()).rev() {
            let duplicate = i > 0 && heads[i].start == heads[i - 1].start;
            if duplicate || !heads[i].preferred {
                heads[i].start = self.start(self.lowest_free_colour(&heads));
            }
        }

        for head in heads {
            let mut number = head.start;
            let mut at = Some(head.square);
            while let Some(square) = at {
                if !self.given[square] {
                    if self.is_real(number) {
                        self.square_of[number as usize] = Some(square);
                    }
                    self.numbers[square] = number;
                }
                number += 1;
                at = self.links.next[square];
            }
        }
    }

    /// Works out which squares are linked, directly or through others.
    #[doc(alias = "connect_numbers")]
    fn connect(&mut self) {
        let mut chains = Dsf::new(self.grid.squares());
        for (square, next) in self.links.next.iter().enumerate() {
            if let &Some(next) = next {
                if chains.same_set(square, next) {
                    self.impossible = true;
                }
                chains.union(square, next);
            }
        }
        self.regions = Regions::new(&mut chains);
    }

    /// The chain that starts with a link from `square` to `next`.
    #[doc(alias = "head_number")]
    fn head(&mut self, square: usize, next: usize) -> Head {
        let mut given_start = None;
        let mut at = Some(square);
        let mut offset = 0;
        while let Some(s) = at {
            if self.given[s] {
                let start = self.numbers[s] - offset;
                if *given_start.get_or_insert(start) != start {
                    self.impossible = true;
                }
            }
            offset += 1;
            at = self.links.next[s];
        }
        let start = given_start.or_else(|| self.coloured_start(square, next));
        Head {
            square,
            size: self.regions.size(square),
            start: start.unwrap_or(0),
            preferred: start.is_some(),
        }
    }

    /// The first number of the colour that a chain without given numbers
    /// should have, or `None` if it had none.
    fn coloured_start(&self, square: usize, next: usize) -> Option<i64> {
        let first = self.numbers[square];
        let last = self.grid.squares() as i64;
        if first == 0 && self.numbers[next] > last {
            // An empty square linked to a chain.
            return Some(self.start(self.colour(self.numbers[next])));
        }
        if first <= last {
            return None;
        }
        let colour = self.colour(first);
        let size = self.regions.size(square);
        let mut same = 1;
        let mut at = square;
        while let Some(next) = self.links.next[at] {
            at = next;
            if self.numbers[at] == 0 && self.links.next[at].is_none() {
                // A chain linked to an empty square.
                break;
            }
            let other = self.colour(self.numbers[at]);
            if other != colour {
                // Two chains: the larger one's colour.
                let larger = if same < size - same { other } else { colour };
                return Some(self.start(larger));
            }
            same += 1;
        }
        Some(self.start(colour))
    }

    /// The lowest colour, from 1, that no chain has.
    #[doc(alias = "lowest_start")]
    fn lowest_free_colour(&self, heads: &[Head]) -> i64 {
        let mut used = vec![false; heads.len() + 2];
        for head in heads {
            let colour = usize::try_from(self.colour(head.start));
            if let Some(used) = colour.ok().and_then(|c| used.get_mut(c)) {
                *used = true;
            }
        }
        let free = (1..used.len()).find(|&colour| !used[colour]);
        free.unwrap_or(used.len()) as i64
    }
}
