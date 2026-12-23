//! Sensors the Linux kernel publishes under `/sys`.

use super::{BatteryState, BatteryStatus, FanSpeed, plausible_celsius, plausible_fan};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::str::FromStr;
use std::time::{Duration, Instant};

const PROCESSOR_DRIVERS: [&str; 6] = [
    "coretemp",
    "k10temp",
    "zenpower",
    "cpu_thermal",
    "cpu-thermal",
    "soc_thermal",
];
const PACKAGE_LABELS: [&str; 3] = ["Package id 0", "Tctl", "Tdie"];
const NVIDIA_VENDOR: &str = "0x10de";
const MAX_SENSORS: u32 = 32;
/// Long enough for an idle card's driver to power it down between two reads.
const REST: Duration = Duration::from_secs(30);
const IDLE_USAGE: f32 = 0.01;

pub struct Sysfs {
    root: PathBuf,
}

fn text(path: &Path) -> Option<String> {
    std::fs::read_to_string(path)
        .ok()
        .map(|value| value.trim().to_owned())
        .filter(|value| !value.is_empty())
}

fn value<T: FromStr>(path: &Path) -> Option<T> {
    text(path)?.parse().ok()
}

fn children(path: &Path) -> Vec<PathBuf> {
    let mut paths: Vec<PathBuf> = std::fs::read_dir(path)
        .map(|entries| entries.flatten().map(|entry| entry.path()).collect())
        .unwrap_or_default();
    paths.sort();
    paths
}

/// Every `tempN_input` of one chip, with its label.
fn temperatures(chip: &Path) -> Vec<(String, f32)> {
    (1..=MAX_SENSORS)
        .filter_map(|index| {
            let millidegrees: f32 = value(&chip.join(format!("temp{index}_input")))?;
            Some((
                text(&chip.join(format!("temp{index}_label"))).unwrap_or_default(),
                plausible_celsius(millidegrees / 1_000.0)?,
            ))
        })
        .collect()
}

fn hottest(values: impl Iterator<Item = f32>) -> Option<f32> {
    values.reduce(f32::max)
}

/// Reading a sleeping graphics card wakes it, so only awake ones are read.
fn is_awake(device: &Path) -> bool {
    text(&device.join("power/runtime_status")).is_none_or(|status| status != "suspended")
}

/// Whether the kernel powers this card down when it is idle. The card that
/// drives the screen stays on, so reading it costs nothing.
fn can_sleep(device: &Path) -> bool {
    text(&device.join("power/control")).as_deref() == Some("auto")
        && text(&device.join("boot_vga")).as_deref() != Some("1")
}

fn fans_of(chip: &Path) -> Vec<FanSpeed> {
    (1..=MAX_SENSORS)
        .filter_map(|index| {
            plausible_fan(
                value(&chip.join(format!("fan{index}_input")))?,
                value(&chip.join(format!("fan{index}_max"))),
            )
        })
        .collect()
}

/// One awake graphics card, at its real place in the device tree.
pub struct Card(PathBuf);

impl Card {
    pub fn is_nvidia(&self) -> bool {
        text(&self.0.join("vendor")).as_deref() == Some(NVIDIA_VENDOR)
    }

    /// Its PCI address, which names the device's folder.
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn address(&self) -> &str {
        self.0
            .file_name()
            .and_then(|name| name.to_str())
            .unwrap_or_default()
    }

