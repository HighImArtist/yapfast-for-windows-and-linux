//! What a server's events window asks: this account's answers and how many
//! are interested, who they are, making and changing events, and one date of
//! a repeating event on its own.

use yapfast_discord::scheduled_event::{Draft, Venue};

use super::{
    own_profile::{picture, read_shaped},
    *,
};
use crate::chat::{EventAsk, EventDraft, EventGuest, EventTold};

/// An event's cover, 5 by 2 as Discord shows it, and its preview.
const COVER: (u32, u32) = (1600, 640);
const COVER_PREVIEW: (u32, u32) = (600, 240);

/// Carries out a question of the events window, or gives back any other
/// command.
pub(super) fn command(
    command: Command,
    discord: Result<&Discord, &str>,
    events: &UnboundedSender<Event>,
) -> Option<Command> {
    let Command::Discord(DiscordCommand::ServerEvents { guild, ask }) = command else {
        return Some(command);
    };
    let told = {
        let (events, guild) = (events.clone(), guild.clone());
        move |told: EventTold| {
            let _ = events.send(Event::ServerEvents {
                guild,
                told: Box::new(told),
            });
        }
    };
    // Reading a picture doesn't need Discord.
    if let EventAsk::Cover(path) = *ask {
        tokio::spawn(async move {
            let read = tokio::task::spawn_blocking(move || {
                read_shaped(&path, COVER, COVER_PREVIEW, "a cover image")
            });
            told(EventTold::Cover(read.await.unwrap_or_else(|_| {
                Err("Could not read the picture.".into())
            })));
        });
        return None;
    }
    match discord {
        Ok(discord) => {
            let discord = discord.clone();
            tokio::spawn(async move {
                if let Some(answer) = asked(&discord, &guild, *ask).await {
                    told(answer);
                }
            });
        }
        Err(why) => {
            if let Some(answer) = refused(*ask, why) {
                told(answer);
            }
        }
    }
    None
}

/// Asks Discord, and says what it answered; nothing for a count that failed,
/// which the window goes without.
async fn asked(discord: &Discord, guild: &str, ask: EventAsk) -> Option<EventTold> {
    let failed = |what: &'static str| {
        move |error: anyhow::Error| {
            tracing::warn!(
                failure = ?yapfast_discord::api::request_failure(&error),
                what,
                "a request about a scheduled event failed"
            );
            error.to_string()
        }
    };
    Some(match ask {
        EventAsk::Answers => EventTold::Answers(
            discord
                .event_answers(guild)
                .await
                .map_err(failed("answers"))
                .ok()?,
        ),
        EventAsk::Counts { event, dates } => {
            let counts = discord
                .event_counts(guild, &event, &dates)
                .await
                .map_err(failed("counts"))
                .ok()?;
            EventTold::Counts { event, counts }
        }
        EventAsk::Guests { event, date } => {
            let result = guests(discord, guild, &event, date.as_deref())
                .await
                .map_err(failed("guests"));
            EventTold::Guests {
                event,
                date,
                result,
            }
        }
        EventAsk::Answer {
            event,
            date,
            interested,
            before,
        } => {
            let error = discord
                .answer_event(guild, &event, date.as_deref(), interested)
                .await
                .map_err(failed("answer"))
                .err()
                .map(|error| format!("Couldn't change your interest: {error}"));
            EventTold::Answered {
                event,
                date,
                before,
                error,
            }
        }
        // Read before Discord was asked for.
        EventAsk::Cover(_) => return None,
        EventAsk::Save {
            event,
            draft,
            invite,
        } => {
            let saved = discord
                .save_event(guild, event.as_deref(), &sent(&draft))
                .await
                .map_err(failed("save"));
            let result = match (saved, &event) {
                (Ok(_), Some(_)) => Ok(None),
                (Ok(made), None) => Ok(link(discord, &made, invite).await),
                (Err(error), _) => Err(error),
            };
            EventTold::Saved { event, result }
        }
        EventAsk::Date {
            event,
            date,
            known,
            change,
        } => {
            let error = discord
                .change_event_date(guild, &event, &date, known.as_ref(), &change)
                .await
                .map_err(failed("date"))
                .err();
            EventTold::DateChanged { event, date, error }
        }
    })
}

/// An event's draft as Discord takes it.
fn sent(draft: &EventDraft) -> Draft {
    let channel = draft
        .room
        .as_deref()
        .and_then(discord::parse_room)
        .map(|(_, channel)| channel.to_owned());
    Draft {
        name: draft.name.trim().to_owned(),
        about: draft.about.trim().to_owned(),
        start: draft.start,
        end: draft.end,
        venue: match channel {
            Some(channel) if draft.stage => Venue::Stage(channel),
            Some(channel) => Venue::Voice(channel),
            None => Venue::Elsewhere(draft.location.trim().to_owned()),
        },
        repeats: draft.repeats.clone(),
        image: draft
            .cover
            .as_ref()
            .map(|cover| picture(cover).as_str().map(str::to_owned)),
    }
}

