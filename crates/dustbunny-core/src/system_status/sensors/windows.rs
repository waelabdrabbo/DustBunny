use super::hardware_monitor::{HardwareMonitor, with_monitor_fans};
use super::{
    BatteryState, BatteryStatus, Probe, SensorReadings, found_fans, on_graphics_card,
    plausible_celsius, plausible_fan,
};
use std::collections::HashMap;
use std::ffi::c_void;
use windows_sys::Wdk::Graphics::Direct3D::{
    D3DKMT_ADAPTER_PERFDATA, D3DKMT_ADAPTER_PERFDATACAPS, D3DKMT_ADAPTERINFO,
    D3DKMT_ADAPTERREGISTRYINFO, D3DKMT_CLOSEADAPTER, D3DKMT_ENUMADAPTERS2, D3DKMT_QUERYADAPTERINFO,
    D3DKMT_SEGMENTSIZEINFO, D3DKMTCloseAdapter, D3DKMTEnumAdapters2, D3DKMTQueryAdapterInfo,
    KMTQAITYPE_ADAPTERPERFDATA, KMTQAITYPE_ADAPTERPERFDATA_CAPS, KMTQAITYPE_ADAPTERREGISTRYINFO,
    KMTQAITYPE_GETSEGMENTSIZE, KMTQUERYADAPTERINFOTYPE,
};
use windows_sys::Win32::Foundation::{FreeLibrary, HMODULE};
use windows_sys::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows_sys::Win32::System::Performance::{
    PDH_CSTATUS_NEW_DATA, PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE,
    PDH_HCOUNTER, PDH_HQUERY, PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery,
    PdhCollectQueryData, PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows_sys::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};

const ENGINE_COUNTER: &str = r"\GPU Engine(*)\Utilization Percentage";
const NO_BATTERY: u8 = 128;
const CHARGING: u8 = 8;
const UNKNOWN: u8 = 255;

/// The counters behind Task Manager's GPU column.
struct EngineCounter {
    query: PDH_HQUERY,
    counter: PDH_HCOUNTER,
    collected: bool,
}

// SAFETY: PDH handles are not tied to a thread, and the sampler that owns this
// one is only used behind a lock.
unsafe impl Send for EngineCounter {}

impl EngineCounter {
    fn open() -> Option<Self> {
        let mut query: PDH_HQUERY = std::ptr::null_mut();
        // SAFETY: `query` receives an owned handle.
        if unsafe { PdhOpenQueryW(std::ptr::null(), 0, &raw mut query) } != 0 {
            return None;
        }
        let mut engine = Self {
            query,
            counter: std::ptr::null_mut(),
            collected: false,
        };
        let path: Vec<u16> = ENGINE_COUNTER.encode_utf16().chain([0]).collect();
        // SAFETY: the path is NUL-terminated and the query is live.
        let added = unsafe {
            PdhAddEnglishCounterW(engine.query, path.as_ptr(), 0, &raw mut engine.counter)
        };
        (added == 0).then_some(engine)
    }

    fn read(&mut self) -> (Probe<f32>, Option<HashMap<u32, f32>>) {
        // SAFETY: the query is live.
        if unsafe { PdhCollectQueryData(self.query) } != 0 {
            return (Probe::Missing, None);
        }
        if !self.collected {
            self.collected = true;
            return (Probe::Pending, None);
        }
        let values = self.values();
        let busiest = busiest_engine(&values);
        let by_process = busiest.map(|_| busiest_by_process(&values));
        (busiest.into(), by_process)
    }

