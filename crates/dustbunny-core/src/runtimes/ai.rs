//! Local model stores: Ollama, LM Studio, Hugging Face Hub, and ComfyUI.

use super::{
    OLLAMA_RM_TIMEOUT, ProbeOutput, RuntimeEnvironment, RuntimeGroup, RuntimeItem, RuntimeItemKind,
    RuntimeKind, RuntimeOp, RuntimePlanStep, RuntimeStatus, RuntimeStepResult, Tool, child_dirs,
    display, file_name, mtime_secs, remove_validated, step_from_cleanup,
};
use crate::cleanup::SafetyLevel;
use crate::error::{Error, Result};
use crate::settings::DeleteMode;
use serde::Deserialize;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};

const MODEL_EXTENSIONS: &[&str] = &["safetensors", "ckpt", "pt", "pth", "bin", "gguf", "onnx"];

fn model_item(
    id: String,
    runtime: RuntimeKind,
    name: String,
    detail: Option<String>,
    bytes: u64,
    measuring: bool,
    path: &Path,
) -> RuntimeItem {
    RuntimeItem {
        id,
        runtime,
        kind: RuntimeItemKind::Model,
        name,
        detail,
        bytes,
        measuring,
        shared_bytes: 0,
        count: None,
        mtime: mtime_secs(path),
        safety: SafetyLevel::Review,
        default_selected: false,
        command: None,
        path: Some(display(path)),
        requires_daemon: false,
        in_use: false,
    }
}

#[derive(Deserialize)]
struct OllamaManifest {
    #[serde(default)]
    config: Option<OllamaLayer>,
    #[serde(default)]
    layers: Vec<OllamaLayer>,
}

#[derive(Deserialize)]
struct OllamaLayer {
    digest: String,
}

#[derive(Deserialize)]
struct OllamaConfig {
    #[serde(default)]
    file_type: Option<String>,
}

pub(crate) struct OllamaModel {
    pub name: String,
    pub manifest: PathBuf,
    pub digests: Vec<String>,
    pub file_type: Option<String>,
}

/// A digest as Ollama writes it, mapped to its blob file name. Anything that
/// is not `sha256:` and 64 hex digits is refused.
pub(crate) fn blob_file_name(digest: &str) -> Option<String> {
    let hex = digest.strip_prefix("sha256:")?;
    (hex.len() == 64 && hex.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .then(|| format!("sha256-{}", hex.to_ascii_lowercase()))
}

/// The reference `ollama rm` accepts for a manifest at
/// `manifests/<host>/<namespace>/<model>/<tag>`.
fn ollama_reference(parts: &[String]) -> Option<String> {
    let [host, namespace, model, tag] = parts else {
        return None;
    };
    let name = if host == "registry.ollama.ai" && namespace == "library" {
        format!("{model}:{tag}")
    } else if host == "registry.ollama.ai" {
        format!("{namespace}/{model}:{tag}")
    } else {
        format!("{host}/{namespace}/{model}:{tag}")
    };
    valid_ollama_name(&name).then_some(name)
}

pub(crate) fn valid_ollama_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 256
        && !name.starts_with('-')
        && !name.contains("..")
        && name
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || b"._:/-".contains(&byte))
}

pub(crate) fn read_ollama_models(models_dir: &Path) -> Vec<OllamaModel> {
    let manifests = models_dir.join("manifests");
    let mut models = Vec::new();
    let mut stack = vec![(manifests, Vec::<String>::new())];
    while let Some((directory, parts)) = stack.pop() {
        let Ok(reader) = std::fs::read_dir(&directory) else {
            continue;
        };
        for entry in reader.flatten() {
            let path = entry.path();
            let mut next = parts.clone();
            next.push(entry.file_name().to_string_lossy().into_owned());
            let Ok(kind) = entry.file_type() else {
                continue;
            };
            if kind.is_dir() {
                if next.len() < 4 {
                    stack.push((path, next));
                }
                continue;
            }
            if !kind.is_file() || next.len() != 4 {
                continue;
            }
            let Some(name) = ollama_reference(&next) else {
                continue;
            };
            let Ok(bytes) = std::fs::read(&path) else {
                continue;
            };
            let Ok(manifest) = serde_json::from_slice::<OllamaManifest>(&bytes) else {
                continue;
            };
            let mut digests = Vec::new();
            let mut file_type = None;
            if let Some(config) = &manifest.config {
                digests.push(config.digest.clone());
                file_type = blob_file_name(&config.digest)
                    .and_then(|blob| std::fs::read(models_dir.join("blobs").join(blob)).ok())
                    .and_then(|bytes| serde_json::from_slice::<OllamaConfig>(&bytes).ok())
                    .and_then(|config| config.file_type);
            }
            digests.extend(manifest.layers.iter().map(|layer| layer.digest.clone()));
            digests.retain(|digest| blob_file_name(digest).is_some());
            digests.sort();
            digests.dedup();
            models.push(OllamaModel {
                name,
                manifest: path,
                digests,
                file_type,
            });
        }
    }
    models.sort_by(|left, right| left.name.cmp(&right.name));
    models
}

fn blob_sizes(models_dir: &Path, models: &[OllamaModel]) -> HashMap<String, u64> {
    let blobs = models_dir.join("blobs");
    let mut sizes = HashMap::new();
    for digest in models.iter().flat_map(|model| model.digests.iter()) {
        if sizes.contains_key(digest) {
            continue;
        }
        let size = blob_file_name(digest)
            .map(|name| blobs.join(name))
            .and_then(|path| {
                let metadata = std::fs::symlink_metadata(&path).ok()?;
                Some(crate::platform::sized_meta(&metadata, &path).allocated)
            })
            .unwrap_or(0);
        sizes.insert(digest.clone(), size);
    }
    sizes
}

fn blob_bytes(paths: &[PathBuf]) -> u64 {
    paths
        .iter()
        .filter_map(|path| {
            let metadata = std::fs::symlink_metadata(path).ok()?;
            Some(crate::platform::sized_meta(&metadata, path).allocated)
        })
        .fold(0u64, u64::saturating_add)
}

fn refcounts(models: &[OllamaModel]) -> HashMap<&str, usize> {
    let mut counts = HashMap::new();
    for digest in models.iter().flat_map(|model| model.digests.iter()) {
        *counts.entry(digest.as_str()).or_insert(0) += 1;
    }
    counts
}

pub(crate) fn parse_ollama_ps(stdout: &str) -> HashSet<String> {
    let mut running = HashSet::new();
    for line in stdout.lines().skip(1) {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        if let Some(name) = trimmed.split_whitespace().next() {
            running.insert(name.to_owned());
        }
    }
    running
}

fn find_orphaned_ollama_blobs(
    models_dir: &Path,
    referenced_digests: &HashSet<&str>,
) -> (Vec<PathBuf>, u64) {
    let blobs_dir = models_dir.join("blobs");
    let Ok(entries) = std::fs::read_dir(&blobs_dir) else {
        return (Vec::new(), 0);
    };
    let referenced_files: HashSet<String> = referenced_digests
        .iter()
        .filter_map(|digest| blob_file_name(digest))
        .collect();
    let mut paths = Vec::new();
    let mut total_bytes = 0u64;
    for entry in entries.flatten() {
        let path = entry.path();
        let Ok(meta) = entry.metadata() else {
            continue;
        };
        if !meta.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        let is_partial = name.starts_with("sha256-") && name.contains("-partial");
        let is_orphan_blob = name.starts_with("sha256-")
            && name.len() == 71
            && name[7..].bytes().all(|b| b.is_ascii_hexdigit())
            && !referenced_files.contains(&name);
        if is_partial || is_orphan_blob {
            total_bytes =
                total_bytes.saturating_add(crate::platform::sized_meta(&meta, &path).allocated);
            paths.push(path);
        }
    }
    paths.sort();
    (paths, total_bytes)
}

