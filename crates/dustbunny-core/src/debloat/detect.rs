//! Host detection helpers.
//!
//! The platform modules read the real version, build, architecture, and
//! protection state. These pure functions decide whether that exact version is
//! supported, so the same rules can be tested without touching a live system.

use super::types::{Capability, OsInfo, TargetPlatform};

pub const MIN_MACOS_MAJOR: u32 = 13;
pub const MIN_WINDOWS_BUILD: u32 = 19041;
pub const MIN_WINDOWS_11_BUILD: u32 = 22000;

pub fn parse_version(value: &str) -> Option<(u32, u32, u32)> {
    let mut parts = value.trim().split('.');
    let major = parts.next()?.parse::<u32>().ok()?;
    let minor = parts
        .next()
        .and_then(|part| part.parse::<u32>().ok())
        .unwrap_or(0);
    let patch = parts
        .next()
        .and_then(|part| part.parse::<u32>().ok())
        .unwrap_or(0);
    Some((major, minor, patch))
}

pub fn macos_support(version: &str) -> (bool, Option<String>) {
    let Some((major, _, _)) = parse_version(version) else {
        return (
            false,
            Some("The macOS version could not be read, so no tweak can be verified.".to_owned()),
        );
    };
    if major < MIN_MACOS_MAJOR {
        return (
            false,
            Some(format!(
                "macOS {version} is older than macOS {MIN_MACOS_MAJOR}. DustBunny cannot verify launchd changes on it."
            )),
        );
    }
    (true, None)
}

pub fn windows_support(build: u32) -> (bool, Option<String>) {
    if build < MIN_WINDOWS_BUILD {
        return (
            false,
            Some(format!(
                "Windows build {build} is older than Windows 10 (build {MIN_WINDOWS_BUILD}). DustBunny's Windows catalog needs build {MIN_WINDOWS_BUILD} or later."
            )),
        );
    }
    (true, None)
}

pub fn windows_name(build: u32, display_version: &str) -> String {
    let family = if build >= MIN_WINDOWS_11_BUILD {
        "Windows 11"
    } else {
        "Windows 10"
    };
    if display_version.trim().is_empty() {
        family.to_owned()
    } else {
        format!("{family} {}", display_version.trim())
    }
}

pub fn parse_os_release(content: &str) -> (String, String) {
    let mut pretty = None;
    let mut name = None;
    let mut version_id = None;
    for raw in content.lines() {
        let line = raw.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        let Some((key, val)) = line.split_once('=') else {
            continue;
        };
        let cleaned = val.trim().trim_matches('"').trim_matches('\'').to_owned();
        match key.trim() {
            "PRETTY_NAME" => pretty = Some(cleaned),
            "NAME" => name = Some(cleaned),
            "VERSION_ID" => version_id = Some(cleaned),
            _ => {}
        }
    }
    let display = pretty
        .or_else(|| {
            name.map(|n| {
                if let Some(ref v) = version_id {
                    format!("{n} {v}")
                } else {
                    n
                }
            })
        })
        .unwrap_or_else(|| "Linux".to_owned());
    (display, version_id.unwrap_or_default())
}

pub fn unsupported_info() -> OsInfo {
    let os = std::env::consts::OS;
    let arch = std::env::consts::ARCH;
    let name = match os {
        "linux" => "Linux",
        "freebsd" => "FreeBSD",
        "android" => "Android",
        "ios" => "iOS",
        other => other,
    };
    OsInfo {
        platform: TargetPlatform::Unsupported.as_str().to_owned(),
        supported: false,
        name: name.to_owned(),
        version: String::new(),
        build: String::new(),
        arch: arch.to_owned(),
        note: Some(
            "System optimization is available on macOS 13+, Windows 10/11 (build 19041+), and systemd-based Linux distributions. No changes are offered on this system."
                .to_owned(),
        ),
        capabilities: vec![Capability {
            id: "platform".to_owned(),
            label: "Supported platform".to_owned(),
            available: false,
            detail: "DustBunny system optimization supports macOS, Windows 10/11, and Linux (systemd).".to_owned(),
            protected: false,
        }],
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_platform_versions() {
        assert_eq!(parse_version("27.2"), Some((27, 2, 0)));
        assert_eq!(parse_version("14.7.1"), Some((14, 7, 1)));
        assert_eq!(parse_version("not-a-version"), None);
    }

    #[test]
    fn macos_support_boundary() {
        assert!(macos_support("13.0").0);
        assert!(macos_support("27.2").0);
        assert!(!macos_support("12.7.6").0);
        assert!(!macos_support("unknown").0);
    }

    #[test]
    fn windows_support_boundary() {
        assert!(windows_support(19041).0);
        assert!(windows_support(19045).0);
        assert!(windows_support(22000).0);
        assert!(windows_support(26100).0);
        assert!(!windows_support(18363).0);
        assert_eq!(windows_name(26100, "24H2"), "Windows 11 24H2");
        assert_eq!(windows_name(19045, "22H2"), "Windows 10 22H2");
    }
}
