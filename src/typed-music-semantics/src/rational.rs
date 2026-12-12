//! Exact fractions, for note lengths and positions in whole notes.

use std::cmp::Ordering;
use std::fmt;
use std::ops::{Add, Div, Mul, Sub};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Rational {
    numerator: i64,
    /// Always positive.
    denominator: i64,
}

fn gcd(mut a: i64, mut b: i64) -> i64 {
    a = a.abs();
    b = b.abs();
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a.max(1)
}

impl Rational {
    pub const ZERO: Rational = Rational {
        numerator: 0,
        denominator: 1,
    };

    /// `numerator / denominator`, reduced. A zero denominator gives zero.
    pub fn new(numerator: i64, denominator: i64) -> Rational {
        if denominator == 0 {
            return Rational::ZERO;
        }
        let sign = if denominator < 0 { -1 } else { 1 };
        let divisor = gcd(numerator, denominator);
        Rational {
            numerator: sign * numerator / divisor,
            denominator: sign * denominator / divisor,
        }
    }

    pub fn integer(value: i64) -> Rational {
        Rational::new(value, 1)
    }

    pub fn numerator(self) -> i64 {
        self.numerator
    }

    pub fn denominator(self) -> i64 {
        self.denominator
    }

    pub fn is_zero(self) -> bool {
        self.numerator == 0
    }

    pub fn is_positive(self) -> bool {
        self.numerator > 0
    }

    pub fn is_negative(self) -> bool {
        self.numerator < 0
    }

    pub fn is_integer(self) -> bool {
        self.denominator == 1
    }

    /// The largest integer not above it.
    pub fn floor(self) -> i64 {
        self.numerator.div_euclid(self.denominator)
    }

    pub fn to_f64(self) -> f64 {
        self.numerator as f64 / self.denominator as f64
    }

    /// `numerator / denominator` computed wide and reduced; `None` when the result does
    /// not fit, or the denominator is zero.
    fn checked_from_wide(numerator: i128, denominator: i128) -> Option<Rational> {
        if denominator == 0 {
            return None;
        }
        let mut a = numerator.abs();
        let mut b = denominator.abs();
        while b != 0 {
            (a, b) = (b, a % b);
        }
        let divisor = a.max(1);
        let sign = if denominator < 0 { -1 } else { 1 };
        Some(Rational {
            numerator: i64::try_from(sign * numerator / divisor).ok()?,
            denominator: i64::try_from(sign * denominator / divisor).ok()?,
        })
    }

    pub fn checked_add(self, other: Rational) -> Option<Rational> {
        Self::checked_from_wide(
            self.numerator as i128 * other.denominator as i128
                + other.numerator as i128 * self.denominator as i128,
            self.denominator as i128 * other.denominator as i128,
        )
    }

    pub fn checked_sub(self, other: Rational) -> Option<Rational> {
        self.checked_add(Rational {
            numerator: other.numerator.checked_neg()?,
            denominator: other.denominator,
        })
    }

    pub fn checked_mul(self, other: Rational) -> Option<Rational> {
        Self::checked_from_wide(
            self.numerator as i128 * other.numerator as i128,
            self.denominator as i128 * other.denominator as i128,
        )
    }

    /// `None` for a zero divisor, too.
    pub fn checked_div(self, other: Rational) -> Option<Rational> {
        Self::checked_from_wide(
            self.numerator as i128 * other.denominator as i128,
            self.denominator as i128 * other.numerator as i128,
        )
    }
}

impl Add for Rational {
    type Output = Rational;
    fn add(self, other: Rational) -> Rational {
        Rational::new(
            self.numerator
                .saturating_mul(other.denominator)
                .saturating_add(other.numerator.saturating_mul(self.denominator)),
            self.denominator.saturating_mul(other.denominator),
        )
    }
}

impl Sub for Rational {
    type Output = Rational;
    fn sub(self, other: Rational) -> Rational {
        self + Rational::new(-other.numerator, other.denominator)
    }
}

impl Mul for Rational {
    type Output = Rational;
    fn mul(self, other: Rational) -> Rational {
        Rational::new(
            self.numerator.saturating_mul(other.numerator),
            self.denominator.saturating_mul(other.denominator),
        )
    }
}

impl Div for Rational {
    type Output = Rational;
    fn div(self, other: Rational) -> Rational {
        Rational::new(
            self.numerator.saturating_mul(other.denominator),
            self.denominator.saturating_mul(other.numerator),
        )
    }
}

impl PartialOrd for Rational {
    fn partial_cmp(&self, other: &Rational) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for Rational {
    fn cmp(&self, other: &Rational) -> Ordering {
        (self.numerator as i128 * other.denominator as i128)
            .cmp(&(other.numerator as i128 * self.denominator as i128))
    }
}

impl fmt::Display for Rational {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.denominator == 1 {
            write!(f, "{}", self.numerator)
        } else {
            write!(f, "{}/{}", self.numerator, self.denominator)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arithmetic_stays_reduced() {
        let quarter = Rational::new(1, 4);
        assert_eq!(quarter + quarter, Rational::new(1, 2));
        assert_eq!(Rational::new(3, 4) - quarter, Rational::new(2, 4));
        assert_eq!(quarter * Rational::new(2, 3), Rational::new(1, 6));
        assert_eq!(Rational::new(1, 2) / quarter, Rational::integer(2));
        assert!(quarter < Rational::new(1, 3));
        assert_eq!(Rational::new(6, 8).to_string(), "3/4");
    }
}
