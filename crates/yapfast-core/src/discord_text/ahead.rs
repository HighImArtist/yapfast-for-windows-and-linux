//! The turns a channel's moving pictures take, those in view first, and the
//! ones just outside it, downloaded to disk so that they show at once when they
//! scroll in.

use super::*;
use std::{
    collections::{BTreeMap, HashMap, HashSet},
    sync::atomic::{AtomicBool, Ordering},
    time::Duration,
};
use tokio::{
    sync::{Semaphore, SemaphorePermit},
    task::JoinHandle,
};
use yapfast_discord::message::Message;

/// How many of them are asked for above the view, and as many below.
const EACH_WAY: usize = 4;
/// How long one stays near the view before it's asked for, so a scroll past
/// it asks for nothing.
const REST: Duration = Duration::from_millis(150);
/// How many outside the view download at once, in every channel together.
static AHEAD_TURNS: Semaphore = Semaphore::const_new(2);
/// How many in view do. A few megabytes each, they fill the line together, and
/// all of them would come late.
static TURNS: Semaphore = Semaphore::const_new(4);

/// A turn to download the moving picture at `url`, which one kept on disk
/// needs none of.
pub(super) async fn turn(url: &str) -> Option<SemaphorePermit<'static>> {
    if is_kept(url).await {
        return None;
    }
    TURNS.acquire().await.ok()
}

async fn is_kept(url: &str) -> bool {
    let url = url.to_owned();
    tokio::task::spawn_blocking(move || yapfast_discord::cache::picture_is_kept(&url))
        .await
        .unwrap_or_default()
}

#[derive(Default)]
pub(super) struct Ahead(HashMap<String, Asked>);

struct Asked {
    started: Arc<AtomicBool>,
    task: Option<JoinHandle<()>>,
}

impl Drop for Asked {
    fn drop(&mut self) {
        if let Some(task) = &self.task {
            task.abort();
        }
    }
}

impl Ahead {
    /// Asks for the pictures at `near`, nearest first, and gives up those it
    /// was asked for before that aren't among them.
    pub(super) fn ask(&mut self, discord: &Discord, near: Vec<String>) {
        self.0.retain(|url, _| near.contains(url));
        for url in near {
            self.0.entry(url).or_insert_with_key(|url| {
                let started = Arc::new(AtomicBool::new(false));
                let task = tokio::spawn(download(discord.clone(), url.clone(), started.clone()));
                Asked {
                    started,
                    task: Some(task),
                }
            });
        }
    }

    /// The download of the picture at `url` under way, for whoever needs it now
    /// to wait for rather than start another; one that still waits is given up.
    pub(super) fn take(&mut self, url: &str) -> Option<JoinHandle<()>> {
        let mut asked = self.0.remove(url)?;
        asked
            .started
            .load(Ordering::Relaxed)
            .then(|| asked.task.take())
            .flatten()
    }
}

async fn download(discord: Discord, url: String, started: Arc<AtomicBool>) {
    tokio::time::sleep(REST).await;
    let Ok(_turn) = AHEAD_TURNS.acquire().await else {
        return;
    };
    started.store(true, Ordering::Relaxed);
    if !is_kept(&url).await {
        super::render::download_preview(&discord, &url).await;
    }
}

/// The addresses of the moving pictures nearest the messages in view, the
/// nearest first.
pub(super) fn near(messages: &BTreeMap<u64, Message>, visible: &HashSet<u64>) -> Vec<String> {
    let (Some(first), Some(last)) = (visible.iter().min(), visible.iter().max()) else {
        return Vec::new();
    };
    fn moving<'a>(
        messages: impl Iterator<Item = (&'a u64, &'a Message)>,
    ) -> impl Iterator<Item = &'a String> {
        messages
            .flat_map(|(_, message)| &message.attachments)
            .filter(|attachment| attachment.animated)
            .filter_map(|attachment| attachment.preview_url.as_ref())
            .take(EACH_WAY)
    }
    let mut above = moving(messages.range(..first).rev());
    let mut below = moving(messages.range(last + 1..));
    let mut near = Vec::with_capacity(2 * EACH_WAY);
    loop {
        let pair = [above.next(), below.next()];
        if pair.iter().all(Option::is_none) {
            return near;
        }
        for url in pair.into_iter().flatten() {
            if !near.contains(url) {
                near.push(url.clone());
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yapfast_discord::message::{Attachment, Shown};

    fn channel(moving: impl Fn(u64) -> bool) -> BTreeMap<u64, Message> {
        (1..=40)
            .map(|order| {
                let picture = Attachment {
                    name: "picture".into(),
                    size: None,
                    url: "".into(),
                    image: true,
                    dimensions: None,
                    preview_url: Some(format!("{order}.webp")),
                    view_url: None,
                    still_url: None,
                    video_url: None,
                    audio: false,
                    link_url: None,
                    proxy_url: None,
                    animated: moving(order),
                    shown: Shown::Message,
                    from_embed: false,
                    spoiler: false,
                    description: None,
                };
                let message = Message {
                    attachments: vec![picture],
                    ..Default::default()
                };
                (order, message)
            })
            .collect()
    }

    #[test]
    fn looks_a_few_moving_pictures_past_the_view() {
        let messages = channel(|_| true);
        let visible = HashSet::from([20, 21]);
        assert_eq!(
            near(&messages, &visible),
            ["19", "22", "18", "23", "17", "24", "16", "25"].map(|order| format!("{order}.webp"))
        );
        let messages = channel(|order| order % 10 == 0);
        assert_eq!(near(&messages, &visible), ["10.webp", "30.webp", "40.webp"]);
        assert!(near(&messages, &HashSet::new()).is_empty(), "no view");
        assert!(near(&channel(|_| false), &visible).is_empty(), "all still");
    }
}
