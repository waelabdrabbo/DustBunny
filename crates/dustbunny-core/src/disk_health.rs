//! Read-only, unprivileged S.M.A.R.T. disk health probing.
//!
//! Probes local physical `disk_id` values concurrently via `std::thread::scope`,
//! caches results for 5 minutes (invalidated on mount/unmount), and degrades
//! cleanly to `HealthStatus::Unavailable` on enclosures, VMs, or permission
//! boundaries without ever prompting for elevation.

use crate::now_rfc3339;
use crate::volumes::{VolumeInfo, list_volumes_with_disks};
use plist::Value as PlistValue;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::io::Cursor;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

const CACHE_TTL: Duration = Duration::from_secs(5 * 60);
const WARNING_WEAR_PCT: u8 = 90;
const WARNING_TEMP_C: i16 = 65;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HealthStatus {
    Verified,
    Warning,
    Failing,
    Unavailable,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiskHealth {
    pub disk_id: String,
    pub status: HealthStatus,
    pub temperature_c: Option<i16>,
    pub wear_used_pct: Option<u8>,
    #[serde(default)]
    pub available_spare_pct: Option<u8>,
    #[serde(default)]
    pub data_written_bytes: Option<u64>,
    pub power_on_hours: Option<u64>,
    pub critical_warning: bool,
    pub source: String,
    pub checked_at: String,
}

impl DiskHealth {
    pub fn unavailable(
        disk_id: impl Into<String>,
        source: impl Into<String>,
        checked_at: String,
    ) -> Self {
        Self {
            disk_id: disk_id.into(),
            status: HealthStatus::Unavailable,
            temperature_c: None,
            wear_used_pct: None,
            available_spare_pct: None,
            data_written_bytes: None,
            power_on_hours: None,
            critical_warning: false,
            source: source.into(),
            checked_at,
        }
    }
}

struct CachedHealth {
    fetched_at: Instant,
    entries: HashMap<String, DiskHealth>,
}

static HEALTH_CACHE: OnceLock<Mutex<Option<CachedHealth>>> = OnceLock::new();

fn cache_slot() -> &'static Mutex<Option<CachedHealth>> {
    HEALTH_CACHE.get_or_init(|| Mutex::new(None))
}

pub fn invalidate_disk_health_cache() {
    if let Ok(mut guard) = cache_slot().lock() {
        *guard = None;
    }
}

pub fn probe_disks_health() -> Vec<DiskHealth> {
    let volumes = list_volumes_with_disks();
    probe_disks_health_for(&volumes)
}

pub fn probe_disks_health_for(volumes: &[VolumeInfo]) -> Vec<DiskHealth> {
    let disk_ids: Vec<String> = volumes
        .iter()
        .filter(|volume| !volume.network && !volume.disk_id.trim().is_empty())
        .map(|volume| volume.disk_id.trim().to_owned())
        .collect::<BTreeSet<_>>()
        .into_iter()
        .collect();

    if disk_ids.is_empty() {
        return Vec::new();
    }

    if let Ok(guard) = cache_slot().lock()
        && let Some(cached) = guard.as_ref()
        && cached.fetched_at.elapsed() < CACHE_TTL
        && disk_ids.iter().all(|id| cached.entries.contains_key(id))
    {
        return disk_ids
            .iter()
            .filter_map(|id| cached.entries.get(id).cloned())
            .collect();
    }

    let checked_at = now_rfc3339();
    let results: Vec<DiskHealth> = std::thread::scope(|scope| {
        let handles: Vec<_> = disk_ids
            .iter()
            .map(|disk_id| {
                let id = disk_id.clone();
                let ts = checked_at.clone();
                scope.spawn(move || probe_single_disk(&id, &ts))
            })
            .collect();
        handles
            .into_iter()
            .filter_map(|handle| handle.join().ok())
            .collect()
    });

    if let Ok(mut guard) = cache_slot().lock() {
        let mut entries = HashMap::with_capacity(results.len());
        for entry in &results {
            entries.insert(entry.disk_id.clone(), entry.clone());
        }
        *guard = Some(CachedHealth {
            fetched_at: Instant::now(),
            entries,
        });
    }

    results
}