    fn values(&self) -> Vec<(String, f64)> {
        let mut size = 0;
        let mut count = 0;
        // SAFETY: a null buffer of size zero asks for the needed size.
        let status = unsafe {
            PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &raw mut size,
                &raw mut count,
                std::ptr::null_mut(),
            )
        };
        if status != PDH_MORE_DATA || size == 0 {
            return Vec::new();
        }
        let item_size = std::mem::size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>();
        let mut buffer =
            vec![PDH_FMT_COUNTERVALUE_ITEM_W::default(); (size as usize).div_ceil(item_size)];
        // SAFETY: the buffer is aligned for the items and at least `size` bytes.
        let status = unsafe {
            PdhGetFormattedCounterArrayW(
                self.counter,
                PDH_FMT_DOUBLE,
                &raw mut size,
                &raw mut count,
                buffer.as_mut_ptr(),
            )
        };
        if status != 0 {
            return Vec::new();
        }
        buffer
            .iter()
            .take(count as usize)
            .filter(|item| {
                matches!(
                    item.FmtValue.CStatus,
                    PDH_CSTATUS_VALID_DATA | PDH_CSTATUS_NEW_DATA
                )
            })
            // SAFETY: the double format fills `doubleValue`, and each name
            // points into `buffer`.
            .map(|item| unsafe { (wide_text(item.szName), item.FmtValue.Anonymous.doubleValue) })
            .collect()
    }
}

impl Drop for EngineCounter {
    fn drop(&mut self) {
        // SAFETY: the query is owned here; closing it frees its counters.
        unsafe { PdhCloseQuery(self.query) };
    }
}

/// # Safety
/// `text` is null or points to a NUL-terminated UTF-16 string.
unsafe fn wide_text(text: *const u16) -> String {
    if text.is_null() {
        return String::new();
    }
    let mut length = 0;
    // SAFETY: the caller guarantees a terminator.
    unsafe {
        while *text.add(length) != 0 {
            length += 1;
        }
        String::from_utf16_lossy(std::slice::from_raw_parts(text, length))
    }
}

/// Instances are per process and engine (`pid_4_luid_…_engtype_3D`). Summing
/// an engine over its processes and taking the busiest matches Task Manager.
fn busiest_engine(values: &[(String, f64)]) -> Option<f32> {
    let mut engines: HashMap<&str, f64> = HashMap::new();
    for (name, percent) in values {
        let engine = name.find("luid_").map_or(name.as_str(), |at| &name[at..]);
        *engines.entry(engine).or_default() += percent.max(0.0);
    }
    engines
        .into_values()
        .reduce(f64::max)
        .map(|percent| (percent / 100.0).clamp(0.0, 1.0) as f32)
}

/// Each process's share of the engine it uses most.
fn busiest_by_process(values: &[(String, f64)]) -> HashMap<u32, f32> {
    let mut processes: HashMap<u32, f32> = HashMap::new();
    for (name, percent) in values {
        let pid = name
            .strip_prefix("pid_")
            .and_then(|rest| rest.split('_').next()?.parse().ok());
        if let Some(pid) = pid {
            let share = (percent / 100.0).clamp(0.0, 1.0) as f32;
            let busiest = processes.entry(pid).or_default();
            *busiest = busiest.max(share);
        }
    }
    processes
}

struct Adapter(u32);

impl Adapter {
    fn all() -> Vec<Self> {
        let mut list = D3DKMT_ENUMADAPTERS2::default();
        // SAFETY: a null array asks for the adapter count.
        if unsafe { D3DKMTEnumAdapters2(&raw mut list) } < 0 || list.NumAdapters == 0 {
            return Vec::new();
        }
        let mut infos = vec![D3DKMT_ADAPTERINFO::default(); list.NumAdapters as usize];
        list.pAdapters = infos.as_mut_ptr();
        // SAFETY: the array holds `NumAdapters` entries.
        if unsafe { D3DKMTEnumAdapters2(&raw mut list) } < 0 {
            return Vec::new();
        }
        infos
            .iter()
            .take(list.NumAdapters as usize)
            .map(|info| Self(info.hAdapter))
            .collect()
    }

