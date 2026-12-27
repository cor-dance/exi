// src/value/number.rs
//
// Decimal and floating point values
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

/// A decimal number: `integral.fraction`, where the fraction has
/// `fraction_digits` digits including its leading zeros. 3.05 is
/// `integral 3, fraction 5, fraction_digits 2`.
///
/// `fraction` must be below `10^fraction_digits`, and `fraction_digits`
/// at most 19.
///
/// ```
/// use exi::Decimal;
/// assert_eq!(Decimal::from_scaled(2153, 2), Decimal::new(false, 21, 53, 2));
/// assert_eq!(Decimal::from_scaled(-5, 1), Decimal::new(true, 0, 5, 1));
/// assert_eq!(Decimal::from_scaled(7, 0), Decimal::new(false, 7, 0, 0));
/// assert_eq!(Decimal::from_scaled(i64::MIN, 0), Decimal::new(true, 9_223_372_036_854_775_808, 0, 0));
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Decimal {
    pub negative: bool,
    pub integral: u64,
    pub fraction: u64,
    pub fraction_digits: u8,
}

impl Decimal {
    /// Creates a decimal from its sign, integral part and fractional
    /// digits.
    ///
    /// ```
    /// use exi::Decimal;
    /// assert_eq!(Decimal::new(false, 3, 5, 2).fraction_digits, 2);
    /// ```
    pub const fn new(
        negative: bool,
        integral: u64,
        fraction: u64,
        fraction_digits: u8,
    ) -> Self {
        Decimal { negative, integral, fraction, fraction_digits }
    }
    /// `value / 10^fraction_digits`: a scaled integer, as sensors
    /// report readings.
    ///
    /// ```
    /// use exi::Decimal;
    /// assert_eq!(Decimal::from_scaled(-305, 2), Decimal::new(true, 3, 5, 2));
    /// assert_eq!(Decimal::from_scaled(7, 20), Decimal::new(false, 0, 7, 20));
    /// ```
    pub const fn from_scaled(value: i64, fraction_digits: u8) -> Self {
        let negative = value < 0;
        let magnitude = value.unsigned_abs();
        // 10^20 is beyond every u64, so nothing is left of the point.
        let (integral, fraction) =
            match 10u64.checked_pow(fraction_digits as u32) {
                Some(scale) => (magnitude / scale, magnitude % scale),
                None => (0, magnitude),
            };
        Decimal { negative, integral, fraction, fraction_digits }
    }
}

/// A float in EXI's form: `mantissa × 10^exponent`, base 10, not IEEE
/// 754.
///
/// Ranges: the mantissa is any `i64`; the exponent is `−(2^14 − 1) ..=
/// 2^14 − 1`. The exponent `−2^14` (`−16384`) marks the special values:
/// mantissa 1 is positive infinity, −1 negative infinity, anything else
/// NaN. Values written with an exponent outside the
/// range are `ErrorKind::Value`.
///
/// ```
/// use exi::Float;
/// assert!(Float::NAN.is_nan() && !Float::NAN.is_infinite());
/// assert!(Float::INFINITY.is_infinite() && Float::NEG_INFINITY.is_infinite());
/// assert!(Float { mantissa: 7, exponent: -16384 }.is_nan());    // any other mantissa: NaN
/// assert!(!Float { mantissa: 1, exponent: 16383 }.is_infinite()); // largest finite exponent
/// assert!(Float { mantissa: 0, exponent: 0 }.is_finite());
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct Float {
    pub mantissa: i64,
    pub exponent: i16,
}

impl Float {
    pub const SPECIAL_EXPONENT: i16 = -16384;
    pub const MAX_EXPONENT: i16 = 16383;
    pub const MIN_EXPONENT: i16 = -16383;
    pub const INFINITY: Float = Float { mantissa: 1, exponent: -16384 };
    pub const NEG_INFINITY: Float = Float { mantissa: -1, exponent: -16384 };
    pub const NAN: Float = Float { mantissa: 0, exponent: -16384 };

    /// Tests whether the value is NaN.
    ///
    /// ```
    /// use exi::Float;
    /// assert!(Float::NAN.is_nan());
    /// ```
    pub const fn is_nan(self) -> bool {
        self.exponent == Self::SPECIAL_EXPONENT
            && self.mantissa != 1
            && self.mantissa != -1
    }
    /// Tests whether the value is positive or negative infinity.
    ///
    /// ```
    /// use exi::Float;
    /// assert!(Float::NEG_INFINITY.is_infinite());
    /// ```
    pub const fn is_infinite(self) -> bool {
        self.exponent == Self::SPECIAL_EXPONENT
            && (self.mantissa == 1 || self.mantissa == -1)
    }
    /// Tests whether the value is finite.
    ///
    /// ```
    /// use exi::Float;
    /// assert!(Float { mantissa: 12, exponent: -1 }.is_finite());
    /// ```
    pub const fn is_finite(self) -> bool {
        self.exponent != Self::SPECIAL_EXPONENT
    }
}
