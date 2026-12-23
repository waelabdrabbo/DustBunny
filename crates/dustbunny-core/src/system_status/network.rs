use super::{ConnectionKind, NetworkRate, Reading};
use std::collections::{HashMap, HashSet};
use std::net::IpAddr;
use std::path::Path;
use std::time::Instant;
use sysinfo::Networks;

const LINUX_INTERFACES: &str = "/sys/class/net";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Totals {
    received: u64,
    sent: u64,
}

struct Baseline {
    at: Instant,
    interfaces: HashMap<String, Totals>,
}

/// Turns each interface's lifetime totals into one rate. Every interface has
/// its own baseline, because one that reconnects returns with the traffic of
/// its whole lifetime.
#[derive(Default)]
pub(super) struct NetworkTracker {
    baseline: Option<Baseline>,
}

impl NetworkTracker {
    pub(super) fn sample(&mut self, networks: &mut Networks) -> Reading<NetworkRate> {
        let now = Instant::now();
        networks.refresh(true);
        let root = cfg!(target_os = "linux").then(|| Path::new(LINUX_INTERFACES));
        let counted = counted_interfaces(networks.keys().map(String::as_str), root);
        let mut ipv4_by_iface: HashMap<String, String> = HashMap::new();
        let interfaces = networks
            .iter()
            .filter(|(name, _)| counted.contains(name.as_str()))
            .map(|(name, data)| {
                if let Some(ip) = data.ip_networks().iter().find_map(|net| match net.addr {
                    IpAddr::V4(v4) if !v4.is_loopback() && !v4.is_link_local() => {
                        Some(v4.to_string())
                    }
                    _ => None,
                }) {
                    ipv4_by_iface.insert(name.clone(), ip);
                }
                let totals = Totals {
                    received: data.total_received(),
                    sent: data.total_transmitted(),
                };
                (name.clone(), totals)
            })
            .collect();
        self.update_with_meta(now, interfaces, &ipv4_by_iface)
    }

    #[cfg(test)]
    pub(super) fn measured_at(&self) -> Option<Instant> {
        self.baseline.as_ref().map(|baseline| baseline.at)
    }

    #[cfg(test)]
    fn update(
        &mut self,
        now: Instant,
        interfaces: HashMap<String, Totals>,
    ) -> Reading<NetworkRate> {
        self.update_with_meta(now, interfaces, &HashMap::new())
    }

    fn update_with_meta(
        &mut self,
        now: Instant,
        interfaces: HashMap<String, Totals>,
        ipv4_by_iface: &HashMap<String, String>,
    ) -> Reading<NetworkRate> {
        if interfaces.is_empty() {
            self.baseline = None;
            return Reading::Unavailable;
        }
        let previous = self.baseline.replace(Baseline {
            at: now,
            interfaces: interfaces.clone(),
        });
        let Some(previous) = previous else {
            return Reading::Measuring;
        };
        let seconds = now.duration_since(previous.at).as_secs_f64();
        let mut known = 0_usize;
        let mut received = 0_u64;
        let mut sent = 0_u64;
        let mut total_received_bytes = 0_u64;
        let mut total_sent_bytes = 0_u64;
        let mut busiest: Option<(&str, u64, u64)> = None;
        for (name, totals) in &interfaces {
            total_received_bytes = total_received_bytes.saturating_add(totals.received);
            total_sent_bytes = total_sent_bytes.saturating_add(totals.sent);
            let Some(before) = previous.interfaces.get(name) else {
                continue;
            };
            known += 1;
            let delta_rx = totals.received.saturating_sub(before.received);
            let delta_tx = totals.sent.saturating_sub(before.sent);
            received = received.saturating_add(delta_rx);
            sent = sent.saturating_add(delta_tx);
            let delta = delta_rx.saturating_add(delta_tx);
            let lifetime = totals.received.saturating_add(totals.sent);
            let replace = match busiest {
                None => true,
                Some((best_name, best_delta, best_lifetime)) => {
                    (delta, lifetime, std::cmp::Reverse(name.as_str()))
                        > (best_delta, best_lifetime, std::cmp::Reverse(best_name))
                }
            };
            if replace {
                busiest = Some((name.as_str(), delta, lifetime));
            }
        }
        if known == 0 || seconds <= 0.0 {
            return Reading::Measuring;
        }
        let active_interface = busiest.map(|(name, _, _)| name.to_owned());
        let connection_kind = active_interface
            .as_deref()
            .map_or(ConnectionKind::Other, classify_interface);
        let ipv4 = active_interface
            .as_deref()
            .and_then(|name| ipv4_by_iface.get(name).cloned())
            .or_else(|| ipv4_by_iface.values().next().cloned());
        Reading::Ready {
            value: NetworkRate {
                received_per_second: received as f64 / seconds,
                sent_per_second: sent as f64 / seconds,
                total_received_bytes,
                total_sent_bytes,
                active_interface,
                connection_kind,
                ipv4,
                proxy: detect_proxy(),
            },
        }
    }
}

fn classify_interface(name: &str) -> ConnectionKind {
    let lower = name.to_ascii_lowercase();
    if lower.contains("wi-fi")
        || lower.contains("wifi")
        || lower.starts_with("wl")
        || (cfg!(target_os = "macos") && lower == "en0")
    {
        ConnectionKind::Wifi
    } else if lower.contains("ethernet") || lower.starts_with("eth") || lower.starts_with("en") {
        ConnectionKind::Ethernet
    } else {
        ConnectionKind::Other
    }
}

