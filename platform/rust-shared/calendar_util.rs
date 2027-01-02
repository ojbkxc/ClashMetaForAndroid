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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum CalendarPeriod {
    Today,
    ThisMonth,
    LastMonth,
}

pub(crate) type DateTuple = (u16, u8, u8);

pub(crate) const fn period_bounds(
    year: u16,
    month: u8,
    day: u8,
    period: CalendarPeriod,
) -> Option<(DateTuple, DateTuple)> {
    let Some(max_day) = month_days(year, month) else {
        return None;
    };
    if day == 0 || day > max_day {
        return None;
    }
    match period {
        CalendarPeriod::Today => Some(((year, month, day), (year, month, day))),
        CalendarPeriod::ThisMonth => Some(((year, month, 1), (year, month, day))),
        CalendarPeriod::LastMonth => {
            let Some((prev_y, prev_m)) = prev_month(year, month) else {
                return None;
            };
            let Some(last_day) = month_days(prev_y, prev_m) else {
                return None;
            };
            Some(((prev_y, prev_m, 1), (prev_y, prev_m, last_day)))
        }
    }
}
