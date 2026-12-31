//! A server's scheduled events: what one shows from its link, and being
//! interested in it. Discord's client resolves an event with
//! `GET /guilds/{guild}/scheduled-events/{event}`, reads this account's
//! subscriptions with `GET /users/@me/scheduled-events`, and subscribes
//! or unsubscribes with `PUT` or `DELETE` on
//! `/guilds/{guild}/scheduled-events/{event}/users/@me`; see
//! https://docs.discord.food/resources/guild-scheduled-event. One date of a
//! repeating event is changed, or answered, on its own.

use chrono::{DateTime, Datelike as _, Duration, NaiveDate, SecondsFormat, Utc};
use reqwest::Method;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

/// An event that hasn't started yet, and one going on now.
const SCHEDULED: u64 = 1;
const ACTIVE: u64 = 2;
/// The response of a subscription the Interested button makes.
pub const INTERESTED: u64 = 1;

/// What a scheduled event shows from its link, from
/// `GET /guilds/{guild}/scheduled-events/{event}` with its user count.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Preview {
    pub id: String,
    pub guild: String,
    pub name: String,
    /// What the event says about itself, when it says anything.
    pub description: Option<String>,
    /// When it starts and ends, as Discord timestamps them; an event
    /// somewhere else always says when it ends.
    pub starts_at: String,
    pub ends_at: Option<String>,
    /// The voice or stage channel it happens in, when it happens in one.
    pub channel: Option<String>,
    /// Where it happens, when it happens somewhere else.
    pub location: Option<String>,
    /// Who made the event, by the name Discord shows for them, when it
    /// says.
    pub creator: Option<String>,
    /// How many people are interested, when Discord counts them.
    pub interested_count: Option<u64>,
    /// The event is going on now.
    pub active: bool,
    /// The event has ended or was canceled, so interest can't change.
    pub over: bool,
    /// This account is interested in the event.
    pub interested: bool,
}

impl Preview {
    /// The preview of a scheduled event object, with whether this
    /// account is interested in it.
    pub fn of(event: &Value, interested: bool) -> Option<Self> {
        let status = event["status"].as_u64().unwrap_or_default();
        let creator = &event["creator"];
        Some(Self {
            id: event["id"].as_str()?.to_owned(),
            guild: event["guild_id"].as_str()?.to_owned(),
            name: event["name"].as_str().unwrap_or_default().to_owned(),
            description: event["description"].as_str().map(str::to_owned),
            starts_at: event["scheduled_start_time"]
                .as_str()
                .unwrap_or_default()
                .to_owned(),
            ends_at: event["scheduled_end_time"].as_str().map(str::to_owned),
            channel: event["channel_id"].as_str().map(str::to_owned),
            location: event["entity_metadata"]["location"]
                .as_str()
                .map(str::to_owned),
            creator: creator["global_name"]
                .as_str()
                .or_else(|| creator["username"].as_str())
                .map(str::to_owned),
            interested_count: event["user_count"].as_u64(),
            active: status == ACTIVE,
            over: !matches!(status, SCHEDULED | ACTIVE),
            interested,
        })
    }
}

/// Whether the event `id` is among this account's subscriptions, from
/// `GET /users/@me/scheduled-events`: subscribed with an interested
/// response, as Discord's Interested button leaves it. A subscription to
/// one occurrence of a recurring event, with its exception id, is an
/// answer of its own and doesn't count for the series.
pub fn interested_in(subscriptions: &Value, id: &str) -> bool {
    subscriptions.as_array().is_some_and(|subscriptions| {
        subscriptions.iter().any(|subscription| {
            subscription["guild_scheduled_event_id"].as_str() == Some(id)
                && subscription["guild_scheduled_event_exception_id"].is_null()
                && subscription["response"].as_u64() == Some(INTERESTED)
        })
    })
}

/// How often an event comes back.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Often {
    Yearly,
    Monthly,
    #[default]
    Weekly,
    Daily,
}

/// Monday to Friday, as a rule counts days.
const WORKDAYS: [u8; 5] = [0, 1, 2, 3, 4];
/// How far ahead Discord looks for an event's next dates, in days.
const AHEAD: i64 = 4 * 366;

