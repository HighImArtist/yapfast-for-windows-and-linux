//! Waits for the system's password store to give the Discord login as Yapfast
//! starts. Right after signing in to the desktop it can be locked until its
//! password is typed, or not run yet; the window shows meanwhile.

use std::time::{Duration, Instant};

/// What the start waits for, as the window says it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Waiting {
    /// The password store, which may ask for its password.
    Opening,
    /// No store runs; the login is read once one does.
    Missing,
    /// The store stayed locked. Nothing goes on until asked again.
    Locked,
}

/// What reading the login came to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Read {
    Linked,
    NotLinked,
    Missing,
    Locked,
    Failed,
}

/// How the wait ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Ended {
    /// The login can be read, or says why it can't.
    Go,
    /// No account is linked, as far as can be told.
    NotLinked,
    Locked,
}

/// How long until the wait shows, how long a store may take to start, and
/// what it gets to settle once it did.
pub(crate) struct Times {
    pub(crate) shows: Duration,
    pub(crate) starts: Duration,
    pub(crate) settles: Duration,
}

pub(crate) const TIMES: Times = Times {
    shows: Duration::from_millis(700),
    starts: Duration::from_secs(30),
    settles: Duration::from_millis(500),
};

/// Reads the login with `read` until the store gives it, telling what it
/// waits for. `running` ends once a store runs. An account that `linked` says
/// was in use here is waited for; without one, a store that gives nothing
/// means nobody signed in yet.
pub(crate) async fn until_read(
    times: Times,
    linked: bool,
    read: impl AsyncFn() -> Read,
    running: impl AsyncFn(),
    tell: impl Fn(Waiting),
) -> Ended {
    let asked = Instant::now();
    let mut missed = false;
    loop {
        let found = {
            let mut reading = std::pin::pin!(read());
            match tokio::time::timeout(times.shows, &mut reading).await {
                Ok(found) => found,
                Err(_) => {
                    tell(Waiting::Opening);
                    reading.await
                }
            }
        };
        let waited_ms = asked.elapsed().as_millis() as u64;
        match found {
            Read::Missing if linked => {
                missed = true;
                let left = times.starts.saturating_sub(asked.elapsed());
                if !left.is_zero() {
                    tell(Waiting::Opening);
                }
                if left.is_zero() || tokio::time::timeout(left, running()).await.is_err() {
                    let waited_ms = asked.elapsed().as_millis() as u64;
                    tracing::warn!(waited_ms, "no password store runs; waiting for one");
                    tell(Waiting::Missing);
                    running().await;
                }
                tokio::time::sleep(times.settles).await;
            }
            Read::Locked if linked => {
                tracing::warn!(waited_ms, "the password store stayed locked");
                return Ended::Locked;
            }
            Read::NotLinked | Read::Missing | Read::Locked => return Ended::NotLinked,
            Read::Linked | Read::Failed => {
                tracing::info!(
                    waited_ms,
                    store_started_later = missed,
                    read = found == Read::Linked,
                    "the password store answered"
                );
                return Ended::Go;
            }
        }
    }
}

/// Reads the login on a thread of its own, which a locked store holds up
/// until its password is typed, and which Yapfast doesn't wait for to quit.
pub(crate) async fn read() -> Read {
    let (done, answer) = tokio::sync::oneshot::channel();
    let thread = std::thread::Builder::new()
        .name("login".into())
        .spawn(move || {
            let _ = done.send(read_now());
        });
    match thread {
        Ok(_) => answer.await.unwrap_or(Read::Failed),
        Err(_) => Read::Failed,
    }
}

fn read_now() -> Read {
    use yapfast_discord::token::{self, KeyringTrouble, NotLinked};
    match token::load() {
        Ok(_) => Read::Linked,
        Err(error) if error.is::<NotLinked>() => Read::NotLinked,
        Err(error) => match error.downcast_ref() {
            Some(KeyringTrouble::Missing) => Read::Missing,
            Some(KeyringTrouble::Locked) => Read::Locked,
            None => Read::Failed,
        },
    }
}

/// Ends once a Secret Service is on the session bus.
#[cfg(target_os = "linux")]
pub(crate) async fn running() {
    if let Err(error) = named().await {
        tracing::warn!(%error, "can't look for a password store");
        std::future::pending().await
    }
}

#[cfg(not(target_os = "linux"))]
pub(crate) async fn running() {
    std::future::pending().await
}