fn detect_proxy() -> Option<String> {
    for key in [
        "HTTPS_PROXY",
        "https_proxy",
        "HTTP_PROXY",
        "http_proxy",
        "ALL_PROXY",
        "all_proxy",
    ] {
        if let Ok(value) = std::env::var(key) {
            let trimmed = value.trim();
            if !trimmed.is_empty() {
                return Some(trimmed.to_owned());
            }
        }
    }
    None
}

/// The interfaces whose traffic nothing else repeats. Linux names virtual ones
/// freely but links only hardware to a `device`; a container has no hardware
/// at all, so names decide there.
fn counted_interfaces<'a>(
    names: impl Iterator<Item = &'a str>,
    linux_root: Option<&Path>,
) -> HashSet<&'a str> {
    let named: HashSet<&str> = names.filter(|name| counts_traffic(name)).collect();
    let Some(root) = linux_root else {
        return named;
    };
    let hardware: HashSet<&str> = named
        .iter()
        .copied()
        .filter(|name| root.join(name).join("device").exists())
        .collect();
    if hardware.is_empty() { named } else { hardware }
}

/// Loopback, tunnels, and virtual switches repeat traffic that a physical
/// interface already counted.
fn counts_traffic(interface: &str) -> bool {
    const VIRTUAL: [&str; 21] = [
        "utun",
        "tun",
        "tap",
        "ppp",
        "wg",
        "tailscale",
        "zt",
        "docker",
        "veth",
        "br-",
        "bridge",
        "virbr",
        "vmnet",
        "vnet",
        "bond",
        "team",
        "awdl",
        "llw",
        "gif",
        "stf",
        "vethernet",
    ];
    let name = interface.to_ascii_lowercase();
    let loopback = name.contains("loopback")
        || name
            .strip_prefix("lo")
            .is_some_and(|rest| rest.bytes().all(|byte| byte.is_ascii_digit()));
    !loopback && !VIRTUAL.iter().any(|prefix| name.starts_with(prefix))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const GB: u64 = 1_000_000_000;

    fn totals(entries: &[(&str, u64)]) -> HashMap<String, Totals> {
        entries
            .iter()
            .map(|(name, received)| {
                let totals = Totals {
                    received: *received,
                    sent: 0,
                };
                ((*name).to_owned(), totals)
            })
            .collect()
    }

    fn received(reading: Reading<NetworkRate>) -> Option<f64> {
        reading.value().map(|rate| rate.received_per_second)
    }

    #[test]
    fn a_reconnected_interface_does_not_report_its_lifetime_total() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut tracker = NetworkTracker::default();
        let both = totals(&[("Ethernet", 100), ("Wi-Fi", 40 * GB)]);
        assert_eq!(tracker.update(at(0), both), Reading::Measuring);
        let one = totals(&[("Ethernet", 300)]);
        assert_eq!(received(tracker.update(at(2), one)), Some(100.0));
        let back = totals(&[("Ethernet", 500), ("Wi-Fi", 40 * GB)]);
        assert_eq!(received(tracker.update(at(4), back)), Some(100.0));
        let next = totals(&[("Ethernet", 500), ("Wi-Fi", 40 * GB + 200)]);
        assert_eq!(received(tracker.update(at(6), next)), Some(100.0));
    }

    #[test]
    fn the_only_interface_returning_is_measured_again() {
        let start = Instant::now();
        let at = |seconds| start + Duration::from_secs(seconds);
        let mut tracker = NetworkTracker::default();
        tracker.update(at(0), totals(&[("Wi-Fi", 40 * GB)]));
        assert_eq!(tracker.update(at(2), HashMap::new()), Reading::Unavailable);
        let back = totals(&[("Wi-Fi", 40 * GB)]);
        assert_eq!(tracker.update(at(4), back), Reading::Measuring);
        let swapped = totals(&[("Ethernet", 9 * GB)]);
        assert_eq!(tracker.update(at(6), swapped), Reading::Measuring);
    }

    #[test]
    fn a_restarted_counter_reads_as_no_traffic() {
        let start = Instant::now();
        let mut tracker = NetworkTracker::default();
        tracker.update(start, totals(&[("eth0", 500)]));
        let reading = tracker.update(start + Duration::from_secs(1), totals(&[("eth0", 20)]));
        assert_eq!(received(reading), Some(0.0));
    }

    #[test]
    fn linux_counts_only_hardware_when_there_is_any() {
        let root = std::env::temp_dir().join(format!("dustbunny-net-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(root.join("eth0").join("device")).unwrap();
        std::fs::create_dir_all(root.join("br0")).unwrap();
        let names = ["eth0", "br0", "lxcbr0", "cni0", "eth0.100", "ppp0"];
        assert_eq!(
            counted_interfaces(names.into_iter(), Some(&root)),
            HashSet::from(["eth0"])
        );
        assert_eq!(
            counted_interfaces(["lo", "eth1"].into_iter(), Some(&root)),
            HashSet::from(["eth1"])
        );
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn virtual_interfaces_do_not_count_twice() {
        for name in [
            "lo",
            "lo0",
            "utun3",
            "ppp0",
            "docker0",
            "veth12ab",
            "vEthernet (WSL)",
        ] {
            assert!(!counts_traffic(name), "{name}");
        }
        for name in [
            "en0",
            "eth0",
            "wlp2s0",
            "Wi-Fi",
            "Ethernet",
            "Local Area Connection",
        ] {
            assert!(counts_traffic(name), "{name}");
        }
    }
}
