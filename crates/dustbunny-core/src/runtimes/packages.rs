//! Package-manager and developer SDK caches. Pure download caches go to the
//! Trash; stores that installed environments hard-link into are pruned by their
//! own tool so the reported bytes are bytes the disk actually gets back.

use super::{
    CommandOp, ProbeOutput, RuntimeEnvironment, RuntimeGroup, RuntimeItem, RuntimeItemKind,
    RuntimeKind, RuntimeOp, RuntimeStatus, Tool, child_dirs, display, file_name, mtime_secs,
};
use crate::cleanup::SafetyLevel;
use crate::cleanup_env::PlatformKind;
use std::path::{Path, PathBuf};

enum Removal {
    Trash { root: PathBuf },
    Command(CommandOp),
}

struct Store {
    id_suffix: String,
    name: String,
    detail: Option<String>,
    paths: Vec<PathBuf>,
    removal: Removal,
    safety: SafetyLevel,
}

impl Store {
    fn trash(
        name: &str,
        detail: Option<&str>,
        root: PathBuf,
        paths: Vec<PathBuf>,
        safety: SafetyLevel,
    ) -> Self {
        Self {
            id_suffix: name.to_owned(),
            name: name.to_owned(),
            detail: detail.map(str::to_owned),
            paths,
            removal: Removal::Trash { root },
            safety,
        }
    }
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

    // Homebrew download cache + optional `brew cleanup --prune=all` for old Cellar kegs
    if let Some(cache) = cache {
        let brew = match platform {
            PlatformKind::Macos => Some(cache.join("Homebrew")),
            PlatformKind::Linux => Some(xdg_cache.join("Homebrew")),
            PlatformKind::Windows => None,
        };
        if let Some(brew) = brew {
            let root = brew.parent().map(Path::to_path_buf).unwrap_or_default();
            stores.push(Store::trash(
                "homebrew",
                None,
                root,
                vec![brew],
                SafetyLevel::Safe,
            ));
        }
    }
    if environment.tools.get(Tool::Brew).is_some() {
        let cellar_candidates = [
            PathBuf::from("/opt/homebrew/Cellar"),
            PathBuf::from("/usr/local/Cellar"),
            home.join(".linuxbrew/Cellar"),
        ];
        if let Some(cellar) = cellar_candidates.into_iter().find(|p| p.is_dir()) {
            stores.push(Store {
                id_suffix: "homebrew_cellar".to_owned(),
                name: "homebrew_cellar".to_owned(),
                detail: Some("Old Homebrew Cellar kegs & stale downloads".to_owned()),
                paths: vec![cellar],
                removal: Removal::Command(CommandOp::BrewCleanup),
                safety: SafetyLevel::Safe,
            });
        }
    }

