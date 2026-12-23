//! NVIDIA's management library, loaded only when its driver installed it.

use std::ffi::{CStr, CString, c_char, c_int, c_uint, c_void};

type Device = *mut c_void;
type Init = unsafe extern "C" fn() -> c_int;
type Shutdown = unsafe extern "C" fn() -> c_int;
type Handle = unsafe extern "C" fn(*const c_char, *mut Device) -> c_int;
type Utilization = unsafe extern "C" fn(Device, *mut Rates) -> c_int;
type Temperature = unsafe extern "C" fn(Device, c_int, *mut c_uint) -> c_int;

#[repr(C)]
#[derive(Default)]
struct Rates {
    gpu: c_uint,
    memory: c_uint,
}

#[derive(Debug, Default, PartialEq)]
pub struct NvidiaReadings {
    pub usage: Option<f32>,
    pub temperature: Option<f32>,
}

struct Library(*mut c_void);

impl Library {
    fn open(name: &CStr) -> Option<Self> {
        // SAFETY: the name is NUL-terminated.
        let handle = unsafe { libc::dlopen(name.as_ptr(), libc::RTLD_LAZY | libc::RTLD_LOCAL) };
        (!handle.is_null()).then_some(Self(handle))
    }

    /// # Safety
    /// `T` is the function pointer type the library declares for `name`.
    unsafe fn symbol<T: Copy>(&self, name: &CStr) -> Option<T> {
        const { assert!(size_of::<T>() == size_of::<*mut c_void>()) };
        // SAFETY: the library is open and the name is NUL-terminated.
        let symbol = unsafe { libc::dlsym(self.0, name.as_ptr()) };
        // SAFETY: the caller names the matching pointer type.
        (!symbol.is_null()).then(|| unsafe { std::mem::transmute_copy(&symbol) })
    }
}

impl Drop for Library {
    fn drop(&mut self) {
        // SAFETY: the handle is owned here.
        unsafe { libc::dlclose(self.0) };
    }
}

pub struct Nvml {
    shutdown: Shutdown,
    handle: Handle,
    utilization: Utilization,
    temperature: Temperature,
    _library: Library,
}

// SAFETY: NVML is thread-safe, and the library handle is not tied to a thread.
unsafe impl Send for Nvml {}

impl Nvml {
    pub fn open() -> Option<Self> {
        Self::load(c"libnvidia-ml.so.1")
    }

    fn load(name: &CStr) -> Option<Self> {
        let library = Library::open(name)?;
        // SAFETY: each type matches the declaration in `nvml.h`.
        unsafe {
            let init: Init = library.symbol(c"nvmlInit_v2")?;
            let nvml = Self {
                shutdown: library.symbol(c"nvmlShutdown")?,
                handle: library.symbol(c"nvmlDeviceGetHandleByPciBusId_v2")?,
                utilization: library.symbol(c"nvmlDeviceGetUtilizationRates")?,
                temperature: library.symbol(c"nvmlDeviceGetTemperature")?,
                _library: library,
            };
            if init() != 0 {
                std::mem::forget(nvml);
                return None;
            }
            Some(nvml)
        }
    }

    /// Read the card at a PCI address such as `0000:01:00.0`, and no other: any
    /// query can wake a sleeping card.
    pub fn read(&self, address: &str) -> NvidiaReadings {
        let mut readings = NvidiaReadings::default();
        let Ok(address) = CString::new(address) else {
            return readings;
        };
        // SAFETY: the library is initialised, the address is NUL-terminated and
        // every pointer is writable.
        unsafe {
            let mut device: Device = std::ptr::null_mut();
            if (self.handle)(address.as_ptr(), &raw mut device) != 0 {
                return readings;
            }
            let mut rates = Rates::default();
            if (self.utilization)(device, &raw mut rates) == 0 {
                readings.usage = Some((rates.gpu as f32 / 100.0).clamp(0.0, 1.0));
            }
            let mut celsius = 0;
            if (self.temperature)(device, 0, &raw mut celsius) == 0 {
                readings.temperature = Some(celsius as f32);
            }
        }
        readings
    }
}

impl Drop for Nvml {
    fn drop(&mut self) {
        // SAFETY: `load` only returns an initialised library.
        unsafe { (self.shutdown)() };
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_computer_without_the_library_has_no_reader() {
        assert!(Nvml::load(c"libdustbunny-missing.so.1").is_none());
    }
}