pub fn classify_health(
    smart_passed: Option<bool>,
    temperature_c: Option<i16>,
    wear_used_pct: Option<u8>,
    critical_warning: bool,
) -> HealthStatus {
    if smart_passed == Some(false) || critical_warning || wear_used_pct.is_some_and(|w| w >= 100) {
        return HealthStatus::Failing;
    }
    if wear_used_pct.is_some_and(|w| w >= WARNING_WEAR_PCT)
        || temperature_c.is_some_and(|t| t >= WARNING_TEMP_C)
    {
        return HealthStatus::Warning;
    }
    if smart_passed == Some(true) || wear_used_pct.is_some() || temperature_c.is_some() {
        return HealthStatus::Verified;
    }
    HealthStatus::Unavailable
}

pub fn parse_diskutil_smart_plist(bytes: &[u8], disk_id: &str, checked_at: &str) -> DiskHealth {
    let Ok(PlistValue::Dictionary(dict)) = PlistValue::from_reader(Cursor::new(bytes)) else {
        return DiskHealth::unavailable(disk_id, "diskutil", checked_at.to_owned());
    };
    let raw = dict
        .get("SMARTStatus")
        .and_then(PlistValue::as_string)
        .map(str::trim)
        .unwrap_or("");
    let lower = raw.to_ascii_lowercase();
    let (smart_passed, critical_warning) = match lower.as_str() {
        "verified" => (Some(true), false),
        "failing" | "failed" => (Some(false), true),
        _ => (None, false),
    };
    DiskHealth {
        disk_id: disk_id.to_owned(),
        status: classify_health(smart_passed, None, None, critical_warning),
        temperature_c: None,
        wear_used_pct: None,
        available_spare_pct: None,
        data_written_bytes: None,
        power_on_hours: None,
        critical_warning,
        source: "diskutil".to_owned(),
        checked_at: checked_at.to_owned(),
    }
}

pub fn parse_nvme_smart_log(
    raw: &[u8; 512],
    disk_id: &str,
    source: &str,
    checked_at: &str,
) -> Option<DiskHealth> {
    const NVME_DATA_UNIT_BYTES: u128 = 512_000;

    let critical_warning = raw[0] != 0;
    let temp_kelvin = u16::from_le_bytes([raw[1], raw[2]]);
    let temperature_c = (200..500)
        .contains(&temp_kelvin)
        .then(|| (temp_kelvin as i32 - 273) as i16);
    let available_spare_pct = (raw[3] <= 100).then_some(raw[3]);
    let wear_used_pct = Some(raw[5]);

    let mut written_buf = [0u8; 16];
    written_buf.copy_from_slice(&raw[48..64]);
    let written_units = u128::from_le_bytes(written_buf);
    let data_written_bytes = (written_units > 0).then(|| {
        written_units
            .saturating_mul(NVME_DATA_UNIT_BYTES)
            .min(u64::MAX as u128) as u64
    });

    let mut hours_buf = [0u8; 16];
    hours_buf.copy_from_slice(&raw[128..144]);
    let hours = u128::from_le_bytes(hours_buf);
    let power_on_hours = (hours > 0).then(|| hours.min(u64::MAX as u128) as u64);

    let smart_passed = Some(!critical_warning);
    let status = classify_health(smart_passed, temperature_c, wear_used_pct, critical_warning);
    if status == HealthStatus::Unavailable {
        return None;
    }
    Some(DiskHealth {
        disk_id: disk_id.to_owned(),
        status,
        temperature_c,
        wear_used_pct,
        available_spare_pct,
        data_written_bytes,
        power_on_hours,
        critical_warning,
        source: source.to_owned(),
        checked_at: checked_at.to_owned(),
    })
}

pub fn parse_smartctl_json(raw: &str, disk_id: &str, checked_at: &str) -> Option<DiskHealth> {
    let value: serde_json::Value = serde_json::from_str(raw).ok()?;
    let smart_passed = value
        .get("smart_status")
        .and_then(|s| s.get("passed"))
        .and_then(serde_json::Value::as_bool);

    let nvme = value.get("nvme_smart_health_information_log");
    let wear_used_pct = nvme
        .and_then(|n| n.get("percentage_used"))
        .and_then(serde_json::Value::as_u64)
        .map(|v| v.min(u8::MAX as u64) as u8);
    let available_spare_pct = nvme
        .and_then(|n| n.get("available_spare"))
        .and_then(serde_json::Value::as_u64)
        .filter(|&v| v <= 100)
        .map(|v| v as u8);
    let data_written_bytes = nvme
        .and_then(|n| n.get("data_units_written"))
        .and_then(serde_json::Value::as_u64)
        .filter(|&v| v > 0)
        .map(|units| units.saturating_mul(512_000));
    let temperature_c = nvme
        .and_then(|n| n.get("temperature"))
        .and_then(serde_json::Value::as_i64)
        .or_else(|| {
            value
                .get("temperature")
                .and_then(|t| t.get("current"))
                .and_then(serde_json::Value::as_i64)
        })
        .and_then(|v| i16::try_from(v).ok());
    let power_on_hours = nvme
        .and_then(|n| n.get("power_on_hours"))
        .and_then(serde_json::Value::as_u64)
        .or_else(|| {
            value
                .get("power_on_time")
                .and_then(|p| p.get("hours"))
                .and_then(serde_json::Value::as_u64)
        });
    let critical_warning = nvme
        .and_then(|n| n.get("critical_warning"))
        .and_then(serde_json::Value::as_u64)
        .is_some_and(|bits| bits != 0);

    let status = classify_health(smart_passed, temperature_c, wear_used_pct, critical_warning);
    if status == HealthStatus::Unavailable {
        return None;
    }
    Some(DiskHealth {
        disk_id: disk_id.to_owned(),
        status,
        temperature_c,
        wear_used_pct,
        available_spare_pct,
        data_written_bytes,
        power_on_hours,
        critical_warning,
        source: "smartctl".to_owned(),
        checked_at: checked_at.to_owned(),
    })
}

