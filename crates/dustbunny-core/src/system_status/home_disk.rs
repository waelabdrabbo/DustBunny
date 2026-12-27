//! The byte counters of the physical disk behind the home folder.

use crate::volumes;
use sysinfo::{Disk, DiskRefreshKind};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Totals {
    pub(super) read: u64,
    pub(super) written: u64,
}

pub(super) struct HomeDisk {
    volume: Disk,
    /// `None` where the volume's own counters are already the disk's, as on
    /// macOS, and for a volume that spans disks.
    whole: Option<platform::WholeDisk>,
}

impl HomeDisk {
    pub(super) fn find() -> Option<Self> {
        let volume = volumes::home_disk()?;
        let whole = platform::WholeDisk::of(&volume).filter(|disk| disk.totals().is_some());
        Some(Self { volume, whole })
    }

    /// The number the system shows for the disk, where it numbers them.
    pub(super) fn index(&self) -> Option<u32> {
        self.whole.as_ref().and_then(platform::WholeDisk::index)
    }

    pub(super) fn totals(&mut self) -> Option<Totals> {
        if let Some(whole) = &self.whole {
            return whole.totals();
        }
        self.volume
            .refresh_specifics(DiskRefreshKind::nothing().with_io_usage());
        let usage = self.volume.usage();
        Some(Totals {
            read: usage.total_read_bytes,
            written: usage.total_written_bytes,
        })
    }
}

#[cfg(windows)]
mod platform {
    use super::Totals;
    use crate::volumes::disk_identity::disk_number;
    use sysinfo::Disk;
    use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
    use windows_sys::Win32::Storage::FileSystem::{
        CreateFileW, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows_sys::Win32::System::IO::DeviceIoControl;
    use windows_sys::Win32::System::Ioctl::{DISK_PERFORMANCE, IOCTL_DISK_PERFORMANCE};

    pub(super) struct WholeDisk(u32);

    impl WholeDisk {
        pub(super) fn of(volume: &Disk) -> Option<Self> {
            disk_number(&volume.mount_point().to_string_lossy()).map(Self)
        }

        pub(super) fn index(&self) -> Option<u32> {
            Some(self.0)
        }

        pub(super) fn totals(&self) -> Option<Totals> {
            /// Asking for no access is what lets a standard user open the disk.
            const NO_ACCESS: u32 = 0;
            let path: Vec<u16> = format!(r"\\.\PhysicalDrive{}", self.0)
                .encode_utf16()
                .chain([0])
                .collect();
            // SAFETY: `path` is NUL-terminated and outlives the call.
            let handle = unsafe {
                CreateFileW(
                    path.as_ptr(),
                    NO_ACCESS,
                    FILE_SHARE_READ | FILE_SHARE_WRITE,
                    std::ptr::null(),
                    OPEN_EXISTING,
                    0,
                    std::ptr::null_mut(),
                )
            };
            if handle == INVALID_HANDLE_VALUE {
                return None;
            }
            let mut counters = DISK_PERFORMANCE::default();
            let mut returned = 0;
            // SAFETY: the handle is open and `counters` has the stated size.
            let queried = unsafe {
                DeviceIoControl(
                    handle,
                    IOCTL_DISK_PERFORMANCE,
                    std::ptr::null(),
                    0,
                    (&raw mut counters).cast(),
                    std::mem::size_of::<DISK_PERFORMANCE>() as u32,
                    &mut returned,
                    std::ptr::null_mut(),
                )
            };
            // SAFETY: the handle was opened above and is closed once.
            unsafe { CloseHandle(handle) };
            if queried == 0 {
                return None;
            }
            Some(Totals {
                read: counters.BytesRead.try_into().ok()?,
                written: counters.BytesWritten.try_into().ok()?,
            })
        }
    }
}

#[cfg(target_os = "linux")]
mod platform {
    use super::{Totals, device_totals};
    use crate::volumes::disk_identity::physical_disk;
    use sysinfo::Disk;

    pub(super) struct WholeDisk(String);

    impl WholeDisk {
        pub(super) fn of(volume: &Disk) -> Option<Self> {
            physical_disk(volume.name().to_str()?).map(Self)
        }

        pub(super) fn index(&self) -> Option<u32> {
            None
        }

        pub(super) fn totals(&self) -> Option<Totals> {
            device_totals(&std::fs::read_to_string("/proc/diskstats").ok()?, &self.0)
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
mod platform {
    use super::Totals;
    use sysinfo::Disk;

    pub(super) enum WholeDisk {}

    impl WholeDisk {
        pub(super) fn of(_: &Disk) -> Option<Self> {
            None
        }

        pub(super) fn index(&self) -> Option<u32> {
            None
        }

        pub(super) fn totals(&self) -> Option<Totals> {
            None
        }
    }
}

/// One device's line in `/proc/diskstats`, which always counts 512-byte sectors.
#[cfg(any(test, target_os = "linux"))]
fn device_totals(stats: &str, device: &str) -> Option<Totals> {
    const SECTOR: u64 = 512;
    stats.lines().find_map(|line| {
        let mut fields = line.split_whitespace().skip(2);
        if fields.next()? != device {
            return None;
        }
        let read: u64 = fields.nth(2)?.parse().ok()?;
        let written: u64 = fields.nth(3)?.parse().ok()?;
        Some(Totals {
            read: read * SECTOR,
            written: written * SECTOR,
        })
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_whole_disk_is_not_mistaken_for_its_partitions() {
        let stats = "\
 259 1 nvme0n1p1 240 2360 15468 48 2 0 2 0 0 21 50
 259 0 nvme0n1 571695 101559 100 165643 9824246 1076193 300 4140037 0 1038904 4740493";
        let totals = |device| device_totals(stats, device).map(|it| (it.read, it.written));
        assert_eq!(totals("nvme0n1"), Some((51_200, 153_600)));
        assert_eq!(totals("nvme0n1p1"), Some((15_468 * 512, 1_024)));
        assert_eq!(totals("sda"), None);
    }

    #[cfg(windows)]
    #[test]
    fn a_standard_user_can_read_the_whole_disk() {
        let mut disk = HomeDisk::find().unwrap();
        assert!(disk.index().is_some());
        assert!(disk.totals().unwrap().read > 0);
    }
}