pub(crate) fn probe_ollama(environment: &RuntimeEnvironment) -> ProbeOutput {
    let mut output = ProbeOutput::default();
    let Some(models_dir) = environment.ollama_models.as_deref() else {
        return output;
    };
    let models = read_ollama_models(models_dir);
    let counts = refcounts(&models);
    let referenced: HashSet<&str> = counts.keys().copied().collect();
    let (orphan_paths, orphan_bytes) = find_orphaned_ollama_blobs(models_dir, &referenced);
    if models.is_empty() && orphan_paths.is_empty() {
        return output;
    }
    let running_models = if environment.tools.get(Tool::Ollama).is_some() {
        environment
            .run(Tool::Ollama, &["ps"], std::time::Duration::from_secs(5))
            .and_then(|res| res.ok())
            .filter(|res| res.success)
            .map(|res| parse_ollama_ps(&res.stdout))
            .unwrap_or_default()
    } else {
        HashSet::new()
    };
    let sizes = blob_sizes(models_dir, &models);
    let mut items = Vec::new();
    let mut ops = Vec::new();
    for model in &models {
        let (mut unique, mut shared) = (0u64, 0u64);
        for digest in &model.digests {
            let size = sizes.get(digest).copied().unwrap_or(0);
            if counts.get(digest.as_str()).copied().unwrap_or(0) > 1 {
                shared = shared.saturating_add(size);
            } else {
                unique = unique.saturating_add(size);
            }
        }
        let id = format!("ollama:{}", model.name);
        let mut item = model_item(
            id.clone(),
            RuntimeKind::Ollama,
            model.name.clone(),
            model.file_type.clone(),
            unique,
            false,
            &model.manifest,
        );
        item.shared_bytes = shared;
        item.path = Some(display(models_dir));
        item.in_use = running_models.contains(&model.name);
        if environment.tools.get(Tool::Ollama).is_some() {
            item.command = Some(vec![
                "ollama".to_owned(),
                "rm".to_owned(),
                model.name.clone(),
            ]);
        }
        items.push(item);
        ops.push((
            id,
            RuntimeOp::OllamaRemove {
                models_dir: models_dir.to_path_buf(),
                name: model.name.clone(),
                manifest: model.manifest.clone(),
            },
        ));
    }
    if !orphan_paths.is_empty() {
        let id = "ollama:orphaned_blobs".to_owned();
        let blobs_dir = models_dir.join("blobs");
        items.push(RuntimeItem {
            id: id.clone(),
            runtime: RuntimeKind::Ollama,
            kind: RuntimeItemKind::OrphanedBlobs,
            name: "orphaned_blobs".to_owned(),
            detail: None,
            bytes: orphan_bytes,
            measuring: false,
            shared_bytes: 0,
            count: Some(orphan_paths.len() as u64),
            mtime: mtime_secs(&blobs_dir),
            safety: SafetyLevel::Safe,
            default_selected: true,
            command: None,
            path: Some(display(&blobs_dir)),
            requires_daemon: false,
            in_use: false,
        });
        ops.push((
            id,
            RuntimeOp::TrashPaths {
                root: models_dir.to_path_buf(),
                paths: orphan_paths,
            },
        ));
    }
    let total_bytes = sizes
        .values()
        .fold(0u64, |total, size| total.saturating_add(*size))
        .saturating_add(orphan_bytes);
    output.push_group(
        RuntimeGroup {
            runtime: RuntimeKind::Ollama,
            status: RuntimeStatus::Ready,
            location: Some(display(models_dir)),
            total_bytes,
            items,
        },
        ops,
    );
    output
}

/// Manifest plus every refcount==1 blob that an offline Ollama removal would trash.
pub(crate) fn ollama_offline_paths(models_dir: &Path, name: &str, manifest: &Path) -> Vec<PathBuf> {
    let models = read_ollama_models(models_dir);
    let Some(model) = models.iter().find(|model| model.name == name) else {
        return vec![manifest.to_path_buf()];
    };
    let counts = refcounts(&models);
    let blobs = models_dir.join("blobs");
    let mut paths = vec![model.manifest.clone()];
    for digest in &model.digests {
        if counts.get(digest.as_str()).copied() == Some(1)
            && let Some(blob) = blob_file_name(digest)
        {
            let path = blobs.join(blob);
            if path.exists() {
                paths.push(path);
            }
        }
    }
    paths
}

/// Remove one model. When the `ollama` CLI is installed, removal goes through
/// `ollama rm` and fails loudly rather than silently falling back to trashing
/// files the user did not review. When `ollama` is absent (offline mode), the
/// manifest and every refcount==1 blob shown during review move to the Trash.
#[allow(clippy::too_many_arguments)]
pub(crate) fn remove_ollama_model(
    environment: &RuntimeEnvironment,
    step: &RuntimePlanStep,
    models_dir: &Path,
    name: &str,
    manifest: &Path,
    token: &str,
    mode: DeleteMode,
    confirmed: bool,
    data_dir: &Path,
) -> Result<RuntimeStepResult> {
    if !valid_ollama_name(name) {
        return Err(Error::safety(format!("{name} is not a valid model name")));
    }
    let models = read_ollama_models(models_dir);
    let Some(model) = models.iter().find(|model| model.name == name) else {
        return Err(Error::NotFound(format!("model {name}")));
    };
    if crate::paths::path_key(&model.manifest) != crate::paths::path_key(manifest) {
        return Err(Error::safety("the model manifest moved since review"));
    }
    let counts = refcounts(&models);
    let blobs = models_dir.join("blobs");
    let unique: Vec<PathBuf> = model
        .digests
        .iter()
        .filter(|digest| counts.get(digest.as_str()).copied() == Some(1))
        .filter_map(|digest| blob_file_name(digest))
        .map(|blob| blobs.join(blob))
        .filter(|path| path.exists())
        .collect();
    let unique_bytes = blob_bytes(&unique);
    if let Some(outcome) = environment.run(Tool::Ollama, &["rm", name], OLLAMA_RM_TIMEOUT) {
        match outcome {
            Ok(output) if output.success => {
                let remaining = blob_bytes(&unique);
                let combined = output.combined();
                return Ok(RuntimeStepResult {
                    id: step.id.clone(),
                    ok: true,
                    bytes: unique_bytes.saturating_sub(remaining),
                    trashed: false,
                    message: None,
                    output: (!combined.is_empty()).then_some(combined),
                });
            }
            Ok(output) => {
                let detail = output.combined();
                return Ok(RuntimeStepResult {
                    id: step.id.clone(),
                    ok: false,
                    bytes: 0,
                    trashed: false,
                    message: Some(format!(
                        "ollama rm {name} failed ({detail}); no files were trashed automatically."
                    )),
                    output: (!detail.is_empty()).then_some(detail),
                });
            }
            Err(err) => {
                return Ok(RuntimeStepResult {
                    id: step.id.clone(),
                    ok: false,
                    bytes: 0,
                    trashed: false,
                    message: Some(format!(
                        "ollama rm {name} failed ({err}); no files were trashed automatically."
                    )),
                    output: None,
                });
            }
        }
    }
    let mut paths = vec![model.manifest.clone()];
    paths.extend(unique);
    let result = remove_validated(
        environment,
        RuntimeKind::Ollama,
        models_dir,
        &paths,
        token,
        mode,
        confirmed,
        data_dir,
    )?;
    Ok(step_from_cleanup(step, &result, mode == DeleteMode::Trash))
}

