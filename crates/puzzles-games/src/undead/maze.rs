//! The maze: its mirrors, its squares for monsters, and the paths of sight
//! through it.

use bitflags::bitflags;
use puzzles_core::misc::border_square;

/// A monster.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Monster {
    /// Seen only in mirrors.
    Ghost,
    /// Seen only directly.
    Vampire,
    /// Always seen.
    Zombie,
}

impl Monster {
    pub(super) const ALL: [Self; 3] = [Self::Ghost, Self::Vampire, Self::Zombie];

    /// Whether it is seen from the end of a path, with or without a mirror
    /// before it.
    const fn is_seen(self, in_mirror: bool) -> bool {
        match self {
            Self::Ghost => in_mirror,
            Self::Vampire => !in_mirror,
            Self::Zombie => true,
        }
    }

    pub(super) const fn letter(self) -> char {
        match self {
            Self::Ghost => 'G',
            Self::Vampire => 'V',
            Self::Zombie => 'Z',
        }
    }
}

bitflags! {
    /// A set of monsters: pencil marks, or what a square may still have.
    #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
    pub struct Monsters: u8 {
        /// A ghost.
        const GHOST = 1;
        /// A vampire.
        const VAMPIRE = 2;
        /// A zombie.
        const ZOMBIE = 4;
    }
}

impl From<Monster> for Monsters {
    fn from(monster: Monster) -> Self {
        match monster {
            Monster::Ghost => Self::GHOST,
            Monster::Vampire => Self::VAMPIRE,
            Monster::Zombie => Self::ZOMBIE,
        }
    }
}

impl Monsters {
    /// The monsters in the set, in the order of [`Monster::ALL`].
    pub(super) fn each(self) -> impl Iterator<Item = Monster> {
        let mut all = Monster::ALL.into_iter();
        std::iter::from_fn(move || all.find(|&monster| self.contains(monster.into())))
    }

    /// The only monster in the set, or `None` if there are more or fewer.
    pub(super) fn only(self) -> Option<Monster> {
        let mut each = self.each();
        each.next().filter(|_| each.next().is_none())
    }
}

/// A mirror, by how it looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Mirror {
    /// `\`, from the top left to the bottom right.
    #[doc(alias = "CELL_MIRROR_L")]
    Falling,
    /// `/`, from the bottom left to the top right.
    #[doc(alias = "CELL_MIRROR_R")]
    Rising,
}

/// What is on a square of the maze.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Square {
    Mirror(Mirror),
    /// Room for a monster, with its number: they count from 0, row by row.
    Room(usize),
}

/// The size of the maze.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(super) struct Size {
    pub(super) w: usize,
    pub(super) h: usize,
}

impl Size {
    pub(super) const fn area(self) -> usize {
        self.w * self.h
    }

    /// How many numbers are around the maze.
    pub(super) const fn clues(self) -> usize {
        2 * (self.w + self.h)
    }
}

/// A path of sight from one number around the maze to another.
#[derive(Clone, Debug)]
pub(super) struct Path {
    /// The positions of the numbers at its ends, clockwise from the top left.
    #[doc(alias("grid_start", "grid_end"))]
    pub(super) ends: [usize; 2],
    /// How many monsters are seen from each end.
    #[doc(alias("sightings_start", "sightings_end"))]
    pub(super) sightings: [i32; 2],
    /// Its squares, from the first end to the second. It can cross itself, and
    /// touch a mirror on both sides.
    #[doc(alias = "xy")]
    pub(super) squares: Vec<usize>,
    /// The rooms on it, or `None` for mirrors.
    #[doc(alias = "p")]
    steps: Vec<Option<usize>>,
    /// The rooms on it, each once.
    #[doc(alias = "mapping")]
    pub(super) rooms: Vec<usize>,
}

impl Path {
    /// How many monsters are seen from each end, for those that `at` puts in the
    /// rooms.
    pub(super) fn count(&self, at: impl Fn(usize) -> Option<Monster>) -> [i32; 2] {
        fn look(
            steps: impl Iterator<Item = Option<usize>>,
            at: impl Fn(usize) -> Option<Monster>,
        ) -> i32 {
            let (mut count, mut in_mirror) = (0, false);
            for step in steps {
                match step {
                    None => in_mirror = true,
                    Some(room) => {
                        count += i32::from(at(room).is_some_and(|m| m.is_seen(in_mirror)));
                    }
                }
            }
            count
        }
        [
            look(self.steps.iter().copied(), &at),
            look(self.steps.iter().rev().copied(), &at),
        ]
    }

    /// How many squares of the path are rooms for which `test` is true. A room
    /// where it crosses itself counts twice.
    pub(super) fn count_rooms(&self, test: impl Fn(usize) -> bool) -> i32 {
        let rooms = self.steps.iter().flatten();
        rooms.filter(|&&room| test(room)).count() as i32
    }

    /// The most that can be seen from an end.
    pub(super) const fn len(&self) -> usize {
        self.steps.len()
    }
}

