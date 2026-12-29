//! Yapfast's cap on how often a window draws.

use std::sync::atomic::{AtomicU64, Ordering};
use std::time::Duration;

static INTERVAL_MICROS: AtomicU64 = AtomicU64::new(0);

/// Draws at most `fps` frames a second; 0 leaves it to the display.
pub fn set(fps: u16) {
    // A millisecond under the frame's time, so a frame due at the display's
    // next refresh isn't held to the one after.
    let micros = if fps == 0 {
        0
    } else {
        (1_000_000 / u64::from(fps)).saturating_sub(1_000)
    };
    INTERVAL_MICROS.store(micros, Ordering::Relaxed);
}

/// The least time between two frames, while there's a cap.
pub(crate) fn interval() -> Option<Duration> {
    match INTERVAL_MICROS.load(Ordering::Relaxed) {
        0 => None,
        micros => Some(Duration::from_micros(micros)),
    }
}
