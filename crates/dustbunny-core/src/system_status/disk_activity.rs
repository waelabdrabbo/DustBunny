use super::Reading;
use super::home_disk::{HomeDisk, Totals};
use serde::Serialize;
use std::sync::mpsc::{Receiver, RecvTimeoutError, channel};
use std::time::{Duration, Instant};

/// A dead network mount can block the volume list for good.
const FIND_LIMIT: Duration = Duration::from_millis(500);

/// What the disk behind the home folder reads and writes, over all its
/// partitions.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct DiskActivity {
    /// The number the system shows for the disk, where it numbers them.
    pub disk_index: Option<u32>,
    pub read_per_second: f64,
    pub written_per_second: f64,
    pub total_read_bytes: u64,
    pub total_written_bytes: u64,
}

#[derive(Default)]
pub(super) struct DiskActivityTracker {
    disk: Option<HomeDisk>,
    /// Kept while it is blocked, so that visits do not pile up threads.
    search: Option<Receiver<Option<HomeDisk>>>,
    baseline: Option<(Instant, Totals)>,
}

impl DiskActivityTracker {
    pub(super) fn find_disk(&mut self) {
        if self.disk.is_some() {
            return;
        }
        let search = self.search.get_or_insert_with(|| {
            let (found, search) = channel();
            std::thread::spawn(move || {
                let _ = found.send(HomeDisk::find());
            });
            search
        });
        match search.recv_timeout(FIND_LIMIT) {
            Ok(disk) => {
                self.disk = disk;
                self.search = None;
            }
            Err(RecvTimeoutError::Disconnected) => self.search = None,
            Err(RecvTimeoutError::Timeout) => {}
        }
    }

    pub(super) fn forget_baseline(&mut self) {
        self.baseline = None;
    }

    /// `None` for a disk that reports no counters.
    pub(super) fn sample(&mut self) -> Option<Reading<DiskActivity>> {
        let disk = self.disk.as_mut()?;
        let totals = disk.totals()?;
        self.update(Instant::now(), totals)
    }

    fn update(&mut self, now: Instant, totals: Totals) -> Option<Reading<DiskActivity>> {
        if totals.read == 0 && totals.written == 0 {
            self.baseline = None;
            return None;
        }
        let Some((at, before)) = self.baseline.replace((now, totals)) else {
            return Some(Reading::Measuring);
        };
        let seconds = now.duration_since(at).as_secs_f64();
        if seconds <= 0.0 {
            return Some(Reading::Measuring);
        }
        let rate = |total: u64, before: u64| total.saturating_sub(before) as f64 / seconds;
        Some(Reading::Ready {
            value: DiskActivity {
                disk_index: self.disk.as_ref().and_then(HomeDisk::index),
                read_per_second: rate(totals.read, before.read),
                written_per_second: rate(totals.written, before.written),
                total_read_bytes: totals.read,
                total_written_bytes: totals.written,
            },
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rates(reading: Option<Reading<DiskActivity>>) -> Option<(f64, f64)> {
        let reading = reading?;
        let activity = reading.value()?;
        Some((activity.read_per_second, activity.written_per_second))
    }

    #[test]
    fn totals_become_rates_from_the_second_sample_on() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let totals = |read, written| Totals { read, written };
        let mut tracker = DiskActivityTracker::default();
        let first = tracker.update(at(0), totals(5_000, 900));
        assert_eq!(first, Some(Reading::Measuring));
        let second = tracker.update(at(2), totals(5_400, 1_100));
        assert_eq!(rates(second), Some((200.0, 100.0)));
        let restarted = tracker.update(at(4), totals(10, 1_100));
        assert_eq!(rates(restarted), Some((0.0, 0.0)));
        tracker.forget_baseline();
        let again = tracker.update(at(6), totals(400, 1_100));
        assert_eq!(again, Some(Reading::Measuring));
    }

    #[test]
    fn a_disk_without_counters_has_no_reading() {
        let mut tracker = DiskActivityTracker::default();
        assert_eq!(tracker.sample(), None);
        let none = Totals {
            read: 0,
            written: 0,
        };
        assert_eq!(tracker.update(Instant::now(), none), None);
    }
}
