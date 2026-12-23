use super::{
    BatteryState, BatteryStatus, FanSpeed, Probe, SensorReadings, found_fans, plausible_celsius,
    plausible_fan,
};
use std::ffi::{CStr, c_char, c_void};
use sysinfo::Components;

type CfTypeRef = *const c_void;
type IoObject = u32;

const UTF8: u32 = 0x0800_0100;
const CF_NUMBER_DOUBLE: isize = 13;
const SMC_CALL: u32 = 2;
const SMC_READ_KEY: u8 = 5;
const SMC_KEY_INFO: u8 = 9;
const MAX_FANS: u8 = 8;

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    fn CFRelease(value: CfTypeRef);
    fn CFGetTypeID(value: CfTypeRef) -> usize;
    fn CFStringCreateWithCString(
        allocator: CfTypeRef,
        text: *const c_char,
        encoding: u32,
    ) -> CfTypeRef;
    fn CFStringGetTypeID() -> usize;
    fn CFEqual(a: CfTypeRef, b: CfTypeRef) -> u8;
    fn CFNumberGetTypeID() -> usize;
    fn CFNumberGetValue(number: CfTypeRef, kind: isize, value: *mut c_void) -> u8;
    fn CFBooleanGetTypeID() -> usize;
    fn CFBooleanGetValue(value: CfTypeRef) -> u8;
    fn CFDictionaryGetTypeID() -> usize;
    fn CFDictionaryGetValue(dictionary: CfTypeRef, key: CfTypeRef) -> CfTypeRef;
    fn CFArrayGetCount(array: CfTypeRef) -> isize;
    fn CFArrayGetValueAtIndex(array: CfTypeRef, index: isize) -> CfTypeRef;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOServiceMatching(name: *const c_char) -> *mut c_void;
    fn IOServiceGetMatchingService(port: u32, matching: *mut c_void) -> IoObject;
    fn IOServiceGetMatchingServices(port: u32, matching: CfTypeRef, iterator: *mut IoObject)
    -> i32;
    fn IOIteratorNext(iterator: IoObject) -> IoObject;
    fn IOObjectRelease(object: IoObject) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entry: IoObject,
        key: CfTypeRef,
        allocator: CfTypeRef,
        options: u32,
    ) -> CfTypeRef;
    fn IOServiceOpen(service: IoObject, task: u32, kind: u32, connection: *mut u32) -> i32;
    fn IOServiceClose(connection: u32) -> i32;
    fn IOConnectCallStructMethod(
        connection: u32,
        selector: u32,
        input: *const c_void,
        input_size: usize,
        output: *mut c_void,
        output_size: *mut usize,
    ) -> i32;
    fn IOPSCopyPowerSourcesInfo() -> CfTypeRef;
    fn IOPSCopyPowerSourcesList(info: CfTypeRef) -> CfTypeRef;
    fn IOPSGetPowerSourceDescription(info: CfTypeRef, source: CfTypeRef) -> CfTypeRef;
}

unsafe extern "C" {
    static mach_task_self_: u32;
}

/// An owned Core Foundation value.
struct Owned(CfTypeRef);

impl Owned {
    fn new(value: CfTypeRef) -> Option<Self> {
        (!value.is_null()).then_some(Self(value))
    }

    fn string(text: &CStr) -> Option<Self> {
        // SAFETY: `text` is NUL-terminated and the result is owned.
        Self::new(unsafe { CFStringCreateWithCString(std::ptr::null(), text.as_ptr(), UTF8) })
    }
}

impl Drop for Owned {
    fn drop(&mut self) {
        // SAFETY: `Owned` holds the single reference it was created with.
        unsafe { CFRelease(self.0) };
    }
}

struct Object(IoObject);

impl Drop for Object {
    fn drop(&mut self) {
        // SAFETY: `Object` holds the single reference it was created with.
        unsafe { IOObjectRelease(self.0) };
    }
}

