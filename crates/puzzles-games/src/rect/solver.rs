//! The solver. It also works with numbers that can still be in several places:
//! the generator runs it before it puts the numbers in, to find out where they
//! must be for the puzzle to have one solution.

use puzzles_core::random::RandomState;

use super::board::{Block, Size};

/// A number, and the rectangle it belongs to.
#[doc(alias = "numberdata")]
#[derive(Clone, Debug)]
pub(super) struct Number {
    /// The number itself. One that no rectangle can have, such as a negative
    /// one, is fine.
    pub area: i32,
    /// The columns and rows where it can be.
    #[doc(alias = "points")]
    pub places: Vec<(usize, usize)>,
}

/// What is known about the rectangles.
struct Solver<'a> {
    size: Size,
    numbers: &'a mut [Number],
    /// The rectangles that each number can still have.
    #[doc(alias = "rectpositions")]
    blocks: Vec<Vec<Block>>,
    /// By number, then by square: how many of the number's rectangles have the
    /// square. It says nothing about squares with an owner.
    #[doc(alias = "overlaps")]
    counts: Vec<u32>,
    /// The number whose rectangle has a square, where that is known. In C the
    /// entries of `overlaps` for the square are then -2 for this number and -1
    /// for the others.
    owners: Vec<Option<usize>>,
    /// The number that can be in a square.
    #[doc(alias = "rectbyplace")]
    number_at: Vec<Option<usize>>,
}

/// The clues contradict each other.
struct Contradiction;

/// Solves a puzzle, and returns the rectangles that each number can still have.
///
/// No two numbers can have a place in common. With a random number generator, the
/// solver takes places away from numbers when it is stuck, until there is one
/// solution or it can't go on.
#[doc(alias = "rect_solver")]
pub(super) fn solve(
    size: Size,
    numbers: &mut [Number],
    mut rng: Option<&mut RandomState>,
) -> Vec<Vec<Block>> {
    let mut solver = Solver::new(size, numbers);
    // After a contradiction, what it found until then still counts.
    while let Ok(is_progress) = solver.deduce() {
        if is_progress {
            continue;
        }
        let Some(rng) = rng.as_deref_mut() else {
            break;
        };
        if !solver.narrow(rng) {
            break;
        }
    }
    solver.blocks
}

/// The rectangles within the grid that a number can have.
fn find_blocks(size: Size, number: &Number) -> Vec<Block> {
    let Ok(area) = usize::try_from(number.area) else {
        return Vec::new();
    };
    let columns = || number.places.iter().map(|&(x, _)| x);
    let rows = || number.places.iter().map(|&(_, y)| y);
    let (Some(min_x), Some(max_x)) = (columns().min(), columns().max()) else {
        return Vec::new();
    };
    let (Some(min_y), Some(max_y)) = (rows().min(), rows().max()) else {
        return Vec::new();
    };
    let mut blocks = Vec::new();
    for w in (1..=area.min(size.w)).filter(|w| area.is_multiple_of(*w)) {
        let h = area / w;
        if h > size.h {
            continue;
        }
        for y in (min_y + 1).saturating_sub(h)..=max_y.min(size.h - h) {
            for x in (min_x + 1).saturating_sub(w)..=max_x.min(size.w - w) {
                let block = Block { x, y, w, h };
                if (number.places.iter()).any(|&(x, y)| block.contains(x, y)) {
                    blocks.push(block);
                }
            }
        }
    }
    blocks
}

impl<'a> Solver<'a> {
    fn new(size: Size, numbers: &'a mut [Number]) -> Self {
        let blocks: Vec<_> = (numbers.iter())
            .map(|number| find_blocks(size, number))
            .collect();
        let mut counts = vec![0; numbers.len() * size.area()];
        for (i, blocks) in blocks.iter().enumerate() {
            for (x, y) in blocks.iter().flat_map(|block| block.squares()) {
                counts[i * size.area() + size.square(x, y)] += 1;
            }
        }
        let mut number_at = vec![None; size.area()];
        for (i, number) in numbers.iter().enumerate() {
            for &(x, y) in &number.places {
                number_at[size.square(x, y)] = Some(i);
            }
        }
        Self {
            size,
            numbers,
            blocks,
            counts,
            owners: vec![None; size.area()],
            number_at,
        }
    }

