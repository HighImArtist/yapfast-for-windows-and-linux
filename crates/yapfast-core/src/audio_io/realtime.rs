//! Real-time priority on desktops whose limits give programs none, from
//! RealtimeKit, which PipeWire and browsers ask too. Without it a busy
//! computer wakes an audio thread many milliseconds late, whatever its nice
//! level.

use std::{
    sync::atomic::{AtomicBool, AtomicI32, Ordering},
    time::Duration,
};

use anyhow::{Result, bail, ensure};

/// The processor time a real-time thread may take without a pause: after the
/// first the system says so, and [`too_long`] takes the priority back; after
/// the second it ends the program. RealtimeKit wants at most 200 ms.
const LIMIT: (Duration, Duration) = (Duration::from_millis(100), Duration::from_millis(200));

/// The threads RealtimeKit raised, for [`too_long`]. One that ended leaves its
/// place to the next.
static RAISED: [AtomicI32; 16] = [const { AtomicI32::new(0) }; 16];
/// Whether one took too long, after which none is raised again.
static TOOK_TOO_LONG: AtomicBool = AtomicBool::new(false);

/// Asks for real-time `priority` for the calling thread. A thread of its own
/// does the asking, so a system bus that doesn't answer holds up no sound.
pub fn ask(thread: String, priority: u32) {
    // SAFETY: it only says which thread calls it.
    let id = unsafe { libc::gettid() };
    let asking = std::thread::Builder::new()
        .name("yapfast-realtime".into())
        .spawn(move || match raise(id, priority) {
            Ok(()) => tracing::info!(thread, priority, "an audio thread got real-time priority"),
            Err(error) => tracing::info!(
                thread,
                error = format!("{error:#}"),
                "an audio thread got no real-time priority"
            ),
        });
    if let Err(error) = asking {
        tracing::info!(%error, "could not ask for real-time priority");
    }
}

fn raise(id: libc::pid_t, priority: u32) -> Result<()> {
    ensure!(
        !TOOK_TOO_LONG.load(Ordering::Relaxed),
        "one took too long before"
    );
    limit()?;
    // Known before it's raised, so there's no moment it can't be taken back.
    keep(id)?;
    zbus::blocking::Connection::system()?.call_method(
        Some("org.freedesktop.RealtimeKit1"),
        "/org/freedesktop/RealtimeKit1",
        Some("org.freedesktop.RealtimeKit1"),
        "MakeThreadRealtimeWithPID",
        &(u64::from(std::process::id()), u64::try_from(id)?, priority),
    )?;
    // One took too long while this was asked for, and missed this one.
    if TOOK_TOO_LONG.load(Ordering::SeqCst) {
        give_back(id);
        bail!("one took too long meanwhile");
    }
    Ok(())
}

/// Puts `id` where [`too_long`] finds it, in a free place or one whose thread
/// ended.
fn keep(id: libc::pid_t) -> Result<()> {
    let ended = |id: i32| !std::path::Path::new(&format!("/proc/self/task/{id}")).exists();
    let kept = RAISED.iter().any(|place| {
        let before = place.load(Ordering::SeqCst);
        (before == 0 || before == id || ended(before))
            && place
                .compare_exchange(before, id, Ordering::SeqCst, Ordering::SeqCst)
                .is_ok()
    });
    ensure!(kept, "enough threads have it");
    Ok(())
}

/// Sets [`LIMIT`], and has [`too_long`] hear of its first part.
fn limit() -> Result<()> {
    let limit = libc::rlimit {
        rlim_cur: LIMIT.0.as_micros() as libc::rlim_t,
        rlim_max: LIMIT.1.as_micros() as libc::rlim_t,
    };
    // SAFETY: zeroed structs with an empty mask are the documented way to set
    // a handler, which only does async-signal-safe work, and `limit` outlives
    // its call.
    unsafe {
        let mut action: libc::sigaction = std::mem::zeroed();
        action.sa_sigaction = too_long as extern "C" fn(libc::c_int) as usize;
        action.sa_flags = libc::SA_RESTART;
        libc::sigemptyset(&mut action.sa_mask);
        if libc::sigaction(libc::SIGXCPU, &action, std::ptr::null_mut()) != 0
            || libc::setrlimit(libc::RLIMIT_RTTIME, &limit) != 0
        {
            bail!(std::io::Error::last_os_error());
        }
    }
    Ok(())
}

/// A real-time thread ran for too long: each goes back to its nice level
/// before the system ends the program.
extern "C" fn too_long(_: libc::c_int) {
    TOOK_TOO_LONG.store(true, Ordering::SeqCst);
    for id in &RAISED {
        let id = id.load(Ordering::SeqCst);
        if id != 0 {
            give_back(id);
        }
    }
}

/// Puts thread `id` back at ordinary priority, with the nice level it has.
fn give_back(id: libc::pid_t) {
    let usual = libc::sched_param { sched_priority: 0 };
    // SAFETY: a system call alone, which is async-signal-safe, and `usual`
    // outlives it.
    unsafe {
        libc::sched_setscheduler(id, libc::SCHED_OTHER | libc::SCHED_RESET_ON_FORK, &usual);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy() -> libc::c_int {
        // SAFETY: 0 is the calling thread.
        unsafe { libc::sched_getscheduler(0) & !libc::SCHED_RESET_ON_FORK }
    }

    #[test]
    fn a_thread_that_ended_leaves_its_place() {
        let id = || {
            // SAFETY: it only says which thread calls it.
            unsafe { libc::gettid() }
        };
        let live = id();
        keep(live).unwrap();
        for _ in 0..RAISED.len() * 2 {
            let ended = std::thread::spawn(id).join().unwrap();
            keep(ended).unwrap();
        }
        let kept = |id| {
            RAISED
                .iter()
                .any(|place| place.load(Ordering::SeqCst) == id)
        };
        assert!(kept(live), "one still running keeps its own");
    }

    /// On its own process's limits, so only where it's asked for.
    #[test]
    #[ignore = "needs RealtimeKit on the system bus"]
    fn a_thread_that_runs_too_long_gives_real_time_back() {
        // SAFETY: it only says which thread calls it.
        raise(unsafe { libc::gettid() }, 10).unwrap();
        assert_eq!(policy(), libc::SCHED_RR);
        let started = std::time::Instant::now();
        while started.elapsed() < Duration::from_millis(400) {
            std::hint::spin_loop();
        }
        assert_eq!(policy(), libc::SCHED_OTHER);
        // SAFETY: as above.
        assert!(raise(unsafe { libc::gettid() }, 10).is_err(), "not again");
    }
}
