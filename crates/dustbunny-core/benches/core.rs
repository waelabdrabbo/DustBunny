//! Micro-benchmarks for the operations the performance audit covers.
//!
//! Run with `cargo bench -p dustbunny-core`. Pass a name fragment to run one
//! case (`cargo bench -p dustbunny-core -- search`) and `--json` for
//! machine-readable lines that `scripts/perf/bench.sh` can diff.

use dustbunny_core::catalog;
use dustbunny_core::cleanup;
use dustbunny_core::cleanup_env::CleanupEnvironment;
use dustbunny_core::platform::EntryKind;
use dustbunny_core::search::search_tree;
use dustbunny_core::store;
use dustbunny_core::tree::{NewEntry, Tree};
use std::hint::black_box;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

const WORDS: [&str; 10] = [
    "report",
    "archive",
    "project",
    "framework",
    "photo",
    "video",
    "dataset",
    "backup",
    "cache",
    "notes",
];
const EXTENSIONS: [&str; 6] = ["pdf", "jpg", "rs", "zip", "txt", "mkv"];

struct Runner {
    filter: Option<String>,
    json: bool,
}

impl Runner {
    fn run(&self, name: &str, iterations: usize, mut op: impl FnMut()) {
        if let Some(filter) = &self.filter
            && !name.contains(filter.as_str())
        {
            return;
        }
        op();
        let mut samples = Vec::with_capacity(iterations);
        for _ in 0..iterations {
            let started = Instant::now();
            op();
            samples.push(started.elapsed());
        }
        samples.sort();
        let median = samples[samples.len() / 2];
        let best = samples[0];
        if self.json {
            println!(
                "{{\"name\":\"{name}\",\"median_ms\":{:.3},\"best_ms\":{:.3}}}",
                millis(median),
                millis(best)
            );
        } else {
            println!(
                "{name:<32} {:>9.3} ms   best {:>9.3} ms",
                millis(median),
                millis(best)
            );
        }
    }
}

fn millis(duration: Duration) -> f64 {
    duration.as_secs_f64() * 1_000.0
}

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let runner = Runner {
        filter: args.iter().find(|arg| !arg.starts_with("--")).cloned(),
        json: args.iter().any(|arg| arg == "--json"),
    };

    eprintln!("building a 490k-node tree");
    let tree = fixture_tree();
    eprintln!(
        "tree ready: {} nodes, {} dirs",
        tree.nodes.len(),
        tree.dirs.len()
    );

    for query in ["a", "e", "framework", "ext:pdf", "size:>1mb", "!cache"] {
        runner.run(&format!("search/{query}"), 5, || {
            black_box(search_tree(black_box(&tree), query, 20));
        });
    }
    runner.run("search/limit-500", 3, || {
        black_box(search_tree(black_box(&tree), "a", 500));
    });

    runner.run("catalog/build", 3, || {
        black_box(catalog::build(black_box(&tree)));
    });

    let environment = CleanupEnvironment::empty();
    runner.run("cleanup/walk", 2, || {
        black_box(cleanup::scan_tree_for_cleanup(
            black_box(&tree),
            "bench",
            &environment,
        ));
    });
    runner.run("cleanup/candidates", 2, || {
        black_box(cleanup::collect_duplicate_candidates(
            black_box(&tree),
            1 << 20,
        ));
    });

    let dir = scratch_dir();
    let path = dir.join("tree.bin");
    if let Err(error) = store::write_tree_file(&path, &tree) {
        eprintln!("cannot write {}: {error}", path.display());
        return;
    }
    runner.run("store/write", 2, || {
        store::write_tree_file(black_box(&path), black_box(&tree)).unwrap();
    });
    runner.run("store/read", 2, || {
        black_box(store::read_tree_file(black_box(&path)).unwrap());
    });
    store::write_tree_file(&path, &tree).unwrap();
    runner.run("store/read+search", 2, || {
        let loaded = store::read_tree_file(black_box(&path)).unwrap();
        black_box(search_tree(&loaded, "a", 20));
    });

    let _ = std::fs::remove_dir_all(&dir);
}

fn scratch_dir() -> PathBuf {
    let dir = std::env::temp_dir().join(format!("dustbunny-bench-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).expect("bench scratch directory");
    dir
}

fn dir_entry(name: String) -> NewEntry {
    NewEntry {
        name: name.into_bytes(),
        kind: EntryKind::Directory,
        flags: 0,
        size: 0,
        allocated: 0,
        mtime: 1_700_000_000,
    }
}

fn file_entry(name: String, size: u64) -> NewEntry {
    NewEntry {
        name: name.into_bytes(),
        kind: EntryKind::File,
        flags: 0,
        size,
        allocated: size,
        mtime: 1_700_000_000,
    }
}

fn fixture_tree() -> Tree {
    let mut tree = Tree::new();
    let root = tree.add_scan_root(Path::new("/bench/home"), 0, 0, 1_700_000_000);
    let mut state = 0x2545_f491_4f6c_dd1du64;
    for top in 0..100 {
        let top_id = tree
            .insert_entry(root, dir_entry(format!("Project-{top:03}")))
            .expect("top directory");
        for sub in 0..100 {
            let sub_id = tree
                .insert_entry(top_id, dir_entry(format!("Sub-{sub:03}")))
                .expect("sub directory");
            for file in 0..48 {
                state = state
                    .wrapping_mul(6364136223846793005)
                    .wrapping_add(1442695040888963407);
                let word = WORDS[(file + sub) % WORDS.len()];
                let extension = EXTENSIONS[state as usize % EXTENSIONS.len()];
                let size = state % (8 << 20);
                tree.insert_entry(
                    sub_id,
                    file_entry(
                        format!("{word}-{top:03}-{sub:03}-{file:03}.{extension}"),
                        size,
                    ),
                )
                .expect("file entry");
            }
        }
    }
    tree
}
