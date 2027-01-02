//! Hardware readings that not every computer has.
//!
//! Every source is read-only and works without administrator rights. Each one
//! stands alone, so a source an OS update breaks only loses its own card.

use serde::Serialize;
use std::collections::HashMap;

#[cfg(target_os = "macos")]
mod macos;
#[cfg(target_os = "macos")]
use macos as platform;

#[cfg(windows)]
mod windows;
#[cfg(windows)]
use windows as platform;

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
use linux as platform;
#[cfg(any(windows, test))]
#[cfg_attr(not(windows), allow(dead_code))]
mod hardware_monitor;
#[cfg(any(target_os = "linux", all(test, unix)))]
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
mod nvml;
#[cfg(any(target_os = "linux", all(test, unix)))]
mod sysfs;

#[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
mod platform {
    use super::{BatteryStatus, SensorReadings};

    #[derive(Default)]
    pub struct PlatformSensors;

    impl PlatformSensors {
        pub fn read(&mut self) -> SensorReadings {
            SensorReadings::default()
        }
    }

    pub fn battery() -> Option<BatteryStatus> {
        None
    }
}

const PLAUSIBLE_CELSIUS: std::ops::RangeInclusive<f32> = 5.0..=125.0;
const MAX_PLAUSIBLE_RPM: u32 = 30_000;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum BatteryState {
    Charging,
    Discharging,
    /// On external power without charging, whether full or held at a limit.
    PluggedIn,
}

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct BatteryStatus {
    /// Charge from 0 to 1.
    pub level: f32,
    pub state: BatteryState,
    pub cycle_count: Option<u32>,
    /// Battery health from 0 to 1 (`full_charge / design_capacity`).
    pub health: Option<f32>,
    pub full_charge_mah: Option<u32>,
    pub design_capacity_mah: Option<u32>,
    pub temperature_c: Option<f32>,
    pub voltage_v: Option<f32>,
    pub amperage_a: Option<f32>,
    pub power_watts: Option<f32>,
    pub adapter_watts: Option<u32>,
    pub time_remaining_minutes: Option<u32>,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize)]
pub struct FanSpeed {
    /// What the source calls the fan, such as "CPU Fan".
    pub name: Option<String>,
    pub on_graphics_card: bool,
    /// Zero is a real reading: the fan is stopped.
    pub rpm: u32,
    pub max_rpm: Option<u32>,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Probe<T> {
    #[default]
    Missing,
    #[cfg_attr(not(windows), allow(dead_code))]
    Pending,
    Value(T),
}

impl<T> Probe<T> {
    pub(super) fn is_missing(&self) -> bool {
        matches!(self, Self::Missing)
    }
}

impl<T> From<Option<T>> for Probe<T> {
    fn from(value: Option<T>) -> Self {
        value.map_or(Self::Missing, Self::Value)
    }
}

#[derive(Debug, Default)]
pub(super) struct SensorReadings {
    /// Share of the busiest graphics processor, from 0 to 1.
    pub graphics: Probe<f32>,
    /// The same share for each process that uses graphics, by its id.
    pub graphics_by_process: Option<HashMap<u32, f32>>,
    pub processor_temperature: Probe<f32>,
    pub graphics_temperature: Probe<f32>,
    pub fans: Probe<Vec<FanSpeed>>,
}

pub(super) struct Sensors(platform::PlatformSensors);

impl Sensors {
    pub(super) fn new() -> Self {
        Self(platform::PlatformSensors::default())
    }

    pub(super) fn read(&mut self) -> SensorReadings {
        self.0.read()
    }
}

pub(super) fn battery() -> Option<BatteryStatus> {
    platform::battery()
}

pub(super) fn gpu_info() -> (Option<String>, Option<u32>) {
    #[cfg(target_os = "macos")]
    {
        macos::gpu_info()
    }
    #[cfg(windows)]
    {
        (windows::gpu_name(), None)
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        (None, None)
    }
}

#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
fn plausible_celsius(value: f32) -> Option<f32> {
    PLAUSIBLE_CELSIUS.contains(&value).then_some(value)
}

#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
fn plausible_fan(rpm: u32, max_rpm: Option<u32>) -> Option<FanSpeed> {
    (rpm <= MAX_PLAUSIBLE_RPM).then_some(FanSpeed {
        name: None,
        on_graphics_card: false,
        rpm,
        max_rpm: max_rpm.filter(|max| *max > 0 && *max <= MAX_PLAUSIBLE_RPM),
    })
}

#[cfg_attr(not(any(target_os = "linux", windows)), allow(dead_code))]
fn on_graphics_card(fan: FanSpeed) -> FanSpeed {
    FanSpeed {
        on_graphics_card: true,
        ..fan
    }
}

#[cfg_attr(not(any(unix, windows)), allow(dead_code))]
fn found_fans(fans: Vec<FanSpeed>) -> Probe<Vec<FanSpeed>> {
    Some(fans).filter(|fans| !fans.is_empty()).into()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_stopped_fan_is_a_reading_and_nonsense_is_not() {
        assert_eq!(plausible_fan(0, Some(4_296)).unwrap().rpm, 0);
        assert_eq!(plausible_fan(65_535, None), None);
        assert_eq!(plausible_fan(900, Some(0)).unwrap().max_rpm, None);
    }

    #[test]
    fn impossible_temperatures_are_dropped() {
        assert_eq!(plausible_celsius(0.0), None);
        assert_eq!(plausible_celsius(-127.0), None);
        assert_eq!(plausible_celsius(f32::NAN), None);
        assert_eq!(plausible_celsius(51.5), Some(51.5));
    }

    #[test]
    fn reading_this_computer_never_fails() {
        let mut sensors = Sensors::new();
        sensors.read();
        let readings = sensors.read();
        if let Probe::Value(usage) = readings.graphics {
            assert!((0.0..=1.0).contains(&usage));
        }
        if let Some(battery) = battery() {
            assert!((0.0..=1.0).contains(&battery.level));
        }
    }
}