/// LM Studio's configured download folder, when its settings name one.
pub(crate) fn lmstudio_custom_dirs(home: &Path) -> Vec<PathBuf> {
    #[derive(Deserialize)]
    struct Settings {
        #[serde(default, rename = "downloadsFolder")]
        downloads_folder: Option<String>,
    }
    [
        home.join(".lmstudio").join("settings.json"),
        home.join(".cache").join("lm-studio").join("settings.json"),
    ]
    .iter()
    .filter_map(|path| std::fs::read(path).ok())
    .filter_map(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
    .filter_map(|settings| settings.downloads_folder)
    .filter(|folder| !folder.trim().is_empty())
    .map(PathBuf::from)
    .filter(|folder| folder.is_absolute())
    .collect()
}

/// A quantization tag read from a GGUF file name such as
/// `model-Q4_K_M.gguf`.
pub(crate) fn quantization(file: &str) -> Option<String> {
    let stem = file.strip_suffix(".gguf").unwrap_or(file);
    stem.split(['-', '.'])
        .rev()
        .find(|part| {
            let upper = part.to_ascii_uppercase();
            (upper.starts_with('Q') || upper.starts_with("IQ"))
                && upper.chars().any(|ch| ch.is_ascii_digit())
                && upper.len() <= 8
                || matches!(upper.as_str(), "F16" | "F32" | "BF16")
        })
        .map(|part| part.to_ascii_uppercase())
}

pub(crate) fn probe_lmstudio(environment: &RuntimeEnvironment) -> ProbeOutput {
    let mut output = ProbeOutput::default();
    for root in &environment.lmstudio_models {
        let mut candidates: Vec<(PathBuf, String, Option<String>, RuntimeItemKind, bool)> =
            Vec::new();
        for publisher in child_dirs(root) {
            for model in child_dirs(&publisher) {
                let entries: Vec<(String, PathBuf)> = std::fs::read_dir(&model)
                    .map(|reader| {
                        reader
                            .flatten()
                            .filter(|entry| entry.file_type().is_ok_and(|ft| ft.is_file()))
                            .map(|entry| {
                                (
                                    entry.file_name().to_string_lossy().into_owned(),
                                    entry.path(),
                                )
                            })
                            .collect()
                    })
                    .unwrap_or_default();
                let gguf_files: Vec<(String, PathBuf)> = entries
                    .iter()
                    .filter(|(name, _)| name.to_ascii_lowercase().ends_with(".gguf"))
                    .cloned()
                    .collect();
                let repo_name = format!("{}/{}", file_name(&publisher), file_name(&model));
                if gguf_files.len() > 1 {
                    for (fname, fpath) in gguf_files {
                        let quant = quantization(&fname).unwrap_or_else(|| "GGUF".to_owned());
                        candidates.push((
                            fpath,
                            format!("{repo_name} ({quant})"),
                            Some(fname),
                            RuntimeItemKind::Model,
                            true,
                        ));
                    }
                } else {
                    let detail = gguf_files
                        .first()
                        .and_then(|(file, _)| quantization(file))
                        .or_else(|| {
                            entries
                                .iter()
                                .any(|(file, _)| file.ends_with(".safetensors"))
                                .then(|| "MLX".to_owned())
                        });
                    candidates.push((model, repo_name, detail, RuntimeItemKind::Model, false));
                }
            }
        }
        let paths: Vec<PathBuf> = candidates
            .iter()
            .map(|(path, _, _, _, _)| path.clone())
            .collect();
        let measured = environment.measure_many(&paths);
        let mut items = Vec::new();
        let mut ops = Vec::new();
        for ((target, name, detail, kind, is_quant), size) in candidates.into_iter().zip(measured) {
            if size == Some(0) {
                continue;
            }
            let id = if is_quant {
                format!("lmstudio:{}:{}:{}", display(root), name, file_name(&target))
            } else {
                format!("lmstudio:{}:{name}", display(root))
            };
            let mut item = model_item(
                id.clone(),
                RuntimeKind::LmStudio,
                name,
                detail,
                size.unwrap_or(0),
                size.is_none(),
                &target,
            );
            item.kind = kind;
            items.push(item);
            ops.push((
                id,
                RuntimeOp::TrashPaths {
                    root: root.clone(),
                    paths: vec![target],
                },
            ));
        }

        // LM Studio backend engines (`~/.lmstudio/extensions/backends/*`)
        if let Some(lm_parent) = root.parent() {
            let backends_root = lm_parent.join("extensions").join("backends");
            if backends_root.is_dir() {
                let engines = child_dirs(&backends_root);
                let engine_sizes = environment.measure_many(&engines);
                for (engine_dir, size) in engines.into_iter().zip(engine_sizes) {
                    if size == Some(0) {
                        continue;
                    }
                    let engine_name = file_name(&engine_dir);
                    let id = format!("lmstudio:backend:{engine_name}");
                    let mut item = model_item(
                        id.clone(),
                        RuntimeKind::LmStudio,
                        format!("Backend Engine · {engine_name}"),
                        Some("LM Studio runtime backend".to_owned()),
                        size.unwrap_or(0),
                        size.is_none(),
                        &engine_dir,
                    );
                    item.kind = RuntimeItemKind::AiEngine;
                    items.push(item);
                    ops.push((
                        id,
                        RuntimeOp::TrashPaths {
                            root: backends_root.clone(),
                            paths: vec![engine_dir],
                        },
                    ));
                }
            }
        }

        if items.is_empty() {
            continue;
        }
        output.push_group(
            RuntimeGroup {
                runtime: RuntimeKind::LmStudio,
                status: RuntimeStatus::Ready,
                location: Some(display(root)),
                total_bytes: 0,
                items,
            },
            ops,
        );
    }
    output
}

/// `models--org--repo` → (`Model`, `org/repo`).
pub(crate) fn decode_hf_repo(directory: &str) -> Option<(RuntimeItemKind, String)> {
    let (kind, rest) = if let Some(rest) = directory.strip_prefix("models--") {
        (RuntimeItemKind::Model, rest)
    } else {
        (
            RuntimeItemKind::Dataset,
            directory.strip_prefix("datasets--")?,
        )
    };
    let name = rest.split("--").collect::<Vec<_>>().join("/");
    (!name.is_empty()).then_some((kind, name))
}

fn hf_snapshot_blob_targets(snapshot_dir: &Path) -> HashSet<PathBuf> {
    let mut blobs = HashSet::new();
    let mut stack = vec![snapshot_dir.to_path_buf()];
    while let Some(dir) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&dir) else {
            continue;
        };
        for entry in entries.flatten() {
            let path = entry.path();
            let Ok(meta) = std::fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                if let Ok(resolved) = std::fs::canonicalize(&path) {
                    blobs.insert(resolved);
                }
            } else if meta.is_dir() {
                stack.push(path);
            }
        }
    }
    blobs
}

