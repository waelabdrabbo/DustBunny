//! Platform cleanup locations, name tables, and installed-app catalogs.
//!
//! Detection is driven by this module so the cleanup walker stays free of
//! ad-hoc platform checks: each supported desktop gets a profile with the
//! directories that hold caches, app data, logs, and models, plus the tables
//! used to recognize apps and system caches.

use crate::paths::path_key;
use globset::{Glob, GlobSet, GlobSetBuilder};
use std::collections::HashSet;
use std::ffi::OsStr;
use std::path::{Path, PathBuf};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PlatformKind {
    Macos,
    Linux,
    Windows,
}

impl PlatformKind {
    pub fn current() -> Self {
        #[cfg(target_os = "macos")]
        {
            Self::Macos
        }
        #[cfg(target_os = "linux")]
        {
            Self::Linux
        }
        #[cfg(windows)]
        {
            Self::Windows
        }
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        {
            Self::Linux
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum RootKind {
    /// The root's children are cache entries; classify them and stop.
    Cache,
    /// The root's children are app-data directories; classify or descend.
    Support,
    /// The root's children follow the log rules.
    Logs,
    /// The root itself is a downloaded-model directory.
    Model,
    /// The root itself is a system cache or diagnostic directory.
    SystemData,
    /// The root itself is a developer cache.
    Dev,
    /// The root's children are app ids (for example Flatpak `~/.var/app`).
    AppData,
    /// The root's children are individual system cache files.
    SystemFiles,
}

#[derive(Clone, Debug)]
pub struct PlatformRoot {
    pub path: PathBuf,
    pub kind: RootKind,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CandidateShape {
    MacApp,
    LinuxReverseDns,
    WindowsAppName,
}

#[derive(Clone, Debug)]
pub struct PlatformProfile {
    pub kind: PlatformKind,
    pub roots: Vec<PlatformRoot>,
    pub cache_system_names: Vec<String>,
    pub support_skip_names: Vec<String>,
    pub ai_names: Vec<String>,
    pub dev_names: Vec<String>,
    pub vendor_skip_names: Vec<String>,
    pub candidate_shape: CandidateShape,
}

#[derive(Clone, Debug, Default)]
pub struct KnownDirs {
    pub home: Option<PathBuf>,
    pub cache: Option<PathBuf>,
    pub config: Option<PathBuf>,
    pub data: Option<PathBuf>,
    pub data_local: Option<PathBuf>,
    pub state: Option<PathBuf>,
    pub program_data: Option<PathBuf>,
}

#[derive(Clone, Debug)]
pub struct CleanupEnvironment {
    pub profile: PlatformProfile,
    pub installed: InstalledApps,
    pub excluded: Vec<PathBuf>,
    excluded_globs: GlobSet,
    excluded_categories: HashSet<String>,
}

fn compile_ignore_rules(raw: Vec<PathBuf>) -> (Vec<PathBuf>, GlobSet, HashSet<String>) {
    let mut paths = Vec::new();
    let mut globs = GlobSetBuilder::new();
    let mut categories = HashSet::new();
    for entry in raw {
        let text = entry.to_string_lossy();
        let trimmed = text.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(cat) = trimmed
            .strip_prefix("category:")
            .or_else(|| trimmed.strip_prefix("CATEGORY:"))
        {
            let slug = cat.trim().to_ascii_lowercase();
            if !slug.is_empty() {
                categories.insert(slug);
            }
            continue;
        }
        if trimmed.contains('*') || trimmed.contains('?') || trimmed.contains('[') {
            if let Ok(glob) = Glob::new(trimmed) {
                globs.add(glob);
            }
            continue;
        }
        paths.push(entry);
    }
    let glob_set = globs.build().unwrap_or_else(|_| GlobSet::empty());
    (paths, glob_set, categories)
}

impl CleanupEnvironment {
    /// Discover the host environment. Catalog failures are non-fatal and leave
    /// the installed-app catalog unavailable, which disables leftovers.
    pub fn discover(excluded: Vec<PathBuf>) -> Self {
        let known = KnownDirs::discover();
        let kind = PlatformKind::current();
        let profile = PlatformProfile::standard(kind, &known);
        let installed = InstalledApps::discover(kind, &known);
        let (excluded, excluded_globs, excluded_categories) = compile_ignore_rules(excluded);
        Self {
            profile,
            installed,
            excluded,
            excluded_globs,
            excluded_categories,
        }
    }

    /// Structural-only environment: no platform roots and no catalog.
    pub fn empty() -> Self {
        Self {
            profile: PlatformProfile::empty(PlatformKind::current()),
            installed: InstalledApps::default(),
            excluded: Vec::new(),
            excluded_globs: GlobSet::empty(),
            excluded_categories: HashSet::new(),
        }
    }

    pub fn for_profile(
        profile: PlatformProfile,
        installed: InstalledApps,
        excluded: Vec<PathBuf>,
    ) -> Self {
        let (excluded, excluded_globs, excluded_categories) = compile_ignore_rules(excluded);
        Self {
            profile,
            installed,
            excluded,
            excluded_globs,
            excluded_categories,
        }
    }

    pub fn is_excluded(&self, path: &Path) -> bool {
        if self
            .excluded
            .iter()
            .any(|excluded| path_is_under(path, excluded))
        {
            return true;
        }
        if !self.excluded_globs.is_empty() {
            if self.excluded_globs.is_match(path) {
                return true;
            }
            if let Some(name) = path.file_name()
                && self.excluded_globs.is_match(Path::new(name))
            {
                return true;
            }
        }
        false
    }

    pub fn is_category_excluded(&self, category: &str) -> bool {
        self.excluded_categories
            .contains(&category.to_ascii_lowercase())
    }

    pub fn has_installed_catalog(&self) -> bool {
        self.installed.available
    }
}

impl PlatformProfile {
    pub fn empty(kind: PlatformKind) -> Self {
        Self {
            kind,
            roots: Vec::new(),
            cache_system_names: Vec::new(),
            support_skip_names: Vec::new(),
            ai_names: Vec::new(),
            dev_names: Vec::new(),
            vendor_skip_names: Vec::new(),
            candidate_shape: CandidateShape::MacApp,
        }
    }

    pub fn standard(kind: PlatformKind, known: &KnownDirs) -> Self {
        let (cache_system, support_skip, candidate_shape) = match kind {
            PlatformKind::Macos => (
                MAC_CACHE_SYSTEM_NAMES,
                MAC_SUPPORT_SKIP_NAMES,
                CandidateShape::MacApp,
            ),
            PlatformKind::Linux => (
                LINUX_CACHE_SYSTEM_NAMES,
                LINUX_SUPPORT_SKIP_NAMES,
                CandidateShape::LinuxReverseDns,
            ),
            PlatformKind::Windows => (
                &[][..],
                WINDOWS_SUPPORT_SKIP_NAMES,
                CandidateShape::WindowsAppName,
            ),
        };
        let mut support_skip_names = normalize_table(support_skip);
        for name in normalize_table(GENERIC_SKIP_NAMES) {
            if !support_skip_names.contains(&name) {
                support_skip_names.push(name);
            }
        }
        Self {
            kind,
            roots: build_roots(kind, known),
            cache_system_names: normalize_table(cache_system),
            support_skip_names,
            ai_names: normalize_table(AI_NAMES),
            dev_names: normalize_table(DEV_NAMES),
            vendor_skip_names: normalize_table(VENDOR_SKIP_NAMES),
            candidate_shape,
        }
    }

    pub fn matches_ai(&self, name: &str) -> bool {
        matches_normalized(&normalize_name(name), &self.ai_names)
    }

    pub fn matches_dev(&self, name: &str) -> bool {
        matches_normalized(&normalize_name(name), &self.dev_names)
    }

    pub fn is_system_cache(&self, name: &str) -> bool {
        matches_normalized(&normalize_name(name), &self.cache_system_names)
    }

    pub fn is_support_skip(&self, name: &str) -> bool {
        matches_normalized(&normalize_name(name), &self.support_skip_names)
    }

    pub fn is_vendor_skip(&self, name: &str) -> bool {
        matches_normalized(&normalize_name(name), &self.vendor_skip_names)
    }

    pub fn is_leftover_candidate_name(&self, name: &str) -> bool {
        match self.candidate_shape {
            CandidateShape::MacApp => is_reverse_dns(name) || looks_like_mac_app_name(name),
            CandidateShape::LinuxReverseDns => is_reverse_dns(name),
            CandidateShape::WindowsAppName => {
                is_reverse_dns(name) || looks_like_windows_app_name(name)
            }
        }
    }
}

impl KnownDirs {
    pub fn discover() -> Self {
        let base = directories::BaseDirs::new();
        let home = base
            .as_ref()
            .map(|dirs| dirs.home_dir().to_path_buf())
            .or_else(crate::volumes::home_dir);
        let cache = base.as_ref().map(|dirs| dirs.cache_dir().to_path_buf());
        let config = base.as_ref().map(|dirs| dirs.config_dir().to_path_buf());
        let data = base.as_ref().map(|dirs| dirs.data_dir().to_path_buf());
        let data_local = base
            .as_ref()
            .map(|dirs| dirs.data_local_dir().to_path_buf());
        let state = base
            .as_ref()
            .and_then(|dirs| dirs.state_dir().map(Path::to_path_buf));
        #[cfg(windows)]
        let program_data = std::env::var_os("ProgramData").map(PathBuf::from);
        #[cfg(not(windows))]
        let program_data = None;
        Self {
            home,
            cache,
            config,
            data,
            data_local,
            state,
            program_data,
        }
    }

    #[cfg(test)]
    pub fn for_test(kind: PlatformKind, home: &Path) -> Self {
        let base = home.to_path_buf();
        match kind {
            PlatformKind::Macos => {
                let config = Some(base.join("Library").join("Application Support"));
                let cache = Some(base.join("Library").join("Caches"));
                Self {
                    home: Some(base),
                    cache,
                    config: config.clone(),
                    data: config.clone(),
                    data_local: config,
                    state: None,
                    program_data: None,
                }
            }
            PlatformKind::Linux => {
                let config = Some(base.join(".config"));
                let data = Some(base.join(".local").join("share"));
                let cache = Some(base.join(".cache"));
                let state = Some(base.join(".local").join("state"));
                Self {
                    home: Some(base),
                    cache,
                    config,
                    data: data.clone(),
                    data_local: data,
                    state,
                    program_data: None,
                }
            }
            PlatformKind::Windows => {
                let roaming = Some(base.join("AppData").join("Roaming"));
                let local = Some(base.join("AppData").join("Local"));
                let program_data = Some(base.join("ProgramData"));
                Self {
                    home: Some(base),
                    cache: local.clone(),
                    config: roaming.clone(),
                    data: roaming,
                    data_local: local,
                    state: None,
                    program_data,
                }
            }
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct InstalledApps {
    available: bool,
    bundle_ids: HashSet<String>,
    names: HashSet<String>,
    tokens: HashSet<String>,
}

impl InstalledApps {
    pub fn unavailable() -> Self {
        Self::default()
    }

    pub fn is_available(&self) -> bool {
        self.available
    }

    pub fn from_entries(entries: impl IntoIterator<Item = (String, String)>) -> Self {
        let mut apps = Self::default();
        for (id, name) in entries {
            apps.add(&id, &name);
        }
        apps
    }

    pub fn is_installed(&self, name: &str) -> bool {
        if !self.available {
            return false;
        }
        let trimmed = name.trim().to_lowercase();
        let trimmed = trimmed
            .strip_suffix(".savedstate")
            .or_else(|| trimmed.strip_suffix(".plist"))
            .unwrap_or(&trimmed);
        if trimmed.contains('.') && is_reverse_dns(trimmed) {
            if self.bundle_ids.contains(trimmed) {
                return true;
            }
            return self.bundle_ids.iter().any(|id| {
                trimmed.starts_with(id.as_str()) && trimmed.as_bytes().get(id.len()) == Some(&b'.')
            });
        }
        let normalized = normalize_name(trimmed);
        if normalized.is_empty() {
            return false;
        }
        if self.names.contains(&normalized) {
            return true;
        }
        normalized
            .split(' ')
            .filter(|token| token.chars().count() >= 4)
            .any(|token| !AMBIGUOUS_TOKENS.contains(&token) && self.tokens.contains(token))
    }

    fn add(&mut self, id: &str, name: &str) {
        let id = id.trim();
        let name = name.trim();
        if id.is_empty() && name.is_empty() {
            return;
        }
        self.available = true;
        if !id.is_empty() {
            self.bundle_ids.insert(id.to_lowercase());
        }
        for value in [id, name] {
            let normalized = normalize_name(value);
            if normalized.is_empty() {
                continue;
            }
            self.names.insert(normalized.clone());
            for token in normalized.split(' ') {
                if token.chars().count() >= 4 {
                    self.tokens.insert(token.to_owned());
                }
            }
        }
    }

    pub fn discover(kind: PlatformKind, known: &KnownDirs) -> Self {
        match kind {
            #[cfg(target_os = "macos")]
            PlatformKind::Macos => discover_macos(known),
            PlatformKind::Linux => discover_linux(known),
            PlatformKind::Windows => discover_windows(known),
            #[cfg(not(target_os = "macos"))]
            PlatformKind::Macos => Self::default(),
        }
    }
}

pub(crate) fn normalize_name(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    let mut pending_space = false;
    for character in value.chars() {
        if character.is_alphanumeric() {
            if pending_space && !out.is_empty() {
                out.push(' ');
            }
            for lower in character.to_lowercase() {
                out.push(lower);
            }
            pending_space = false;
        } else if !out.is_empty() {
            pending_space = true;
        }
    }
    out
}

fn normalize_table(values: &[&str]) -> Vec<String> {
    let mut out = Vec::new();
    let mut seen = HashSet::new();
    for value in values {
        let normalized = normalize_name(value);
        if !normalized.is_empty() && seen.insert(normalized.clone()) {
            out.push(normalized);
        }
    }
    out
}

fn matches_normalized(normalized: &str, table: &[String]) -> bool {
    if normalized.is_empty() {
        return false;
    }
    let tokens: Vec<&str> = normalized
        .split(' ')
        .filter(|token| !token.is_empty())
        .collect();
    table.iter().any(|candidate| {
        if candidate.contains(' ') {
            normalized == candidate.as_str() || normalized.contains(candidate.as_str())
        } else if candidate.chars().count() >= 4 {
            normalized.contains(candidate.as_str())
        } else {
            tokens.iter().any(|token| token == candidate)
        }
    })
}

fn is_reverse_dns(value: &str) -> bool {
    let parts: Vec<&str> = value.split('.').collect();
    if parts.len() < 2 || parts.iter().any(|part| part.is_empty()) {
        return false;
    }
    let first = parts[0];
    (2..=6).contains(&first.len())
        && first
            .chars()
            .all(|character| character.is_ascii_alphabetic())
}

fn looks_like_mac_app_name(value: &str) -> bool {
    if value.starts_with('.') || value.starts_with('$') {
        return false;
    }
    let Some(first) = value.chars().next() else {
        return false;
    };
    first.is_uppercase()
        && value.chars().count() >= 4
        && value.chars().any(|character| character.is_lowercase())
}

fn looks_like_windows_app_name(value: &str) -> bool {
    if value.starts_with('{')
        || value.starts_with('.')
        || value.starts_with('$')
        || value.starts_with('~')
    {
        return false;
    }
    if value.contains(' ') || value.contains('-') {
        return value.chars().any(|character| character.is_alphabetic());
    }
    looks_like_mac_app_name(value)
}

pub fn path_is_under(path: &Path, root: &Path) -> bool {
    let path = path_key(path);
    let root = path_key(root);
    if path == root {
        return true;
    }
    if !path.starts_with(&root) {
        return false;
    }
    if root.last().is_some_and(|byte| is_separator(*byte)) {
        return true;
    }
    path.get(root.len()).is_some_and(|byte| is_separator(*byte))
}

pub(crate) fn is_separator(byte: u8) -> bool {
    byte == b'/' || byte == b'\\'
}

pub(crate) fn component_eq(left: &OsStr, right: &OsStr) -> bool {
    #[cfg(any(target_os = "macos", windows))]
    {
        left.to_string_lossy()
            .eq_ignore_ascii_case(&right.to_string_lossy())
    }
    #[cfg(not(any(target_os = "macos", windows)))]
    {
        left == right
    }
}

const AMBIGUOUS_TOKENS: &[&str] = &[
    "data", "cache", "caches", "logs", "temp", "helper", "update", "updater", "shipit", "support",
    "shared", "common", "desktop", "app", "apps", "client", "server", "cloud", "sync", "service",
    "services", "agent", "daemon", "launcher",
];

const GENERIC_SKIP_NAMES: &[&str] = &[
    "cache",
    "caches",
    "log",
    "logs",
    "tmp",
    "temp",
    "data",
    "files",
    "assets",
    "resources",
    "plugins",
    "extensions",
    "config",
    "settings",
    "support",
    "shared",
    "common",
];

const AI_NAMES: &[&str] = &[
    "claude",
    "anthropic",
    "chatgpt",
    "openai",
    "ollama",
    "lmstudio",
    "lm studio",
    "jan",
    "perplexity",
    "deepseek",
    "huggingface",
    "hugging face",
    "transformers",
    "whisper",
    "torch",
    "diffusers",
    "safetensors",
    "comfyui",
    "stable diffusion",
    "automatic1111",
    "koboldcpp",
    "llama.cpp",
    "llama cpp",
    "vllm",
    "msty",
    "witsy",
    "chatbox",
    "pinokio",
    "open webui",
    "text-generation-webui",
    "opencode",
    "codex",
    "gemini",
    "copilot",
    "midjourney",
    "elevenlabs",
];

const DEV_NAMES: &[&str] = &[
    "org.swift.swiftpm",
    "swiftpm",
    "homebrew",
    "yarn",
    "npm",
    "pnpm",
    "bun",
    "cocoapods",
    "gradle",
    "go-build",
    "pip",
    "uv",
    "ruff",
    "cypress",
    "playwright",
    "ms-playwright",
    "puppeteer",
    "electron",
    "node-gyp",
    "jetpackcache",
    "maven",
    "sbt",
    "cargo",
    "deno",
    "esbuild",
    "swc",
    "turbo",
    "nx",
    "vite",
    "webpack",
    "dart",
    "flutter",
    "nuget",
    "composer",
    "gem",
    "hex",
    "terraform",
    "com.apple.dt.xcode",
    "xcode",
];

const VENDOR_SKIP_NAMES: &[&str] = &[
    "adobe",
    "microsoft",
    "google",
    "mozilla",
    "apple",
    "jetbrains",
    "docker",
    "intel",
    "nvidia",
    "amd",
    "macromedia",
    "identities",
    "fortinet",
    "ivanti",
    "juniper",
    "oracle",
    "sun",
    "citrix",
    "vmware",
    "parallels",
    "autodesk",
    "unity",
    "epic games",
    "steam",
    "valve",
];

const MAC_CACHE_SYSTEM_NAMES: &[&str] = &[
    "cloudkit",
    "geoservices",
    "familycircle",
    "siritts",
    "animoji",
    "knowledge",
    "passkit",
    "gamekit",
    "identityservices",
    "applemediaservices",
    "amsdatamigratortool",
    "differentialprivacy",
    "fileprovider",
    "clouddocs",
    "metadata",
    "askpermissiond",
    "cctclearcutlogger",
    "familycontrols",
    "biome",
    "addressbook",
    "callhistorydb",
    "callhistorytransactions",
    "controlcenter",
    "crashreporter",
    "diskimages",
    "facetime",
    "intelligenceflow",
];

const MAC_SUPPORT_SKIP_NAMES: &[&str] = &[
    "addressbook",
    "animoji",
    "callhistorydb",
    "callhistorytransactions",
    "clouddocs",
    "cloudkit",
    "controlcenter",
    "crashreporter",
    "differentialprivacy",
    "diskimages",
    "facetime",
    "familycircle",
    "fileprovider",
    "gamekit",
    "geoservices",
    "identityservices",
    "intelligenceflow",
    "knowledge",
    "passkit",
    "siritts",
    "applemediaservices",
    "amsdatamigratortool",
    "metadata",
    "askpermissiond",
    "cctclearcutlogger",
    "familycontrols",
    "biome",
    "com apple",
    "mobile documents",
    "icloud",
    "photos",
    "messages",
    "mail",
    "safari",
    "contacts",
    "calendar",
    "reminders",
    "notes",
    "music",
    "tv",
    "podcasts",
    "books",
    "news",
    "stocks",
    "home",
    "shortcuts",
    "voice memos",
    "app store",
    "find my",
    "maps",
    "weather",
    "clock",
    "calculator",
];

const LINUX_CACHE_SYSTEM_NAMES: &[&str] = &[
    "fontconfig",
    "mesa shader cache",
    "thumbnails",
    "tracker3",
    "dconf",
    "gvfs",
    "pulse",
    "pipewire",
    "systemd",
    "gnome shell",
    "kio",
    "baloo",
    "krunner",
    "kded",
    "plasma",
    "qtwebengine",
    "wayland",
    "x11",
    "ksycoca5",
    "kactivitymanagerd",
    "gtk 3 0",
    "ibus",
    "gstreamer 1 0",
    "mesa",
];

const LINUX_SUPPORT_SKIP_NAMES: &[&str] = &[
    "applications",
    "icons",
    "flatpak",
    "trash",
    "mime",
    "themes",
    "fonts",
    "keyrings",
    "pki",
    "dbus 1",
    "dconf",
    "gtk 3 0",
    "pulse",
    "systemd",
    "gvfs metadata",
    "gnome shell",
    "evolution",
    "tracker3",
    "recently used xbel",
    "autostart",
    "user dirs dirs",
    "mimeapps list",
    "goa 1 0",
    "libreoffice",
    "qt5ct",
    "kdeglobals",
    "kdedefaults",
    "kio",
    "baloo",
    "krunner",
    "plasma",
    "kactivitymanagerd",
    "ksycoca5",
    "session",
    "accessibility",
    "fontconfig",
    "qtproject",
    "nautilus",
    "gedit",
    "gnome terminal",
    "gnome control center",
    "gnome session",
    "pipewire",
    "wireplumber",
    "xorg",
    "wayland",
    "gtk 2 0",
    "gtk 4 0",
    "glib 2 0",
    "gstreamer 1 0",
    "mesa",
];

const WINDOWS_SUPPORT_SKIP_NAMES: &[&str] = &[
    "packages",
    "programs",
    "microsoft",
    "nvidia",
    "amd",
    "intel",
    "google",
    "adobe",
    "mozilla",
    "apple computer",
    "macromedia",
    "identities",
    "temp",
    "crashdumps",
    "d3dscache",
    "comms",
    "connecteddevicesplatform",
    "elevateddiagnostics",
    "fontcache",
    "iconcache",
    "publishers",
    "placeholdertilelogofolder",
    "virtualstore",
    "tiledatalayer",
    "webcache",
    "application data",
    "history",
    "temporary internet files",
    "microsoft edge",
    "nvidia corporation",
    "intel corporation",
    "package cache",
    "programdata",
    "windows",
    "windowsapps",
];

fn build_roots(kind: PlatformKind, known: &KnownDirs) -> Vec<PlatformRoot> {
    let home = known.home.as_deref();
    let mut roots = Vec::new();
    let cache = known.cache.as_deref();
    let config = known.config.as_deref();
    let data = known.data.as_deref();
    let local = known.data_local.as_deref();
    let state = known.state.as_deref();
    match kind {
        PlatformKind::Macos => {
            push_opt(&mut roots, cache, RootKind::Cache);
            push_child(&mut roots, home, &[".cache"], RootKind::Cache);
            push_opt(&mut roots, config, RootKind::Support);
            push_child(&mut roots, home, &["Library", "Logs"], RootKind::Logs);
            push_child(
                &mut roots,
                home,
                &["Library", "Logs", "DiagnosticReports"],
                RootKind::SystemData,
            );
            push_child(
                &mut roots,
                home,
                &["Library", "Logs", "CrashReporter"],
                RootKind::SystemData,
            );
            push_child(&mut roots, home, &[".ollama", "models"], RootKind::Model);
            push_child(&mut roots, home, &[".lmstudio", "models"], RootKind::Model);
            push_child(&mut roots, home, &[".npm", "_cacache"], RootKind::Dev);
            push_child(
                &mut roots,
                home,
                &[".cargo", "registry", "cache"],
                RootKind::Dev,
            );
        }
        PlatformKind::Linux => {
            push_opt(&mut roots, cache, RootKind::Cache);
            push_opt(&mut roots, config, RootKind::Support);
            push_opt(&mut roots, data, RootKind::Support);
            push_opt(&mut roots, state, RootKind::Logs);
            push_child(&mut roots, home, &[".var", "app"], RootKind::AppData);
            push_child(&mut roots, home, &[".ollama", "models"], RootKind::Model);
            push_child(&mut roots, home, &[".lmstudio", "models"], RootKind::Model);
            push_child(&mut roots, home, &[".npm", "_cacache"], RootKind::Dev);
            push_child(
                &mut roots,
                home,
                &[".cargo", "registry", "cache"],
                RootKind::Dev,
            );
            push_child(&mut roots, data, &["pnpm", "store"], RootKind::Dev);
            push_child(&mut roots, home, &[".gradle", "caches"], RootKind::Dev);
            push_child(&mut roots, home, &[".m2", "repository"], RootKind::Dev);
            push_child(
                &mut roots,
                home,
                &["go", "pkg", "mod", "cache", "download"],
                RootKind::Dev,
            );
        }
        PlatformKind::Windows => {
            push_opt(&mut roots, config, RootKind::Support);
            push_opt(&mut roots, local, RootKind::Support);
            push_child(&mut roots, home, &[".ollama", "models"], RootKind::Model);
            push_child(&mut roots, home, &[".lmstudio", "models"], RootKind::Model);
            push_child(&mut roots, local, &["Ollama", "models"], RootKind::Model);
            push_child(&mut roots, local, &["CrashDumps"], RootKind::SystemData);
            push_child(
                &mut roots,
                local,
                &["Microsoft", "Windows", "WER"],
                RootKind::SystemData,
            );
            push_child(&mut roots, local, &["D3DSCache"], RootKind::SystemData);
            push_child(
                &mut roots,
                local,
                &["NVIDIA", "DXCache"],
                RootKind::SystemData,
            );
            push_child(&mut roots, local, &["AMD", "DxCache"], RootKind::SystemData);
            push_child(
                &mut roots,
                local,
                &["Microsoft", "Windows", "INetCache"],
                RootKind::SystemData,
            );
            push_child(
                &mut roots,
                local,
                &["Microsoft", "Windows", "Explorer"],
                RootKind::SystemFiles,
            );
            push_child(&mut roots, local, &["npm-cache"], RootKind::Dev);
            push_child(&mut roots, local, &["pnpm-store"], RootKind::Dev);
            push_child(&mut roots, local, &["Yarn", "Cache"], RootKind::Dev);
            push_child(&mut roots, local, &["pip", "Cache"], RootKind::Dev);
            push_child(&mut roots, local, &["uv", "cache"], RootKind::Dev);
            push_child(&mut roots, local, &["NuGet", "v3-cache"], RootKind::Dev);
            push_child(&mut roots, local, &["go-build"], RootKind::Dev);
            push_child(
                &mut roots,
                home,
                &[".cargo", "registry", "cache"],
                RootKind::Dev,
            );
            push_child(&mut roots, home, &[".gradle", "caches"], RootKind::Dev);
            push_child(&mut roots, home, &[".m2", "repository"], RootKind::Dev);
        }
    }
    roots.retain(|root| {
        let key = path_key(&root.path);
        !key.is_empty()
    });
    let mut seen = HashSet::new();
    roots.retain(|root| seen.insert(path_key(&root.path)));
    roots.sort_by_key(|root| std::cmp::Reverse(root.path.components().count()));
    roots
}

fn push_opt(roots: &mut Vec<PlatformRoot>, path: Option<&Path>, kind: RootKind) {
    if let Some(path) = path {
        roots.push(PlatformRoot {
            path: path.to_path_buf(),
            kind,
        });
    }
}

fn push_child(roots: &mut Vec<PlatformRoot>, base: Option<&Path>, parts: &[&str], kind: RootKind) {
    if let Some(base) = base {
        let mut path = base.to_path_buf();
        for part in parts {
            path.push(*part);
        }
        roots.push(PlatformRoot { path, kind });
    }
}

#[cfg(target_os = "macos")]
fn discover_macos(known: &KnownDirs) -> InstalledApps {
    use plist::Value;

    fn is_app_bundle(name: &OsStr) -> bool {
        name.to_string_lossy()
            .to_ascii_lowercase()
            .ends_with(".app")
    }

    fn add_bundle(path: &Path, apps: &mut InstalledApps, count: &mut usize) {
        if *count >= 500 {
            return;
        }
        let info = path.join("Contents/Info.plist");
        let Ok(value) = Value::from_file(&info) else {
            return;
        };
        let Some(dict) = value.into_dictionary() else {
            return;
        };
        let read = |key: &str| {
            dict.get(key)
                .and_then(|value| value.as_string())
                .unwrap_or_default()
                .to_owned()
        };
        let id = read("CFBundleIdentifier");
        let name = {
            let display = read("CFBundleDisplayName");
            if display.is_empty() {
                read("CFBundleName")
            } else {
                display
            }
        };
        let executable = read("CFBundleExecutable");
        if id.is_empty() && name.is_empty() {
            return;
        }
        apps.add(&id, &name);
        if !executable.is_empty() {
            apps.add(&id, &executable);
        }
        *count += 1;
    }

    fn walk(dir: &Path, depth: usize, apps: &mut InstalledApps, count: &mut usize) {
        let Ok(reader) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in reader.flatten() {
            if *count >= 500 {
                return;
            }
            let path = entry.path();
            let name = entry.file_name();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_dir() {
                continue;
            }
            if is_app_bundle(&name) {
                add_bundle(&path, apps, count);
            } else if depth < 3 {
                walk(&path, depth + 1, apps, count);
            }
        }
    }

    let mut apps = InstalledApps::default();
    let mut count = 0usize;
    walk(Path::new("/Applications"), 0, &mut apps, &mut count);
    walk(Path::new("/System/Applications"), 0, &mut apps, &mut count);
    if let Some(home) = known.home.as_deref() {
        walk(&home.join("Applications"), 0, &mut apps, &mut count);
    }
    apps
}

fn discover_linux(known: &KnownDirs) -> InstalledApps {
    let mut apps = InstalledApps::default();
    let mut count = 0usize;
    let mut dirs: Vec<PathBuf> = Vec::new();
    if let Some(data) = known.data.as_deref() {
        dirs.push(data.join("applications"));
    }
    let mut data_dirs: Vec<PathBuf> = std::env::var_os("XDG_DATA_DIRS")
        .map(|value| std::env::split_paths(&value).collect())
        .unwrap_or_default();
    if data_dirs.is_empty() {
        data_dirs = vec![
            PathBuf::from("/usr/local/share"),
            PathBuf::from("/usr/share"),
        ];
    }
    for dir in data_dirs {
        dirs.push(dir.join("applications"));
    }
    dirs.push(PathBuf::from("/var/lib/flatpak/exports/share/applications"));
    if let Some(data) = known.data.as_deref() {
        dirs.push(data.join("flatpak/exports/share/applications"));
    }
    dirs.push(PathBuf::from("/var/lib/snapd/desktop/applications"));

    let mut seen = HashSet::new();
    for dir in dirs {
        if !seen.insert(path_key(&dir)) {
            continue;
        }
        let Ok(reader) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in reader.flatten() {
            if count >= 1500 {
                break;
            }
            let path = entry.path();
            if path.extension().and_then(OsStr::to_str) != Some("desktop") {
                continue;
            }
            let Some(stem) = path.file_stem().and_then(OsStr::to_str) else {
                continue;
            };
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let entry = parse_desktop_entry(&text);
            apps.add(stem, stem);
            if let Some(name) = entry.name.as_deref() {
                apps.add(stem, name);
            }
            if let Some(exec) = entry.exec.as_deref()
                && let Some(id) = exec_identity(exec)
            {
                apps.add(&id, &id);
            }
            if let Some(wm_class) = entry.wm_class.as_deref() {
                apps.add(wm_class, wm_class);
            }
            if let Some(icon) = entry.icon.as_deref() {
                apps.add(icon, icon);
            }
            count += 1;
        }
    }

    let app_dirs = [
        PathBuf::from("/var/lib/flatpak/app"),
        known
            .data
            .as_deref()
            .map(|data| data.join("flatpak/app"))
            .unwrap_or_default(),
    ];
    for dir in app_dirs {
        let Ok(reader) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in reader.flatten() {
            if count >= 1500 {
                break;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            apps.add(&name, &name);
            count += 1;
        }
    }
    apps
}

#[derive(Debug, Default)]
struct DesktopEntry {
    name: Option<String>,
    exec: Option<String>,
    wm_class: Option<String>,
    icon: Option<String>,
}

fn parse_desktop_entry(text: &str) -> DesktopEntry {
    let mut entry = DesktopEntry::default();
    let mut in_main = false;
    for line in text.lines() {
        let line = line.trim();
        if line.is_empty() || line.starts_with('#') {
            continue;
        }
        if line.starts_with('[') {
            in_main = line == "[Desktop Entry]";
            continue;
        }
        if !in_main {
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        if key.contains('[') {
            continue;
        }
        let value = value.trim().to_owned();
        if value.is_empty() {
            continue;
        }
        match key {
            "Name" => entry.name.get_or_insert(value),
            "Exec" => entry.exec.get_or_insert(value),
            "StartupWMClass" => entry.wm_class.get_or_insert(value),
            "Icon" => entry.icon.get_or_insert(value),
            _ => continue,
        };
    }
    entry
}

fn exec_identity(exec: &str) -> Option<String> {
    let mut parts = exec
        .split_whitespace()
        .map(|part| part.trim_matches(['"', '\'']));
    let first = parts.next()?;
    let base = Path::new(first)
        .file_name()
        .and_then(OsStr::to_str)
        .unwrap_or(first);
    if base == "flatpak" || base == "snap" {
        let action = parts.next()?;
        if action == "run" {
            return parts.next().map(str::to_owned);
        }
        return None;
    }
    let stem = Path::new(base)
        .file_stem()
        .and_then(OsStr::to_str)
        .unwrap_or(base);
    Some(stem.to_owned())
}

fn discover_windows(known: &KnownDirs) -> InstalledApps {
    fn shortcut_name(path: &Path) -> Option<String> {
        match path.extension().and_then(OsStr::to_str) {
            Some(extension) if extension.eq_ignore_ascii_case("lnk") => {}
            Some(extension) if extension.eq_ignore_ascii_case("url") => {}
            _ => return None,
        }
        path.file_stem().and_then(OsStr::to_str).map(str::to_owned)
    }

    fn walk_shortcuts(dir: &Path, depth: usize, apps: &mut InstalledApps, count: &mut usize) {
        let Ok(reader) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in reader.flatten() {
            if *count >= 1000 {
                return;
            }
            let path = entry.path();
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if file_type.is_dir() {
                if depth < 5 {
                    walk_shortcuts(&path, depth + 1, apps, count);
                }
                continue;
            }
            if let Some(name) = shortcut_name(&path) {
                apps.add(&name, &name);
                *count += 1;
            }
        }
    }

    fn collect_child_names(dir: &Path, apps: &mut InstalledApps, count: &mut usize) {
        let Ok(reader) = std::fs::read_dir(dir) else {
            return;
        };
        for entry in reader.flatten() {
            if *count >= 1000 {
                return;
            }
            let Ok(file_type) = entry.file_type() else {
                continue;
            };
            if !file_type.is_dir() {
                continue;
            }
            let Some(name) = entry.file_name().to_str().map(str::to_owned) else {
                continue;
            };
            apps.add(&name, &name);
            *count += 1;
        }
    }

    let mut apps = InstalledApps::default();
    let mut count = 0usize;
    if let Some(program_data) = known.program_data.as_deref() {
        walk_shortcuts(
            &program_data.join("Microsoft/Windows/Start Menu/Programs"),
            0,
            &mut apps,
            &mut count,
        );
    }
    if let Some(config) = known.config.as_deref() {
        walk_shortcuts(
            &config.join("Microsoft/Windows/Start Menu/Programs"),
            0,
            &mut apps,
            &mut count,
        );
    }
    for key in ["ProgramW6432", "ProgramFiles", "ProgramFiles(x86)"] {
        if let Some(dir) = std::env::var_os(key) {
            collect_child_names(Path::new(&dir), &mut apps, &mut count);
        }
    }
    if let Some(local) = known.data_local.as_deref() {
        collect_child_names(&local.join("Programs"), &mut apps, &mut count);
        collect_child_names(&local.join("Packages"), &mut apps, &mut count);
    }
    apps
}

#[cfg(test)]
mod tests {
    use super::*;

    fn apps() -> InstalledApps {
        InstalledApps::from_entries(vec![
            ("com.claude.desktop".to_owned(), "Claude".to_owned()),
            ("com.acme.Here".to_owned(), "Acme Here".to_owned()),
            ("Spotify".to_owned(), "Spotify".to_owned()),
        ])
    }

    #[test]
    fn normalizes_names() {
        assert_eq!(
            normalize_name("com.anthropic.Claude-Desktop"),
            "com anthropic claude desktop"
        );
        assert_eq!(normalize_name("  LM   Studio  "), "lm studio");
        assert_eq!(normalize_name("___"), "");
    }

    #[test]
    fn classifies_candidate_shapes() {
        assert!(is_reverse_dns("com.acme.Gone"));
        assert!(is_reverse_dns("ai.opencode.desktop"));
        assert!(!is_reverse_dns("Claude"));
        assert!(!is_reverse_dns("com.acme."));
        assert!(looks_like_mac_app_name("Claude"));
        assert!(looks_like_windows_app_name("Gone App"));
        assert!(!looks_like_windows_app_name("spotify"));
        assert!(!looks_like_mac_app_name("JNA"));
    }

    #[test]
    fn matches_installed_apps() {
        let apps = apps();
        assert!(apps.is_installed("Claude"));
        assert!(apps.is_installed("com.claude.desktop"));
        assert!(apps.is_installed("com.claude.desktop.helper"));
        assert!(apps.is_installed("com.acme.Here"));
        assert!(!apps.is_installed("com.acme.Gone"));
        assert!(apps.is_installed("Spotify"));
        assert!(!InstalledApps::unavailable().is_installed("Claude"));
    }

    #[test]
    fn parses_desktop_entries() {
        let entry = parse_desktop_entry(
            "[Desktop Entry]\nName=Example App\nExec=flatpak run org.example.App %U\nStartupWMClass=example\nIcon=example\n[Desktop Action new]\nName=Ignored\n",
        );
        assert_eq!(entry.name.as_deref(), Some("Example App"));
        assert_eq!(
            entry.exec.as_deref(),
            Some("flatpak run org.example.App %U")
        );
        assert_eq!(entry.wm_class.as_deref(), Some("example"));
        assert_eq!(
            exec_identity(entry.exec.as_deref().unwrap()).as_deref(),
            Some("org.example.App")
        );
    }

    #[test]
    fn extracts_exec_names() {
        assert_eq!(
            exec_identity("/usr/bin/spotify --uri=%U").as_deref(),
            Some("spotify")
        );
        assert_eq!(
            exec_identity("snap run firefox").as_deref(),
            Some("firefox")
        );
        assert_eq!(exec_identity("code --new-window").as_deref(), Some("code"));
    }

    #[test]
    fn builds_platform_roots() {
        let home = Path::new("/fake/home");
        let mac = PlatformProfile::standard(
            PlatformKind::Macos,
            &KnownDirs::for_test(PlatformKind::Macos, home),
        );
        assert!(
            mac.roots.iter().any(
                |root| root.path == home.join("Library/Caches") && root.kind == RootKind::Cache
            )
        );
        assert!(
            mac.roots
                .iter()
                .any(|root| root.path == home.join("Library/Application Support")
                    && root.kind == RootKind::Support)
        );

        let linux = PlatformProfile::standard(
            PlatformKind::Linux,
            &KnownDirs::for_test(PlatformKind::Linux, home),
        );
        assert!(
            linux
                .roots
                .iter()
                .any(|root| root.path == home.join(".cache") && root.kind == RootKind::Cache)
        );
        assert!(
            linux
                .roots
                .iter()
                .any(|root| root.path == home.join(".config") && root.kind == RootKind::Support)
        );
        assert!(
            linux
                .roots
                .iter()
                .any(|root| root.path == home.join(".var/app") && root.kind == RootKind::AppData)
        );

        let windows = PlatformProfile::standard(
            PlatformKind::Windows,
            &KnownDirs::for_test(PlatformKind::Windows, home),
        );
        assert!(
            windows
                .roots
                .iter()
                .any(|root| root.path == home.join("AppData/Local")
                    && root.kind == RootKind::Support)
        );
        assert!(
            windows
                .roots
                .iter()
                .any(|root| root.path == home.join("AppData/Local/CrashDumps")
                    && root.kind == RootKind::SystemData)
        );
    }

    #[test]
    fn matches_platform_catalogs() {
        let profile = PlatformProfile::standard(
            PlatformKind::Macos,
            &KnownDirs::for_test(PlatformKind::Macos, Path::new("/fake/home")),
        );
        assert!(profile.matches_ai("com.anthropic.Claude"));
        assert!(profile.matches_dev("org.swift.swiftpm"));
        assert!(profile.is_system_cache("com.apple.CloudKit"));
        assert!(!profile.is_system_cache("com.apple.Safari"));
        assert!(profile.is_leftover_candidate_name("com.acme.Gone"));
        assert!(!profile.is_leftover_candidate_name("AI_30_0"));

        let linux = PlatformProfile::standard(
            PlatformKind::Linux,
            &KnownDirs::for_test(PlatformKind::Linux, Path::new("/fake/home")),
        );
        assert!(linux.matches_ai("huggingface"));
        assert!(linux.is_system_cache("fontconfig"));
        assert!(!linux.is_leftover_candidate_name("spotify"));
        assert!(linux.is_leftover_candidate_name("org.example.Gone"));

        let windows = PlatformProfile::standard(
            PlatformKind::Windows,
            &KnownDirs::for_test(PlatformKind::Windows, Path::new("/fake/home")),
        );
        assert!(windows.is_support_skip("Packages"));
        assert!(windows.is_vendor_skip("Microsoft"));
        assert!(windows.is_leftover_candidate_name("Gone App"));
        assert!(windows.matches_dev("npm-cache"));
    }

    #[test]
    fn checks_path_prefixes() {
        assert!(path_is_under(Path::new("/a/b/c"), Path::new("/a/b")));
        assert!(!path_is_under(Path::new("/a/bc"), Path::new("/a/b")));
        assert!(path_is_under(Path::new("/a/b"), Path::new("/a/b")));
    }
}
