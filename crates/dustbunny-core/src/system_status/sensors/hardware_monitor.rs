//! Fans that LibreHardwareMonitor reports while its web server runs.
//!
//! The fans on the main board need a kernel driver and administrator rights.
//! That app has both and serves its readings on this computer; this only asks
//! for them and never changes anything there.

use super::{FanSpeed, MAX_PLAUSIBLE_RPM, on_graphics_card, plausible_fan};
use serde::Deserialize;
use std::io::{Read as _, Write as _};
use std::net::{Ipv4Addr, SocketAddr, TcpStream};
use std::time::{Duration, Instant};

const PORT: u16 = 8085;
const CONNECT_LIMIT: Duration = Duration::from_millis(150);
const READ_LIMIT: Duration = Duration::from_millis(500);
/// Windows keeps retrying a closed port, so a missing server costs the whole
/// connect limit each time.
const RETRY: Duration = Duration::from_secs(10);
const MAX_ANSWER: u64 = 8 * 1024 * 1024;
const MAX_NAME: usize = 48;

#[derive(Default)]
pub struct HardwareMonitor {
    /// Shown again when a single answer comes too late.
    last: Vec<FanSpeed>,
    asleep_until: Option<Instant>,
}

impl HardwareMonitor {
    pub fn fans(&mut self) -> Vec<FanSpeed> {
        self.fans_at(SocketAddr::from((Ipv4Addr::LOCALHOST, PORT)))
    }

    fn fans_at(&mut self, server: SocketAddr) -> Vec<FanSpeed> {
        let now = Instant::now();
        if self.asleep_until.is_some_and(|until| now < until) {
            return Vec::new();
        }
        if let Some(fans) = ask(server).and_then(|answer| fans_in(&answer)) {
            self.last.clone_from(&fans);
            return fans;
        }
        if self.last.is_empty() {
            self.asleep_until = Some(now + RETRY);
        }
        std::mem::take(&mut self.last)
    }
}

/// HTTP/1.0 keeps the answer in one piece.
fn ask(server: SocketAddr) -> Option<Vec<u8>> {
    let deadline = Instant::now() + READ_LIMIT;
    let mut stream = TcpStream::connect_timeout(&server, CONNECT_LIMIT).ok()?;
    stream.set_write_timeout(Some(READ_LIMIT)).ok()?;
    write!(
        stream,
        "GET /data.json HTTP/1.0\r\nHost: {server}\r\nConnection: close\r\n\r\n"
    )
    .ok()?;
    let mut answer = Vec::new();
    let mut part = [0u8; 16 * 1024];
    loop {
        let left = deadline.checked_duration_since(Instant::now())?;
        stream
            .set_read_timeout(Some(left.max(Duration::from_millis(1))))
            .ok()?;
        match stream.read(&mut part).ok()? {
            0 => break,
            read => answer.extend_from_slice(&part[..read]),
        }
        if answer.len() as u64 > MAX_ANSWER {
            return None;
        }
    }
    body(&answer).map(<[u8]>::to_vec)
}

fn body(answer: &[u8]) -> Option<&[u8]> {
    let status = answer.split(|byte| *byte == b'\r').next()?;
    if status.split(|byte| *byte == b' ').nth(1)? != b"200" {
        return None;
    }
    let end = answer.windows(4).position(|part| part == b"\r\n\r\n")?;
    Some(&answer[end + 4..])
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "PascalCase")]
struct Node {
    text: String,
    sensor_id: String,
    #[serde(rename = "Type")]
    kind: String,
    value: Option<String>,
    max: Option<String>,
    raw_value: serde_json::Value,
    raw_max: serde_json::Value,
    children: Vec<Node>,
}

impl Node {
    fn collect(self, fans: &mut Vec<FanSpeed>) {
        if self.kind == "Fan" {
            fans.extend(self.fan());
        }
        for child in self.children {
            child.collect(fans);
        }
    }

    /// `None` for a connector that never saw a fan turn. A graphics card only
    /// lists fans it has, so one of those may still rest.
    fn fan(&self) -> Option<FanSpeed> {
        let rpm = speed(&self.raw_value, self.value.as_deref())?;
        let fastest = speed(&self.raw_max, self.max.as_deref()).unwrap_or(rpm);
        let graphics = self.sensor_id.starts_with("/gpu-");
        if !graphics && rpm == 0 && fastest == 0 {
            return None;
        }
        let name: String = self.text.trim().chars().take(MAX_NAME).collect();
        let fan = FanSpeed {
            name: (!name.is_empty()).then_some(name),
            ..plausible_fan(rpm, None)?
        };
        Some(if graphics { on_graphics_card(fan) } else { fan })
    }
}

/// Older versions only send the text, such as `1200 RPM`.
fn speed(raw: &serde_json::Value, text: Option<&str>) -> Option<u32> {
    let rpm = match raw.as_f64() {
        Some(rpm) => rpm,
        None => text?.strip_suffix("RPM")?.trim().parse().ok()?,
    };
    (0.0..=f64::from(MAX_PLAUSIBLE_RPM))
        .contains(&rpm)
        .then(|| rpm.round() as u32)
}