/// How an event repeats, from its `recurrence_rule`. Its days are UTC's, and
/// a week's are counted from Monday, 0.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Recurrence {
    /// Its first date, and its last for one that has one, in seconds since
    /// the epoch.
    pub start: i64,
    pub end: Option<i64>,
    pub often: Often,
    /// Every so many weeks, months and so on.
    pub interval: u32,
    pub weekdays: Vec<u8>,
    /// The nth such day of a month; -1 is its last.
    pub nth_weekdays: Vec<(i8, u8)>,
    pub months: Vec<u32>,
    pub month_days: Vec<u32>,
    pub year_days: Vec<u32>,
    /// How many times it happens, when that's limited.
    pub count: Option<u32>,
}

/// The choices Discord offers for how often an event repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Repeat {
    Never,
    Weekly,
    Biweekly,
    Monthly,
    Yearly,
    Daily,
    Workdays,
}

fn utc(seconds: i64) -> Option<DateTime<Utc>> {
    DateTime::from_timestamp(seconds, 0)
}

/// A date's weekday from Monday, 0.
fn weekday(day: NaiveDate) -> u8 {
    u8::try_from(day.weekday().num_days_from_monday()).unwrap_or(0)
}

/// `seconds` since the epoch as Discord writes a time.
fn iso(seconds: i64) -> Option<String> {
    Some(utc(seconds)?.to_rfc3339_opts(SecondsFormat::Millis, true))
}

fn seconds(value: &Value) -> Option<i64> {
    DateTime::parse_from_rfc3339(value.as_str()?)
        .ok()
        .map(|at| at.timestamp())
}

impl Recurrence {
    /// The rule of an event's `recurrence_rule`; none for one that doesn't
    /// repeat.
    pub fn parse(rule: &Value) -> Option<Self> {
        let numbers = |name: &str| -> Vec<u32> {
            rule[name]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|value| u32::try_from(value.as_u64()?).ok())
                .collect()
        };
        let day = |value: &Value| u8::try_from(value.as_u64()?).ok().filter(|day| *day < 7);
        Some(Self {
            start: seconds(&rule["start"]).unwrap_or(0),
            end: seconds(&rule["end"]),
            often: match rule["frequency"].as_u64()? {
                0 => Often::Yearly,
                1 => Often::Monthly,
                2 => Often::Weekly,
                3 => Often::Daily,
                _ => return None,
            },
            interval: u32::try_from(rule["interval"].as_u64().unwrap_or(1))
                .unwrap_or(1)
                .max(1),
            weekdays: rule["by_weekday"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(day)
                .collect(),
            nth_weekdays: rule["by_n_weekday"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|value| {
                    Some((
                        i8::try_from(value["n"].as_i64()?).ok()?,
                        day(&value["day"])?,
                    ))
                })
                .collect(),
            months: numbers("by_month"),
            month_days: numbers("by_month_day"),
            year_days: numbers("by_year_day"),
            count: rule["count"]
                .as_u64()
                .and_then(|count| u32::try_from(count).ok()),
        })
    }

    /// The rule for one of the choices Discord offers, for an event that
    /// starts at `start`, `local` weekdays from Monday on this computer's
    /// clock.
    pub fn of(repeat: Repeat, start: i64, local: u8) -> Option<Self> {
        let first = utc(start)?.date_naive();
        let day = weekday(first);
        let rule = Self {
            start,
            interval: 1,
            ..Self::default()
        };
        Some(match repeat {
            Repeat::Never => return None,
            Repeat::Weekly => Self {
                weekdays: vec![day],
                ..rule
            },
            Repeat::Biweekly => Self {
                interval: 2,
                weekdays: vec![day],
                ..rule
            },
            Repeat::Monthly => Self {
                often: Often::Monthly,
                nth_weekdays: vec![(i8::try_from(first.day().div_ceil(7)).unwrap_or(1), day)],
                ..rule
            },
            Repeat::Yearly => Self {
                often: Often::Yearly,
                months: vec![first.month()],
                month_days: vec![first.day()],
                ..rule
            },
            Repeat::Daily => Self {
                often: Often::Daily,
                ..rule
            },
            // This computer's Monday to Friday, on the days UTC has then.
            Repeat::Workdays => {
                let by = (day + 7 - local % 7) % 7;
                let mut weekdays = WORKDAYS.map(|workday| (workday + by) % 7).to_vec();
                weekdays.sort_unstable();
                Self {
                    often: Often::Daily,
                    weekdays,
                    ..rule
                }
            }
        })
    }

