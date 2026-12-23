//! Live readings for the System status page.
//!
//! Sampling happens only when a caller asks. Rates need the previous sample,
//! so one [`LiveSampler`] outlives the calls; a new session or a long pause
//! discards that baseline instead of averaging over time nobody watched.

mod network;
mod problems;
mod processes;
mod sensors;
mod storage;

pub use problems::Problem;
pub use processes::{ProcessEntry, ProcessList};
pub use sensors::{BatteryState, BatteryStatus, FanSpeed};
pub use storage::{DiskSpace, StorageSampler, StorageStatus};

use network::NetworkTracker;
use problems::Sustained;
use processes::ProcessTracker;
use sensors::{Probe, SensorReadings, Sensors};
use serde::Serialize;
use std::time::{Duration, Instant};
use sysinfo::{
    CpuRefreshKind, MemoryRefreshKind, Networks, ProcessRefreshKind, ProcessesToUpdate, System,
    UpdateKind,
};

const PROCESS_INTERVAL: Duration = Duration::from_millis(3_500);
const BASELINE_LIFETIME: Duration = Duration::from_secs(10);

/// One reading and whether it can be shown yet.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(tag = "state", rename_all = "snake_case")]
pub enum Reading<T> {
    /// A rate that still needs a second sample.
    Measuring,
    Ready {
        value: T,
    },
    Unavailable,
}

impl<T> Reading<T> {
    fn from_option(value: Option<T>) -> Self {
        match value {
            Some(value) => Self::Ready { value },
            None => Self::Unavailable,
        }
    }

