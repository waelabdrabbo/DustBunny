//! The Linux systemd catalog.
//!
//! Every entry targets an optional telemetry, crash-reporting, desktop
//! indexing, or peripheral background systemd unit. Networking, security,
//! firewall, display manager, SSH, and update units are strictly forbidden.

use super::catalog::{
    category, finalize, flatpak_remove_unused, gsettings, journal_vacuum, journald_dropin,
    kwriteconfig, package_cache_clean, systemd_unit, thumbnail_cache_clean, tweak,
};
use super::types::{
    Catalog, LinuxPkgManager, PresetTier, Restart, Risk, SystemdScope, TargetPlatform,
};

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
        tweak!(
            "linux.privacy.gnome-problem-reporting",
            "privacy",
            "GNOME technical problem reporting",
            "Disables automatic GNOME technical problem reports.",
            "Sets org.gnome.desktop.privacy report-technical-problems to false so crash details stay on your machine.",
            "No background GNOME crash telemetry.",
            "GNOME will not prompt to send automatic problem reports.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            gsettings(
                "org.gnome.desktop.privacy",
                "report-technical-problems",
                "false"
            )
        ),
        tweak!(
            "linux.privacy.gnome-usage-stats",
            "privacy",
            "GNOME software usage statistics",
            "Stops GNOME from collecting anonymous app usage metrics.",
            "Sets org.gnome.desktop.privacy send-software-usage-stats to false for the current desktop user.",
            "Application launch statistics stay private.",
            "Software center recommendations will not use local launch statistics.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            gsettings(
                "org.gnome.desktop.privacy",
                "send-software-usage-stats",
                "false"
            )
        ),
        tweak!(
            "linux.privacy.kde-user-feedback",
            "privacy",
            "KDE Plasma user feedback",
            "Sets KDE Plasma telemetry feedback level to disabled (0).",
            "Writes FeedbackLevel=0 in PlasmaUserFeedback so KDE does not send periodic telemetry.",
            "No KDE Plasma telemetry uploads.",
            "KDE developers will not receive anonymous usage stats from this session.",
            Risk::Low,
            Some(PresetTier::Essential),
            Restart::None,
            kwriteconfig("PlasmaUserFeedback", "Global", "FeedbackLevel", "0")
        ),
        tweak!(
            "linux.performance.gnome-animations",
            "performance",
            "GNOME desktop animations",
            "Turns off window and workspace animations in GNOME Shell.",
            "Sets org.gnome.desktop.interface enable-animations to false for snappier window switching and lower GPU load.",
            "Instant window transitions and lower compositor overhead.",
            "Window open, minimize, and overview transitions will not animate.",
            Risk::Low,
            Some(PresetTier::Aggressive),
            Restart::None,
            gsettings("org.gnome.desktop.interface", "enable-animations", "false")
        ),
        tweak!(
            "linux.performance.kde-animations",
            "performance",
            "KDE Plasma animations",
            "Sets KDE Plasma global animation speed factor to instant (0).",
            "Writes AnimationDurationFactor=0 under [KDE] in kdeglobals for snappier desktop transitions.",
            "Faster window and desktop switching.",
            "KDE desktop transitions become immediate instead of animated.",
            Risk::Low,
            Some(PresetTier::Aggressive),
            Restart::LogOut,
            kwriteconfig("kdeglobals", "KDE", "AnimationDurationFactor", "0")
        ),
        tweak!(
            "linux.performance.journald-cap",
            "performance",
            "Cap systemd journal disk size (250 MB)",
            "Limits persistent systemd-journald logs to 250 MB via a drop-in config.",
            "Creates /etc/systemd/journald.conf.d/90-dustbunny.conf with SystemMaxUse=250M and captures any existing file so Restore brings back your exact previous config.",
            "Prevents system logs from silently growing to several gigabytes.",
            "Older system journal entries rotate out sooner once logs pass 250 MB.",
            Risk::Low,
            Some(PresetTier::Balanced),
            Restart::None,
            journald_dropin("90-dustbunny.conf", "250M")
        ),
        tweak!(
            "linux.maintenance.journal-vacuum",
            "maintenance",
            "Vacuum systemd journal logs (200 MB)",
            "Trims archived systemd journal files down to 200 MB immediately.",
            "Runs journalctl --vacuum-size=200M as a one-shot maintenance action to reclaim space from old system logs.",
            "Immediately reclaims gigabytes of archived journal files.",
            "Removed old log entries cannot be restored.",
            Risk::Low,
            None,
            Restart::None,
            journal_vacuum("200M")
        ),
        tweak!(
            "linux.maintenance.flatpak-unused",
            "maintenance",
            "Remove unused Flatpak runtimes",
            "Uninstalls orphaned Flatpak runtimes and SDK extensions.",
            "Runs flatpak uninstall --unused -y as a one-shot maintenance action without removing installed apps.",
            "Reclaims space from obsolete Flatpak platform runtimes.",
            "Old runtimes would need to be re-downloaded if an older Flatpak app is reinstalled.",
            Risk::Low,
            None,
            Restart::None,
            flatpak_remove_unused()
        ),
        tweak!(
            "linux.maintenance.apt-cache",
            "maintenance",
            "Clean APT package cache",
            "Clears downloaded .deb archives in /var/cache/apt/archives.",
            "Runs apt-get clean as a one-shot maintenance action to remove cached package installers.",
            "Reclaims space from previously downloaded Debian/Ubuntu packages.",
            "Reinstalling a package later will download its .deb file again.",
            Risk::Low,
            None,
            Restart::None,
            package_cache_clean(LinuxPkgManager::Apt)
        ),
        tweak!(
            "linux.maintenance.dnf-cache",
            "maintenance",
            "Clean DNF package cache",
            "Clears cached Fedora/RHEL repository metadata and RPM packages.",
            "Runs dnf clean all as a one-shot maintenance action to remove cached package data.",
            "Reclaims disk space in /var/cache/dnf.",
            "The next dnf command will refresh repository metadata.",
            Risk::Low,
            None,
            Restart::None,
            package_cache_clean(LinuxPkgManager::Dnf)
        ),
        tweak!(
            "linux.maintenance.pacman-cache",
            "maintenance",
            "Prune Pacman package cache",
            "Keeps recent package versions and removes older cached tarballs.",
            "Runs paccache -r as a one-shot maintenance action to prune old Pacman archives.",
            "Reclaims space in /var/cache/pacman/pkg while keeping recent rollback versions.",
            "Older cached package versions beyond the default keep count are removed.",
            Risk::Low,
            None,
            Restart::None,
            package_cache_clean(LinuxPkgManager::Pacman)
        ),
        tweak!(
            "linux.maintenance.thumbnails",
            "maintenance",
            "Clear user thumbnail cache",
            "Removes cached preview thumbnails from ~/.cache/thumbnails.",
            "Deletes generated desktop thumbnail files in your home cache directory; file managers regenerate them on demand.",
            "Reclaims space from stale preview images.",
            "File managers will regenerate thumbnails the next time you browse media folders.",
            Risk::Low,
            None,
            Restart::None,
            thumbnail_cache_clean()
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
                "privacy",
                "Desktop privacy",
                "GNOME and KDE usage statistics and problem reporting.",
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
            category(
                "performance",
                "Responsiveness and log limits",
                "Desktop animations and systemd journal size caps.",
            ),
            category(
                "maintenance",
                "One-shot storage maintenance",
                "Package manager caches, unused Flatpak runtimes, journals, and thumbnails.",
            ),
        ],
        tweaks,
    )
}