/// The link to a new event: an invite that shows it, for who may invite
/// people where it leads. Without one the event has nothing to share.
async fn link(discord: &Discord, event: &str, invite: Option<(String, u32)>) -> Option<String> {
    let (room, lasts) = invite?;
    let (_, channel) = discord::parse_room(&room)?;
    match discord.create_invite(channel, lasts, 0).await {
        Ok(code) => Some(format!("https://discord.gg/{code}?event={event}")),
        Err(error) => {
            tracing::warn!(
                failure = ?yapfast_discord::api::request_failure(&error),
                "could not make an invite to a new event"
            );
            None
        }
    }
}

/// Who is interested in an event, or in one of its dates: those who are in
/// all of them and didn't say no to that one, then those who said yes to it
/// alone.
async fn guests(
    discord: &Discord,
    guild: &str,
    event: &str,
    date: Option<&str>,
) -> anyhow::Result<Vec<EventGuest>> {
    let all = discord.event_guests(guild, event, None).await?;
    let that = match date {
        Some(date) => discord.event_guests(guild, event, Some(date)).await?,
        None => vec![],
    };
    Ok(coming(all, that)
        .into_iter()
        .map(|guest| EventGuest {
            avatar: Some(yapfast_discord::ready::avatar(
                &guest.id,
                guest.avatar.as_deref(),
            )),
            name: guest
                .nick
                .or(guest.display)
                .unwrap_or_else(|| guest.username.clone()),
            username: guest.username,
            user: guest.id,
        })
        .collect())
}

fn coming(
    all: Vec<yapfast_discord::scheduled_event::Guest>,
    that: Vec<yapfast_discord::scheduled_event::Guest>,
) -> Vec<yapfast_discord::scheduled_event::Guest> {
    let said_no = |id: &str| that.iter().any(|guest| guest.id == id && !guest.interested);
    let mut coming: Vec<_> = all
        .into_iter()
        .filter(|guest| guest.interested && !said_no(&guest.id))
        .collect();
    for guest in that {
        if guest.interested && !coming.iter().any(|known| known.id == guest.id) {
            coming.push(guest);
        }
    }
    coming
}

/// What the window hears when Discord can't be asked.
fn refused(ask: EventAsk, why: &str) -> Option<EventTold> {
    let why = why.to_owned();
    Some(match ask {
        EventAsk::Answers | EventAsk::Counts { .. } => return None,
        EventAsk::Guests { event, date } => EventTold::Guests {
            event,
            date,
            result: Err(why),
        },
        EventAsk::Answer {
            event,
            date,
            before,
            ..
        } => EventTold::Answered {
            event,
            date,
            before,
            error: Some(why),
        },
        EventAsk::Cover(_) => EventTold::Cover(Err(why)),
        EventAsk::Save { event, .. } => EventTold::Saved {
            event,
            result: Err(why),
        },
        EventAsk::Date { event, date, .. } => EventTold::DateChanged {
            event,
            date,
            error: Some(why),
        },
    })
}

#[cfg(test)]
mod tests {
    use yapfast_discord::scheduled_event::Guest;

    use super::*;

    #[test]
    fn those_who_said_no_to_a_date_do_not_come_to_it() {
        let guest = |id: &str, interested| Guest {
            id: id.into(),
            username: id.into(),
            display: None,
            nick: None,
            avatar: None,
            interested,
        };
        let coming = coming(
            vec![guest("1", true), guest("2", true)],
            vec![guest("2", false), guest("3", true), guest("1", true)],
        );
        let ids: Vec<_> = coming.iter().map(|guest| guest.id.as_str()).collect();
        assert_eq!(ids, ["1", "3"]);
    }

    #[test]
    fn a_draft_says_where_its_event_is() {
        let mut draft = EventDraft {
            name: " Movie night ".into(),
            room: Some("discord:10:40".into()),
            location: "The park".into(),
            ..EventDraft::default()
        };
        assert_eq!(sent(&draft).venue, Venue::Voice("40".into()));
        assert_eq!(sent(&draft).name, "Movie night");
        assert_eq!(sent(&draft).image, None);
        draft.stage = true;
        assert_eq!(sent(&draft).venue, Venue::Stage("40".into()));
        draft.room = None;
        draft.cover = Some(None);
        assert_eq!(sent(&draft).venue, Venue::Elsewhere("The park".into()));
        assert_eq!(sent(&draft).image, Some(None));
    }
}