    /// Which of Discord's choices the rule is; [`Repeat::Never`] for one it
    /// doesn't offer.
    pub fn repeat(&self) -> Repeat {
        match (self.often, self.interval) {
            (Often::Weekly, 1) => Repeat::Weekly,
            (Often::Weekly, 2) => Repeat::Biweekly,
            (Often::Monthly, _) => Repeat::Monthly,
            (Often::Yearly, _) => Repeat::Yearly,
            (Often::Daily, _) if self.weekdays.is_empty() => Repeat::Daily,
            (Often::Daily, _) if self.weekdays.len() == WORKDAYS.len() => Repeat::Workdays,
            _ => Repeat::Never,
        }
    }

    /// The rule as Discord takes it.
    pub fn json(&self) -> Value {
        fn list<T: Serialize>(values: &[T]) -> Value {
            if values.is_empty() {
                Value::Null
            } else {
                json!(values)
            }
        }
        let nth: Vec<Value> = self
            .nth_weekdays
            .iter()
            .map(|(n, day)| json!({ "n": n, "day": day }))
            .collect();
        json!({
            "start": iso(self.start),
            "end": self.end.and_then(iso),
            "frequency": match self.often {
                Often::Yearly => 0,
                Often::Monthly => 1,
                Often::Weekly => 2,
                Often::Daily => 3,
            },
            "interval": self.interval,
            "by_weekday": list(&self.weekdays),
            "by_n_weekday": list(&nth),
            "by_month": list(&self.months),
            "by_month_day": list(&self.month_days),
            "by_year_day": list(&self.year_days),
            "count": self.count,
        })
    }

    /// The rule as calendars write it, without its name (RFC 5545).
    pub fn text(&self) -> String {
        const DAYS: [&str; 7] = ["MO", "TU", "WE", "TH", "FR", "SA", "SU"];
        let often = match self.often {
            Often::Yearly => "YEARLY",
            Often::Monthly => "MONTHLY",
            Often::Weekly => "WEEKLY",
            Often::Daily => "DAILY",
        };
        let name = |day: u8| DAYS[usize::from(day % 7)];
        let numbers = |values: &[u32]| {
            values
                .iter()
                .map(u32::to_string)
                .collect::<Vec<_>>()
                .join(",")
        };
        let days: Vec<String> = self
            .weekdays
            .iter()
            .map(|day| name(*day).to_owned())
            .chain(
                self.nth_weekdays
                    .iter()
                    .map(|(n, day)| format!("{n}{}", name(*day))),
            )
            .collect();
        let mut text = format!("FREQ={often};INTERVAL={}", self.interval);
        for (name, part) in [
            (
                "COUNT",
                self.count
                    .map(|count| count.to_string())
                    .unwrap_or_default(),
            ),
            ("BYDAY", days.join(",")),
            ("BYMONTH", numbers(&self.months)),
            ("BYMONTHDAY", numbers(&self.month_days)),
            ("BYYEARDAY", numbers(&self.year_days)),
        ] {
            if !part.is_empty() {
                text.push_str(&format!(";{name}={part}"));
            }
        }
        text
    }

    /// Whether the rule has a date on `day`, not counting how many it has.
    fn on(&self, day: NaiveDate, first: NaiveDate) -> bool {
        let interval = i64::from(self.interval.max(1));
        let monday = |day: NaiveDate| day - Duration::days(i64::from(weekday(day)));
        let months = |day: NaiveDate| i64::from(day.year()) * 12 + i64::from(day.month0());
        let apart = match self.often {
            Often::Daily => (day - first).num_days(),
            Often::Weekly => (monday(day) - monday(first)).num_days() / 7,
            Often::Monthly => months(day) - months(first),
            Often::Yearly => i64::from(day.year() - first.year()),
        };
        let nth = |(n, of): &(i8, u8)| {
            let from_start = i8::try_from(day.day().div_ceil(7)).unwrap_or(0);
            let left = day + Duration::days(7);
            weekday(day) == *of && (*n == from_start || (*n == -1 && left.month() != day.month()))
        };
        // A rule that names no day keeps its first date's.
        let unsaid = self.weekdays.is_empty()
            && self.nth_weekdays.is_empty()
            && self.month_days.is_empty()
            && self.year_days.is_empty();
        let kept = match self.often {
            Often::Daily => true,
            Often::Weekly => weekday(day) == weekday(first),
            Often::Monthly => day.day() == first.day(),
            Often::Yearly => day.day() == first.day() && day.month() == first.month(),
        };
        apart % interval == 0
            && (self.weekdays.is_empty() || self.weekdays.contains(&weekday(day)))
            && (self.nth_weekdays.is_empty() || self.nth_weekdays.iter().any(nth))
            && (self.months.is_empty() || self.months.contains(&day.month()))
            && (self.month_days.is_empty() || self.month_days.contains(&day.day()))
            && (self.year_days.is_empty() || self.year_days.contains(&day.ordinal()))
            && (!unsaid || kept)
    }

