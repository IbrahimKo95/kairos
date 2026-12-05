//! Horloge monotone du moteur.
//!
//! Sous Windows, `Instant` repose sur `QueryPerformanceCounter`, la même base de temps que
//! `SystemRelativeTime` des images Windows Graphics Capture et que les horodatages WASAPI :
//! les adaptateurs de capture doivent convertir leurs temps QPC avec [`SystemClock::from_instant`].

use std::time::{Instant, SystemTime, UNIX_EPOCH};

use kairos_application::ports::Clock;
use kairos_domain::Timestamp;

#[derive(Debug, Clone, Copy)]
pub struct SystemClock {
    origin: Instant,
}

impl SystemClock {
    #[must_use]
    pub fn new() -> Self {
        Self {
            origin: Instant::now(),
        }
    }

    /// Convertit un instant système en temps moteur.
    #[must_use]
    pub fn from_instant(&self, at: Instant) -> Timestamp {
        let us = at.saturating_duration_since(self.origin).as_micros();
        Timestamp::from_micros(i64::try_from(us).unwrap_or(i64::MAX))
    }
}

impl Default for SystemClock {
    fn default() -> Self {
        Self::new()
    }
}

impl Clock for SystemClock {
    fn now(&self) -> Timestamp {
        self.from_instant(Instant::now())
    }

    fn unix_millis(&self) -> i64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| i64::try_from(d.as_millis()).unwrap_or(i64::MAX))
            .unwrap_or(0)
    }
}
