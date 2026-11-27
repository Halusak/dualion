//! Speed and remaining time of a job. The shown speed covers the last few
//! seconds; the remaining time uses the average over a longer window (a
//! moment of fast or slow files must not make it jump) and is smoothed.
//! Time spent paused or waiting for an answer does not count.

use std::collections::VecDeque;
use std::time::{Duration, Instant};

/// Window of the shown speed.
const SPEED_WINDOW: Duration = Duration::from_secs(4);
/// Window of the average behind the remaining time.
const ETA_WINDOW: Duration = Duration::from_secs(30);
const SAMPLE_EVERY: Duration = Duration::from_millis(250);

#[derive(Clone, Copy)]
struct Sample {
    at: Instant,
    bytes: u64,
    files: u64,
}

#[derive(Default)]
pub struct Rate {
    samples: VecDeque<Sample>,
    /// Since when the job is not running (paused, waiting for an answer).
    stopped_at: Option<Instant>,
    /// Last remaining time (seconds) and when it was computed.
    eta: Option<(f64, Instant)>,
}

/// Done and total amounts of a job.
#[derive(Clone, Copy)]
pub struct Amounts {
    pub done_bytes: u64,
    pub total_bytes: u64,
    pub done_files: u64,
    pub total_files: u64,
}

impl Rate {
    /// Records progress while the job runs; returns (bytes per second, remaining seconds).
    pub fn update(&mut self, now: Instant, a: Amounts) -> (f64, Option<u64>) {
        // Back from a pause: the paused time is left out by moving the history.
        if let Some(t) = self.stopped_at.take() {
            let gap = now.saturating_duration_since(t);
            for s in &mut self.samples {
                s.at += gap;
            }
            if let Some((_, at)) = &mut self.eta {
                *at += gap;
            }
        }
        if self
            .samples
            .back()
            .is_none_or(|s| now.saturating_duration_since(s.at) >= SAMPLE_EVERY)
        {
            self.samples.push_back(Sample {
                at: now,
                bytes: a.done_bytes,
                files: a.done_files,
            });
        }
        // Keep one sample older than the window as its start.
        while self.samples.len() > 2
            && now.saturating_duration_since(self.samples[1].at) > ETA_WINDOW
        {
            self.samples.pop_front();
        }
        let speed = self
            .rate(now, SPEED_WINDOW, a.done_bytes, |s| s.bytes)
            .unwrap_or(0.0);
        (speed, self.remaining(now, a))
    }

    /// The job stopped running for a while (paused, prompt).
    pub fn stop(&mut self, now: Instant) {
        self.stopped_at.get_or_insert(now);
    }

    /// Starts over (e.g. the job begins).
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    /// Units per second over `window` (or since the first sample).
    fn rate(
        &self,
        now: Instant,
        window: Duration,
        current: u64,
        get: impl Fn(&Sample) -> u64,
    ) -> Option<f64> {
        let start = self
            .samples
            .iter()
            .rev()
            .find(|s| now.saturating_duration_since(s.at) >= window)
            .or(self.samples.front())?;
        let dt = now.saturating_duration_since(start.at).as_secs_f64();
        (dt >= 0.5).then(|| current.saturating_sub(get(start)) as f64 / dt)
    }

    fn remaining(&mut self, now: Instant, a: Amounts) -> Option<u64> {
        // Bytes when known, otherwise files (deleting, moving by renames).
        let estimate = if a.total_bytes > 0 {
            let r = self.rate(now, ETA_WINDOW, a.done_bytes, |s| s.bytes)?;
            (r > 1.0).then(|| a.total_bytes.saturating_sub(a.done_bytes) as f64 / r)
        } else if a.total_files > 0 {
            let r = self.rate(now, ETA_WINDOW, a.done_files, |s| s.files)?;
            (r > 0.01).then(|| a.total_files.saturating_sub(a.done_files) as f64 / r)
        } else {
            None
        };
        let Some(estimate) = estimate else {
            self.eta = None;
            return None;
        };
        // Follow the clock between estimates and move towards a new one gradually.
        let smoothed = match self.eta {
            Some((prev, at)) => {
                let counted_down =
                    (prev - now.saturating_duration_since(at).as_secs_f64()).max(0.0);
                counted_down * 0.85 + estimate * 0.15
            }
            None => estimate,
        };
        self.eta = Some((smoothed, now));
        Some(smoothed.round() as u64)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn amounts(done: u64, total: u64) -> Amounts {
        Amounts {
            done_bytes: done,
            total_bytes: total,
            done_files: 0,
            total_files: 1,
        }
    }

    #[test]
    fn steady_speed_gives_steady_eta() {
        let t0 = Instant::now();
        let mut r = Rate::default();
        let mut last = None;
        // 10 MB/s, 1 GB in total.
        for i in 0..=100u64 {
            let now = t0 + Duration::from_millis(200 * i);
            let (speed, eta) = r.update(now, amounts(i * 2_000_000, 1_000_000_000));
            if i == 100 {
                assert!((speed - 10_000_000.0).abs() < 100_000.0, "{speed}");
            }
            last = eta;
        }
        // 200 MB done in 20 s, 800 MB left → 80 s.
        assert!(last.is_some_and(|e| (78..=82).contains(&e)), "{last:?}");
    }

    #[test]
    fn short_burst_does_not_swing_eta() {
        let t0 = Instant::now();
        let mut r = Rate::default();
        let mut done = 0;
        let mut eta = None;
        for i in 0..=150u64 {
            let now = t0 + Duration::from_millis(200 * i);
            // 10 MB/s, then one second at 100 MB/s.
            done += if (100..105).contains(&i) {
                20_000_000
            } else {
                2_000_000
            };
            eta = r.update(now, amounts(done, 2_000_000_000)).1;
            if i == 104 {
                // The burst would mean ~17 s at its speed; the estimate stays near the average.
                assert!(eta.is_some_and(|e| e > 100), "{eta:?}");
            }
        }
        assert!(eta.is_some());
    }

    #[test]
    fn pause_is_not_counted() {
        let t0 = Instant::now();
        let mut r = Rate::default();
        for i in 0..=50u64 {
            r.update(
                t0 + Duration::from_millis(200 * i),
                amounts(i * 2_000_000, 1_000_000_000),
            );
        }
        // Paused for a minute.
        r.stop(t0 + Duration::from_secs(10));
        let (speed, _) = r.update(
            t0 + Duration::from_secs(70),
            amounts(100_000_000, 1_000_000_000),
        );
        assert!(speed > 5_000_000.0, "{speed}");
    }

    #[test]
    fn files_when_bytes_unknown() {
        let t0 = Instant::now();
        let mut r = Rate::default();
        let mut eta = None;
        for i in 0..=50u64 {
            let a = Amounts {
                done_bytes: 0,
                total_bytes: 0,
                done_files: i * 10,
                total_files: 1000,
            };
            eta = r.update(t0 + Duration::from_millis(200 * i), a).1;
        }
        // 50 files/s, 500 left → 10 s.
        assert!(eta.is_some_and(|e| (9..=11).contains(&e)), "{eta:?}");
    }
}
