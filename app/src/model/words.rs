//! The app's words for numbers, lists, levels, days and times, and the plain-text helpers
//! for a Markdown heading and a link.

use chrono::{DateTime, Local, NaiveDate};

use crate::views::Time;

/// "Exam and a quick check", "Quick check".
pub(super) fn examined_title(gates: usize, teach: usize, reviews: usize) -> String {
    examined_counts_title(0, gates, teach, 0, reviews)
}

/// Formats counts of graded/examined kinds into one plain heading without review counts.
pub(super) fn examined_counts_title(
    capstones: usize,
    exams: usize,
    teach: usize,
    part_confirms: usize,
    reviews: usize,
) -> String {
    if capstones == 0 && exams == 0 && teach == 0 && part_confirms > 0 && reviews == 0 {
        return "Confirming the part".to_string();
    }
    if capstones == 0 && exams == 0 && teach == 0 && part_confirms == 0 && reviews > 0 {
        return "Quick check".to_string();
    }
    let mut parts = Vec::new();
    for (count, one, many) in [
        (
            capstones,
            "a part project walkthrough",
            "part project walkthroughs",
        ),
        (exams, "an exam", "exams"),
        (teach, "a teach-back", "teach-backs"),
    ] {
        match count {
            0 => {}
            1 => parts.push(one.to_string()),
            n => parts.push(format!("{} {many}", number(n))),
        }
    }
    if part_confirms > 0 {
        parts.push("confirming a part".to_string());
    }
    if reviews > 0 {
        parts.push("a quick check".to_string());
    }
    capitalise(&join_and(&parts))
}

/// "two" for 2, up to ten, then digits.
pub(super) fn number(n: usize) -> String {
    const WORDS: [&str; 11] = [
        "no", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine", "ten",
    ];
    WORDS
        .get(n)
        .map(|w| w.to_string())
        .unwrap_or_else(|| n.to_string())
}