    fn query<T: Default>(&self, kind: KMTQUERYADAPTERINFOTYPE) -> Option<T> {
        let mut data = T::default();
        let mut query = D3DKMT_QUERYADAPTERINFO {
            hAdapter: self.0,
            Type: kind,
            pPrivateDriverData: (&raw mut data).cast::<c_void>(),
            PrivateDriverDataSize: std::mem::size_of::<T>() as u32,
        };
        // SAFETY: the data pointer and size describe one `T`.
        (unsafe { D3DKMTQueryAdapterInfo(&raw mut query) } >= 0).then_some(data)
    }
}

impl Drop for Adapter {
    fn drop(&mut self) {
        // SAFETY: the enumeration handed over this handle.
        unsafe { D3DKMTCloseAdapter(&D3DKMT_CLOSEADAPTER { hAdapter: self.0 }) };
    }
}

/// The graphics card with the most memory of its own, which passes over the
/// processor's built-in graphics and the software renderer.
pub fn gpu_name() -> Option<String> {
    Adapter::all()
        .iter()
        .filter_map(|adapter| {
            let memory = adapter
                .query::<D3DKMT_SEGMENTSIZEINFO>(KMTQAITYPE_GETSEGMENTSIZE)?
                .DedicatedVideoMemorySize;
            let info =
                adapter.query::<D3DKMT_ADAPTERREGISTRYINFO>(KMTQAITYPE_ADAPTERREGISTRYINFO)?;
            let text = info.AdapterString;
            let end = text
                .iter()
                .position(|unit| *unit == 0)
                .unwrap_or(text.len());
            let name = String::from_utf16_lossy(&text[..end]).trim().to_owned();
            (memory > 0 && !name.is_empty()).then_some((memory, name))
        })
        .max_by_key(|(memory, _)| *memory)
        .map(|(_, name)| name)
}

/// Read-only handle to the installed NVIDIA Management Library (`nvml.dll`),
/// which reports real GPU fan RPMs where WDDM `D3DKMT_ADAPTER_PERFDATA` leaves
/// `FanRPM` at 0.
struct Nvml {
    lib: HMODULE,
    shutdown: unsafe extern "C" fn() -> i32,
    device_count: unsafe extern "C" fn(*mut u32) -> i32,
    device_by_index: unsafe extern "C" fn(u32, *mut *mut c_void) -> i32,
    num_fans: unsafe extern "C" fn(*mut c_void, *mut u32) -> i32,
    fan_speed_rpm: unsafe extern "C" fn(*mut c_void, *mut NvmlFanSpeedInfo) -> i32,
}

#[repr(C)]
struct NvmlFanSpeedInfo {
    version: u32,
    fan: u32,
    speed: u32,
}

// SAFETY: NVML is thread-safe and `PlatformSensors` is held behind a lock.
unsafe impl Send for Nvml {}

impl Nvml {
    /// # Safety
    /// `T` is the C function pointer type `nvml.dll` declares for `symbol`.
    unsafe fn symbol<T: Copy>(lib: HMODULE, symbol: &[u8]) -> Option<T> {
        const { assert!(size_of::<T>() == size_of::<*mut c_void>()) };
        // SAFETY: `lib` is loaded and `symbol` is NUL-terminated.
        let addr = unsafe { GetProcAddress(lib, symbol.as_ptr()) }?;
        // SAFETY: the caller names the matching function pointer type.
        Some(unsafe { std::mem::transmute_copy(&addr) })
    }

