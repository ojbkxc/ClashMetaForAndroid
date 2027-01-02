//! Pure Gregorian calendar helpers shared across in-repo crates.
#![allow(dead_code)]

pub(crate) const fn is_leap_year(year: u16) -> bool {
    year.is_multiple_of(4) && (!year.is_multiple_of(100) || year.is_multiple_of(400))
}

pub(crate) const fn month_days(year: u16, month: u8) -> Option<u8> {
    if year < 1 || year > 9999 {
        return None;
    }
    match month {
        1 | 3 | 5 | 7 | 8 | 10 | 12 => Some(31),
        4 | 6 | 9 | 11 => Some(30),
        2 => Some(if is_leap_year(year) { 29 } else { 28 }),
        _ => None,
    }
}

pub(crate) const fn prev_month(year: u16, month: u8) -> Option<(u16, u8)> {
    if month == 1 {
        match year.checked_sub(1) {
            Some(prev_year) => Some((prev_year, 12)),
            None => None,
        }
    } else if month >= 2 && month <= 12 {
        Some((year, month - 1))
    } else {
        None
    }
}