    /// Applies each rule once, and returns whether that ruled anything out.
    fn deduce(&mut self) -> Result<bool, Contradiction> {
        // A number with one place left.
        for i in 0..self.numbers.len() {
            if let [(x, y)] = self.numbers[i].places[..] {
                self.set_owner(i, self.size.square(x, y))?;
            }
        }
        // Squares that all rectangles of a number have.
        for i in 0..self.numbers.len() {
            for (x, y) in self.common_squares(i).squares() {
                self.set_owner(i, self.size.square(x, y))?;
            }
        }
        let mut is_progress = false;
        for i in 0..self.numbers.len() {
            let mut next = 0;
            while let Some(&block) = self.blocks[i].get(next) {
                if self.is_possible(i, block) {
                    next += 1;
                } else {
                    self.remove(i, next);
                    is_progress = true;
                }
            }
        }
        // Squares that only one number can have.
        for square in 0..self.size.area() {
            if self.owners[square].is_some() {
                continue;
            }
            let mut found =
                (0..self.numbers.len()).filter(|i| self.counts[i * self.size.area() + square] > 0);
            let (Some(i), None) = (found.next(), found.next()) else {
                continue;
            };
            let (x, y) = self.size.position(square);
            let mut next = 0;
            while let Some(block) = self.blocks[i].get(next) {
                if block.contains(x, y) {
                    next += 1;
                } else {
                    self.remove(i, next);
                    is_progress = true;
                }
            }
        }
        Ok(is_progress)
    }

    /// Notes that a square is in a number's rectangle.
    fn set_owner(&mut self, i: usize, square: usize) -> Result<(), Contradiction> {
        match self.owners[square] {
            Some(owner) if owner == i => Ok(()),
            None if self.counts[i * self.size.area() + square] > 0 => {
                self.owners[square] = Some(i);
                Ok(())
            }
            _ => Err(Contradiction),
        }
    }

    /// The squares that all of a number's rectangles have, or the whole grid if
    /// it has no rectangle left, which then is a contradiction.
    fn common_squares(&self, i: usize) -> Block {
        let (mut left, mut top) = (0, 0);
        let (mut right, mut bottom) = (self.size.w, self.size.h);
        for block in &self.blocks[i] {
            left = left.max(block.x);
            top = top.max(block.y);
            right = right.min(block.x + block.w);
            bottom = bottom.min(block.y + block.h);
        }
        Block {
            x: left,
            y: top,
            w: right.saturating_sub(left),
            h: bottom.saturating_sub(top),
        }
    }

    /// Whether a number can have a rectangle: none of its squares are known to
    /// be in another, it leaves each other number a place, and has one for this
    /// number.
    fn is_possible(&self, i: usize, block: Block) -> bool {
        let mut places = vec![0; self.numbers.len()];
        for (x, y) in block.squares() {
            let square = self.size.square(x, y);
            if self.owners[square].is_some_and(|owner| owner != i) {
                return false;
            }
            if let Some(number) = self.number_at[square] {
                places[number] += 1;
            }
        }
        places[i] > 0
            && (places.iter().zip(&*self.numbers))
                .enumerate()
                .all(|(j, (&count, number))| j == i || count != number.places.len())
    }

    /// Takes one of its rectangles away from a number. The last one gets its
    /// index.
    #[doc(alias = "remove_rect_placement")]
    fn remove(&mut self, i: usize, index: usize) {
        let block = self.blocks[i].swap_remove(index);
        for (x, y) in block.squares() {
            self.counts[i * self.size.area() + self.size.square(x, y)] -= 1;
        }
    }

    /// Picks a rectangle of one number that has a place for another, and rules
    /// it out by leaving the other number only its places in there. Returns
    /// whether that took a place away.
    fn narrow(&mut self, rng: &mut RandomState) -> bool {
        // By square, so a rectangle with several places is likelier.
        let mut choices = Vec::new();
        for (i, blocks) in self.blocks.iter().enumerate() {
            for &block in blocks {
                for (x, y) in block.squares() {
                    if let Some(number) = self.number_at[self.size.square(x, y)]
                        && number != i
                    {
                        choices.push((block, number));
                    }
                }
            }
        }
        if choices.is_empty() {
            return false;
        }
        let (block, number) = choices[rng.upto(choices.len() as u32) as usize];

        let places = &mut self.numbers[number].places;
        let before = places.len();
        let mut next = 0;
        while let Some(&(x, y)) = places.get(next) {
            if block.contains(x, y) {
                next += 1;
            } else {
                self.number_at[self.size.square(x, y)] = None;
                // The generator picks one by its index, so the order counts.
                places.swap_remove(next);
            }
        }
        places.len() < before
    }
}