    fn value(&self) -> Option<&T> {
        match self {
            Self::Ready { value } => Some(value),
            Self::Measuring | Self::Unavailable => None,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct ProcessorUse {
    /// Share of the whole processor, from 0 to 1.
    pub usage: f32,
    pub cores: usize,
    pub name: String,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct MemoryUse {
    pub used_bytes: u64,
    pub total_bytes: u64,
    pub swap_used_bytes: u64,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct NetworkRate {
    pub received_per_second: f64,
    pub sent_per_second: f64,
}

/// Sensors this computer has; an absent one is `None`.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct TemperatureStatus {
    pub processor: Option<Reading<f32>>,
    pub graphics: Option<Reading<f32>>,
}

/// Cards that depend on hardware are `None` when this computer lacks it.
#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct LiveStatus {
    pub processor: Reading<ProcessorUse>,
    pub memory: Reading<MemoryUse>,
    pub network: Reading<NetworkRate>,
    pub uptime_seconds: Option<u64>,
    pub graphics: Option<Reading<f32>>,
    pub temperature: Option<TemperatureStatus>,
    pub fans: Option<Reading<Vec<FanSpeed>>>,
    pub processes: Reading<ProcessList>,
    pub problems: Vec<Problem>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Support {
    graphics: bool,
    processor_temperature: bool,
    graphics_temperature: bool,
    fans: bool,
}

impl Support {
    fn of(readings: &SensorReadings) -> Self {
        Self {
            graphics: !readings.graphics.is_missing(),
            processor_temperature: !readings.processor_temperature.is_missing(),
            graphics_temperature: !readings.graphics_temperature.is_missing(),
            fans: !readings.fans.is_missing(),
        }
    }

    fn or(self, other: Self) -> Self {
        Self {
            graphics: self.graphics || other.graphics,
            processor_temperature: self.processor_temperature || other.processor_temperature,
            graphics_temperature: self.graphics_temperature || other.graphics_temperature,
            fans: self.fans || other.fans,
        }
    }
}

/// `None` for a sensor the computer lacks, otherwise its current reading.
fn card<T>(supported: bool, probe: Probe<T>) -> Option<Reading<T>> {
    supported.then(|| match probe {
        Probe::Missing => Reading::Unavailable,
        Probe::Pending => Reading::Measuring,
        Probe::Value(value) => Reading::Ready { value },
    })
}

pub struct LiveSampler {
    session: String,
    system: System,
    networks: Networks,
    /// Open only between a visit's first reading and its end.
    sensors: Option<Sensors>,
    support: Support,
    sampled_at: Option<Instant>,
    network: NetworkTracker,
    processes: ProcessTracker,
    process_list: Reading<ProcessList>,
    processor_problem: Sustained,
    memory_problem: Sustained,
    latest: Option<LiveStatus>,
}

impl Default for LiveSampler {
    fn default() -> Self {
        Self {
            session: String::new(),
            system: System::new(),
            networks: Networks::new(),
            sensors: None,
            support: Support::default(),
            sampled_at: None,
            network: NetworkTracker::default(),
            processes: ProcessTracker::default(),
            process_list: Reading::Measuring,
            processor_problem: Sustained::default(),
            memory_problem: Sustained::default(),
            latest: None,
        }
    }
}

impl LiveSampler {
    /// Read everything once. A `session` that differs from the last one is a
    /// new visit to the page and decides again which sensors exist.
    pub fn sample(&mut self, session: &str) -> LiveStatus {
        self.sample_with(session, |sampler, new_session| {
            if new_session {
                sampler.detect_sensors()
            } else {
                sampler.read_sensors()
            }
        })
    }

    /// Let go of the sensors once nobody watches: an open graphics library can
    /// keep a card from powering down. The next sample opens them again.
    pub fn release(&mut self, session: &str) {
        if self.session == session {
            self.sensors = None;
        }
    }

    fn sample_with(
        &mut self,
        session: &str,
        read_sensors: impl FnOnce(&mut Self, bool) -> SensorReadings,
    ) -> LiveStatus {
        let now = Instant::now();
        let new_session = self.latest.is_none() || self.session != session;
        let elapsed = self.sampled_at.map(|at| now.duration_since(at));
        if !new_session
            && elapsed.is_some_and(|elapsed| elapsed < sysinfo::MINIMUM_CPU_UPDATE_INTERVAL)
            && let Some(latest) = &self.latest
        {
            return latest.clone();
        }
        if new_session || elapsed.is_none_or(|elapsed| elapsed > BASELINE_LIFETIME) {
            self.forget_baseline();
        }
        if new_session {
            session.clone_into(&mut self.session);
        }
        let readings = read_sensors(self, new_session);

        // Opening the sensors takes time that no rate may count as its own.
        let now = Instant::now();
        let has_baseline = self.sampled_at.is_some();
        let processor = self.sample_processor(has_baseline);
        let memory = self.sample_memory();
        let network = self.network.sample(&mut self.networks);
        self.sample_processes();
        self.sampled_at = Some(now);

        let status = LiveStatus {
            problems: self.live_problems(now, &processor, &memory),
            processor,
            memory,
            network,
            uptime_seconds: Some(System::uptime()).filter(|seconds| *seconds > 0),
            graphics: card(self.support.graphics, readings.graphics),
            temperature: temperature_card(
                self.support,
                readings.processor_temperature,
                readings.graphics_temperature,
            ),
            fans: card(self.support.fans, readings.fans),
            processes: self.process_list.clone(),
        };
        self.latest = Some(status.clone());
        status
    }

    fn forget_baseline(&mut self) {
        self.sampled_at = None;
        self.network = NetworkTracker::default();
        self.processes = ProcessTracker::default();
        self.process_list = Reading::Measuring;
        self.processor_problem = Sustained::default();
        self.memory_problem = Sustained::default();
    }

    /// A sensor that fails its first read gets a second one before its card is
    /// left out for the whole visit.
    fn detect_sensors(&mut self) -> SensorReadings {
        self.sensors = None;
        let first = Support::of(&self.read_sensors());
        let readings = self.read_sensors();
        self.support = first.or(Support::of(&readings));
        tracing::debug!(support = ?self.support, "system status sensors");
        readings
    }

    fn read_sensors(&mut self) -> SensorReadings {
        self.sensors.get_or_insert_with(Sensors::new).read()
    }

    fn sample_processor(&mut self, has_baseline: bool) -> Reading<ProcessorUse> {
        if self.system.cpus().is_empty() {
            self.system
                .refresh_cpu_list(CpuRefreshKind::nothing().with_cpu_usage());
        }
        self.system.refresh_cpu_usage();
        let cpus = self.system.cpus();
        if cpus.is_empty() {
            return Reading::Unavailable;
        }
        if !has_baseline {
            return Reading::Measuring;
        }
        let usage = self.system.global_cpu_usage() / 100.0;
        Reading::from_option(usage.is_finite().then(|| ProcessorUse {
            usage: usage.clamp(0.0, 1.0),
            cores: cpus.len(),
            name: cpus[0].brand().trim().to_owned(),
        }))
    }

    fn sample_memory(&mut self) -> Reading<MemoryUse> {
        self.system
            .refresh_memory_specifics(MemoryRefreshKind::everything());
        let total_bytes = self.system.total_memory();
        let used_bytes = self.system.used_memory();
        let valid = total_bytes > 0 && used_bytes > 0 && used_bytes <= total_bytes;
        Reading::from_option(valid.then(|| MemoryUse {
            used_bytes,
            total_bytes,
            swap_used_bytes: self.system.used_swap(),
        }))
    }

    fn sample_processes(&mut self) {
        let now = Instant::now();
        if self.process_list.value().is_some()
            && self
                .processes
                .age(now)
                .is_some_and(|age| age < PROCESS_INTERVAL)
        {
            return;
        }
        self.system.refresh_processes_specifics(
            ProcessesToUpdate::All,
            true,
            ProcessRefreshKind::nothing()
                .with_cpu()
                .with_memory()
                .with_exe(UpdateKind::OnlyIfNotSet)
                .without_tasks(),
        );
        self.process_list = self.processes.update(
            now,
            processes::observe(&self.system),
            self.system.cpus().len(),
        );
    }

    fn live_problems(
        &mut self,
        now: Instant,
        processor: &Reading<ProcessorUse>,
        memory: &Reading<MemoryUse>,
    ) -> Vec<Problem> {
        let mut problems = Vec::new();
        let memory = memory.value();
        if self
            .memory_problem
            .update(now, memory.map(problems::memory_level))
            && let Some(memory) = memory
        {
            problems.push(Problem::LowMemory {
                available_bytes: memory.total_bytes.saturating_sub(memory.used_bytes),
            });
        }
        let processor = processor.value();
        if self.processor_problem.update(
            now,
            processor.map(|value| problems::processor_level(value.usage)),
        ) && let Some(processor) = processor
        {
            problems.push(Problem::BusyProcessor {
                usage: processor.usage,
            });
        }
        problems
    }
}

fn temperature_card(
    support: Support,
    processor: Probe<f32>,
    graphics: Probe<f32>,
) -> Option<TemperatureStatus> {
    (support.processor_temperature || support.graphics_temperature).then(|| TemperatureStatus {
        processor: card(support.processor_temperature, processor),
        graphics: card(support.graphics_temperature, graphics),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn unsupported_sensors_have_no_card_and_supported_ones_keep_theirs() {
        assert_eq!(card::<f32>(false, Probe::Missing), None);
        assert_eq!(
            card::<f32>(true, Probe::Missing),
            Some(Reading::Unavailable)
        );
        assert_eq!(card::<f32>(true, Probe::Pending), Some(Reading::Measuring));
        assert_eq!(
            card(true, Probe::Value(0.0)),
            Some(Reading::Ready { value: 0.0 })
        );
    }

    #[test]
    fn temperature_lists_only_the_parts_that_exist() {
        let support = Support {
            graphics_temperature: true,
            ..Support::default()
        };
        let card = temperature_card(support, Probe::Missing, Probe::Value(51.0)).unwrap();
        assert_eq!(card.processor, None);
        assert_eq!(card.graphics, Some(Reading::Ready { value: 51.0 }));
        assert_eq!(
            temperature_card(Support::default(), Probe::Missing, Probe::Missing),
            None
        );
    }

    #[test]
    fn readings_carry_their_state_to_the_page() {
        assert_eq!(
            serde_json::to_value(Reading::Ready { value: 0.5_f32 }).unwrap(),
            serde_json::json!({ "state": "ready", "value": 0.5 })
        );
        assert_eq!(
            serde_json::to_value(Reading::<f32>::Measuring).unwrap(),
            serde_json::json!({ "state": "measuring" })
        );
    }

    #[test]
    fn rates_wait_for_a_second_sample_and_a_new_visit_starts_over() {
        let mut sampler = LiveSampler::default();
        let first = sampler.sample("a");
        assert_eq!(first.processor, Reading::Measuring);
        assert_eq!(first.processes, Reading::Measuring);
        assert!(first.memory.value().is_some());

        std::thread::sleep(sysinfo::MINIMUM_CPU_UPDATE_INTERVAL + Duration::from_millis(150));
        let second = sampler.sample("a");
        assert!(second.processor.value().is_some());
        let list = second.processes.value().unwrap();
        assert!(!list.entries.is_empty());
        assert!(list.entries.len() <= processes::MAX_ENTRIES);

        assert_eq!(sampler.sample("b").processor, Reading::Measuring);
    }

    #[test]
    fn slow_sensors_do_not_stretch_the_measured_interval() {
        const SLOW: Duration = Duration::from_millis(200);
        let mut sampler = LiveSampler::default();
        let started = Instant::now();
        sampler.sample_with("a", |_, _| {
            std::thread::sleep(SLOW);
            SensorReadings::default()
        });
        let after_sensors = started + SLOW;
        assert!(sampler.sampled_at.unwrap() >= after_sensors);
        assert!(sampler.processes.measured_at().unwrap() >= after_sensors);
        if let Some(at) = sampler.network.measured_at() {
            assert!(at >= after_sensors);
        }
    }

    #[test]
    fn only_the_visit_that_opened_the_sensors_closes_them() {
        let mut sampler = LiveSampler::default();
        sampler.sample("a");
        sampler.sample("b");
        sampler.release("a");
        assert!(sampler.sensors.is_some());
        sampler.release("b");
        assert!(sampler.sensors.is_none());
    }
}