pub fn parse_windows_storage_json(
    raw: &str,
    disk_id: &str,
    checked_at: &str,
) -> Option<DiskHealth> {
    let value: serde_json::Value = serde_json::from_str(raw.trim()).ok()?;
    let health_str = value
        .get("HealthStatus")
        .and_then(serde_json::Value::as_str)
        .unwrap_or("")
        .to_ascii_lowercase();
    let smart_passed = match health_str.as_str() {
        "healthy" => Some(true),
        "unhealthy" => Some(false),
        "warning" => None,
        _ => None,
    };
    let temperature_c = value
        .get("Temperature")
        .and_then(serde_json::Value::as_i64)
        .filter(|&v| v > 0 && v < 150)
        .and_then(|v| i16::try_from(v).ok());
    let wear_used_pct = value
        .get("Wear")
        .and_then(serde_json::Value::as_u64)
        .filter(|&v| v <= 100)
        .map(|v| v as u8);
    let power_on_hours = value
        .get("PowerOnHours")
        .and_then(serde_json::Value::as_u64)
        .filter(|&v| v > 0);
    let critical_warning = health_str == "unhealthy";
    let status = if health_str == "warning" && !critical_warning {
        HealthStatus::Warning
    } else {
        classify_health(smart_passed, temperature_c, wear_used_pct, critical_warning)
    };
    if status == HealthStatus::Unavailable {
        return None;
    }
    Some(DiskHealth {
        disk_id: disk_id.to_owned(),
        status,
        temperature_c,
        wear_used_pct,
        available_spare_pct: None,
        data_written_bytes: None,
        power_on_hours,
        critical_warning,
        source: "win_storage".to_owned(),
        checked_at: checked_at.to_owned(),
    })
}

#[cfg_attr(not(any(target_os = "macos", target_os = "linux")), allow(dead_code))]
fn try_smartctl(device: &str, disk_id: &str, checked_at: &str) -> Option<DiskHealth> {
    let candidates: &[&str] = if cfg!(target_os = "macos") {
        &[
            "smartctl",
            "/opt/homebrew/bin/smartctl",
            "/usr/local/bin/smartctl",
        ]
    } else {
        &["smartctl"]
    };
    for bin in candidates {
        let Ok(output) = crate::process::command(bin)
            .args(["-H", "-A", "-j", device])
            .output()
        else {
            continue;
        };
        if output.stdout.is_empty() {
            continue;
        }
        let text = String::from_utf8_lossy(&output.stdout);
        if let Some(parsed) = parse_smartctl_json(&text, disk_id, checked_at) {
            return Some(parsed);
        }
    }
    None
}

#[cfg(target_os = "macos")]
mod macos_nvme {
    use super::{DiskHealth, parse_nvme_smart_log};
    use std::ffi::{CString, c_char, c_void};

    type IoObject = u32;
    type IoService = IoObject;
    type KernReturn = i32;
    type IoReturn = i32;
    type HResult = i32;
    type CfUuidRef = *const c_void;

    const KERN_SUCCESS: KernReturn = 0;
    const IO_RETURN_SUCCESS: IoReturn = 0;
    const S_OK: HResult = 0;

    #[repr(C)]
    #[derive(Clone, Copy)]
    struct CfUuidBytes {
        bytes: [u8; 16],
    }

