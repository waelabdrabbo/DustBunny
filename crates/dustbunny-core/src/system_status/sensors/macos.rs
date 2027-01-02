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
    fn CFStringGetCString(
        string: CfTypeRef,
        buffer: *mut c_char,
        buffer_size: isize,
        encoding: u32,
    ) -> u8;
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
    fn IORegistryEntryCreateCFProperties(
        entry: IoObject,
        properties: *mut CfTypeRef,
        allocator: CfTypeRef,
        options: u32,
    ) -> i32;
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

fn string_value(value: CfTypeRef) -> Option<String> {
    let mut buf = [0_i8; 256];
    // SAFETY: type is checked and `buf` has 256 writable bytes.
    let ok = unsafe {
        !value.is_null()
            && CFGetTypeID(value) == CFStringGetTypeID()
            && CFStringGetCString(value, buf.as_mut_ptr(), buf.len() as isize, UTF8) != 0
    };
    if !ok {
        return None;
    }
    // SAFETY: `CFStringGetCString` writes a NUL-terminated UTF-8 string on success.
    unsafe { CStr::from_ptr(buf.as_ptr()) }
        .to_str()
        .ok()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(str::to_owned)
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

fn properties(object: &Object) -> Option<Owned> {
    let mut dict: CfTypeRef = std::ptr::null();
    // SAFETY: `object` is live and `dict` receives an owned CFDictionary on success.
    let result =
        unsafe { IORegistryEntryCreateCFProperties(object.0, &raw mut dict, std::ptr::null(), 0) };
    (result == 0).then(|| Owned::new(dict)).flatten()
}

fn service(class: &CStr) -> Option<Object> {
    // SAFETY: the matching dictionary is consumed by the lookup.
    let object = unsafe { IOServiceGetMatchingService(0, IOServiceMatching(class.as_ptr())) };
    (object != 0).then_some(Object(object))
}

pub fn gpu_info() -> (Option<String>, Option<u32>) {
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
        return (None, None);
    }
    let iterator = Object(iterator);
    let mut name: Option<String> = None;
    let mut cores: Option<u32> = None;
    loop {
        // SAFETY: the iterator is live; each returned object is owned.
        let next = unsafe { IOIteratorNext(iterator.0) };
        if next == 0 {
            break;
        }
        let accelerator = Object(next);
        if let Some(props) = properties(&accelerator) {
            if name.is_none() {
                name = string_value(entry(props.0, c"model"));
            }
            if cores.is_none() {
                cores = number(entry(props.0, c"gpu-core-count"))
                    .filter(|c| *c > 0.0 && *c < 1024.0)
                    .map(|c| c as u32);
            }
        }
        if name.is_some() && cores.is_some() {
            break;
        }
    }
    (name, cores)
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

    fn gpu_temperature(&self) -> Option<f32> {
        const KEYS: [[u8; 4]; 6] = [*b"Tg0f", *b"Tg0j", *b"Tg0D", *b"Tg0P", *b"TG0P", *b"TG0D"];
        let readings: Vec<f32> = KEYS
            .into_iter()
            .filter_map(|key| self.read(key).and_then(plausible_celsius))
            .collect();
        (!readings.is_empty()).then(|| readings.iter().sum::<f32>() / readings.len() as f32)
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
        let gpu_temp = average(&labelled, &["GPU", "gACC MTR"])
            .or_else(|| self.smc.as_ref().and_then(Smc::gpu_temperature));
        SensorReadings {
            graphics: graphics_usage().into(),
            graphics_by_process: None,
            processor_temperature: processor_temperature(&labelled).into(),
            graphics_temperature: gpu_temp.into(),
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
        let time_key = match state {
            BatteryState::Charging => c"Time to Full Charge",
            BatteryState::Discharging => c"Time to Empty",
            BatteryState::PluggedIn => c"Time to Empty",
        };
        let time_remaining_minutes = if state == BatteryState::PluggedIn {
            None
        } else {
            number(entry(source, time_key))
                .filter(|minutes| minutes.is_finite() && *minutes > 0.0 && *minutes < 10_000.0)
                .map(|minutes| minutes as u32)
        };

        let smart_props = service(c"AppleSmartBattery").and_then(|battery| properties(&battery));
        let smart_entry = |key: &CStr| {
            smart_props
                .as_ref()
                .map_or(std::ptr::null(), |dict| entry(dict.0, key))
        };
        let smart_num = |key: &CStr| number(smart_entry(key));
        let battery_data = smart_entry(c"BatteryData");
        let data_num = |key: &CStr| number(entry(battery_data, key));
        let cycle_count = smart_num(c"CycleCount")
            .filter(|cycles| *cycles >= 0.0)
            .map(|cycles| cycles as u32);
        let full_charge_mah = data_num(c"FullChargeCapacity")
            .or_else(|| data_num(c"AppleRawMaxCapacity"))
            .or_else(|| data_num(c"NominalChargeCapacity"))
            .or_else(|| smart_num(c"AppleRawMaxCapacity"))
            .filter(|mah| *mah > 0.0 && *mah < 100_000.0)
            .map(|mah| mah as u32);
        let design_capacity_mah = data_num(c"DesignCapacity")
            .or_else(|| smart_num(c"DesignCapacity"))
            .filter(|mah| *mah > 0.0 && *mah < 100_000.0)
            .map(|mah| mah as u32);
        let health = match (full_charge_mah, design_capacity_mah) {
            (Some(full), Some(design)) if design > 0 => {
                Some((full as f32 / design as f32).clamp(0.0, 1.0))
            }
            _ => None,
        };
        let temperature_c =
            smart_num(c"Temperature").and_then(|raw| plausible_celsius((raw / 100.0) as f32));
        let voltage_v = smart_num(c"Voltage")
            .filter(|mv| *mv > 0.0 && *mv < 100_000.0)
            .map(|mv| (mv / 1000.0) as f32);
        let amperage_a = smart_num(c"InstantAmperage")
            .or_else(|| smart_num(c"Amperage"))
            .filter(|ma| ma.is_finite() && ma.abs() < 100_000.0)
            .map(|ma| (ma / 1000.0) as f32);
        let telemetry = smart_entry(c"PowerTelemetryData");
        let telemetry_power_w = number(entry(telemetry, c"SystemPowerIn"))
            .or_else(|| number(entry(telemetry, c"BatteryPower")))
            .filter(|mw| mw.is_finite() && *mw > 0.0 && *mw < 500_000.0)
            .map(|mw| (mw / 1000.0) as f32);
        let power_watts = telemetry_power_w.or_else(|| match (voltage_v, amperage_a) {
            (Some(v), Some(a)) => Some((v * a).abs()),
            _ => None,
        });
        let adapter_watts = number(entry(smart_entry(c"AdapterDetails"), c"Watts"))
            .filter(|watts| *watts > 0.0 && *watts < 1000.0)
            .map(|watts| watts as u32);

        Some(BatteryStatus {
            level: (current / max).clamp(0.0, 1.0) as f32,
            state,
            cycle_count,
            health,
            full_charge_mah,
            design_capacity_mah,
            temperature_c,
            voltage_v,
            amperage_a,
            power_watts,
            adapter_watts,
            time_remaining_minutes,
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