    fn open() -> Option<Self> {
        let name: Vec<u16> = "nvml.dll".encode_utf16().chain([0]).collect();
        // SAFETY: NUL-terminated library name.
        let lib = unsafe { LoadLibraryW(name.as_ptr()) };
        if lib.is_null() {
            return None;
        }
        // SAFETY: each type matches the declaration in `nvml.h`.
        let loaded = unsafe {
            (|| {
                let init: unsafe extern "C" fn() -> i32 = Self::symbol(lib, b"nvmlInit_v2\0")?;
                let shutdown = Self::symbol(lib, b"nvmlShutdown\0")?;
                let device_count = Self::symbol(lib, b"nvmlDeviceGetCount_v2\0")?;
                let device_by_index = Self::symbol(lib, b"nvmlDeviceGetHandleByIndex_v2\0")?;
                let num_fans = Self::symbol(lib, b"nvmlDeviceGetNumFans\0")?;
                let fan_speed_rpm = Self::symbol(lib, b"nvmlDeviceGetFanSpeedRPM\0")?;
                if init() != 0 {
                    return None;
                }
                Some(Self {
                    lib,
                    shutdown,
                    device_count,
                    device_by_index,
                    num_fans,
                    fan_speed_rpm,
                })
            })()
        };
        if loaded.is_none() {
            // SAFETY: `lib` was loaded above and is not owned by a `Self`.
            unsafe { FreeLibrary(lib) };
        }
        loaded
    }

    fn fans(&self, max_rpm: Option<u32>) -> Vec<super::FanSpeed> {
        let mut count = 0u32;
        if unsafe { (self.device_count)(&raw mut count) } != 0 {
            return Vec::new();
        }
        let version = (1u32 << 24) | std::mem::size_of::<NvmlFanSpeedInfo>() as u32;
        let mut out = Vec::new();
        for index in 0..count {
            let mut device: *mut c_void = std::ptr::null_mut();
            if unsafe { (self.device_by_index)(index, &raw mut device) } != 0 || device.is_null() {
                continue;
            }
            let mut fan_count = 0u32;
            if unsafe { (self.num_fans)(device, &raw mut fan_count) } != 0 {
                continue;
            }
            for fan in 0..fan_count {
                let mut info = NvmlFanSpeedInfo {
                    version,
                    fan,
                    speed: 0,
                };
                if unsafe { (self.fan_speed_rpm)(device, &raw mut info) } == 0 {
                    out.extend(plausible_fan(info.speed, max_rpm));
                }
            }
        }
        out
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: `nvmlInit_v2` succeeded in `open` and `self.lib` is owned here.
        unsafe {
            let _ = (self.shutdown)();
            FreeLibrary(self.lib);
        }
    }
}

/// Processor temperature has no source here: Windows only exposes it to kernel
/// drivers, and its thermal zones are not the processor. The fans on the main
/// board are out of reach for the same reason, so LibreHardwareMonitor reports
/// them while it runs.
#[derive(Default)]
pub struct PlatformSensors {
    engines: Option<EngineCounter>,
    nvml: Option<Nvml>,
    nvml_tried: bool,
    monitor: HardwareMonitor,
}

impl PlatformSensors {
    pub fn read(&mut self) -> SensorReadings {
        if self.engines.is_none() {
            self.engines = EngineCounter::open();
        }
        if !self.nvml_tried {
            self.nvml_tried = true;
            self.nvml = Nvml::open();
        }
        let mut hottest: Option<f32> = None;
        let mut d3d_fans = Vec::new();
        let mut d3d_max_rpm: Option<u32> = None;
        for adapter in Adapter::all() {
            let Some(data) = adapter.query::<D3DKMT_ADAPTER_PERFDATA>(KMTQAITYPE_ADAPTERPERFDATA)
            else {
                continue;
            };
            if let Some(celsius) = plausible_celsius(data.Temperature as f32 / 10.0) {
                hottest = Some(hottest.map_or(celsius, |current| current.max(celsius)));
            }
            let max_rpm = adapter
                .query::<D3DKMT_ADAPTER_PERFDATACAPS>(KMTQAITYPE_ADAPTERPERFDATA_CAPS)
                .map_or(0, |caps| caps.MaxFanRPM);
            if max_rpm > 0 {
                d3d_max_rpm = Some(d3d_max_rpm.map_or(max_rpm, |cur| cur.max(max_rpm)));
            }
            if data.FanRPM > 0 || max_rpm > 0 {
                d3d_fans.extend(plausible_fan(data.FanRPM, Some(max_rpm)));
            }
        }
        let nvml_fans = self
            .nvml
            .as_ref()
            .map(|nvml| nvml.fans(d3d_max_rpm))
            .unwrap_or_default();
        let fans = if !nvml_fans.is_empty() {
            nvml_fans
        } else {
            d3d_fans
        };
        let fans = with_monitor_fans(
            fans.into_iter().map(on_graphics_card).collect(),
            self.monitor.fans(),
        );
        let (graphics, graphics_by_process) = self
            .engines
            .as_mut()
            .map_or((Probe::Missing, None), EngineCounter::read);
        SensorReadings {
            graphics,
            graphics_by_process,
            processor_temperature: Probe::Missing,
            graphics_temperature: hottest.into(),
            fans: found_fans(fans),
        }
    }
}