fn fans_in(json: &[u8]) -> Option<Vec<FanSpeed>> {
    let root: Node = serde_json::from_slice(json).ok()?;
    let mut fans = Vec::new();
    root.collect(&mut fans);
    Some(fans)
}

/// The computer's own fans first. Those of the graphics card come from its
/// driver, and from the monitor only when the driver has none.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn with_monitor_fans(card: Vec<FanSpeed>, monitor: Vec<FanSpeed>) -> Vec<FanSpeed> {
    let (seen, mut fans): (Vec<_>, Vec<_>) =
        monitor.into_iter().partition(|fan| fan.on_graphics_card);
    fans.extend(if card.is_empty() { seen } else { card });
    fans
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    const ANSWER: &str = r#"{"id":0,"Text":"Sensor","Value":"Value","Max":"Max","Children":[
        {"id":1,"Text":"PC","Children":[
            {"id":2,"Text":"ITE IT8696E","HardwareId":"/lpc/it8696e/0","Children":[
                {"id":3,"Text":"Fans","Children":[
                    {"id":4,"Text":"CPU Fan","SensorId":"/lpc/it8696e/0/fan/0","Type":"Fan",
                     "Value":"1250 RPM","Max":"1900 RPM","RawValue":1249.6,"RawMax":1900,"Children":[]},
                    {"id":5,"Text":"System Fan #1","SensorId":"/lpc/it8696e/0/fan/1","Type":"Fan",
                     "Value":"0 RPM","Max":"800 RPM","Children":[]},
                    {"id":6,"Text":"System Fan #2","SensorId":"/lpc/it8696e/0/fan/2","Type":"Fan",
                     "Value":"0 RPM","Max":"0 RPM","RawValue":0,"RawMax":0,"Children":[]},
                    {"id":7,"Text":"System Fan #3","SensorId":"/lpc/it8696e/0/fan/3","Type":"Fan",
                     "Value":"-","Max":"-","RawValue":"NaN","RawMax":null,"Children":[]}]},
                {"id":8,"Text":"CPU Fan","SensorId":"/lpc/it8696e/0/control/0","Type":"Control",
                 "Value":"45.0 %","RawValue":45,"Children":[]}]},
            {"id":9,"Text":"GPU","Children":[
                {"id":10,"Text":"GPU Fan 1","SensorId":"/gpu-nvidia/0/fan/1","Type":"Fan",
                 "Value":"0 RPM","Max":"0 RPM","RawValue":0,"RawMax":0,"Children":[]}]}]}]}"#;

    fn listed(fans: &[FanSpeed]) -> Vec<(Option<&str>, u32, bool)> {
        fans.iter()
            .map(|fan| (fan.name.as_deref(), fan.rpm, fan.on_graphics_card))
            .collect()
    }

    #[test]
    fn fans_are_named_and_empty_connectors_left_out() {
        let fans = fans_in(ANSWER.as_bytes()).unwrap();
        assert_eq!(
            listed(&fans),
            [
                (Some("CPU Fan"), 1_250, false),
                (Some("System Fan #1"), 0, false),
                (Some("GPU Fan 1"), 0, true),
            ]
        );
        assert_eq!(fans_in(b"<html>"), None);
    }

    #[test]
    fn a_graphics_card_fan_is_listed_once() {
        let card = vec![on_graphics_card(plausible_fan(700, None).unwrap())];
        let monitor = fans_in(ANSWER.as_bytes()).unwrap();
        let joined = with_monitor_fans(card.clone(), monitor.clone());
        assert_eq!(joined.len(), 3);
        assert_eq!(joined[2], card[0]);
        assert_eq!(with_monitor_fans(Vec::new(), monitor.clone()), monitor);
        assert_eq!(with_monitor_fans(card.clone(), Vec::new()), card);
    }

    fn serve(answer: String) -> (SocketAddr, std::thread::JoinHandle<String>) {
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0)).unwrap();
        let address = listener.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") {
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            stream.write_all(answer.as_bytes()).unwrap();
            String::from_utf8(request).unwrap()
        });
        (address, server)
    }

    #[test]
    fn a_running_monitor_is_asked_and_only_read() {
        let (address, server) = serve(format!("HTTP/1.1 200 OK\r\nA: b\r\n\r\n{ANSWER}"));
        let mut monitor = HardwareMonitor::default();
        assert_eq!(monitor.fans_at(address).len(), 3);
        assert!(monitor.asleep_until.is_none());
        assert!(server.join().unwrap().starts_with("GET /data.json "));

        assert_eq!(monitor.fans_at(address).len(), 3);
        assert!(monitor.fans_at(address).is_empty());
        assert!(monitor.asleep_until.is_some());
    }

    #[test]
    fn a_monitor_that_refuses_is_left_alone_for_a_while() {
        let (address, server) = serve("HTTP/1.1 401 Unauthorized\r\n\r\n".to_owned());
        let mut monitor = HardwareMonitor::default();
        assert!(monitor.fans_at(address).is_empty());
        server.join().unwrap();
        assert!(monitor.asleep_until.is_some());
    }
}