    // npm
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
        stores.push(Store::trash(
            "npm",
            None,
            root,
            vec![path],
            SafetyLevel::Safe,
        ));
    }

    // Yarn (v1 + Berry)
    let yarn_paths: Vec<(PathBuf, PathBuf)> = match platform {
        PlatformKind::Macos => vec![
            (
                cache
                    .map(Path::to_path_buf)
                    .unwrap_or_else(|| home.join("Library/Caches")),
                cache
                    .map(|c| c.join("Yarn"))
                    .unwrap_or_else(|| home.join("Library/Caches/Yarn")),
            ),
            (home.join(".yarn/berry"), home.join(".yarn/berry/cache")),
        ],
        PlatformKind::Linux => vec![
            (xdg_cache.clone(), xdg_cache.join("yarn")),
            (home.join(".yarn/berry"), home.join(".yarn/berry/cache")),
        ],
        PlatformKind::Windows => local
            .map(|l| vec![(l.join("Yarn"), l.join("Yarn/Cache"))])
            .unwrap_or_default(),
    };
    for (idx, (root, path)) in yarn_paths.into_iter().enumerate() {
        let name = if idx == 0 { "yarn" } else { "yarn_berry" };
        stores.push(Store::trash(
            name,
            Some(if idx == 0 {
                "Yarn package cache"
            } else {
                "Yarn Berry global cache"
            }),
            root,
            vec![path],
            SafetyLevel::Safe,
        ));
    }

    // Bun
    stores.push(Store::trash(
        "bun",
        Some("Bun package install cache"),
        home.join(".bun/install"),
        vec![home.join(".bun/install/cache")],
        SafetyLevel::Safe,
    ));

    // Deno
    let deno = match platform {
        PlatformKind::Macos => cache.map(|c| c.join("deno")),
        PlatformKind::Linux => Some(xdg_cache.join("deno")),
        PlatformKind::Windows => local.map(|l| l.join("deno")),
    };
    if let Some(deno) = deno {
        let root = deno.parent().map(Path::to_path_buf).unwrap_or_default();
        stores.push(Store::trash(
            "deno",
            Some("Deno compiled module & dependency cache"),
            root,
            vec![deno],
            SafetyLevel::Safe,
        ));
    }

    // pip
    let pip = match platform {
        PlatformKind::Macos => cache.map(|cache| cache.join("pip")),
        PlatformKind::Linux => Some(xdg_cache.join("pip")),
        PlatformKind::Windows => local.map(|local| local.join("pip").join("Cache")),
    };
    if let Some(pip) = pip {
        let root = pip.parent().map(Path::to_path_buf).unwrap_or_default();
        stores.push(Store::trash(
            "pip",
            None,
            root,
            vec![pip],
            SafetyLevel::Safe,
        ));
    }

    // Poetry & Pipenv
    let poetry = match platform {
        PlatformKind::Macos => cache.map(|c| c.join("pypoetry")),
        PlatformKind::Linux => Some(xdg_cache.join("pypoetry")),
        PlatformKind::Windows => local.map(|l| l.join("pypoetry/Cache")),
    };
    if let Some(poetry) = poetry {
        let root = poetry.parent().map(Path::to_path_buf).unwrap_or_default();
        stores.push(Store::trash(
            "poetry",
            Some("Poetry package cache"),
            root,
            vec![poetry],
            SafetyLevel::Safe,
        ));
    }
    let pipenv = match platform {
        PlatformKind::Macos => cache.map(|c| c.join("pipenv")),
        PlatformKind::Linux => Some(xdg_cache.join("pipenv")),
        PlatformKind::Windows => local.map(|l| l.join("pipenv/pipenv/Cache")),
    };
    if let Some(pipenv) = pipenv {
        let root = pipenv.parent().map(Path::to_path_buf).unwrap_or_default();
        stores.push(Store::trash(
            "pipenv",
            Some("Pipenv dependency cache"),
            root,
            vec![pipenv],
            SafetyLevel::Safe,
        ));
    }

    // Cargo registry cache
    if let Some(cargo) = environment.cargo_home.as_deref() {
        let registry = cargo.join("registry");
        stores.push(Store::trash(
            "cargo",
            None,
            registry.clone(),
            vec![registry.join("cache"), registry.join("src")],
            SafetyLevel::Safe,
        ));
    }

    // Rustup downloads/tmp + individual toolchains
    let rustup_home = home.join(".rustup");
    if rustup_home.is_dir() {
        stores.push(Store::trash(
            "rustup_downloads",
            Some("Rustup temporary downloads"),
            rustup_home.clone(),
            vec![rustup_home.join("downloads"), rustup_home.join("tmp")],
            SafetyLevel::Safe,
        ));
        if environment.tools.get(Tool::Rustup).is_some() {
            let toolchains_dir = rustup_home.join("toolchains");
            for tc_dir in child_dirs(&toolchains_dir) {
                let tc_name = file_name(&tc_dir);
                if tc_name.is_empty() || tc_name.starts_with("stable") {
                    continue;
                }
                stores.push(Store {
                    id_suffix: format!("rustup_toolchain:{tc_name}"),
                    name: format!("Rustup toolchain · {tc_name}"),
                    detail: Some("Installed non-stable Rust toolchain".to_owned()),
                    paths: vec![tc_dir],
                    removal: Removal::Command(CommandOp::RustupToolchainUninstall {
                        toolchain: tc_name,
                    }),
                    safety: SafetyLevel::Review,
                });
            }
        }
    }

    // Gradle & Maven
    let gradle = home.join(".gradle");
    stores.push(Store::trash(
        "gradle",
        Some("Gradle build & wrapper caches"),
        gradle.clone(),
        vec![gradle.join("caches"), gradle.join("wrapper").join("dists")],
        SafetyLevel::Safe,
    ));
    let m2 = home.join(".m2");
    stores.push(Store::trash(
        "maven",
        Some("Maven local artifact repository (~/.m2/repository)"),
        m2.clone(),
        vec![m2.join("repository")],
        SafetyLevel::Review,
    ));

    // Go (GOCACHE + GOMODCACHE)
    let go_build = match platform {
        PlatformKind::Macos => cache.map(|c| c.join("go-build")),
        PlatformKind::Linux => Some(xdg_cache.join("go-build")),
        PlatformKind::Windows => local.map(|l| l.join("go-build")),
    };
    if let Some(go_build) = go_build {
        let root = go_build.parent().map(Path::to_path_buf).unwrap_or_default();
        stores.push(Store::trash(
            "go_build",
            Some("Go compiler build cache (GOCACHE)"),
            root,
            vec![go_build],
            SafetyLevel::Safe,
        ));
    }
    stores.push(Store::trash(
        "go_mod",
        Some("Go module download cache (GOMODCACHE)"),
        home.join("go/pkg/mod"),
        vec![home.join("go/pkg/mod/cache")],
        SafetyLevel::Safe,
    ));

    // Android SDK system-images & AVDs
    let android_sdk = match platform {
        PlatformKind::Macos => home.join("Library/Android/sdk"),
        PlatformKind::Linux => home.join("Android/Sdk"),
        PlatformKind::Windows => local
            .map(|l| l.join("Android/Sdk"))
            .unwrap_or_else(|| home.join("AppData/Local/Android/Sdk")),
    };
    stores.push(Store::trash(
        "android_sdk_images",
        Some("Android Emulator system images"),
        android_sdk.clone(),
        vec![android_sdk.join("system-images")],
        SafetyLevel::Review,
    ));
    let dot_android = home.join(".android");
    stores.push(Store::trash(
        "android_avd",
        Some("Android Virtual Devices & cache"),
        dot_android.clone(),
        vec![dot_android.join("avd"), dot_android.join("cache")],
        SafetyLevel::Review,
    ));

    // Flutter / Pub, NuGet, Composer, Gem/Bundler
    stores.push(Store::trash(
        "flutter_pub",
        Some("Dart & Flutter Pub cache (~/.pub-cache)"),
        home.to_path_buf(),
        vec![home.join(".pub-cache")],
        SafetyLevel::Safe,
    ));
    stores.push(Store::trash(
        "nuget",
        Some(".NET NuGet global package cache"),
        home.join(".nuget"),
        vec![home.join(".nuget/packages")],
        SafetyLevel::Safe,
    ));
    let composer = match platform {
        PlatformKind::Macos => cache.map(|c| c.join("composer")),
        PlatformKind::Linux => Some(xdg_cache.join("composer")),
        PlatformKind::Windows => local.map(|l| l.join("Composer")),
    };
    if let Some(composer) = composer {
        let root = composer.parent().map(Path::to_path_buf).unwrap_or_default();
        stores.push(Store::trash(
            "composer",
            Some("PHP Composer package cache"),
            root,
            vec![composer],
            SafetyLevel::Safe,
        ));
    }
    stores.push(Store::trash(
        "bundler_gem",
        Some("Ruby Bundler & Gem caches"),
        home.to_path_buf(),
        vec![home.join(".bundle/cache"), home.join(".gem/cache")],
        SafetyLevel::Safe,
    ));

    // Browser automation binaries: Playwright, Puppeteer, Cypress
    let playwright = match platform {
        PlatformKind::Macos => cache.map(|c| c.join("ms-playwright")),
        PlatformKind::Linux => Some(xdg_cache.join("ms-playwright")),
        PlatformKind::Windows => local.map(|l| l.join("ms-playwright")),
    };
    if let Some(playwright) = playwright {
        let root = playwright
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        stores.push(Store::trash(
            "playwright",
            Some("Playwright downloaded browser binaries"),
            root,
            vec![playwright],
            SafetyLevel::Safe,
        ));
    }
    stores.push(Store::trash(
        "puppeteer",
        Some("Puppeteer downloaded Chrome binaries"),
        home.join(".cache"),
        vec![home.join(".cache/puppeteer")],
        SafetyLevel::Safe,
    ));
    let cypress = match platform {
        PlatformKind::Macos => cache.map(|c| c.join("Cypress")),
        PlatformKind::Linux => Some(xdg_cache.join("Cypress")),
        PlatformKind::Windows => local.map(|l| l.join("Cypress/Cache")),
    };
    if let Some(cypress) = cypress {
        let root = cypress.parent().map(Path::to_path_buf).unwrap_or_default();
        stores.push(Store::trash(
            "cypress",
            Some("Cypress binary cache"),
            root,
            vec![cypress],
            SafetyLevel::Safe,
        ));
    }

    // JetBrains & VSCode caches
    let jetbrains = match platform {
        PlatformKind::Macos => cache.map(|c| c.join("JetBrains")),
        PlatformKind::Linux => Some(xdg_cache.join("JetBrains")),
        PlatformKind::Windows => local.map(|l| l.join("JetBrains")),
    };
    if let Some(jetbrains) = jetbrains {
        let root = jetbrains
            .parent()
            .map(Path::to_path_buf)
            .unwrap_or_default();
        stores.push(Store::trash(
            "jetbrains",
            Some("JetBrains IDE indexes & build caches"),
            root,
            vec![jetbrains],
            SafetyLevel::Safe,
        ));
    }
    let vscode_root = match platform {
        PlatformKind::Macos => home.join("Library/Application Support/Code"),
        PlatformKind::Linux => home.join(".config/Code"),
        PlatformKind::Windows => home.join("AppData/Roaming/Code"),
    };
    stores.push(Store::trash(
        "vscode_cache",
        Some("VS Code extension installers & web caches"),
        vscode_root.clone(),
        vec![
            vscode_root.join("CachedExtensionVSIXs"),
            vscode_root.join("Cache"),
            vscode_root.join("CachedData"),
        ],
        SafetyLevel::Safe,
    ));

    // pnpm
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
                id_suffix: "pnpm".to_owned(),
                name: "pnpm".to_owned(),
                detail: None,
                paths: vec![store],
                removal: Removal::Command(CommandOp::PnpmStorePrune),
                safety: SafetyLevel::Safe,
            });
        }
    }

    // uv
    if environment.tools.get(Tool::Uv).is_some() {
        let uv = environment.uv_cache_dir.clone().or_else(|| match platform {
            PlatformKind::Windows => local
                .map(|local| local.join("uv").join("cache"))
                .or_else(|| cache.map(|cache| cache.join("uv").join("cache"))),
            _ => Some(xdg_cache.join("uv")),
        });
        if let Some(uv) = uv {
            stores.push(Store {
                id_suffix: "uv".to_owned(),
                name: "uv".to_owned(),
                detail: None,
                paths: vec![uv],
                removal: Removal::Command(CommandOp::UvCachePrune),
                safety: SafetyLevel::Review,
            });
        }
    }

    // Conda / Mamba / Micromamba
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
            id_suffix: "conda".to_owned(),
            name: "conda".to_owned(),
            detail: None,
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
        let id = format!("pkg:{}", store.id_suffix);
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
            name: store.name,
            detail: store.detail,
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
    fn expanded_package_managers_and_dev_caches_are_probed() {
        let dir = TempDir::new("pkg-expanded");
        write_file(&dir.path().join(".bun/install/cache/pkg.tgz"), 4096);
        write_file(&dir.path().join(".gradle/caches/modules-2/a.jar"), 4096);
        write_file(&dir.path().join(".m2/repository/org/a.jar"), 4096);
        write_file(&dir.path().join(".pub-cache/hosted/pub.dev/a"), 4096);
        write_file(&dir.path().join(".nuget/packages/a/1.0/a.nupkg"), 4096);
        write_file(
            &dir.path().join("Library/Caches/ms-playwright/chromium"),
            4096,
        );
        write_file(
            &dir.path().join("Library/Caches/JetBrains/IntelliJ/idx"),
            4096,
        );
        write_file(
            &dir.path()
                .join("Library/Application Support/Code/CachedExtensionVSIXs/ext"),
            4096,
        );
        write_file(
            &dir.path()
                .join(".rustup/toolchains/nightly-aarch64-apple-darwin/bin/rustc"),
            8192,
        );

        let mut env = RuntimeEnvironment::for_test(
            PlatformKind::Macos,
            dir.path(),
            ScriptedRunner::new(Vec::new()),
        );
        env.tools = ToolPaths::default().with(Tool::Rustup, "/Users/me/.cargo/bin/rustup");
        let result = probe(&env);
        for id in [
            "pkg:bun",
            "pkg:gradle",
            "pkg:maven",
            "pkg:flutter_pub",
            "pkg:nuget",
            "pkg:playwright",
            "pkg:jetbrains",
            "pkg:vscode_cache",
            "pkg:rustup_toolchain:nightly-aarch64-apple-darwin",
        ] {
            assert!(result.item(id).is_some(), "missing {id}");
        }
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
