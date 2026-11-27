//! The Linux systemd catalog.
//!
//! Every entry targets an optional telemetry, crash-reporting, desktop
//! indexing, or peripheral background systemd unit. Networking, security,
//! firewall, display manager, SSH, and update units are strictly forbidden.

use super::catalog::{category, finalize, systemd_unit, tweak};
use super::types::{Catalog, PresetTier, Restart, Risk, SystemdScope, TargetPlatform};

pub fn catalog() -> Catalog {
    let tweaks = vec![
        tweak!(
            "linux.telemetry.apport",
            "telemetry",
            "Apport crash reporter",
            "Stops Ubuntu's automatic crash collection service.",
            "Apport intercepts program crashes to assemble and submit crash reports. Turning it off keeps crash handling local and removes background crash dialogs.",
            "No automatic crash popups or uploads.",
            "Ubuntu crash reports are not generated automatically.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            systemd_unit("apport.service", SystemdScope::System)
        ),
        tweak!(
            "linux.telemetry.whoopsie",
            "telemetry",
            "Ubuntu error tracker (whoopsie)",
            "Stops the daemon that submits error reports to Canonical.",
            "Whoopsie watches for crash files and uploads diagnostic summaries to Ubuntu's error tracker. Disabling it keeps error telemetry on this machine.",
            "Less background diagnostic network traffic.",
            "Canonical does not receive automatic error counts from this machine.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            systemd_unit("whoopsie.service", SystemdScope::System)
        ),
        tweak!(
            "linux.telemetry.abrt",
            "telemetry",
            "ABRT crash reporting daemon",
            "Stops Fedora/RHEL's Automatic Bug Reporting Tool daemon.",
            "ABRTD collects and packages crash reports on Fedora and RHEL derivatives. Turning it off avoids background crash packaging.",
            "Less background crash processing.",
            "Automatic bug reports are not collected for system crashes.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            systemd_unit("abrtd.service", SystemdScope::System)
        ),
        tweak!(
            "linux.telemetry.abrt-oops",
            "telemetry",
            "ABRT kernel oops watcher",
            "Stops the ABRT service that watches for kernel oops messages.",
            "This helper feeds kernel oops events into ABRT for reporting. Kernel logs still go to journald normally.",
            "One less diagnostic watcher.",
            "Kernel oops reports are not packaged by ABRT.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            systemd_unit("abrt-oops.service", SystemdScope::System)
        ),
        tweak!(
            "linux.telemetry.kerneloops",
            "telemetry",
            "Kernel oops reporter",
            "Stops automatic submission of kernel oops logs.",
            "Kerneloops scans system logs and forwards kernel oops summaries externally. Turning it off keeps kernel diagnostics local.",
            "Kernel logs stay local.",
            "No automatic external oops submission.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            systemd_unit("kerneloops.service", SystemdScope::System)
        ),
        tweak!(
            "linux.indexing.tracker-miner-fs",
            "indexing",
            "GNOME Tracker file indexer",
            "Stops GNOME's background filesystem search miner.",
            "Tracker continuously indexes documents and media in your home directory. Disabling it lowers CPU and disk I/O on large developer trees.",
            "Lower background CPU and disk activity.",
            "Full-text file search inside GNOME Files and Overview will not update.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            systemd_unit("tracker-miner-fs-3.service", SystemdScope::User)
        ),
        tweak!(
            "linux.indexing.tracker-extract",
            "indexing",
            "GNOME Tracker metadata extractor",
            "Stops background metadata extraction for GNOME Tracker.",
            "This user service parses media and document metadata whenever files change. Turning it off saves background CPU and memory.",
            "Less background metadata parsing.",
            "Media tags and document previews in GNOME search may be incomplete.",
            Risk::Low,
            Some(PresetTier::Balanced),
            Restart::None,
            systemd_unit("tracker-extract-3.service", SystemdScope::User)
        ),
        tweak!(
            "linux.indexing.baloo",
            "indexing",
            "KDE Baloo file indexer",
            "Stops KDE Plasma's background Baloo indexing service.",
            "Baloo indexes files for Dolphin and KRunner search. Stopping it prevents high disk I/O and index growth on large repositories.",
            "Less disk I/O and smaller index storage.",
            "Content search in Dolphin and KRunner will rely on filename lookup instead.",
            Risk::Medium,
            Some(PresetTier::Balanced),
            Restart::LogOut,
            systemd_unit("kde-baloo.service", SystemdScope::User)
        ),
        tweak!(
            "linux.background.modem-manager",
            "background",
            "Mobile broadband ModemManager",
            "Stops cellular modem management on machines without WWAN hardware.",
            "ModemManager probes serial and USB ports for cellular modems. Desktops and laptops without LTE/5G modems do not need it running.",
            "Faster boot and no serial-port probing.",
            "Built-in or USB cellular modems will not be managed until re-enabled.",
            Risk::Low,
            Some(PresetTier::Balanced),
            Restart::None,
            systemd_unit("ModemManager.service", SystemdScope::System)
        ),
        tweak!(
            "linux.background.cups-browsed",
            "background",
            "Automatic network printer discovery",
            "Stops background browsing for shared network printers.",
            "cups-browsed continuously polls the local network for advertised printers. Manually configured printers continue working normally.",
            "Less background network polling and wakeups.",
            "Printers on the local network will not appear automatically without manual setup.",
            Risk::Low,
            Some(PresetTier::Balanced),
            Restart::None,
            systemd_unit("cups-browsed.service", SystemdScope::System)
        ),
        tweak!(
            "linux.background.geoclue",
            "background",
            "Geoclue location service",
            "Stops the background geolocation daemon.",
            "Geoclue estimates desktop location for apps and Night Light schedules. Turning it off keeps location lookups inactive.",
            "No background location queries.",
            "Automatic timezone and location-based Night Light will need manual settings.",
            Risk::Low,
            Some(PresetTier::Balanced),
            Restart::None,
            systemd_unit("geoclue.service", SystemdScope::System)
        ),
        tweak!(
            "linux.background.avahi",
            "background",
            "Avahi mDNS local discovery",
            "Stops multicast DNS service discovery on the local network.",
            "Avahi resolves `.local` hostnames and advertises local services. Turning it off reduces local network chatter when mDNS is unused.",
            "Less local network broadcast traffic.",
            "`.local` hostnames and automatic AirPrint/local share discovery will stop working.",
            Risk::Medium,
            Some(PresetTier::Aggressive),
            Restart::None,
            systemd_unit("avahi-daemon.service", SystemdScope::System)
        ),
    ];

    finalize(
        TargetPlatform::Linux,
        vec![
            category(
                "telemetry",
                "Telemetry and crash reporting",
                "Automatic crash reporters and error submission daemons.",
            ),
            category(
                "indexing",
                "Desktop file indexing",
                "Background search miners and metadata extractors.",
            ),
            category(
                "background",
                "Optional background services",
                "Peripheral discovery, cellular modem, and location helpers.",
            ),
        ],
        tweaks,
    )
}
