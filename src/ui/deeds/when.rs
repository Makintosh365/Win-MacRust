//! When something is to happen, in the words people use: "через 15 минут", "in half an hour", "завтра в 9", "6:30 pm".

use crate::ui::{is_russian, t};

const MINUTE: u32 = 60;
const HOUR: u32 = 60 * MINUTE;
const DAY: u32 = 24 * HOUR;
/// Orchard only remembers it while it runs: nobody plans further ahead with that.
const MOST: u32 = 7 * DAY;
/// "Tomorrow" alone means the morning.
const MORNING: u32 = 9 * HOUR;

/// The words of a text, with numbers apart from the letters behind them: "10мин" has two.
fn words(text: &str) -> Vec<String> {
    let mut all: Vec<String> = Vec::new();
    let mut before = ' ';
    for c in crate::ui::find::fold(text).chars() {
        let digit = |c: char| c.is_ascii_digit();
        // A point or a colon belongs to a number only between two digits.
        let joins = digit(c) && (digit(before) || matches!(before, ':' | '.' | ',') && all.last().is_some_and(|w| w.starts_with(digit)));
        let letter = c.is_alphabetic() && before.is_alphabetic();
        let mark = matches!(c, ':' | '.' | ',') && digit(before);
        match all.last_mut() {
            Some(w) if joins || letter || mark => w.push(c),
            _ if c.is_alphanumeric() => all.push(c.into()),
            _ => {}
        }
        before = c;
    }
    for w in &mut all {
        let end = w.trim_end_matches([':', '.', ',']).len();
        w.truncate(end);
    }
    all
}

/// The seconds in one of what a word stands for.
fn unit(word: &str) -> Option<u32> {
    let all: [(&[&str], &[&str], u32); 5] = [
        (&["сек"], &["s", "sec", "secs", "second", "seconds", "с"], 1),
        (&["мин"], &["m", "min", "mins", "minute", "minutes", "м"], MINUTE),
        (&["час"], &["h", "hr", "hrs", "hour", "hours", "ч"], HOUR),
        (&["дня", "дней"], &["d", "day", "days", "день", "дн"], DAY),
        (&["недел"], &["w", "week", "weeks"], 7 * DAY),
    ];
    all.iter().find(|(begins, whole, _)| whole.contains(&word) || begins.iter().any(|b| word.starts_with(b))).map(|u| u.2)
}

fn number(word: &str) -> Option<f32> {
    let named: [(&[&str], f32); 14] = [
        (&["один", "одну", "одна", "one", "a", "an"], 1.0),
        (&["полтора", "полторы"], 1.5),
        (&["два", "две", "two"], 2.0),
        (&["три", "three"], 3.0),
        (&["четыре", "four"], 4.0),
        (&["пять", "five"], 5.0),
        (&["шесть", "six"], 6.0),
        (&["семь", "seven"], 7.0),
        (&["восемь", "eight"], 8.0),
        (&["девять", "nine"], 9.0),
        (&["десять", "ten"], 10.0),
        (&["пятнадцать", "fifteen"], 15.0),
        (&["двадцать", "twenty"], 20.0),
        (&["тридцать", "thirty"], 30.0),
    ];
    named.iter().find(|n| n.0.contains(&word)).map(|n| n.1).or_else(|| word.replace(',', ".").parse().ok())
}

/// How long something is to take, in seconds. A number alone means minutes.
pub fn span(text: &str) -> Option<u32> {
    span_of(&words(text))
}

fn span_of(words: &[String]) -> Option<u32> {
    let mut all = 0.0;
    let mut count: Option<f32> = None;
    for w in words {
        let w = w.as_str();
        if matches!(w, "и" | "and" | "of") {
            continue;
        }
        // "полчаса", "half an hour"
        if matches!(w, "half" | "пол") {
            count = Some(0.5);
        } else if let Some(u) = w.strip_prefix("пол").and_then(unit) {
            (all, count) = (all + 0.5 * u as f32, None);
        } else if let Some(u) = unit(w).filter(|_| w != "a") {
            all += count.take().unwrap_or(1.0) * u as f32;
        } else if count == Some(0.5) && matches!(w, "a" | "an") {
        } else if count.is_none() {
            count = Some(number(w)?);
        } else {
            return None;
        }
    }
    all += count.filter(|_| all == 0.0).map_or(0.0, |n| n * MINUTE as f32);
    // Something left over after "2 hours 15" are minutes, too.
    if let Some(n) = count.filter(|_| all > 0.0 && words.len() > 1) {
        all += n * MINUTE as f32;
    }
    (1.0..=MOST as f32).contains(&all).then_some(all.round() as u32)
}

