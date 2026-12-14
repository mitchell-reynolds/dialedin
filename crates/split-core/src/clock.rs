//! Time source for the engine.
//!
//! The real app reads the wall clock, so a laptop that slept for an hour still
//! lands on the right finish time. Tests and demo mode use a virtual clock that
//! is driven by tokio's timer (so `tokio::time::pause` works) and can run
//! faster than real time.

use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::time::Instant;

#[derive(Clone, Debug)]
pub struct Clock(Arc<Kind>);

#[derive(Debug)]
enum Kind {
    Wall,
    Virtual { base_ms: i64, base: Instant, rate: f64 },
}

impl Clock {
    /// Real wall clock at 1x.
    pub fn wall() -> Self {
        Clock(Arc::new(Kind::Wall))
    }

    /// Virtual clock that starts at `base_ms` (epoch millis) and advances
    /// `rate` times faster than tokio time.
    pub fn virtual_at(base_ms: i64, rate: f64) -> Self {
        Clock(Arc::new(Kind::Virtual {
            base_ms,
            base: Instant::now(),
            rate: rate.max(0.01),
        }))
    }

    /// Virtual clock that starts at the current wall time.
    pub fn virtual_now(rate: f64) -> Self {
        Self::virtual_at(wall_ms(), rate)
    }

    pub fn now_ms(&self) -> i64 {
        match &*self.0 {
            Kind::Wall => wall_ms(),
            Kind::Virtual { base_ms, base, rate } => {
                base_ms + (base.elapsed().as_secs_f64() * 1000.0 * rate) as i64
            }
        }
    }

    /// How many clock milliseconds pass per real millisecond.
    pub fn rate(&self) -> f64 {
        match &*self.0 {
            Kind::Wall => 1.0,
            Kind::Virtual { rate, .. } => *rate,
        }
    }

    /// Sleep for `ms` clock milliseconds.
    pub async fn sleep_ms(&self, ms: i64) {
        let real = (ms.max(0) as f64) / self.rate();
        tokio::time::sleep(Duration::from_secs_f64(real / 1000.0)).await;
    }
}

pub fn wall_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(start_paused = true)]
    async fn virtual_clock_follows_tokio_time_at_rate() {
        let c = Clock::virtual_at(1_000_000, 10.0);
        assert_eq!(c.now_ms(), 1_000_000);
        tokio::time::advance(Duration::from_secs(2)).await;
        assert_eq!(c.now_ms(), 1_020_000);
        c.sleep_ms(5_000).await; // 0.5 s of tokio time
        assert_eq!(c.now_ms(), 1_025_000);
    }
}