/// A value borrowed from `dictionary`, or null when it is not a dictionary.
fn entry(dictionary: CfTypeRef, key: &CStr) -> CfTypeRef {
    let Some(key) = Owned::string(key) else {
        return std::ptr::null();
    };
    // SAFETY: the type is checked before the dictionary call.
    unsafe {
        if dictionary.is_null() || CFGetTypeID(dictionary) != CFDictionaryGetTypeID() {
            return std::ptr::null();
        }
        CFDictionaryGetValue(dictionary, key.0)
    }
}

fn number(value: CfTypeRef) -> Option<f64> {
    let mut result = 0.0_f64;
    // SAFETY: the type is checked and `result` matches the requested kind.
    let read = unsafe {
        !value.is_null()
            && CFGetTypeID(value) == CFNumberGetTypeID()
            && CFNumberGetValue(value, CF_NUMBER_DOUBLE, (&raw mut result).cast()) != 0
    };
    read.then_some(result)
}

fn boolean(value: CfTypeRef) -> Option<bool> {
    // SAFETY: the type is checked before the boolean call.
    unsafe {
        (!value.is_null() && CFGetTypeID(value) == CFBooleanGetTypeID())
            .then(|| CFBooleanGetValue(value) != 0)
    }
}

fn is_text(value: CfTypeRef, expected: &CStr) -> bool {
    let Some(expected) = Owned::string(expected) else {
        return false;
    };
    // SAFETY: both values are live CF objects.
    unsafe {
        !value.is_null()
            && CFGetTypeID(value) == CFStringGetTypeID()
            && CFEqual(value, expected.0) != 0
    }
}

fn property(object: &Object, key: &CStr) -> Option<Owned> {
    let key = Owned::string(key)?;
    // SAFETY: the entry and key are live; the result is owned.
    Owned::new(unsafe { IORegistryEntryCreateCFProperty(object.0, key.0, std::ptr::null(), 0) })
}

fn service(class: &CStr) -> Option<Object> {
    // SAFETY: the matching dictionary is consumed by the lookup.
    let object = unsafe { IOServiceGetMatchingService(0, IOServiceMatching(class.as_ptr())) };
    (object != 0).then_some(Object(object))
}