pub(crate) fn probe_huggingface(environment: &RuntimeEnvironment) -> ProbeOutput {
    let mut output = ProbeOutput::default();
    let Some(hub) = environment.hf_hub.as_deref() else {
        return output;
    };
    let mut candidates = Vec::new();
    for repo in child_dirs(hub) {
        let Some((kind, name)) = decode_hf_repo(&file_name(&repo)) else {
            continue;
        };
        let blobs = repo.join("blobs");
        candidates.push((repo, kind, name, blobs));
    }
    let blob_paths: Vec<PathBuf> = candidates
        .iter()
        .map(|(_, _, _, blobs)| blobs.clone())
        .collect();
    let measured = environment.measure_many(&blob_paths);
    let mut items = Vec::new();
    let mut ops = Vec::new();
    let mut primary_total = 0u64;

    for ((repo, kind, name, blobs), size) in candidates.into_iter().zip(measured) {
        if size == Some(0) || (size.is_none() && !blobs.is_dir()) {
            continue;
        }
        let snapshots_dir = repo.join("snapshots");
        let snapshot_dirs = child_dirs(&snapshots_dir);
        let revisions = snapshot_dirs.len();
        let id = format!("hf:{}", file_name(&repo));
        let repo_bytes = size.unwrap_or(0);
        primary_total = primary_total.saturating_add(repo_bytes);
        let mut item = model_item(
            id.clone(),
            RuntimeKind::HuggingFace,
            name.clone(),
            None,
            repo_bytes,
            size.is_none(),
            &repo,
        );
        item.kind = kind;
        item.count = Some(revisions as u64);
        item.mtime = mtime_secs(&repo.join("refs")).or(item.mtime);
        items.push(item);
        ops.push((
            id,
            RuntimeOp::TrashPaths {
                root: hub.to_path_buf(),
                paths: vec![repo.clone()],
            },
        ));

        // Per-revision pruning when multiple snapshots exist: keep `refs/main`
        // (or newest snapshot) and surface older revisions with their unique blobs.
        if snapshot_dirs.len() > 1 {
            let main_rev = std::fs::read_to_string(repo.join("refs").join("main"))
                .ok()
                .map(|s| s.trim().to_owned())
                .filter(|s| !s.is_empty());
            let mut per_rev_blobs: Vec<(String, PathBuf, HashSet<PathBuf>)> = snapshot_dirs
                .into_iter()
                .map(|dir| {
                    let rev = file_name(&dir);
                    let targets = hf_snapshot_blob_targets(&dir);
                    (rev, dir, targets)
                })
                .collect();
            let mut blob_refcounts: HashMap<PathBuf, usize> = HashMap::new();
            for (_, _, targets) in &per_rev_blobs {
                for blob in targets {
                    *blob_refcounts.entry(blob.clone()).or_insert(0) += 1;
                }
            }
            per_rev_blobs.sort_by_key(|entry| std::cmp::Reverse(mtime_secs(&entry.1)));
            for (idx, (rev, snap_dir, targets)) in per_rev_blobs.into_iter().enumerate() {
                let is_active = main_rev.as_deref().map(|m| m == rev).unwrap_or(idx == 0);
                if is_active {
                    continue;
                }
                let unique_blobs: Vec<PathBuf> = targets
                    .into_iter()
                    .filter(|b| blob_refcounts.get(b).copied() == Some(1))
                    .collect();
                let unique_bytes = blob_bytes(&unique_blobs);
                let short_rev = &rev[..rev.len().min(8)];
                let rev_id = format!("hf_rev:{}:{rev}", file_name(&repo));
                let mut trash_paths = vec![snap_dir.clone()];
                trash_paths.extend(unique_blobs);
                let mut rev_item = model_item(
                    rev_id.clone(),
                    RuntimeKind::HuggingFace,
                    format!("{name} @ {short_rev}"),
                    Some("Older snapshot revision (keeps refs/main)".to_owned()),
                    unique_bytes,
                    false,
                    &snap_dir,
                );
                rev_item.kind = kind;
                rev_item.safety = SafetyLevel::Safe;
                items.push(rev_item);
                ops.push((
                    rev_id,
                    RuntimeOp::TrashPaths {
                        root: repo.clone(),
                        paths: trash_paths,
                    },
                ));
            }
        }
    }

    // Hugging Face `datasets` and `xet` caches beside `hub`
    if let Some(hf_home) = hub.parent() {
        let extras = [
            (
                "hf:datasets_cache",
                "Hugging Face Datasets Cache",
                "Arrow/Parquet dataset cache",
                hf_home.join("datasets"),
                RuntimeItemKind::Dataset,
            ),
            (
                "hf:xet_cache",
                "Hugging Face Xet Chunk Cache",
                "Deduplicated Xet chunk storage cache",
                hf_home.join("xet"),
                RuntimeItemKind::PackageCache,
            ),
        ];
        let existing: Vec<_> = extras
            .into_iter()
            .filter(|(_, _, _, path, _)| path.is_dir())
            .collect();
        let extra_paths: Vec<PathBuf> = existing.iter().map(|(_, _, _, p, _)| p.clone()).collect();
        let extra_sizes = environment.measure_many(&extra_paths);
        for ((id, label, detail, path, kind), size) in existing.into_iter().zip(extra_sizes) {
            if size == Some(0) {
                continue;
            }
            let bytes = size.unwrap_or(0);
            primary_total = primary_total.saturating_add(bytes);
            let mut item = model_item(
                id.to_owned(),
                RuntimeKind::HuggingFace,
                label.to_owned(),
                Some(detail.to_owned()),
                bytes,
                size.is_none(),
                &path,
            );
            item.kind = kind;
            item.safety = SafetyLevel::Safe;
            items.push(item);
            ops.push((
                id.to_owned(),
                RuntimeOp::TrashPaths {
                    root: hf_home.to_path_buf(),
                    paths: vec![path],
                },
            ));
        }
    }

    if items.is_empty() {
        return output;
    }
    output.push_group(
        RuntimeGroup {
            runtime: RuntimeKind::HuggingFace,
            status: RuntimeStatus::Ready,
            location: Some(display(hub)),
            total_bytes: primary_total,
            items,
        },
        ops,
    );
    output
}