/// How many seconds there are until then; `now` are those since midnight.
pub fn parse(text: &str, now: u32) -> Option<u32> {
    let all = words(text);
    let rest = all.as_slice();
    if let [first, rest @ ..] = rest
        && matches!(first.as_str(), "через" | "in" | "after")
    {
        return if rest.is_empty() { None } else { span_of(rest) };
    }
    let (day, rest) = match rest {
        [d, rest @ ..] if matches!(d.as_str(), "сегодня" | "today") => (Some(0), rest),
        [d, rest @ ..] if matches!(d.as_str(), "завтра" | "tomorrow") => (Some(1), rest),
        [d, rest @ ..] if matches!(d.as_str(), "послезавтра") => (Some(2), rest),
        _ => (None, rest),
    };
    let (said, rest) = match rest {
        [at, rest @ ..] if matches!(at.as_str(), "в" | "at" | "к") => (true, rest),
        _ => (false, rest),
    };
    if rest.is_empty() {
        return day.filter(|d| *d > 0 && !said).map(|d| d * DAY + MORNING - now);
    }
    if let Some(at) = clock(rest, said || day.is_some()) {
        return match day {
            Some(d) => (d * DAY + at).checked_sub(now).filter(|s| *s > 0),
            // A time that is over today is meant for tomorrow.
            None => Some(if at > now { at - now } else { DAY + at - now }),
        };
    }
    // "10 минут" without the "через" is clear enough.
    if day.is_none() && !said { span_of(rest) } else { None }
}

/// A time of the day in seconds since midnight. A number alone is one only where a time is expected.
fn clock(words: &[String], expected: bool) -> Option<u32> {
    let (first, half) = words.split_first()?;
    if half.is_empty() {
        match first.as_str() {
            "полдень" | "noon" => return Some(12 * HOUR),
            "полночь" | "midnight" => return Some(DAY),
            _ => {}
        }
    }
    let mut part = first.split([':', '.']).map(|p| p.parse::<u32>().ok());
    let (hour, minute) = (part.next()??, part.next());
    let minute = match minute {
        Some(m) => Some(m?),
        None => None,
    };
    if part.next().is_some() || minute.is_some() && first.split([':', '.']).nth(1)?.len() != 2 {
        return None;
    }
    let half: Vec<&str> = half.iter().map(String::as_str).filter(|w| !w.starts_with("час")).collect();
    let hour = match half.as_slice() {
        [] if minute.is_some() || expected => hour,
        ["утра"] | ["am"] | ["a", "m"] if hour <= 12 => hour % 12,
        ["дня"] | ["вечера"] | ["pm"] | ["p", "m"] if hour <= 12 => hour % 12 + 12,
        ["ночи"] if hour <= 12 => if (9..12).contains(&hour) { hour + 12 } else { hour % 12 },
        _ => return None,
    };
    let minute = minute.unwrap_or(0);
    (hour < 24 && minute < 60).then_some(hour * HOUR + minute * MINUTE)
}

/// A number with the right form of a word behind it: 1 минуту, 2 минуты, 5 минут.
pub fn counted(n: u32, forms: [&str; 3]) -> String {
    let form = match (n % 10, n % 100) {
        (_, 11..=14) => 2,
        (1, _) => 0,
        (2..=4, _) => 1,
        _ => 2,
    };
    format!("{n} {}", if is_russian() { forms[form] } else { forms[(n != 1) as usize] })
}

/// How a time of the day is written in this language.
fn hands(at: u32) -> String {
    let (h, m) = (at / HOUR % 24, at / MINUTE % 60);
    if is_russian() { format!("{h}:{m:02}") } else { format!("{}:{m:02} {}", (h + 11) % 12 + 1, if h < 12 { "AM" } else { "PM" }) }
}

/// The moment that is so many seconds away, in words that go on from "it will go off".
pub fn say(wait: u32, now: u32) -> String {
    if wait < 2 * MINUTE {
        return format!("{} {}", t("через", "in"), counted(wait, if is_russian() { ["секунду", "секунды", "секунд"] } else { ["second", "seconds", ""] }));
    }
    let then = now + wait;
    let at = format!("{} {}", t("в", "at"), hands(then % DAY));
    match then / DAY {
        0 => at,
        1 => format!("{} {at}", t("завтра", "tomorrow")),
        n => format!("{} {} {at}", t("через", "in"), counted(n, if is_russian() { ["день", "дня", "дней"] } else { ["day", "days", ""] })),
    }
}

