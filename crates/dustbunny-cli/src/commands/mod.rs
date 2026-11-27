pub mod apps;
pub mod clean;
pub mod completions;
pub mod coverage;
pub mod debloat;
pub mod diff;
pub mod export;
pub mod history;
pub mod index;
pub mod info;
pub mod open;
pub mod runtimes;
pub mod scan;
pub mod search;
pub mod snapshots;

pub const JSON_SCHEMA_VERSION: u32 = 1;

pub fn json_envelope(command: &str, data: serde_json::Value) -> serde_json::Value {
    serde_json::json!({
        "schema_version": JSON_SCHEMA_VERSION,
        "command": command,
        "ok": true,
        "data": data,
    })
}

pub fn print_json(value: &serde_json::Value) {
    println!(
        "{}",
        serde_json::to_string_pretty(value).unwrap_or_else(|_| "{}".to_owned())
    );
}
