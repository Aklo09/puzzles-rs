//! The solver: tries all the monsters of one path at a time, and then those of
//! the whole maze.

use super::maze::{Maze, Monster, Monsters, Path};

/// What each room may still have.
pub(super) type Candidates = Vec<Monsters>;

/// What going through the paths until nothing changes gives.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Deduced {
    /// Whether each room has at most one candidate.
    pub(super) is_solved: bool,
    /// How many times it went through all of them.
    #[doc(alias = "iterative_depth")]
    pub(super) rounds: u32,
    /// Whether nothing fits in some room.
    #[doc(alias = "contains_inconsistency")]
    pub(super) is_impossible: bool,
}

/// All the ways to put one of the candidates in each of some rooms, those in the
/// last room first.
pub(super) struct Choices {
    candidates: Vec<Monsters>,
    current: Vec<Monster>,
}

impl Choices {
    /// Starts with the first candidate of each room, or `None` if one has none.
    pub(super) fn new(candidates: Vec<Monsters>) -> Option<Self> {
        let first = candidates.iter().map(|set| set.each().next());
        let current = first.collect::<Option<_>>()?;
        Some(Self {
            candidates,
            current,
        })
    }

    pub(super) fn current(&self) -> &[Monster] {
        &self.current
    }

    /// Goes to the next way, or returns `false` if there are no more.
    #[doc(alias = "next_list")]
    pub(super) fn advance(&mut self) -> bool {
        for (set, monster) in self.candidates.iter().zip(&mut self.current).rev() {
            let next = set.each().skip_while(|m| m != monster).nth(1);
            if let Some(next) = next {
                *monster = next;
                return true;
            }
            if let Some(first) = set.each().next() {
                *monster = first;
            }
        }
        false
    }
}

/// Whether there are no more of each monster than the maze has.
#[doc(alias = "check_numbers")]
fn has_room_for(maze: &Maze, monsters: impl Iterator<Item = Monster>) -> bool {
    let mut counts = [0; 3];
    for monster in monsters {
        counts[monster as usize] += 1;
    }
    counts.iter().zip(&maze.counts).all(|(n, most)| n <= most)
}

/// Removes the candidates that aren't in any way to fill a path, path by path.
/// Returns whether each room has at most one left.
#[doc(alias = "solve_iterative")]
fn go_through_paths(maze: &Maze, candidates: &mut Candidates) -> bool {
    for path in &maze.paths {
        let of_path: Vec<Monsters> = path.rooms.iter().map(|&room| candidates[room]).collect();
        let mut possible = vec![Monsters::empty(); path.rooms.len()];
        // A room with no candidates leaves none for the others either.
        if let Some(mut choices) = Choices::new(of_path) {
            let mut guess: Vec<Option<Monster>> = candidates.iter().map(|c| c.only()).collect();
            loop {
                for (&room, &monster) in path.rooms.iter().zip(choices.current()) {
                    guess[room] = Some(monster);
                }
                if has_room_for(maze, guess.iter().copied().flatten())
                    && path.count(|room| guess[room]) == path.sightings
                {
                    for (set, &monster) in possible.iter_mut().zip(choices.current()) {
                        *set |= monster.into();
                    }
                }
                if !choices.advance() {
                    break;
                }
            }
        }
        for (&room, possible) in path.rooms.iter().zip(possible) {
            candidates[room] &= possible;
        }
    }
    candidates.iter().all(|set| set.bits().count_ones() <= 1)
}

/// Goes through the paths until that changes nothing.
pub(super) fn deduce(maze: &Maze, candidates: &mut Candidates) -> Deduced {
    let mut rounds = 0;
    loop {
        let old = candidates.clone();
        let is_solved = go_through_paths(maze, candidates);
        rounds += 1;
        let is_impossible = candidates.iter().any(Monsters::is_empty);
        if is_solved || is_impossible || *candidates == old {
            return Deduced {
                is_solved,
                rounds,
                is_impossible,
            };
        }
    }
}

/// Tries all the ways to fill the maze. Returns the only one that fits, or `None`
/// if there are more or none.
#[doc(alias = "solve_bruteforce")]
pub(super) fn try_all(maze: &Maze, candidates: &Candidates) -> Option<Vec<Monster>> {
    let mut choices = Choices::new(candidates.clone())?;
    let mut solution = None;
    loop {
        let guess = choices.current();
        let fits = |path: &Path| path.count(|room| Some(guess[room])) == path.sightings;
        if has_room_for(maze, guess.iter().copied()) && maze.paths.iter().all(fits) {
            if solution.is_some() {
                return None;
            }
            solution = Some(guess.to_vec());
        }
        if !choices.advance() {
            return solution;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn choices_count_up_from_the_last_room() {
        let ghost_or_zombie = Monsters::GHOST | Monsters::ZOMBIE;
        let mut choices =
            Choices::new(vec![ghost_or_zombie, Monsters::VAMPIRE, Monsters::all()]).expect("some");
        let mut all = Vec::new();
        loop {
            let letters = choices.current().iter().map(|m| m.letter());
            all.push(letters.collect::<String>());
            if !choices.advance() {
                break;
            }
        }
        assert_eq!(all, ["GVG", "GVV", "GVZ", "ZVG", "ZVV", "ZVZ"]);
        assert!(Choices::new(vec![Monsters::empty()]).is_none());
    }
}