    pub fn read(&self) -> CardReadings {
        let chips = children(&self.0.join("hwmon"));
        CardReadings {
            usage: value::<f32>(&self.0.join("gpu_busy_percent"))
                .filter(|percent| (0.0..=100.0).contains(percent))
                .map(|percent| percent / 100.0),
            temperature: chips
                .iter()
                .find_map(|chip| temperatures(chip).first().map(|(_, celsius)| *celsius)),
            fans: chips.iter().flat_map(|chip| fans_of(chip)).collect(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct CardReadings {
    pub usage: Option<f32>,
    pub temperature: Option<f32>,
    pub fans: Vec<FanSpeed>,
}

/// Every read counts as activity, so an idle card that could power down is
/// left alone for a while and answers with its last readings meanwhile.
#[derive(Default)]
pub struct IdleCards(HashMap<PathBuf, (Instant, CardReadings)>);

impl IdleCards {
    pub fn read(
        &mut self,
        now: Instant,
        cards: &[Card],
        mut read: impl FnMut(&Card) -> CardReadings,
    ) -> Vec<CardReadings> {
        self.0
            .retain(|path, _| cards.iter().any(|card| card.0 == *path));
        cards
            .iter()
            .map(|card| {
                if let Some((since, readings)) = self.0.get(&card.0)
                    && now.duration_since(*since) < REST
                {
                    return readings.clone();
                }
                let readings = read(card);
                let idle = readings != CardReadings::default()
                    && readings.usage.is_none_or(|usage| usage <= IDLE_USAGE);
                if idle && can_sleep(&card.0) {
                    self.0.insert(card.0.clone(), (now, readings.clone()));
                } else {
                    self.0.remove(&card.0);
                }
                readings
            })
            .collect()
    }

    pub fn is_resting(&self, now: Instant, card: &Card) -> bool {
        self.0
            .get(&card.0)
            .is_some_and(|(since, _)| now.duration_since(*since) < REST)
    }
}

impl Sysfs {
    #[cfg_attr(not(target_os = "linux"), allow(dead_code))]
    pub fn system() -> Self {
        Self {
            root: PathBuf::from("/sys"),
        }
    }

    fn chips(&self) -> Vec<PathBuf> {
        children(&self.root.join("class/hwmon"))
            .into_iter()
            .filter(|chip| is_awake(&chip.join("device")))
            .collect()
    }

    /// The graphics cards that are awake.
    pub fn cards(&self) -> Vec<Card> {
        children(&self.root.join("class/drm"))
            .into_iter()
            .filter(|card| {
                card.file_name()
                    .and_then(|name| name.to_str())
                    .and_then(|name| name.strip_prefix("card"))
                    .is_some_and(|index| index.bytes().all(|byte| byte.is_ascii_digit()))
            })
            .map(|card| card.join("device"))
            .filter(|device| is_awake(device))
            .filter_map(|device| device.canonicalize().ok().map(Card))
            .collect()
    }

    pub fn processor_temperature(&self) -> Option<f32> {
        self.chips()
            .into_iter()
            .filter(|chip| {
                text(&chip.join("name"))
                    .is_some_and(|name| PROCESSOR_DRIVERS.contains(&name.as_str()))
            })
            .find_map(|chip| {
                let sensors = temperatures(&chip);
                sensors
                    .iter()
                    .find(|(label, _)| PACKAGE_LABELS.contains(&label.as_str()))
                    .map(|(_, celsius)| *celsius)
                    .or_else(|| hottest(sensors.iter().map(|(_, celsius)| *celsius)))
            })
    }

    /// Every fan but those of a graphics card, which its own readings carry.
    pub fn fans(&self) -> Vec<FanSpeed> {
        let cards = self.cards();
        self.chips()
            .iter()
            .filter(|chip| {
                let device = chip.join("device").canonicalize().ok();
                !cards.iter().any(|card| Some(&card.0) == device.as_ref())
            })
            .flat_map(|chip| fans_of(chip))
            .collect()
    }

    /// The computer's own batteries as one; a wireless mouse reports a `Device`
    /// scope.
    pub fn battery(&self) -> Option<BatteryStatus> {
        let cells: Vec<Cell> = children(&self.root.join("class/power_supply"))
            .into_iter()
            .filter(|supply| text(&supply.join("type")).as_deref() == Some("Battery"))
            .filter(|supply| text(&supply.join("scope")).as_deref() != Some("Device"))
            .filter_map(|supply| Cell::read(&supply))
            .collect();
        combine(&cells)
    }
}

/// How much one battery holds now and when full.
type Charge = (f64, f64);

struct Cell {
    percent: f64,
    energy: Option<Charge>,
    charge: Option<Charge>,
    health: Option<f32>,
    temperature_c: Option<f32>,
    voltage_v: Option<f32>,
    power_watts: Option<f32>,
    state: BatteryState,
    cycle_count: Option<u32>,
}

impl Cell {
    fn read(supply: &Path) -> Option<Self> {
        let amount = |unit: &str| {
            let now: f64 = value(&supply.join(format!("{unit}_now")))?;
            let full: f64 = value(&supply.join(format!("{unit}_full")))?;
            (now >= 0.0 && full > 0.0).then_some((now, full))
        };
        let health_for = |unit: &str| {
            let full: f64 = value(&supply.join(format!("{unit}_full")))?;
            let design: f64 = value(&supply.join(format!("{unit}_full_design")))?;
            (full > 0.0 && design > 0.0).then(|| (full / design).clamp(0.0, 1.0) as f32)
        };
        let voltage_v = value::<f64>(&supply.join("voltage_now"))
            .filter(|uv| *uv > 0.0)
            .map(|uv| (uv / 1_000_000.0) as f32);
        let power_watts = value::<f64>(&supply.join("power_now"))
            .filter(|uw| *uw >= 0.0)
            .map(|uw| (uw / 1_000_000.0) as f32);
        let temperature_c =
            value::<f32>(&supply.join("temp")).and_then(|tenths| plausible_celsius(tenths / 10.0));
        Some(Self {
            percent: value(&supply.join("capacity"))?,
            energy: amount("energy"),
            charge: amount("charge"),
            health: health_for("energy").or_else(|| health_for("charge")),
            temperature_c,
            voltage_v,
            power_watts,
            state: match text(&supply.join("status")).as_deref() {
                Some("Charging") => BatteryState::Charging,
                Some("Discharging") => BatteryState::Discharging,
                _ => BatteryState::PluggedIn,
            },
            cycle_count: value(&supply.join("cycle_count")).filter(|cycles| *cycles > 0),
        })
    }
}

/// One battery keeps the percentage it reports. Several are weighed by what
/// they hold when all of them report it in the same unit, or else averaged.
fn combine(cells: &[Cell]) -> Option<BatteryStatus> {
    let share = |amount: fn(&Cell) -> Option<Charge>| {
        let amounts: Vec<Charge> = cells.iter().map(amount).collect::<Option<_>>()?;
        let now: f64 = amounts.iter().map(|(now, _)| now).sum();
        let full: f64 = amounts.iter().map(|(_, full)| full).sum();
        Some(now / full)
    };
    let level = match cells {
        [] => return None,
        [only] => only.percent / 100.0,
        _ => share(|cell| cell.energy)
            .or_else(|| share(|cell| cell.charge))
            .unwrap_or_else(|| {
                cells.iter().map(|cell| cell.percent).sum::<f64>() / cells.len() as f64 / 100.0
            }),
    };
    let any = |state| cells.iter().any(|cell| cell.state == state);
    let power_watts = {
        let watts: Vec<f32> = cells.iter().filter_map(|cell| cell.power_watts).collect();
        (!watts.is_empty()).then(|| watts.iter().sum())
    };
    Some(BatteryStatus {
        level: level.clamp(0.0, 1.0) as f32,
        state: if any(BatteryState::Charging) {
            BatteryState::Charging
        } else if any(BatteryState::Discharging) {
            BatteryState::Discharging
        } else {
            BatteryState::PluggedIn
        },
        cycle_count: cells.iter().filter_map(|cell| cell.cycle_count).max(),
        health: cells.iter().filter_map(|cell| cell.health).next(),
        full_charge_mah: None,
        design_capacity_mah: None,
        temperature_c: cells
            .iter()
            .filter_map(|cell| cell.temperature_c)
            .reduce(f32::max),
        voltage_v: cells.iter().filter_map(|cell| cell.voltage_v).next(),
        amperage_a: None,
        power_watts,
        adapter_watts: None,
        time_remaining_minutes: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Fixture(PathBuf);

    impl Fixture {
        fn new(files: &[(&str, &str)]) -> Self {
            let root =
                std::env::temp_dir().join(format!("dustbunny-sysfs-{}", uuid::Uuid::new_v4()));
            for (path, content) in files {
                let path = root.join(path);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, format!("{content}\n")).unwrap();
            }
            Self(root)
        }

        fn sysfs(&self) -> Sysfs {
            Sysfs {
                root: self.0.clone(),
            }
        }
    }

    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    #[test]
    fn a_laptop_reports_every_sensor() {
        let fixture = Fixture::new(&[
            ("class/hwmon/hwmon0/name", "nvme"),
            ("class/hwmon/hwmon0/temp1_input", "71000"),
            ("class/hwmon/hwmon1/name", "coretemp"),
            ("class/hwmon/hwmon1/temp1_label", "Core 0"),
            ("class/hwmon/hwmon1/temp1_input", "60000"),
            ("class/hwmon/hwmon1/temp2_label", "Package id 0"),
            ("class/hwmon/hwmon1/temp2_input", "55000"),
            ("class/hwmon/hwmon2/name", "thinkpad"),
            ("class/hwmon/hwmon2/fan1_input", "0"),
            ("class/hwmon/hwmon2/fan2_input", "2400"),
            ("class/drm/card0/device/gpu_busy_percent", "37"),
            ("class/drm/card0/device/hwmon/hwmon3/temp1_input", "48000"),
            ("class/drm/card0-eDP-1/device/gpu_busy_percent", "99"),
            ("class/power_supply/AC/type", "Mains"),
            ("class/power_supply/BAT0/type", "Battery"),
            ("class/power_supply/BAT0/capacity", "67"),
            ("class/power_supply/BAT0/status", "Not charging"),
            ("class/power_supply/BAT0/cycle_count", "445"),
        ]);
        let sysfs = fixture.sysfs();
        assert_eq!(sysfs.processor_temperature(), Some(55.0));
        let cards = sysfs.cards();
        assert_eq!(cards.len(), 1);
        assert_eq!(cards[0].read().usage, Some(0.37));
        assert_eq!(cards[0].read().temperature, Some(48.0));
        let speeds: Vec<u32> = sysfs.fans().iter().map(|fan| fan.rpm).collect();
        assert_eq!(speeds, [0, 2_400]);
        let battery = sysfs.battery().unwrap();
        assert_eq!(battery.state, BatteryState::PluggedIn);
        assert_eq!(battery.cycle_count, Some(445));
    }

    #[test]
    fn a_sleeping_graphics_card_is_left_asleep() {
        let fixture = Fixture::new(&[
            ("class/drm/card1/device/vendor", "0x10de"),
            ("class/drm/card1/device/power/runtime_status", "suspended"),
            ("class/drm/card1/device/gpu_busy_percent", "5"),
        ]);
        assert!(fixture.sysfs().cards().is_empty());
    }

    #[test]
    fn an_idle_card_that_can_sleep_is_left_alone_for_a_while() {
        let reads = |control: &str, boot_vga: &str, usage: f32, seconds: &[u64]| {
            let fixture = Fixture::new(&[
                ("class/drm/card1/device/vendor", "0x10de"),
                ("class/drm/card1/device/power/runtime_status", "active"),
                ("class/drm/card1/device/power/control", control),
                ("class/drm/card1/device/boot_vga", boot_vga),
            ]);
            let cards = fixture.sysfs().cards();
            assert!(cards[0].is_nvidia());
            let readings = CardReadings {
                usage: Some(usage),
                ..CardReadings::default()
            };
            let start = Instant::now();
            let mut idle = IdleCards::default();
            let mut count = 0;
            for second in seconds {
                let answers = idle.read(start + Duration::from_secs(*second), &cards, |_| {
                    count += 1;
                    readings.clone()
                });
                assert_eq!(answers, std::slice::from_ref(&readings));
            }
            count
        };
        let seconds = [0, 2, 4, 28, 30, 32];
        assert_eq!(reads("auto", "0", 0.0, &seconds), 2);
        assert_eq!(reads("auto", "0", 0.4, &seconds), 6);
        assert_eq!(reads("on", "0", 0.0, &seconds), 6);
        assert_eq!(reads("auto", "1", 0.0, &seconds), 6);
    }

    #[test]
    fn a_card_that_slept_is_read_again_once_it_wakes() {
        let fixture = Fixture::new(&[
            ("class/drm/card1/device/power/control", "auto"),
            ("class/drm/card1/device/gpu_busy_percent", "0"),
        ]);
        let sysfs = fixture.sysfs();
        let now = Instant::now();
        let mut idle = IdleCards::default();
        idle.read(now, &sysfs.cards(), Card::read);
        assert!(idle.is_resting(now, &sysfs.cards()[0]));
        idle.read(now, &[], Card::read);
        assert!(!idle.is_resting(now, &sysfs.cards()[0]));
    }

    #[test]
    fn a_graphics_card_fan_is_not_listed_with_the_computer_fans() {
        let fixture = Fixture::new(&[
            ("devices/0000:01:00.0/hwmon/hwmon4/fan1_input", "1500"),
            ("class/drm/card0/dev", "226:0"),
            ("class/hwmon/hwmon1/fan1_input", "900"),
        ]);
        let device = fixture.0.join("devices/0000:01:00.0");
        let chip = device.join("hwmon/hwmon4");
        let link = |from: &Path, to: &str| {
            std::os::unix::fs::symlink(from, fixture.0.join(to)).unwrap();
        };
        link(&device, "class/drm/card0/device");
        link(&device, "devices/0000:01:00.0/hwmon/hwmon4/device");
        link(&chip, "class/hwmon/hwmon4");
        let sysfs = fixture.sysfs();
        assert_eq!(sysfs.fans().len(), 1);
        assert_eq!(sysfs.fans()[0].rpm, 900);
        let cards = sysfs.cards();
        assert_eq!(cards[0].address(), "0000:01:00.0");
        assert_eq!(cards[0].read().fans[0].rpm, 1_500);
    }

    #[test]
    fn a_wireless_mouse_is_not_the_computer_battery() {
        let fixture = Fixture::new(&[
            ("class/power_supply/hidpp_battery_0/type", "Battery"),
            ("class/power_supply/hidpp_battery_0/scope", "Device"),
            ("class/power_supply/hidpp_battery_0/capacity", "20"),
        ]);
        assert_eq!(fixture.sysfs().battery(), None);
    }

    #[test]
    fn two_batteries_read_as_one() {
        let supplies = |unit: Option<&str>| {
            let mut files = vec![
                ("class/power_supply/BAT0/type".to_owned(), "Battery"),
                ("class/power_supply/BAT0/capacity".to_owned(), "5"),
                ("class/power_supply/BAT0/status".to_owned(), "Not charging"),
                ("class/power_supply/BAT0/cycle_count".to_owned(), "12"),
                ("class/power_supply/BAT1/type".to_owned(), "Battery"),
                ("class/power_supply/BAT1/capacity".to_owned(), "90"),
                ("class/power_supply/BAT1/status".to_owned(), "Discharging"),
                ("class/power_supply/BAT1/cycle_count".to_owned(), "300"),
            ];
            if let Some(unit) = unit {
                for (name, amount) in [
                    ("BAT0", ["1000000", "20000000"]),
                    ("BAT1", ["54000000", "60000000"]),
                ] {
                    let path = |part| format!("class/power_supply/{name}/{unit}_{part}");
                    files.push((path("now"), amount[0]));
                    files.push((path("full"), amount[1]));
                }
            }
            let files: Vec<(&str, &str)> = files
                .iter()
                .map(|(path, content)| (path.as_str(), *content))
                .collect();
            Fixture::new(&files).sysfs().battery().unwrap()
        };
        for unit in ["energy", "charge"] {
            let battery = supplies(Some(unit));
            assert!((battery.level - 0.6875).abs() < 1e-6, "{unit}");
            assert_eq!(battery.state, BatteryState::Discharging);
            assert_eq!(battery.cycle_count, Some(300));
        }
        assert!((supplies(None).level - 0.475).abs() < 1e-6);
    }

    #[test]
    fn a_virtual_machine_has_none_of_them() {
        let sysfs = Sysfs {
            root: PathBuf::from("/dustbunny/no-such-sysfs"),
        };
        assert_eq!(sysfs.processor_temperature(), None);
        assert!(sysfs.cards().is_empty());
        assert!(sysfs.fans().is_empty());
        assert_eq!(sysfs.battery(), None);
    }
}
