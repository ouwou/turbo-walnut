//! A month, as it opens over the clock.

use windows::Win32::Globalization::{GetLocaleInfoEx, LOCALE_IFIRSTDAYOFWEEK, LOCALE_RETURN_NUMBER};
use windows::Win32::System::SystemInformation::GetLocalTime;

use crate::flyout::Act;
use crate::skin::{Align, Element, Fill, Kind};

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
/// From Monday, as Windows counts them here.
const DAYS: [&str; 7] = ["Mo", "Tu", "We", "Th", "Fr", "Sa", "Su"];
const TOP: f32 = 32.0;
const NAMES: f32 = 22.0;
const DAY: f32 = 30.0;
const ROWS: usize = 6;
pub const HIGH: f32 = TOP + NAMES + DAY * ROWS as f32 + 6.0;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Date {
    pub year: i32,
    /// From 1.
    pub month: i32,
    pub day: i32,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Month {
    pub year: i32,
    pub month: i32,
    today: Date,
    /// The day weeks start with, 0 for Monday.
    first: i32,
}

/// Days since the first of March of the year 0, which puts leap days at the end of a year.
fn days(d: Date) -> i32 {
    let (y, m) = if d.month > 2 { (d.year, d.month - 3) } else { (d.year - 1, d.month + 9) };
    y * 365 + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + (m * 153 + 2) / 5 + d.day - 1
}

/// 0 for Monday.
fn weekday(d: Date) -> i32 {
    (days(d) + 2).rem_euclid(7)
}

fn length(year: i32, month: i32) -> i32 {
    let (y, m) = shifted(year, month, 1);
    days(Date { year: y, month: m, day: 1 }) - days(Date { year, month, day: 1 })
}

fn shifted(year: i32, month: i32, by: i32) -> (i32, i32) {
    let at = (year * 12 + month - 1 + by).clamp(1600 * 12, 9999 * 12);
    (at.div_euclid(12), at.rem_euclid(12) + 1)
}

pub fn today() -> Date {
    let t = unsafe { GetLocalTime() };
    Date { year: t.wYear as i32, month: t.wMonth as i32, day: t.wDay as i32 }
}

fn first_day() -> i32 {
    let mut out = [0u16; 2];
    // A number is written over the text.
    unsafe { GetLocaleInfoEx(None, LOCALE_IFIRSTDAYOFWEEK | LOCALE_RETURN_NUMBER, Some(&mut out)) };
    (out[0] as i32).clamp(0, 6)
}

impl Month {
    /// The one that is `by` months from now.
    pub fn from_now(by: i32) -> Self {
        Self::from(today(), by, first_day())
    }

    fn from(today: Date, by: i32, first: i32) -> Self {
        let (year, month) = shifted(today.year, today.month, by);
        Self { year, month, today, first }
    }

    /// Always as many rows, so that nothing moves from one month to the next. A day of another
    /// month is below 1 or above its length.
    fn cells(&self) -> impl Iterator<Item = (usize, i32)> {
        let before = (weekday(Date { year: self.year, month: self.month, day: 1 }) - self.first).rem_euclid(7);
        (0..ROWS * 7).map(move |i| (i, i as i32 - before + 1))
    }

    /// Back, the name in between, and on.
    fn buttons([x, y, w, _]: [f32; 4]) -> [([f32; 4], Act); 3] {
        [
            ([x, y, TOP, TOP - 4.0], Act::Month(-1)),
            ([x + TOP, y, w - TOP * 2.0, TOP - 4.0], Act::ThisMonth),
            ([x + w - TOP, y, TOP, TOP - 4.0], Act::Month(1)),
        ]
    }

    pub fn act_at(rect: [f32; 4], x: f32, y: f32) -> Option<Act> {
        let on = |[l, t, w, h]: [f32; 4]| x >= l && x < l + w && y >= t && y < t + h;
        Self::buttons(rect).into_iter().find(|b| on(b.0)).map(|b| b.1)
    }

    /// `plain` has the look of a text, and `style` that of what is marked.
    pub fn elements(&self, style: &Element, plain: &Element, rect: [f32; 4]) -> Vec<Element> {
        let text = |rect, text: String, opacity| Element {
            kind: Kind::Text,
            rect,
            text,
            opacity,
            align: Align::Center,
            ..plain.clone()
        };
        let mut out = Vec::new();
        for (rect, act) in Self::buttons(rect) {
            let symbol = match act {
                Act::Month(by) if by < 0 => "\u{E76B}",
                Act::Month(_) => "\u{E76C}",
                _ => "",
            };
            let button = Element {
                kind: Kind::Button,
                hover: style.hover.clone(),
                radius: style.radius.min(6.0),
                ..text(rect, symbol.into(), 1.0)
            };
            out.push(if symbol.is_empty() {
                let text = format!("{} {}", MONTHS[(self.month - 1) as usize % 12], self.year);
                Element { text, weight: 700, size: style.size * 1.12, ..button }
            } else {
                Element { font: Some("Segoe MDL2 Assets".into()), weight: 400, size: style.size * 0.9, ..button }
            });
        }
        let [x, y, w, _] = rect;
        let wide = w / 7.0;
        for i in 0..7 {
            let at = [x + i as f32 * wide, y + TOP, wide, NAMES];
            let name = DAYS[(i + self.first) as usize % 7];
            out.push(Element { size: style.size * 0.85, ..text(at, name.into(), 0.6) });
        }
        let before = shifted(self.year, self.month, -1);
        let (last, last_before) = (length(self.year, self.month), length(before.0, before.1));
        for (i, day) in self.cells() {
            let at = [x + (i % 7) as f32 * wide, y + TOP + NAMES + (i / 7) as f32 * DAY, wide, DAY];
            let (day, own) = match day {
                d if d < 1 => (d + last_before, false),
                d if d > last => (d - last, false),
                d => (d, true),
            };
            if own && (Date { year: self.year, month: self.month, day }) == self.today {
                // In the color of the text, with the number in that of what is behind it.
                let size = DAY - 3.0;
                let mark = [at[0] + (wide - size) / 2.0, at[1] + 1.5, size, size];
                let fill = plain.color.clone().map(Fill::One);
                let radius = if style.radius > 0.0 { size / 2.0 } else { 0.0 };
                out.push(Element { kind: Kind::Shape, rect: mark, fill, radius, ..plain.clone() });
                let color = match &style.fill {
                    Some(Fill::One(c)) => Some(c.clone()),
                    Some(Fill::Many(c)) => c.first().cloned(),
                    None => None,
                };
                out.push(Element { color, weight: 700, ..text(at, day.to_string(), 1.0) });
            } else {
                out.push(text(at, day.to_string(), if own { 1.0 } else { 0.35 }));
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_the_calendar() {
        let day = |year, month, day| weekday(Date { year, month, day });
        // Tuesday, Saturday, Thursday.
        assert_eq!((day(2026, 12, 22), day(2000, 1, 1), day(1970, 1, 1)), (1, 5, 3));
        assert_eq!((length(2024, 2), length(2026, 2), length(1900, 2), length(2000, 2)), (29, 28, 28, 29));
        assert_eq!((length(2026, 12), length(2026, 4)), (31, 30));
        assert_eq!((shifted(2026, 12, 1), shifted(2026, 1, -13)), ((2027, 1), (2024, 12)));
        for (i, by) in (-400..400).enumerate() {
            let m = Month::from(Date { year: 2026, month: 12, day: 22 }, by, i as i32 % 7);
            let all: Vec<i32> = m.cells().map(|c| c.1).collect();
            assert!(all.contains(&1) && all.contains(&length(m.year, m.month)) && all[0] > -6);
        }
    }

    #[test]
    fn everything_stays_inside() {
        let style = crate::skin::load(crate::skin::DEFAULT).unwrap().panel.unwrap().popup;
        let rect = [8.0, 8.0, 284.0, HIGH];
        for e in Month::from_now(0).elements(&style, &style, rect) {
            let [x, y, w, h] = e.rect;
            assert!(x >= 8.0 && x + w <= 292.1 && y >= 8.0 && y + h <= 8.0 + HIGH);
        }
        assert_eq!(Month::act_at(rect, 10.0, 10.0), Some(Act::Month(-1)));
        assert_eq!(Month::act_at(rect, 150.0, 10.0), Some(Act::ThisMonth));
        assert_eq!((Month::act_at(rect, 285.0, 10.0), Month::act_at(rect, 150.0, 100.0)), (Some(Act::Month(1)), None));
    }
}
