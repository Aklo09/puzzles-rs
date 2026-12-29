//! Pattern's generator. It makes random pictures until the solver can tell one
//! from its numbers.

use puzzles_core::random::RandomState;
use puzzles_core::solver_log::SolverLog;

use super::{Clues, Colour};

/// Generates a picture of at least two squares, row by row.
#[doc(alias = "generate_soluble")]
pub(super) fn generate(w: usize, h: usize, rng: &mut RandomState) -> Vec<Colour> {
    loop {
        let picture = random_picture(w, h, rng);
        // Lines of one colour are too easy. Short ones can't always be avoided.
        let is_mixed = |line: usize| {
            let len = if line < w { h } else { w };
            let mut colours = Clues::squares(w, h, line).map(|square| picture[square]);
            let first = colours.next();
            len <= 2 || colours.any(|colour| Some(colour) != first)
        };
        if !(0..w + h).all(is_mixed) {
            continue;
        }
        let clues = Clues::of_picture(w, h, &picture);
        let solution = super::solver::solve(&clues, &mut SolverLog::quiet());
        if solution.iter().all(Option::is_some) {
            return picture;
        }
    }
}

/// Makes a picture of which half is black, with some larger areas of a colour.
#[doc(alias = "generate")]
fn random_picture(w: usize, h: usize, rng: &mut RandomState) -> Vec<Colour> {
    let noise: Vec<f32> = (0..w * h)
        .map(|_| rng.upto(100_000_000) as f32 / 100_000_000.0)
        .collect();

    // Each square takes the average of the squares around it. Across two columns
    // or rows, all would get the same.
    let around = |at: usize, len: usize| {
        if len == 2 {
            at..=at
        } else {
            at.saturating_sub(1)..=(at + 1).min(len - 1)
        }
    };
    let mut smooth = Vec::with_capacity(noise.len());
    for y in 0..h {
        for x in 0..w {
            let mut sum = 0.0_f32;
            let mut count = 0_u8;
            for near_y in around(y, h) {
                for near_x in around(x, w) {
                    sum += noise[near_y * w + near_x];
                    count += 1;
                }
            }
            smooth.push(sum / f32::from(count));
        }
    }

    let mut sorted = smooth.clone();
    sorted.sort_unstable_by(f32::total_cmp);
    let mut middle = w * h / 2;
    if w % 2 == 1 && h % 2 == 1 {
        middle += rng.upto(2) as usize;
    }
    let threshold = sorted[middle];
    let colours = smooth.into_iter().map(|value| {
        if value >= threshold {
            Colour::Black
        } else {
            Colour::White
        }
    });
    colours.collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn half_of_a_picture_is_black() {
        for (w, h) in [(2, 1), (1, 3), (2, 2), (5, 5), (8, 3), (15, 15)] {
            for seed in 0..10_u8 {
                let picture = random_picture(w, h, &mut RandomState::new(&[seed]));
                let black = picture.iter().filter(|&&c| c == Colour::Black).count();
                let half = w * h / 2;
                assert!(black == half || black == (w * h).div_ceil(2), "{w}x{h}");
            }
        }
    }
}
