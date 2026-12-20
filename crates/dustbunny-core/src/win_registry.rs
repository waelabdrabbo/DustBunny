//! Minimal native registry access for Windows probes that must not depend on
//! PowerShell.

use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::ptr;

use windows_sys::Win32::Foundation::{ERROR_MORE_DATA, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_ENUMERATE_SUB_KEYS, KEY_QUERY_VALUE,
    KEY_SET_VALUE, KEY_WOW64_32KEY, KEY_WOW64_64KEY, REG_BINARY, REG_DWORD, REG_EXPAND_SZ,
    REG_OPTION_NON_VOLATILE, REG_SZ, RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegEnumKeyExW,
    RegEnumValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Hive {
    CurrentUser,
    LocalMachine,
}

impl Hive {
    fn handle(self) -> HKEY {
        match self {
            Hive::CurrentUser => HKEY_CURRENT_USER,
            Hive::LocalMachine => HKEY_LOCAL_MACHINE,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Native,
    Wow32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Value {
    String(String),
    Binary(Vec<u8>),
    Dword(u32),
    Other,
}

pub struct Key(HKEY);

impl Drop for Key {
    fn drop(&mut self) {
        unsafe {
            RegCloseKey(self.0);
        }
    }
}

fn wide(text: &str) -> Vec<u16> {
    std::ffi::OsStr::new(text)
        .encode_wide()
        .chain(std::iter::once(0))
        .collect()
}

fn from_wide(buf: &[u16]) -> String {
    let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
    OsString::from_wide(&buf[..end])
        .to_string_lossy()
        .into_owned()
}

fn view_flag(view: View) -> u32 {
    match view {
        View::Native => KEY_WOW64_64KEY,
        View::Wow32 => KEY_WOW64_32KEY,
    }
}

fn decode(kind: u32, data: &[u8]) -> Value {
    match kind {
        REG_SZ | REG_EXPAND_SZ => {
            let units: Vec<u16> = data
                .as_chunks::<2>()
                .0
                .iter()
                .map(|pair| u16::from_le_bytes(*pair))
                .collect();
            Value::String(from_wide(&units))
        }
        REG_BINARY => Value::Binary(data.to_vec()),
        REG_DWORD if data.len() >= 4 => {
            Value::Dword(u32::from_le_bytes([data[0], data[1], data[2], data[3]]))
        }
        _ => Value::Other,
    }
}

impl Key {
    pub fn open(hive: Hive, path: &str, view: View) -> Option<Key> {
        let path = wide(path);
        let mut handle: HKEY = ptr::null_mut();
        let status = unsafe {
            RegOpenKeyExW(
                hive.handle(),
                path.as_ptr(),
                0,
                KEY_QUERY_VALUE | KEY_ENUMERATE_SUB_KEYS | view_flag(view),
                &mut handle,
            )
        };
        (status == ERROR_SUCCESS).then_some(Key(handle))
    }

    pub fn create_for_write(hive: Hive, path: &str) -> std::io::Result<Key> {
        let path = wide(path);
        let mut handle: HKEY = ptr::null_mut();
        let status = unsafe {
            RegCreateKeyExW(
                hive.handle(),
                path.as_ptr(),
                0,
                ptr::null(),
                REG_OPTION_NON_VOLATILE,
                KEY_SET_VALUE | KEY_WOW64_64KEY,
                ptr::null(),
                &mut handle,
                ptr::null_mut(),
            )
        };
        if status == ERROR_SUCCESS {
            Ok(Key(handle))
        } else {
            Err(std::io::Error::from_raw_os_error(status as i32))
        }
    }

    pub fn values(&self) -> Vec<(String, Value)> {
        let mut out = Vec::new();
        let mut index = 0u32;
        let mut name = vec![0u16; 512];
        let mut data = vec![0u8; 1024];
        loop {
            let mut name_len = name.len() as u32;
            let mut data_len = data.len() as u32;
            let mut kind = 0u32;
            let status = unsafe {
                RegEnumValueW(
                    self.0,
                    index,
                    name.as_mut_ptr(),
                    &mut name_len,
                    ptr::null(),
                    &mut kind,
                    data.as_mut_ptr(),
                    &mut data_len,
                )
            };
            if status == ERROR_MORE_DATA {
                if data.len() > 1 << 24 {
                    index += 1;
                    continue;
                }
                name.resize(name.len().max(name_len as usize + 1) * 2, 0);
                data.resize(data.len().max(data_len as usize) * 2, 0);
                continue;
            }
            if status != ERROR_SUCCESS {
                break;
            }
            out.push((
                from_wide(&name[..name_len as usize]),
                decode(kind, &data[..data_len as usize]),
            ));
            index += 1;
        }
        out
    }

    /// The value's registry type and bytes exactly as stored.
    pub fn raw_value(&self, name: &str) -> Option<(u32, Vec<u8>)> {
        let name = wide(name);
        let mut kind = 0u32;
        let mut len = 0u32;
        let status = unsafe {
            RegQueryValueExW(
                self.0,
                name.as_ptr(),
                ptr::null(),
                &mut kind,
                ptr::null_mut(),
                &mut len,
            )
        };
        if status != ERROR_SUCCESS {
            return None;
        }
        let mut data = vec![0u8; len as usize];
        let status = unsafe {
            RegQueryValueExW(
                self.0,
                name.as_ptr(),
                ptr::null(),
                &mut kind,
                data.as_mut_ptr(),
                &mut len,
            )
        };
        (status == ERROR_SUCCESS).then(|| {
            data.truncate(len as usize);
            (kind, data)
        })
    }

    pub fn value(&self, name: &str) -> Option<Value> {
        self.raw_value(name).map(|(kind, data)| decode(kind, &data))
    }

    pub fn delete_value(&self, name: &str) -> std::io::Result<()> {
        let name = wide(name);
        let status = unsafe { RegDeleteValueW(self.0, name.as_ptr()) };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(std::io::Error::from_raw_os_error(status as i32))
        }
    }

    pub fn string(&self, name: &str) -> Option<String> {
        match self.value(name)? {
            Value::String(text) => Some(text),
            _ => None,
        }
    }

    pub fn subkeys(&self) -> Vec<String> {
        let mut out = Vec::new();
        let mut index = 0u32;
        let mut name = vec![0u16; 256];
        loop {
            let mut name_len = name.len() as u32;
            let status = unsafe {
                RegEnumKeyExW(
                    self.0,
                    index,
                    name.as_mut_ptr(),
                    &mut name_len,
                    ptr::null(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                    ptr::null_mut(),
                )
            };
            if status == ERROR_MORE_DATA && name.len() < 1 << 15 {
                name.resize(name.len() * 2, 0);
                continue;
            }
            if status != ERROR_SUCCESS {
                break;
            }
            out.push(from_wide(&name[..name_len as usize]));
            index += 1;
        }
        out
    }

    pub fn set(&self, name: &str, value: &Value) -> std::io::Result<()> {
        let name = wide(name);
        let (kind, bytes): (u32, Vec<u8>) = match value {
            Value::Binary(bytes) => (REG_BINARY, bytes.clone()),
            Value::Dword(number) => (REG_DWORD, number.to_le_bytes().to_vec()),
            Value::String(text) => (
                REG_SZ,
                wide(text)
                    .iter()
                    .flat_map(|unit| unit.to_le_bytes())
                    .collect(),
            ),
            Value::Other => {
                return Err(std::io::Error::other("unsupported registry value type"));
            }
        };
        let status = unsafe {
            RegSetValueExW(
                self.0,
                name.as_ptr(),
                0,
                kind,
                bytes.as_ptr(),
                bytes.len() as u32,
            )
        };
        if status == ERROR_SUCCESS {
            Ok(())
        } else {
            Err(std::io::Error::from_raw_os_error(status as i32))
        }
    }
}

/// Resolves an `@{Package?ms-resource://…}` or `@dll,-id` string to its text.
pub fn load_indirect_string(source: &str) -> Option<String> {
    use windows_sys::Win32::UI::Shell::SHLoadIndirectString;
    let source = wide(source);
    let mut buf = vec![0u16; 512];
    let status = unsafe {
        SHLoadIndirectString(
            source.as_ptr(),
            buf.as_mut_ptr(),
            buf.len() as u32,
            ptr::null(),
        )
    };
    if status < 0 {
        return None;
    }
    let text = from_wide(&buf);
    (!text.trim().is_empty()).then(|| text.trim().to_owned())
}
