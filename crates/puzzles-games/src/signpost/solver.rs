//! Signpost's solver (C: signpost.c, `solve_state()`), which also makes sure
//! that a generated puzzle has one solution.

use super::{Links, State};

/// How far the solver got.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    Solved,
    /// Some squares can be linked in several ways.
    Stuck,
    /// The numbers and links contradict each other.
    Impossible,
}

/// What is known about the links to or from a square.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Candidates {
    None,
    One(usize),
    Several,
}

impl Candidates {
    const fn add(&mut self, square: usize) {
        *self = match self {
            Self::None => Self::One(square),
            _ => Self::Several,
        };
    }
}

/// Adds every link that can be deduced to a position.
#[doc(alias = "solve_state")]
pub fn solve(state: &mut State) -> Outcome {
    let numbers = state.numbers.clone();
    let square_of = state.square_of.clone();
    let impossible = state.impossible;
    let mut links = state.links.clone();
    loop {
        state.update_numbers();
        let found = add_single_links(state, &mut links);
        if found == Some(0) {
            break;
        }
        // Each round numbers the squares afresh from where it started.
        state.numbers.clone_from(&numbers);
        state.square_of.clone_from(&square_of);
        state.links.clone_from(&links);
        state.impossible = impossible || found.is_none();
        if state.impossible {
            break;
        }
    }
    state.update_numbers();
    if state.impossible {
        Outcome::Impossible
    } else if state.check(false) {
        Outcome::Solved
    } else {
        Outcome::Stuck
    }
}

/// Adds the links from squares that can only link to one other, and to
/// squares that only one other can link to.
///
/// Returns how many were added, or `None` if a square has no candidate left.
#[doc(alias = "solve_single")]
fn add_single_links(state: &State, links: &mut Links) -> Option<usize> {
    let squares = state.grid.squares();
    let last = squares as i64;
    let mut added = 0;
    // The squares that can link to each square.
    let mut sources = vec![Candidates::None; squares];

    for from in 0..squares {
        if state.links.next[from].is_some() || state.numbers[from] == last {
            continue;
        }
        let mut target = Candidates::None;
        for to in state.grid.ray(from, state.directions[from]) {
            if !state.is_valid_link(from, to, true) || state.links.prev[to].is_some() {
                continue;
            }
            let (a, b) = (state.numbers[from], state.numbers[to]);
            if state.is_real(a) && state.is_real(b) && b == a + 1 {
                target = Candidates::One(to);
                sources[to] = Candidates::One(from);
                break;
            }
            target.add(to);
            sources[to].add(from);
        }
        match target {
            Candidates::None => return None,
            Candidates::One(to) => {
                links.link(from, to);
                added += 1;
            }
            Candidates::Several => {}
        }
    }

    for (to, &source) in sources.iter().enumerate() {
        if state.links.prev[to].is_some() || state.numbers[to] == 1 {
            continue;
        }
        match source {
            Candidates::None => return None,
            Candidates::One(from) => {
                links.link(from, to);
                added += 1;
            }
            Candidates::Several => {}
        }
    }
    Some(added)
}