    /// The rule's first `count` dates from `from` on, in seconds since the
    /// epoch, as far ahead as Discord looks.
    pub fn dates(&self, from: i64, count: usize) -> Vec<i64> {
        let (Some(first), Some(wanted)) = (utc(self.start), utc(from.max(self.start))) else {
            return Vec::new();
        };
        let clock = first.time();
        let (first, wanted) = (first.date_naive(), wanted.date_naive());
        // Only a rule that counts its dates has to go over the ones before.
        let mut day = if self.count.is_some() { first } else { wanted };
        let last = wanted + Duration::days(AHEAD);
        let (mut found, mut seen) = (Vec::new(), 0);
        while day <= last && found.len() < count {
            if self.on(day, first) {
                let at = day.and_time(clock).and_utc().timestamp();
                seen += 1;
                if self.count.is_some_and(|count| seen > count)
                    || self.end.is_some_and(|end| at > end)
                {
                    break;
                }
                if at >= from {
                    found.push(at);
                }
            }
            day += Duration::days(1);
        }
        found
    }
}

/// One date of a repeating event that was moved or canceled.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Exception {
    /// The date's id, made from when it would have started; see [`date_id`].
    pub id: String,
    /// When it starts and ends instead, in seconds since the epoch, for one
    /// that was moved.
    pub start: Option<i64>,
    pub end: Option<i64>,
    pub canceled: bool,
}

impl Exception {
    pub fn parse(value: &Value) -> Option<Self> {
        Some(Self {
            id: value["event_exception_id"].as_str()?.to_owned(),
            start: seconds(&value["scheduled_start_time"]),
            end: seconds(&value["scheduled_end_time"]),
            canceled: value["is_canceled"].as_bool().unwrap_or(false),
        })
    }

    /// The exceptions a scheduled event object lists.
    pub fn list(event: &Value) -> Vec<Self> {
        event["guild_scheduled_event_exceptions"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Self::parse)
            .collect()
    }
}

/// The id of a repeating event's date that starts at `start`, in seconds
/// since the epoch: a snowflake of that moment.
pub fn date_id(start: i64) -> String {
    let ms = u64::try_from(start).unwrap_or(0).saturating_mul(1000);
    crate::search::snowflake(ms).to_string()
}

/// When the date with this id starts by its event's rule, in seconds since
/// the epoch.
pub fn date_start(id: &str) -> Option<i64> {
    let ms = (id.parse::<u64>().ok()? >> 22) + crate::message::DISCORD_EPOCH_MS;
    i64::try_from(ms / 1000).ok()
}

/// What this account said about an event, or about one of its dates.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Answer {
    pub event: String,
    pub date: Option<String>,
    pub interested: bool,
}

/// This account's answers, from `GET /users/@me/scheduled-events`.
pub fn answers(subscriptions: &Value) -> Vec<Answer> {
    subscriptions
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|answer| {
            Some(Answer {
                interested: answer["response"].as_u64() == Some(INTERESTED),
                ..Answer::heard(answer)?
            })
        })
        .collect()
}

impl Answer {
    /// Someone's, as a GUILD_SCHEDULED_EVENT_USER_* dispatch tells it: a yes
    /// where it doesn't say.
    pub fn heard(answer: &Value) -> Option<Self> {
        Some(Self {
            event: answer["guild_scheduled_event_id"].as_str()?.to_owned(),
            date: answer["guild_scheduled_event_exception_id"]
                .as_str()
                .map(str::to_owned),
            interested: answer["response"].as_u64().unwrap_or(INTERESTED) == INTERESTED,
        })
    }
}

/// How many people are interested in an event and in each of the dates asked
/// for, from `GET .../users/counts`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Counts {
    pub event: u64,
    pub dates: Vec<(String, u64)>,
}