    #[repr(C)]
    struct IoCfPlugInInterface {
        _reserved: *mut c_void,
        query_interface: unsafe extern "C" fn(
            this: *mut c_void,
            iid: CfUuidBytes,
            ppv: *mut *mut c_void,
        ) -> HResult,
        add_ref: unsafe extern "C" fn(this: *mut c_void) -> u32,
        release: unsafe extern "C" fn(this: *mut c_void) -> u32,
    }

    #[repr(C)]
    struct IoNvmeSmartInterface {
        _reserved: *mut c_void,
        query_interface: unsafe extern "C" fn(
            this: *mut c_void,
            iid: CfUuidBytes,
            ppv: *mut *mut c_void,
        ) -> HResult,
        add_ref: unsafe extern "C" fn(this: *mut c_void) -> u32,
        release: unsafe extern "C" fn(this: *mut c_void) -> u32,
        version: u16,
        revision: u16,
        smart_read_data: unsafe extern "C" fn(this: *mut c_void, data: *mut u8) -> IoReturn,
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFUUIDGetConstantUUIDWithBytes(
            alloc: *const c_void,
            b0: u8,
            b1: u8,
            b2: u8,
            b3: u8,
            b4: u8,
            b5: u8,
            b6: u8,
            b7: u8,
            b8: u8,
            b9: u8,
            b10: u8,
            b11: u8,
            b12: u8,
            b13: u8,
            b14: u8,
            b15: u8,
        ) -> CfUuidRef;
    }

    #[link(name = "IOKit", kind = "framework")]
    unsafe extern "C" {
        fn IOBSDNameMatching(main_port: u32, options: u32, bsd_name: *const c_char) -> *mut c_void;
        fn IOServiceGetMatchingService(main_port: u32, matching: *mut c_void) -> IoService;
        fn IORegistryEntryGetParentEntry(
            entry: IoObject,
            plane: *const c_char,
            parent: *mut IoObject,
        ) -> KernReturn;
        fn IOObjectRelease(object: IoObject) -> KernReturn;
        fn IOCreatePlugInInterfaceForService(
            service: IoService,
            plugin_type: CfUuidRef,
            interface_type: CfUuidRef,
            the_interface: *mut *mut *mut IoCfPlugInInterface,
            the_score: *mut i32,
        ) -> KernReturn;
        fn IODestroyPlugInInterface(interface: *mut *mut IoCfPlugInInterface) -> KernReturn;
    }

    pub(super) fn try_read_nvme_smart(disk_id: &str, checked_at: &str) -> Option<DiskHealth> {
        let bsd_name = disk_id.strip_prefix("/dev/").unwrap_or(disk_id);
        let c_name = CString::new(bsd_name).ok()?;

        // SAFETY: CoreFoundation and IOKit C APIs; every acquired io_object_t,
        // IOCFPlugInInterface, and IONVMeSMARTInterface is released before return.
        unsafe {
            let matching = IOBSDNameMatching(0, 0, c_name.as_ptr());
            if matching.is_null() {
                return None;
            }
            let mut current = IOServiceGetMatchingService(0, matching);
            if current == 0 {
                return None;
            }

            let plugin_type = CFUUIDGetConstantUUIDWithBytes(
                std::ptr::null(),
                0xAA,
                0x0F,
                0xA6,
                0xF9,
                0xC2,
                0xD6,
                0x45,
                0x7F,
                0xB1,
                0x0B,
                0x59,
                0xA1,
                0x32,
                0x53,
                0x29,
                0x2F,
            );
            let cf_plugin_iface = CFUUIDGetConstantUUIDWithBytes(
                std::ptr::null(),
                0xC2,
                0x44,
                0xE8,
                0x58,
                0x10,
                0x9C,
                0x11,
                0xD4,
                0x91,
                0xD4,
                0x00,
                0x50,
                0xE4,
                0xC6,
                0x42,
                0x6F,
            );
            let smart_iid = CfUuidBytes {
                bytes: [
                    0xCC, 0xD1, 0xDB, 0x19, 0xFD, 0x9A, 0x4D, 0xAF, 0xBF, 0x95, 0x12, 0x45, 0x4B,
                    0x23, 0x0A, 0xB6,
                ],
            };

            let mut result = None;
            for _ in 0..8 {
                let mut plugin: *mut *mut IoCfPlugInInterface = std::ptr::null_mut();
                let mut score: i32 = 0;
                let kr = IOCreatePlugInInterfaceForService(
                    current,
                    plugin_type,
                    cf_plugin_iface,
                    &mut plugin,
                    &mut score,
                );
                if kr == KERN_SUCCESS && !plugin.is_null() {
                    let mut raw_smart: *mut c_void = std::ptr::null_mut();
                    let query = (**plugin).query_interface;
                    let hr = query(plugin.cast(), smart_iid, &mut raw_smart);
                    if hr == S_OK && !raw_smart.is_null() {
                        let smart = raw_smart as *mut *mut IoNvmeSmartInterface;
                        let mut buf = [0u8; 512];
                        let read_fn = (**smart).smart_read_data;
                        let status = read_fn(smart.cast(), buf.as_mut_ptr());
                        let release_fn = (**smart).release;
                        release_fn(smart.cast());
                        if status == IO_RETURN_SUCCESS {
                            result = parse_nvme_smart_log(&buf, disk_id, "iokit", checked_at);
                        }
                    }
                    IODestroyPlugInInterface(plugin);
                    IOObjectRelease(current);
                    return result;
                }

                let mut parent: IoObject = 0;
                let parent_kr =
                    IORegistryEntryGetParentEntry(current, c"IOService".as_ptr(), &mut parent);
                IOObjectRelease(current);
                if parent_kr != KERN_SUCCESS || parent == 0 {
                    return None;
                }
                current = parent;
            }
            IOObjectRelease(current);
            None
        }
    }
}

