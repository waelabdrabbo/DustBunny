//! Package-manager stores. Pure download caches go to the Trash; stores that
//! installed environments hard-link into are pruned by their own tool so the
//! reported bytes are bytes the disk actually gets back.

use super::{
    CommandOp, ProbeOutput, RuntimeEnvironment, RuntimeGroup, RuntimeItem, RuntimeItemKind,
    RuntimeKind, RuntimeOp, RuntimeStatus, Tool, display, mtime_secs,
};
use crate::cleanup::SafetyLevel;
use crate::cleanup_env::PlatformKind;
use std::path::{Path, PathBuf};

enum Removal {
    Trash { root: PathBuf },
    Command(CommandOp),
}

struct Store {
    name: &'static str,
    paths: Vec<PathBuf>,
    removal: Removal,
    safety: SafetyLevel,
}

fn stores(environment: &RuntimeEnvironment) -> Vec<Store> {
    let mut stores = Vec::new();
    let Some(home) = environment.home.as_deref() else {
        return stores;
    };
    let cache = environment.cache_dir.as_deref();
    let local = environment.data_local_dir.as_deref();
    let platform = environment.platform;
    let xdg_cache = match platform {
        PlatformKind::Linux => cache
            .map(Path::to_path_buf)
            .unwrap_or_else(|| home.join(".cache")),
        _ => home.join(".cache"),
    };

    if let Some(cache) = cache {
        let brew = match platform {
            PlatformKind::Macos => Some(cache.join("Homebrew")),
            PlatformKind::Linux => Some(xdg_cache.join("Homebrew")),
            PlatformKind::Windows => None,
        };
        if let Some(brew) = brew {
            stores.push(Store {
                name: "homebrew",
                removal: Removal::Trash {
                    root: brew.parent().map(Path::to_path_buf).unwrap_or_default(),
                },
                paths: vec![brew],
                safety: SafetyLevel::Safe,
            });
        }
    }

    let (npm_root, npm_cache) = match platform {
        PlatformKind::Windows => {
            let root = local.map(|local| local.join("npm-cache"));
            (root.clone(), root.map(|root| root.join("_cacache")))
        }
        _ => (
            Some(home.join(".npm")),
            Some(home.join(".npm").join("_cacache")),
        ),
    };
    if let (Some(root), Some(path)) = (npm_root, npm_cache) {
        stores.push(Store {
            name: "npm",
            paths: vec![path],
            removal: Removal::Trash { root },
            safety: SafetyLevel::Safe,
        });
    }

    let pip = match platform {
        PlatformKind::Macos => cache.map(|cache| cache.join("pip")),
        PlatformKind::Linux => Some(xdg_cache.join("pip")),
        PlatformKind::Windows => local.map(|local| local.join("pip").join("Cache")),
    };
    if let Some(pip) = pip {
        stores.push(Store {
            name: "pip",
            removal: Removal::Trash {
                root: pip.parent().map(Path::to_path_buf).unwrap_or_default(),
            },
            paths: vec![pip],
            safety: SafetyLevel::Safe,
        });
    }

    if let Some(cargo) = environment.cargo_home.as_deref() {
        let registry = cargo.join("registry");
        stores.push(Store {
            name: "cargo",
            paths: vec![registry.join("cache"), registry.join("src")],
            removal: Removal::Trash { root: registry },
            safety: SafetyLevel::Safe,
        });
    }

    if environment.tools.get(Tool::Pnpm).is_some() {
        let store = match platform {
            PlatformKind::Macos => Some(home.join("Library").join("pnpm").join("store")),
            PlatformKind::Linux => {
                Some(home.join(".local").join("share").join("pnpm").join("store"))
            }
            PlatformKind::Windows => local.map(|local| local.join("pnpm").join("store")),
        };
        if let Some(store) = store {
            stores.push(Store {
                name: "pnpm",
                paths: vec![store],
                removal: Removal::Command(CommandOp::PnpmStorePrune),
                safety: SafetyLevel::Safe,
            });
        }
    }

    if environment.tools.get(Tool::Uv).is_some() {
        let uv = environment.uv_cache_dir.clone().or_else(|| match platform {
            PlatformKind::Windows => local
                .map(|local| local.join("uv").join("cache"))
                .or_else(|| cache.map(|cache| cache.join("uv").join("cache"))),
            _ => Some(xdg_cache.join("uv")),
        });
        if let Some(uv) = uv {
            stores.push(Store {
                name: "uv",
                paths: vec![uv],
                removal: Removal::Command(CommandOp::UvCachePrune),
                safety: SafetyLevel::Review,
            });
        }
    }

    let conda_program = environment
        .tools
        .get(Tool::Conda)
        .or_else(|| environment.tools.get(Tool::Mamba))
        .or_else(|| environment.tools.get(Tool::Micromamba))
        .map(Path::to_path_buf)
        .or_else(|| {
            [
                "miniconda3",
                "anaconda3",
                "miniforge3",
                "mambaforge",
                "micromamba",
            ]
            .iter()
            .find_map(|base| {
                let root = home.join(base);
                let candidates: Vec<PathBuf> = match platform {
                    PlatformKind::Windows => vec![
                        root.join("Scripts").join("conda.exe"),
                        root.join("condabin").join("conda.exe"),
                        root.join("Library").join("bin").join("micromamba.exe"),
                    ],
                    _ => vec![
                        root.join("bin").join("conda"),
                        root.join("bin").join("mamba"),
                        root.join("bin").join("micromamba"),
                    ],
                };
                candidates.into_iter().find(|path| path.is_file())
            })
        });
    if let Some(program) = conda_program {
        let mut pkgs = environment.conda_pkgs_dirs.clone();
        if let Some(prefix) = program.parent().and_then(Path::parent) {
            pkgs.push(prefix.join("pkgs"));
        }
        pkgs.push(home.join(".conda").join("pkgs"));
        for base in [
            "miniconda3",
            "anaconda3",
            "miniforge3",
            "mambaforge",
            "micromamba",
        ] {
            pkgs.push(home.join(base).join("pkgs"));
        }
        let pkgs = super::dedupe(pkgs);
        stores.push(Store {
            name: "conda",
            paths: pkgs,
            removal: Removal::Command(CommandOp::CondaClean { program }),
            safety: SafetyLevel::Review,
        });
    }
    stores
}