impl Counts {
    pub fn parse(value: &Value) -> Self {
        Self {
            event: value["guild_scheduled_event_count"].as_u64().unwrap_or(0),
            dates: value["guild_scheduled_event_exception_counts"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(id, count)| Some((id.clone(), count.as_u64()?)))
                .collect(),
        }
    }
}

/// Someone who answered an event, from `GET .../users`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Guest {
    pub id: String,
    pub username: String,
    pub display: Option<String>,
    /// What this server calls them.
    pub nick: Option<String>,
    pub avatar: Option<String>,
    pub interested: bool,
}

/// The people of `GET .../users`, whose answers come alone or under `users`.
pub fn guests(answer: &Value) -> Vec<Guest> {
    answer
        .as_array()
        .or_else(|| answer["users"].as_array())
        .into_iter()
        .flatten()
        .filter_map(|guest| {
            let user = &guest["user"];
            let said = |value: &Value| value.as_str().map(str::to_owned);
            Some(Guest {
                id: said(&user["id"]).or_else(|| said(&guest["user_id"]))?,
                username: said(&user["username"]).unwrap_or_default(),
                display: said(&user["global_name"]),
                nick: said(&guest["member"]["nick"]),
                avatar: said(&user["avatar"]),
                interested: guest["response"].as_u64().unwrap_or(INTERESTED) == INTERESTED,
            })
        })
        .collect()
}

/// Where an event is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Venue {
    /// In a stage or voice channel, by its id.
    Stage(String),
    Voice(String),
    /// Somewhere else, in its own words.
    Elsewhere(String),
}

/// An event as its dialog makes or changes it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Draft {
    pub name: String,
    pub about: String,
    pub start: i64,
    pub end: Option<i64>,
    pub venue: Venue,
    pub repeats: Option<Recurrence>,
    /// Its cover: none leaves it, and a picked one is a `data:` address or
    /// nothing at all.
    pub image: Option<Option<String>>,
}

impl Draft {
    /// The event as Discord takes it.
    pub fn json(&self) -> Value {
        let (kind, channel, place) = match &self.venue {
            Venue::Stage(channel) => (1, Some(channel), None),
            Venue::Voice(channel) => (2, Some(channel), None),
            Venue::Elsewhere(place) => (3, None, Some(place)),
        };
        let mut body = json!({
            "name": self.name,
            "description": self.about,
            // Only the server's members see it.
            "privacy_level": 2,
            "scheduled_start_time": iso(self.start),
            "scheduled_end_time": self.end.and_then(iso),
            "entity_type": kind,
            "channel_id": channel,
            "entity_metadata": place.map(|place| json!({ "location": place })),
            "recurrence_rule": self.repeats.as_ref().map(Recurrence::json),
        });
        if let Some(image) = &self.image {
            body["image"] = json!(image);
        }
        body
    }
}

/// What to do with one date of a repeating event.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum DateChange {
    /// Starts and ends then instead, or as its event says where there's none.
    Move {
        start: Option<i64>,
        end: Option<i64>,
    },
    Cancel,
    Restore,
}

/// The request that changes a repeating event's date: its method, what goes
/// after `/exceptions`, and its body. `known` is what's already different
/// about the date.
pub fn date_request(
    date: &str,
    known: Option<&Exception>,
    change: &DateChange,
) -> (Method, String, Option<Value>) {
    let times = |start: Option<i64>, end: Option<i64>, canceled: bool| {
        json!({
            "scheduled_start_time": start.and_then(iso),
            "scheduled_end_time": end.and_then(iso),
            "is_canceled": canceled,
        })
    };
    let own = format!("/{date}");
    let (moved_start, moved_end) = known.map_or((None, None), |known| (known.start, known.end));
    let canceled = known.is_some_and(|known| known.canceled);
    let (start, end, canceled) = match change {
        DateChange::Move { start, end } => (*start, *end, canceled),
        DateChange::Cancel => (moved_start, moved_end, true),
        DateChange::Restore => (moved_start, moved_end, false),
    };
    if known.is_none() {
        let mut body = times(start, end, canceled);
        body["original_scheduled_start_time"] = json!(date_start(date).and_then(iso));
        return (Method::POST, String::new(), Some(body));
    }
    // Nothing is different about it any more.
    if start.is_none() && end.is_none() && !canceled {
        return (Method::DELETE, own, None);
    }
    (Method::PATCH, own, Some(times(start, end, canceled)))
}

