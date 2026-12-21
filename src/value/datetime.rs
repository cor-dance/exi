// src/value/datetime.rs
//
// Date and time values
// Copyright © 2026 Arc Riley
//
// This file is free software and available for distribution by
// the terms of the Apache 2.0 or MIT licenses. Code contrubutions
// are welcome only if this notice remains unchanged clearly
// communicating that changes are made under these same conditions.
//

/// The XML Schema date and time types EXI encodes as Date-Time.
///
/// ```
/// use exi::{DateTime, DateTimeKind, Value};
/// let d = DateTime {
///     kind: DateTimeKind::GYearMonth, year: 2026, month: 12,
///     day: 0, hour: 0, minute: 0, second: 0, fraction: None, tz_minutes: None,
/// };
/// let mut buf = [0; 32];
/// assert_eq!(Value::DateTime(d).write_lexical(&mut buf)?, "2026-12");
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum DateTimeKind {
    GYear,
    GYearMonth,
    Date,
    DateTime,
    GMonth,
    GMonthDay,
    GDay,
    Time,
}

/// A date, time or part of one. Fields the kind does not use are 0 and
/// ignored.
///
/// | Field | Range | Used by |
/// |---|---|---|
/// | `year` | any `i64` | `GYear`, `GYearMonth`, `Date`, `DateTime` |
/// | `month` | 1–12 | `GYearMonth`, `Date`, `DateTime`, `GMonth`, `GMonthDay` |
/// | `day` | 1–31 | `Date`, `DateTime`, `GMonthDay`, `GDay` |
/// | `hour`, `minute`, `second` | 0–24, 0–59, 0–59; hour 24 only with minute and second 0 | `DateTime`, `Time` |
/// | `fraction` | `(value, digits)`: the fraction of a second is `value / 10^digits`; `value < 10^digits`, digits 1–19 | `DateTime`, `Time` |
/// | `tz_minutes` | −840 to 840 (±14:00) | every kind |
///
/// ```
/// use exi::{DateTime, DateTimeKind, Value};
/// let d = DateTime {
///     kind: DateTimeKind::DateTime, year: 2026, month: 12, day: 21,
///     hour: 9, minute: 0, second: 0, fraction: Some((5, 1)), tz_minutes: Some(-450),
/// };
/// let mut buf = [0; 40];
/// assert_eq!(Value::DateTime(d).write_lexical(&mut buf)?, "2026-12-21T09:00:00.5-07:30");
/// # Ok::<(), exi::Error>(())
/// ```
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub struct DateTime {
    pub kind: DateTimeKind,
    pub year: i64,
    pub month: u8,
    pub day: u8,
    pub hour: u8,
    pub minute: u8,
    pub second: u8,
    pub fraction: Option<(u64, u8)>,
    pub tz_minutes: Option<i16>,
}