#[cfg(target_os = "macos")]
fn probe_single_disk(disk_id: &str, checked_at: &str) -> DiskHealth {
    let base = crate::process::command("/usr/sbin/diskutil")
        .args(["info", "-plist", disk_id])
        .output()
        .ok()
        .filter(|out| out.status.success())
        .map(|out| parse_diskutil_smart_plist(&out.stdout, disk_id, checked_at))
        .unwrap_or_else(|| DiskHealth::unavailable(disk_id, "diskutil", checked_at.to_owned()));

    let rich = macos_nvme::try_read_nvme_smart(disk_id, checked_at).or_else(|| {
        let dev = if disk_id.starts_with("/dev/") {
            disk_id.to_owned()
        } else {
            format!("/dev/{disk_id}")
        };
        try_smartctl(&dev, disk_id, checked_at)
    });
    if let Some(mut rich) = rich {
        if base.status == HealthStatus::Failing {
            rich.status = HealthStatus::Failing;
            rich.critical_warning = true;
        }
        return rich;
    }
    base
}

#[cfg(target_os = "windows")]
mod windows_nvme {
    use super::{DiskHealth, parse_nvme_smart_log};
    use std::fs::OpenOptions;
    use std::os::windows::fs::OpenOptionsExt as _;
    use std::os::windows::io::AsRawHandle as _;
    use windows_sys::Win32::Storage::FileSystem::{FILE_SHARE_READ, FILE_SHARE_WRITE};
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{
        IOCTL_STORAGE_QUERY_PROPERTY, NVMeDataTypeLogPage, ProtocolTypeNvme,
        STORAGE_PROTOCOL_DATA_DESCRIPTOR, STORAGE_PROTOCOL_SPECIFIC_DATA,
        StorageDeviceProtocolSpecificProperty,
    };

    const HEALTH_LOG: u32 = 0x02;
    const LOG_BYTES: usize = 512;
    /// Asking for no access is what lets a standard user open the disk.
    const NO_ACCESS: u32 = 0;
    /// Where `ProtocolSpecificData` starts, after two `u32` fields in both the
    /// query and the descriptor that answers it.
    const DATA_AT: usize = 8;
    const LOG_AT: usize = DATA_AT + size_of::<STORAGE_PROTOCOL_SPECIFIC_DATA>();
    const WORDS: usize = (LOG_AT + LOG_BYTES) / size_of::<u32>();

    pub(super) fn try_read_nvme_smart(
        number: &str,
        disk_id: &str,
        checked_at: &str,
    ) -> Option<DiskHealth> {
        let log = health_log(number)?;
        parse_nvme_smart_log(&log, disk_id, "nvme", checked_at)
    }