/// The maze, and how many of each monster are in it.
#[derive(Clone, Debug)]
pub(super) struct Maze {
    pub(super) size: Size,
    pub(super) squares: Vec<Square>,
    /// How many squares have room for a monster.
    #[doc(alias = "num_total")]
    pub(super) rooms: usize,
    /// How many ghosts, vampires and zombies there are.
    pub(super) counts: [i32; 3],
    /// Those with fewer rooms come first.
    pub(super) paths: Vec<Path>,
}

impl Maze {
    /// A maze with a mirror on some squares, and room for monsters on the others.
    /// The numbers around it are 0.
    pub(super) fn new(size: Size, mirrors: &[Option<Mirror>]) -> Self {
        let mut rooms = 0..;
        let squares = mirrors.iter().map(|mirror| {
            mirror.map_or_else(|| Square::Room(rooms.next().unwrap_or(0)), Square::Mirror)
        });
        let squares: Vec<Square> = squares.collect();
        Self {
            size,
            rooms: mirrors.iter().filter(|mirror| mirror.is_none()).count(),
            counts: [0; 3],
            paths: find_paths(size, &squares),
            squares,
        }
    }

    /// The numbers around the maze, clockwise from the top left.
    pub(super) fn clues(&self) -> Vec<i32> {
        let mut clues = vec![0; self.size.clues()];
        for path in &self.paths {
            for (end, sightings) in path.ends.into_iter().zip(path.sightings) {
                clues[end] = sightings;
            }
        }
        clues
    }

    /// The rooms in order, each with its square.
    pub(super) fn room_squares(&self) -> impl Iterator<Item = (usize, usize)> + '_ {
        let squares = self.squares.iter().enumerate();
        squares.filter_map(|(at, square)| match *square {
            Square::Room(room) => Some((room, at)),
            Square::Mirror(_) => None,
        })
    }
}

#[doc(alias = "make_paths")]
fn find_paths(size: Size, squares: &[Square]) -> Vec<Path> {
    let (w, h) = (size.w as i32, size.h as i32);
    let mut paths: Vec<Path> = Vec::with_capacity(size.w + size.h);
    for start in 0..size.clues() {
        if paths.iter().any(|path| path.ends[1] == start) {
            continue;
        }
        let (mut x, mut y) = border_square(w, h, start as i32);
        let (mut dx, mut dy) = if y == -1 {
            (0, 1)
        } else if x == w {
            (-1, 0)
        } else if y == h {
            (0, -1)
        } else {
            (1, 0)
        };
        let mut path = Path {
            ends: [start, start],
            sightings: [0; 2],
            squares: Vec::new(),
            steps: Vec::new(),
            rooms: Vec::new(),
        };
        loop {
            (x, y) = (x + dx, y + dy);
            if let Some(end) = puzzles_core::misc::border_position(w, h, (x, y)) {
                path.ends[1] = end as usize;
                break;
            }
            let at = y as usize * size.w + x as usize;
            path.squares.push(at);
            path.steps.push(match squares[at] {
                Square::Mirror(Mirror::Falling) => {
                    (dx, dy) = (dy, dx);
                    None
                }
                Square::Mirror(Mirror::Rising) => {
                    (dx, dy) = (-dy, -dx);
                    None
                }
                Square::Room(room) => {
                    if !path.rooms.contains(&room) {
                        path.rooms.push(room);
                    }
                    Some(room)
                }
            });
        }
        paths.push(path);
    }
    // C uses `qsort`, which orders paths with as many rooms differently on each
    // system. Here they stay in order, as with glibc.
    paths.sort_by_key(|path| path.rooms.len());
    paths
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mirrors_turn_paths() {
        // \ .
        // . /
        let size = Size { w: 2, h: 2 };
        let mirrors = [Some(Mirror::Falling), None, None, Some(Mirror::Rising)];
        let maze = Maze::new(size, &mirrors);
        let mut ends: Vec<_> = maze.paths.iter().map(|path| path.ends).collect();
        ends.sort_unstable();
        assert_eq!(ends, [[0, 2], [1, 6], [3, 4], [5, 7]]);
        let path = maze.paths.iter().find(|path| path.ends == [0, 2]);
        assert_eq!(path.expect("there").rooms, [0]);
    }

    #[test]
    fn monsters_are_seen_directly_or_in_mirrors() {
        // . \   The path from below the mirror turns left.
        // . .
        let size = Size { w: 2, h: 2 };
        let mirrors = [None, Some(Mirror::Falling), None, None];
        let maze = Maze::new(size, &mirrors);
        let path = maze.paths.iter().find(|path| path.rooms == [2, 0]);
        let path = path.expect("from the bottom");
        let seen = |monster| path.count(|room| (room == 0).then_some(monster));
        assert_eq!(seen(Monster::Ghost), [1, 0]);
        assert_eq!(seen(Monster::Vampire), [0, 1]);
        assert_eq!(seen(Monster::Zombie), [1, 1]);
    }

    #[test]
    fn sets_list_their_monsters() {
        let both = Monsters::GHOST | Monsters::ZOMBIE;
        assert!(both.each().eq([Monster::Ghost, Monster::Zombie]));
        assert_eq!(both.only(), None);
        assert_eq!(Monsters::VAMPIRE.only(), Some(Monster::Vampire));
        assert_eq!(Monsters::empty().only(), None);
    }
}
