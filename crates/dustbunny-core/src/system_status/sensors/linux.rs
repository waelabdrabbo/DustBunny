use super::nvml::Nvml;
use super::sysfs::{Card, CardReadings, IdleCards, Sysfs};
use super::{BatteryStatus, SensorReadings, found_fans, on_graphics_card, plausible_celsius};
use std::time::Instant;

pub struct PlatformSensors {
    sysfs: Sysfs,
    idle: IdleCards,
    nvidia: Nvidia,
}

impl Default for PlatformSensors {
    fn default() -> Self {
        Self {
            sysfs: Sysfs::system(),
            idle: IdleCards::default(),
            nvidia: Nvidia::default(),
        }
    }
}

/// The library holds its cards awake while it is open.
#[derive(Default)]
struct Nvidia {
    library: Option<Nvml>,
    missing: bool,
}

impl Nvidia {
    fn read(&mut self, card: &Card) -> CardReadings {
        let mut readings = card.read();
        if self.library.is_none() && !self.missing {
            self.library = Nvml::open();
            self.missing = self.library.is_none();
        }
        if let Some(library) = &self.library {
            let nvidia = library.read(card.address());
            readings.usage = highest(readings.usage, nvidia.usage);
            readings.temperature = highest(
                readings.temperature,
                nvidia.temperature.and_then(plausible_celsius),
            );
        }
        readings
    }
}

impl PlatformSensors {
    pub fn read(&mut self) -> SensorReadings {
        let now = Instant::now();
        let cards = self.sysfs.cards();
        let nvidia = &mut self.nvidia;
        let readings = self.idle.read(now, &cards, |card| {
            if card.is_nvidia() {
                nvidia.read(card)
            } else {
                card.read()
            }
        });
        let in_use = cards
            .iter()
            .any(|card| card.is_nvidia() && !self.idle.is_resting(now, card));
        if !in_use {
            self.nvidia.library = None;
        }

        let mut usage = None;
        let mut temperature = None;
        let mut fans = self.sysfs.fans();
        for card in readings {
            usage = highest(usage, card.usage);
            temperature = highest(temperature, card.temperature);
            fans.extend(card.fans.into_iter().map(on_graphics_card));
        }
        SensorReadings {
            graphics: usage.into(),
            graphics_by_process: None,
            processor_temperature: self.sysfs.processor_temperature().into(),
            graphics_temperature: temperature.into(),
            fans: found_fans(fans),
        }
    }
}

fn highest(a: Option<f32>, b: Option<f32>) -> Option<f32> {
    match (a, b) {
        (Some(a), Some(b)) => Some(a.max(b)),
        (a, b) => a.or(b),
    }
}

pub fn battery() -> Option<BatteryStatus> {
    Sysfs::system().battery()
}