pub(crate) fn probe_packages(environment: &RuntimeEnvironment) -> ProbeOutput {
    let mut output = ProbeOutput::default();
    let mut items = Vec::new();
    let mut ops = Vec::new();
    let stores: Vec<(Store, Vec<PathBuf>)> = stores(environment)
        .into_iter()
        .map(|store| {
            let present: Vec<PathBuf> = store
                .paths
                .iter()
                .filter(|path| path.is_dir())
                .cloned()
                .collect();
            (store, present)
        })
        .filter(|(_, present)| !present.is_empty())
        .collect();
    let all: Vec<PathBuf> = stores
        .iter()
        .flat_map(|(_, present)| present.iter().cloned())
        .collect();
    let mut sizes = environment.measure_many(&all).into_iter();
    for (store, present) in stores {
        let measured: Vec<Option<u64>> = present
            .iter()
            .map(|_| sizes.next().unwrap_or(None))
            .collect();
        let measuring = measured.iter().any(Option::is_none);
        let bytes = measured
            .iter()
            .flatten()
            .fold(0u64, |total, size| total.saturating_add(*size));
        if !measuring && bytes == 0 {
            continue;
        }
        let id = format!("pkg:{}", store.name);
        let (command, op) = match store.removal {
            Removal::Trash { root } => (
                None,
                RuntimeOp::TrashPaths {
                    root,
                    paths: present.clone(),
                },
            ),
            Removal::Command(op) => (
                Some(op.preview()),
                RuntimeOp::Command {
                    op,
                    measure: present.first().cloned(),
                    expected_bytes: if measuring { 0 } else { bytes },
                },
            ),
        };
        items.push(RuntimeItem {
            id: id.clone(),
            runtime: RuntimeKind::PackageManager,
            kind: RuntimeItemKind::PackageCache,
            name: store.name.to_owned(),
            detail: None,
            bytes,
            measuring,
            shared_bytes: 0,
            count: None,
            mtime: mtime_secs(&present[0]),
            safety: store.safety,
            default_selected: store.safety == SafetyLevel::Safe,
            command,
            path: Some(display(&present[0])),
            requires_daemon: false,
            in_use: false,
        });
        ops.push((id, op));
    }
    if items.is_empty() {
        return output;
    }
    output.push_group(
        RuntimeGroup {
            runtime: RuntimeKind::PackageManager,
            status: RuntimeStatus::Ready,
            location: None,
            total_bytes: 0,
            items,
        },
        ops,
    );
    output
}

