//! Managed developer and local-AI runtimes: discovery and reviewed cleanup.
//!
//! A probe reads model stores, container engines, Xcode, and package-manager
//! caches concurrently and skips any tool that is not installed. Each item it
//! reports is bound server-side to a typed [`RuntimeOp`]; a plan names items
//! by id only, so the interface never supplies a path, program, or argument.
//! File removals go through [`validate_path_for_cleanup`] against the item's
//! own store root and land in the Trash; tool-owned state is released through
//! the tool's own allowlisted command.

mod ai;
mod containers;
mod packages;
pub mod projects;
pub mod runner;
mod sizes;
mod xcode;

pub use sizes::{SIZE_TTL, SharedSizeCache, SizeCache, SizeMode, shared_size_cache};

use crate::cleanup::{
    CleanupCategory, CleanupPlan, CleanupPlanItem, CleanupResult, SafetyLevel,
    validate_path_for_cleanup,
};
use crate::cleanup_env::{KnownDirs, PlatformKind};
use crate::debloat::runner::CommandOutput;
use crate::error::{Error, Result};
use crate::paths::OsBytes;
use crate::settings::DeleteMode;
use runner::{SharedTimedRunner, system_timed_runner};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

pub(crate) const PROBE_TIMEOUT: Duration = Duration::from_secs(5);
pub(crate) const XCRUN_PROBE_TIMEOUT: Duration = Duration::from_secs(10);
const EXECUTE_TIMEOUT: Duration = Duration::from_secs(600);
const OLLAMA_RM_TIMEOUT: Duration = Duration::from_secs(30);
/// How long a reviewed plan stays executable.
pub const PLAN_TTL: Duration = Duration::from_secs(15 * 60);

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeKind {
    Ollama,
    LmStudio,
    HuggingFace,
    ComfyUi,
    LocalAi,
    Docker,
    Podman,
    OrbStack,
    Colima,
    Lima,
    RancherDesktop,
    Wsl2,
    Xcode,
    PackageManager,
}