/// Additional local AI ecosystems: `llama.cpp`, Draw Things, DiffusionBee,
/// Automatic1111 / Forge, Jan, and PyTorch / Whisper model caches.
pub(crate) fn probe_local_ai_ecosystem(environment: &RuntimeEnvironment) -> ProbeOutput {
    let mut output = ProbeOutput::default();
    let Some(home) = environment.home.as_deref() else {
        return output;
    };
    let cache = environment
        .cache_dir
        .clone()
        .unwrap_or_else(|| home.join(".cache"));

    let stores: Vec<(&str, &str, &str, PathBuf, PathBuf, SafetyLevel)> = vec![
        (
            "localai:llamacpp_cache",
            "llama.cpp Model Cache",
            "Cached GGUF models downloaded by llama-cli / llama-server",
            cache.clone(),
            cache.join("llama.cpp"),
            SafetyLevel::Review,
        ),
        (
            "localai:llamacpp_dotcache",
            "llama.cpp Cache (~/.cache)",
            "Cached GGUF weights for llama.cpp",
            home.join(".cache"),
            home.join(".cache").join("llama.cpp"),
            SafetyLevel::Review,
        ),
        (
            "localai:draw_things",
            "Draw Things Models",
            "CoreML / Stable Diffusion weights managed by Draw Things",
            home.join("Library/Containers/com.liuliu.draw-things/Data/Documents"),
            home.join("Library/Containers/com.liuliu.draw-things/Data/Documents/Models"),
            SafetyLevel::Review,
        ),
        (
            "localai:diffusionbee",
            "DiffusionBee Models",
            "Downloaded image generation checkpoints for DiffusionBee",
            home.join(".diffusionbee"),
            home.join(".diffusionbee").join("images_models"),
            SafetyLevel::Review,
        ),
        (
            "localai:a1111",
            "Automatic1111 WebUI Models",
            "Stable Diffusion checkpoints and LoRAs",
            home.join("stable-diffusion-webui"),
            home.join("stable-diffusion-webui").join("models"),
            SafetyLevel::Review,
        ),
        (
            "localai:forge",
            "Stable Diffusion Forge Models",
            "WebUI Forge checkpoints and VAE weights",
            home.join("stable-diffusion-webui-forge"),
            home.join("stable-diffusion-webui-forge").join("models"),
            SafetyLevel::Review,
        ),
        (
            "localai:jan_home",
            "Jan AI Models",
            "Local LLM weights downloaded by Jan",
            home.join("jan"),
            home.join("jan").join("models"),
            SafetyLevel::Review,
        ),
        (
            "localai:jan_app_support",
            "Jan AI Models (App Support)",
            "Local LLM weights stored in Jan data folder",
            home.join("Library/Application Support/Jan/data"),
            home.join("Library/Application Support/Jan/data/models"),
            SafetyLevel::Review,
        ),
        (
            "localai:pytorch",
            "PyTorch Model Hub Cache",
            "Cached torch.hub / torchvision checkpoints (~/.cache/torch)",
            home.join(".cache"),
            home.join(".cache").join("torch"),
            SafetyLevel::Safe,
        ),
        (
            "localai:whisper",
            "OpenAI Whisper Models",
            "Downloaded Whisper speech recognition weights (~/.cache/whisper)",
            home.join(".cache"),
            home.join(".cache").join("whisper"),
            SafetyLevel::Safe,
        ),
    ];

    let mut seen_paths = HashSet::new();
    let present: Vec<_> = stores
        .into_iter()
        .filter(|(_, _, _, _, path, _)| {
            path.is_dir() && seen_paths.insert(crate::paths::path_key(path))
        })
        .collect();
    if present.is_empty() {
        return output;
    }

    let paths: Vec<PathBuf> = present.iter().map(|(_, _, _, _, p, _)| p.clone()).collect();
    let measured = environment.measure_many(&paths);
    let mut items = Vec::new();
    let mut ops = Vec::new();

    for ((id, name, detail, root, path, safety), size) in present.into_iter().zip(measured) {
        if size == Some(0) {
            continue;
        }
        let mut item = model_item(
            id.to_owned(),
            RuntimeKind::LocalAi,
            name.to_owned(),
            Some(detail.to_owned()),
            size.unwrap_or(0),
            size.is_none(),
            &path,
        );
        item.safety = safety;
        item.default_selected = safety == SafetyLevel::Safe;
        items.push(item);
        ops.push((
            id.to_owned(),
            RuntimeOp::TrashPaths {
                root,
                paths: vec![path],
            },
        ));
    }

    if !items.is_empty() {
        output.push_group(
            RuntimeGroup {
                runtime: RuntimeKind::LocalAi,
                status: RuntimeStatus::Ready,
                location: None,
                total_bytes: 0,
                items,
            },
            ops,
        );
    }
    output
}