    fn health_log(number: &str) -> Option<[u8; LOG_BYTES]> {
        const { assert!(size_of::<STORAGE_PROTOCOL_DATA_DESCRIPTOR>() == LOG_AT) };
        let disk = OpenOptions::new()
            .access_mode(NO_ACCESS)
            .share_mode(FILE_SHARE_READ | FILE_SHARE_WRITE)
            .open(format!(r"\\.\PhysicalDrive{number}"))
            .ok()?;
        let mut buffer = [0u32; WORDS];
        buffer[0] = StorageDeviceProtocolSpecificProperty as u32;
        buffer[2] = ProtocolTypeNvme as u32;
        buffer[3] = NVMeDataTypeLogPage as u32;
        buffer[4] = HEALTH_LOG;
        buffer[6] = size_of::<STORAGE_PROTOCOL_SPECIFIC_DATA>() as u32;
        buffer[7] = LOG_BYTES as u32;
        let size = size_of_val(&buffer) as u32;
        let mut returned = 0;
        // SAFETY: the disk is open, and the buffer is both the query and the
        // room for its answer, `size` bytes long.
        let answered = unsafe {
            DeviceIoControl(
                disk.as_raw_handle(),
                IOCTL_STORAGE_QUERY_PROPERTY,
                buffer.as_ptr().cast(),
                size,
                buffer.as_mut_ptr().cast(),
                size,
                &raw mut returned,
                std::ptr::null_mut(),
            )
        };
        if answered == 0 {
            return None;
        }
        let bytes: Vec<u8> = buffer
            .iter()
            .flat_map(|word| word.to_ne_bytes())
            .take(returned as usize)
            .collect();
        log_in(&bytes)
    }

    fn log_in(answer: &[u8]) -> Option<[u8; LOG_BYTES]> {
        let word = |index: usize| {
            let at = index * size_of::<u32>();
            let bytes = answer.get(at..at + size_of::<u32>())?;
            Some(u32::from_ne_bytes(bytes.try_into().ok()?) as usize)
        };
        let (offset, length) = (word(6)?, word(7)?);
        if length < LOG_BYTES {
            return None;
        }
        let start = DATA_AT.checked_add(offset)?;
        answer
            .get(start..start.checked_add(LOG_BYTES)?)?
            .try_into()
            .ok()
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn the_log_is_found_only_when_all_of_it_came_back() {
            let mut answer = vec![0u8; LOG_AT + LOG_BYTES];
            answer[24..28].copy_from_slice(&40u32.to_ne_bytes());
            answer[28..32].copy_from_slice(&512u32.to_ne_bytes());
            answer[LOG_AT + 3] = 100;
            assert_eq!(log_in(&answer).unwrap()[3], 100);
            assert_eq!(log_in(&answer[..LOG_AT + 100]), None);
            answer[28..32].copy_from_slice(&0u32.to_ne_bytes());
            assert_eq!(log_in(&answer), None);
        }
    }
}

/// Adds the drive's own figures to what Windows says about it, keeping the
/// worse of the two verdicts.
#[cfg_attr(not(target_os = "windows"), allow(dead_code))]
fn with_nvme_log(windows: DiskHealth, log: Option<DiskHealth>) -> DiskHealth {
    let Some(mut log) = log else {
        return windows;
    };
    match windows.status {
        HealthStatus::Failing => {
            log.status = HealthStatus::Failing;
            log.critical_warning = true;
        }
        HealthStatus::Warning if log.status == HealthStatus::Verified => {
            log.status = HealthStatus::Warning;
        }
        _ => {}
    }
    log
}

#[cfg(target_os = "windows")]
fn probe_single_disk(disk_id: &str, checked_at: &str) -> DiskHealth {
    let digits: String = disk_id
        .chars()
        .rev()
        .take_while(|ch| ch.is_ascii_digit())
        .collect::<String>()
        .chars()
        .rev()
        .collect();
    if digits.is_empty() {
        return DiskHealth::unavailable(disk_id, "win_storage", checked_at.to_owned());
    }
    with_nvme_log(
        windows_verdict(&digits, disk_id, checked_at),
        windows_nvme::try_read_nvme_smart(&digits, disk_id, checked_at),
    )
}

#[cfg(target_os = "windows")]
fn windows_verdict(digits: &str, disk_id: &str, checked_at: &str) -> DiskHealth {
    let script = format!(
        "$d = Get-PhysicalDisk | Where-Object {{ $_.DeviceId -eq '{digits}' }} | Select-Object -First 1; \
         if (-not $d) {{ exit 1 }}; \
         $r = $null; try {{ $r = $d | Get-StorageReliabilityCounter -ErrorAction Stop }} catch {{}}; \
         [PSCustomObject]@{{ HealthStatus = [string]$d.HealthStatus; Temperature = if ($r) {{ $r.Temperature }} else {{ $null }}; Wear = if ($r) {{ $r.Wear }} else {{ $null }}; PowerOnHours = if ($r) {{ $r.PowerOnHours }} else {{ $null }} }} | ConvertTo-Json -Compress"
    );
    let output = crate::process::command("powershell")
        .args(["-NoProfile", "-NonInteractive", "-Command", &script])
        .output()
        .ok();
    if let Some(out) = output
        && out.status.success()
    {
        let text = String::from_utf8_lossy(&out.stdout);
        if let Some(parsed) = parse_windows_storage_json(&text, disk_id, checked_at) {
            return parsed;
        }
    }
    DiskHealth::unavailable(disk_id, "win_storage", checked_at.to_owned())
}

