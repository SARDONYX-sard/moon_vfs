//! How fast work goes, to tell the time left.

use std::time::{Duration, Instant};

/// A download is measured over the last one to two of these: a line that slows down or stalls
/// then shows, which an average since the start would hide.
const RECENT: Duration = Duration::from_secs(5);
/// Less time than this says nothing about the speed.
const SHORTEST: Duration = Duration::from_secs(1);

/// The marks (when, how much was done) the speed is measured from. The first is set by the first
/// report, so that waiting for a server does not count as slow work.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Pace {
    from: Option<(Instant, u64)>,
    /// Takes the place of `from` once it is [`RECENT`] old; unused when all is measured.
    next: Option<(Instant, u64)>,
}

impl Pace {
    /// `done` is reached; `recent`: only the last seconds count. Mods and files differ in size,
    /// so for those the average since the start tells more.
    pub(super) fn report(&mut self, now: Instant, done: u64, recent: bool) {
        if self.from.is_none() {
            self.from = Some((now, done));
        }
        if !recent {
            return;
        }
        match self.next {
            Some((at, _)) if now.saturating_duration_since(at) < RECENT => {}
            Some(_) => self.from = self.next.replace((now, done)),
            None => self.next = Some((now, done)),
        }
    }

    /// Units per second; `None` while it cannot tell.
    pub(super) fn speed(&self, now: Instant, done: u64) -> Option<f64> {
        let (at, before) = self.from?;
        let time = now.saturating_duration_since(at);
        #[expect(clippy::cast_precision_loss, reason = "a speed to show")]
        (time >= SHORTEST).then(|| done.saturating_sub(before) as f64 / time.as_secs_f64())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_slower_line_shows_after_a_few_seconds() {
        let start = Instant::now();
        let at = |s| start + Duration::from_secs(s);
        let (mut recent, mut whole) = (Pace::default(), Pace::default());
        assert_eq!(recent.speed(start, 0), None);
        let mut done = 0;
        for s in 0..=40 {
            recent.report(at(s), done, true);
            whole.report(at(s), done, false);
            done += if s < 20 { 100 } else { 10 };
        }
        done -= 10;
        assert_eq!(recent.speed(at(40), done), Some(10.0));
        assert_eq!(whole.speed(at(40), done), Some(55.0));
        // Nothing comes any more: the speed falls without a report.
        assert!(recent.speed(at(60), done).unwrap() < 5.0);
        assert_eq!(whole.speed(start, 0), None);
    }
}