/// What is suggested while nothing or only the beginning of it is written.
pub fn ideas(moment: bool) -> &'static [&'static str] {
    match (moment, is_russian()) {
        (true, true) => &["через 5 минут", "через 15 минут", "через полчаса", "через час", "завтра в 9:00"],
        (true, false) => &["in 5 minutes", "in 15 minutes", "in half an hour", "in an hour", "tomorrow at 9:00 AM"],
        (false, true) => &["1 минуту", "5 минут", "10 минут", "полчаса", "час"],
        (false, false) => &["1 minute", "5 minutes", "10 minutes", "half an hour", "an hour"],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NOON: u32 = 12 * HOUR;

    #[test]
    fn a_span_is_read_in_both_languages() {
        for (text, minutes) in [
            ("10 минут", 10.0), ("10мин", 10.0), ("5", 5.0), ("час", 60.0), ("полчаса", 30.0), ("полтора часа", 90.0), ("2 часа 15 минут", 135.0), ("2 часа и 15", 135.0), ("1,5 часа", 90.0),
            ("45 секунд", 0.75), ("полминуты", 0.5), ("одну минуту", 1.0), ("две недели", -1.0), ("half an hour", 30.0), ("an hour", 60.0), ("90s", 1.5), ("1h 30m", 90.0), ("2 days", 2880.0),
        ] {
            assert_eq!(span(text), (minutes > 0.0).then_some((minutes * 60.0) as u32), "{text}");
        }
        for text in ["", "0", "скоро", "10 яблок", "5 5 5", "минут десять штук", "1:30"] {
            assert_eq!(span(text), None, "{text}");
        }
    }

    #[test]
    fn a_moment_is_read_as_people_write_it() {
        for (text, minutes) in [
            ("через 15 минут", 15), ("через час", 60), ("in half an hour", 30), ("in 5 min", 5), ("10 минут", 10), ("в 18:30", 390), ("18:30", 390), ("18.30", 390), ("в 18", 360), ("6 pm", 360),
            ("at 6:15 p.m.", 375), ("7 вечера", 420), ("в 7 часов вечера", 420), ("9:00", 1260), ("завтра в 9", 1260), ("завтра", 1260), ("tomorrow at 9:00 AM", 1260), ("завтра в 12:00", 1440), ("сегодня в 13:00", 60),
            ("послезавтра в 9:00", 2700), ("полночь", 720), ("в 2 ночи", 840), ("11 ночи", 660),
        ] {
            assert_eq!(parse(text, NOON), Some(minutes * 60), "{text}");
        }
        for text in ["", "через", "в", "сегодня", "сегодня в 9:00", "25:00", "18:75", "18:3", "в 13 вечера", "завтра в", "когда-нибудь", "через 3 года", "1:2:3"] {
            assert_eq!(parse(text, NOON), None, "{text}");
        }
    }

    #[test]
    fn every_idea_is_understood() {
        for moment in [true, false] {
            for idea in ideas(moment) {
                assert!(if moment { parse(idea, NOON) } else { span(idea) }.is_some(), "{idea}");
            }
        }
        // The ones in the other language, without changing it for the other tests.
        for (idea, moment) in [("tomorrow at 9:00 AM", true), ("in half an hour", true), ("10 minutes", false), ("an hour", false)] {
            assert!(if moment { parse(idea, NOON) } else { span(idea) }.is_some(), "{idea}");
        }
    }

    #[test]
    fn what_is_said_is_when_it_happens() {
        assert_eq!(say(30, NOON), "через 30 секунд");
        assert_eq!(say(101, NOON), "через 101 секунду");
        assert_eq!(say(15 * 60, NOON), "в 12:15");
        assert_eq!(say(21 * HOUR, NOON), "завтра в 9:00");
        assert_eq!(say(2 * DAY + 60, NOON), "через 2 дня в 12:01");
        assert_eq!([1, 3, 11, 22, 25].map(|n| counted(n, ["файл", "файла", "файлов"])), ["1 файл", "3 файла", "11 файлов", "22 файла", "25 файлов"]);
    }
}