#[cfg(target_os = "linux")]
fn probe_single_disk(disk_id: &str, checked_at: &str) -> DiskHealth {
    let dev_name = disk_id.strip_prefix("/dev/").unwrap_or(disk_id);
    let dev_path = format!("/dev/{dev_name}");
    if let Some(rich) = try_smartctl(&dev_path, disk_id, checked_at) {
        return rich;
    }
    probe_linux_sysfs(dev_name, disk_id, checked_at)
}

#[cfg(target_os = "linux")]
fn probe_linux_sysfs(dev_name: &str, disk_id: &str, checked_at: &str) -> DiskHealth {
    let mut temperature_c: Option<i16> = None;
    let state_path = format!("/sys/block/{dev_name}/device/state");
    let state_raw = std::fs::read_to_string(&state_path).ok();
    let state_lower = state_raw
        .as_deref()
        .map(|s| s.trim().to_ascii_lowercase())
        .unwrap_or_default();

    let nvme_ctrl = dev_name.split('n').next().filter(|s| s.starts_with("nvme"));
    if let Some(ctrl) = nvme_ctrl {
        let hwmon_dir = format!("/sys/class/nvme/{ctrl}");
        if let Ok(entries) = std::fs::read_dir(&hwmon_dir) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if name.starts_with("hwmon")
                    && let Ok(millideg) = std::fs::read_to_string(entry.path().join("temp1_input"))
                    && let Ok(parsed) = millideg.trim().parse::<i64>()
                {
                    temperature_c = i16::try_from(parsed / 1000).ok();
                    break;
                }
            }
        }
    }

    let smart_passed = match state_lower.as_str() {
        "live" | "running" => Some(true),
        "dead" | "offline" => Some(false),
        _ => None,
    };
    let status = classify_health(
        smart_passed,
        temperature_c,
        None,
        smart_passed == Some(false),
    );
    DiskHealth {
        disk_id: disk_id.to_owned(),
        status,
        temperature_c,
        wear_used_pct: None,
        available_spare_pct: None,
        data_written_bytes: None,
        power_on_hours: None,
        critical_warning: smart_passed == Some(false),
        source: "sysfs".to_owned(),
        checked_at: checked_at.to_owned(),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows", target_os = "linux")))]
fn probe_single_disk(disk_id: &str, checked_at: &str) -> DiskHealth {
    DiskHealth::unavailable(disk_id, "unsupported", checked_at.to_owned())
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERIFIED_PLIST: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?>
<!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd">
<plist version="1.0">
<dict>
    <key>DeviceIdentifier</key>
    <string>disk0</string>
    <key>SMARTStatus</key>
    <string>Verified</string>
</dict>
</plist>"#;

    const FAILING_PLIST: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>SMARTStatus</key>
    <string>Failing</string>
</dict>
</plist>"#;

    const UNSUPPORTED_PLIST: &[u8] = br#"<?xml version="1.0" encoding="UTF-8"?>
<plist version="1.0">
<dict>
    <key>SMARTStatus</key>
    <string>Not Supported</string>
</dict>
</plist>"#;

    #[test]
    fn parses_diskutil_smart_status_variants() {
        let verified = parse_diskutil_smart_plist(VERIFIED_PLIST, "disk0", "2026-11-29T00:00:00Z");
        assert_eq!(verified.status, HealthStatus::Verified);
        assert!(!verified.critical_warning);
        assert_eq!(verified.source, "diskutil");

        let failing = parse_diskutil_smart_plist(FAILING_PLIST, "disk0", "2026-11-29T00:00:00Z");
        assert_eq!(failing.status, HealthStatus::Failing);
        assert!(failing.critical_warning);

        let unsup = parse_diskutil_smart_plist(UNSUPPORTED_PLIST, "disk4", "2026-11-29T00:00:00Z");
        assert_eq!(unsup.status, HealthStatus::Unavailable);
    }

    #[test]
    fn parses_smartctl_json_verified_warning_and_failing() {
        let healthy = r#"{
            "smart_status": { "passed": true },
            "nvme_smart_health_information_log": {
                "critical_warning": 0,
                "temperature": 38,
                "percentage_used": 12,
                "power_on_hours": 1420
            }
        }"#;
        let h = parse_smartctl_json(healthy, "disk0", "2026-11-29T00:00:00Z").unwrap();
        assert_eq!(h.status, HealthStatus::Verified);
        assert_eq!(h.temperature_c, Some(38));
        assert_eq!(h.wear_used_pct, Some(12));
        assert_eq!(h.power_on_hours, Some(1420));

        let hot = r#"{
            "smart_status": { "passed": true },
            "nvme_smart_health_information_log": {
                "critical_warning": 0,
                "temperature": 68,
                "percentage_used": 40,
                "power_on_hours": 3000
            }
        }"#;
        let w = parse_smartctl_json(hot, "disk0", "2026-11-29T00:00:00Z").unwrap();
        assert_eq!(w.status, HealthStatus::Warning);

        let worn = r#"{
            "smart_status": { "passed": true },
            "nvme_smart_health_information_log": {
                "critical_warning": 0,
                "temperature": 42,
                "percentage_used": 92
            }
        }"#;
        assert_eq!(
            parse_smartctl_json(worn, "disk0", "2026-11-29T00:00:00Z")
                .unwrap()
                .status,
            HealthStatus::Warning
        );

        let failing = r#"{
            "smart_status": { "passed": false },
            "nvme_smart_health_information_log": {
                "critical_warning": 4,
                "temperature": 45,
                "percentage_used": 100
            }
        }"#;
        let f = parse_smartctl_json(failing, "disk0", "2026-11-29T00:00:00Z").unwrap();
        assert_eq!(f.status, HealthStatus::Failing);
        assert!(f.critical_warning);
    }

    #[test]
    fn a_drive_log_never_hides_what_windows_warns_about() {
        let entry = |status| DiskHealth {
            status,
            ..DiskHealth::unavailable("disk0", "", String::new())
        };
        let log = DiskHealth {
            wear_used_pct: Some(3),
            ..entry(HealthStatus::Verified)
        };
        let joined = |status| with_nvme_log(entry(status), Some(log.clone()));
        assert_eq!(joined(HealthStatus::Verified), log);
        assert_eq!(joined(HealthStatus::Unavailable), log);
        assert_eq!(joined(HealthStatus::Warning).status, HealthStatus::Warning);
        assert_eq!(joined(HealthStatus::Failing).status, HealthStatus::Failing);
        assert_eq!(joined(HealthStatus::Failing).wear_used_pct, Some(3));
        let silent = entry(HealthStatus::Warning);
        assert_eq!(with_nvme_log(silent.clone(), None), silent);
    }

    #[test]
    fn parses_windows_storage_json() {
        let raw = r#"{"HealthStatus":"Healthy","Temperature":41,"Wear":8,"PowerOnHours":910}"#;
        let parsed = parse_windows_storage_json(raw, "disk0", "2026-11-29T00:00:00Z").unwrap();
        assert_eq!(parsed.status, HealthStatus::Verified);
        assert_eq!(parsed.temperature_c, Some(41));
        assert_eq!(parsed.wear_used_pct, Some(8));
        assert_eq!(parsed.power_on_hours, Some(910));

        let warn = r#"{"HealthStatus":"Warning","Temperature":50,"Wear":91,"PowerOnHours":5000}"#;
        assert_eq!(
            parse_windows_storage_json(warn, "disk0", "2026-11-29T00:00:00Z")
                .unwrap()
                .status,
            HealthStatus::Warning
        );
    }

    #[test]
    fn parses_raw_nvme_smart_log() {
        let mut raw = [0u8; 512];
        raw[0] = 0;
        raw[1..3].copy_from_slice(&311u16.to_le_bytes());
        raw[3] = 100;
        raw[5] = 7;
        raw[48..56].copy_from_slice(&20_000u64.to_le_bytes());
        raw[128..136].copy_from_slice(&1_234u64.to_le_bytes());

        let health = parse_nvme_smart_log(&raw, "disk0", "iokit", "2026-12-07T00:00:00Z").unwrap();
        assert_eq!(health.status, HealthStatus::Verified);
        assert_eq!(health.temperature_c, Some(38));
        assert_eq!(health.available_spare_pct, Some(100));
        assert_eq!(health.wear_used_pct, Some(7));
        assert_eq!(health.data_written_bytes, Some(20_000 * 512_000));
        assert_eq!(health.power_on_hours, Some(1_234));
        assert!(!health.critical_warning);
    }
}