#[cfg(test)]
mod tests {
    use super::super::runner::ScriptedRunner;
    use super::super::test_support::*;
    use super::super::{RuntimeEnvironment, ToolPaths, execute, plan, probe};
    use super::*;

    #[test]
    fn caches_are_detected_per_platform() {
        let dir = TempDir::new("pkg");
        write_file(
            &dir.path()
                .join("Library/Caches/Homebrew/downloads/x.tar.gz"),
            4096,
        );
        write_file(
            &dir.path().join(".cargo/registry/cache/index/a.crate"),
            4096,
        );
        write_file(&dir.path().join(".cargo/registry/src/index/a/lib.rs"), 4096);
        let env = RuntimeEnvironment::for_test(
            PlatformKind::Macos,
            dir.path(),
            ScriptedRunner::new(Vec::new()),
        );
        let result = probe(&env);
        let brew = result.item("pkg:homebrew").expect("homebrew");
        assert!(brew.default_selected);
        assert!(brew.command.is_none());
        let cargo = result.item("pkg:cargo").expect("cargo");
        assert!(cargo.bytes >= 8192);
        assert!(result.item("pkg:pnpm").is_none(), "pnpm needs its binary");
    }

    #[test]
    fn pnpm_prune_is_measured_before_and_after() {
        let dir = TempDir::new("pnpm");
        let store = dir.path().join("Library/pnpm/store/v3/files");
        write_file(&store.join("aa"), 8192);
        let runner = ScriptedRunner::new(vec![("pnpm|store prune", ScriptedRunner::ok("Removed"))]);
        let mut env = RuntimeEnvironment::for_test(PlatformKind::Macos, dir.path(), runner.clone());
        env.tools = ToolPaths::default().with(Tool::Pnpm, "/opt/homebrew/bin/pnpm");
        let probed = probe(&env);
        let item = probed.item("pkg:pnpm").expect("pnpm");
        assert_eq!(
            item.command.as_deref(),
            Some(&["pnpm", "store", "prune"].map(str::to_owned)[..])
        );
        let plan = plan(&env, &probed, &["pkg:pnpm".to_owned()]).expect("plan");
        let result = execute(&env, &plan, &dir.path().join("data"), &mut |_| {}).expect("execute");
        assert!(result.steps[0].ok);
        assert_eq!(result.bytes, 0, "nothing was removed by the scripted prune");
        assert!(store.join("aa").exists());
    }

    #[test]
    fn conda_uses_discovered_tool_and_conda_pkgs_dirs() {
        let dir = TempDir::new("conda-custom");
        let custom_pkgs = dir.path().join("custom-conda-pkgs");
        write_file(&custom_pkgs.join("pkg.tar.bz2"), 8192);
        let mut env = RuntimeEnvironment::for_test(
            PlatformKind::Linux,
            dir.path(),
            ScriptedRunner::new(Vec::new()),
        );
        env.tools = ToolPaths::default().with(Tool::Micromamba, "/usr/local/bin/micromamba");
        env.conda_pkgs_dirs = vec![custom_pkgs];
        let probed = probe(&env);
        let conda = probed.item("pkg:conda").expect("conda item");
        assert!(conda.bytes >= 8192);
        assert_eq!(
            conda.command.as_deref(),
            Some(&["micromamba", "clean", "--all", "--yes"].map(str::to_owned)[..])
        );
    }
}