/// What a Secret Service is called on the bus.
#[cfg(target_os = "linux")]
const STORE: &str = "org.freedesktop.secrets";
/// KDE's, which the bus starts by this name and not by the one above.
#[cfg(target_os = "linux")]
const KDE: &str = "org.kde.secretservicecompat";

#[cfg(target_os = "linux")]
async fn named() -> zbus::Result<()> {
    use futures_util::StreamExt;
    let bus = zbus::Connection::session().await?;
    let names = zbus::fdo::DBusProxy::new(&bus).await?;
    let mut changes = names
        .receive_name_owner_changed_with_args(&[(0, STORE)])
        .await?;
    loop {
        if names.name_has_owner(STORE.try_into()?).await? {
            return Ok(());
        }
        // Too early after signing in to the desktop it may not start yet.
        let started = async {
            let _ = names.start_service_by_name(KDE.try_into()?, 0).await;
            std::future::pending::<zbus::Result<()>>().await
        };
        let changed = async {
            if changes.next().await.is_none() {
                std::future::pending::<()>().await;
            }
        };
        tokio::select! {
            failed = started => failed?,
            () = changed => {}
            () = tokio::time::sleep(Duration::from_secs(5)) => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{cell::RefCell, sync::atomic::AtomicUsize, sync::atomic::Ordering};

    const SHORT: Times = Times {
        shows: Duration::from_millis(30),
        starts: Duration::from_millis(150),
        settles: Duration::from_millis(1),
    };

    /// The wait's end and what it told, where the store's answers are
    /// `reads`, each with how long it takes, and a store runs after `starts`.
    async fn wait(linked: bool, reads: &[(u64, Read)], starts: u64) -> (Ended, Vec<Waiting>) {
        let told = RefCell::new(vec![]);
        let at = AtomicUsize::new(0);
        let begun = Instant::now();
        let ended = until_read(
            SHORT,
            linked,
            async || {
                let (takes, read) = reads[at.fetch_add(1, Ordering::Relaxed)];
                tokio::time::sleep(Duration::from_millis(takes)).await;
                read
            },
            async || {
                let left = Duration::from_millis(starts).saturating_sub(begun.elapsed());
                tokio::time::sleep(left).await;
            },
            |waiting| told.borrow_mut().push(waiting),
        )
        .await;
        (ended, told.into_inner())
    }

    fn run<T>(test: impl Future<Output = T>) -> T {
        tokio::runtime::Builder::new_current_thread()
            .enable_time()
            .build()
            .unwrap()
            .block_on(test)
    }

    #[test]
    fn a_store_that_answers_at_once_shows_no_wait() {
        let (ended, told) = run(wait(true, &[(0, Read::Linked)], 0));
        assert_eq!((ended, told), (Ended::Go, vec![]));
        let (ended, told) = run(wait(false, &[(0, Read::NotLinked)], 0));
        assert_eq!((ended, told), (Ended::NotLinked, vec![]));
    }

    #[test]
    fn a_locked_store_is_waited_for_however_long_it_takes() {
        let (ended, told) = run(wait(true, &[(300, Read::Linked)], 0));
        assert_eq!((ended, told), (Ended::Go, vec![Waiting::Opening]));
    }

    #[test]
    fn a_store_that_starts_later_gives_the_login_then() {
        let reads = [(0, Read::Missing), (0, Read::Linked)];
        let (ended, told) = run(wait(true, &reads, 60));
        assert_eq!((ended, told), (Ended::Go, vec![Waiting::Opening]));
        // Long after, when the window said that none runs.
        let (ended, told) = run(wait(true, &reads, 300));
        let both = vec![Waiting::Opening, Waiting::Missing];
        assert_eq!((ended, told), (Ended::Go, both));
    }

    #[test]
    fn a_store_kept_locked_stops_the_wait_but_signs_nobody_out() {
        let (ended, told) = run(wait(true, &[(60, Read::Locked)], 0));
        assert_eq!((ended, told), (Ended::Locked, vec![Waiting::Opening]));
    }

    #[test]
    fn nobody_signed_in_yet_waits_for_no_store() {
        for read in [Read::Missing, Read::Locked] {
            let (ended, told) = run(wait(false, &[(0, read)], 9_000));
            assert_eq!((ended, told), (Ended::NotLinked, vec![]));
        }
    }
}
