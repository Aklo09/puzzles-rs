//! What the tilings that don't repeat have in common.

use super::{Bounds, Grid};
use crate::misc::n_times_root_k;
use crate::random::RandomState;

/// A length: the first number, plus the second times the square root of `ROOT`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Length<const ROOT: i32>(pub(super) i32, pub(super) i32);

impl<const ROOT: i32> Length<ROOT> {
    /// Whether it is from `least` to `most`.
    pub(super) fn is_within(self, least: i64, most: i64) -> bool {
        self.compare(least).is_ge() && self.compare(most).is_le()
    }

    /// Compares it with a whole number, without rounding.
    #[doc(alias = "coord_cmp")]
    fn compare(self, whole: i64) -> std::cmp::Ordering {
        let square = |n: i64| i128::from(n) * i128::from(n) * i128::from(n.signum());
        let roots = square(self.1.into()) * i128::from(ROOT);
        // Their sum has the sign of the one further from 0.
        (square(i64::from(self.0) - whole) + roots).cmp(&0)
    }

    /// The number of pixels, if there are `unit` for a length of 1.
    pub(super) fn pixels(self, unit: i32) -> i32 {
        self.0 * unit + n_times_root_k(self.1 * unit, ROOT)
    }
}

/// Takes one of the items at random. Those with a larger weight are more likely.
///
/// `None` if there are no items.
#[doc(alias = "choose_mpp")]
#[doc(alias = "choose_poss")]
pub(super) fn choose<T: Copy>(
    items: &[T],
    weight: impl Fn(T) -> u32,
    rng: &mut RandomState,
) -> Option<T> {
    let (&last, others) = items.split_last()?;
    let mut value = rng.upto(items.iter().map(|&item| weight(item)).sum());
    for &item in others {
        if value < weight(item) {
            return Some(item);
        }
        value -= weight(item);
    }
    Some(last)
}

impl Grid {
    /// Puts the grid in the middle of a rectangle, by changing the bounds.
    pub(super) const fn centre_in(&mut self, width: i32, height: i32) {
        let Bounds {
            left,
            top,
            right,
            bottom,
        } = self.bounds;
        let left = left - (width - (right - left)) / 2;
        let top = top - (height - (bottom - top)) / 2;
        self.bounds = Bounds {
            left,
            top,
            right: left + width,
            bottom: top + height,
        };
    }
}