pub fn battery() -> Option<BatteryStatus> {
    let mut power = SYSTEM_POWER_STATUS::default();
    // SAFETY: `power` is a writable status block.
    if unsafe { GetSystemPowerStatus(&raw mut power) } == 0 {
        return None;
    }
    battery_from(&power)
}

fn battery_from(power: &SYSTEM_POWER_STATUS) -> Option<BatteryStatus> {
    if power.BatteryFlag == UNKNOWN
        || power.BatteryFlag & NO_BATTERY != 0
        || power.BatteryLifePercent > 100
    {
        return None;
    }
    let state = if power.BatteryFlag & CHARGING != 0 {
        BatteryState::Charging
    } else if power.ACLineStatus == 1 {
        BatteryState::PluggedIn
    } else {
        BatteryState::Discharging
    };
    let time_remaining_minutes = if state == BatteryState::Discharging
        && power.BatteryLifeTime != u32::MAX
        && power.BatteryLifeTime > 0
    {
        Some(power.BatteryLifeTime / 60)
    } else {
        None
    };
    Some(BatteryStatus {
        level: f32::from(power.BatteryLifePercent) / 100.0,
        state,
        cycle_count: None,
        health: None,
        full_charge_mah: None,
        design_capacity_mah: None,
        temperature_c: None,
        voltage_v: None,
        amperage_a: None,
        power_watts: None,
        adapter_watts: None,
        time_remaining_minutes,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engines_add_up_across_processes_and_the_busiest_wins() {
        let values = [
            (
                "pid_1_luid_0x0_0x1_phys_0_eng_0_engtype_3D".to_owned(),
                30.0,
            ),
            (
                "pid_2_luid_0x0_0x1_phys_0_eng_0_engtype_3D".to_owned(),
                25.0,
            ),
            (
                "pid_2_luid_0x0_0x1_phys_0_eng_1_engtype_Copy".to_owned(),
                40.0,
            ),
        ];
        assert!((busiest_engine(&values).unwrap() - 0.55).abs() < 1e-6);
        assert_eq!(busiest_engine(&[]), None);
        assert_eq!(
            busiest_by_process(&values),
            HashMap::from([(1, 0.3), (2, 0.4)])
        );
    }

    #[test]
    fn a_desktop_without_a_battery_reports_none() {
        let mut power = SYSTEM_POWER_STATUS {
            ACLineStatus: 1,
            BatteryFlag: NO_BATTERY,
            BatteryLifePercent: UNKNOWN,
            ..SYSTEM_POWER_STATUS::default()
        };
        assert_eq!(battery_from(&power), None);
        power.BatteryFlag = 1;
        power.BatteryLifePercent = 80;
        assert_eq!(battery_from(&power).unwrap().state, BatteryState::PluggedIn);
    }

    #[test]
    fn nvml_reads_fans_when_available() {
        let Some(nvml) = Nvml::open() else {
            return;
        };
        let fans = nvml.fans(None);
        for fan in &fans {
            assert!(fan.rpm <= super::super::MAX_PLAUSIBLE_RPM);
        }
    }
}