impl RuntimeKind {
    fn category(self) -> CleanupCategory {
        match self {
            Self::Ollama | Self::LmStudio | Self::HuggingFace | Self::ComfyUi | Self::LocalAi => {
                CleanupCategory::AiTools
            }
            Self::Docker
            | Self::Podman
            | Self::OrbStack
            | Self::Colima
            | Self::Lima
            | Self::RancherDesktop
            | Self::Wsl2
            | Self::Xcode
            | Self::PackageManager => CleanupCategory::DeveloperArtifacts,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeStatus {
    Ready,
    DaemonStopped,
    TimedOut,
    Failed,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeItemKind {
    Model,
    Dataset,
    AiEngine,
    BuildCache,
    Images,
    DanglingImages,
    ImageItem,
    Containers,
    ContainerItem,
    Volumes,
    VolumeItem,
    VmDisk,
    UnavailableSimulators,
    SimulatorRuntime,
    SimulatorDevice,
    SimulatorCaches,
    XcodePreviews,
    DerivedData,
    DeviceSupport,
    Archives,
    XcodeCache,
    PackageCache,
    OrphanedBlobs,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimeItem {
    pub id: String,
    pub runtime: RuntimeKind,
    pub kind: RuntimeItemKind,
    /// Model reference, runtime version, or package-manager name.
    pub name: String,
    /// Quantization, model category, or format.
    pub detail: Option<String>,
    /// Bytes removing this item reclaims.
    pub bytes: u64,
    /// True while this item's size is still being measured.
    pub measuring: bool,
    /// Bytes this item references that another item also needs.
    pub shared_bytes: u64,
    pub count: Option<u64>,
    pub mtime: Option<i64>,
    pub safety: SafetyLevel,
    pub default_selected: bool,
    /// The command a cleanup runs, as an argument array led by the tool name.
    pub command: Option<Vec<String>>,
    pub path: Option<String>,
    pub requires_daemon: bool,
    pub in_use: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimeGroup {
    pub runtime: RuntimeKind,
    pub status: RuntimeStatus,
    pub location: Option<String>,
    pub total_bytes: u64,
    pub items: Vec<RuntimeItem>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub(crate) enum Tool {
    Ollama,
    Docker,
    Podman,
    Colima,
    Limactl,
    Orb,
    Xcrun,
    Pnpm,
    Uv,
    Conda,
    Mamba,
    Micromamba,
    Brew,
    Rustup,
    Go,
    PowerShell,
}

impl Tool {
    fn program(self) -> &'static str {
        match self {
            Self::Ollama => "ollama",
            Self::Docker => "docker",
            Self::Podman => "podman",
            Self::Colima => "colima",
            Self::Limactl => "limactl",
            Self::Orb => "orb",
            Self::Xcrun => "xcrun",
            Self::Pnpm => "pnpm",
            Self::Uv => "uv",
            Self::Conda => "conda",
            Self::Mamba => "mamba",
            Self::Micromamba => "micromamba",
            Self::Brew => "brew",
            Self::Rustup => "rustup",
            Self::Go => "go",
            Self::PowerShell => "powershell",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum PruneTarget {
    BuildCache,
    Images,
    DanglingImages,
    Containers,
    Volumes,
}

/// A command a cleanup may run. Argument arrays are fixed per variant; the
/// only variable parts are values the probe read and validated.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum CommandOp {
    EnginePrune {
        tool: Tool,
        target: PruneTarget,
        all_volumes: bool,
    },
    EngineRemoveImage {
        tool: Tool,
        id: String,
    },
    EngineRemoveContainer {
        tool: Tool,
        id: String,
    },
    EngineRemoveVolume {
        tool: Tool,
        name: String,
    },
    ColimaCompact,
    LimaCompact {
        instance: String,
    },
    WslOptimizeVhd {
        vhdx_path: String,
    },
    SimctlDeleteUnavailable,
    SimctlDeletePreviews,
    SimctlRuntimeDelete {
        identifier: String,
    },
    SimctlEraseDevice {
        udid: String,
    },
    SimctlDeleteDevice {
        udid: String,
    },
    PnpmStorePrune,
    UvCachePrune,
    BrewCleanup,
    RustupToolchainUninstall {
        toolchain: String,
    },
    CondaClean {
        program: PathBuf,
    },
}

impl CommandOp {
    fn tool(&self) -> Tool {
        match self {
            Self::EnginePrune { tool, .. }
            | Self::EngineRemoveImage { tool, .. }
            | Self::EngineRemoveContainer { tool, .. }
            | Self::EngineRemoveVolume { tool, .. } => *tool,
            Self::ColimaCompact => Tool::Colima,
            Self::LimaCompact { .. } => Tool::Limactl,
            Self::WslOptimizeVhd { .. } => Tool::PowerShell,
            Self::SimctlDeleteUnavailable
            | Self::SimctlDeletePreviews
            | Self::SimctlRuntimeDelete { .. }
            | Self::SimctlEraseDevice { .. }
            | Self::SimctlDeleteDevice { .. } => Tool::Xcrun,
            Self::PnpmStorePrune => Tool::Pnpm,
            Self::UvCachePrune => Tool::Uv,
            Self::BrewCleanup => Tool::Brew,
            Self::RustupToolchainUninstall { .. } => Tool::Rustup,
            Self::CondaClean { .. } => Tool::Conda,
        }
    }

    fn args(&self) -> Vec<String> {
        let parts: Vec<&str> = match self {
            Self::EnginePrune {
                tool,
                target,
                all_volumes,
            } => match (tool, target) {
                (_, PruneTarget::BuildCache) => vec!["builder", "prune", "-a", "-f"],
                (_, PruneTarget::Images) => vec!["image", "prune", "-a", "-f"],
                (_, PruneTarget::DanglingImages) => vec!["image", "prune", "-f"],
                (_, PruneTarget::Containers) => vec!["container", "prune", "-f"],
                (Tool::Docker, PruneTarget::Volumes) if *all_volumes => {
                    vec!["volume", "prune", "-a", "-f"]
                }
                (_, PruneTarget::Volumes) => vec!["volume", "prune", "-f"],
            },
            Self::EngineRemoveImage { id, .. } => {
                return vec!["image".to_owned(), "rm".to_owned(), id.clone()];
            }
            Self::EngineRemoveContainer { id, .. } => {
                return vec!["container".to_owned(), "rm".to_owned(), id.clone()];
            }
            Self::EngineRemoveVolume { name, .. } => {
                return vec!["volume".to_owned(), "rm".to_owned(), name.clone()];
            }
            Self::ColimaCompact => vec!["ssh", "--", "sudo", "fstrim", "-av"],
            Self::LimaCompact { instance } => {
                return vec![
                    "shell".to_owned(),
                    instance.clone(),
                    "--".to_owned(),
                    "sudo".to_owned(),
                    "fstrim".to_owned(),
                    "-av".to_owned(),
                ];
            }
            Self::WslOptimizeVhd { vhdx_path } => {
                let escaped = vhdx_path.replace('\'', "''");
                return vec![
                    "-NoProfile".to_owned(),
                    "-NonInteractive".to_owned(),
                    "-Command".to_owned(),
                    format!("Optimize-VHD -Path '{escaped}' -Mode Full"),
                ];
            }
            Self::SimctlDeleteUnavailable => vec!["simctl", "delete", "unavailable"],
            Self::SimctlDeletePreviews => vec!["simctl", "--set", "previews", "delete", "all"],
            Self::SimctlRuntimeDelete { identifier } => {
                return vec![
                    "simctl".to_owned(),
                    "runtime".to_owned(),
                    "delete".to_owned(),
                    identifier.clone(),
                ];
            }
            Self::SimctlEraseDevice { udid } => {
                return vec!["simctl".to_owned(), "erase".to_owned(), udid.clone()];
            }
            Self::SimctlDeleteDevice { udid } => {
                return vec!["simctl".to_owned(), "delete".to_owned(), udid.clone()];
            }
            Self::PnpmStorePrune => vec!["store", "prune"],
            Self::UvCachePrune => vec!["cache", "prune"],
            Self::BrewCleanup => vec!["cleanup", "--prune=all"],
            Self::RustupToolchainUninstall { toolchain } => {
                return vec![
                    "toolchain".to_owned(),
                    "uninstall".to_owned(),
                    toolchain.clone(),
                ];
            }
            Self::CondaClean { .. } => vec!["clean", "--all", "--yes"],
        };
        parts.into_iter().map(str::to_owned).collect()
    }

    fn preview(&self) -> Vec<String> {
        let head = match self {
            Self::CondaClean { program } => program
                .file_stem()
                .and_then(|stem| stem.to_str())
                .unwrap_or("conda")
                .to_owned(),
            _ => self.tool().program().to_owned(),
        };
        let mut preview = vec![head];
        preview.extend(self.args());
        preview
    }
}

/// The removal a runtime item is bound to.
#[derive(Clone, Debug)]
pub(crate) enum RuntimeOp {
    /// Trash paths that each sit strictly inside `root`.
    TrashPaths { root: PathBuf, paths: Vec<PathBuf> },
    /// Remove one Ollama model, through the CLI when it answers and otherwise
    /// by reference-counting manifests so shared blobs stay.
    OllamaRemove {
        models_dir: PathBuf,
        name: String,
        manifest: PathBuf,
    },
    /// Run a typed command, measuring `measure` before and after when the
    /// command does not report what it reclaimed.
    Command {
        op: CommandOp,
        measure: Option<PathBuf>,
        expected_bytes: u64,
    },
}

/// Binaries resolved once per environment. A tool that is absent is never
/// probed or run.
#[derive(Clone, Debug, Default)]
pub struct ToolPaths {
    paths: HashMap<Tool, PathBuf>,
}

impl ToolPaths {
    pub(crate) fn get(&self, tool: Tool) -> Option<&Path> {
        self.paths.get(&tool).map(PathBuf::as_path)
    }

    #[cfg(test)]
    pub(crate) fn with(mut self, tool: Tool, path: impl Into<PathBuf>) -> Self {
        self.paths.insert(tool, path.into());
        self
    }

    fn discover(platform: PlatformKind, home: Option<&Path>) -> Self {
        let mut directories: Vec<PathBuf> = std::env::var_os("PATH")
            .map(|path| std::env::split_paths(&path).collect())
            .unwrap_or_default();
        let home_join = |parts: &[&str]| {
            home.map(|home| {
                let mut path = home.to_path_buf();
                path.extend(parts);
                path
            })
        };
        match platform {
            PlatformKind::Macos => {
                directories.extend(
                    [
                        "/opt/homebrew/bin",
                        "/usr/local/bin",
                        "/usr/bin",
                        "/Applications/Docker.app/Contents/Resources/bin",
                        "/Applications/OrbStack.app/Contents/MacOS/xbin",
                        "/Applications/Ollama.app/Contents/Resources",
                        "/opt/podman/bin",
                    ]
                    .map(PathBuf::from),
                );
                directories.extend(
                    [
                        home_join(&[".orbstack", "bin"]),
                        home_join(&[".docker", "bin"]),
                        home_join(&[".local", "bin"]),
                        home_join(&[".cargo", "bin"]),
                        home_join(&["Library", "pnpm"]),
                    ]
                    .into_iter()
                    .flatten(),
                );
            }
            PlatformKind::Linux => {
                directories.extend(["/usr/local/bin", "/usr/bin", "/snap/bin"].map(PathBuf::from));
                directories.extend(
                    [
                        home_join(&[".local", "bin"]),
                        home_join(&[".cargo", "bin"]),
                        home_join(&[".local", "share", "pnpm"]),
                    ]
                    .into_iter()
                    .flatten(),
                );
            }
            PlatformKind::Windows => {
                if let Some(local) = std::env::var_os("LOCALAPPDATA").map(PathBuf::from) {
                    directories.push(local.join("Programs").join("Ollama"));
                    directories.push(local.join("pnpm"));
                }
                if let Some(files) = std::env::var_os("ProgramFiles").map(PathBuf::from) {
                    directories.push(
                        files
                            .join("Docker")
                            .join("Docker")
                            .join("resources")
                            .join("bin"),
                    );
                    directories.push(files.join("RedHat").join("Podman"));
                }
                directories.extend(
                    [home_join(&[".local", "bin"]), home_join(&[".cargo", "bin"])]
                        .into_iter()
                        .flatten(),
                );
            }
        }
        let mut paths = HashMap::new();
        for tool in [
            Tool::Ollama,
            Tool::Docker,
            Tool::Podman,
            Tool::Colima,
            Tool::Limactl,
            Tool::Orb,
            Tool::Xcrun,
            Tool::Pnpm,
            Tool::Uv,
            Tool::Conda,
            Tool::Mamba,
            Tool::Micromamba,
            Tool::Brew,
            Tool::Rustup,
            Tool::Go,
            Tool::PowerShell,
        ] {
            if tool == Tool::Xcrun && platform != PlatformKind::Macos {
                continue;
            }
            if tool == Tool::PowerShell && platform != PlatformKind::Windows {
                continue;
            }
            let file = if platform == PlatformKind::Windows {
                format!("{}.exe", tool.program())
            } else {
                tool.program().to_owned()
            };
            if let Some(found) = directories
                .iter()
                .map(|directory| directory.join(&file))
                .find(|candidate| is_executable(candidate))
            {
                paths.insert(tool, found);
            }
        }
        Self { paths }
    }
}

fn is_executable(path: &Path) -> bool {
    std::fs::metadata(path)
        .is_ok_and(|metadata| metadata.is_file() && has_execute_permission(&metadata))
}

#[cfg(unix)]
fn has_execute_permission(metadata: &std::fs::Metadata) -> bool {
    use std::os::unix::fs::PermissionsExt;
    metadata.permissions().mode() & 0o111 != 0
}

#[cfg(not(unix))]
fn has_execute_permission(_metadata: &std::fs::Metadata) -> bool {
    true
}

pub type Trasher = fn(&CleanupPlan) -> CleanupResult;

/// Where a probe looks. The host fills it from [`RuntimeEnvironment::discover`];
/// tests point every root at a fixture.
#[derive(Clone)]
pub struct RuntimeEnvironment {
    pub platform: PlatformKind,
    pub home: Option<PathBuf>,
    /// The platform cache directory (`~/Library/Caches`, `~/.cache`, or
    /// `%LOCALAPPDATA%`).
    pub cache_dir: Option<PathBuf>,
    pub data_local_dir: Option<PathBuf>,
    pub ollama_models: Option<PathBuf>,
    pub hf_hub: Option<PathBuf>,
    pub lmstudio_models: Vec<PathBuf>,
    pub comfyui_models: Vec<PathBuf>,
    pub cargo_home: Option<PathBuf>,
    pub conda_pkgs_dirs: Vec<PathBuf>,
    pub uv_cache_dir: Option<PathBuf>,
    pub(crate) tools: ToolPaths,
    pub runner: SharedTimedRunner,
    pub trasher: Trasher,
    pub xcode_running: bool,
    pub simulator_running: bool,
    sizes: Option<SharedSizeCache>,
    size_mode: SizeMode,
}

impl RuntimeEnvironment {
    pub fn discover() -> Self {
        let known = KnownDirs::discover();
        let platform = PlatformKind::current();
        let home = known.home.clone();
        let env_path = |name: &str| {
            std::env::var_os(name)
                .filter(|value| !value.is_empty())
                .map(PathBuf::from)
        };
        let ollama_models = env_path("OLLAMA_MODELS").or_else(|| {
            let user_dir = home
                .as_ref()
                .map(|home| home.join(".ollama").join("models"));
            if platform == PlatformKind::Linux && user_dir.as_ref().is_none_or(|dir| !dir.is_dir())
            {
                let system_dir = PathBuf::from("/usr/share/ollama/.ollama/models");
                if system_dir.is_dir() {
                    return Some(system_dir);
                }
            }
            user_dir
        });
        let xdg_cache = env_path("XDG_CACHE_HOME").or_else(|| {
            if platform == PlatformKind::Linux {
                known.cache.clone()
            } else {
                None
            }
        });
        let hf_hub = env_path("HF_HUB_CACHE")
            .or_else(|| env_path("HUGGINGFACE_HUB_CACHE"))
            .or_else(|| env_path("HF_HOME").map(|home| home.join("hub")))
            .or_else(|| {
                xdg_cache
                    .as_ref()
                    .map(|cache| cache.join("huggingface").join("hub"))
            })
            .or_else(|| {
                home.as_ref()
                    .map(|home| home.join(".cache").join("huggingface").join("hub"))
            });
        let mut lmstudio_models = Vec::new();
        let mut comfyui_models = Vec::new();
        if let Some(home) = home.as_deref() {
            lmstudio_models.extend(ai::lmstudio_custom_dirs(home));
            lmstudio_models.push(home.join(".lmstudio").join("models"));
            lmstudio_models.push(home.join(".cache").join("lm-studio").join("models"));
        }
        comfyui_models.extend(ai::comfyui_model_dirs(
            home.as_deref(),
            known.config.as_deref(),
            &comfyui_search_roots(platform, home.as_deref()),
        ));
        let cargo_home =
            env_path("CARGO_HOME").or_else(|| home.as_ref().map(|home| home.join(".cargo")));
        let conda_pkgs_dirs: Vec<PathBuf> = std::env::var_os("CONDA_PKGS_DIRS")
            .map(|value| {
                std::env::split_paths(&value)
                    .filter(|path| !path.as_os_str().is_empty())
                    .collect()
            })
            .unwrap_or_default();
        let uv_cache_dir = env_path("UV_CACHE_DIR");
        let tools = ToolPaths::discover(platform, home.as_deref());
        let (xcode_running, simulator_running) = detect_active_xcode_processes(platform);
        Self {
            platform,
            home,
            cache_dir: known.cache,
            data_local_dir: known.data_local,
            ollama_models,
            hf_hub,
            lmstudio_models: dedupe(lmstudio_models),
            comfyui_models: dedupe(comfyui_models),
            cargo_home,
            conda_pkgs_dirs,
            uv_cache_dir,
            tools,
            runner: system_timed_runner(),
            trasher: crate::cleanup::trash_paths,
            xcode_running,
            simulator_running,
            sizes: None,
            size_mode: SizeMode::Refresh,
        }
    }

    /// Read and record sizes through a shared cache. `Cached` answers from it
    /// without touching the disk; `Measure` walks only paths it has no fresh
    /// size for; `Refresh` walks every path.
    pub fn with_sizes(mut self, sizes: SharedSizeCache, mode: SizeMode) -> Self {
        self.sizes = Some(sizes);
        self.size_mode = mode;
        self
    }

    #[cfg(test)]
    pub(crate) fn for_test(platform: PlatformKind, home: &Path, runner: SharedTimedRunner) -> Self {
        Self {
            platform,
            home: Some(home.to_path_buf()),
            cache_dir: Some(match platform {
                PlatformKind::Macos => home.join("Library").join("Caches"),
                PlatformKind::Linux => home.join(".cache"),
                PlatformKind::Windows => home.join("AppData").join("Local"),
            }),
            data_local_dir: Some(match platform {
                PlatformKind::Macos => home.join("Library").join("Application Support"),
                PlatformKind::Linux => home.join(".local").join("share"),
                PlatformKind::Windows => home.join("AppData").join("Local"),
            }),
            ollama_models: Some(home.join(".ollama").join("models")),
            hf_hub: Some(home.join(".cache").join("huggingface").join("hub")),
            lmstudio_models: vec![home.join(".lmstudio").join("models")],
            comfyui_models: vec![home.join("ComfyUI").join("models")],
            cargo_home: Some(home.join(".cargo")),
            conda_pkgs_dirs: Vec::new(),
            uv_cache_dir: None,
            tools: ToolPaths::default(),
            runner,
            trasher: crate::cleanup::delete_paths_permanently,
            xcode_running: false,
            simulator_running: false,
            sizes: None,
            size_mode: SizeMode::Refresh,
        }
    }

    pub(crate) fn run(
        &self,
        tool: Tool,
        args: &[&str],
        timeout: Duration,
    ) -> Option<Result<CommandOutput>> {
        let program = self.tools.get(tool)?;
        let args: Vec<String> = args.iter().map(|arg| (*arg).to_owned()).collect();
        Some(self.runner.run(program, &args, timeout))
    }

    /// The size of every path, or `None` for those the mode leaves unmeasured.
    pub(crate) fn measure_many(&self, paths: &[PathBuf]) -> Vec<Option<u64>> {
        if self.size_mode == SizeMode::Cached {
            let sizes = self.sizes.as_ref();
            return paths.iter().map(|path| cached_size(sizes, path)).collect();
        }
        let mut measured: Vec<Option<u64>> = match (&self.sizes, self.size_mode) {
            (sizes @ Some(_), SizeMode::Measure) => paths
                .iter()
                .map(|path| cached_size(sizes.as_ref(), path))
                .collect(),
            _ => vec![None; paths.len()],
        };
        let pending: Vec<usize> = (0..paths.len())
            .filter(|index| measured[*index].is_none())
            .collect();
        let walked: Vec<PathBuf> = pending.iter().map(|index| paths[*index].clone()).collect();
        let stamps: Vec<Option<i64>> = walked
            .iter()
            .map(|path| SizeCache::mtime_stamp(path))
            .collect();
        let walked_sizes =
            crate::tree_size::tree_sizes(&walked, crate::tree_size::SizeMetric::Allocated);
        for (index, size) in pending.into_iter().zip(&walked_sizes) {
            measured[index] = Some(*size);
        }
        if let Some(sizes) = self.sizes.as_ref()
            && let Ok(mut sizes) = sizes.lock()
        {
            for ((path, stamp), size) in walked.iter().zip(stamps).zip(walked_sizes) {
                sizes.insert(path, stamp, size);
            }
        }
        measured
    }
}

/// At most this many threads walk directories at once: each walk is bound by
/// the kernel, so more threads only contend for the same directory locks.
const SIZER_WORKERS: usize = 8;

/// Apply `work` to every item on a fixed pool of threads, keeping the order of
/// `items` in the result. Items a panicking worker held are `R::default()`.
pub(crate) fn map_bounded<T: Sync, R: Send + Default>(
    items: &[T],
    work: impl Fn(&T) -> R + Sync,
) -> Vec<R> {
    let workers = std::thread::available_parallelism()
        .map_or(4, std::num::NonZeroUsize::get)
        .min(SIZER_WORKERS)
        .min(items.len());
    if workers <= 1 {
        return items.iter().map(&work).collect();
    }
    let next = std::sync::atomic::AtomicUsize::new(0);
    let mut results: Vec<R> = Vec::with_capacity(items.len());
    results.resize_with(items.len(), R::default);
    let finished: Vec<Vec<(usize, R)>> = std::thread::scope(|scope| {
        let handles: Vec<_> = (0..workers)
            .map(|_| {
                scope.spawn(|| {
                    let mut done = Vec::new();
                    loop {
                        let index = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                        let Some(item) = items.get(index) else {
                            break;
                        };
                        done.push((index, work(item)));
                    }
                    done
                })
            })
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap_or_default())
            .collect()
    });
    for (index, value) in finished.into_iter().flatten() {
        results[index] = value;
    }
    results
}

fn cached_size(sizes: Option<&SharedSizeCache>, path: &Path) -> Option<u64> {
    sizes.and_then(|sizes| sizes.lock().ok().and_then(|sizes| sizes.get(path)))
}

fn comfyui_search_roots(platform: PlatformKind, home: Option<&Path>) -> Vec<PathBuf> {
    let mut roots = Vec::new();
    if let Some(home) = home {
        for folder in ["", "Desktop", "Downloads", "Documents"] {
            roots.push(if folder.is_empty() {
                home.to_path_buf()
            } else {
                home.join(folder)
            });
        }
    }
    #[cfg(windows)]
    if platform == PlatformKind::Windows {
        roots.extend(ai::fixed_drive_roots());
    }
    #[cfg(not(windows))]
    let _ = platform;
    roots
}

fn dedupe(paths: Vec<PathBuf>) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    paths
        .into_iter()
        .filter(|path| seen.insert(crate::paths::path_key(path)))
        .collect()
}

/// One family's findings: the groups it reports and the operation bound to
/// each item id.
#[derive(Default)]
pub(crate) struct ProbeOutput {
    pub groups: Vec<RuntimeGroup>,
    pub ops: Vec<(String, RuntimeOp)>,
}

impl ProbeOutput {
    pub(crate) fn push_group(&mut self, mut group: RuntimeGroup, ops: Vec<(String, RuntimeOp)>) {
        if group.total_bytes == 0 {
            group.total_bytes = group
                .items
                .iter()
                .fold(0u64, |total, item| total.saturating_add(item.bytes));
        }
        self.groups.push(group);
        self.ops.extend(ops);
    }
}

/// Everything one probe found. The operations stay on the backend; only the
/// groups are sent to the UI.
#[derive(Clone, Default)]
pub struct RuntimeProbe {
    pub groups: Vec<RuntimeGroup>,
    ops: HashMap<String, RuntimeOp>,
}

impl RuntimeProbe {
    pub fn item(&self, id: &str) -> Option<&RuntimeItem> {
        self.groups
            .iter()
            .flat_map(|group| group.items.iter())
            .find(|item| item.id == id)
    }

    /// True when every item's size has been measured.
    pub fn is_sized(&self) -> bool {
        self.groups
            .iter()
            .flat_map(|group| group.items.iter())
            .all(|item| !item.measuring)
    }

    /// True when the named items' sizes are measured.
    pub fn is_sized_for(&self, ids: &[String]) -> bool {
        ids.iter()
            .all(|id| self.item(id).is_some_and(|item| !item.measuring))
    }
}

/// Probe every runtime family concurrently.
pub fn probe(environment: &RuntimeEnvironment) -> RuntimeProbe {
    type Probe = fn(&RuntimeEnvironment) -> ProbeOutput;
    let probes: [Probe; 10] = [
        ai::probe_ollama,
        ai::probe_lmstudio,
        ai::probe_huggingface,
        ai::probe_comfyui,
        ai::probe_local_ai_ecosystem,
        containers::probe_docker,
        containers::probe_podman,
        containers::probe_container_vms,
        xcode::probe_xcode,
        packages::probe_packages,
    ];
    let outputs: Vec<ProbeOutput> = std::thread::scope(|scope| {
        let handles: Vec<_> = probes
            .iter()
            .map(|probe| scope.spawn(move || probe(environment)))
            .collect();
        handles
            .into_iter()
            .map(|handle| handle.join().unwrap_or_default())
            .collect()
    });
    let mut result = RuntimeProbe::default();
    for output in outputs {
        result.groups.extend(output.groups);
        result.ops.extend(output.ops);
    }
    result
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimePlanStep {
    pub id: String,
    pub runtime: RuntimeKind,
    pub kind: RuntimeItemKind,
    pub name: String,
    pub bytes: u64,
    pub safety: SafetyLevel,
    /// The command this step runs, led by the tool name.
    pub command: Option<Vec<String>>,
    /// The paths this step moves to the Trash.
    pub paths: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimePlan {
    pub token: String,
    pub steps: Vec<RuntimePlanStep>,
    pub total_bytes: u64,
    pub warnings: Vec<String>,
    #[serde(skip)]
    ops: Vec<RuntimeOp>,
    #[serde(skip)]
    created: Option<Instant>,
}

/// Bind the selected item ids to their operations. Unknown ids are refused
/// rather than skipped, so a stale selection never shrinks silently.
pub fn plan(
    environment: &RuntimeEnvironment,
    probe: &RuntimeProbe,
    ids: &[String],
) -> Result<RuntimePlan> {
    if ids.is_empty() {
        return Err(Error::safety("nothing is selected"));
    }
    let mut seen = HashSet::new();
    let mut steps = Vec::new();
    let mut ops = Vec::new();
    let mut warnings = Vec::new();
    for id in ids {
        if !seen.insert(id.as_str()) {
            continue;
        }
        let item = probe
            .item(id)
            .ok_or_else(|| Error::safety(format!("{id} is not a detected runtime item")))?;
        let op = probe
            .ops
            .get(id)
            .ok_or_else(|| Error::safety(format!("{id} has no cleanup action")))?;
        let (command, paths) = match op {
            RuntimeOp::TrashPaths { paths, .. } => (None, paths.iter().map(display).collect()),
            RuntimeOp::OllamaRemove {
                models_dir,
                name,
                manifest,
            } => {
                if environment.tools.get(Tool::Ollama).is_some() {
                    (
                        Some(vec!["ollama".to_owned(), "rm".to_owned(), name.clone()]),
                        Vec::new(),
                    )
                } else {
                    (
                        None,
                        ai::ollama_offline_paths(models_dir, name, manifest)
                            .into_iter()
                            .map(display)
                            .collect(),
                    )
                }
            }
            RuntimeOp::Command { op, .. } => (Some(op.preview()), Vec::new()),
        };
        if item.safety == SafetyLevel::Risky {
            warnings.push(format!("{} holds data that cannot be rebuilt.", item.name));
        }
        if item.shared_bytes > 0 {
            warnings.push(format!(
                "{} shares layers with other models; shared layers stay.",
                item.name
            ));
        }
        if item.in_use {
            warnings.push(format!(
                "{} is currently in use; close or unload it before cleaning.",
                item.name
            ));
        }
        steps.push(RuntimePlanStep {
            id: item.id.clone(),
            runtime: item.runtime,
            kind: item.kind,
            name: item.name.clone(),
            bytes: item.bytes,
            safety: item.safety,
            command,
            paths,
        });
        ops.push(op.clone());
    }
    let total_bytes = steps
        .iter()
        .fold(0u64, |total, step| total.saturating_add(step.bytes));
    Ok(RuntimePlan {
        token: uuid::Uuid::now_v7().to_string(),
        steps,
        total_bytes,
        warnings,
        ops,
        created: Some(Instant::now()),
    })
}

impl RuntimePlan {
    /// The store roots this cleanup can change, so their recorded sizes are
    /// dropped afterwards.
    pub fn measured_roots(&self) -> Vec<PathBuf> {
        let mut roots = Vec::new();
        for op in &self.ops {
            match op {
                RuntimeOp::TrashPaths { paths, .. } => roots.extend(paths.iter().cloned()),
                RuntimeOp::OllamaRemove { models_dir, .. } => roots.push(models_dir.clone()),
                RuntimeOp::Command { measure, .. } => roots.extend(measure.clone()),
            }
        }
        roots
    }

    pub fn is_expired(&self) -> bool {
        self.created
            .is_none_or(|created| created.elapsed() > PLAN_TTL)
    }

    #[cfg(test)]
    pub(crate) fn expire(&mut self) {
        self.created = None;
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeStepPhase {
    Started,
    Finished,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimeProgress {
    pub token: String,
    pub index: usize,
    pub total: usize,
    pub id: String,
    pub phase: RuntimeStepPhase,
    pub ok: Option<bool>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimeStepResult {
    pub id: String,
    pub ok: bool,
    pub bytes: u64,
    pub trashed: bool,
    pub message: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuntimeExecuteResult {
    pub token: String,
    pub steps: Vec<RuntimeStepResult>,
    pub bytes: u64,
    pub trashed_bytes: u64,
    pub removed: usize,
    pub failed: usize,
    pub finished_at: String,
}

/// Run a reviewed plan step by step, reporting progress and appending the
/// outcome to `cleanup/journal.jsonl`.
pub fn execute(
    environment: &RuntimeEnvironment,
    plan: &RuntimePlan,
    data_dir: &Path,
    on_progress: &mut dyn FnMut(RuntimeProgress),
) -> Result<RuntimeExecuteResult> {
    execute_with_mode(
        environment,
        plan,
        DeleteMode::Trash,
        true,
        data_dir,
        on_progress,
    )
}

pub fn execute_with_mode(
    environment: &RuntimeEnvironment,
    plan: &RuntimePlan,
    mode: DeleteMode,
    confirmed: bool,
    data_dir: &Path,
    on_progress: &mut dyn FnMut(RuntimeProgress),
) -> Result<RuntimeExecuteResult> {
    if plan.is_expired() {
        return Err(Error::safety(
            "the runtime cleanup plan expired; review again",
        ));
    }
    if mode == DeleteMode::Permanent && !confirmed {
        return Err(Error::safety("permanent deletion was not confirmed"));
    }
    let total = plan.steps.len();
    let mut results = Vec::with_capacity(total);
    let mut index = 0;
    while index < total {
        if matches!(plan.ops[index], RuntimeOp::TrashPaths { .. }) {
            let mut end = index + 1;
            while end < total && matches!(plan.ops[end], RuntimeOp::TrashPaths { .. }) {
                end += 1;
            }
            if end - index > 1 {
                let batch_results = run_trash_paths_batch(
                    environment,
                    plan,
                    index..end,
                    mode,
                    confirmed,
                    data_dir,
                    on_progress,
                );
                results.extend(batch_results);
                index = end;
                continue;
            }
        }
        let step = &plan.steps[index];
        let op = &plan.ops[index];
        on_progress(RuntimeProgress {
            token: plan.token.clone(),
            index,
            total,
            id: step.id.clone(),
            phase: RuntimeStepPhase::Started,
            ok: None,
        });
        let outcome = run_op(
            environment,
            step,
            op,
            &plan.token,
            mode,
            confirmed,
            data_dir,
        );
        let result = match outcome {
            Ok(result) => result,
            Err(err) => RuntimeStepResult {
                id: step.id.clone(),
                ok: false,
                bytes: 0,
                trashed: false,
                message: Some(err.to_string()),
                output: None,
            },
        };
        on_progress(RuntimeProgress {
            token: plan.token.clone(),
            index,
            total,
            id: step.id.clone(),
            phase: RuntimeStepPhase::Finished,
            ok: Some(result.ok),
        });
        results.push(result);
        index += 1;
    }
    let result = RuntimeExecuteResult {
        token: plan.token.clone(),
        bytes: results
            .iter()
            .fold(0u64, |total, step| total.saturating_add(step.bytes)),
        trashed_bytes: results
            .iter()
            .filter(|step| step.trashed)
            .fold(0u64, |total, step| total.saturating_add(step.bytes)),
        removed: results.iter().filter(|step| step.ok).count(),
        failed: results.iter().filter(|step| !step.ok).count(),
        steps: results,
        finished_at: crate::now_rfc3339(),
    };
    if let Err(err) = append_journal(data_dir, plan, &result) {
        tracing::warn!(?err, "cannot write runtime cleanup journal entry");
    }
    Ok(result)
}

fn run_trash_paths_batch(
    environment: &RuntimeEnvironment,
    plan: &RuntimePlan,
    range: std::ops::Range<usize>,
    mode: DeleteMode,
    confirmed: bool,
    data_dir: &Path,
    on_progress: &mut dyn FnMut(RuntimeProgress),
) -> Vec<RuntimeStepResult> {
    let total = plan.steps.len();
    let mut combined_items: Vec<CleanupPlanItem> = Vec::new();
    let mut step_slices: Vec<(usize, std::result::Result<std::ops::Range<usize>, String>)> =
        Vec::with_capacity(range.len());

    for index in range {
        let step = &plan.steps[index];
        on_progress(RuntimeProgress {
            token: plan.token.clone(),
            index,
            total,
            id: step.id.clone(),
            phase: RuntimeStepPhase::Started,
            ok: None,
        });
        let RuntimeOp::TrashPaths { root, paths } = &plan.ops[index] else {
            continue;
        };
        if mode == DeleteMode::Permanent && !confirmed {
            step_slices.push((
                index,
                Err("permanent deletion was not confirmed".to_owned()),
            ));
            continue;
        }
        let start = combined_items.len();
        let validated = (|| -> Result<()> {
            let root = crate::paths::canonicalize(root)?;
            let roots = [root];
            for path in paths {
                validate_path_for_cleanup(path, &roots, data_dir)?;
                let metadata = std::fs::symlink_metadata(path)?;
                combined_items.push(CleanupPlanItem {
                    node_id: 0,
                    path: display(path),
                    path_b64: encode_path(path),
                    resolved_b64: String::new(),
                    category: step.runtime.category(),
                    safety: SafetyLevel::Review,
                    allocated: tree_allocated(path),
                    is_dir: metadata.is_dir(),
                });
            }
            Ok(())
        })();
        match validated {
            Ok(()) => step_slices.push((index, Ok(start..combined_items.len()))),
            Err(err) => {
                combined_items.truncate(start);
                step_slices.push((index, Err(err.to_string())));
            }
        }
    }

    let failure_by_path: std::collections::HashMap<String, String> = if combined_items.is_empty() {
        std::collections::HashMap::new()
    } else {
        let total_allocated = combined_items
            .iter()
            .fold(0u64, |sum, item| sum.saturating_add(item.allocated));
        let cleanup_plan = CleanupPlan {
            token: plan.token.clone(),
            scan_id: String::new(),
            items: combined_items.clone(),
            total_allocated,
            warnings: Vec::new(),
            blocked: Vec::new(),
        };
        let batch_result = match mode {
            DeleteMode::Trash => (environment.trasher)(&cleanup_plan),
            DeleteMode::Permanent => crate::cleanup::delete_paths_permanently(&cleanup_plan),
        };
        batch_result
            .errors
            .into_iter()
            .map(|failure| (failure.path, failure.message))
            .collect()
    };

    let trashed = mode == DeleteMode::Trash;
    let mut results = Vec::with_capacity(step_slices.len());
    for (index, outcome) in step_slices {
        let step = &plan.steps[index];
        let result = match outcome {
            Err(message) => RuntimeStepResult {
                id: step.id.clone(),
                ok: false,
                bytes: 0,
                trashed: false,
                message: Some(message),
                output: None,
            },
            Ok(slice) => {
                let mut removed = 0usize;
                let mut failed = 0usize;
                let mut bytes = 0u64;
                let mut first_error: Option<String> = None;
                for item in &combined_items[slice] {
                    if let Some(msg) = failure_by_path.get(&item.path) {
                        failed += 1;
                        if first_error.is_none() {
                            first_error = Some(format!("{}: {msg}", item.path));
                        }
                    } else {
                        removed += 1;
                        bytes = bytes.saturating_add(item.allocated);
                    }
                }
                RuntimeStepResult {
                    id: step.id.clone(),
                    ok: failed == 0 && removed > 0,
                    bytes,
                    trashed,
                    message: first_error,
                    output: None,
                }
            }
        };
        on_progress(RuntimeProgress {
            token: plan.token.clone(),
            index,
            total,
            id: step.id.clone(),
            phase: RuntimeStepPhase::Finished,
            ok: Some(result.ok),
        });
        results.push(result);
    }
    results
}

fn run_op(
    environment: &RuntimeEnvironment,
    step: &RuntimePlanStep,
    op: &RuntimeOp,
    token: &str,
    mode: DeleteMode,
    confirmed: bool,
    data_dir: &Path,
) -> Result<RuntimeStepResult> {
    match op {
        RuntimeOp::TrashPaths { root, paths } => {
            let result = remove_validated(
                environment,
                step.runtime,
                root,
                paths,
                token,
                mode,
                confirmed,
                data_dir,
            )?;
            Ok(step_from_cleanup(step, &result, mode == DeleteMode::Trash))
        }
        RuntimeOp::OllamaRemove {
            models_dir,
            name,
            manifest,
        } => ai::remove_ollama_model(
            environment,
            step,
            models_dir,
            name,
            manifest,
            token,
            mode,
            confirmed,
            data_dir,
        ),
        RuntimeOp::Command {
            op,
            measure,
            expected_bytes,
        } => run_command_op(environment, step, op, measure.as_deref(), *expected_bytes),
    }
}

pub(crate) fn step_from_cleanup(
    step: &RuntimePlanStep,
    result: &CleanupResult,
    trashed: bool,
) -> RuntimeStepResult {
    RuntimeStepResult {
        id: step.id.clone(),
        ok: result.failed == 0 && result.removed > 0,
        bytes: result.bytes,
        trashed,
        message: result
            .errors
            .first()
            .map(|failure| format!("{}: {}", failure.path, failure.message)),
        output: None,
    }
}

/// Validate every path against its store root, measure it, and move it to the
/// Trash or delete it permanently when confirmed.
#[allow(clippy::too_many_arguments)]
pub(crate) fn remove_validated(
    environment: &RuntimeEnvironment,
    runtime: RuntimeKind,
    root: &Path,
    paths: &[PathBuf],
    token: &str,
    mode: DeleteMode,
    confirmed: bool,
    data_dir: &Path,
) -> Result<CleanupResult> {
    if mode == DeleteMode::Permanent && !confirmed {
        return Err(Error::safety("permanent deletion was not confirmed"));
    }
    let root = crate::paths::canonicalize(root)?;
    let roots = [root];
    let mut items = Vec::with_capacity(paths.len());
    for path in paths {
        validate_path_for_cleanup(path, &roots, data_dir)?;
        let metadata = std::fs::symlink_metadata(path)?;
        items.push(CleanupPlanItem {
            node_id: 0,
            path: display(path),
            path_b64: encode_path(path),
            resolved_b64: String::new(),
            category: runtime.category(),
            safety: SafetyLevel::Review,
            allocated: tree_allocated(path),
            is_dir: metadata.is_dir(),
        });
    }
    let total_allocated = items
        .iter()
        .fold(0u64, |total, item| total.saturating_add(item.allocated));
    let plan = CleanupPlan {
        token: token.to_owned(),
        scan_id: String::new(),
        items,
        total_allocated,
        warnings: Vec::new(),
        blocked: Vec::new(),
    };
    match mode {
        DeleteMode::Trash => Ok((environment.trasher)(&plan)),
        DeleteMode::Permanent => Ok(crate::cleanup::delete_paths_permanently(&plan)),
    }
}

#[allow(dead_code)]
pub(crate) fn trash_validated(
    environment: &RuntimeEnvironment,
    runtime: RuntimeKind,
    root: &Path,
    paths: &[PathBuf],
    token: &str,
    data_dir: &Path,
) -> Result<CleanupResult> {
    remove_validated(
        environment,
        runtime,
        root,
        paths,
        token,
        DeleteMode::Trash,
        true,
        data_dir,
    )
}

fn run_command_op(
    environment: &RuntimeEnvironment,
    step: &RuntimePlanStep,
    op: &CommandOp,
    measure: Option<&Path>,
    expected_bytes: u64,
) -> Result<RuntimeStepResult> {
    let program = match op {
        CommandOp::CondaClean { program } => program.clone(),
        _ => environment
            .tools
            .get(op.tool())
            .map(Path::to_path_buf)
            .ok_or_else(|| Error::NotFound(format!("{} is not installed", op.tool().program())))?,
    };
    let before = match (measure, expected_bytes) {
        (Some(path), 0) => Some(tree_allocated(path)),
        (Some(_), expected) => Some(expected),
        (None, _) => None,
    };
    let output = environment
        .runner
        .run(&program, &op.args(), EXECUTE_TIMEOUT)?;
    let combined = output.combined();
    let step_output = (!combined.is_empty()).then_some(combined);
    if !output.success {
        return Ok(RuntimeStepResult {
            id: step.id.clone(),
            ok: false,
            bytes: 0,
            trashed: false,
            message: step_output.clone(),
            output: step_output,
        });
    }
    let bytes = match (op, before) {
        (CommandOp::EnginePrune { .. }, _) => {
            containers::parse_reclaimed(&output.stdout).unwrap_or(expected_bytes)
        }
        (_, Some(before)) => {
            let after = measure.map(tree_allocated).unwrap_or(0);
            before.saturating_sub(after)
        }
        (_, None) => expected_bytes,
    };
    Ok(RuntimeStepResult {
        id: step.id.clone(),
        ok: true,
        bytes,
        trashed: false,
        message: None,
        output: step_output,
    })
}

fn detect_active_xcode_processes(platform: PlatformKind) -> (bool, bool) {
    if platform != PlatformKind::Macos {
        return (false, false);
    }
    let running = crate::apps::RunningApps::discover();
    let xcode = running.is_running("/Applications/Xcode.app");
    let simulator =
        running.is_running("/Applications/Xcode.app/Contents/Developer/Applications/Simulator.app");
    (xcode, simulator)
}

/// Append one journal session per delete mode so Trash-mode bytes never read
/// as reclaimed space.
fn append_journal(
    data_root: &Path,
    plan: &RuntimePlan,
    result: &RuntimeExecuteResult,
) -> Result<()> {
    use std::io::Write;
    let directory = data_root.join("cleanup");
    std::fs::create_dir_all(&directory)?;
    let path = directory.join("journal.jsonl");
    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(path)?;
    for trashed in [true, false] {
        let pairs: Vec<(&RuntimePlanStep, &RuntimeStepResult)> = plan
            .steps
            .iter()
            .zip(&result.steps)
            .filter(|(_, outcome)| outcome.trashed == trashed)
            .collect();
        if pairs.is_empty() {
            continue;
        }
        let items: Vec<serde_json::Value> = pairs
            .iter()
            .map(|(step, outcome)| {
                serde_json::json!({
                    "path": step.paths.first().cloned().unwrap_or_else(|| step.command.as_ref().map(|command| command.join(" ")).unwrap_or_default()),
                    "category": step.runtime.category(),
                    "allocated": outcome.bytes,
                })
            })
            .collect();
        let errors: Vec<serde_json::Value> = pairs
            .iter()
            .filter_map(|(step, outcome)| {
                outcome
                    .message
                    .as_ref()
                    .filter(|_| !outcome.ok)
                    .map(|message| serde_json::json!({ "path": step.name, "message": message }))
            })
            .collect();
        let entry = serde_json::json!({
            "at": crate::now_rfc3339(),
            "scan_id": "",
            "token": plan.token,
            "items": items,
            "mode": if trashed { "trash" } else { "permanent" },
            "category": "runtime_cleanup",
            "removed": pairs.iter().filter(|(_, outcome)| outcome.ok).count(),
            "failed": pairs.iter().filter(|(_, outcome)| !outcome.ok).count(),
            "bytes": pairs.iter().fold(0u64, |total, (_, outcome)| total.saturating_add(outcome.bytes)),
            "errors": errors,
        });
        writeln!(file, "{entry}")?;
    }
    Ok(())
}

pub(crate) fn display(path: impl AsRef<Path>) -> String {
    path.as_ref().to_string_lossy().into_owned()
}

fn encode_path(path: &Path) -> String {
    use base64::Engine;
    base64::engine::general_purpose::STANDARD.encode(OsBytes::from_path(path).0)
}

pub(crate) fn mtime_secs(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let secs = modified
        .duration_since(std::time::UNIX_EPOCH)
        .ok()?
        .as_secs();
    i64::try_from(secs).ok()
}

pub(crate) fn child_dirs(directory: &Path) -> Vec<PathBuf> {
    let Ok(reader) = std::fs::read_dir(directory) else {
        return Vec::new();
    };
    let mut dirs: Vec<PathBuf> = reader
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_dir()))
        .map(|entry| entry.path())
        .collect();
    dirs.sort();
    dirs
}

pub(crate) fn file_name(path: &Path) -> String {
    path.file_name()
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod test_support {
    use std::path::{Path, PathBuf};

    pub struct TempDir {
        path: PathBuf,
    }

    impl TempDir {
        pub fn new(label: &str) -> Self {
            let path = std::env::temp_dir().join(format!(
                "dustbunny-runtimes-{label}-{}",
                uuid::Uuid::now_v7()
            ));
            std::fs::create_dir_all(&path).expect("create temp dir");
            let path = std::fs::canonicalize(&path).expect("canonical temp dir");
            Self { path }
        }

        pub fn path(&self) -> &Path {
            &self.path
        }
    }

    impl Drop for TempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    pub fn write_file(path: &Path, bytes: usize) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(path, vec![7u8; bytes]).expect("write fixture file");
    }

    pub fn write_text(path: &Path, text: &str) {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent).expect("create parent");
        }
        std::fs::write(path, text).expect("write fixture text");
    }
}

#[cfg(test)]
mod tests {
    use super::runner::ScriptedRunner;
    use super::test_support::*;
    use super::*;

    fn environment(home: &Path) -> RuntimeEnvironment {
        RuntimeEnvironment::for_test(PlatformKind::Macos, home, ScriptedRunner::new(Vec::new()))
    }

    #[test]
    fn plan_refuses_unknown_ids() {
        let dir = TempDir::new("unknown");
        let env = environment(dir.path());
        let probe = probe(&env);
        let err = plan(&env, &probe, &["ollama:../../etc".to_owned()]).expect_err("unknown id");
        assert_eq!(err.kind().code(), "safety_refused");
        let err = plan(&env, &probe, &[]).expect_err("empty selection");
        assert_eq!(err.kind().code(), "safety_refused");
    }

    #[test]
    fn execute_refuses_an_expired_plan() {
        let dir = TempDir::new("expired");
        let cache = dir.path().join(".npm").join("_cacache");
        write_file(&cache.join("index").join("a"), 4096);
        let env = environment(dir.path());
        let probe = probe(&env);
        let mut plan = plan(&env, &probe, &["pkg:npm".to_owned()]).expect("plan");
        plan.expire();
        let data = dir.path().join("data");
        let err = execute(&env, &plan, &data, &mut |_| {}).expect_err("expired");
        assert_eq!(err.kind().code(), "safety_refused");
        assert!(cache.exists());
    }

    #[test]
    fn execute_trashes_a_cache_and_journals_it() {
        let dir = TempDir::new("journal");
        let cache = dir.path().join(".npm").join("_cacache");
        write_file(&cache.join("content").join("blob"), 8192);
        let env = environment(dir.path());
        let probe = probe(&env);
        let plan = plan(&env, &probe, &["pkg:npm".to_owned()]).expect("plan");
        let data = dir.path().join("data");
        let mut events = Vec::new();
        let result =
            execute(&env, &plan, &data, &mut |event| events.push(event.phase)).expect("execute");
        assert_eq!(result.removed, 1);
        assert!(result.bytes >= 8192);
        assert!(!cache.exists());
        assert_eq!(
            events,
            vec![RuntimeStepPhase::Started, RuntimeStepPhase::Finished]
        );
        let journal =
            std::fs::read_to_string(data.join("cleanup").join("journal.jsonl")).expect("journal");
        assert!(journal.contains("\"category\":\"runtime_cleanup\""));
        assert!(journal.contains("\"mode\":\"trash\""));
    }

    #[test]
    fn a_cached_probe_reports_recorded_sizes_and_marks_the_rest() {
        let dir = TempDir::new("sizes");
        write_file(
            &dir.path().join(".cargo/registry/cache/index/a.crate"),
            8192,
        );
        let cache = shared_size_cache();
        let measured_env = environment(dir.path()).with_sizes(cache.clone(), SizeMode::Measure);
        let full = probe(&measured_env);
        assert!(full.is_sized());
        let cargo_bytes = full.item("pkg:cargo").expect("cargo").bytes;
        assert!(cargo_bytes >= 8192);

        write_file(&dir.path().join(".npm/_cacache/content/b"), 4096);
        let fast_env = environment(dir.path()).with_sizes(cache.clone(), SizeMode::Cached);
        let fast = probe(&fast_env);
        let cargo = fast.item("pkg:cargo").expect("cargo");
        assert!(!cargo.measuring);
        assert_eq!(cargo.bytes, cargo_bytes);
        let npm = fast.item("pkg:npm").expect("npm");
        assert!(npm.measuring);
        assert_eq!(npm.bytes, 0);
        assert!(!fast.is_sized());

        let sized_env = environment(dir.path()).with_sizes(cache, SizeMode::Measure);
        let sized = probe(&sized_env);
        assert!(sized.is_sized());
        assert!(sized.item("pkg:npm").expect("npm").bytes >= 4096);
    }

    #[test]
    fn sizes_are_saved_and_dropped_for_a_cleaned_root() {
        let dir = TempDir::new("size-file");
        let store = dir.path().join("store");
        std::fs::create_dir_all(&store).expect("store");
        let mut cache = SizeCache::default();
        cache.insert(&store, SizeCache::mtime_stamp(&store), 12_345);
        let data = dir.path().join("data");
        cache.save(&data).expect("save");
        assert_eq!(SizeCache::load(&data).get(&store), Some(12_345));
        cache.remove_under(std::slice::from_ref(&store));
        assert_eq!(cache.get(&store), None);
    }

    #[test]
    fn a_plan_names_the_roots_its_sizes_belong_to() {
        let dir = TempDir::new("roots");
        write_file(&dir.path().join(".npm/_cacache/content/a"), 4096);
        let env = environment(dir.path());
        let probed = probe(&env);
        let prepared = plan(&env, &probed, &["pkg:npm".to_owned()]).expect("plan");
        assert_eq!(
            prepared.measured_roots(),
            vec![dir.path().join(".npm").join("_cacache")]
        );
    }

    #[test]
    fn trash_paths_refuses_a_path_outside_its_root() {
        let dir = TempDir::new("escape");
        let root = dir.path().join("root");
        std::fs::create_dir_all(&root).expect("root");
        let outside = dir.path().join("outside");
        write_file(&outside.join("keep"), 10);
        let env = environment(dir.path());
        let err = trash_validated(
            &env,
            RuntimeKind::PackageManager,
            &root,
            std::slice::from_ref(&outside),
            "token",
            &dir.path().join("data"),
        )
        .expect_err("outside root");
        assert_eq!(err.kind().code(), "safety_refused");
        assert!(outside.exists());
    }

    #[test]
    fn command_previews_are_fixed_argument_arrays() {
        let prune = CommandOp::EnginePrune {
            tool: Tool::Docker,
            target: PruneTarget::BuildCache,
            all_volumes: true,
        };
        assert_eq!(prune.preview(), ["docker", "builder", "prune", "-a", "-f"]);
        assert_eq!(
            CommandOp::SimctlDeleteUnavailable.preview(),
            ["xcrun", "simctl", "delete", "unavailable"]
        );
    }

    #[test]
    fn bounded_map_keeps_order_and_caps_its_threads() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        let active = AtomicUsize::new(0);
        let peak = AtomicUsize::new(0);
        let items: Vec<u64> = (0..200).collect();
        let doubled = map_bounded(&items, |item| {
            let now = active.fetch_add(1, Ordering::SeqCst) + 1;
            peak.fetch_max(now, Ordering::SeqCst);
            std::thread::sleep(Duration::from_micros(200));
            active.fetch_sub(1, Ordering::SeqCst);
            item * 2
        });
        assert_eq!(
            doubled,
            items.iter().map(|item| item * 2).collect::<Vec<_>>()
        );
        assert!(peak.load(Ordering::SeqCst) <= SIZER_WORKERS);
        assert!(map_bounded(&[] as &[u64], |item| *item).is_empty());
    }

    #[test]
    fn consecutive_file_steps_execute_in_one_trash_batch() {
        use std::sync::atomic::{AtomicUsize, Ordering};
        static CALLS: AtomicUsize = AtomicUsize::new(0);
        fn counting_trasher(plan: &CleanupPlan) -> CleanupResult {
            CALLS.fetch_add(1, Ordering::SeqCst);
            crate::cleanup::delete_paths_permanently(plan)
        }

        CALLS.store(0, Ordering::SeqCst);
        let dir = TempDir::new("batch-trash");
        write_file(&dir.path().join(".npm/_cacache/content/a"), 4096);
        write_file(&dir.path().join(".cargo/registry/cache/b"), 2048);
        let mut env = environment(dir.path());
        env.trasher = counting_trasher;
        let probed = probe(&env);
        let prepared = plan(
            &env,
            &probed,
            &["pkg:npm".to_owned(), "pkg:cargo".to_owned()],
        )
        .expect("plan");
        assert_eq!(prepared.steps.len(), 2);
        let mut events = Vec::new();
        let outcome = execute(&env, &prepared, &dir.path().join("data"), &mut |event| {
            events.push((event.id, event.phase))
        })
        .expect("execute");
        assert_eq!(CALLS.load(Ordering::SeqCst), 1);
        assert_eq!(outcome.removed, 2);
        assert_eq!(outcome.failed, 0);
        assert_eq!(events.len(), 4);
    }
}

/// Allocated bytes under `path`, never following symlinks. macOS lists each
/// directory with `getattrlistbulk`, which returns every entry's size in one
/// call instead of an `lstat` per file; that matters for stores such as the
/// npm cache that hold millions of small files.
pub(crate) fn tree_allocated(path: &Path) -> u64 {
    use crate::tree_size::{SizeMetric, tree_sizes};
    tree_sizes(&[path.to_path_buf()], SizeMetric::Allocated)
        .into_iter()
        .sum()
}

pub(crate) fn tree_allocated_cancelable(
    path: &Path,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> Option<u64> {
    if cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
        return None;
    }
    #[cfg(target_os = "macos")]
    {
        match bulk_tree_allocated(path, cancel) {
            BulkTreeOutcome::Total(total) => return Some(total),
            BulkTreeOutcome::Canceled => return None,
            BulkTreeOutcome::Unsupported => {}
        }
    }
    if cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
        return None;
    }
    Some(crate::apps::allocated_size(path))
}

#[cfg(target_os = "macos")]
enum BulkTreeOutcome {
    Total(u64),
    Canceled,
    Unsupported,
}

#[cfg(target_os = "macos")]
fn bulk_tree_allocated(
    path: &Path,
    cancel: Option<&std::sync::atomic::AtomicBool>,
) -> BulkTreeOutcome {
    use crate::dir_bulk::{BUFFER_BYTES, BulkError, BulkItem, read_dir_bulk};
    use crate::platform::EntryKind;
    use std::os::unix::ffi::OsStrExt;
    let Ok(metadata) = std::fs::symlink_metadata(path) else {
        return BulkTreeOutcome::Unsupported;
    };
    if !metadata.is_dir() {
        return BulkTreeOutcome::Total(crate::platform::sized_meta(&metadata, path).allocated);
    }
    let mut buffer = vec![0u8; BUFFER_BYTES];
    let mut total = 0u64;
    let mut stack = vec![path.to_path_buf()];
    while let Some(directory) = stack.pop() {
        if cancel.is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed)) {
            return BulkTreeOutcome::Canceled;
        }
        let outcome = read_dir_bulk(&directory, &mut buffer, |item| {
            if let BulkItem::Entry {
                name,
                meta,
                mount_point,
            } = item
            {
                if mount_point {
                    return true;
                }
                match meta.kind {
                    EntryKind::Directory => {
                        stack.push(directory.join(std::ffi::OsStr::from_bytes(&name)));
                    }
                    _ => total = total.saturating_add(meta.allocated),
                }
            }
            true
        });
        if matches!(outcome, Err(BulkError::Unsupported)) && directory == path {
            return BulkTreeOutcome::Unsupported;
        }
    }
    BulkTreeOutcome::Total(total)
}
