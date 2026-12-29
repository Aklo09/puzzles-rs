//! Undead's generator. It places mirrors at random, and monsters so that some
//! paths can only be filled in one way, and keeps the puzzle if the solver needs
//! about as much work as the difficulty should.

use puzzles_core::random::RandomState;

use super::Difficulty;
use super::maze::{Maze, Mirror, Monster, Monsters, Path, Size};
use super::solver::{self, Choices};

/// Generates a maze with the numbers around it and of each monster.
#[doc(alias = "new_game_desc")]
pub(super) fn generate(size: Size, difficulty: Difficulty, rng: &mut RandomState) -> Maze {
    loop {
        let Some(mut maze) = place_mirrors(size, difficulty, rng) else {
            continue;
        };
        let monsters = place_monsters(&maze, difficulty, rng);
        for &monster in &monsters {
            maze.counts[monster as usize] += 1;
        }
        // One kind of monster is trivial.
        if maze.counts.iter().filter(|&&n| n == 0).count() >= 2 {
            continue;
        }
        if difficulty == Difficulty::Tricky && maze.counts.iter().any(|&n| n <= 1) {
            continue;
        }
        for path in &mut maze.paths {
            path.sightings = path.count(|room| Some(monsters[room]));
        }
        if is_good(&maze, difficulty) {
            return maze;
        }
    }
}

/// Places mirrors. Returns `None` if there are too many or too few, or if a path
/// has too many rooms.
fn place_mirrors(size: Size, difficulty: Difficulty, rng: &mut RandomState) -> Option<Maze> {
    let mirrors = (0..size.area()).map(|_| match rng.upto(5) {
        0 => Some(Mirror::Falling),
        1 => Some(Mirror::Rising),
        _ => None,
    });
    let mirrors: Vec<_> = mirrors.collect();
    let rooms = mirrors.iter().filter(|mirror| mirror.is_none()).count();
    let ratio = rooms as f32 / size.area() as f32;
    if rooms <= 4 || !(0.48..=0.78).contains(&ratio) {
        return None;
    }

    let longest = match difficulty {
        Difficulty::Easy => size.w.min(size.h) + 1,
        Difficulty::Normal => size.w.max(size.h) * 3 / 2,
        Difficulty::Tricky => 9,
    };
    let maze = Maze::new(size, &mirrors);
    let fits = |path: &Path| path.rooms.len() <= longest;
    maze.paths.iter().all(fits).then_some(maze)
}

/// Puts a monster in each room: path by path, starting with the shortest, as the
/// numbers at its ends only allow. When few enough rooms are left, or no paths,
/// the rest get any monster.
fn place_monsters(maze: &Maze, difficulty: Difficulty, rng: &mut RandomState) -> Vec<Monster> {
    let sides = maze.size.w + maze.size.h;
    let most_left = match difficulty {
        Difficulty::Easy => 2,
        Difficulty::Normal => sides.min(maze.rooms / 2),
        Difficulty::Tricky => sides.max(maze.rooms / 2),
    };
    let mut monsters = vec![None; maze.rooms];
    for path in &maze.paths {
        if monsters.iter().filter(|m| m.is_none()).count() <= most_left {
            break;
        }
        if !path.rooms.is_empty() {
            fill_uniquely(path, &mut monsters, rng);
        }
    }
    let any = |monster: Option<Monster>| {
        monster.unwrap_or_else(|| match rng.upto(3) {
            0 => Monster::Ghost,
            1 => Monster::Vampire,
            _ => Monster::Zombie,
        })
    };
    monsters.into_iter().map(any).collect()
}

/// Fills a path with monsters that are the only ones to give the numbers at its
/// ends, or leaves it as it is if there are none.
#[doc(alias = "get_unique")]
fn fill_uniquely(path: &Path, monsters: &mut [Option<Monster>], rng: &mut RandomState) {
    let candidates = path.rooms.iter().map(|&room| {
        let monster: Option<Monster> = monsters[room];
        monster.map_or(Monsters::all(), Monsters::from)
    });
    let Some(mut choices) = Choices::new(candidates.collect()) else {
        return;
    };
    // The first way to get each pair of numbers, and how many there are.
    let limit = path.len() + 1;
    let mut counts = vec![0_u32; limit * limit];
    let mut firsts = Vec::new();
    let mut guess = monsters.to_vec();
    loop {
        for (&room, &monster) in path.rooms.iter().zip(choices.current()) {
            guess[room] = Some(monster);
        }
        let [start, end] = path.count(|room| guess[room]);
        let pair = start as usize * limit + end as usize;
        counts[pair] += 1;
        if counts[pair] == 1 {
            firsts.push((pair, choices.current().to_vec()));
        }
        if !choices.advance() {
            break;
        }
    }
    firsts.retain(|&(pair, _)| counts[pair] == 1);
    if firsts.is_empty() {
        return;
    }
    let (_, chosen) = &firsts[rng.upto(firsts.len() as u32) as usize];
    for (&room, &monster) in path.rooms.iter().zip(chosen) {
        monsters[room] = Some(monster);
    }
}

/// Whether a puzzle has one solution, and is as hard as it should be.
fn is_good(maze: &Maze, difficulty: Difficulty) -> bool {
    let mut candidates = vec![Monsters::all(); maze.rooms];
    let deduced = solver::deduce(maze, &mut candidates);
    if deduced.is_impossible {
        return false;
    }
    if difficulty == Difficulty::Easy {
        return deduced.is_solved && deduced.rounds <= 3;
    }
    if deduced.is_solved {
        return difficulty == Difficulty::Normal && deduced.rounds > 3;
    }
    let open = candidates.iter().filter(|set| set.only().is_none()).count();
    // Trying all of them takes long, so the cheap test comes first.
    (open < 4) == (difficulty == Difficulty::Normal) && solver::try_all(maze, &candidates).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn puzzles_have_one_solution() {
        let size = Size { w: 4, h: 5 };
        for difficulty in Difficulty::ALL {
            for seed in 0..5_u8 {
                let maze = generate(size, difficulty, &mut RandomState::new(&[seed]));
                let mut candidates = vec![Monsters::all(); maze.rooms];
                solver::deduce(&maze, &mut candidates);
                let solution = solver::try_all(&maze, &candidates).expect("one");
                let mut counts = [0; 3];
                for monster in solution {
                    counts[monster as usize] += 1;
                }
                assert_eq!(counts, maze.counts);
            }
        }
    }
}