/// "a, b and c".
pub(super) fn join_and(parts: &[String]) -> String {
    match parts {
        [] => String::new(),
        [one] => one.clone(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

/// "an exam and two reviews" reads "Exam and two reviews" at the head of a step.
pub(super) fn capitalise(text: &str) -> String {
    let text = text
        .strip_prefix("an ")
        .or_else(|| text.strip_prefix("a "))
        .unwrap_or(text);
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// "An exam opens" from "an exam opens": the first letter capitalised, the article kept.
pub fn capitalise_keep_article(text: &str) -> String {
    let mut chars = text.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

/// A lesson's state in the learner's words.
pub fn level_words(level: u8) -> &'static str {
    match level {
        0 => "not started",
        1 | 2 => "in progress",
        3 => "worked through",
        4 => "confirmed",
        _ => "can teach it",
    }
}

/// "1 message" or "4 messages".
pub fn message_count(count: usize) -> String {
    match count {
        1 => "1 message".to_string(),
        n => format!("{n} messages"),
    }
}

/// "Today", "Yesterday · Monday 23 November", or "Sunday 22 November".
pub fn date_heading(day: NaiveDate, today: NaiveDate) -> String {
    if day == today {
        "Today".to_string()
    } else if today.pred_opt() == Some(day) {
        format!("Yesterday · {}", day.format("%A %-d %B"))
    } else {
        day.format("%A %-d %B").to_string()
    }
}

/// "today", or "Sun 13 Dec".
pub(super) fn on_day(date: NaiveDate, now: DateTime<Local>) -> String {
    if date <= now.date_naive() {
        "today".to_string()
    } else {
        date.format("%a %-d %b").to_string()
    }
}

/// "today at 14:13", "yesterday at 14:13", "on Sun 22 Nov".
pub(super) fn when_words(at: Time, now: DateTime<Local>) -> String {
    let local = at.with_timezone(&Local);
    let day = local.date_naive();
    let today = now.date_naive();
    if day == today {
        format!("today at {}", local.format("%H:%M"))
    } else if today.pred_opt() == Some(day) {
        format!("yesterday at {}", local.format("%H:%M"))
    } else {
        format!("on {}", day.format("%a %-d %b"))
    }
}

/// "19:22" today, "Mon 23 Nov, 19:22" on another day.
pub fn clock_words(at: Time, now: DateTime<Local>) -> String {
    let local = at.with_timezone(&Local);
    if local.date_naive() == now.date_naive() {
        local.format("%H:%M").to_string()
    } else {
        local.format("%a %-d %b, %H:%M").to_string()
    }
}

/// A Markdown text's opening `# ` heading, and the rest.
pub(super) fn split_title(text: &str) -> (Option<String>, String) {
    let body = text.trim_start_matches(['\n', '\r']);
    let (first, rest) = body.split_once('\n').unwrap_or((body, ""));
    match first.trim_end().strip_prefix("# ") {
        Some(title) if !title.trim().is_empty() => (
            Some(title.trim().to_string()),
            rest.trim_matches(['\n', '\r']).to_string(),
        ),
        _ => (None, body.trim_end().to_string()),
    }
}

/// A link the app may follow: a web address, `http` or `https`, with a site and nothing
/// that is not printable in it. Anything a session wrote can hold a link, and the
/// system's opener would run whatever another scheme or a file names.
pub fn web_link(url: &str) -> bool {
    let Some((scheme, rest)) = url.split_once("://") else {
        return false;
    };
    let web = scheme.eq_ignore_ascii_case("http") || scheme.eq_ignore_ascii_case("https");
    let printable = url.chars().all(|c| !c.is_whitespace() && !c.is_control());
    web && printable && site(url).is_some() && !rest.starts_with('/')
}

/// A link's site, as a reading's second line: "go.dev" for "https://go.dev/blog/x".
pub fn site(url: &str) -> Option<&str> {
    let rest = url.split_once("://").map_or(url, |(_, rest)| rest);
    let host = rest.split(['/', '?', '#']).next()?;
    let host = host.strip_prefix("www.").unwrap_or(host);
    (!host.is_empty()).then_some(host)
}

#[cfg(test)]
mod tests {
    use super::{date_heading, message_count, site, split_title, web_link};
    use chrono::NaiveDate;

    #[test]
    fn a_heading_splits_off_only_when_it_opens_the_text() {
        assert_eq!(
            split_title("# Title\nbody"),
            (Some("Title".into()), "body".into())
        );
        assert_eq!(split_title("## Part\nbody"), (None, "## Part\nbody".into()));
        assert_eq!(split_title("text\n# Late"), (None, "text\n# Late".into()));
        assert_eq!(split_title("# \nbody"), (None, "# \nbody".into()));
        assert_eq!(
            split_title("# Alone"),
            (Some("Alone".into()), String::new())
        );
    }

    #[test]
    fn only_a_web_address_is_a_link_to_follow() {
        for url in [
            "https://doc.rust-lang.org/book/",
            "http://example.org",
            "HTTPS://go.dev/blog",
        ] {
            assert!(web_link(url), "{url}");
        }
        for url in [
            "file:///home/me/evil.desktop",
            "ssh://attacker",
            "javascript:alert(1)",
            "mailto:me@example.org",
            "/etc/passwd",
            "https://",
            "https:/example.org",
            "https://exa mple.org",
            "https://example.org/\nfile:///x",
            "https://example.org/\u{0}",
            "",
            "-x",
        ] {
            assert!(!web_link(url), "{url:?}");
        }
    }

    #[test]
    fn a_reading_names_its_site() {
        assert_eq!(site("https://go.dev/blog/go1.13-errors"), Some("go.dev"));
        assert_eq!(site("https://www.example.org?x=1"), Some("example.org"));
        assert_eq!(site("doc.rust-lang.org/book"), Some("doc.rust-lang.org"));
        assert_eq!(site("https://"), None);
    }

    #[test]
    fn message_count_and_date_heading_format_counts_and_days() {
        assert_eq!(message_count(0), "0 messages");
        assert_eq!(message_count(1), "1 message");
        assert_eq!(message_count(3), "3 messages");

        let today = NaiveDate::from_ymd_opt(2026, 11, 24).unwrap();
        assert_eq!(date_heading(today, today), "Today");
        assert_eq!(
            date_heading(NaiveDate::from_ymd_opt(2026, 11, 23).unwrap(), today),
            "Yesterday · Monday 23 November"
        );
        assert_eq!(
            date_heading(NaiveDate::from_ymd_opt(2026, 11, 22).unwrap(), today),
            "Sunday 22 November"
        );
    }

    #[test]
    fn level_words_use_plain_states() {
        assert_eq!(super::level_words(0), "not started");
        assert_eq!(super::level_words(1), "in progress");
        assert_eq!(super::level_words(2), "in progress");
        assert_eq!(super::level_words(3), "worked through");
        assert_eq!(super::level_words(4), "confirmed");
        assert_eq!(super::level_words(5), "can teach it");
    }
}
