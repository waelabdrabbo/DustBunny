use clap::Args;
use dustbunny_core::index::IndexStore;
use dustbunny_core::search::search_tree;
use dustbunny_core::store::SnapshotStore;
use dustbunny_core::{format_bytes, format_percent};
use serde_json::json;

#[derive(Debug, Args)]
pub struct SearchArgs {
    /// Search query.
    pub query: String,
    /// Where to search.
    #[arg(long, value_enum, default_value_t = SearchSource::Index)]
    pub source: SearchSource,
    /// Scan ID, or `latest`, when using `--source scan`.
    #[arg(long, default_value = "latest")]
    pub scan: String,
    /// Emit JSON.
    #[arg(long)]
    pub json: bool,
    /// Maximum results.
    #[arg(long, default_value_t = 20)]
    pub limit: usize,
}

#[derive(Clone, Copy, Debug, clap::ValueEnum)]
pub enum SearchSource {
    Index,
    Scan,
}

pub fn run(store: &SnapshotStore, args: SearchArgs) -> dustbunny_core::Result<i32> {
    match args.source {
        SearchSource::Index => {
            let index_store = IndexStore::open(&store.paths.root)?;
            let tree = index_store.load_tree()?.ok_or_else(|| {
                dustbunny_core::Error::NotFound("the Dust Index is not built".into())
            })?;
            let response = search_tree(&tree, &args.query, args.limit);
            print_response("index", &args, &response);
        }
        SearchSource::Scan => {
            let id = store.resolve_snapshot_id(&args.scan)?;
            let snapshot = store.load(&id)?;
            let response = search_tree(&snapshot.tree, &args.query, args.limit);
            print_response(&id, &args, &response);
        }
    }
    Ok(0)
}

fn print_response(
    source: &str,
    args: &SearchArgs,
    response: &dustbunny_core::search::SearchResponse,
) {
    if args.json {
        crate::commands::print_json(&crate::commands::json_envelope(
            "search",
            json!({
                "source": source,
                "query": args.query,
                "response": response,
            }),
        ));
        return;
    }
    println!(
        "{} matches in {} · {} ms{}",
        response.total_matched,
        source,
        response.took_ms,
        if response.truncated {
            " (truncated)"
        } else {
            ""
        }
    );
    for hit in &response.hits {
        println!(
            "{:>10}  {:<7}  {}",
            format_bytes(hit.allocated),
            hit.kind,
            hit.path
        );
    }
    let _ = format_percent(0.0);
}