/// Where ComfyUI keeps models: the default folders, the desktop app's install
/// folder (`basePath` in its `config.json`), Comfy Desktop's installations and
/// shared `modelsDirs`, every `base_path` of an extra
/// model paths file, and installs or portable builds found under `search_roots`
/// (drive roots and a few home folders) or one folder below them.
pub(crate) fn comfyui_model_dirs(
    home: Option<&Path>,
    config_dir: Option<&Path>,
    search_roots: &[PathBuf],
) -> Vec<PathBuf> {
    let mut installs: Vec<PathBuf> = Vec::new();
    let mut extra_files: Vec<PathBuf> = Vec::new();
    if let Some(home) = home {
        installs.push(home.join("ComfyUI"));
        installs.push(home.join("Documents").join("ComfyUI"));
    }
    if let Some(desktop) = config_dir.map(|dir| dir.join("ComfyUI")) {
        #[derive(Deserialize)]
        struct DesktopConfig {
            #[serde(default, rename = "basePath")]
            base_path: Option<String>,
        }
        if let Some(base) = std::fs::read(desktop.join("config.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<DesktopConfig>(&bytes).ok())
            .and_then(|config| config.base_path)
            .filter(|base| !base.trim().is_empty())
        {
            installs.push(PathBuf::from(base.trim()));
        }
        extra_files.push(desktop.join("extra_models_config.yaml"));
    }
    let mut out = Vec::new();
    if let Some(desktop) = config_dir.map(|dir| dir.join("Comfy Desktop")) {
        #[derive(Deserialize)]
        struct Installation {
            #[serde(default, rename = "installPath")]
            install_path: Option<String>,
        }
        #[derive(Deserialize)]
        struct Settings {
            #[serde(default, rename = "modelsDirs")]
            models_dirs: Vec<String>,
        }
        let installations = std::fs::read(desktop.join("installations.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Vec<Installation>>(&bytes).ok())
            .unwrap_or_default();
        for path in installations
            .into_iter()
            .filter_map(|installation| installation.install_path)
            .filter(|path| !path.trim().is_empty())
        {
            let install = PathBuf::from(path.trim());
            installs.push(install.join("ComfyUI"));
            installs.push(install);
        }
        let shared = std::fs::read(desktop.join("settings.json"))
            .ok()
            .and_then(|bytes| serde_json::from_slice::<Settings>(&bytes).ok())
            .map(|settings| settings.models_dirs)
            .unwrap_or_default();
        out.extend(
            shared
                .iter()
                .map(|dir| PathBuf::from(dir.trim()))
                .filter(|dir| !dir.as_os_str().is_empty() && dir.is_dir()),
        );
    }
    for root in search_roots {
        installs.extend(comfyui_installs_in(root));
        for child in child_dirs(root) {
            installs.extend(comfyui_installs_in(&child));
        }
    }

    for install in &installs {
        let models = install.join("models");
        if models.is_dir() {
            out.push(models);
        }
        extra_files.push(install.join("extra_model_paths.yaml"));
    }
    for file in extra_files {
        let Ok(text) = std::fs::read_to_string(&file) else {
            continue;
        };
        for base in extra_model_base_paths(&text) {
            let base = match file.parent() {
                Some(parent) if base.is_relative() => parent.join(base),
                _ => base,
            };
            let models = base.join("models");
            if models.is_dir() {
                out.push(models);
            } else if base.is_dir() && !looks_like_comfyui_install(&base) {
                out.push(base);
            }
        }
    }
    out
}

fn looks_like_comfyui_install(dir: &Path) -> bool {
    dir.join("main.py").is_file() || dir.join("custom_nodes").is_dir()
}

/// ComfyUI installs directly inside `dir`: a `ComfyUI*` folder that holds
/// `models`, or a portable build's `ComfyUI` subfolder.
fn comfyui_installs_in(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    for candidate in [dir.join("ComfyUI"), dir.join("ComfyUI_windows_portable")] {
        for install in [candidate.clone(), candidate.join("ComfyUI")] {
            if install.join("models").is_dir() {
                out.push(install);
            }
        }
    }
    out
}

/// The `base_path` values of a ComfyUI `extra_model_paths.yaml`.
pub(crate) fn extra_model_base_paths(yaml: &str) -> Vec<PathBuf> {
    yaml.lines()
        .filter_map(|line| {
            let line = line.split(" #").next().unwrap_or(line).trim();
            let value = line.strip_prefix("base_path:")?.trim();
            let value = value
                .strip_prefix('"')
                .and_then(|v| v.strip_suffix('"'))
                .or_else(|| value.strip_prefix('\'').and_then(|v| v.strip_suffix('\'')))
                .unwrap_or(value)
                .trim();
            (!value.is_empty()).then(|| PathBuf::from(value))
        })
        .collect()
}

/// Fixed drives on Windows, where portable ComfyUI builds are usually unpacked.
#[cfg(windows)]
pub(crate) fn fixed_drive_roots() -> Vec<PathBuf> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    const DRIVE_FIXED: u32 = 3;
    let mask = unsafe { GetLogicalDrives() };
    (0u8..26)
        .filter(|bit| mask & (1 << bit) != 0)
        .map(|bit| format!("{}:\\", (b'A' + bit) as char))
        .filter(|root| {
            let wide: Vec<u16> = std::ffi::OsStr::new(root)
                .encode_wide()
                .chain(std::iter::once(0))
                .collect();
            unsafe { GetDriveTypeW(wide.as_ptr()) == DRIVE_FIXED }
        })
        .map(PathBuf::from)
        .collect()
}

pub(crate) fn probe_comfyui(environment: &RuntimeEnvironment) -> ProbeOutput {
    let mut output = ProbeOutput::default();
    for root in &environment.comfyui_models {
        let mut found: BTreeMap<PathBuf, String> = BTreeMap::new();
        let mut seen = HashSet::new();
        for category in child_dirs(root) {
            let label = file_name(&category);
            let mut stack = vec![category];
            while let Some(directory) = stack.pop() {
                let Ok(reader) = std::fs::read_dir(&directory) else {
                    continue;
                };
                for entry in reader.flatten() {
                    let path = entry.path();
                    let Ok(kind) = entry.file_type() else {
                        continue;
                    };
                    if kind.is_dir() {
                        stack.push(path);
                        continue;
                    }
                    if !kind.is_file() {
                        continue;
                    }
                    let extension = path
                        .extension()
                        .map(|ext| ext.to_string_lossy().to_ascii_lowercase())
                        .unwrap_or_default();
                    if !MODEL_EXTENSIONS.contains(&extension.as_str()) {
                        continue;
                    }
                    if !seen.insert(crate::paths::path_key(&path)) {
                        continue;
                    }
                    found.insert(path, label.clone());
                }
            }
        }
        if found.is_empty() {
            continue;
        }
        let entries: Vec<(PathBuf, String)> = found.into_iter().collect();
        let paths: Vec<PathBuf> = entries.iter().map(|(path, _)| path.clone()).collect();
        let measured = environment.measure_many(&paths);
        let mut items = Vec::new();
        let mut ops = Vec::new();
        for ((path, category), size) in entries.into_iter().zip(measured) {
            let relative = path
                .strip_prefix(root)
                .map(display)
                .unwrap_or_else(|_| display(&path));
            let id = format!("comfyui:{}:{relative}", display(root));
            items.push(model_item(
                id.clone(),
                RuntimeKind::ComfyUi,
                file_name(&path),
                Some(category),
                size.unwrap_or(0),
                size.is_none(),
                &path,
            ));
            ops.push((
                id,
                RuntimeOp::TrashPaths {
                    root: root.clone(),
                    paths: vec![path],
                },
            ));
        }
        output.push_group(
            RuntimeGroup {
                runtime: RuntimeKind::ComfyUi,
                status: RuntimeStatus::Ready,
                location: Some(display(root)),
                total_bytes: 0,
                items,
            },
            ops,
        );
    }
    output
}

#[cfg(test)]
mod tests {
    use super::super::runner::ScriptedRunner;
    use super::super::test_support::*;
    use super::super::{RuntimeEnvironment, execute, plan, probe};
    use super::*;
    use crate::cleanup_env::PlatformKind;

    fn digest(seed: char) -> String {
        format!("sha256:{}", seed.to_string().repeat(64))
    }

    fn write_manifest(models: &Path, parts: &[&str], digests: &[String]) {
        let layers: Vec<serde_json::Value> = digests
            .iter()
            .map(|digest| {
                serde_json::json!({
                    "mediaType": "application/vnd.ollama.image.model",
                    "digest": digest,
                    "size": 1
                })
            })
            .collect();
        let mut path = models.join("manifests");
        path.extend(parts);
        write_text(
            &path,
            &serde_json::json!({ "schemaVersion": 2, "layers": layers }).to_string(),
        );
        for digest in digests {
            let blob = models
                .join("blobs")
                .join(blob_file_name(digest).expect("valid digest"));
            if !blob.exists() {
                write_file(&blob, 64 * 1024);
            }
        }
    }

    fn ollama_fixture(home: &Path) -> PathBuf {
        let models = home.join(".ollama").join("models");
        let shared = digest('a');
        write_manifest(
            &models,
            &["registry.ollama.ai", "library", "llama3", "latest"],
            &[shared.clone(), digest('b')],
        );
        write_manifest(
            &models,
            &["registry.ollama.ai", "library", "llama3", "instruct"],
            &[shared, digest('c')],
        );
        models
    }

    #[test]
    fn ollama_items_count_only_unique_blobs() {
        let dir = TempDir::new("ollama-probe");
        ollama_fixture(dir.path());
        let env = RuntimeEnvironment::for_test(
            PlatformKind::Macos,
            dir.path(),
            ScriptedRunner::new(Vec::new()),
        );
        let result = probe(&env);
        let group = result
            .groups
            .iter()
            .find(|group| group.runtime == RuntimeKind::Ollama)
            .expect("ollama group");
        assert_eq!(group.items.len(), 2);
        let latest = result.item("ollama:llama3:latest").expect("latest");
        assert!(latest.bytes >= 64 * 1024);
        assert_eq!(latest.shared_bytes, latest.bytes);
        assert_eq!(
            group.total_bytes,
            group.items.iter().map(|item| item.bytes).sum::<u64>() + latest.shared_bytes
        );
    }

    #[test]
    fn removing_an_ollama_model_offline_keeps_the_shared_blob() {
        let dir = TempDir::new("ollama-remove");
        let models = ollama_fixture(dir.path());
        let env = RuntimeEnvironment::for_test(
            PlatformKind::Macos,
            dir.path(),
            ScriptedRunner::new(Vec::new()),
        );
        let probed = probe(&env);
        let plan = plan(&env, &probed, &["ollama:llama3:latest".to_owned()]).expect("plan");
        assert!(
            plan.steps[0].paths.len() == 2,
            "offline plan must preview both manifest and refcount==1 blob: {:?}",
            plan.steps[0].paths
        );
        let result = execute(&env, &plan, &dir.path().join("data"), &mut |_| {}).expect("execute");
        assert_eq!(result.removed, 1, "{:?}", result.steps);
        let blobs = models.join("blobs");
        assert!(blobs.join(blob_file_name(&digest('a')).unwrap()).exists());
        assert!(!blobs.join(blob_file_name(&digest('b')).unwrap()).exists());
        assert!(blobs.join(blob_file_name(&digest('c')).unwrap()).exists());
        assert!(
            !models
                .join("manifests/registry.ollama.ai/library/llama3/latest")
                .exists()
        );
        let remaining = read_ollama_models(&models);
        assert_eq!(remaining.len(), 1);
        assert_eq!(remaining[0].name, "llama3:instruct");
    }

    #[test]
    fn ollama_rm_failure_does_not_silently_trash_files() {
        let dir = TempDir::new("ollama-rm-fail");
        let models = ollama_fixture(dir.path());
        let runner = ScriptedRunner::new(vec![(
            "ollama|rm llama3:latest",
            Ok(crate::debloat::runner::CommandOutput::failure(
                1,
                "could not connect to ollama app",
            )),
        )]);
        let mut env = RuntimeEnvironment::for_test(PlatformKind::Macos, dir.path(), runner);
        env.tools = super::super::ToolPaths::default().with(Tool::Ollama, "/usr/local/bin/ollama");
        let probed = probe(&env);
        let plan = plan(&env, &probed, &["ollama:llama3:latest".to_owned()]).expect("plan");
        let result = execute(&env, &plan, &dir.path().join("data"), &mut |_| {}).expect("execute");
        assert_eq!(result.failed, 1);
        assert_eq!(result.removed, 0);
        assert!(
            models
                .join("manifests/registry.ollama.ai/library/llama3/latest")
                .exists(),
            "manifest must remain untouched when ollama rm fails"
        );
        assert!(
            models
                .join("blobs")
                .join(blob_file_name(&digest('b')).unwrap())
                .exists(),
            "blob must remain untouched when ollama rm fails"
        );
    }

    #[test]
    fn an_installed_ollama_without_models_reports_nothing() {
        let dir = TempDir::new("ollama-empty");
        std::fs::create_dir_all(dir.path().join(".ollama/models/manifests")).unwrap();
        let mut env = RuntimeEnvironment::for_test(
            PlatformKind::Macos,
            dir.path(),
            ScriptedRunner::new(Vec::new()),
        );
        env.tools = super::super::ToolPaths::default().with(Tool::Ollama, "/usr/local/bin/ollama");
        assert!(
            probe(&env)
                .groups
                .iter()
                .all(|group| group.runtime != RuntimeKind::Ollama)
        );
    }

    #[test]
    fn ollama_references_follow_the_cli_naming() {
        let parts = |items: [&str; 4]| items.map(str::to_owned).to_vec();
        assert_eq!(
            ollama_reference(&parts(["registry.ollama.ai", "library", "qwen2.5", "7b"])).as_deref(),
            Some("qwen2.5:7b")
        );
        assert_eq!(
            ollama_reference(&parts(["registry.ollama.ai", "user", "model", "q4"])).as_deref(),
            Some("user/model:q4")
        );
        assert_eq!(
            ollama_reference(&parts(["hf.co", "org", "repo", "latest"])).as_deref(),
            Some("hf.co/org/repo:latest")
        );
        assert!(!valid_ollama_name("-rf"));
        assert!(!valid_ollama_name("a/../b"));
        assert!(!valid_ollama_name("a b"));
        assert!(blob_file_name("sha256:zz").is_none());
    }

    #[test]
    fn huggingface_repos_decode_and_measure_blobs_once() {
        let dir = TempDir::new("hf");
        let repo = dir
            .path()
            .join(".cache/huggingface/hub/models--meta-llama--Llama-3-8B");
        write_file(&repo.join("blobs").join("abc"), 128 * 1024);
        std::fs::create_dir_all(repo.join("snapshots").join("rev1")).unwrap();
        #[cfg(unix)]
        std::os::unix::fs::symlink(
            repo.join("blobs").join("abc"),
            repo.join("snapshots")
                .join("rev1")
                .join("model.safetensors"),
        )
        .unwrap();
        assert_eq!(
            decode_hf_repo("models--meta-llama--Llama-3-8B"),
            Some((RuntimeItemKind::Model, "meta-llama/Llama-3-8B".to_owned()))
        );
        let env = RuntimeEnvironment::for_test(
            PlatformKind::Linux,
            dir.path(),
            ScriptedRunner::new(Vec::new()),
        );
        let result = probe(&env);
        let item = result
            .item("hf:models--meta-llama--Llama-3-8B")
            .expect("hf item");
        assert_eq!(item.name, "meta-llama/Llama-3-8B");
        assert!(item.bytes >= 128 * 1024 && item.bytes < 256 * 1024);
        assert_eq!(item.count, Some(1));
    }

    #[test]
    fn lmstudio_and_comfyui_models_are_listed_per_model() {
        let dir = TempDir::new("lms");
        write_file(
            &dir.path()
                .join(".lmstudio/models/lmstudio-community/Qwen2.5-7B-GGUF/Qwen2.5-7B-Q4_K_M.gguf"),
            32 * 1024,
        );
        write_file(
            &dir.path()
                .join("ComfyUI/models/checkpoints/sdxl.safetensors"),
            32 * 1024,
        );
        write_file(
            &dir.path().join("ComfyUI/models/checkpoints/readme.txt"),
            10,
        );
        let env = RuntimeEnvironment::for_test(
            PlatformKind::Macos,
            dir.path(),
            ScriptedRunner::new(Vec::new()),
        );
        let result = probe(&env);
        let lms = result
            .groups
            .iter()
            .find(|group| group.runtime == RuntimeKind::LmStudio)
            .expect("lm studio");
        assert_eq!(lms.items[0].name, "lmstudio-community/Qwen2.5-7B-GGUF");
        assert_eq!(lms.items[0].detail.as_deref(), Some("Q4_K_M"));
        let comfy = result
            .groups
            .iter()
            .find(|group| group.runtime == RuntimeKind::ComfyUi)
            .expect("comfy");
        assert_eq!(comfy.items.len(), 1);
        assert_eq!(comfy.items[0].detail.as_deref(), Some("checkpoints"));
    }

    #[test]
    fn comfyui_models_are_found_in_desktop_portable_and_extra_paths() {
        let dir = TempDir::new("comfy-dirs");
        let home = dir.path().join("home");
        let config = dir.path().join("config");
        let desktop_base = dir.path().join("D").join("ComfyStuff");
        let portable = dir
            .path()
            .join("E")
            .join("AI")
            .join("ComfyUI_windows_portable");
        let extra = dir.path().join("F").join("models-shared");
        write_file(&desktop_base.join("models/checkpoints/a.safetensors"), 16);
        write_file(&portable.join("ComfyUI/models/loras/b.safetensors"), 16);
        write_file(&extra.join("checkpoints/c.safetensors"), 16);
        write_text(
            &config.join("ComfyUI/config.json"),
            &serde_json::json!({ "basePath": desktop_base }).to_string(),
        );
        write_text(
            &portable.join("ComfyUI/extra_model_paths.yaml"),
            &format!(
                "shared:\n  base_path: \"{}\"  # shared\n  checkpoints: checkpoints/\n",
                extra.display()
            ),
        );

        let found = comfyui_model_dirs(Some(&home), Some(&config), &[dir.path().join("E")]);
        assert!(found.contains(&desktop_base.join("models")));
        assert!(found.contains(&portable.join("ComfyUI").join("models")));
        assert!(found.contains(&extra));
        assert_eq!(
            extra_model_base_paths("a1111:\n    base_path: 'C:/sd/webui/'\n"),
            vec![PathBuf::from("C:/sd/webui/")]
        );
    }

    #[test]
    fn comfyui_models_are_found_through_comfy_desktop_installations() {
        let dir = TempDir::new("comfy-desktop2");
        let config = dir.path().join("config");
        let app = config.join("Comfy Desktop");
        let install = dir.path().join("D").join("Comfy").join("ComfyLocal");
        let shared = dir
            .path()
            .join("local")
            .join("ComfyUI-Shared")
            .join("models");
        write_file(
            &install.join("ComfyUI/models/checkpoints/a.safetensors"),
            16,
        );
        write_file(&shared.join("loras/b.safetensors"), 16);
        write_text(
            &app.join("installations.json"),
            &serde_json::json!([
                { "id": "inst-1", "installPath": install },
                { "id": "inst-2", "sourceId": "cloud", "remoteUrl": "https://example.invalid/" }
            ])
            .to_string(),
        );
        write_text(
            &app.join("settings.json"),
            &serde_json::json!({ "modelsDirs": [shared] }).to_string(),
        );

        let found = comfyui_model_dirs(None, Some(&config), &[]);
        assert!(found.contains(&install.join("ComfyUI").join("models")));
        assert!(found.contains(&shared));
    }

    #[test]
    fn ollama_ps_marks_loaded_model_in_use_and_detects_partial_and_orphaned_blobs() {
        let dir = TempDir::new("ollama-ps");
        let models = dir.path().join(".ollama/models");
        let d1 = digest('a');
        write_manifest(
            &models,
            &["registry.ollama.ai", "library", "llama3", "8b"],
            &[d1],
        );
        write_file(&models.join("blobs").join("sha256-1234-partial"), 16 * 1024);
        let orphan_blob = format!("sha256-{}", "f".repeat(64));
        write_file(&models.join("blobs").join(&orphan_blob), 32 * 1024);

        let runner = ScriptedRunner::new(vec![(
            "ollama|ps",
            Ok(crate::runtimes::CommandOutput {
                success: true,
                code: 0,
                stdout: "NAME       ID         SIZE   PROCESSOR\nllama3:8b  1234567890 4.7 GB 100% GPU\n"
                    .to_owned(),
                stderr: String::new(),
            }),
        )]);
        let mut env = RuntimeEnvironment::for_test(PlatformKind::Macos, dir.path(), runner);
        env.tools
            .paths
            .insert(Tool::Ollama, PathBuf::from("ollama"));

        let result = probe(&env);
        let model = result.item("ollama:llama3:8b").expect("model item");
        assert!(model.in_use);

        let orphans = result
            .item("ollama:orphaned_blobs")
            .expect("orphaned blobs");
        assert_eq!(orphans.kind, RuntimeItemKind::OrphanedBlobs);
        assert_eq!(orphans.count, Some(2));
        assert!(orphans.default_selected);
        assert!(orphans.bytes >= 48 * 1024);
    }

    #[test]
    fn probes_lmstudio_per_quant_backends_hf_revisions_and_local_ai_ecosystem() {
        let dir = TempDir::new("ai-depth");
        // LM Studio multi-quant GGUF + backend engine
        let lms_model = dir.path().join(".lmstudio/models/org/Llama-3-GGUF");
        write_file(&lms_model.join("Llama-3-Q4_K_M.gguf"), 16 * 1024);
        write_file(&lms_model.join("Llama-3-Q8_0.gguf"), 32 * 1024);
        write_file(
            &dir.path()
                .join(".lmstudio/extensions/backends/llama.cpp-mac-arm64/server"),
            8192,
        );
        // HF datasets + xet + multi-revision snapshots
        let hf_home = dir.path().join(".cache/huggingface");
        write_file(&hf_home.join("datasets/wiki/data.arrow"), 8192);
        write_file(&hf_home.join("xet/chunks/abc"), 8192);
        let repo = hf_home.join("hub/models--org--test");
        write_file(&repo.join("blobs/shared"), 4096);
        write_file(&repo.join("blobs/oldonly"), 8192);
        write_text(&repo.join("refs/main"), "rev_new\n");
        std::fs::create_dir_all(repo.join("snapshots/rev_new")).unwrap();
        std::fs::create_dir_all(repo.join("snapshots/rev_old")).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(
                repo.join("blobs/shared"),
                repo.join("snapshots/rev_new/w.bin"),
            )
            .unwrap();
            std::os::unix::fs::symlink(
                repo.join("blobs/shared"),
                repo.join("snapshots/rev_old/w.bin"),
            )
            .unwrap();
            std::os::unix::fs::symlink(
                repo.join("blobs/oldonly"),
                repo.join("snapshots/rev_old/old.bin"),
            )
            .unwrap();
        }
        // Additional local AI ecosystems
        write_file(&dir.path().join(".cache/torch/hub/model.pt"), 8192);
        write_file(&dir.path().join(".cache/whisper/base.pt"), 8192);
        write_file(&dir.path().join("jan/models/mistral/model.gguf"), 8192);
        write_file(&dir.path().join("Library/Caches/llama.cpp/qwen.gguf"), 8192);

        let env = RuntimeEnvironment::for_test(
            PlatformKind::Macos,
            dir.path(),
            ScriptedRunner::new(Vec::new()),
        );
        let result = probe(&env);
        let lms = result
            .groups
            .iter()
            .find(|g| g.runtime == RuntimeKind::LmStudio)
            .expect("lmstudio");
        assert!(lms.items.iter().any(|i| i.name.contains("Q4_K_M")));
        assert!(lms.items.iter().any(|i| i.name.contains("Q8_0")));
        assert!(
            result
                .item("lmstudio:backend:llama.cpp-mac-arm64")
                .is_some()
        );
        assert!(result.item("hf:datasets_cache").is_some());
        assert!(result.item("hf:xet_cache").is_some());
        assert!(result.item("hf_rev:models--org--test:rev_old").is_some());
        assert!(result.item("localai:pytorch").is_some());
        assert!(result.item("localai:whisper").is_some());
        assert!(result.item("localai:jan_home").is_some());
        assert!(result.item("localai:llamacpp_cache").is_some());
    }
}
