use super::MemoryUse;
use serde::Serialize;
use std::time::{Duration, Instant};

const SUSTAINED_FOR: Duration = Duration::from_secs(30);

#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum Problem {
    LowDisk {
        volume_id: String,
        name: String,
        available_bytes: u64,
    },
    LowMemory {
        available_bytes: u64,
    },
    BusyProcessor {
        usage: f32,
    },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Level {
    Normal,
    /// Not bad enough to start a problem, not good enough to end one.
    Elevated,
    High,
}

/// A condition that must hold before it is reported and clearly end before it
/// is dropped, so a brief spike never flashes a warning.
#[derive(Debug, Default)]
pub(super) struct Sustained {
    high_since: Option<Instant>,
    active: bool,
}

impl Sustained {
    pub(super) fn update(&mut self, now: Instant, level: Option<Level>) -> bool {
        match level {
            None | Some(Level::Normal) => *self = Self::default(),
            Some(Level::Elevated) => {
                if !self.active {
                    self.high_since = None;
                }
            }
            Some(Level::High) => {
                let since = *self.high_since.get_or_insert(now);
                if now.duration_since(since) >= SUSTAINED_FOR {
                    self.active = true;
                }
            }
        }
        self.active
    }
}

pub(super) fn processor_level(usage: f32) -> Level {
    if usage >= 0.90 {
        Level::High
    } else if usage >= 0.75 {
        Level::Elevated
    } else {
        Level::Normal
    }
}

/// macOS keeps memory nearly full by design, so its own pressure level decides
/// there; elsewhere the share still available does.
pub(super) fn memory_level(memory: &MemoryUse) -> Level {
    if let Some(level) = system_memory_pressure() {
        return level;
    }
    available_memory_level(memory)
}

fn available_memory_level(memory: &MemoryUse) -> Level {
    if memory.total_bytes == 0 {
        return Level::Normal;
    }
    let available = 1.0 - memory.used_bytes as f64 / memory.total_bytes as f64;
    if available < 0.10 {
        Level::High
    } else if available <= 0.15 {
        Level::Elevated
    } else {
        Level::Normal
    }
}

#[cfg(target_os = "macos")]
fn system_memory_pressure() -> Option<Level> {
    let mut level: libc::c_int = 0;
    let mut size = std::mem::size_of::<libc::c_int>();
    // SAFETY: the name is NUL-terminated and `level`/`size` describe one c_int.
    let result = unsafe {
        libc::sysctlbyname(
            c"kern.memorystatus_vm_pressure_level".as_ptr(),
            (&raw mut level).cast(),
            &raw mut size,
            std::ptr::null_mut(),
            0,
        )
    };
    match (result, level) {
        (0, 1) => Some(Level::Normal),
        (0, 2 | 4) => Some(Level::High),
        _ => None,
    }
}

#[cfg(not(target_os = "macos"))]
fn system_memory_pressure() -> Option<Level> {
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_spike_is_not_a_problem_until_it_lasts() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut problem = Sustained::default();
        assert!(!problem.update(at(0), Some(Level::High)));
        assert!(!problem.update(at(29), Some(Level::High)));
        assert!(problem.update(at(30), Some(Level::High)));
        assert!(problem.update(at(32), Some(Level::Elevated)));
        assert!(!problem.update(at(34), Some(Level::Normal)));
        assert!(!problem.update(at(36), Some(Level::High)));
    }

    #[test]
    fn a_dip_restarts_the_wait_and_a_lost_reading_ends_it() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut problem = Sustained::default();
        problem.update(at(0), Some(Level::High));
        problem.update(at(20), Some(Level::Elevated));
        assert!(!problem.update(at(31), Some(Level::High)));
        assert!(problem.update(at(61), Some(Level::High)));
        assert!(!problem.update(at(62), None));
    }

    #[test]
    fn levels_follow_their_limits() {
        assert_eq!(processor_level(0.74), Level::Normal);
        assert_eq!(processor_level(0.80), Level::Elevated);
        assert_eq!(processor_level(0.90), Level::High);
        let memory = |used_bytes| MemoryUse {
            used_bytes,
            available_bytes: 100u64.saturating_sub(used_bytes),
            free_bytes: 0,
            total_bytes: 100,
            swap_used_bytes: 0,
            swap_total_bytes: 0,
            pressure: crate::system_status::MemoryPressure::Normal,
        };
        assert_eq!(available_memory_level(&memory(80)), Level::Normal);
        assert_eq!(available_memory_level(&memory(88)), Level::Elevated);
        assert_eq!(available_memory_level(&memory(91)), Level::High);
    }
}
