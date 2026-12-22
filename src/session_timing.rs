//! Opt-in timing shared by the desktop and mobile frame consumers.
use std::sync::{
    atomic::{AtomicU64, Ordering},
    OnceLock,
};
use std::time::{Duration, Instant};

pub fn enabled() -> bool {
    static ENABLED: OnceLock<bool> = OnceLock::new();
    *ENABLED.get_or_init(|| std::env::var("SEEMYMAC_SESSION_TIMING").as_deref() == Ok("1"))
}

pub(crate) fn attempt(protocol: &'static str) -> Option<Attempt> {
    static NEXT_ID: AtomicU64 = AtomicU64::new(1);
    enabled().then(|| {
        let attempt = Attempt {
            id: NEXT_ID.fetch_add(1, Ordering::Relaxed),
            protocol,
            started: Instant::now(),
        };
        attempt.event(0, "connect_request");
        attempt
    })
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Attempt {
    id: u64,
    protocol: &'static str,
    started: Instant,
}

impl Attempt {
    fn event(self, stream: usize, event: &str) {
        log::info!(target: "see_my_mac::session_timing", "session={} protocol={} stream={stream} {event} elapsed_ms={:.3}",
            self.id, self.protocol, ms(self.started.elapsed()));
    }

    pub(crate) fn stream(self, stream: usize) -> Box<FrameTiming> {
        Box::new(FrameTiming {
            attempt: self,
            stream,
            since: self.started,
            authenticated: false,
            decoded: false,
            #[cfg(feature = "desktop")]
            scheduled: 0,
            handed: None,
            presented: 0,
            interval: Interval::default(),
            milestones: Milestones::default(),
            snapshot: None,
        })
    }
}

#[derive(Debug, Default, Clone)]
struct Interval {
    bytes: u64,
    wait: Duration,
    hold: Duration,
    copies: u64,
    presented: u64,
    age: Duration,
    aged: u64,
    skipped: u64,
    processing: Duration,
    processed: u64,
    renderer_draws: Option<u64>,
}

/// Elapsed milliseconds since the connection request for observed milestones.
#[derive(Debug, Default, Clone, Copy)]
pub struct Milestones {
    pub authentication_ms: Option<f64>,
    pub first_decoded_ms: Option<f64>,
    pub first_presentation_ms: Option<f64>,
}

/// One completed reporting interval. Optional fields require a relevant sample.
#[derive(Debug, Clone, Copy)]
pub struct Snapshot {
    pub milliseconds: f64,
    pub copy_bytes: u64,
    pub lock_wait_ms: Option<f64>,
    pub lock_hold_ms: Option<f64>,
    pub presented: u64,
    pub skipped_versions: u64,
    pub presentation_age_ms: Option<f64>,
    pub graphics_processing_ms: Option<f64>,
    pub decode_ms: Option<f32>,
    pub renderer_draws: Option<u64>,
}

/// One stream on one connection attempt. The owning framebuffer serializes access.
#[derive(Debug, Clone)]
pub struct FrameTiming {
    attempt: Attempt,
    stream: usize,
    since: Instant,
    authenticated: bool,
    decoded: bool,
    #[cfg(feature = "desktop")]
    scheduled: u64,
    handed: Option<(u64, Instant)>,
    presented: u64,
    interval: Interval,
    milestones: Milestones,
    snapshot: Option<Snapshot>,
}

fn ms(value: Duration) -> f64 {
    value.as_secs_f64() * 1000.0
}

impl FrameTiming {
    pub(crate) fn authenticated(&mut self) {
        if !self.authenticated {
            self.authenticated = true;
            self.milestones.authentication_ms = Some(ms(self.attempt.started.elapsed()));
            self.attempt
                .event(self.stream, "authentication_complete_proxy");
        }
    }

    pub(crate) fn decoded(&mut self, processing: Option<Duration>) {
        if !self.decoded {
            self.decoded = true;
            self.milestones.first_decoded_ms = Some(ms(self.attempt.started.elapsed()));
            self.attempt.event(self.stream, "first_decoded_update");
        }
        if let Some(elapsed) = processing {
            self.interval.processing += elapsed;
            self.interval.processed += 1;
        }
    }

    pub fn copied(&mut self, bytes: usize, wait: Duration, hold: Duration) {
        self.interval.bytes += bytes as u64;
        self.interval.wait += wait;
        self.interval.hold += hold;
        self.interval.copies += 1;
    }

    pub fn handoff(&mut self, version: u64, published: Option<Instant>) {
        self.handed = published.map(|at| (version, at));
    }

    #[cfg(feature = "desktop")]
    pub(crate) fn schedule(&mut self, version: u64) -> bool {
        if self.handed.is_some_and(|(handed, _)| handed == version) && version > self.scheduled {
            self.scheduled = version;
            true
        } else {
            false
        }
    }

    pub fn mobile_submission(&mut self, version: u64) {
        if self.handed.is_some_and(|(handed, _)| handed == version) {
            self.presented(version, "first_metal_submission_proxy");
        }
    }

    pub fn presented(&mut self, version: u64, proxy: &'static str) {
        if version <= self.presented || !self.decoded {
            return;
        }
        if self.presented == 0 {
            self.milestones.first_presentation_ms = Some(ms(self.attempt.started.elapsed()));
            self.attempt.event(self.stream, proxy);
        } else {
            self.interval.skipped += version - self.presented - 1;
        }
        self.presented = version;
        self.interval.presented += 1;
        if let Some((_, at)) = self.handed.filter(|(handed, _)| *handed == version) {
            self.interval.age += at.elapsed();
            self.interval.aged += 1;
        }
    }

    pub fn overlay_data(&self) -> OverlayData {
        OverlayData {
            sample: self.snapshot,
            marks: self.milestones,
        }
    }

    pub fn report(&mut self, decoder_ms: Option<f32>, renderer_draws: Option<u64>) -> bool {
        if let Some(draws) = renderer_draws {
            *self.interval.renderer_draws.get_or_insert(0) += draws;
        }
        let elapsed = self.since.elapsed();
        if elapsed < Duration::from_secs(1) {
            return false;
        }
        self.since = Instant::now();
        let i = std::mem::take(&mut self.interval);
        let age_ms = (i.aged > 0).then(|| ms(i.age) / i.aged as f64);
        let process_ms = (i.processed > 0).then(|| ms(i.processing) / i.processed as f64);
        self.snapshot = Some(Snapshot {
            milliseconds: ms(elapsed),
            copy_bytes: i.bytes,
            lock_wait_ms: (i.copies > 0).then(|| ms(i.wait)),
            lock_hold_ms: (i.copies > 0).then(|| ms(i.hold)),
            presented: i.presented,
            skipped_versions: i.skipped,
            presentation_age_ms: age_ms,
            graphics_processing_ms: process_ms,
            decode_ms: decoder_ms,
            renderer_draws: i.renderer_draws,
        });
        log::info!(target: "see_my_mac::session_timing",
            "session={} protocol={} stream={} interval_ms={:.3} cpu_copy_bytes={} copy_samples={} lock_wait_ms={:.3} lock_hold_ms={:.3} presentation_proxies={} skipped_versions={} mean_presentation_age_ms={age_ms:?} mean_graphics_processing_ms={process_ms:?} mean_decode_ms={decoder_ms:?} renderer_draws={:?}",
            self.attempt.id, self.attempt.protocol, self.stream, ms(elapsed), i.bytes, i.copies, ms(i.wait), ms(i.hold), i.presented, i.skipped, i.renderer_draws);
        true
    }
}

/// Copy out under the framebuffer lock, then format outside it.
#[derive(Debug, Default, Clone, Copy)]
pub struct OverlayData {
    sample: Option<Snapshot>,
    marks: Milestones,
}

impl OverlayData {
    pub fn lines(self) -> [String; 7] {
        fn number(value: Option<f64>, unit: &str) -> String {
            value.map_or_else(|| "Unknown".into(), |v| format!("{v:.1}{unit}"))
        }

        let Self { sample, marks } = self;
        let copies =
            sample.map(|s| s.copy_bytes as f64 * 1000.0 / s.milliseconds / (1024.0 * 1024.0));
        let rate = sample.map(|s| s.presented as f64 * 1000.0 / s.milliseconds);
        let skipped = sample.map_or_else(|| "Unknown".into(), |s| s.skipped_versions.to_string());
        [
            format!(
                "Auth setup {} · First decode {}",
                number(marks.authentication_ms, " ms"),
                number(marks.first_decoded_ms, " ms")
            ),
            format!(
                "First presentation proxy {}",
                number(marks.first_presentation_ms, " ms")
            ),
            format!(
                "Submitted versions/s {} · Skipped {skipped}",
                number(rate, "")
            ),
            format!(
                "CPU copies {} · Mean frame age {}",
                number(copies, " MiB/s"),
                number(sample.and_then(|s| s.presentation_age_ms), " ms")
            ),
            format!(
                "Lock wait {} · hold {}",
                number(sample.and_then(|s| s.lock_wait_ms), " ms"),
                number(sample.and_then(|s| s.lock_hold_ms), " ms")
            ),
            format!(
                "Decode {} · Graphics {}",
                number(sample.and_then(|s| s.decode_ms).map(f64::from), " ms"),
                number(sample.and_then(|s| s.graphics_processing_ms), " ms")
            ),
            format!(
                "Renderer draws {}",
                sample
                    .and_then(|s| s.renderer_draws)
                    .map_or_else(|| "Unknown".into(), |draws| draws.to_string())
            ),
        ]
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn overlay_distinguishes_an_idle_interval_from_missing_samples() {
        let attempt = Attempt {
            id: 1,
            protocol: "test",
            started: Instant::now(),
        };
        let mut timing = attempt.stream(0);
        assert!(timing.overlay_data().lines()[2].contains("versions/s Unknown"));
        timing.since -= Duration::from_secs(1);
        assert!(timing.report(None, Some(3)));
        let lines = timing.overlay_data().lines();
        assert_eq!(lines[2], "Submitted versions/s 0.0 · Skipped 0");
        assert!(lines[3].contains("Mean frame age Unknown"));
        assert_eq!(lines[4], "Lock wait Unknown · hold Unknown");
        assert_eq!(lines[6], "Renderer draws 3");
    }

    #[test]
    fn counts_only_new_presentations_and_a_new_attempt_starts_empty() {
        let attempt = Attempt {
            id: 1,
            protocol: "test",
            started: Instant::now(),
        };
        let mut timing = attempt.stream(0);
        timing.presented(1, "first");
        assert_eq!(timing.interval.presented, 0);
        timing.decoded(None);
        timing.handoff(4, Some(Instant::now()));
        timing.presented(4, "first");
        timing.presented(4, "first");
        timing.presented(7, "first");
        assert_eq!(timing.interval.presented, 2);
        assert_eq!(timing.interval.aged, 1);
        assert_eq!(timing.interval.skipped, 2);

        let next = Attempt { id: 2, ..attempt }.stream(0);
        assert_eq!(next.presented, 0);
        assert_eq!(next.interval.skipped, 0);
        assert!(!next.decoded);
    }
}
