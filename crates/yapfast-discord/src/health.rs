//! How the connection to Discord is doing, measured from traffic Yapfast
//! sends anyway: nothing extra goes out for it.

use std::sync::Mutex;
use std::time::{Duration, Instant};

/// The latest readings.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Health {
    /// From a heartbeat to Discord's answer; none before the first one.
    pub gateway: Option<Duration>,
    /// From a request to the start of its answer, smoothed.
    pub api: Option<Duration>,
    /// When this gateway connection began.
    pub since: Option<Instant>,
    /// Gateway connections after the first, this run.
    pub reconnects: u32,
}

#[derive(Default)]
struct Readings {
    health: Health,
    beat: Option<Instant>,
    connections: u32,
}

static READINGS: Mutex<Option<Readings>> = Mutex::new(None);

fn update(change: impl FnOnce(&mut Readings)) {
    if let Ok(mut readings) = READINGS.lock() {
        change(readings.get_or_insert_default());
    }
}

pub fn read() -> Health {
    READINGS
        .lock()
        .ok()
        .and_then(|readings| readings.as_ref().map(|readings| readings.health))
        .unwrap_or_default()
}

pub(crate) fn connected() {
    update(|readings| {
        readings.connections += 1;
        readings.beat = None;
        readings.health.reconnects = readings.connections - 1;
        readings.health.since = Some(Instant::now());
        readings.health.gateway = None;
    });
}

pub(crate) fn beat_sent() {
    update(|readings| readings.beat = Some(Instant::now()));
}

pub(crate) fn beat_answered() {
    update(|readings| {
        if let Some(sent) = readings.beat.take() {
            readings.health.gateway = Some(sent.elapsed());
        }
    });
}

pub(crate) fn answered_in(took: Duration) {
    update(|readings| {
        let api = &mut readings.health.api;
        *api = Some(api.map_or(took, |before| (before * 3 + took) / 4));
    });
}
