//! A server's scheduled event as other calendars take it: a link that adds
//! it to Google's, Yahoo's or Outlook's, and a file every calendar reads.
//! The links carry the same fields as those Discord's client opens.

use std::fmt::Write as _;

use chrono::{DateTime, Local, TimeZone as _, Utc};

use crate::chat::ServerEvent;

/// The moment `seconds` after the epoch, on this computer's clock.
fn local(seconds: i64) -> DateTime<Local> {
    Local
        .timestamp_opt(seconds, 0)
        .single()
        .unwrap_or_else(Local::now)
}

/// `text` as a part of an address's query.
fn encode(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(char::from(byte));
            }
            _ => {
                let _ = write!(out, "%{byte:02X}");
            }
        }
    }
    out
}

fn link(address: &str, fields: &[(&str, &str)]) -> String {
    let mut link = address.to_owned();
    for (at, (name, value)) in fields.iter().enumerate() {
        let _ = write!(
            link,
            "{}{name}={}",
            if at == 0 { '?' } else { '&' },
            encode(value)
        );
    }
    link
}

/// When an event ends: one that doesn't say ends as it starts.
fn end(event: &ServerEvent) -> i64 {
    event.end.unwrap_or(event.start)
}

/// Opens a new event in Google Calendar.
pub fn google(event: &ServerEvent, place: &str) -> String {
    let at = |seconds| local(seconds).format("%Y%m%dT%H%M%S").to_string();
    let dates = format!("{}/{}", at(event.start), at(end(event)));
    let rule = event.rule.as_ref().map(|rule| format!("RRULE:{rule}"));
    let mut fields = vec![
        ("action", "TEMPLATE"),
        ("dates", &*dates),
        ("details", &*event.about),
        ("location", place),
        ("text", &*event.name),
    ];
    if let Some(rule) = &rule {
        fields.push(("recur", rule));
    }
    link("https://calendar.google.com/calendar/render", &fields)
}

/// Opens a new event in Yahoo Calendar.
pub fn yahoo(event: &ServerEvent, place: &str) -> String {
    let at = |seconds| local(seconds).format("%Y%m%dT%H%M%S").to_string();
    link(
        "https://calendar.yahoo.com/",
        &[
            ("desc", &event.about),
            ("et", &at(end(event))),
            ("in_loc", place),
            ("st", &at(event.start)),
            ("title", &event.name),
            ("v", "60"),
        ],
    )
}

/// Opens a new event in Outlook's calendar.
pub fn outlook(event: &ServerEvent, place: &str) -> String {
    let at = |seconds| local(seconds).format("%Y-%m-%dT%H:%M:%S").to_string();
    link(
        "https://outlook.live.com/calendar/0/deeplink/compose",
        &[
            ("allday", "false"),
            ("body", &event.about),
            ("enddt", &at(end(event))),
            ("location", place),
            ("path", "/calendar/action/compose"),
            ("rru", "addevent"),
            ("startdt", &at(event.start)),
            ("subject", &event.name),
        ],
    )
}

/// The event as an iCalendar file (RFC 5545), made at `now`, in seconds
/// since the epoch.
pub fn file(event: &ServerEvent, place: &str, now: i64) -> String {
    let at = |seconds: i64| {
        Utc.timestamp_opt(seconds, 0)
            .single()
            .unwrap_or_else(Utc::now)
            .format("%Y%m%dT%H%M%SZ")
            .to_string()
    };
    let words = |text: &str| {
        text.replace('\\', "\\\\")
            .replace(';', "\\;")
            .replace(',', "\\,")
            .replace("\r\n", "\\n")
            .replace(['\r', '\n'], "\\n")
    };
    let mut lines = vec![
        "BEGIN:VCALENDAR".to_owned(),
        "VERSION:2.0".into(),
        "PRODID:-//Yapfast//Events//EN".into(),
        "BEGIN:VEVENT".into(),
        format!("UID:{}@discord.com", event.id),
        format!("DTSTAMP:{}", at(now)),
        format!("DTSTART:{}", at(event.start)),
        format!("DTEND:{}", at(end(event))),
        format!("SUMMARY:{}", words(&event.name)),
        format!("DESCRIPTION:{}", words(&event.about)),
        format!("LOCATION:{}", words(place)),
    ];
    if let Some(rule) = &event.rule {
        lines.push(format!("RRULE:{rule}"));
    }
    lines.extend(["END:VEVENT".into(), "END:VCALENDAR".into()]);
    lines.iter().map(|line| folded(line)).collect()
}

/// A line of an iCalendar file: at most 75 bytes, the rest on lines that
/// start with a space.
fn folded(line: &str) -> String {
    let mut out = String::with_capacity(line.len() + 2);
    let mut room = 75;
    for letter in line.chars() {
        if letter.len_utf8() > room {
            out.push_str("\r\n ");
            room = 74;
        }
        room -= letter.len_utf8();
        out.push(letter);
    }
    out.push_str("\r\n");
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn event() -> ServerEvent {
        ServerEvent {
            id: "77".into(),
            name: "Film & chips, again".into(),
            about: "Bring:\nchips; dips".into(),
            start: 1_900_000_000,
            end: Some(1_900_007_200),
            rule: Some("FREQ=WEEKLY;INTERVAL=1;BYDAY=FR".into()),
            ..Default::default()
        }
    }

    #[test]
    fn each_calendars_link_carries_the_event() {
        let event = event();
        let google = google(&event, "Town hall");
        assert!(google.starts_with("https://calendar.google.com/calendar/render?action=TEMPLATE"));
        assert!(google.contains("text=Film%20%26%20chips%2C%20again"));
        assert!(google.contains("location=Town%20hall"));
        assert!(google.ends_with("recur=RRULE%3AFREQ%3DWEEKLY%3BINTERVAL%3D1%3BBYDAY%3DFR"));
        assert!(yahoo(&event, "Town hall").contains("&title=Film%20%26%20chips"));
        assert!(outlook(&event, "Town hall").contains("&subject=Film%20%26%20chips"));
    }

    #[test]
    fn the_file_escapes_and_folds_as_calendars_read_it() {
        let mut event = event();
        event.about.push_str(&" and more é".repeat(12));
        let file = file(&event, "Town hall", 1_800_000_000);
        assert!(file.starts_with("BEGIN:VCALENDAR\r\nVERSION:2.0\r\n"));
        assert!(file.contains("DTSTART:20300317T174640Z\r\nDTEND:20300317T194640Z\r\n"));
        assert!(file.contains("SUMMARY:Film & chips\\, again\r\n"));
        assert!(file.contains("DESCRIPTION:Bring:\\nchips\\; dips and more"));
        assert!(file.contains("RRULE:FREQ=WEEKLY;INTERVAL=1;BYDAY=FR\r\n"));
        assert!(file.ends_with("END:VEVENT\r\nEND:VCALENDAR\r\n"));
        assert!(file.split("\r\n").all(|line| line.len() <= 75));
        let whole = file.replace("\r\n ", "");
        assert!(whole.contains(&" and more é".repeat(12)));
    }
}