/// What an event's menu does to it for everyone.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Change {
    Start,
    End,
    Cancel,
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;

    fn event(status: u64) -> Value {
        json!({
            "id": "1059954443799498922",
            "guild_id": "1046920999469330512",
            "name": "Alien meetup",
            "description": "Aliens only!",
            "channel_id": null,
            "creator": {"id": "10", "username": "dziurwa", "global_name": "Dziurwa"},
            "scheduled_start_time": "2023-12-31T23:00:00+00:00",
            "scheduled_end_time": "2024-01-01T23:00:00+00:00",
            "status": status,
            "entity_type": 3,
            "entity_metadata": {"location": "somewhere in ocean"},
            "user_count": 7,
        })
    }

    #[test]
    fn reads_what_an_event_shows_from_its_link() {
        let preview = Preview::of(&event(1), true).unwrap();
        assert_eq!(preview.name, "Alien meetup");
        assert_eq!(preview.location.as_deref(), Some("somewhere in ocean"));
        assert_eq!(preview.creator.as_deref(), Some("Dziurwa"));
        assert_eq!(preview.interested_count, Some(7));
        assert!(preview.interested && !preview.active && !preview.over);
    }

    #[test]
    fn an_ended_or_canceled_event_is_over() {
        assert!(Preview::of(&event(3), false).unwrap().over);
        assert!(Preview::of(&event(4), false).unwrap().over);
        let live = Preview::of(&event(2), false).unwrap();
        assert!(live.active && !live.over);
    }

    #[test]
    fn interest_reads_from_the_accounts_subscriptions() {
        let subscriptions = json!([
            {"guild_scheduled_event_id": "11", "user_id": "99", "response": 1},
            {"guild_scheduled_event_id": "12", "user_id": "99", "response": 0},
            // Interested in one occurrence of a recurring event only.
            {"guild_scheduled_event_id": "14", "guild_scheduled_event_exception_id": "15",
             "user_id": "99", "response": 1},
        ]);
        assert!(interested_in(&subscriptions, "11"));
        assert!(!interested_in(&subscriptions, "12"));
        assert!(!interested_in(&subscriptions, "14"));
        assert!(!interested_in(&subscriptions, "13"));
        assert!(!interested_in(&json!([]), "11"));
    }

    fn at(text: &str) -> i64 {
        seconds(&json!(text)).unwrap()
    }

    #[test]
    fn a_repeating_event_reads_as_calendars_write_it() {
        let text = |rule: Value| Recurrence::parse(&rule).unwrap().text();
        assert_eq!(
            text(
                json!({"start": "2030-01-04T20:00:00+00:00", "end": null, "frequency": 2,
                "interval": 2, "by_weekday": [4], "by_n_weekday": null, "by_month": null,
                "by_month_day": null, "by_year_day": null, "count": null})
            ),
            "FREQ=WEEKLY;INTERVAL=2;BYDAY=FR"
        );
        assert_eq!(
            text(json!({"frequency": 1, "interval": 1, "by_n_weekday": [{"n": 1, "day": 2}]})),
            "FREQ=MONTHLY;INTERVAL=1;BYDAY=1WE"
        );
        assert_eq!(
            text(json!({"frequency": 0, "interval": 1, "by_month": [12], "by_month_day": [24]})),
            "FREQ=YEARLY;INTERVAL=1;BYMONTH=12;BYMONTHDAY=24"
        );
        assert_eq!(Recurrence::parse(&Value::Null), None);
    }

    #[test]
    fn every_choice_goes_to_discord_and_comes_back_as_itself() {
        // Friday 4 January 2030, 20:00 UTC, the month's first Friday.
        let start = at("2030-01-04T20:00:00+00:00");
        for (repeat, expected) in [
            (
                Repeat::Weekly,
                json!({"frequency": 2, "interval": 1, "by_weekday": [4]}),
            ),
            (
                Repeat::Biweekly,
                json!({"frequency": 2, "interval": 2, "by_weekday": [4]}),
            ),
            (
                Repeat::Monthly,
                json!({"frequency": 1, "interval": 1, "by_n_weekday": [{"n": 1, "day": 4}]}),
            ),
            (
                Repeat::Yearly,
                json!({"frequency": 0, "interval": 1, "by_month": [1], "by_month_day": [4]}),
            ),
            (Repeat::Daily, json!({"frequency": 3, "interval": 1})),
            (
                Repeat::Workdays,
                json!({"frequency": 3, "interval": 1, "by_weekday": [0, 1, 2, 3, 4]}),
            ),
        ] {
            let rule = Recurrence::of(repeat, start, 4).unwrap();
            let sent = rule.json();
            assert_eq!(sent["start"], "2030-01-04T20:00:00.000Z");
            for (name, value) in expected.as_object().unwrap() {
                assert_eq!(&sent[name], value, "{repeat:?} {name}");
            }
            for name in ["by_weekday", "by_n_weekday", "by_month", "by_month_day"] {
                if expected.get(name).is_none() {
                    assert!(sent[name].is_null(), "{repeat:?} {name}");
                }
            }
            let back = Recurrence::parse(&sent).unwrap();
            assert_eq!(back, rule);
            assert_eq!(back.repeat(), repeat);
        }
        assert_eq!(Recurrence::of(Repeat::Never, start, 4), None);
        // Past midnight in UTC, this computer's Monday is UTC's Tuesday, and
        // the other way round.
        let late = Recurrence::of(Repeat::Workdays, at("2030-01-08T02:00:00+00:00"), 0).unwrap();
        assert_eq!(late.weekdays, [1, 2, 3, 4, 5]);
        let early = Recurrence::of(Repeat::Workdays, at("2030-01-06T23:00:00+00:00"), 0).unwrap();
        assert_eq!(early.weekdays, [0, 1, 2, 3, 6]);
    }

    #[test]
    fn a_repeating_events_next_dates_follow_its_rule() {
        let start = at("2030-01-04T20:00:00+00:00");
        let dates = |repeat, from: &str, count| -> Vec<String> {
            Recurrence::of(repeat, start, 4)
                .unwrap()
                .dates(at(from), count)
                .into_iter()
                .map(|date| iso(date).unwrap()[..10].to_owned())
                .collect()
        };
        let first = "2030-01-04T20:00:00+00:00";
        assert_eq!(
            dates(Repeat::Weekly, first, 3),
            ["2030-01-04", "2030-01-11", "2030-01-18"]
        );
        // One that already started today is over.
        assert_eq!(
            dates(Repeat::Biweekly, "2030-01-04T20:00:01+00:00", 2),
            ["2030-01-18", "2030-02-01"]
        );
        assert_eq!(
            dates(Repeat::Monthly, first, 3),
            ["2030-01-04", "2030-02-01", "2030-03-01"]
        );
        // As far as four years ahead, and no further.
        assert_eq!(
            dates(Repeat::Yearly, first, 9),
            [
                "2030-01-04",
                "2031-01-04",
                "2032-01-04",
                "2033-01-04",
                "2034-01-04"
            ]
        );
        assert_eq!(
            dates(Repeat::Daily, "2030-02-27T00:00:00+00:00", 3),
            ["2030-02-27", "2030-02-28", "2030-03-01"]
        );
        assert_eq!(
            dates(Repeat::Workdays, first, 3),
            ["2030-01-04", "2030-01-07", "2030-01-08"]
        );
        // A rule that ends, or counts its dates, stops there.
        let mut rule = Recurrence::of(Repeat::Daily, start, 4).unwrap();
        rule.count = Some(3);
        assert_eq!(rule.dates(start + 86_400, 9).len(), 2);
        rule.count = None;
        rule.end = Some(start + 86_400);
        assert_eq!(rule.dates(start, 9).len(), 2);
        // A month's last Friday, which Discord doesn't offer but takes.
        rule = Recurrence {
            often: Often::Monthly,
            nth_weekdays: vec![(-1, 4)],
            start,
            interval: 1,
            ..Recurrence::default()
        };
        assert_eq!(rule.dates(start, 1), [at("2030-01-25T20:00:00+00:00")]);
        assert_eq!(rule.repeat(), Repeat::Monthly);
    }

    #[test]
    fn a_dates_id_says_when_it_starts() {
        let start = at("2030-01-11T20:00:00+00:00");
        let id = date_id(start);
        assert_eq!(date_start(&id), Some(start));
        assert_eq!(date_start("not an id"), None);
    }

    #[test]
    fn one_date_is_moved_canceled_and_restored_on_its_own() {
        let start = at("2030-01-11T20:00:00+00:00");
        let id = date_id(start);
        let (method, path, body) = date_request(&id, None, &DateChange::Cancel);
        let body = body.unwrap();
        assert_eq!((method, path.as_str()), (Method::POST, ""));
        assert_eq!(
            body["original_scheduled_start_time"],
            "2030-01-11T20:00:00.000Z"
        );
        assert_eq!(body["is_canceled"], true);
        assert!(body["scheduled_start_time"].is_null());

        let moved = Exception {
            id: id.clone(),
            start: Some(start + 3600),
            ..Exception::default()
        };
        let (method, path, body) = date_request(&id, Some(&moved), &DateChange::Cancel);
        assert_eq!((method, path), (Method::PATCH, format!("/{id}")));
        // It keeps its own time, for when it's restored.
        assert_eq!(
            body.unwrap()["scheduled_start_time"],
            "2030-01-11T21:00:00.000Z"
        );
        let canceled = Exception {
            canceled: true,
            ..Exception {
                id: id.clone(),
                ..Exception::default()
            }
        };
        let (method, _, body) = date_request(&id, Some(&canceled), &DateChange::Restore);
        assert_eq!((method, body), (Method::DELETE, None));
        let back = DateChange::Move {
            start: None,
            end: None,
        };
        assert_eq!(date_request(&id, Some(&moved), &back).0, Method::DELETE);
        assert_eq!(date_request(&id, Some(&canceled), &back).0, Method::PATCH);
    }

    #[test]
    fn an_event_goes_to_discord_as_its_dialog_says() {
        let start = at("2030-01-04T20:00:00+00:00");
        let mut draft = Draft {
            name: "Movie night".into(),
            about: "Bring snacks".into(),
            start,
            end: None,
            venue: Venue::Voice("40".into()),
            repeats: Recurrence::of(Repeat::Weekly, start, 4),
            image: None,
        };
        let sent = draft.json();
        assert_eq!(sent["channel_id"], "40");
        assert_eq!(sent["entity_type"], 2);
        assert_eq!(sent["privacy_level"], 2);
        assert!(sent["entity_metadata"].is_null() && sent["scheduled_end_time"].is_null());
        assert_eq!(sent["recurrence_rule"]["by_weekday"], json!([4]));
        // A cover that wasn't touched isn't sent, a removed one is null.
        assert!(sent.get("image").is_none());
        draft.image = Some(None);
        draft.venue = Venue::Elsewhere("The park".into());
        draft.end = Some(start + 7200);
        draft.repeats = None;
        let sent = draft.json();
        assert!(sent["image"].is_null() && sent.get("image").is_some());
        assert_eq!(sent["entity_metadata"]["location"], "The park");
        assert_eq!(sent["entity_type"], 3);
        assert!(sent["channel_id"].is_null() && sent["recurrence_rule"].is_null());
        assert_eq!(sent["scheduled_end_time"], "2030-01-04T22:00:00.000Z");
    }

    #[test]
    fn answers_counts_and_guests_read_from_discord() {
        let subscriptions = json!([
            {"guild_scheduled_event_id": "11", "user_id": "99", "response": 1},
            {"guild_scheduled_event_id": "11", "guild_scheduled_event_exception_id": "15",
             "user_id": "99", "response": 0},
        ]);
        let answer = |date: Option<&str>, interested| Answer {
            event: "11".into(),
            date: date.map(str::to_owned),
            interested,
        };
        assert_eq!(
            answers(&subscriptions),
            [answer(None, true), answer(Some("15"), false)]
        );
        assert_eq!(answers(&Value::Null), []);
        let counts = Counts::parse(&json!({"guild_scheduled_event_count": 7,
            "guild_scheduled_event_exception_counts": {"15": 6}}));
        assert_eq!(counts.event, 7);
        assert_eq!(counts.dates, [("15".to_owned(), 6)]);
        let people = json!([
            {"user_id": "10", "response": 1, "member": {"nick": "Dz"},
             "user": {"id": "10", "username": "dziurwa", "global_name": "Dziurwa"}},
            {"user_id": "12", "response": 0, "user": {"id": "12", "username": "zed"}},
        ]);
        let found = guests(&people);
        assert_eq!(found, guests(&json!({ "users": people })));
        assert_eq!(found[0].nick.as_deref(), Some("Dz"));
        assert!(found[0].interested && !found[1].interested);
    }
}
