// SPDX-License-Identifier: MIT OR Apache-2.0
// Copyright (c) 2026 Didier Gaudin
//! Dates as the programs write them. `03/04/1980` is April or March as the computer that wrote it
//! was set: the file's other dates say which, or its columns' language; never a guess.

/// What comes first in a date with its year last.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Order {
    DayFirst,
    MonthFirst,
}

/// What is known of a file's dates before one is read.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Dates {
    /// How the file writes a date that can be read two ways.
    pub(super) order: Option<Order>,
    /// The day it is (year, month, day): a year of two digits is the last one that isn't to come.
    pub(super) today: Option<(u32, u32, u32)>,
}

/// What a file's dates say of their order: `25/12/2001` the day first, `12/25/2001` the month.
#[derive(Default)]
pub(super) struct Said {
    day_first: bool,
    month_first: bool,
}

impl Said {
    /// Take in a date; false once the file contradicts itself: there's no more to learn.
    pub(super) fn by(&mut self, value: &str) -> bool {
        if let Some((first, second, year)) = year_last(date_alone(value)) {
            self.day_first |= first > 12 && second <= 12 && day(Some(year), second, first).is_some();
            self.month_first |= second > 12 && first <= 12 && day(Some(year), first, second).is_some();
        } else if let Some((first, second, year)) = short_year(date_alone(value)) {
            // (`25/12/03` may have the year first; `25/12/80` can't.)
            self.day_first |= first > 12 && second <= 12 && year > 31 && day(None, second, first).is_some();
            self.month_first |= second > 12 && first <= 12 && day(None, first, second).is_some();
        }
        !(self.day_first && self.month_first)
    }

    /// The file's order. Nothing said, columns in French mean a computer that has the day first;
    /// both said, nothing is known.
    pub(super) fn order(&self, french: bool) -> Option<Order> {
        match (self.day_first, self.month_first) {
            (true, false) => Some(Order::DayFirst),
            (false, true) => Some(Order::MonthFirst),
            (false, false) if french => Some(Order::DayFirst),
            _ => None,
        }
    }
}

fn number(value: &str) -> Option<u32> {
    if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) { None } else { value.parse().ok() }
}

fn day(year: Option<u32>, month: u32, day: u32) -> Option<String> {
    if !(1..=12).contains(&month) || day == 0 {
        return None;
    }
    let leap_year = year.unwrap_or(2000);
    let leap = leap_year.is_multiple_of(4) && (!leap_year.is_multiple_of(100) || leap_year.is_multiple_of(400));
    let days = match month {
        2 if leap => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    };
    if day > days || year.is_some_and(|y| !(1..=9999).contains(&y)) {
        return None;
    }
    // Exchange's placeholder year means that only the day and month were entered.
    let year = year.filter(|y| *y != 1604);
    Some(match year {
        Some(year) => format!("{year:04}-{month:02}-{day:02}"),
        None => format!("--{month:02}-{day:02}"),
    })
}

/// A value without the time that may follow (`1980-04-03T00:00:00`).
fn date_alone(value: &str) -> &str {
    let value = value.trim();
    value.split('T').next().unwrap_or(value)
}

/// The three numbers of a date whose year is last, in four digits.
fn year_last(date: &str) -> Option<(u32, u32, u32)> {
    let mut parts = date.split(['-', '/', '.']);
    let (first, second, year) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || year.len() != 4 {
        return None;
    }
    Some((number(first)?, number(second)?, number(year)?))
}

/// The three numbers of a date whose year is last, in two digits, as Outlook writes it.
fn short_year(date: &str) -> Option<(u32, u32, u32)> {
    let mut parts = date.split(['-', '/', '.']);
    let (first, second, year) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || year.len() != 2 || first.len() > 2 || second.len() > 2 {
        return None;
    }
    Some((number(first)?, number(second)?, number(year)?))
}

impl Dates {
    /// [`read`], and a date whose year has two digits when its order and today's are known.
    pub(super) fn read(self, value: &str) -> Option<String> {
        let Some((first, second, short)) = short_year(date_alone(value)) else { return read(value, self.order) };
        let (month, of_month) = match self.order? {
            Order::DayFirst => (second, first),
            Order::MonthFirst => (first, second),
        };
        let today = self.today?;
        let recent = today.0.checked_div(100)?.checked_mul(100)?.checked_add(short)?;
        let year = if (recent, month, of_month) > today { recent.checked_sub(100)? } else { recent };
        day(Some(year), month, of_month)
    }
}

/// A date as a card has it (`1980-04-03`, or `--04-03` without its year), when it can be read one
/// way only, or `order` says which.
fn read(value: &str, order: Option<Order>) -> Option<String> {
    let date = date_alone(value);
    if let Some(rest) = date.strip_prefix("--") {
        if rest.len() == 4 && rest.bytes().all(|b| b.is_ascii_digit()) {
            return day(None, number(rest.get(..2)?)?, number(rest.get(2..4)?)?);
        }
        let mut parts = rest.split('-');
        let (month, of_month) = (number(parts.next()?)?, number(parts.next()?)?);
        return parts.next().is_none().then(|| day(None, month, of_month)).flatten();
    }
    if date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) {
        return day(Some(number(date.get(..4)?)?), number(date.get(4..6)?)?, number(date.get(6..8)?)?);
    }
    if let Some((first, second, year)) = year_last(date) {
        let day_first = match order {
            _ if first > 12 => true,
            _ if second > 12 || first == second => false,
            Some(order) => order == Order::DayFirst,
            None => return None,
        };
        return if day_first { day(Some(year), second, first) } else { day(Some(year), first, second) };
    }
    let mut parts = date.split(['-', '/', '.']);
    let (year, month, of_month) = (parts.next()?, parts.next()?, parts.next()?);
    if parts.next().is_some() || year.len() != 4 {
        return None;
    }
    day(Some(number(year)?), number(month)?, number(of_month)?)
}