fn graphics_usage() -> Option<f32> {
    let mut iterator = 0;
    // SAFETY: the matching dictionary is consumed and the iterator is owned.
    let result = unsafe {
        IOServiceGetMatchingServices(
            0,
            IOServiceMatching(c"IOAccelerator".as_ptr()),
            &raw mut iterator,
        )
    };
    if result != 0 || iterator == 0 {
        return None;
    }
    let iterator = Object(iterator);
    let mut busiest: Option<f64> = None;
    loop {
        // SAFETY: the iterator is live; each returned object is owned.
        let next = unsafe { IOIteratorNext(iterator.0) };
        if next == 0 {
            break;
        }
        let accelerator = Object(next);
        let usage = property(&accelerator, c"PerformanceStatistics")
            .and_then(|statistics| number(entry(statistics.0, c"Device Utilization %")))
            .filter(|percent| (0.0..=100.0).contains(percent));
        if let Some(usage) = usage {
            busiest = Some(busiest.map_or(usage, |current| current.max(usage)));
        }
    }
    busiest.map(|percent| (percent / 100.0) as f32)
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SmcVersion {
    major: u8,
    minor: u8,
    build: u8,
    reserved: u8,
    release: u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SmcLimits {
    version: u16,
    length: u16,
    cpu: u32,
    gpu: u32,
    memory: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SmcKeyInfo {
    size: u32,
    kind: u32,
    attributes: u8,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct SmcMessage {
    key: u32,
    version: SmcVersion,
    limits: SmcLimits,
    info: SmcKeyInfo,
    result: u8,
    status: u8,
    command: u8,
    index: u32,
    bytes: [u8; 32],
}

/// The controller that owns the fans. Only read commands are ever sent.
struct Smc(u32);

impl Smc {
    fn open() -> Option<Self> {
        let service = service(c"AppleSMC")?;
        let mut connection = 0;
        // SAFETY: the service is live and `connection` receives an owned port.
        let result = unsafe { IOServiceOpen(service.0, mach_task_self_, 0, &raw mut connection) };
        (result == 0 && connection != 0).then_some(Self(connection))
    }

    fn call(&self, input: &SmcMessage) -> Option<SmcMessage> {
        let mut output = SmcMessage::default();
        let mut size = std::mem::size_of::<SmcMessage>();
        // SAFETY: both pointers describe whole messages of the stated size.
        let result = unsafe {
            IOConnectCallStructMethod(
                self.0,
                SMC_CALL,
                (&raw const *input).cast(),
                size,
                (&raw mut output).cast(),
                &raw mut size,
            )
        };
        (result == 0 && output.result == 0).then_some(output)
    }

    fn read(&self, key: [u8; 4]) -> Option<f32> {
        let key = u32::from_be_bytes(key);
        let info = self
            .call(&SmcMessage {
                key,
                command: SMC_KEY_INFO,
                ..SmcMessage::default()
            })?
            .info;
        let value = self.call(&SmcMessage {
            key,
            info: SmcKeyInfo {
                size: info.size,
                ..SmcKeyInfo::default()
            },
            command: SMC_READ_KEY,
            ..SmcMessage::default()
        })?;
        decode_smc(info.kind.to_be_bytes(), info.size, value.bytes)
    }

    fn fans(&self) -> Vec<FanSpeed> {
        let count = self.read(*b"FNum").unwrap_or(0.0) as u8;
        (0..count.min(MAX_FANS))
            .filter_map(|index| {
                let digit = b'0' + index;
                let rpm = self.read([b'F', digit, b'A', b'c'])?;
                let max = self.read([b'F', digit, b'M', b'x']);
                (rpm.is_finite() && rpm >= 0.0)
                    .then(|| plausible_fan(rpm as u32, max.map(|max| max as u32)))
                    .flatten()
            })
            .collect()
    }
}

impl Drop for Smc {
    fn drop(&mut self) {
        // SAFETY: `Smc` owns the connection it opened.
        unsafe { IOServiceClose(self.0) };
    }
}

fn decode_smc(kind: [u8; 4], size: u32, bytes: [u8; 32]) -> Option<f32> {
    match (&kind, size) {
        (b"flt ", 4) => Some(f32::from_le_bytes([bytes[0], bytes[1], bytes[2], bytes[3]])),
        (b"fpe2", 2) => Some(f32::from(u16::from_be_bytes([bytes[0], bytes[1]])) / 4.0),
        (b"ui8 ", 1) => Some(f32::from(bytes[0])),
        _ => None,
    }
}

#[derive(Default)]
pub struct PlatformSensors {
    components: Components,
    smc: Option<Smc>,
}

impl PlatformSensors {
    pub fn read(&mut self) -> SensorReadings {
        self.components.refresh(false);
        let labelled: Vec<(&str, f32)> = self
            .components
            .list()
            .iter()
            .filter_map(|part| Some((part.label(), plausible_celsius(part.temperature()?)?)))
            .collect();
        if self.smc.is_none() {
            self.smc = Smc::open();
        }
        SensorReadings {
            graphics: graphics_usage().into(),
            processor_temperature: processor_temperature(&labelled).into(),
            graphics_temperature: average(&labelled, &["GPU"]).into(),
            fans: self
                .smc
                .as_ref()
                .map_or(Probe::Missing, |smc| found_fans(smc.fans())),
        }
    }
}

/// Chips name their sensors differently: core clusters where they are listed,
/// otherwise the die they share, otherwise the Intel package.
fn processor_temperature(sensors: &[(&str, f32)]) -> Option<f32> {
    average(sensors, &["pACC MTR", "eACC MTR"])
        .or_else(|| average(sensors, &["PMU tdie"]))
        .or_else(|| average(sensors, &["PECI CPU"]))
        .or_else(|| average(sensors, &["CPU Proximity"]))
}

fn average(sensors: &[(&str, f32)], prefixes: &[&str]) -> Option<f32> {
    let matching: Vec<f32> = sensors
        .iter()
        .filter(|(label, _)| prefixes.iter().any(|prefix| label.starts_with(prefix)))
        .map(|(_, value)| *value)
        .collect();
    (!matching.is_empty()).then(|| matching.iter().sum::<f32>() / matching.len() as f32)
}

pub fn battery() -> Option<BatteryStatus> {
    // SAFETY: both copies are owned; descriptions are borrowed from `info`.
    let info = Owned::new(unsafe { IOPSCopyPowerSourcesInfo() })?;
    let sources = Owned::new(unsafe { IOPSCopyPowerSourcesList(info.0) })?;
    let count = unsafe { CFArrayGetCount(sources.0) };
    (0..count).find_map(|index| {
        // SAFETY: `index` is within the array.
        let source = unsafe {
            IOPSGetPowerSourceDescription(info.0, CFArrayGetValueAtIndex(sources.0, index))
        };
        if !is_text(entry(source, c"Type"), c"InternalBattery") {
            return None;
        }
        let current = number(entry(source, c"Current Capacity"))?;
        let max = number(entry(source, c"Max Capacity")).filter(|max| *max > 0.0)?;
        let state = if boolean(entry(source, c"Is Charging")) == Some(true) {
            BatteryState::Charging
        } else if is_text(entry(source, c"Power Source State"), c"AC Power") {
            BatteryState::PluggedIn
        } else {
            BatteryState::Discharging
        };
        Some(BatteryStatus {
            level: (current / max).clamp(0.0, 1.0) as f32,
            state,
            cycle_count: service(c"AppleSmartBattery")
                .and_then(|battery| property(&battery, c"CycleCount"))
                .and_then(|cycles| number(cycles.0))
                .map(|cycles| cycles as u32),
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_controller_message_keeps_its_kernel_layout() {
        assert_eq!(std::mem::size_of::<SmcMessage>(), 80);
    }

    #[test]
    fn controller_values_decode_by_type() {
        let bytes = |start: &[u8]| {
            let mut bytes = [0; 32];
            bytes[..start.len()].copy_from_slice(start);
            bytes
        };
        assert_eq!(
            decode_smc(*b"flt ", 4, bytes(&1527.0_f32.to_le_bytes())),
            Some(1527.0)
        );
        assert_eq!(decode_smc(*b"fpe2", 2, bytes(&[0x17, 0xdc])), Some(1527.0));
        assert_eq!(decode_smc(*b"ui8 ", 1, bytes(&[2])), Some(2.0));
        assert_eq!(decode_smc(*b"ch8*", 4, bytes(&[1])), None);
    }

    #[test]
    fn processor_temperature_ignores_battery_and_storage() {
        let shared = [
            ("PMU tdie0", 40.0),
            ("PMU tdie1", 42.0),
            ("PMU tcal", 51.9),
            ("gas gauge battery", 32.0),
            ("NAND CH0 temp", 33.0),
        ];
        assert_eq!(processor_temperature(&shared), Some(41.0));
        let clusters = [
            ("pACC MTR Temp Sensor0", 60.0),
            ("eACC MTR Temp Sensor0", 50.0),
            ("GPU MTR Temp Sensor1", 45.0),
            ("PMU tdie0", 10.0),
        ];
        assert_eq!(processor_temperature(&clusters), Some(55.0));
        assert_eq!(average(&clusters, &["GPU"]), Some(45.0));
        assert_eq!(processor_temperature(&[("Battery", 30.0)]), None);
    }
}
